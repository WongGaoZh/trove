use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Error as JsError, Function, Promise, Runtime,
};
use serde_json::Value;

use crate::cancel::CancellationToken;
use crate::collection::{Script, ScriptStage};
use crate::variables::VariableContext;

pub const DEFAULT_BUDGET: Duration = Duration::from_secs(5);
pub const DEFAULT_MEMORY_LIMIT: usize = 32 * 1024 * 1024;
pub const MAX_SCRIPT_LOG_ENTRIES: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptOptions {
    pub budget: Duration,
    pub memory_limit_bytes: usize,
}

impl Default for ScriptOptions {
    fn default() -> Self {
        Self {
            budget: DEFAULT_BUDGET,
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptPhase {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptOrigin {
    Collection,
    Request,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptErrorKind {
    Timeout,
    Cancelled,
    Memory,
    Exception,
    Panic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptLogLevel {
    Log,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptLog {
    pub level: ScriptLogLevel,
    pub message: String,
    pub timestamp_millis: u64,
}

#[derive(Debug, Clone)]
pub struct ScriptOutcome {
    pub variables: VariableContext,
    pub logs: Vec<ScriptLog>,
}

#[derive(Debug, Clone)]
pub struct ScriptFailure {
    pub phase: ScriptPhase,
    pub origin: ScriptOrigin,
    pub index: usize,
    pub kind: ScriptErrorKind,
    pub message: String,
    pub stack: Option<String>,
    pub outcome: Box<ScriptOutcome>,
}

impl std::fmt::Display for ScriptFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{:?} {:?} script {} failed: {}",
            self.phase, self.origin, self.index, self.message
        )
    }
}

impl std::error::Error for ScriptFailure {}

#[derive(Debug, Clone)]
pub struct ScriptResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub json: bool,
    pub truncated: bool,
}

impl ScriptResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json_string(&self) -> String {
        serde_json::json!({
            "status": self.status,
            "headers": self.headers,
            "body": self.text(),
            "json": self.json,
            "truncated": self.truncated,
        })
        .to_string()
    }

    pub fn metadata_json_string(&self) -> String {
        serde_json::json!({
            "status": self.status,
            "headers": self.headers,
            "json": self.json,
            "truncated": self.truncated,
            "hasBody": !self.body.is_empty(),
        })
        .to_string()
    }
}

/// Host capabilities exposed to `bru.runRequest`, `req` and `res`.
///
/// Implementations may block while executing a child request; the script engine
/// pauses the parent budget for the duration of the call.
pub trait ScriptHost: Send + Sync {
    fn request_path(&self) -> String {
        String::new()
    }

    fn request_url(&self) -> String {
        String::new()
    }

    fn request_headers(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Name of the environment selected for this execution; empty when none.
    fn environment_name(&self) -> String {
        String::new()
    }

    fn set_request_header(&self, _name: &str, _value: &str) -> Result<(), String> {
        Err("request header editing is not available in this context".to_string())
    }

    fn response(&self) -> Option<ScriptResponse> {
        None
    }

    fn run_request(&self, _path: &str) -> Result<ScriptResponse, String>;
}

struct EmptyHost;

impl ScriptHost for EmptyHost {
    fn run_request(&self, _path: &str) -> Result<ScriptResponse, String> {
        Err("bru.runRequest is not available in this context".to_string())
    }
}

/// Run collection and request scripts for one lifecycle phase.
///
/// Before-request order is collection then request. After-response order is
/// request then collection, matching the execution model in the specification.
/// Each script gets a fresh runtime; request variables are carried between them.
pub fn run_phase(
    collection_scripts: &[Script],
    request_scripts: &[Script],
    phase: ScriptPhase,
    variables: VariableContext,
    options: ScriptOptions,
) -> Result<ScriptOutcome, ScriptFailure> {
    run_phase_with_host(
        collection_scripts,
        request_scripts,
        phase,
        Arc::new(Mutex::new(variables)),
        options,
        Arc::new(EmptyHost),
        CancellationToken::new(),
    )
}

/// Run a phase with a shared variable context and host bridge.
///
/// The caller keeps the `Arc` so that a child request executed through
/// `bru.runRequest` can merge its environment updates back before the parent
/// script resumes.
pub fn run_phase_with_host(
    collection_scripts: &[Script],
    request_scripts: &[Script],
    phase: ScriptPhase,
    variables: Arc<Mutex<VariableContext>>,
    options: ScriptOptions,
    host: Arc<dyn ScriptHost>,
    cancel: CancellationToken,
) -> Result<ScriptOutcome, ScriptFailure> {
    let stage = match phase {
        ScriptPhase::Before => ScriptStage::BeforeRequest,
        ScriptPhase::After => ScriptStage::AfterResponse,
    };

    let mut selected: Vec<(ScriptOrigin, &Script)> = Vec::new();
    if phase == ScriptPhase::Before {
        selected.extend(
            collection_scripts
                .iter()
                .filter(|script| script.stage == stage)
                .map(|script| (ScriptOrigin::Collection, script)),
        );
        selected.extend(
            request_scripts
                .iter()
                .filter(|script| script.stage == stage)
                .map(|script| (ScriptOrigin::Request, script)),
        );
    } else {
        selected.extend(
            request_scripts
                .iter()
                .filter(|script| script.stage == stage)
                .map(|script| (ScriptOrigin::Request, script)),
        );
        selected.extend(
            collection_scripts
                .iter()
                .filter(|script| script.stage == stage)
                .map(|script| (ScriptOrigin::Collection, script)),
        );
    }

    let mut logs = Vec::new();

    for (index, (origin, script)) in selected.iter().enumerate() {
        let result = run_one(
            &script.code,
            variables.clone(),
            options,
            host.clone(),
            cancel.clone(),
        );
        logs.extend(result.logs);

        if cancel.is_cancelled() {
            return Err(ScriptFailure {
                phase,
                origin: *origin,
                index,
                kind: ScriptErrorKind::Cancelled,
                message: "script cancelled".to_string(),
                stack: None,
                outcome: Box::new(ScriptOutcome {
                    variables: lock_variables(&variables),
                    logs,
                }),
            });
        }

        if let Some((kind, message, stack)) = result.error {
            return Err(ScriptFailure {
                phase,
                origin: *origin,
                index,
                kind,
                message,
                stack,
                outcome: Box::new(ScriptOutcome {
                    variables: lock_variables(&variables),
                    logs,
                }),
            });
        }
    }

    Ok(ScriptOutcome {
        variables: lock_variables(&variables),
        logs,
    })
}

struct ScriptRunResult {
    logs: Vec<ScriptLog>,
    error: Option<(ScriptErrorKind, String, Option<String>)>,
}

fn run_one(
    code: &str,
    variables: Arc<Mutex<VariableContext>>,
    options: ScriptOptions,
    host: Arc<dyn ScriptHost>,
    cancel: CancellationToken,
) -> ScriptRunResult {
    if code.trim().is_empty() {
        return ScriptRunResult {
            logs: Vec::new(),
            error: None,
        };
    }

    let code = code.to_string();
    let handle =
        std::thread::spawn(move || run_in_runtime(&code, variables, options, host, cancel));

    match handle.join() {
        Ok(result) => result,
        Err(_) => ScriptRunResult {
            logs: Vec::new(),
            error: Some((
                ScriptErrorKind::Panic,
                "script worker thread panicked".to_string(),
                None,
            )),
        },
    }
}

fn run_in_runtime(
    code: &str,
    variables: Arc<Mutex<VariableContext>>,
    options: ScriptOptions,
    host: Arc<dyn ScriptHost>,
    cancel: CancellationToken,
) -> ScriptRunResult {
    let logs = Arc::new(Mutex::new(Vec::new()));
    let interrupted = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));

    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            return ScriptRunResult {
                logs: Vec::new(),
                error: Some((ScriptErrorKind::Memory, error.to_string(), None)),
            };
        }
    };
    runtime.set_memory_limit(options.memory_limit_bytes);
    {
        let interrupted = interrupted.clone();
        let cancel_handler = cancel.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            interrupted.load(Ordering::Relaxed) || cancel_handler.is_cancelled()
        })));
    }

    let watchdog_interrupted = interrupted.clone();
    let watchdog_paused = paused.clone();
    let watchdog_finished = finished.clone();
    let budget = options.budget;
    std::thread::spawn(move || {
        let tick = Duration::from_millis(5);
        let mut elapsed = Duration::ZERO;
        while elapsed < budget {
            std::thread::sleep(tick);
            if watchdog_finished.load(Ordering::Relaxed) {
                return;
            }
            if !watchdog_paused.load(Ordering::Relaxed) {
                elapsed += tick;
            }
        }
        if !watchdog_finished.load(Ordering::Relaxed) {
            watchdog_interrupted.store(true, Ordering::Relaxed);
        }
    });

    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(error) => {
            finished.store(true, Ordering::Relaxed);
            return ScriptRunResult {
                logs: Vec::new(),
                error: Some((ScriptErrorKind::Memory, error.to_string(), None)),
            };
        }
    };

    let run_error = context.with(|ctx| {
        let result = run_script(&ctx, code, &variables, &logs, &host, &paused, &cancel);
        result.catch(&ctx).err().map(|error| {
            classify_error(
                &error,
                interrupted.load(Ordering::Relaxed),
                cancel.is_cancelled(),
            )
        })
    });
    finished.store(true, Ordering::Relaxed);

    ScriptRunResult {
        logs: logs.lock().map(|logs| logs.clone()).unwrap_or_default(),
        error: run_error,
    }
}

