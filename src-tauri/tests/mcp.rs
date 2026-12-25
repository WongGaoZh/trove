use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rmcp::handler::server::wrapper::Parameters;
use rust_api_client_lib::mcp::{
    CloneRequestInput, CreateCollectionInput, CreateEnvironmentInput, CreateFolderInput,
    CreateRequestInput, DeleteEnvironmentInput, McpConfig, McpServer, MoveRequestInput,
    RenameRequestInput, RequestInput, RunRequestInput, SaveCollectionSourceInput,
    SaveEnvironmentSourceInput, SaveFolderConfigInput, UpdateRequestInput, WorkspaceAliasInput,
};
use serde_json::{Value, json};
use tempfile::TempDir;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/yaml-roundtrip")
        .join(name);
    fs::read_to_string(path).expect("read fixture")
}

struct WorkspaceFixture {
    _temp: TempDir,
    root: PathBuf,
    request_path: PathBuf,
}

fn workspace_with_request(source: &str) -> WorkspaceFixture {
    let temp = TempDir::new().expect("tempdir");
    let root = temp.path().join("workspace");
    let collection = root.join("collection");
    fs::create_dir_all(collection.join("environments")).expect("collection dirs");
    fs::write(
        root.join("workspace.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Test\n  type: workspace\ncollections:\n  - name: Fixture Collection\n    path: collection\n",
    )
    .expect("workspace manifest");
    fs::write(
        collection.join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Fixture Collection\n",
    )
    .expect("collection root");
    let request_path = collection.join("request-form.yml");
    fs::write(&request_path, source).expect("request source");
    WorkspaceFixture {
        _temp: temp,
        root,
        request_path,
    }
}

fn server_for(root: &std::path::Path) -> McpServer {
    McpServer::new(McpConfig {
        workspaces: BTreeMap::from([(String::from("demo"), root.to_path_buf())]),
    })
}

fn update_input() -> UpdateRequestInput {
    UpdateRequestInput {
        workspace: "demo".to_string(),
        collection: "collection".to_string(),
        request: "request-form".to_string(),
        url: None,
        headers: None,
        params: None,
        body: None,
        scripts: None,
    }
}

fn parse_tool_text(text: &str) -> Value {
    serde_json::from_str(text).expect("tool result is JSON")
}

struct StdioMcp {
    child: Child,
    input: ChildStdin,
    responses: std::sync::mpsc::Receiver<String>,
}

impl StdioMcp {
    fn start(config: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_trove-mcp"))
            .arg(config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start MCP");
        let input = child.stdin.take().expect("stdin");
        let output: ChildStdout = child.stdout.take().expect("stdout");
        let (sender, responses) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            responses,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.input, "{message}").expect("write MCP message");
        self.input.flush().expect("flush MCP message");
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}));
        let line = self
            .responses
            .recv_timeout(Duration::from_secs(10))
            .expect("MCP response");
        let response: Value = serde_json::from_str(&line).expect("JSON RPC response");
        assert_eq!(response["id"], id, "{response}");
        response
    }

    fn tool(&mut self, id: u64, name: &str, arguments: Value) -> Value {
        let response = self.request(
            id,
            "tools/call",
            json!({"name":name, "arguments":arguments}),
        );
        let content = response["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text");
        parse_tool_text(content)
    }
}

