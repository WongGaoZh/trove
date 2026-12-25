use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rust_api_client_lib::collection::load_collection;
use rust_api_client_lib::execution::{ExecutionError, Executor};
use rust_api_client_lib::scheduler::{ExecutionScheduler, ExecutionStatus, SchedulerError};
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
async fn shared_service_preserves_session_and_isolates_stateless_calls() {
    use rust_api_client_lib::execution_service::{
        ExecutionService, PreparedExecution, SessionMode,
    };

    let (base, _) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let service = ExecutionService::default();
    let prepare = |id: &str| {
        let collection = load_collection(dir.path()).expect("load");
        let environment = collection.environments.first().cloned();
        let request = collection.resolve_request(id).expect("request").clone();
        let mut variables =
            VariableContext::from_collection(&collection, environment.as_ref(), &request);
        variables.set_env_var("token", json!("old"));
        PreparedExecution::new(collection, environment, request, variables).expect("prepare")
    };
    let commit = service
        .submit("desktop".into(), prepare("commit"), SessionMode::Stateful)
        .expect("submit commit");
    let read = service
        .submit(
            "desktop".into(),
            prepare("read-token"),
            SessionMode::Stateful,
        )
        .expect("submit read");
    commit.wait().await.expect("commit result");
    let result = read.wait().await.expect("read result");
    let echo: serde_json::Value = serde_json::from_slice(&result.response.body).expect("echo");
    assert!(
        echo["headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-token", "new"]))
    );
    let context = service.environment_state("desktop").unwrap();
    assert_eq!(context.get_env_var("token"), Some(&json!("new")));

    service
        .submit("mcp".into(), prepare("commit"), SessionMode::Stateless)
        .expect("submit stateless commit")
        .wait()
        .await
        .expect("result");
    assert!(service.environment_state("mcp").is_none());
    let result = service
        .submit("mcp".into(), prepare("read-token"), SessionMode::Stateless)
        .expect("submit stateless read")
        .wait()
        .await
        .expect("result");
    let echo: serde_json::Value = serde_json::from_slice(&result.response.body).expect("echo");
    assert!(
        echo["headers"]
            .as_array()
            .unwrap()
            .contains(&json!(["x-token", "old"]))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shared_service_keeps_submission_snapshot_and_global_active_limit() {
    use rust_api_client_lib::execution_service::{
        ExecutionService, PreparedExecution, SessionMode,
    };

    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let service = ExecutionService::default();
    let prepare = |id: &str| {
        let collection = load_collection(dir.path()).expect("load");
        let environment = collection.environments.first().cloned();
        let request = collection.resolve_request(id).expect("request").clone();
        let variables =
            VariableContext::from_collection(&collection, environment.as_ref(), &request);
        PreparedExecution::new(collection, environment, request, variables).expect("prepare")
    };
    let first = service
        .submit("one".into(), prepare("parent"), SessionMode::Stateless)
        .unwrap();
    // Change the child after the parent has been submitted. The queued execution
    // must use the previous collection snapshot, not the next submission's data.
    let child_path = dir.path().join("slow.yml");
    let source = fs::read_to_string(&child_path).unwrap();
    fs::write(&child_path, source.replace("/slow", "/changed")).unwrap();
    let second = service
        .submit("one".into(), prepare("parent"), SessionMode::Stateless)
        .unwrap();
    let third = service
        .submit("two".into(), prepare("work"), SessionMode::Stateless)
        .unwrap();
    let fourth = service
        .submit("three".into(), prepare("work"), SessionMode::Stateless)
        .unwrap();
    let first = first.wait().await.unwrap();
    let second = second.wait().await.unwrap();
    third.wait().await.unwrap();
    fourth.wait().await.unwrap();
    assert!(first.trace.iter().any(|entry| entry.url.ends_with("/slow")));
    assert!(
        second
            .trace
            .iter()
            .any(|entry| entry.url.ends_with("/changed"))
    );
    assert!(state.lock().unwrap().max_active <= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropping_a_shared_service_wait_cancels_the_queued_request() {
    use rust_api_client_lib::execution_service::{
        ExecutionService, PreparedExecution, SessionMode, wait_until_done,
    };

    let (base, state) = spawn_server().await;
    let dir = TempDir::new().expect("tempdir");
    write_collection(dir.path(), &base);
    let service = ExecutionService::default();
    let prepare = |id: &str| {
        let collection = load_collection(dir.path()).unwrap();
        let environment = collection.environments.first().cloned();
        let request = collection.resolve_request(id).unwrap().clone();
        let variables =
            VariableContext::from_collection(&collection, environment.as_ref(), &request);
        PreparedExecution::new(collection, environment, request, variables).unwrap()
    };
    let first = service
        .submit("same".into(), prepare("slow"), SessionMode::Stateless)
        .unwrap();
    let queued = service
        .submit("same".into(), prepare("work"), SessionMode::Stateless)
        .unwrap();
    let token = queued.cancel_token();
    let mut waiting = Box::pin(wait_until_done(queued));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut waiting)
            .await
            .is_err()
    );
    drop(waiting);
    assert!(token.is_cancelled());
    first.wait().await.unwrap();
    assert_eq!(state.lock().unwrap().requests, 1);
}
