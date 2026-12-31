use std::sync::{Arc, Mutex, MutexGuard};

use crate::cancel::CancellationToken;
use crate::collection::{Collection, Environment, Header, Request, ResolveError};
use crate::draft::{DraftError, RequestDraft, ResolvedBody};
use crate::http::{HttpClient, HttpClientOptions, HttpError, HttpOptions, HttpResponse};
use crate::redaction::{RedactionSet, redact};
use crate::script::{
    ScriptFailure, ScriptHost, ScriptLog, ScriptOptions, ScriptOrigin, ScriptPhase, ScriptResponse,
    run_scoped_phase,
};
use crate::variables::VariableContext;

pub const MAX_REQUEST_DEPTH: usize = 8;

type Chain = Arc<Mutex<ChainState>>;

#[derive(Default)]
struct ChainState {
    stack: Vec<String>,
    fatal: Option<ExecutionError>,
    trace: Vec<TraceStep>,
    redactions: RedactionSet,
}

#[derive(Clone)]
pub struct Executor {
    inner: Arc<ExecutorInner>,
}

struct ExecutorInner {
    collection: std::sync::RwLock<Arc<Collection>>,
    environment: std::sync::RwLock<Option<Environment>>,
    client: std::sync::RwLock<Result<HttpClient, String>>,
    runtime: tokio::runtime::Handle,
    script_options: ScriptOptions,
}

#[derive(Debug, Clone)]
pub struct ExecutionResult {
    pub request_id: String,
    pub response: HttpResponse,
    pub logs: Vec<ScriptLog>,
    pub variables: VariableContext,
    pub trace: Vec<TraceStep>,
}