impl Drop for StdioMcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn shared_workspaces_refresh_permissions_and_revocation_without_restart() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let config = fixture._temp.path().join("config.json");
    let write_config = |edit: bool, run: bool, shared: bool| {
        let shared_value = if shared {
            json!({"demo2":{"path":fs::canonicalize(&fixture.root).unwrap(), "edit":edit, "run":run}})
        } else {
            json!({})
        };
        fs::write(
            &config,
            json!({"workspaces":{}, "shared":shared_value}).to_string(),
        )
        .expect("write config");
    };
    write_config(false, false, false);
    let mut server = StdioMcp::start(&config);
    let init = server.request(1, "initialize", json!({
        "protocolVersion":"2024-11-05", "capabilities":{}, "clientInfo":{"name":"test","version":"1"}
    }));
    assert!(init["result"].is_object(), "{init}");
    server.send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}));
    assert_eq!(
        server.tool(2, "trove.list_workspaces", json!({})),
        json!([])
    );
    write_config(false, false, true);
    assert_eq!(
        server.tool(3, "trove.list_workspaces", json!({})),
        json!(["demo2"])
    );
    let collections = server.tool(4, "trove.list_collections", json!({"workspace":"demo2"}));
    assert_eq!(
        collections["collections"][0]["name"], "Fixture Collection",
        "{collections}"
    );
    let args = json!({"workspace":"demo2","collection":"collection","request":"request-form","url":"https://example.invalid/new"});
    let before = fs::read(&fixture.request_path).unwrap();
    let denied = server.tool(5, "trove.update_request", args.clone());
    assert!(denied.get("error").is_some(), "{denied}");
    assert_eq!(fs::read(&fixture.request_path).unwrap(), before);
    write_config(true, false, true);
    let edited = server.tool(6, "trove.update_request", args);
    assert_eq!(edited["updated"], true, "{edited}");
    let run_args =
        json!({"workspace":"demo2","collection":"collection","request":"missing","environment":""});
    let denied_run = server.tool(7, "trove.run_request", run_args.clone());
    assert!(
        denied_run["error"]
            .as_str()
            .is_some_and(|s| s.contains("permission")
                || s.contains("denied")
                || s.contains("disabled")),
        "{denied_run}"
    );
    write_config(false, true, true);
    let allowed_run = server.tool(8, "trove.run_request", run_args);
    assert!(
        allowed_run["error"]
            .as_str()
            .is_some_and(|s| !s.contains("permission")
                && !s.contains("denied")
                && !s.contains("disabled")),
        "{allowed_run}"
    );
    let denied_edit = server.tool(9, "trove.update_request", json!({"workspace":"demo2","collection":"collection","request":"request-form","url":"https://example.invalid/other"}));
    assert!(denied_edit.get("error").is_some(), "{denied_edit}");
    write_config(false, false, false);
    assert_eq!(
        server.tool(10, "trove.list_workspaces", json!({})),
        json!([])
    );
    let revoked = server.tool(11, "trove.list_collections", json!({"workspace":"demo2"}));
    assert!(revoked.get("error").is_some(), "{revoked}");
}

#[tokio::test]
async fn update_request_keeps_comments_and_unrelated_fields() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);
    let mut input = update_input();
    input.url = Some("{{baseUrl}}/orders/v2".to_string());

    let result = parse_tool_text(&server.update_request(Parameters(input)).await);
    assert_eq!(result["updated"], true, "{result}");

    let source = fs::read_to_string(&fixture.request_path).expect("updated source");
    assert!(source.contains("# Request form fixture: keep this comment on form save."));
    assert!(source.contains("x-local-note:"));
    assert!(source.contains("timeout: 0"));
    assert!(source.contains("// old pre"));
    assert!(source.contains("test(\"keep me\""));
    assert!(source.contains("description: keep this description"));

    let parsed: Value = serde_yaml_ng::from_str(&source).expect("valid YAML");
    assert_eq!(parsed["http"]["url"], "{{baseUrl}}/orders/v2");
    assert_eq!(parsed["http"]["method"], "GET");
    assert_eq!(
        parsed["http"]["headers"][0]["description"],
        "keep this description"
    );
    assert_eq!(parsed["runtime"]["scripts"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn update_request_without_changes_does_not_rewrite_the_file() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let original = fs::read(&fixture.request_path).expect("original bytes");
    let server = server_for(&fixture.root);

    let result = parse_tool_text(&server.update_request(Parameters(update_input())).await);
    assert_eq!(result["updated"], true, "{result}");
    assert_eq!(fs::read(&fixture.request_path).expect("bytes"), original);

    let mut input = update_input();
    input.url = Some("{{baseUrl}}/orders".to_string());
    let result = parse_tool_text(&server.update_request(Parameters(input)).await);
    assert_eq!(result["updated"], true, "{result}");
    assert_eq!(fs::read(&fixture.request_path).expect("bytes"), original);
}

#[tokio::test]
async fn update_request_updates_headers_in_place_and_appends_new_rows() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);
    let mut input = update_input();
    input.headers = Some(json!([
        {"name": "X-Keep", "value": "new-value"},
        {"name": "X-Disabled", "value": "old", "disabled": true},
        {"name": "X-New", "value": "1", "disabled": true}
    ]));

    let result = parse_tool_text(&server.update_request(Parameters(input)).await);
    assert_eq!(result["updated"], true, "{result}");

    let source = fs::read_to_string(&fixture.request_path).expect("updated source");
    let parsed: Value = serde_yaml_ng::from_str(&source).expect("valid YAML");
    let headers = parsed["http"]["headers"].as_array().expect("headers array");
    assert_eq!(headers.len(), 3);
    assert_eq!(headers[0]["value"], "new-value");
    assert_eq!(headers[0]["description"], "keep this description");
    assert_eq!(headers[1]["disabled"], true);
    assert_eq!(headers[2]["name"], "X-New");
    assert_eq!(headers[2]["value"], "1");
    assert_eq!(headers[2]["disabled"], true);
}

