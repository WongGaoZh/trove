use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rust_api_client_lib::cancel::CancellationToken;
use rust_api_client_lib::collection::load_collection;
use rust_api_client_lib::execution::{ExecutionError, Executor};
use rust_api_client_lib::script::{ScriptErrorKind, ScriptOptions, ScriptPhase};
use rust_api_client_lib::variables::VariableContext;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture dir");
    }
    fs::write(path, contents).expect("write fixture");
}

async fn handler(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = request.method().to_string();
    let uri = request.uri().clone();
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
    let body = request
        .into_body()
        .collect()
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();

    let payload = if uri.path() == "/login" {
        json!({"token": "fresh-token"})
    } else {
        json!({
            "method": method,
            "path": uri.path(),
            "headers": headers,
            "body": String::from_utf8_lossy(&body),
        })
    };

    Ok(Response::builder()
        .status(200)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(&payload).expect("serialize response"),
        )))
        .expect("response"))
}

fn spawn_server() -> String {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("server runtime");
        runtime.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind test server");
            sender
                .send(listener.local_addr().expect("server address"))
                .expect("send address");
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let service = service_fn(handler);
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    let address = receiver.recv().expect("receive address");
    format!("http://{address}")
}

fn write_root(root: &Path) {
    write(
        root,
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info:
  name: Execution
config:
  environments:
    - name: dev
      variables: []
"#,
    );
}

fn write_auto_login_collection(root: &Path, base: &str) {
    write_root(root);
    write(
        root,
        "_auth/APP登陆.yml",
        &r#"
info:
  name: APP 登陆
  type: http
http:
  method: POST
  url: "__BASE__/login"
  body:
    type: json
    data: '{"username":"demo"}'
runtime:
  scripts:
    - type: before-request
      code: |
        if (bru.getRequestPath() !== "_auth/APP登陆") {
          throw new Error("login request must not start another login");
        }
    - type: after-response
      code: |
        const body = res.getBody();
        bru.setEnvVar("authToken", body.token);
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "dealers/list.yml",
        &r#"
info:
  name: Dealers
  type: http
http:
  method: GET
  url: "__BASE__/dealers"
  headers:
    - name: Authorization
      value: "Bearer {{authToken}}"
runtime:
  scripts:
    - type: before-request
      code: |
        if (!bru.getEnvVar("authToken")) {
          const login = await bru.runRequest("_auth/APP登陆");
          if (login.getStatus() !== 200) {
            throw new Error("login failed");
          }
          req.setHeader("X-Login-Token", login.getBody().token);
        }
"#
        .replace("__BASE__", base),
    );
}

fn runtime_handle() -> tokio::runtime::Handle {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime")
        })
        .handle()
        .clone()
}

fn executor_for(
    collection: rust_api_client_lib::collection::Collection,
    environment: Option<rust_api_client_lib::collection::Environment>,
    options: ScriptOptions,
) -> Executor {
    Executor::new(collection, environment, options, runtime_handle()).expect("executor")
}

fn context_for(
    collection: &rust_api_client_lib::collection::Collection,
    environment: Option<&rust_api_client_lib::collection::Environment>,
    request_id: &str,
) -> VariableContext {
    let request = collection.resolve_request(request_id).expect("request");
    VariableContext::from_collection(collection, environment, request)
}

fn error_message(error: ExecutionError) -> String {
    match error {
        ExecutionError::Script(failure) => failure.message,
        other => other.to_string(),
    }
}

#[test]
fn automatic_login_updates_environment_and_parent_request() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_auto_login_collection(dir.path(), &base);
    let collection = load_collection(dir.path()).expect("load");
    let environment = collection
        .environments
        .iter()
        .find(|environment| environment.name == "dev")
        .cloned();
    let variables = context_for(&collection, environment.as_ref(), "dealers/list");
    let executor = executor_for(collection, environment, ScriptOptions::default());

    let result = executor
        .execute("dealers/list", variables)
        .expect("auto-login execution");
    let echo: Value = serde_json::from_slice(&result.response.body).expect("echo response");
    let headers = echo["headers"].as_array().expect("headers");

    assert!(
        headers.contains(&json!(["authorization", "Bearer fresh-token"])),
        "business request should use the token written by the child response script"
    );
    assert!(
        headers.contains(&json!(["x-login-token", "fresh-token"])),
        "parent script should see the child response body and set a header"
    );
    assert_eq!(
        result.variables.get_env_var("authToken"),
        Some(&json!("fresh-token"))
    );
    assert_eq!(result.request_id, "dealers/list");
}

#[test]
fn after_response_script_failure_keeps_the_response() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "fail.yml",
        &r#"
