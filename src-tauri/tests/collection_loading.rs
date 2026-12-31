use rust_api_client_lib::collection::{
    Collection, DiagnosticKind, Item, LoadError, RequestStatus, discover_collection_roots,
    load_collection,
};
use rust_api_client_lib::draft::{MultipartPart, MultipartPartValue, RequestDraft, ResolvedBody};
use rust_api_client_lib::variables::VariableContext;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[cfg(unix)]
#[test]
fn warns_about_existing_windows_incompatible_names_without_blocking_requests() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("opencollection.yml"), ROOT_COLLECTION).unwrap();
    fs::create_dir(temp.path().join("CON")).unwrap();
    let request =
        "info:\n  name: Demo\n  type: http\nhttp:\n  method: GET\n  url: https://example.test\n";
    fs::write(temp.path().join("CON/bad?name.yml"), request).unwrap();
    fs::write(temp.path().join("valid.yml"), request).unwrap();

    let collection = load_collection(temp.path()).unwrap();
    assert!(collection.requests.contains_key("CON/bad?name"));
    for suffix in ["CON", "CON/bad?name.yml"] {
        assert!(
            diagnostics_for(&collection, suffix)
                .iter()
                .any(|diagnostic| {
                    diagnostic.kind == DiagnosticKind::UnsupportedFeature
                        && !diagnostic.blocks_execution
                        && diagnostic.message.contains("Windows")
                }),
            "missing non-blocking warning for {suffix}"
        );
    }
    assert!(
        !diagnostics_for(&collection, "valid.yml")
            .iter()
            .any(|diagnostic| diagnostic.message.contains("Windows"))
    );
}

const ROOT_COLLECTION: &str = r#"
opencollection: 1.0.0
info:
  name: Demo Collection
request:
  headers:
    - name: X-Collection
      value: collection
  variables:
    - name: baseUrl
      value: http://127.0.0.1:8080
  scripts:
    - type: before-request
      code: |
        console.log("collection before");
  auth:
    type: bearer
    token: collection-token
config:
  environments: []
items: []
"#;

const DEV_ENV: &str = r#"
name: dev
variables:
  - name: token
    value: old-token
"#;

const FOLDER: &str = r#"
info:
  name: Dealers
  type: folder
request:
  headers:
    - name: X-Folder
      value: dealers
"#;

const LIST_REQUEST: &str = r#"
info:
  name: List dealers
  type: http
http:
  method: GET
  url: "{{baseUrl}}/dealers"
  headers:
    - name: X-Request
      value: "1"
runtime:
  scripts:
    - type: before-request
      code: console.log("request before")
"#;

const LOGIN_REQUEST: &str = r#"
info:
  name: APP 登陆
  type: http
http:
  method: POST
  url: "{{baseUrl}}/login"
  body:
    type: json
    data: |
      {"username":"demo"}
"#;

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture dir");
    }
    fs::write(path, contents).expect("write fixture file");
}

fn valid_collection() -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "opencollection.yml", ROOT_COLLECTION);
    write(dir.path(), "environments/dev.yml", DEV_ENV);
    write(dir.path(), "dealers/folder.yml", FOLDER);
    write(dir.path(), "dealers/list.yml", LIST_REQUEST);
    write(dir.path(), "_auth/APP登陆.yaml", LOGIN_REQUEST);
    dir
}

fn find_folder<'a>(
    items: &'a [Item],
    name: &str,
) -> Option<&'a rust_api_client_lib::collection::Folder> {
    items.iter().find_map(|item| match item {
        Item::Folder(folder) if folder.name == name => Some(folder.as_ref()),
        Item::Folder(folder) => find_folder(&folder.items, name),
        _ => None,
    })
}

fn diagnostics_for<'a>(
    collection: &'a Collection,
    suffix: &str,
) -> Vec<&'a rust_api_client_lib::collection::Diagnostic> {
    collection
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.path.to_string_lossy().ends_with(suffix))
        .collect()
}