#[tokio::test]
async fn update_request_updates_scripts_without_dropping_other_runtime_fields() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);
    let mut input = update_input();
    input.scripts = Some(json!([
        {"type": "before-request", "code": "// new pre\n"}
    ]));

    let result = parse_tool_text(&server.update_request(Parameters(input)).await);
    assert_eq!(result["updated"], true, "{result}");

    let source = fs::read_to_string(&fixture.request_path).expect("updated source");
    let parsed: Value = serde_yaml_ng::from_str(&source).expect("valid YAML");
    let scripts = parsed["runtime"]["scripts"]
        .as_array()
        .expect("scripts array");
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0]["type"], "before-request");
    assert_eq!(scripts[0]["code"], "// new pre\n");
    assert_eq!(parsed["http"]["headers"][0]["name"], "X-Keep");
}

#[tokio::test]
async fn get_request_omits_unparseable_json_body() {
    let fixture = workspace_with_request(
        "info:\n  name: JSONC fixture\n  type: http\nhttp:\n  method: POST\n  url: http://example.invalid/\n  body:\n    type: json\n    data: |\n      { // comment\n        \"password\": \"jsonc-secret-fixture\"\n      }\n",
    );
    let output = parse_tool_text(
        &server_for(&fixture.root)
            .get_request(Parameters(RequestInput {
                workspace: "demo".into(),
                collection: "collection".into(),
                request: "request-form".into(),
            }))
            .await,
    );
    assert!(
        !output.to_string().contains("jsonc-secret-fixture"),
        "{output}"
    );
    assert_eq!(output["body"]["data"], "[JSONC omitted]");
}

#[tokio::test]
async fn run_request_redacts_literal_auth_and_response_credentials() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local server");
    listener.set_nonblocking(true).expect("nonblocking");
    let address = listener.local_addr().expect("local address");
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(connection) => break connection,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accept local request: {error}"),
            }
        };
        stream
            .set_nonblocking(false)
            .expect("blocking client stream");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("write timeout");
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).expect("read request");
        let body = r#"{"echo":"literal-auth-fixture","access_token":"new-response-token","message":"visible"}"#;
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Custom-Key: literal-auth-fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
            .expect("write response");
    });
    let fixture = workspace_with_request(&format!(
        "info:\n  name: Auth fixture\n  type: http\nhttp:\n  method: GET\n  url: http://{address}/\n  auth:\n    type: apikey\n    key: X-Custom-Key\n    value: literal-auth-fixture\n    placement: header\n"
    ));
    let output = parse_tool_text(
        &server_for(&fixture.root)
            .run_request(Parameters(RunRequestInput {
                workspace: "demo".into(),
                collection: "collection".into(),
                request: "request-form".into(),
                environment: String::new(),
            }))
            .await,
    );
    server.join().expect("server");
    let text = output.to_string();
    assert!(!text.contains("literal-auth-fixture"), "{output}");
    assert!(!text.contains("new-response-token"), "{output}");
    assert!(text.contains("visible"), "{output}");
}

