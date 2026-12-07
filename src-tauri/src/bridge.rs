use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;

use crate::cancel::CancellationToken;
use crate::collection::{
    Collection, Diagnostic, Environment, Header, Item, Param, Request, RequestStatus, Script,
    ScriptStage, Variable,
};
use crate::execution::{ExecutionError, ExecutionResult, Executor};
use crate::logs::HistoryStatus;
use crate::private::{KeychainBackend, PrivateStore};
use crate::scheduler::{ExecutionScheduler, MAX_ACTIVE};
use crate::script::{ScriptLog, ScriptOptions};
use crate::variables::VariableContext;

#[derive(Default)]
pub struct AppState {
    inner: Arc<Mutex<Option<Arc<Workspace>>>>,
}

impl AppState {
    fn workspace(&self) -> Result<Arc<Workspace>, String> {
        self.inner
            .lock()
            .map_err(|_| "application state lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "no collection is open".to_string())
    }
}

struct Workspace {
    collections: Vec<Arc<Loaded>>,
}

impl Workspace {
    fn collection(&self, root: &str) -> Result<Arc<Loaded>, String> {
        let requested = PathBuf::from(root);
        let canonical = std::fs::canonicalize(&requested).ok();
        self.collections
            .iter()
            .find(|loaded| {
                loaded.path == requested || canonical.as_deref() == Some(loaded.path.as_path())
            })
            .cloned()
            .ok_or_else(|| format!("collection `{root}` is not open"))
    }
}

struct Loaded {
    collection: Collection,
    path: PathBuf,
    active: Arc<Semaphore>,
    schedulers: Mutex<HashMap<String, ExecutionScheduler>>,
    executions: Mutex<HashMap<u64, CancellationToken>>,
    private: PrivateStore<KeychainBackend>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceView {
    pub collections: Vec<CollectionView>,
    pub failures: Vec<OpenFailureView>,
}

#[derive(Debug, Serialize)]
pub struct OpenFailureView {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct CollectionView {
    pub name: Option<String>,
    pub version: Option<String>,
    pub root: String,
    pub environments: Vec<EnvironmentView>,
    pub items: Vec<ItemView>,
    pub diagnostics: Vec<DiagnosticView>,
}

#[derive(Debug, Serialize)]
pub struct EnvironmentView {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Serialize)]
pub struct ItemView {
    pub kind: String,
    pub id: Option<String>,
    pub name: String,
    pub path: String,
    pub status: Option<String>,
    pub reason: Option<String>,
    pub children: Vec<ItemView>,
}

#[derive(Debug, Serialize)]
pub struct RequestView {
    pub id: String,
    pub name: String,
    pub path: String,
    pub method: Option<String>,
    pub url: Option<String>,
    pub headers: Vec<HeaderView>,
    pub params: Vec<ParamView>,
    pub body: Option<Value>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
    pub variables: Vec<VariableView>,
    pub scripts: Vec<ScriptView>,
    pub status: String,
    pub diagnostics: Vec<DiagnosticView>,
    pub raw: Value,
    pub source: String,
    pub hash: String,
}

#[derive(Debug, Serialize)]
pub struct HeaderView {
    pub name: String,
    pub value: String,
    pub disabled: bool,
}

#[derive(Debug, Serialize)]
pub struct ParamView {
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub disabled: bool,
}

#[derive(Debug, Serialize)]
pub struct VariableView {
    pub name: String,
    pub value: Option<Value>,
    pub value_type: Option<String>,
    pub disabled: bool,
    pub secret: bool,
}

#[derive(Debug, Serialize)]
pub struct ScriptView {
    pub stage: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct DiagnosticView {
    pub path: String,
    pub field: Option<String>,
    pub kind: String,
    pub message: String,
    pub blocks_execution: bool,
}

#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub execution_id: u64,
}

#[derive(Debug, Serialize)]
pub struct SaveResponse {
    pub hash: String,
}

#[derive(Debug, Deserialize)]
pub struct RequestDraftInput {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<HeaderInput>,
    #[serde(default)]
    pub params: Vec<ParamInput>,
    pub body_type: Option<String>,
    pub body_data: Option<String>,
    pub before_script: Option<String>,
    pub after_script: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HeaderInput {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct ParamInput {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExecutionEventView {
    pub execution_id: u64,
    pub request_id: String,
    pub status: String,
    pub logs: Vec<LogView>,
    pub response: Option<ResponseView>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogView {
    pub level: String,
    pub message: String,
    pub timestamp_millis: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResponseView {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub duration_ms: u64,
    pub truncated: bool,
    pub original_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub chain_id: u64,
    pub request_id: String,
    pub key: String,
    pub status: String,
    pub log_count: usize,
    pub duration_ms: u64,
}

#[tauri::command]
pub async fn open_collection(
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<WorkspaceView, String> {
    let roots =
        crate::collection::discover_collection_roots(&path).map_err(|error| error.to_string())?;
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    let (collections, failures) = load_workspace(roots, &app_data);

    if collections.is_empty() {
        let details = failures
            .iter()
            .map(|failure| format!("{}: {}", failure.path, failure.error))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("没有可打开的集合。{details}"));
    }

    let views = collections
        .iter()
        .map(|loaded| collection_view(&loaded.collection))
        .collect();
    *state
        .inner
        .lock()
        .map_err(|_| "application state lock poisoned".to_string())? =
        Some(Arc::new(Workspace { collections }));
    Ok(WorkspaceView {
        collections: views,
        failures,
    })
}

fn load_workspace(
    roots: Vec<PathBuf>,
    app_data: &std::path::Path,
) -> (Vec<Arc<Loaded>>, Vec<OpenFailureView>) {
    let active = Arc::new(Semaphore::new(MAX_ACTIVE));
    let mut collections = Vec::new();
    let mut failures = Vec::new();

    for root in roots {
        let collection = match crate::collection::load_collection(&root) {
            Ok(collection) => collection,
            Err(error) => {
                failures.push(OpenFailureView {
                    path: root.display().to_string(),
                    error: error.to_string(),
                });
                continue;
            }
        };
        let root = collection.root.clone();
        let private = match PrivateStore::new(app_data, &root, KeychainBackend) {
            Ok(private) => private,
            Err(error) => {
                failures.push(OpenFailureView {
                    path: root.display().to_string(),
                    error,
                });
                continue;
            }
        };
        collections.push(Arc::new(Loaded {
            collection,
            path: root,
            active: active.clone(),
            schedulers: Mutex::new(HashMap::new()),
            executions: Mutex::new(HashMap::new()),
            private,
        }));
    }

    (collections, failures)
}

#[tauri::command]
pub fn save_request(
    collection_root: String,
    request_id: String,
    source: String,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<SaveResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let request = loaded
        .collection
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?;
    let hash =
        crate::collection::save_request_source(&request.path, &source, expected_hash.as_deref())
            .map_err(|error| error.to_string())?;
    Ok(SaveResponse { hash })
}

#[tauri::command]
pub fn save_environment(
    collection_root: String,
    environment: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let environment_record = loaded
        .collection
        .environments
        .iter()
        .find(|candidate| candidate.name == environment)
        .ok_or_else(|| format!("environment `{environment}` was not found"))?;
    let key = format!("{}::{}", loaded.path.display(), environment);
    let scheduler = loaded
        .schedulers
        .lock()
        .map_err(|_| "scheduler state lock poisoned".to_string())?
        .get(&key)
        .cloned()
        .ok_or_else(|| "environment has not been used yet".to_string())?;
    let context = scheduler
        .environment_state(&key)
        .ok_or_else(|| "environment has no variables to save".to_string())?;

    let mut values = BTreeMap::new();
    for (name, value) in &context.environment_private {
        values.insert(name.clone(), value.clone());
    }
    for (name, value) in &context.environment_session {
        values.insert(name.clone(), value.clone());
    }
    let secret_names: Vec<String> = environment_record
        .variables
        .iter()
        .filter(|variable| variable.secret)
        .map(|variable| variable.name.clone())
        .collect();
    loaded.private.save(&environment, &values, &secret_names)
}

#[tauri::command]
pub fn refresh_request(
    collection_root: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<RequestView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let fresh =
        crate::collection::load_collection(&loaded.path).map_err(|error| error.to_string())?;
    let request = fresh
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?;
    let schedulers = loaded
        .schedulers
        .lock()
        .map_err(|_| "scheduler state lock poisoned".to_string())?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for scheduler in schedulers {
        scheduler.replace_collection(&fresh);
    }
    Ok(request_view(request))
}

#[tauri::command]
pub fn get_request(
    collection_root: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<RequestView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let request = loaded
        .collection
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?;
    Ok(request_view(request))
}

#[tauri::command]
pub async fn send_request(
    collection_root: String,
    draft: RequestDraftInput,
    environment: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<SendResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let fresh =
        crate::collection::load_collection(&loaded.path).map_err(|error| error.to_string())?;
    let environment_record = if environment.is_empty() {
        None
    } else {
        Some(
            fresh
                .environments
                .iter()
                .find(|candidate| candidate.name == environment)
                .cloned()
                .ok_or_else(|| format!("environment `{environment}` was not found"))?,
        )
    };

    let request_id = draft.id.clone();
    let base = fresh
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?
        .clone();
    if base.status == RequestStatus::Blocked {
        let details = base
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.blocks_execution)
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "request is blocked by unsupported configuration: {details}"
        ));
    }
    let body = match draft.body_type.as_deref() {
        None | Some("") | Some("none") => None,
        Some("json" | "text") => Some(json!({
            "type": draft.body_type,
            "data": draft.body_data.clone().unwrap_or_default(),
        })),
        Some(kind @ ("form-urlencoded" | "multipart-form" | "file")) => {
            let source = draft.body_data.clone().unwrap_or_default();
            let data: Value = serde_json::from_str(&source)
                .map_err(|error| format!("请求体 JSON 无效: {error}"))?;
            Some(json!({ "type": kind, "data": data }))
        }
        Some(other) => Some(json!({
            "type": other,
            "data": draft.body_data.clone().unwrap_or_default(),
        })),
    };
    let mut scripts = Vec::new();
    if let Some(code) = draft.before_script.filter(|code| !code.trim().is_empty()) {
        scripts.push(Script {
            stage: ScriptStage::BeforeRequest,
            code,
        });
    }
    if let Some(code) = draft.after_script.filter(|code| !code.trim().is_empty()) {
        scripts.push(Script {
            stage: ScriptStage::AfterResponse,
            code,
        });
    }
    let request = Request {
        id: request_id.clone(),
        name: if draft.name.is_empty() {
            base.name.clone()
        } else {
            draft.name.clone()
        },
        path: base.path.clone(),
        method: Some(draft.method.clone()),
        url: Some(draft.url.clone()),
        headers: draft
            .headers
            .iter()
            .map(|header| Header {
                name: header.name.clone(),
                value: header.value.clone(),
                disabled: header.disabled,
            })
            .collect(),
        params: draft
            .params
            .iter()
            .map(|param| Param {
                name: param.name.clone(),
                value: param.value.clone(),
                kind: Some("query".to_string()),
                disabled: param.disabled,
            })
            .collect(),
        body,
        auth: base.auth.clone(),
        settings: base.settings.clone(),
        variables: base.variables.clone(),
        scripts,
        status: RequestStatus::Executable,
        diagnostics: Vec::new(),
        raw: base.raw.clone(),
        source: base.source.clone(),
        source_hash: base.source_hash.clone(),
    };
    let mut variables =
        VariableContext::from_collection(&fresh, environment_record.as_ref(), &request);
    let secret_names: Vec<String> = environment_record
        .as_ref()
        .map(|environment| {
            environment
                .variables
                .iter()
                .filter(|variable| variable.secret)
                .map(|variable| variable.name.clone())
                .collect()
        })
        .unwrap_or_default();
    if !environment.is_empty() {
        let saved = loaded.private.load(&environment, &secret_names)?;
        for (name, value) in saved {
            variables.environment_private.insert(name, value);
        }
    }
    let initial_redactions = redactions_for(&secret_names, &variables);
    let key = format!("{}::{}", loaded.path.display(), environment);

    let scheduler = {
        let mut schedulers = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?;
        if !schedulers.contains_key(&key) {
            let executor = Executor::new(
                fresh.clone(),
                environment_record.clone(),
                ScriptOptions::default(),
                tokio::runtime::Handle::current(),
            )
            .map_err(|error| error.to_string())?;
            schedulers.insert(
                key.clone(),
                ExecutionScheduler::with_semaphore(executor, loaded.active.clone()),
            );
        }
        schedulers
            .get(&key)
            .cloned()
            .ok_or_else(|| "scheduler was not created".to_string())?
    };

    scheduler.replace_context(&fresh, environment_record);
    scheduler.ensure_environment_state(key.clone(), variables.clone());
    let handle = scheduler
        .submit_request_stateful(key, request, variables)
        .map_err(|error| error.to_string())?;
    let execution_id = handle.id;
    let cancel = handle.cancel_token();
    loaded
        .executions
        .lock()
        .map_err(|_| "execution state lock poisoned".to_string())?
        .insert(execution_id, cancel);

    let app_handle = app.clone();
    let loaded_for_task = loaded.clone();
    let secret_names_for_task = secret_names.clone();
    tauri::async_runtime::spawn(async move {
        let result = handle.wait().await;
        let mut redactions = initial_redactions;
        if let Some(variables) = result_variables(&result) {
            redactions.extend(redactions_for(&secret_names_for_task, variables));
        }
        redactions.sort();
        redactions.dedup();
        let event = execution_event(execution_id, &request_id, result, &redactions);
        let _ = app_handle.emit("execution-event", event);
        if let Ok(mut executions) = loaded_for_task.executions.lock() {
            executions.remove(&execution_id);
        }
    });

    Ok(SendResponse { execution_id })
}

#[tauri::command]
pub fn cancel_execution(execution_id: u64, state: State<'_, AppState>) -> Result<bool, String> {
    let workspace = state.workspace()?;
    for loaded in &workspace.collections {
        let cancel = loaded
            .executions
            .lock()
            .map_err(|_| "execution state lock poisoned".to_string())?
            .get(&execution_id)
            .cloned();
        if let Some(cancel) = cancel {
            cancel.cancel();
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
pub fn get_history(state: State<'_, AppState>) -> Result<Vec<HistoryView>, String> {
    let workspace = state.workspace()?;
    let mut history = Vec::new();
    for loaded in &workspace.collections {
        let schedulers = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for scheduler in schedulers {
            let logs = scheduler.logs();
            let logs = logs
                .lock()
                .map_err(|_| "log state lock poisoned".to_string())?;
            for entry in logs.history() {
                history.push(HistoryView {
                    chain_id: entry.chain_id,
                    request_id: entry.request_id.clone(),
                    key: entry.key.clone(),
                    status: history_status(entry.status),
                    log_count: entry.log_count,
                    duration_ms: entry.duration_ms,
                });
            }
        }
    }
    history.sort_by_key(|entry| entry.chain_id);
    Ok(history)
}

fn collection_view(collection: &Collection) -> CollectionView {
    CollectionView {
        name: collection.info.name.clone(),
        version: collection.info.version.clone(),
        root: collection.root.display().to_string(),
        environments: collection
            .environments
            .iter()
            .map(environment_view)
            .collect(),
        items: collection
            .items
            .iter()
            .map(|item| item_view(collection, item))
            .collect(),
        diagnostics: collection
            .diagnostics()
            .iter()
            .map(diagnostic_view)
            .collect(),
    }
}

fn environment_view(environment: &Environment) -> EnvironmentView {
    EnvironmentView {
        name: environment.name.clone(),
        path: environment.path.display().to_string(),
    }
}

fn item_view(collection: &Collection, item: &Item) -> ItemView {
    match item {
        Item::Folder(folder) => ItemView {
            kind: "folder".to_string(),
            id: None,
            name: folder.name.clone(),
            path: folder.relative_path.clone(),
            status: None,
            reason: None,
            children: folder
                .items
                .iter()
                .map(|child| item_view(collection, child))
                .collect(),
        },
        Item::Request(reference) => {
            let status = collection
                .requests
                .get(&reference.id)
                .map(|request| request_status(request.status))
                .unwrap_or("blocked")
                .to_string();
            ItemView {
                kind: "request".to_string(),
                id: Some(reference.id.clone()),
                name: reference.name.clone(),
                path: reference.path.display().to_string(),
                status: Some(status),
                reason: None,
                children: Vec::new(),
            }
        }
        Item::Unsupported(item) => ItemView {
            kind: "unsupported".to_string(),
            id: None,
            name: item.name.clone(),
            path: item.path.display().to_string(),
            status: Some("blocked".to_string()),
            reason: Some(item.reason.clone()),
            children: Vec::new(),
        },
    }
}

fn request_view(request: &Request) -> RequestView {
    RequestView {
        id: request.id.clone(),
        name: request.name.clone(),
        path: request.path.display().to_string(),
        method: request.method.clone(),
        url: request.url.clone(),
        headers: request.headers.iter().map(header_view).collect(),
        params: request.params.iter().map(param_view).collect(),
        body: request.body.clone(),
        auth: request.auth.clone(),
        settings: request.settings.clone(),
        variables: request.variables.iter().map(variable_view).collect(),
        scripts: request.scripts.iter().map(script_view).collect(),
        status: request_status(request.status).to_string(),
        diagnostics: request.diagnostics.iter().map(diagnostic_view).collect(),
        raw: request.raw.clone(),
        source: request.source.clone(),
        hash: request.source_hash.clone(),
    }
}

fn header_view(header: &Header) -> HeaderView {
    HeaderView {
        name: header.name.clone(),
        value: header.value.clone(),
        disabled: header.disabled,
    }
}

fn param_view(param: &Param) -> ParamView {
    ParamView {
        name: param.name.clone(),
        value: param.value.clone(),
        kind: param.kind.clone(),
        disabled: param.disabled,
    }
}

fn variable_view(variable: &Variable) -> VariableView {
    VariableView {
        name: variable.name.clone(),
        value: variable.value.clone(),
        value_type: variable.value_type.clone(),
        disabled: variable.disabled,
        secret: variable.secret,
    }
}

fn script_view(script: &Script) -> ScriptView {
    ScriptView {
        stage: script_stage(script.stage.clone()),
        code: script.code.clone(),
    }
}

fn diagnostic_view(diagnostic: &Diagnostic) -> DiagnosticView {
    DiagnosticView {
        path: diagnostic.path.display().to_string(),
        field: diagnostic.field.clone(),
        kind: format!("{:?}", diagnostic.kind),
        message: diagnostic.message.clone(),
        blocks_execution: diagnostic.blocks_execution,
    }
}

fn request_status(status: RequestStatus) -> &'static str {
    match status {
        RequestStatus::Executable => "executable",
        RequestStatus::Blocked => "blocked",
    }
}

fn script_stage(stage: ScriptStage) -> String {
    match stage {
        ScriptStage::BeforeRequest => "before-request".to_string(),
        ScriptStage::AfterResponse => "after-response".to_string(),
        ScriptStage::Unsupported(stage) => stage,
    }
}

fn history_status(status: HistoryStatus) -> String {
    match status {
        HistoryStatus::Finished => "finished",
        HistoryStatus::Failed => "failed",
        HistoryStatus::Cancelled => "cancelled",
    }
    .to_string()
}

fn log_view(log: &ScriptLog, secrets: &[String]) -> LogView {
    LogView {
        level: format!("{:?}", log.level).to_lowercase(),
        message: redact(&log.message, secrets),
        timestamp_millis: log.timestamp_millis,
    }
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut redacted = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            redacted = redacted.replace(secret, "***");
        }
    }
    redacted
}

fn redactions_for(secret_names: &[String], variables: &VariableContext) -> Vec<String> {
    secret_names
        .iter()
        .flat_map(|name| {
            [
                &variables.environment_session,
                &variables.environment_private,
                &variables.environment_file,
                &variables.request_file,
                &variables.collection_defaults,
            ]
            .into_iter()
            .filter_map(|layer| layer.get(name))
            .map(value_to_string)
        })
        .collect()
}

fn result_variables(result: &Result<ExecutionResult, ExecutionError>) -> Option<&VariableContext> {
    match result {
        Ok(execution) => Some(&execution.variables),
        Err(ExecutionError::Script(failure)) => Some(&failure.outcome.variables),
        Err(ExecutionError::AfterScript { failure, .. }) => Some(&failure.outcome.variables),
        Err(ExecutionError::WithVariables { variables, .. }) => Some(variables.as_ref()),
        Err(_) => None,
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization" | "cookie" | "set-cookie" | "proxy-authorization"
    )
}

fn response_view(response: &crate::http::HttpResponse) -> ResponseView {
    const PREVIEW_LIMIT: usize = 2 * 1024 * 1024;
    let truncated = response.truncated || response.body.len() > PREVIEW_LIMIT;
    let preview = if response.body.len() > PREVIEW_LIMIT {
        &response.body[..PREVIEW_LIMIT]
    } else {
        &response.body
    };
    ResponseView {
        status: response.status,
        headers: response
            .headers
            .iter()
            .map(|(name, value)| {
                if sensitive_header(name) {
                    (name.clone(), "***".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect(),
        body: String::from_utf8_lossy(preview).to_string(),
        duration_ms: response.duration.as_millis() as u64,
        truncated,
        original_bytes: response.body.len(),
    }
}

fn execution_event(
    execution_id: u64,
    request_id: &str,
    result: Result<ExecutionResult, ExecutionError>,
    secrets: &[String],
) -> ExecutionEventView {
    match result {
        Ok(execution) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "finished".to_string(),
            logs: execution
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: Some(response_view(&execution.response)),
            error: None,
        },
        Err(ExecutionError::Script(failure)) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: failure
                .outcome
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: None,
            error: Some(redact(&failure.message, secrets)),
        },
        Err(ExecutionError::AfterScript { failure, response }) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: failure
                .outcome
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: Some(response_view(&response)),
            error: Some(redact(&failure.message, secrets)),
        },
        Err(ExecutionError::Cancelled { response }) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "cancelled".to_string(),
            logs: Vec::new(),
            response: response.as_deref().map(response_view),
            error: None,
        },
        Err(error) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: Vec::new(),
            response: None,
            error: Some(redact(&error.to_string(), secrets)),
        },
    }
}

#[tauri::command]
pub async fn read_postman_native_git_source(
    path: String,
) -> Result<crate::postman_native::PostmanNativeSourceView, String> {
    tokio::task::spawn_blocking(move || {
        crate::postman_native::read_postman_native_git_source(path)
    })
    .await
    .map_err(|_| "failed to join Postman directory scan".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn write_collection(parent: &Path, name: &str) -> PathBuf {
        let root = parent.join(name);
        fs::create_dir_all(&root).expect("create collection dir");
        fs::write(
            root.join("opencollection.yml"),
            format!("opencollection: 1.0.0\ninfo:\n  name: {name}\n"),
        )
        .expect("write root file");
        root
    }

    #[test]
    fn workspace_loading_isolates_broken_collections() {
        let directory = tempfile::tempdir().expect("tempdir");
        let app_data = directory.path().join("app-data");
        fs::create_dir_all(&app_data).expect("app data");
        write_collection(directory.path(), "Alpha");
        write_collection(directory.path(), "Beta");
        let broken = directory.path().join("Broken");
        fs::create_dir_all(&broken).expect("broken dir");
        fs::write(broken.join("opencollection.yml"), "info: [").expect("broken root");

        let roots =
            crate::collection::discover_collection_roots(directory.path()).expect("discover");
        let (loaded, failures) = load_workspace(roots, &app_data);

        assert_eq!(loaded.len(), 2);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].path.ends_with("Broken"));
        let names: Vec<String> = loaded
            .iter()
            .map(|entry| entry.collection.info.name.clone().unwrap())
            .collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);
        assert!(loaded.iter().all(|entry| entry.path.is_absolute()));
    }
}