#[test]
fn loads_directory_collection_with_environments_folders_and_requests() {
    let dir = valid_collection();
    let loaded = load_collection(dir.path()).expect("valid collection should load");
    let collection = loaded;

    assert_eq!(collection.info.name.as_deref(), Some("Demo Collection"));
    assert_eq!(collection.environments.len(), 1);
    assert_eq!(collection.environments[0].name, "dev");
    assert_eq!(collection.environments[0].variables[0].name, "token");
    assert_eq!(
        collection.defaults.headers[0].name, "X-Collection",
        "collection default headers should be queryable"
    );
    assert_eq!(collection.defaults.scripts.len(), 1);

    let folder = find_folder(&collection.items, "Dealers").expect("folder should be in tree");
    assert_eq!(folder.items.len(), 1, "folder should contain the request");
    assert_eq!(folder.defaults.headers[0].name, "X-Folder");

    assert!(collection.requests.contains_key("dealers/list"));
    assert!(
        collection.requests.contains_key("_auth/APP登陆"),
        ".yaml requests should be loaded too"
    );

    let list = &collection.requests["dealers/list"];
    assert_eq!(list.method.as_deref(), Some("GET"));
    assert_eq!(list.url.as_deref(), Some("{{baseUrl}}/dealers"));
    assert_eq!(list.status, RequestStatus::Executable);
    assert_eq!(list.headers[0].name, "X-Folder");
    assert_eq!(list.headers[1].name, "X-Request");
    assert_eq!(
        list.own_headers.len(),
        1,
        "only request-file headers are editable in the request form"
    );
    assert_eq!(list.own_headers[0].name, "X-Request");

    let login = &collection.requests["_auth/APP登陆"];
    assert_eq!(login.method.as_deref(), Some("POST"));
    assert_eq!(login.status, RequestStatus::Executable);
}

#[test]
fn empty_multipart_form_without_data_loads_and_resolves() {
    let dir = valid_collection();
    let empty_source = r#"
info:
  name: Empty multipart
  type: http
http:
  method: GET
  url: http://127.0.0.1/empty
  body:
    type: multipart-form
"#;
    let populated_source = r#"
info:
  name: Populated multipart
  type: http
http:
  method: GET
  url: http://127.0.0.1/populated
  body:
    type: multipart-form
    data:
      - name: field
        type: text
        value: kept
"#;
    write(dir.path(), "empty-multipart.yml", empty_source);
    write(dir.path(), "populated-multipart.yml", populated_source);

    let collection = load_collection(dir.path()).expect("load collection");
    let empty = &collection.requests["empty-multipart"];
    assert_eq!(
        empty.status,
        RequestStatus::Executable,
        "diagnostics: {:?}",
        empty.diagnostics
    );
    assert!(
        !empty
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::SchemaViolation)
    );
    assert!(
        empty
            .body
            .as_ref()
            .is_some_and(|body| body.get("data").is_none())
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("empty-multipart.yml")).expect("read source"),
        empty_source,
        "loading must preserve the collection file"
    );

    let resolved = RequestDraft::from_collection(&collection, empty)
        .resolve(&VariableContext::default())
        .expect("empty multipart body should resolve");
    assert_eq!(resolved.body, Some(ResolvedBody::Multipart(Vec::new())));

    let populated = &collection.requests["populated-multipart"];
    assert_eq!(populated.status, RequestStatus::Executable);
    let resolved = RequestDraft::from_collection(&collection, populated)
        .resolve(&VariableContext::default())
        .expect("multipart data should still resolve");
    assert_eq!(
        resolved.body,
        Some(ResolvedBody::Multipart(vec![MultipartPart {
            name: "field".to_string(),
            value: MultipartPartValue::Text("kept".to_string()),
            content_type: None,
        }]))
    );
}