info:
  name: Fail after response
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: after-response
      code: |
        throw new Error("after boom");
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "fail");
    let executor = executor_for(collection, environment, ScriptOptions::default());

    match executor.execute("fail", variables).unwrap_err() {
        ExecutionError::AfterScript { failure, response } => {
            assert_eq!(failure.phase, ScriptPhase::After);
            assert!(failure.message.contains("after boom"));
            assert_eq!(response.status, 200);
            let echo: Value = serde_json::from_slice(&response.body).expect("echo");
            assert_eq!(echo["path"], "/echo");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn cancellation_after_http_keeps_the_completed_response() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "cancel.yml",
        &r#"
info:
  name: Cancel after response
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: after-response
      code: |
        while (true) {}
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "cancel");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let cancel = CancellationToken::new();
    let cancel_thread = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        cancel_thread.cancel();
    });

    match executor
        .execute_with_cancel("cancel", variables, cancel)
        .unwrap_err()
    {
        ExecutionError::Cancelled {
            response: Some(response),
        } => {
            assert_eq!(response.status, 200);
            let echo: Value = serde_json::from_slice(&response.body).expect("echo");
            assert_eq!(echo["path"], "/echo");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn outside_and_missing_run_request_paths_are_explicit_errors() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "parent.yml",
        &r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        await bru.runRequest("../outside");
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "parent");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let message = error_message(executor.execute("parent", variables).unwrap_err());
    assert!(message.contains("outside"), "unexpected message: {message}");

    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "parent.yml",
        &r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        await bru.runRequest("missing");
"#
        .replace("__BASE__", &base),
    );
    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "parent");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let message = error_message(executor.execute("parent", variables).unwrap_err());
    assert!(
        message.contains("not found"),
        "unexpected message: {message}"
    );
}

#[test]
fn request_cycles_are_rejected() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    for (id, next) in [("a", "b"), ("b", "a")] {
        write(
            dir.path(),
            &format!("{id}.yml"),
            &r#"
info:
  name: __ID__
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        await bru.runRequest("__NEXT__");
"#
            .replace("__ID__", id)
            .replace("__NEXT__", next)
            .replace("__BASE__", &base),
        );
    }

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "a");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let message = error_message(executor.execute("a", variables).unwrap_err());
    assert!(message.contains("cycle"), "unexpected message: {message}");
    assert!(
        message.contains("a -> b -> a"),
        "unexpected message: {message}"
    );
}

#[test]
fn nesting_is_limited_to_eight_requests() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    for index in 1..=9 {
        let code = if index < 9 {
            format!("await bru.runRequest(\"r{}\");", index + 1)
        } else {
            "console.log('leaf');".to_string()
        };
        write(
            dir.path(),
            &format!("r{index}.yml"),
            &r#"
info:
  name: R__INDEX__
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        __CODE__
"#
            .replace("__INDEX__", &index.to_string())
            .replace("__CODE__", &code)
            .replace("__BASE__", &base),
        );
    }

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "r1");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let message = error_message(executor.execute("r1", variables).unwrap_err());
    assert!(
        message.contains("nesting exceeded"),
        "unexpected message: {message}"
    );
}

#[test]
fn parallel_subrequests_are_rejected() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    for id in ["a", "b"] {
        write(
            dir.path(),
            &format!("{id}.yml"),
            &r#"
info:
  name: __ID__
  type: http
http:
  method: GET
  url: "__BASE__/echo"
"#
            .replace("__ID__", id)
            .replace("__BASE__", &base),
        );
    }
    write(
        dir.path(),
        "parent.yml",
        &r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        await Promise.all([bru.runRequest("a"), bru.runRequest("b")]);
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "parent");
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let message = error_message(executor.execute("parent", variables).unwrap_err());
    assert!(
        message.contains("parallel"),
        "unexpected message: {message}"
    );
}

#[test]
fn busy_loop_after_creating_a_subrequest_still_times_out() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "a.yml",
        &r#"
info:
  name: A
  type: http
http:
  method: GET
  url: "__BASE__/echo"
"#
        .replace("__BASE__", &base),
    );
    write(
        dir.path(),
        "parent.yml",
        &r#"
info:
  name: Parent
  type: http
http:
  method: GET
  url: "__BASE__/echo"
runtime:
  scripts:
    - type: before-request
      code: |
        const request = bru.runRequest("a");
        while (true) {}
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "parent");
    let executor = executor_for(
        collection,
        environment,
        ScriptOptions {
            budget: Duration::from_millis(100),
            ..ScriptOptions::default()
        },
    );
    match executor.execute("parent", variables).unwrap_err() {
        ExecutionError::Script(failure) => {
            assert_eq!(failure.kind, ScriptErrorKind::Timeout);
        }
        other => panic!("unexpected error: {other}"),
    }
}