fn run_script<'js>(
    ctx: &Ctx<'js>,
    code: &str,
    variables: &Arc<Mutex<VariableContext>>,
    logs: &Arc<Mutex<Vec<ScriptLog>>>,
    host: &Arc<dyn ScriptHost>,
    paused: &Arc<AtomicBool>,
    cancel: &CancellationToken,
) -> rquickjs::Result<()> {
    install_api(ctx, variables, logs, host, paused, cancel)?;
    ctx.eval::<(), _>(PRELUDE)?;
    let wrapped = format!("(async () => {{\n{code}\n}})()");
    let promise: Promise<'js> = ctx.eval(wrapped)?;
    promise.finish::<()>()?;
    Ok(())
}

fn install_api<'js>(
    ctx: &Ctx<'js>,
    variables: &Arc<Mutex<VariableContext>>,
    logs: &Arc<Mutex<Vec<ScriptLog>>>,
    host: &Arc<dyn ScriptHost>,
    paused: &Arc<AtomicBool>,
    cancel: &CancellationToken,
) -> rquickjs::Result<()> {
    let globals = ctx.globals();

    let log_variables = logs.clone();
    globals.set(
        "__hostLog",
        Function::new(ctx.clone(), move |level: String, message: String| {
            let level = match level.as_str() {
                "info" => ScriptLogLevel::Info,
                "warn" => ScriptLogLevel::Warn,
                "error" => ScriptLogLevel::Error,
                _ => ScriptLogLevel::Log,
            };
            if let Ok(mut logs) = log_variables.lock() {
                if logs.len() + 1 < MAX_SCRIPT_LOG_ENTRIES {
                    logs.push(ScriptLog {
                        level,
                        message,
                        timestamp_millis: now_millis(),
                    });
                } else if logs.len() + 1 == MAX_SCRIPT_LOG_ENTRIES {
                    logs.push(ScriptLog {
                        level: ScriptLogLevel::Warn,
                        message: "additional script logs omitted".to_string(),
                        timestamp_millis: now_millis(),
                    });
                }
            }
        })?,
    )?;

    let get_env_variables = variables.clone();
    globals.set(
        "__hostGetEnvVar",
        Function::new(ctx.clone(), move |name: String| -> Option<String> {
            let variables = get_env_variables.lock().ok()?;
            variables.get_env_var(&name).map(value_to_script_string)
        })?,
    )?;

    let set_env_variables = variables.clone();
    let set_env_cancel = cancel.clone();
    globals.set(
        "__hostSetEnvVar",
        Function::new(ctx.clone(), move |name: String, value: String| {
            if set_env_cancel.is_cancelled() {
                return;
            }
            if let Ok(mut variables) = set_env_variables.lock() {
                variables.set_env_var(name, Value::String(value));
            }
        })?,
    )?;

    let get_variables = variables.clone();
    globals.set(
        "__hostGetVar",
        Function::new(ctx.clone(), move |name: String| -> Option<String> {
            let variables = get_variables.lock().ok()?;
            variables.get_request_var(&name).map(value_to_script_string)
        })?,
    )?;

    let set_variables = variables.clone();
    let set_var_cancel = cancel.clone();
    globals.set(
        "__hostSetVar",
        Function::new(ctx.clone(), move |name: String, value: String| {
            if set_var_cancel.is_cancelled() {
                return;
            }
            if let Ok(mut variables) = set_variables.lock() {
                variables.set_request_var(name, Value::String(value));
            }
        })?,
    )?;

    let delete_variables = variables.clone();
    let delete_var_cancel = cancel.clone();
    globals.set(
        "__hostDeleteVar",
        Function::new(ctx.clone(), move |name: String| {
            if delete_var_cancel.is_cancelled() {
                return;
            }
            if let Ok(mut variables) = delete_variables.lock() {
                variables.request_temp.remove(&name);
            }
        })?,
    )?;

    let interpolate_variables = variables.clone();
    globals.set(
        "__hostInterpolate",
        Function::new(
            ctx.clone(),
            move |text: String| -> rquickjs::Result<String> {
                let variables = interpolate_variables.lock().map_err(|_| {
                    JsError::new_from_js_message("bru", "interpolate", "variable lock poisoned")
                })?;
                variables.interpolate(&text).map_err(|error| {
                    JsError::new_from_js_message("bru", "interpolate", error.to_string())
                })
            },
        )?,
    )?;

    let path_host = host.clone();
    globals.set(
        "__hostRequestPath",
        Function::new(ctx.clone(), move || -> String { path_host.request_path() })?,
    )?;

    let env_name_host = host.clone();
    globals.set(
        "__hostEnvName",
        Function::new(ctx.clone(), move || -> String {
            env_name_host.environment_name()
        })?,
    )?;

    let request_host = host.clone();
    globals.set(
        "__hostRequestJson",
        Function::new(ctx.clone(), move || -> String {
            serde_json::json!({
                "url": request_host.request_url(),
                "headers": request_host.request_headers(),
            })
            .to_string()
        })?,
    )?;

    let header_host = host.clone();
    globals.set(
        "__hostSetRequestHeader",
        Function::new(
            ctx.clone(),
            move |name: String, value: String| -> rquickjs::Result<()> {
                header_host
                    .set_request_header(&name, &value)
                    .map_err(|message| JsError::new_from_js_message("req", "setHeader", message))
            },
        )?,
    )?;

    let response_host = host.clone();
    globals.set(
        "__hostResponseJson",
        Function::new(ctx.clone(), move || -> Option<String> {
            response_host
                .response()
                .map(|response| response.metadata_json_string())
        })?,
    )?;

    let response_text_host = host.clone();
    globals.set(
        "__hostResponseText",
        Function::new(ctx.clone(), move || -> rquickjs::Result<String> {
            let response = response_text_host
                .response()
                .ok_or_else(|| JsError::new_from_js_message("res", "getText", "no response"))?;
            if response.truncated {
                return Err(JsError::new_from_js_message(
                    "res",
                    "getText",
                    "response body exceeds the 16 MiB script limit",
                ));
            }
            Ok(response.text())
        })?,
    )?;

    let run_host = host.clone();
    let run_paused = paused.clone();
    globals.set(
        "__hostRunRequest",
        Function::new(
            ctx.clone(),
            move |path: String| -> rquickjs::Result<String> {
                run_paused.store(true, Ordering::Relaxed);
                let _guard = PauseGuard(run_paused.clone());
                run_host
                    .run_request(&path)
                    .map(|response| response.json_string())
                    .map_err(|message| JsError::new_from_js_message("bru", "runRequest", message))
            },
        )?,
    )?;

    Ok(())
}

