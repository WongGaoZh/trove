use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rust_api_client_lib::collection::load_collection;
use rust_api_client_lib::execution::{ExecutionError, Executor};
use rust_api_client_lib::scheduler::{
    ExecutionScheduler, ExecutionStatus, MAX_QUEUED, SchedulerError,
};
use rust_api_client_lib::script::ScriptOptions;
use rust_api_client_lib::variables::VariableContext;
use serde_json::json;
use std::convert::Infallible;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;

#[derive(Default)]
struct ServerState {
    active: usize,
    max_active: usize,
    requests: usize,
}

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture dir");
    }
    fs::write(path, contents).expect("write fixture");
}

async fn handler(
    request: Request<Incoming>,
    state: Arc<Mutex<ServerState>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = request.uri().path().to_string();
    {
        let mut state = state.lock().expect("server state");
        state.active += 1;
        state.max_active = state.max_active.max(state.active);
        state.requests += 1;
    }

    let delay = if path == "/slow" { 400 } else { 100 };
    tokio::time::sleep(Duration::from_millis(delay)).await;

    {
        let mut state = state.lock().expect("server state");
        state.active -= 1;
    }

    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).to_string(),
            )
        })
        .collect();

    Ok(Response::builder()
        .status(200)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(&json!({"path": path, "headers": headers})).expect("json"),
        )))
        .expect("response"))
}