#[derive(Debug, Clone)]
pub struct TraceStep {
    pub request_id: String,
    pub method: String,
    pub url: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub response_status: Option<u16>,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecutionError {
    #[error("request `{0}` was not found")]
    RequestNotFound(String),
    #[error("request path `{0}` is outside the collection root")]
    OutsideCollection(String),
    #[error("request cycle detected: {0}")]
    Cycle(String),
    #[error("request nesting exceeded {0} levels")]
    DepthExceeded(usize),
    #[error("request `{request_id}` is blocked: {details}")]
    Blocked { request_id: String, details: String },
    #[error(transparent)]
    Script(#[from] ScriptFailure),
    #[error("response script failed: {failure}")]
    AfterScript {
        failure: ScriptFailure,
        response: Box<HttpResponse>,
        trace: Vec<TraceStep>,
    },
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("request cancelled")]
    Cancelled { response: Option<Box<HttpResponse>> },
    #[error(transparent)]
    Draft(#[from] DraftError),
    #[error("{error}")]
    WithVariables {
        error: Box<ExecutionError>,
        variables: Box<VariableContext>,
    },
    #[error("failed to build HTTP client: {0}")]
    Client(String),
    #[error("execution runtime failure: {0}")]
    Runtime(String),
}

impl Executor {
    pub fn new(
        collection: Collection,
        environment: Option<Environment>,
        script_options: ScriptOptions,
        runtime: tokio::runtime::Handle,
    ) -> Result<Self, ExecutionError> {
        let client = build_http_client(&collection)
            .map_err(|error| ExecutionError::Client(error.to_string()))?;

        Ok(Self {
            inner: Arc::new(ExecutorInner {
                collection: std::sync::RwLock::new(Arc::new(collection)),
                environment: std::sync::RwLock::new(environment),
                client: std::sync::RwLock::new(Ok(client)),
                runtime,
                script_options,
            }),
        })
    }

    pub fn replace_collection(&self, collection: Collection) {
        let client = build_http_client(&collection).map_err(|error| error.to_string());
        *self
            .inner
            .client
            .write()
            .unwrap_or_else(|error| error.into_inner()) = client;
        *self
            .inner
            .collection
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Arc::new(collection);
    }

    pub fn replace_context(&self, collection: Collection, environment: Option<Environment>) {
        self.replace_collection(collection);
        *self
            .inner
            .environment
            .write()
            .unwrap_or_else(|error| error.into_inner()) = environment;
    }

    fn collection_snapshot(&self) -> Arc<Collection> {
        self.inner
            .collection
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn capture_redactions(
        &self,
        chain: &Chain,
        collection: &Collection,
        request: &Request,
        variables: &VariableContext,
    ) {
        let environment = self
            .inner
            .environment
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let redactions =
            RedactionSet::from_request(collection, request, environment.as_ref(), variables);
        lock_chain(chain).redactions.extend(redactions);
    }

    /// Execute a top-level request with the supplied variable context.
    ///
    /// This is a blocking call and must not be invoked from inside a Tokio
    /// runtime thread; the UI bridge runs it on a dedicated blocking thread.
    pub fn execute(
        &self,
        request_id: &str,
        variables: VariableContext,
    ) -> Result<ExecutionResult, ExecutionError> {
        self.execute_with_cancel(request_id, variables, CancellationToken::new())
    }

    pub fn execute_with_cancel(
        &self,
        request_id: &str,
        variables: VariableContext,
        cancel: CancellationToken,
    ) -> Result<ExecutionResult, ExecutionError> {
        let collection = self.collection_snapshot();
        let request = collection
            .resolve_request(request_id)
            .map_err(map_resolve_error)?
            .clone();
        let chain: Chain = Arc::new(Mutex::new(ChainState::default()));
        let result = self.execute_request(request, variables, chain.clone(), cancel, collection);
        let (fatal, redactions) = {
            let mut chain = lock_chain(&chain);
            (chain.fatal.take(), chain.redactions.clone())
        };
        if let Some(fatal) = fatal {
            return Err(redact_execution_error(fatal, &redactions));
        }
        redact_execution_result(result, &redactions)
    }

    pub fn execute_draft(
        &self,
        request: Request,
        variables: VariableContext,
        cancel: CancellationToken,
    ) -> Result<ExecutionResult, ExecutionError> {
        self.execute_draft_traced(request, variables, cancel).0
    }

    /// Keep the partial chain when the executor cannot return an ExecutionResult.
    pub(crate) fn execute_draft_traced(
        &self,
        request: Request,
        variables: VariableContext,
        cancel: CancellationToken,
    ) -> (Result<ExecutionResult, ExecutionError>, Vec<TraceStep>) {
        let collection = self.collection_snapshot();
        let chain: Chain = Arc::new(Mutex::new(ChainState::default()));
        let mut result =
            self.execute_request(request, variables, chain.clone(), cancel, collection);
        let mut state = lock_chain(&chain);
        if let Some(fatal) = state.fatal.take() {
            result = Err(fatal);
        }
        let partial = if result.is_err() {
            std::mem::take(&mut state.trace)
        } else {
            Vec::new()
        };
        (redact_execution_result(result, &state.redactions), partial)
    }

    fn execute_request(
        &self,
        request: Request,
        variables: VariableContext,
        chain: Chain,
        cancel: CancellationToken,
        collection: Arc<Collection>,
    ) -> Result<ExecutionResult, ExecutionError> {
        self.capture_redactions(&chain, &collection, &request, &variables);
        if cancel.is_cancelled() {
            return Err(ExecutionError::Cancelled { response: None });
        }
        if request.status == crate::collection::RequestStatus::Blocked {
            let details = request
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.blocks_execution)
                .map(|diagnostic| diagnostic.message.clone())
                .collect::<Vec<_>>()
                .join("; ");
            return Err(ExecutionError::Blocked {
                request_id: request.id.clone(),
                details,
            });
        }

        {
            let mut chain = lock_chain(&chain);
            if let Some(position) = chain.stack.iter().position(|id| id == &request.id) {
                let mut cycle = chain.stack[position..].to_vec();
                cycle.push(request.id.clone());
                let message = cycle.join(" -> ");
                if chain.fatal.is_none() {
                    chain.fatal = Some(ExecutionError::Cycle(message.clone()));
                }
                return Err(ExecutionError::Cycle(message));
            }
            if chain.stack.len() >= MAX_REQUEST_DEPTH {
                if chain.fatal.is_none() {
                    chain.fatal = Some(ExecutionError::DepthExceeded(MAX_REQUEST_DEPTH));
                }
                return Err(ExecutionError::DepthExceeded(MAX_REQUEST_DEPTH));
            }
            chain.stack.push(request.id.clone());
        }
        let _guard = ChainGuard {
            chain: chain.clone(),
            id: request.id.clone(),
        };

        let draft = Arc::new(Mutex::new(RequestDraft::from_collection(
            &collection,
            &request,
        )));
        let variables = Arc::new(Mutex::new(variables));

        let before_host = Arc::new(RequestHost {
            executor: self.clone(),
            chain: chain.clone(),
            request_id: request.id.clone(),
            draft: draft.clone(),
            variables: variables.clone(),
            response: None,
            cancel: cancel.clone(),
            collection: collection.clone(),
        });

        let mut scopes = vec![(
            ScriptOrigin::Collection,
            collection.defaults.scripts.as_slice(),
        )];
        for folder in collection.script_folders(&request) {
            scopes.push((ScriptOrigin::Folder, folder.defaults.scripts.as_slice()));
        }
        scopes.push((ScriptOrigin::Request, request.scripts.as_slice()));
        let before = match run_scoped_phase(
            &scopes,
            ScriptPhase::Before,
            variables.clone(),
            self.inner.script_options,
            before_host,
            cancel.clone(),
        ) {
            Ok(outcome) => outcome,
            Err(failure) => {
                self.capture_redactions(&chain, &collection, &request, &failure.outcome.variables);
                if failure.kind == crate::script::ScriptErrorKind::Cancelled {
                    return Err(ExecutionError::Cancelled { response: None });
                }
                return Err(ExecutionError::Script(failure));
            }
        };
        self.capture_redactions(&chain, &collection, &request, &before.variables);

        if cancel.is_cancelled() {
            return Err(ExecutionError::Cancelled { response: None });
        }

        let resolved = {
            let draft = lock_draft(&draft);
            let variables_guard = lock_variables(&variables);
            let variables_snapshot = variables_guard.clone();
            match draft.resolve(&variables_guard) {
                Ok(resolved) => resolved,
                Err(error) => {
                    self.capture_redactions(&chain, &collection, &request, &variables_snapshot);
                    return Err(ExecutionError::WithVariables {
                        error: Box::new(ExecutionError::Draft(error)),
                        variables: Box::new(variables_snapshot),
                    });
                }
            }
        };

        let trace_index = {
            let mut chain_state = lock_chain(&chain);
            chain_state.trace.push(TraceStep {
                request_id: request.id.clone(),
                method: resolved.method.clone(),
                url: resolved.url.clone(),
                query: resolved.query.clone(),
                headers: resolved.headers.clone(),
                body: resolved.body.as_ref().map(resolved_body_summary),
                response_status: None,
                duration_ms: None,
                error: None,
            });
            chain_state.trace.len() - 1
        };

        let http_options = match HttpOptions::from_settings(
            request.settings.as_ref(),
            collection.defaults.settings.as_ref(),
        ) {
            Ok(options) => options,
            Err(error) => {
                self.capture_redactions(&chain, &collection, &request, &lock_variables(&variables));
                return Err(ExecutionError::WithVariables {
                    error: Box::new(ExecutionError::Http(error)),
                    variables: Box::new(lock_variables(&variables).clone()),
                });
            }
        };
        if cancel.is_cancelled() {
            return Err(ExecutionError::Cancelled { response: None });
        }
        let client = self
            .inner
            .client
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .map_err(ExecutionError::Client)?;
        let response = match self.inner.runtime.block_on(client.execute_cancellable(
            &resolved,
            http_options,
            &cancel,
        )) {
            Ok(response) => response,
            Err(HttpError::Cancelled) => {
                lock_chain(&chain).trace[trace_index].error = Some("request cancelled".to_string());
                return Err(ExecutionError::Cancelled { response: None });
            }
            Err(error) => {
                lock_chain(&chain).trace[trace_index].error = Some(error.to_string());
                self.capture_redactions(&chain, &collection, &request, &lock_variables(&variables));
                return Err(ExecutionError::WithVariables {
                    error: Box::new(ExecutionError::Http(error)),
                    variables: Box::new(lock_variables(&variables).clone()),
                });
            }
        };

        {
            let mut chain_state = lock_chain(&chain);
            let step = &mut chain_state.trace[trace_index];
            step.response_status = Some(response.status);
            step.duration_ms = Some(response.duration.as_millis() as u64);
        }

        if cancel.is_cancelled() {
            return Err(ExecutionError::Cancelled {
                response: Some(Box::new(response)),
            });
        }

        let after_host = Arc::new(RequestHost {
            executor: self.clone(),
            chain: chain.clone(),
            request_id: request.id.clone(),
            draft: draft.clone(),
            variables: variables.clone(),
            response: Some(script_response(&response)),
            cancel: cancel.clone(),
            collection: collection.clone(),
        });

        let after = match run_scoped_phase(
            &scopes,
            ScriptPhase::After,
            variables.clone(),
            self.inner.script_options,
            after_host,
            cancel.clone(),
        ) {
            Ok(outcome) => outcome,
            Err(mut failure) => {
                let mut logs = before.logs;
                logs.extend(failure.outcome.logs.iter().cloned());
                failure.outcome.logs = logs;
                self.capture_redactions(&chain, &collection, &request, &failure.outcome.variables);
                if failure.kind == crate::script::ScriptErrorKind::Cancelled {
                    return Err(ExecutionError::Cancelled {
                        response: Some(Box::new(response)),
                    });
                }
                return Err(ExecutionError::AfterScript {
                    failure,
                    response: Box::new(response),
                    trace: lock_chain(&chain).trace.clone(),
                });
            }
        };

        if cancel.is_cancelled() {
            self.capture_redactions(&chain, &collection, &request, &lock_variables(&variables));
            return Err(ExecutionError::Cancelled {
                response: Some(Box::new(response)),
            });
        }

        let mut logs = before.logs;
        logs.extend(after.logs);

        let variables = lock_variables(&variables).clone();
        self.capture_redactions(&chain, &collection, &request, &variables);

        Ok(ExecutionResult {
            request_id: request.id,
            response,
            logs,
            variables,
            trace: lock_chain(&chain).trace.clone(),
        })
    }
}

fn build_http_client(collection: &Collection) -> Result<HttpClient, HttpError> {
    HttpClient::with_options(HttpClientOptions {
        proxy: collection.proxy.clone(),
        collection_root: Some(collection.root.clone()),
        client_certificates: collection.client_certificates.clone(),
        ..HttpClientOptions::default()
    })
}

fn resolved_body_summary(body: &ResolvedBody) -> String {
    match body {
        ResolvedBody::Json(value) | ResolvedBody::Text(value) => value.clone(),
        ResolvedBody::FormUrlEncoded(pairs) => pairs
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&"),
        ResolvedBody::Multipart(parts) => parts
            .iter()
            .map(|part| match &part.value {
                crate::draft::MultipartPartValue::Text(value) => {
                    format!("{}={value}", part.name)
                }
                crate::draft::MultipartPartValue::File(path) => {
                    format!("{}=[file:{}]", part.name, path.display())
                }
            })
            .collect::<Vec<_>>()
            .join("&"),
        ResolvedBody::File { path, .. } => format!("[file:{}]", path.display()),
    }
}

struct RequestHost {
    executor: Executor,
    chain: Chain,
    request_id: String,
    draft: Arc<Mutex<RequestDraft>>,
    variables: Arc<Mutex<VariableContext>>,
    response: Option<ScriptResponse>,
    cancel: CancellationToken,
    collection: Arc<Collection>,
}

impl ScriptHost for RequestHost {
    fn request_path(&self) -> String {
        self.request_id.clone()
    }

    fn request_url(&self) -> String {
        lock_draft(&self.draft).url.clone()
    }

    fn request_headers(&self) -> Vec<(String, String)> {
        lock_draft(&self.draft)
            .headers
            .iter()
            .filter(|header| !header.disabled)
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect()
    }

    fn environment_name(&self) -> String {
        self.executor
            .inner
            .environment
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|environment| environment.name.clone())
            .unwrap_or_default()
    }

    fn set_request_header(&self, name: &str, value: &str) -> Result<(), String> {
        let mut draft = lock_draft(&self.draft);
        if let Some(header) = draft
            .headers
            .iter_mut()
            .find(|header| header.name.eq_ignore_ascii_case(name))
        {
            header.value = value.to_string();
            header.disabled = false;
        } else {
            draft.headers.push(Header {
                name: name.to_string(),
                value: value.to_string(),
                disabled: false,
            });
        }
        Ok(())
    }

    fn response(&self) -> Option<ScriptResponse> {
        self.response.clone()
    }

    fn run_request(&self, path: &str) -> Result<ScriptResponse, String> {
        if self.cancel.is_cancelled() {
            return Err("request cancelled".to_string());
        }
        let request = self
            .collection
            .resolve_request(path)
            .map_err(|error| error.to_string())?
            .clone();

        let child_variables = self.child_variables(&request);
        let result = match self.executor.execute_request(
            request.clone(),
            child_variables,
            self.chain.clone(),
            self.cancel.clone(),
            self.collection.clone(),
        ) {
            Ok(result) => result,
            Err(error) => {
                merge_error_variables(&self.variables, &error);
                return Err(subrequest_error_message(error));
            }
        };

        if self.cancel.is_cancelled() {
            return Err("request cancelled".to_string());
        }

        {
            let mut parent = lock_variables(&self.variables);
            parent.request_temp = result.variables.request_temp.clone();
            parent.environment_session = result.variables.environment_session.clone();
            parent.environment_private = result.variables.environment_private.clone();
        }

        Ok(script_response(&result.response))
    }
}

impl RequestHost {
    fn child_variables(&self, request: &Request) -> VariableContext {
        let environment = self
            .executor
            .inner
            .environment
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let mut variables =
            VariableContext::from_collection(&self.collection, environment.as_ref(), request);
        {
            let parent = lock_variables(&self.variables);
            variables.request_temp = parent.request_temp.clone();
            variables.environment_session = parent.environment_session.clone();
            variables.environment_private = parent.environment_private.clone();
        }
        variables
    }
}

struct ChainGuard {
    chain: Chain,
    id: String,
}

impl Drop for ChainGuard {
    fn drop(&mut self) {
        if let Ok(mut chain) = self.chain.lock()
            && let Some(position) = chain.stack.iter().rposition(|id| id == &self.id)
        {
            chain.stack.remove(position);
        }
    }
}

fn map_resolve_error(error: ResolveError) -> ExecutionError {
    match error {
        ResolveError::OutsideCollection { path } => ExecutionError::OutsideCollection(path),
        ResolveError::NotFound { path } => ExecutionError::RequestNotFound(path),
    }
}

fn subrequest_error_message(error: ExecutionError) -> String {
    match error {
        ExecutionError::Cycle(chain) => format!("request cycle detected: {chain}"),
        ExecutionError::DepthExceeded(depth) => {
            format!("request nesting exceeded {depth} levels")
        }
        ExecutionError::RequestNotFound(path) => format!("request `{path}` was not found"),
        ExecutionError::OutsideCollection(path) => {
            format!("request path `{path}` is outside the collection root")
        }
        ExecutionError::Script(failure) => failure.message,
        ExecutionError::AfterScript { failure, .. } => failure.message,
        ExecutionError::Cancelled { .. } => "request cancelled".to_string(),
        ExecutionError::Blocked { details, .. } => details,
        ExecutionError::WithVariables { error, .. } => subrequest_error_message(*error),
        other => other.to_string(),
    }
}

fn merge_error_variables(parent: &Arc<Mutex<VariableContext>>, error: &ExecutionError) {
    let variables = match error {
        ExecutionError::WithVariables { variables, .. } => Some(variables.as_ref()),
        ExecutionError::Script(failure) => Some(&failure.outcome.variables),
        ExecutionError::AfterScript { failure, .. } => Some(&failure.outcome.variables),
        _ => None,
    };
    if let Some(variables) = variables {
        let mut parent = lock_variables(parent);
        parent.request_temp = variables.request_temp.clone();
        parent.environment_session = variables.environment_session.clone();
        parent.environment_private = variables.environment_private.clone();
    }
}

fn script_response(response: &HttpResponse) -> ScriptResponse {
    const SCRIPT_BODY_LIMIT: usize = 16 * 1024 * 1024;
    let json = response
        .header("content-type")
        .is_some_and(|value| value.to_ascii_lowercase().contains("json"));
    let truncated = response.truncated || response.body.len() > SCRIPT_BODY_LIMIT;
    let body = if response.body.len() > SCRIPT_BODY_LIMIT {
        response.body[..SCRIPT_BODY_LIMIT].to_vec()
    } else {
        response.body.clone()
    };
    ScriptResponse {
        status: response.status,
        headers: response.headers.clone(),
        body,
        json,
        truncated,
    }
}

/// Sanitize the execution boundary before a result can be retained by the
/// scheduler or handed to a UI/event consumer. Variable contexts stay intact
/// because callers still need the values to commit environment changes; only
/// user-visible artifacts and error text are rewritten.
fn redact_execution_result(
    result: Result<ExecutionResult, ExecutionError>,
    redactions: &RedactionSet,
) -> Result<ExecutionResult, ExecutionError> {
    match result {
        Ok(mut execution) => {
            redact_logs(&mut execution.logs, redactions);
            Ok(execution)
        }
        Err(error) => Err(redact_execution_error(error, redactions)),
    }
}

fn redact_execution_error(error: ExecutionError, redactions: &RedactionSet) -> ExecutionError {
    let mut error = error;
    redact_execution_error_in_place(&mut error, redactions);
    error
}

fn redact_execution_error_in_place(error: &mut ExecutionError, redactions: &RedactionSet) {
    match &mut *error {
        ExecutionError::RequestNotFound(path) | ExecutionError::OutsideCollection(path) => {
            *path = redact(path, &redactions.values);
        }
        ExecutionError::Cycle(chain) => *chain = redact(chain, &redactions.values),
        ExecutionError::Blocked { details, .. } => *details = redact(details, &redactions.values),
        ExecutionError::Script(failure) => redact_script_failure(failure, redactions),
        ExecutionError::AfterScript { failure, .. } => {
            redact_script_failure(failure, redactions);
        }
        ExecutionError::Http(error) => redact_http_error(error, redactions),
        ExecutionError::Cancelled { .. } => {}
        ExecutionError::Draft(error) => redact_draft_error(error, redactions),
        ExecutionError::WithVariables { error, .. } => {
            redact_execution_error_in_place(error, redactions)
        }
        ExecutionError::Client(message) | ExecutionError::Runtime(message) => {
            *message = redact(message, &redactions.values);
        }
        ExecutionError::DepthExceeded(_) => {}
    }
}

fn redact_script_failure(failure: &mut ScriptFailure, redactions: &RedactionSet) {
    failure.message = redact(&failure.message, &redactions.values);
    failure.stack = failure
        .stack
        .take()
        .map(|stack| redact(&stack, &redactions.values));
    redact_logs(&mut failure.outcome.logs, redactions);
}

fn redact_logs(logs: &mut [ScriptLog], redactions: &RedactionSet) {
    for log in logs {
        log.message = redact(&log.message, &redactions.values);
    }
}

fn redact_http_error(error: &mut HttpError, redactions: &RedactionSet) {
    match error {
        HttpError::InvalidUrl(value)
        | HttpError::InvalidMethod(value)
        | HttpError::InvalidTimeout(value)
        | HttpError::InvalidSetting(value)
        | HttpError::ClientBuild(value)
        | HttpError::InvalidProxy(value)
        | HttpError::UnsupportedProxy(value)
        | HttpError::InvalidCertificate(value)
        | HttpError::Multipart(value)
        | HttpError::Connect(value)
        | HttpError::Network(value) => *value = redact(value, &redactions.values),
        HttpError::InvalidHeader { name, message } => {
            *name = redact(name, &redactions.values);
            *message = redact(message, &redactions.values);
        }
        HttpError::Certificate { path, message } | HttpError::File { path, message } => {
            *path = redact(path, &redactions.values);
            *message = redact(message, &redactions.values);
        }
        HttpError::TooManyRedirects(_) | HttpError::Timeout | HttpError::Cancelled => {}
    }
}

fn redact_draft_error(error: &mut DraftError, redactions: &RedactionSet) {
    match error {
        DraftError::Variable(error) => redact_variable_error(error, redactions),
        DraftError::UnsupportedBody(value)
        | DraftError::InvalidBody(value)
        | DraftError::UnsupportedParam(value)
        | DraftError::UnsupportedAuth(value)
        | DraftError::InvalidAuth(value) => *value = redact(value, &redactions.values),
        DraftError::InvalidJson { message, .. } => *message = redact(message, &redactions.values),
        DraftError::MissingMethod | DraftError::MissingUrl | DraftError::MissingBodyData => {}
    }
}

fn redact_variable_error(error: &mut crate::variables::VariableError, redactions: &RedactionSet) {
    match error {
        crate::variables::VariableError::Missing { name }
        | crate::variables::VariableError::NotScalar { name } => {
            *name = redact(name, &redactions.values)
        }
        crate::variables::VariableError::Cycle { chain } => {
            *chain = redact(chain, &redactions.values)
        }
        crate::variables::VariableError::DepthExceeded { .. } => {}
    }
}

fn lock_chain(chain: &Chain) -> MutexGuard<'_, ChainState> {
    chain.lock().unwrap_or_else(|error| error.into_inner())
}

fn lock_draft(draft: &Arc<Mutex<RequestDraft>>) -> MutexGuard<'_, RequestDraft> {
    draft.lock().unwrap_or_else(|error| error.into_inner())
}

fn lock_variables(variables: &Arc<Mutex<VariableContext>>) -> MutexGuard<'_, VariableContext> {
    variables.lock().unwrap_or_else(|error| error.into_inner())
}
