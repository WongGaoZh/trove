use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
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
use std::sync::{Arc, Mutex, mpsc};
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

#[derive(Clone, Debug)]
struct MockCall {
    method: String,
    path_and_query: String,
    headers: Vec<(String, String)>,
}

struct PortalMockServer {
    base_url: String,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PortalMockServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn spawn_portal_mock(
    saml_status: u16,
    token_status: u16,
) -> (PortalMockServer, Arc<Mutex<Vec<MockCall>>>) {
    let (address_sender, address_receiver) = mpsc::channel();
    let (shutdown_sender, mut shutdown_receiver) = tokio::sync::oneshot::channel();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let server_calls = calls.clone();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("server runtime");
        runtime.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock Portal server");
            address_sender
                .send(listener.local_addr().expect("server address"))
                .expect("send address");

            loop {
                tokio::select! {
                    _ = &mut shutdown_receiver => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            break;
                        };
                        let calls = server_calls.clone();
                        tokio::spawn(async move {
                            let service = service_fn(move |request: Request<Incoming>| {
                                let calls = calls.clone();
                                async move {
                                    let method = request.method().to_string();
                                    let path_and_query = request
                                        .uri()
                                        .path_and_query()
                                        .map(|value| value.as_str().to_string())
                                        .unwrap_or_default();
                                    let headers = request
                                        .headers()
                                        .iter()
                                        .map(|(name, value)| {
                                            (
                                                name.as_str().to_string(),
                                                String::from_utf8_lossy(value.as_bytes()).to_string(),
                                            )
                                        })
                                        .collect();
                                    let _ = request
                                        .into_body()
                                        .collect()
                                        .await
                                        .map(|collected| collected.to_bytes());
                                    calls.lock().expect("mock call lock").push(MockCall {
                                        method,
                                        path_and_query: path_and_query.clone(),
                                        headers,
                                    });

                                    let (status, location, response_body) = match path_and_query.split('?').next().unwrap_or_default() {
                                        "/saml" => (
                                            saml_status,
                                            (saml_status == 302).then_some("/callback?code=fake-code"),
                                            Vec::new(),
                                        ),
                                        "/token" => (
                                            token_status,
                                            None,
                                            if token_status == 200 {
                                                br#"{"result":{"ompAccessToken":"fake-fresh-token","cookie":"fake-cookie","shopId":"fake-shop"}}"#.to_vec()
                                            } else {
                                                br#"{"error":"fake login rejected"}"#.to_vec()
                                            },
                                        ),
                                        "/business" => (200, None, br#"{"ok":true}"#.to_vec()),
                                        _ => (404, None, br#"{"error":"not found"}"#.to_vec()),
                                    };
                                    let mut response = Response::builder()
                                        .status(StatusCode::from_u16(status).expect("valid mock status"))
                                        .header("content-type", "application/json");
                                    if let Some(location) = location {
                                        response = response.header("location", location);
                                    }
                                    Ok::<_, Infallible>(
                                        response
                                            .body(Full::new(Bytes::from(response_body)))
                                            .expect("mock response"),
                                    )
                                }
                            });
                            let _ = hyper::server::conn::http1::Builder::new()
                                .serve_connection(TokioIo::new(stream), service)
                                .await;
                        });
                    }
                }
            }
        });
    });
    let address = address_receiver.recv().expect("receive mock address");
    (
        PortalMockServer {
            base_url: format!("http://{address}"),
            shutdown: Some(shutdown_sender),
            thread: Some(thread),
        },
        calls,
    )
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