struct PauseGuard(Arc<AtomicBool>);

impl Drop for PauseGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn classify_error(
    error: &CaughtError<'_>,
    interrupted: bool,
    cancelled: bool,
) -> (ScriptErrorKind, String, Option<String>) {
    let (message, stack) = match error {
        CaughtError::Exception(exception) => (
            exception.message().unwrap_or_else(|| exception.to_string()),
            exception.stack(),
        ),
        CaughtError::Value(value) => (format!("{value:?}"), None),
        CaughtError::Error(error) => (error.to_string(), None),
    };

    if cancelled {
        return (ScriptErrorKind::Cancelled, message, stack);
    }
    if interrupted {
        return (ScriptErrorKind::Timeout, message, stack);
    }

    let lowered = message.to_lowercase();
    let memory = lowered.contains("out of memory")
        || lowered.contains("allocation")
        || matches!(error, CaughtError::Error(JsError::Allocation));
    let kind = if memory {
        ScriptErrorKind::Memory
    } else {
        ScriptErrorKind::Exception
    };
    (kind, message, stack)
}

fn lock_variables(variables: &Arc<Mutex<VariableContext>>) -> VariableContext {
    variables
        .lock()
        .map(|variables| variables.clone())
        .unwrap_or_default()
}

fn value_to_script_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Null => "null".to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| String::new())
        }
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