#[test]
fn resolves_requests_only_by_collection_relative_path() {
    let dir = valid_collection();
    let collection = load_collection(dir.path()).expect("load");

    assert_eq!(
        collection
            .resolve_request("_auth/APP登陆")
            .expect("relative path should resolve")
            .name,
        "APP 登陆"
    );
    assert!(collection.resolve_request("APP 登陆").is_err());
    assert!(collection.resolve_request("../outside").is_err());
    assert!(collection.resolve_request("/absolute/path").is_err());
    assert!(collection.resolve_request("missing").is_err());
}

#[test]
fn broken_yaml_is_reported_with_file_path_and_is_not_executable() {
    let dir = valid_collection();
    write(dir.path(), "broken.yml", "http: [unterminated\n");

    let loaded = load_collection(dir.path()).expect("collection still loads");
    let diagnostics = diagnostics_for(&loaded, "broken.yml");
    assert!(
        !diagnostics.is_empty(),
        "broken file should produce a diagnostic"
    );
    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.kind == DiagnosticKind::InvalidYaml && diagnostic.blocks_execution
        }),
        "diagnostic should identify invalid YAML and block execution"
    );
    assert!(!loaded.requests.contains_key("broken"));
}

#[test]
fn request_missing_url_or_method_is_not_executable() {
    let dir = valid_collection();
    write(
        dir.path(),
        "incomplete.yml",
        r#"
info:
  name: Incomplete
  type: http
http:
  method: GET
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    let request = &loaded.requests["incomplete"];
    assert_eq!(request.status, RequestStatus::Blocked);
    assert!(
        request
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::MissingExecutionField),
        "missing URL should be reported as a missing execution field"
    );
}

#[test]
fn unsupported_folder_script_stages_block_child_requests() {
    let dir = valid_collection();
    write(
        dir.path(),
        "dealers/folder.yml",
        r#"
info:
  name: Dealers
  type: folder
request:
  scripts:
    - type: tests
      code: console.log("folder script")
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    let request = &loaded.requests["dealers/list"];
    assert_eq!(
        request.status,
        RequestStatus::Blocked,
        "unknown folder script stages are unsupported and should block child requests"
    );
    assert!(
        request
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::UnsupportedFeature)
    );
}

#[test]
fn unknown_fields_are_reported_and_block_execution() {
    let dir = valid_collection();
    let path = dir.path().join("unknown.yml");
    write(
        dir.path(),
        "unknown.yml",
        r#"
info:
  name: Unknown field
  type: http
http:
  method: GET
  url: http://127.0.0.1/unknown
  unexpected: true
"#,
    );
    let before = fs::read(&path).expect("read fixture");

    let loaded = load_collection(dir.path()).expect("load");
    assert_eq!(
        fs::read(&path).expect("read fixture"),
        before,
        "loader must not rewrite files"
    );

    let request = &loaded.requests["unknown"];
    assert_eq!(request.status, RequestStatus::Blocked);
    assert!(
        request
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::SchemaViolation)
    );
}

#[test]
fn hidden_and_git_directories_are_skipped() {
    let dir = valid_collection();
    write(dir.path(), ".git/evil.yml", LIST_REQUEST);
    write(dir.path(), ".hidden/evil.yml", LIST_REQUEST);

    let loaded = load_collection(dir.path()).expect("load");
    assert!(!loaded.requests.contains_key(".git/evil"));
    assert!(!loaded.requests.contains_key(".hidden/evil"));
}

#[test]
fn duplicate_request_paths_are_reported_without_guessing() {
    let dir = valid_collection();
    write(dir.path(), "dealers/list.yaml", LIST_REQUEST);

    let loaded = load_collection(dir.path()).expect("load");
    let duplicates: Vec<_> = loaded
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.kind == DiagnosticKind::DuplicatePath)
        .collect();
    assert_eq!(duplicates.len(), 1, "one duplicate should be reported");
    assert_eq!(
        loaded.requests["dealers/list"].status,
        RequestStatus::Blocked
    );
}