fn write_portal_fixture(root: &Path, base: &str) {
    write(root, ".env", "TROVE_FAKE_LOGIN_USER=fake-user\n");
    write(
        root,
        "opencollection.yml",
        &r#"
opencollection: 1.0.0
info:
  name: Portal execution fixture
request:
  scripts:
    - type: before-request
      code: |
        if (bru.getRequestPath().startsWith("_auth/")) return;
        const environment = bru.getEnvName();
        if (bru.getVar("portal-session-env") !== environment) {
          bru.deleteVar("portal-session-env");
          bru.deleteVar("portal-saml-code");
        }
        try {
          const samlResult = await bru.runRequest("_auth/portal-saml");
          if (samlResult.getStatus() !== 302 || !bru.getVar("portal-saml-code")) {
            throw new Error("SAML login did not return a code");
          }
          const tokenResult = await bru.runRequest("_auth/portal-token");
          if (tokenResult.getStatus() !== 200 || bru.getVar("portal-session-env") !== environment) {
            throw new Error("Portal token exchange failed");
          }
        } finally {
          bru.deleteVar("portal-saml-code");
        }
        req.headerList.upsert("X-OMP-TOKEN", bru.getVar("X-Omp-Token"));
        req.headerList.upsert("X-Tenant-Id", bru.getVar("X-Tenant-Id"));
        req.headerList.upsert("Source-Type", "web");
config:
  environments:
    - name: dev
      variables: []
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "_auth/portal-saml.yml",
        &r#"
info:
  name: Portal SAML login
  type: http
http:
  method: POST
  url: "__BASE__/saml"
settings:
  followRedirects: false
runtime:
  scripts:
    - type: after-response
      code: |
        const location = res.getHeader("location");
        const match = String(location || "").match(/[?&]code=([^&#]+)/);
        if (!match) throw new Error("SAML response did not contain a code");
        bru.setVar("portal-saml-code", match[1]);
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "_auth/portal-token.yml",
        &r#"
info:
  name: Portal token exchange
  type: http
http:
  method: PUT
  url: "__BASE__/token?code={{portal-saml-code}}"
  headers:
    - name: X-Fake-Login-User
      value: "{{process.env.TROVE_FAKE_LOGIN_USER}}"
settings:
  followRedirects: false
runtime:
  scripts:
    - type: after-response
      code: |
        bru.setVar("portal-token-attempt", "attempted");
        const body = res.getBody();
        if (res.getStatus() !== 200 || !body?.result?.ompAccessToken) {
          throw new Error("token response did not contain an access token");
        }
        bru.setVar("omp-portal-token", body.result.ompAccessToken);
        bru.setVar("Authorization", body.result.ompAccessToken);
        bru.setVar("X-Omp-Token", body.result.cookie);
        bru.setVar("X-Tenant-Id", String(body.result.shopId).split(",")[0].trim());
        bru.setVar("portal-session-env", bru.getEnvName());
"#
        .replace("__BASE__", base),
    );
    write(
        root,
        "dealers/list.yml",
        &r#"
info:
  name: Portal business request
  type: http
http:
  method: GET
  url: "__BASE__/business"
  headers:
    - name: X-OMP-TOKEN
      value: "stale-cookie"
    - name: X-Tenant-Id
      value: "stale-shop"
    - name: Source-Type
      value: "stale-source"
"#
        .replace("__BASE__", base),
    );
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
fn portal_two_step_login_uses_request_temp_token_and_upserts_business_headers() {
    let (server, calls) = spawn_portal_mock(302, 200);
    let dir = TempDir::new().expect("tempdir");
    write_portal_fixture(dir.path(), &server.base_url);
    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let mut variables = context_for(&collection, environment.as_ref(), "dealers/list");
    variables.set_request_var("portal-session-env", json!("stale-environment"));
    variables.set_request_var("portal-saml-code", json!("stale-code"));
    variables.set_request_var("omp-portal-token", json!("stale-token"));
    variables.set_request_var("X-Omp-Token", json!("stale-cookie"));
    variables.set_request_var("X-Tenant-Id", json!("stale-shop"));
    let executor = executor_for(collection, environment, ScriptOptions::default());

    let result = executor
        .execute("dealers/list", variables)
        .expect("SAML and token requests should finish before the business request");
    assert_eq!(result.response.status, 200);
    assert_eq!(
        result.variables.get_request_var("omp-portal-token"),
        Some(&json!("fake-fresh-token"))
    );
    assert_eq!(result.variables.get_request_var("portal-saml-code"), None);

    let calls = calls.lock().expect("mock call lock").clone();
    assert_eq!(
        calls
            .iter()
            .map(|call| call.path_and_query.as_str())
            .collect::<Vec<_>>(),
        ["/saml", "/token?code=fake-code", "/business"]
    );
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[1].method, "PUT");
    assert_eq!(
        calls[1]
            .headers
            .iter()
            .find(|(name, _)| name == "x-fake-login-user")
            .map(|(_, value)| value.as_str()),
        Some("fake-user")
    );
    let omp_token = calls[2]
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("x-omp-token"))
        .map(|(_, value)| value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(omp_token, ["fake-cookie"]);
    assert!(
        calls[2].headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("x-tenant-id") && value == "fake-shop"
        })
    );
    assert!(
        calls[2]
            .headers
            .iter()
            .any(|(name, value)| { name.eq_ignore_ascii_case("source-type") && value == "web" })
    );
}

#[test]
fn failed_portal_token_exchange_does_not_send_the_business_request() {
    let (server, calls) = spawn_portal_mock(302, 401);
    let dir = TempDir::new().expect("tempdir");
    write_portal_fixture(dir.path(), &server.base_url);
    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "dealers/list");
    let executor = executor_for(collection, environment, ScriptOptions::default());

    match executor.execute("dealers/list", variables).unwrap_err() {
        ExecutionError::Script(failure) => assert_eq!(
            failure
                .outcome
                .variables
                .get_request_var("portal-token-attempt"),
            Some(&json!("attempted"))
        ),
        other => panic!("expected a parent script failure, got {other}"),
    }
    let calls = calls.lock().expect("mock call lock").clone();
    assert_eq!(
        calls
            .iter()
            .map(|call| call.path_and_query.as_str())
            .collect::<Vec<_>>(),
        ["/saml", "/token?code=fake-code"]
    );
}