async fn spawn_server() -> (String, Arc<Mutex<ServerState>>) {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("address");
    let server_state = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let state = server_state.clone();
            tokio::spawn(async move {
                let service = service_fn(move |request| {
                    let state = state.clone();
                    async move { handler(request, state).await }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{address}"), state)
}

fn write_collection(root: &Path, base: &str) {
    write(
        root,
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info:
  name: Scheduler
config:
  environments:
    - name: dev
      variables: []
"#,
    );
    write(
        root,
        "work.yml",
        &r#"
info:
  name: Work
  type: http
http:
  method: GET
  url: "__BASE__/work"
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "slow.yml",
        &r#"
info:
  name: Slow
  type: http
http:
  method: GET
  url: "__BASE__/slow"
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "stateful.yml",
        &r#"
info:
  name: Stateful
  type: http
http:
  method: GET
  url: "__BASE__/slow"
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setEnvVar("token", "new");
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "commit.yml",
        &r#"
info:
  name: Commit
  type: http
http:
  method: GET
  url: "__BASE__/work"
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setEnvVar("token", "new");
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "parent.yml",
        &r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "__BASE__/work"
runtime:
  scripts:
    - type: before-request
      code: |
        await bru.runRequest("slow");
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "read-token.yml",
        &r#"
info:
  name: Read token
  type: http
http:
  method: GET
  url: "__BASE__/work"
  headers:
    - name: X-Token
      value: "{{token}}"
"#
        .replace("__BASE__", base),
    );
}

fn write_redaction_collection(root: &Path, base: &str) {
    write(
        root,
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info:
  name: Redaction scheduler
config:
  environments:
    - name: dev
      variables:
        - name: token
          value: initial-secret
          secret: true
"#,
    );
    write(
        root,
        "work.yml",
        &format!(
            "info:\n  name: Work\n  type: http\nhttp:\n  method: GET\n  url: \"{base}/work\"\n"
        ),
    );
    write(
        root,
        "normal.yml",
        &format!(
            r#"
info:
  name: Normal
  type: http
http:
  method: GET
  url: "{base}/work"
runtime:
  scripts:
    - type: before-request
      code: |
        console.log(bru.getEnvVar("token"));
        bru.setEnvVar("token", "updated-secret");
        console.log(bru.getEnvVar("token"));
"#
        ),
    );
    write(
        root,
        "failure.yml",
        &format!(
            r#"
info:
  name: Failure
  type: http
http:
  method: GET
  url: "{base}/work"
runtime:
  scripts:
    - type: before-request
      code: |
        console.log(bru.getEnvVar("token"));
        throw new Error(bru.getEnvVar("token"));
"#
        ),
    );
    write(
        root,
        "child.yml",
        &format!(
            r#"
info:
  name: Child
  type: http
http:
  method: GET
  url: "{base}/work?token={{token}}"
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setEnvVar("token", "child-updated-secret");
        console.log(bru.getEnvVar("token"));
"#
        ),
    );
    write(
        root,
        "parent.yml",
        &format!(
            r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "{base}/work"
runtime:
  scripts:
    - type: before-request
      code: |
        await bru.runRequest("child");
        console.log(bru.getEnvVar("token"));
"#
        ),
    );
}

fn setup(dir: &Path) -> (ExecutionScheduler, VariableContext) {
    let collection = load_collection(dir).expect("load");
    let environment = collection.environments.first().cloned();
    let request = collection.resolve_request("work").expect("work request");
    let variables = VariableContext::from_collection(&collection, environment.as_ref(), request);
    let executor = Executor::new(
        collection,
        environment,
        ScriptOptions::default(),
        tokio::runtime::Handle::current(),
    )
    .expect("executor");
    (ExecutionScheduler::new(executor), variables)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_key_runs_serially() {
    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let first = scheduler
        .submit("key", "work", variables.clone())
        .expect("first");
    let second = scheduler
        .submit("key", "work", variables.clone())
        .expect("second");
    first.wait().await.expect("first result");
    second.wait().await.expect("second result");

    let state = state.lock().expect("state");
    assert_eq!(state.max_active, 1);
    assert_eq!(state.requests, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn different_keys_use_at_most_two_active_chains() {
    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let mut handles = Vec::new();
    for key in ["a", "b", "c"] {
        handles.push(
            scheduler
                .submit(key, "work", variables.clone())
                .expect("submit"),
        );
    }
    for handle in handles {
        handle.wait().await.expect("result");
    }

    let state = state.lock().expect("state");
    assert!(state.max_active <= 2);
    assert!(state.max_active >= 2);
    assert_eq!(state.requests, 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queue_is_limited_to_one_hundred_waiting_requests() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let active = scheduler
        .submit("key", "slow", variables.clone())
        .expect("active");
    tokio::time::sleep(Duration::from_millis(50)).await;

    let mut handles = vec![active];
    for _ in 0..100 {
        handles.push(
            scheduler
                .submit("key", "slow", variables.clone())
                .expect("queued"),
        );
    }
    let overflow = scheduler.submit("key", "slow", variables.clone());
    assert!(matches!(overflow, Err(SchedulerError::QueueFull)));

    for handle in handles {
        handle.cancel();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_an_active_request_stops_it() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let handle = scheduler.submit("key", "slow", variables).expect("submit");
    tokio::time::sleep(Duration::from_millis(50)).await;
    handle.cancel();
    assert_eq!(handle.status(), ExecutionStatus::Cancelling);

    let result = handle.wait().await;
    assert!(matches!(result, Err(ExecutionError::Cancelled { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_a_queued_request_prevents_it_from_starting() {
    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let first = scheduler
        .submit("key", "slow", variables.clone())
        .expect("first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let second = scheduler
        .submit("key", "slow", variables.clone())
        .expect("second");
    tokio::time::sleep(Duration::from_millis(20)).await;
    second.cancel();

    let second_result = second.wait().await;
    assert!(matches!(
        second_result,
        Err(ExecutionError::Cancelled { .. })
    ));
    first.wait().await.expect("first result");

    let state = state.lock().expect("state");
    assert_eq!(
        state.requests, 1,
        "queued request must not reach the network"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_a_queued_request_releases_capacity_before_predecessor_finishes() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let active = scheduler
        .submit("key", "slow", variables.clone())
        .expect("active");
    tokio::time::sleep(Duration::from_millis(50)).await;

    let cancelled = scheduler
        .submit("key", "slow", variables.clone())
        .expect("queued");
    cancelled.cancel();
    let result = tokio::time::timeout(Duration::from_millis(100), cancelled.wait())
        .await
        .expect("cancelled queue item should finish promptly");
    assert!(matches!(result, Err(ExecutionError::Cancelled { .. })));

    // The active request still owns the key and semaphore. The cancelled
    // ticket must nevertheless release its global queue slot immediately.
    let mut later = Vec::new();
    for _ in 0..MAX_QUEUED {
        later.push(
            scheduler
                .submit("key", "slow", variables.clone())
                .expect("queue capacity after cancellation"),
        );
    }
    assert!(matches!(
        scheduler.submit("key", "slow", variables),
        Err(SchedulerError::QueueFull)
    ));

    active.cancel();
    let _ = active.wait().await;
    for handle in later {
        handle.cancel();
        let _ = handle.wait().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancellation_prevents_environment_commit() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());
    let mut state = variables;
    state.set_env_var("token", json!("old"));
    scheduler.set_environment_state("key", state);

    let handle = scheduler
        .submit_stateful("key", "stateful")
        .expect("stateful");
    tokio::time::sleep(Duration::from_millis(60)).await;
    handle.cancel();

    assert!(matches!(
        handle.wait().await,
        Err(ExecutionError::Cancelled { .. })
    ));

    let state = scheduler.environment_state("key").expect("state");
    assert_eq!(state.get_env_var("token"), Some(&json!("old")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_a_parent_stops_its_child_request() {
    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let handle = scheduler
        .submit("key", "parent", variables)
        .expect("submit");
    tokio::time::sleep(Duration::from_millis(100)).await;
    handle.cancel();

    assert!(matches!(
        handle.wait().await,
        Err(ExecutionError::Cancelled { .. })
    ));
    let state = state.lock().expect("state");
    assert_eq!(
        state.requests, 1,
        "child request was started and then cancelled"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn successful_stateful_execution_commits_environment() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());
    let mut state = variables;
    state.set_env_var("token", json!("old"));
    scheduler.set_environment_state("key", state);

    let handle = scheduler.submit_stateful("key", "commit").expect("commit");
    handle.wait().await.expect("result");

    let state = scheduler.environment_state("key").expect("state");
    assert_eq!(state.get_env_var("token"), Some(&json!("new")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_stateful_request_sees_the_previous_commit() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());
    let mut state = variables;
    state.set_env_var("token", json!("old"));
    scheduler.set_environment_state("key", state);

    let commit = scheduler.submit_stateful("key", "commit").expect("commit");
    let read = scheduler
        .submit_stateful("key", "read-token")
        .expect("read token");
    commit.wait().await.expect("commit result");
    let result = read.wait().await.expect("read result");
    let echo: serde_json::Value = serde_json::from_slice(&result.response.body).expect("echo");
    let headers = echo["headers"].as_array().expect("headers");
    assert!(
        headers.contains(&json!(["x-token", "new"])),
        "queued request saw stale environment: {headers:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn execution_redacts_logs_errors_and_child_trace_before_storage() {
    let (base, _state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_redaction_collection(dir.path(), &base);
    let (scheduler, variables) = setup(dir.path());

    let normal = scheduler
        .submit("normal", "normal", variables.clone())
        .expect("normal");
    let normal_id = normal.id;
    let normal_result = normal.wait().await.expect("normal result");
    assert_eq!(
        normal_result.variables.get_env_var("token"),
        Some(&json!("updated-secret"))
    );
    assert_no_secret_in_logs(&normal_result.logs);
    let normal_logs = scheduler
        .logs()
        .lock()
        .expect("logs")
        .chain(normal_id)
        .expect("normal history")
        .entries
        .clone();
    assert_no_secret_in_logs(&normal_logs);

    let failure = scheduler
        .submit("failure", "failure", variables.clone())
        .expect("failure");
    let failure_id = failure.id;
    let failure_result = failure.wait().await.expect_err("script failure");
    assert!(!failure_result.to_string().contains("initial-secret"));
    let failure_logs = scheduler
        .logs()
        .lock()
        .expect("logs")
        .chain(failure_id)
        .expect("failure history")
        .entries
        .clone();
    assert_no_secret_in_logs(&failure_logs);

    let parent = scheduler
        .submit("parent", "parent", variables)
        .expect("parent");
    let parent_result = parent.wait().await.expect("parent result");
    assert_no_secret_in_logs(&parent_result.logs);
    let trace = parent_result
        .trace
        .iter()
        .map(|step| {
            format!(
                "{} {} {:?} {:?} {:?}",
                step.request_id, step.url, step.query, step.headers, step.body
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    for secret in ["initial-secret", "updated-secret", "child-updated-secret"] {
        assert!(
            !trace.contains(secret),
            "secret leaked in child trace: {trace}"
        );
    }
}

fn assert_no_secret_in_logs(logs: &[rust_api_client_lib::script::ScriptLog]) {
    for log in logs {
        for secret in ["initial-secret", "updated-secret", "child-updated-secret"] {
            assert!(
                !log.message.contains(secret),
                "secret leaked in script log: {}",
                log.message
            );
        }
    }
}