#[tokio::test]
async fn get_request_redacts_literal_credentials_in_headers_query_body_and_scripts() {
    let fixture = workspace_with_request(
        "info:\n  name: Secret fixture\n  type: http\nhttp:\n  method: POST\n  url: https://example.invalid/path?access_token=url-secret-fixture\n  headers:\n    - name: Authorization\n      value: Bearer header-secret-fixture\n    - name: X-Business\n      value: visible\n  params:\n    - name: api_key\n      value: query-secret-fixture\n      type: query\n  auth:\n    type: bearer\n    token: auth-secret-fixture\n  body:\n    type: json\n    data: '{\"password\":\"body-secret-fixture\",\"name\":\"visible\"}'\nruntime:\n  scripts:\n    - type: before-request\n      code: console.log('auth-secret-fixture')\n",
    );
    let output = parse_tool_text(
        &server_for(&fixture.root)
            .get_request(Parameters(RequestInput {
                workspace: "demo".into(),
                collection: "collection".into(),
                request: "request-form".into(),
            }))
            .await,
    );
    let text = output.to_string();
    for secret in [
        "url-secret-fixture",
        "header-secret-fixture",
        "query-secret-fixture",
        "auth-secret-fixture",
        "body-secret-fixture",
    ] {
        assert!(!text.contains(secret), "secret leaked in {output}");
    }
    assert!(text.contains("visible"), "{output}");
}

#[tokio::test]
async fn run_request_redacts_dotenv_values_from_logs_errors_headers_and_body() {
    let dotenv_value = "fake-saml-response-for-mcp-test";
    let body = format!("dealer=demo;SAMLResponse={dotenv_value}");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local response server");
    listener
        .set_nonblocking(true)
        .expect("set bounded accept mode");
    let address = listener.local_addr().expect("local address");
    let response_body = body.clone();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(connection) => break connection,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accept local request before deadline: {error}"),
            }
        };
        stream
            .set_nonblocking(false)
            .expect("blocking client stream");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set bounded request read");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("set bounded response write");
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).expect("read local request");
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nLocation: /callback?SAMLResponse={dotenv_value}\r\nX-Business-Label: dealer-demo\r\nX-OMP-Token: server-echoed-omp-token\r\nX-JWT-Token: server-echoed-jwt-token\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        )
        .expect("write local response");
    });

    let fixture = workspace_with_request(&format!(
        "info:\n  name: SAML request\n  type: http\nhttp:\n  method: GET\n  url: http://{address}/saml\n  headers:\n    - name: X-SAML-Response\n      value: '{{{{portal-saml-response}}}}'\nruntime:\n  scripts:\n    - type: before-request\n      code: console.log(bru.interpolate(\"{{{{portal-saml-response}}}}\"))\n"
    ));
    fs::create_dir_all(fixture.root.join("environments")).expect("workspace environments");
    fs::write(
        fixture.root.join("environments/dev.yml"),
        "name: dev\nvariables:\n  - name: portal-saml-response\n    value: '{{process.env.TROVE_FAKE_SAML_RESPONSE}}'\n  - name: dealer-name\n    value: dealer-demo\n",
    )
    .expect("write workspace environment");
    let collection_root = fixture.request_path.parent().expect("collection directory");
    fs::write(
        collection_root.join(".env"),
        format!("TROVE_FAKE_SAML_RESPONSE={dotenv_value}\n"),
    )
    .expect("write fake collection dotenv");
    fs::write(
        collection_root.join("failure.yml"),
        "info:\n  name: SAML failure\n  type: http\nhttp:\n  method: GET\n  url: http://127.0.0.1/unused\n  headers:\n    - name: X-SAML-Response\n      value: '{{portal-saml-response}}'\nruntime:\n  scripts:\n    - type: before-request\n      code: throw new Error(bru.interpolate(\"{{portal-saml-response}}\"))\n",
    )
    .expect("write error request");

    let server_handle = server_for(&fixture.root);
    let output = parse_tool_text(
        &server_handle
            .run_request(Parameters(RunRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "request-form".to_string(),
                environment: "dev".to_string(),
            }))
            .await,
    );
    server.join().expect("local server thread");

    let output_text = output.to_string();
    assert!(!output_text.contains(dotenv_value), "{output}");
    assert!(output_text.contains("***"), "{output}");
    assert!(output_text.contains("dealer-demo"), "{output}");
    assert_eq!(output["body"], "dealer=demo;SAMLResponse=***");
    let headers = output["headers"].as_array().expect("response headers");
    let location = headers
        .iter()
        .find(|header| {
            header[0]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("location"))
        })
        .expect("location response header");
    let business = headers
        .iter()
        .find(|header| header[0] == "x-business-label")
        .expect("business response header");
    let omp_token = headers
        .iter()
        .find(|header| header[0] == "x-omp-token")
        .expect("OMP token response header");
    let jwt_token = headers
        .iter()
        .find(|header| header[0] == "x-jwt-token")
        .expect("JWT token response header");
    assert_eq!(location[1], "/callback?SAMLResponse=***");
    assert_eq!(business[1], "dealer-demo");
    assert_eq!(omp_token[1], "***");
    assert_eq!(jwt_token[1], "***");

    let failure = parse_tool_text(
        &server_handle
            .run_request(Parameters(RunRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "failure".to_string(),
                environment: "dev".to_string(),
            }))
            .await,
    );
    assert!(!failure.to_string().contains(dotenv_value), "{failure}");
    assert!(
        failure["error"]
            .as_str()
            .is_some_and(|error| error.contains("***"))
    );
}