#[test]
fn parent_and_child_requests_share_request_temp_variables() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "_auth/child.yml",
        &r#"
info:
  name: Child
  type: http
http:
  method: GET
  url: "__BASE__/child"
runtime:
  scripts:
    - type: before-request
      code: |
        if (bru.getVar("chainValue") !== "from-parent") {
          throw new Error("child did not see the parent request variable");
        }
    - type: after-response
      code: |
        bru.setVar("chainValue", "from-child");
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
  url: "__BASE__/parent"
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setVar("chainValue", "from-parent");
        await bru.runRequest("_auth/child");
        if (bru.getVar("chainValue") !== "from-child") {
          throw new Error("parent did not see the child request variable");
        }
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let variables = context_for(&collection, environment.as_ref(), "parent");
    let executor = executor_for(collection, environment, ScriptOptions::default());

    let result = executor
        .execute("parent", variables)
        .expect("parent and child should share request variables");
    assert_eq!(
        result.variables.get_request_var("chainValue"),
        Some(&json!("from-child"))
    );
}

#[test]
fn top_level_request_contexts_keep_only_their_own_request_temp_variables() {
    let base = spawn_server();
    let dir = TempDir::new().expect("tempdir");
    write_root(dir.path());
    write(
        dir.path(),
        "first.yml",
        &r#"
info:
  name: First
  type: http
http:
  method: GET
  url: "__BASE__/first"
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setVar("topLevelOnly", "first");
"#
        .replace("__BASE__", &base),
    );
    write(
        dir.path(),
        "second.yml",
        &r#"
info:
  name: Second
  type: http
http:
  method: GET
  url: "__BASE__/second"
runtime:
  scripts:
    - type: before-request
      code: |
        if (bru.getVar("topLevelOnly") !== undefined) {
          throw new Error("request variable leaked into another top-level execution");
        }
        if (bru.getVar("callerValue") !== "from-second-context") {
          throw new Error("caller-provided request variable was not preserved");
        }
"#
        .replace("__BASE__", &base),
    );

    let collection = load_collection(dir.path()).expect("load");
    let environment = collection.environments.first().cloned();
    let first_variables = context_for(&collection, environment.as_ref(), "first");
    let mut second_variables = context_for(&collection, None, "second");
    second_variables.set_request_var("callerValue", json!("from-second-context"));
    let executor = executor_for(collection, environment, ScriptOptions::default());
    let first = executor
        .execute("first", first_variables)
        .expect("first request");
    assert_eq!(
        first.variables.get_request_var("topLevelOnly"),
        Some(&json!("first"))
    );

    executor
        .execute("second", second_variables)
        .expect("a separate top-level context should stay isolated and retain its values");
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
        ExecutionError::AfterScript {
            failure, response, ..
        } => {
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