#[test]
fn duplicate_environment_names_are_a_load_error() {
    let dir = valid_collection();
    write(
        dir.path(),
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info:
  name: Duplicate env
config:
  environments:
    - name: dev
      variables:
        - name: baseUrl
          value: http://127.0.0.1:8080
"#,
    );

    let error = load_collection(dir.path()).expect_err("duplicate env must be fatal");
    match error {
        LoadError::DuplicateEnvironment { name, .. } => assert_eq!(name, "dev"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn schema_snapshot_is_the_pinned_opencollection_1_0_0() {
    let schema = include_bytes!("../resources/opencollection-1.0.0.schema.json");
    let digest = Sha256::digest(schema);
    let digest_hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        digest_hex,
        "2a6e466cbc2cf7d1a53b5a3eff3c9d7d8d175da4521c3bc8d278b52c3ec7b4d8"
    );
    let value: serde_json::Value = serde_json::from_slice(schema).expect("schema is JSON");
    assert_eq!(
        value["$id"],
        "https://schema.opencollection.com/opencollection/v1.0.0.json"
    );
}

#[test]
fn root_file_missing_is_a_load_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = load_collection(dir.path()).expect_err("missing root must fail");
    assert!(matches!(error, LoadError::MissingRoot { .. }));
}

#[test]
fn unsupported_auth_and_runtime_actions_block_the_request() {
    let dir = valid_collection();
    write(
        dir.path(),
        "unsupported.yml",
        r#"
info:
  name: Unsupported capabilities
  type: http
http:
  method: GET
  url: http://127.0.0.1:8080/unsupported
  auth:
    type: digest
    username: user
    password: secret
runtime:
  actions:
    - type: set-variable
      phase: before-request
      selector:
        expression: "$.token"
        method: jsonq
      variable:
        name: token
        scope: environment
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    let request = &loaded.requests["unsupported"];
    assert_eq!(request.status, RequestStatus::Blocked);
    let unsupported: Vec<_> = request
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.kind == DiagnosticKind::UnsupportedFeature)
        .collect();
    assert_eq!(
        unsupported.len(),
        2,
        "unsupported auth and runtime actions should each be reported"
    );
}

#[test]
fn supported_api_key_and_oauth2_token_auth_do_not_block_requests() {
    let dir = valid_collection();
    write(
        dir.path(),
        "api-key.yml",
        r#"
info:
  name: API key
  type: http
http:
  method: GET
  url: http://127.0.0.1:8080/api-key
  auth:
    type: apikey
    key: X-API-Key
    value: secret
    placement: header
"#,
    );
    write(
        dir.path(),
        "oauth2.yml",
        r#"
info:
  name: OAuth2 token
  type: http
http:
  method: GET
  url: http://127.0.0.1:8080/oauth2
  auth:
    type: oauth2
    flow: client_credentials
    accessTokenUrl: http://127.0.0.1:8080/token
    credentials:
      clientId: client
      clientSecret: secret
    tokenConfig:
      id: accessToken
      placement:
        header: Authorization
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");

    assert_eq!(loaded.requests["api-key"].status, RequestStatus::Executable);
    assert_eq!(loaded.requests["oauth2"].status, RequestStatus::Executable);
}

#[test]
fn client_certificates_are_loaded_as_supported_workspace_configuration() {
    let dir = valid_collection();
    write(
        dir.path(),
        "opencollection.yml",
        r#"
opencollection: 1.0.0
info:
  name: Demo
config:
  clientCertificates:
    - domain: api.example.test
      type: pem
      certificateFilePath: client-cert.pem
      privateKeyFilePath: client-key.pem
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");

    assert_eq!(loaded.client_certificates.len(), 1);
    assert_eq!(loaded.client_certificates[0]["domain"], "api.example.test");
    assert!(
        !loaded
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.field.as_deref() == Some("/config/clientCertificates"))
    );
}

#[test]
fn folder_auth_blocks_child_requests() {
    let dir = valid_collection();
    write(
        dir.path(),
        "dealers/folder.yml",
        r#"
info:
  name: Dealers
  type: folder
request:
  auth:
    type: bearer
    token: folder-token
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    let request = &loaded.requests["dealers/list"];
    assert_eq!(request.status, RequestStatus::Blocked);
    assert!(request.diagnostics.iter().any(|diagnostic| {
        diagnostic.kind == DiagnosticKind::UnsupportedFeature
            && diagnostic.field.as_deref() == Some("/request/auth")
    }));
}

#[test]
fn unsupported_environment_features_are_reported() {
    let dir = valid_collection();
    write(
        dir.path(),
        "environments/local.yml",
        r#"
name: local
dotEnvFilePath: .env
variables: []
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    assert!(loaded.diagnostics().iter().any(|diagnostic| {
        diagnostic.kind == DiagnosticKind::UnsupportedFeature
            && diagnostic.field.as_deref() == Some("/dotEnvFilePath")
    }));
}

#[test]
fn typed_variable_values_are_normalized() {
    let dir = valid_collection();
    write(
        dir.path(),
        "typed.yml",
        r#"
info:
  name: Typed
  type: http
http:
  method: GET
  url: http://127.0.0.1/typed
runtime:
  variables:
    - name: typed
      value:
        type: string
        data: hello
    - name: number
      value:
        type: number
        data: "42"
    - name: boolean
      value:
        type: boolean
        data: "true"
"#,
    );

    let loaded = load_collection(dir.path()).expect("load");
    let request = &loaded.requests["typed"];
    assert_eq!(request.variables[0].value, Some(serde_json::json!("hello")));
    assert_eq!(request.variables[1].value, Some(serde_json::json!(42)));
    assert_eq!(request.variables[2].value, Some(serde_json::json!(true)));
}

#[test]
fn discovers_sibling_collections_in_a_workspace_directory() {
    let workspace = tempfile::tempdir().expect("tempdir");
    write(
        workspace.path(),
        "Alpha/opencollection.yml",
        ROOT_COLLECTION,
    );
    write(
        workspace.path(),
        "Beta/opencollection.yaml",
        ROOT_COLLECTION,
    );
    write(workspace.path(), "Notes/readme.txt", "not a collection");
    write(
        workspace.path(),
        ".hidden/opencollection.yml",
        ROOT_COLLECTION,
    );

    let roots = discover_collection_roots(workspace.path()).expect("discover");
    let names: Vec<String> = roots
        .iter()
        .map(|root| root.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["Alpha", "Beta"]);
}

#[test]
fn collection_directory_is_not_expanded_into_child_collections() {
    let dir = valid_collection();
    write(dir.path(), "nested/opencollection.yml", ROOT_COLLECTION);

    let roots = discover_collection_roots(dir.path()).expect("discover");
    assert_eq!(roots.len(), 1);
    let canonical = fs::canonicalize(dir.path()).expect("canonical");
    assert_eq!(roots[0], canonical);
}

#[test]
fn reports_when_no_collection_is_found() {
    let workspace = tempfile::tempdir().expect("tempdir");
    write(workspace.path(), "Plain/readme.txt", "nothing here");

    match discover_collection_roots(workspace.path()) {
        Err(LoadError::NoCollections { .. }) => {}
        other => panic!("expected NoCollections, got {other:?}"),
    }
}

#[test]
fn reports_missing_directory_when_discovering() {
    let workspace = tempfile::tempdir().expect("tempdir");
    let missing = workspace.path().join("missing");

    match discover_collection_roots(&missing) {
        Err(LoadError::MissingRoot { .. }) => {}
        other => panic!("expected MissingRoot, got {other:?}"),
    }
}