#[tokio::test]
async fn mcp_can_create_folders_and_requests() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);

    let created_folder = parse_tool_text(
        &server
            .create_folder(Parameters(CreateFolderInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                parent: None,
                name: "api".to_string(),
            }))
            .await,
    );
    assert_eq!(created_folder["created"], true, "{created_folder}");
    assert_eq!(created_folder["path"], "api");
    assert!(fixture.root.join("collection/api").is_dir());

    let created_request = parse_tool_text(
        &server
            .create_request(Parameters(CreateRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                parent: Some("api".to_string()),
                name: "列表".to_string(),
                filename: None,
                method: Some("POST".to_string()),
                url: Some("https://example.test/list".to_string()),
                source: None,
            }))
            .await,
    );
    assert_eq!(created_request["created"], true, "{created_request}");
    let request_path = fixture.root.join("collection/api/列表.yml");
    assert!(request_path.is_file());
    let parsed: Value =
        serde_yaml_ng::from_str(&fs::read_to_string(&request_path).expect("request source"))
            .expect("request YAML");
    assert_eq!(parsed["info"]["name"], "列表");
    assert_eq!(parsed["http"]["method"], "POST");
    assert_eq!(parsed["http"]["url"], "https://example.test/list");

    let traversal = parse_tool_text(
        &server
            .create_folder(Parameters(CreateFolderInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                parent: Some("../outside".to_string()),
                name: "escaped".to_string(),
            }))
            .await,
    );
    assert!(traversal["error"].as_str().is_some(), "{traversal}");
    assert!(!fixture.root.join("outside").exists());
}