const PRELUDE: &str = r#"
const __scriptStringify = (value) => {
  if (typeof value === "string") return value;
  if (value === undefined) return "undefined";
  if (value === null) return "null";
  try { return JSON.stringify(value); } catch (_) { return String(value); }
};

const __headerValue = (headers, name) => {
  const lower = String(name).toLowerCase();
  const found = headers.find(([key]) => key.toLowerCase() === lower);
  return found ? found[1] : undefined;
};

const __headersObject = (headers) => {
  const result = {};
  headers.forEach(([name, value]) => {
    result[name] = value;
    const lower = String(name).toLowerCase();
    if (!(lower in result)) result[lower] = value;
  });
  return result;
};

const __makeResponse = (raw) => {
  const response = JSON.parse(raw);
  const assertFull = () => {
    if (response.truncated) {
      throw new Error("response body exceeds the 16 MiB script limit");
    }
  };
  response.getText = () => { assertFull(); return response.body; };
  response.getBody = () => {
    assertFull();
    if (response.json) {
      try { return JSON.parse(response.body); } catch (_) {}
    }
    return response.body;
  };
  response.getHeaders = () => response.headers;
  response.getHeader = (name) => __headerValue(response.headers, name);
  response.getStatus = () => response.status;
  return response;
};

const __makeScriptResponse = (raw) => {
  const response = JSON.parse(raw);
  response.getText = () => __hostResponseText();
  response.getBody = () => {
    const text = __hostResponseText();
    if (response.json) {
      try { return JSON.parse(text); } catch (_) {}
    }
    return text;
  };
  response.getHeaders = () => response.headers;
  response.getHeader = (name) => __headerValue(response.headers, name);
  response.getStatus = () => response.status;
  return response;
};