#[tokio::test]
async fn mcp_can_rename_move_clone_and_delete_requests() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    fs::create_dir_all(fixture.root.join("collection/archive")).expect("archive folder");
    let server = server_for(&fixture.root);

    let renamed = parse_tool_text(
        &server
            .rename_request(Parameters(RenameRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "request-form".to_string(),
                name: "订单".to_string(),
            }))
            .await,
    );
    assert_eq!(renamed["renamed"], true, "{renamed}");
    let renamed_path = fixture.root.join("collection/订单.yml");
    assert!(renamed_path.is_file());
    assert!(!fixture.request_path.exists());
    let source = fs::read_to_string(&renamed_path).expect("renamed source");
    assert!(source.contains("# Request form fixture: keep this comment on form save."));
    let parsed: Value = serde_yaml_ng::from_str(&source).expect("renamed YAML");
    assert_eq!(parsed["info"]["name"], "订单");

    let moved = parse_tool_text(
        &server
            .move_request(Parameters(MoveRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "订单".to_string(),
                parent: Some("archive".to_string()),
            }))
            .await,
    );
    assert_eq!(moved["moved"], true, "{moved}");
    let moved_path = fixture.root.join("collection/archive/订单.yml");
    assert!(moved_path.is_file());
    assert!(!renamed_path.exists());

    let cloned = parse_tool_text(
        &server
            .clone_request(Parameters(CloneRequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "archive/订单".to_string(),
                name: "订单副本".to_string(),
                parent: None,
            }))
            .await,
    );
    assert_eq!(cloned["cloned"], true, "{cloned}");
    let cloned_path = fixture.root.join("collection/archive/订单副本.yml");
    assert!(cloned_path.is_file());
    assert!(moved_path.is_file());
    let cloned_parsed: Value =
        serde_yaml_ng::from_str(&fs::read_to_string(&cloned_path).expect("cloned source"))
            .expect("cloned YAML");
    assert_eq!(cloned_parsed["info"]["name"], "订单副本");

    let deleted = parse_tool_text(
        &server
            .delete_request(Parameters(RequestInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                request: "archive/订单副本".to_string(),
            }))
            .await,
    );
    assert_eq!(deleted["deleted"], true, "{deleted}");
    assert!(!cloned_path.exists());
}

#[tokio::test]
async fn mcp_can_create_collection_in_workspace() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);

    let created = parse_tool_text(
        &server
            .create_collection(Parameters(CreateCollectionInput {
                workspace: "demo".to_string(),
                name: "New Collection".to_string(),
                folder_name: "new-collection".to_string(),
            }))
            .await,
    );
    assert_eq!(created["created"], true, "{created}");
    assert_eq!(created["path"], "new-collection");
    assert!(
        fixture
            .root
            .join("new-collection/opencollection.yml")
            .is_file()
    );
    let manifest = fs::read_to_string(fixture.root.join("workspace.yml")).expect("manifest");
    assert!(manifest.contains("new-collection"), "{manifest}");
}

#[tokio::test]
async fn mcp_can_manage_workspace_environments() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    let server = server_for(&fixture.root);

    let created = parse_tool_text(
        &server
            .create_environment(Parameters(CreateEnvironmentInput {
                workspace: "demo".to_string(),
                name: "staging".to_string(),
                source: None,
            }))
            .await,
    );
    assert_eq!(created["created"], true, "{created}");
    let env_file = fixture.root.join("environments/staging.yml");
    assert!(env_file.is_file());

    let listed = parse_tool_text(
        &server
            .list_environments(Parameters(WorkspaceAliasInput {
                workspace: "demo".to_string(),
            }))
            .await,
    );
    assert!(
        listed["environments"]
            .as_array()
            .expect("environments")
            .iter()
            .any(|environment| environment["name"] == "staging"),
        "{listed}"
    );

    let source = "name: staging\nvariables:\n  - name: base\n    value: https://staging.example\n";
    let saved = parse_tool_text(
        &server
            .save_environment_source(Parameters(SaveEnvironmentSourceInput {
                workspace: "demo".to_string(),
                name: "staging".to_string(),
                source: source.to_string(),
                expected_hash: None,
            }))
            .await,
    );
    assert_eq!(saved["saved"], true, "{saved}");
    assert_eq!(fs::read_to_string(&env_file).expect("saved env"), source);
    let hash = saved["source_hash"]
        .as_str()
        .expect("source hash")
        .to_string();

    let stale = parse_tool_text(
        &server
            .save_environment_source(Parameters(SaveEnvironmentSourceInput {
                workspace: "demo".to_string(),
                name: "staging".to_string(),
                source: "name: staging\nvariables: []\n".to_string(),
                expected_hash: Some("deadbeef".to_string()),
            }))
            .await,
    );
    assert!(stale["error"].as_str().is_some(), "{stale}");
    assert_eq!(
        fs::read_to_string(&env_file).expect("env unchanged"),
        source
    );

    let matching = parse_tool_text(
        &server
            .save_environment_source(Parameters(SaveEnvironmentSourceInput {
                workspace: "demo".to_string(),
                name: "staging".to_string(),
                source: "name: staging\nvariables: []\n".to_string(),
                expected_hash: Some(hash),
            }))
            .await,
    );
    assert_eq!(matching["saved"], true, "{matching}");

    let deleted = parse_tool_text(
        &server
            .delete_environment(Parameters(DeleteEnvironmentInput {
                workspace: "demo".to_string(),
                name: "staging".to_string(),
            }))
            .await,
    );
    assert_eq!(deleted["deleted"], true, "{deleted}");
    assert!(!env_file.exists());
}