const __response = __hostResponseJson();
if (__response) {
  globalThis.res = __makeScriptResponse(__response);
}

const __request = JSON.parse(__hostRequestJson());
const __upsertRequestHeader = (name, value) => {
  __hostSetRequestHeader(String(name), String(value));
  __request.headers = JSON.parse(__hostRequestJson()).headers;
};

globalThis.req = {
  getUrl: () => __request.url,
  getHeaders: () => __headersObject(__request.headers),
  getHeader: (name) => __headerValue(__request.headers, name),
  setHeader: __upsertRequestHeader,
  headerList: {
    each: (callback) => __request.headers.forEach(([name, value]) => callback({ key: name, name, value })),
    upsert: __upsertRequestHeader,
  },
};

globalThis.console = {
  log: (...args) => __hostLog("log", args.map(__scriptStringify).join(" ")),
  debug: (...args) => __hostLog("debug", args.map(__scriptStringify).join(" ")),
  info: (...args) => __hostLog("info", args.map(__scriptStringify).join(" ")),
  warn: (...args) => __hostLog("warn", args.map(__scriptStringify).join(" ")),
  error: (...args) => __hostLog("error", args.map(__scriptStringify).join(" ")),
};

let __leafActive = false;
globalThis.bru = {
  getEnvVar: (name) => __hostGetEnvVar(String(name)),
  setEnvVar: (name, value) => __hostSetEnvVar(String(name), __scriptStringify(value)),
  getVar: (name) => __hostGetVar(String(name)),
  setVar: (name, value) => __hostSetVar(String(name), __scriptStringify(value)),
  deleteVar: (name) => __hostDeleteVar(String(name)),
  interpolate: (text) => __hostInterpolate(String(text)),
  getRequestPath: () => __hostRequestPath(),
  getEnvName: () => __hostEnvName(),
  runRequest: (path) => {
    if (__leafActive) {
      throw new Error("parallel bru.runRequest calls are not supported in one call chain");
    }
    __leafActive = true;
    let response;
    try {
      response = __makeResponse(__hostRunRequest(String(path)));
    } catch (error) {
      __leafActive = false;
      throw error;
    }
    return Promise.resolve(response).then(
      (value) => { __leafActive = false; return value; },
      (error) => { __leafActive = false; throw error; }
    );
  },
};
"#;