#[tokio::test]
async fn mcp_can_save_folder_and_collection_config_sources() {
    let fixture = workspace_with_request(&fixture("request-form.yml"));
    fs::create_dir_all(fixture.root.join("collection/api")).expect("api folder");
    let server = server_for(&fixture.root);

    let folder_source = "info:\n  name: API\n  type: folder\nrequest:\n  headers:\n    - name: X-Api\n      value: keep\n";
    let saved_folder = parse_tool_text(
        &server
            .save_folder_config(Parameters(SaveFolderConfigInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                path: "api".to_string(),
                source: folder_source.to_string(),
                expected_hash: None,
            }))
            .await,
    );
    assert_eq!(saved_folder["saved"], true, "{saved_folder}");
    let folder_file = fixture.root.join("collection/api/folder.yml");
    assert_eq!(
        fs::read_to_string(&folder_file).expect("folder config"),
        folder_source
    );

    let stale = parse_tool_text(
        &server
            .save_folder_config(Parameters(SaveFolderConfigInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                path: "api".to_string(),
                source: "info:\n  name: Stale\n  type: folder\n".to_string(),
                expected_hash: Some("deadbeef".to_string()),
            }))
            .await,
    );
    assert!(stale["error"].as_str().is_some(), "{stale}");
    assert_eq!(
        fs::read_to_string(&folder_file).expect("folder unchanged"),
        folder_source
    );

    let collection_source = "opencollection: 1.0.0\ninfo:\n  name: Renamed Collection\n";
    let saved_collection = parse_tool_text(
        &server
            .save_collection_source(Parameters(SaveCollectionSourceInput {
                workspace: "demo".to_string(),
                collection: "collection".to_string(),
                source: collection_source.to_string(),
                expected_hash: None,
            }))
            .await,
    );
    assert_eq!(saved_collection["saved"], true, "{saved_collection}");
    assert_eq!(
        fs::read_to_string(fixture.root.join("collection/opencollection.yml"))
            .expect("root source"),
        collection_source
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mcp_requests_for_the_same_context_are_serialized() {
    use bytes::Bytes;
    use http_body_util::Full;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use std::convert::Infallible;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let server_peak = peak.clone();
    let server = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (active, peak) = (active.clone(), server_peak.clone());
            tokio::spawn(async move {
                let handler = service_fn(move |_: hyper::Request<hyper::body::Incoming>| {
                    let (active, peak) = (active.clone(), peak.clone());
                    async move {
                        let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(count, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        active.fetch_sub(1, Ordering::SeqCst);
                        Ok::<_, Infallible>(hyper::Response::new(Full::new(Bytes::from_static(
                            b"ok",
                        ))))
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), handler)
                    .await;
            });
        }
    });
    let fixture = workspace_with_request(&format!(
        "info:\n  name: Queue fixture\n  type: http\nhttp:\n  method: GET\n  url: http://{address}/\n"
    ));
    let mcp = server_for(&fixture.root);
    let input = || {
        Parameters(RunRequestInput {
            workspace: "demo".into(),
            collection: "collection".into(),
            request: "request-form".into(),
            environment: String::new(),
        })
    };
    let (one, two, three) = tokio::join!(
        mcp.run_request(input()),
        mcp.run_request(input()),
        mcp.run_request(input()),
    );
    server.abort();
    for result in [one, two, three] {
        assert_eq!(parse_tool_text(&result)["status"], 200, "{result}");
    }
    assert_eq!(
        peak.load(Ordering::SeqCst),
        1,
        "same-context MCP calls must run serially"
    );
}
