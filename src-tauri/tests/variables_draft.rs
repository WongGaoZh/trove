use rust_api_client_lib::collection::{Header, Param};
use rust_api_client_lib::draft::{
    DraftError, MultipartPartValue, RequestDraft, ResolvedBody, render_jsonc,
};
use rust_api_client_lib::variables::{MAX_EXPANSION_DEPTH, VariableContext, VariableError};
use serde_json::{Value, json};

fn context() -> VariableContext {
    let mut context = VariableContext::default();
    context.set_collection_default_var("baseUrl", json!("http://collection"));
    context.set_request_file_var("baseUrl", json!("http://request"));
    context.set_env_file_var("baseUrl", json!("http://environment"));
    context.set_env_private_var("baseUrl", json!("http://private"));
    context.set_env_var("baseUrl", json!("http://session"));
    context.set_request_var("baseUrl", json!("http://temporary"));
    context
}

#[test]
fn variable_priority_is_request_temp_then_session_then_private_then_env_then_request_then_collection()
 {
    let mut context = context();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://temporary"
    );

    context.request_temp.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://session"
    );

    context.environment_session.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://private"
    );

    context.environment_private.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://environment"
    );

    context.environment_file.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://request"
    );

    context.request_file.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap(),
        "http://collection"
    );

    context.collection_defaults.clear();
    assert_eq!(
        context.interpolate("{{baseUrl}}").unwrap_err(),
        VariableError::Missing {
            name: "baseUrl".to_string()
        }
    );
}

#[test]
fn empty_string_is_different_from_a_missing_variable() {
    let mut context = VariableContext::default();
    context.set_request_var("empty", json!(""));

    assert_eq!(context.interpolate("{{empty}}").unwrap(), "");
    assert!(matches!(
        context.interpolate("{{missing}}").unwrap_err(),
        VariableError::Missing { .. }
    ));
}

#[test]
fn scalar_values_are_interpolated_but_objects_are_not_scalars() {
    let mut context = VariableContext::default();
    context.set_request_var("number", json!(8080));
    context.set_request_var("enabled", json!(true));
    context.set_request_var("nothing", Value::Null);
    context.set_request_var("object", json!({"a": 1}));

    assert_eq!(
        context
            .interpolate("{{number}}/{{enabled}}/{{nothing}}")
            .unwrap(),
        "8080/true/null"
    );
    assert_eq!(
        context.interpolate("{{object}}").unwrap_err(),
        VariableError::NotScalar {
            name: "object".to_string()
        }
    );
}

#[test]
fn cycles_are_reported_with_the_chain() {
    let mut context = VariableContext::default();
    context.set_request_var("a", json!("{{b}}"));
    context.set_request_var("b", json!("{{a}}"));

    match context.interpolate("{{a}}").unwrap_err() {
        VariableError::Cycle { chain } => assert!(chain.contains("a") && chain.contains("b")),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn expansion_stops_after_eight_levels() {
    let mut context = VariableContext::default();
    for index in 1..=MAX_EXPANSION_DEPTH {
        context.set_request_var(
            format!("v{index}"),
            json!(format!("{{{{v{}}}}}", index + 1)),
        );
    }
    context.set_request_var(format!("v{}", MAX_EXPANSION_DEPTH + 1), json!("finished"));

    assert!(matches!(
        context.interpolate("{{v1}}").unwrap_err(),
        VariableError::DepthExceeded { max } if max == MAX_EXPANSION_DEPTH
    ));
}

#[test]
fn collection_context_uses_loaded_variables_and_skips_disabled_ones() {
    use rust_api_client_lib::collection::load_collection;
    use std::fs;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        r#"
opencollection: 1.0.0
info:
  name: Variables
request:
  headers:
    - name: X-Collection
      value: collection
  variables:
    - name: collectionVar
      value: collection
    - name: disabledVar
      value: disabled
      disabled: true
config:
  environments: []
"#,
    )
    .expect("write root");
    fs::write(
        dir.path().join("request.yml"),
        r#"
info:
  name: Request
  type: http
http:
  method: GET
  url: "{{collectionVar}}/{{requestVar}}"
  headers:
    - name: X-Request
      value: "{{collectionVar}}"
    - name: X-Empty
      value: ""
runtime:
  variables:
    - name: requestVar
      value: request
"#,
    )
    .expect("write request");

    let collection = load_collection(dir.path()).expect("load");
    let request = collection.resolve_request("request").expect("request");
    let context = VariableContext::from_collection(&collection, None, request);

    assert_eq!(
        context.interpolate("{{collectionVar}}").unwrap(),
        "collection"
    );
    assert_eq!(context.interpolate("{{requestVar}}").unwrap(), "request");
    assert!(matches!(
        context.interpolate("{{disabledVar}}").unwrap_err(),
        VariableError::Missing { .. }
    ));

    let draft = RequestDraft::from_collection(&collection, request);
    assert_eq!(draft.headers[0].name, "X-Collection");
    assert_eq!(draft.headers[1].name, "X-Request");
    assert_eq!(draft.headers[2].name, "X-Empty");
    let resolved = draft.resolve(&context).expect("resolve collection draft");
    assert_eq!(
        resolved.headers,
        vec![
            ("X-Collection".to_string(), "collection".to_string()),
            ("X-Request".to_string(), "collection".to_string()),
            ("X-Empty".to_string(), String::new())
        ]
    );
}

#[test]
fn explicit_process_env_reference_reads_collection_dotenv_for_interpolation_and_get_env_var() {
    use rust_api_client_lib::collection::load_collection;
    use std::fs;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Dotenv\nconfig:\n  environments: []\n",
    )
    .expect("write root");
    let dotenv = "TROVE_FAKE_DOTENV=fake-only-value\nTROVE_UNUSED_DOTENV=unused-value\n";
    fs::write(dir.path().join(".env"), dotenv).expect("write dotenv");
    fs::write(
        dir.path().join("request.yml"),
        r#"
info:
  name: Dotenv request
  type: http
http:
  method: GET
  url: "https://{{process.env.TROVE_FAKE_DOTENV}}/callback"
"#,
    )
    .expect("write request");

    let collection = load_collection(dir.path()).expect("load collection");
    let request = collection.resolve_request("request").expect("request");
    let context = VariableContext::from_collection(&collection, None, request);

    assert_eq!(
        context.interpolate("https://{{process.env.TROVE_FAKE_DOTENV}}/callback"),
        Ok("https://fake-only-value/callback".to_string())
    );
    assert_eq!(
        context.get_env_var("TROVE_FAKE_DOTENV"),
        Some(&json!("fake-only-value"))
    );
    assert_eq!(context.get_env_var("TROVE_UNUSED_DOTENV"), None);
    assert_eq!(fs::read_to_string(dir.path().join(".env")).unwrap(), dotenv);
}

#[test]
fn collection_environment_fills_missing_saml_fields_only_for_explicit_process_env_references() {
    use rust_api_client_lib::collection::{Environment, Variable, load_collection};
    use std::fs;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Dotenv merge\nconfig:\n  environments: []\n",
    )
    .expect("write root");
    fs::write(
        dir.path().join(".env"),
        "TROVE_FAKE_DOTENV=gate\nTROVE_FAKE_WORKSPACE=workspace-resolved\n",
    )
    .expect("write dotenv");
    fs::create_dir(dir.path().join("environments")).expect("environment directory");
    fs::write(
        dir.path().join("environments/03-staging.yml"),
        r#"
name: 03-staging
variables:
  - name: omp-saml-action
    value: fake-collection-action
  - name: omp-saml-response
    value: "{{process.env.TROVE_FAKE_DOTENV}}"
  - name: omp-saml-client-id
    value: fake-collection-client
  - name: omp-saml-redirect-url
    value: https://collection.example/callback
  - name: workspace-wins
    value: collection-value
  - name: workspace-disabled
    value: stale-enabled-value
  - name: workspace-secret
    value: stale-collection-value
  - name: collection-secret
    value: stale-secret-value
    secret: true
  - name: clientAssertion
    value: stale-unrelated-credential
  - name: omp-portal-token
    value: stale-portal-token
  - name: Authorization
    value: stale-authorization
  - name: X-Omp-Token
    value: stale-omp-token
  - name: X-JWT-TOKEN
    value: stale-jwt-token
"#,
    )
    .expect("write collection environment");
    fs::write(
        dir.path().join("request.yml"),
        r#"
info:
  name: Dotenv request
  type: http
http:
  method: GET
  url: https://service.example/callback
"#,
    )
    .expect("write request");

    let collection = load_collection(dir.path()).expect("load collection");
    let request = collection.resolve_request("request").expect("request");
    let environment = Environment {
        name: "03-staging".to_string(),
        variables: vec![
            Variable {
                name: "workspace-wins".to_string(),
                value: Some(json!("workspace-value")),
                value_type: None,
                disabled: false,
                secret: false,
            },
            Variable {
                name: "workspace-dynamic".to_string(),
                value: Some(json!("{{process.env.TROVE_FAKE_WORKSPACE}}")),
                value_type: None,
                disabled: false,
                secret: false,
            },
            Variable {
                name: "workspace-disabled".to_string(),
                value: Some(json!("disabled-workspace-value")),
                value_type: None,
                disabled: true,
                secret: false,
            },
            Variable {
                name: "workspace-secret".to_string(),
                value: None,
                value_type: None,
                disabled: false,
                secret: true,
            },
        ],
        ..Environment::default()
    };
    let context = VariableContext::from_collection(&collection, Some(&environment), request);

    assert_eq!(
        context.get_env_var("omp-saml-response"),
        Some(&json!("gate"))
    );
    for (name, expected) in [
        ("omp-saml-action", "fake-collection-action"),
        ("omp-saml-response", "gate"),
        ("omp-saml-client-id", "fake-collection-client"),
        (
            "omp-saml-redirect-url",
            "https://collection.example/callback",
        ),
    ] {
        assert_eq!(
            context.interpolate(&format!("{{{{{name}}}}}")),
            Ok(expected.to_string())
        );
    }
    assert_eq!(
        context.interpolate("{{workspace-wins}}"),
        Ok("workspace-value".to_string())
    );
    assert_eq!(
        context.get_env_var("workspace-dynamic"),
        Some(&json!("workspace-resolved"))
    );
    assert!(matches!(
        context.interpolate("{{workspace-disabled}}"),
        Err(VariableError::Missing { .. })
    ));
    assert!(matches!(
        context.interpolate("{{workspace-secret}}"),
        Err(VariableError::Missing { .. })
    ));
    assert!(matches!(
        context.interpolate("{{collection-secret}}"),
        Err(VariableError::Missing { .. })
    ));
    for credential_name in [
        "clientAssertion",
        "omp-portal-token",
        "Authorization",
        "X-Omp-Token",
        "X-JWT-TOKEN",
    ] {
        assert!(matches!(
            context.interpolate(&format!("{{{{{credential_name}}}}}")),
            Err(VariableError::Missing { .. })
        ));
    }

    let selected_collection_environment = collection
        .environments
        .iter()
        .find(|candidate| candidate.name == "03-staging")
        .expect("collection environment");
    let selected_context = VariableContext::from_collection(
        &collection,
        Some(selected_collection_environment),
        request,
    );
    assert_eq!(
        selected_context.get_env_var("omp-saml-response"),
        Some(&json!("gate"))
    );

    let workspace_response_environment = Environment {
        name: "03-staging".to_string(),
        variables: vec![Variable {
            name: "omp-saml-response".to_string(),
            value: Some(json!("{{process.env.TROVE_FAKE_WORKSPACE}}")),
            value_type: None,
            disabled: false,
            secret: false,
        }],
        ..Environment::default()
    };
    let workspace_response_context = VariableContext::from_collection(
        &collection,
        Some(&workspace_response_environment),
        request,
    );
    assert_eq!(
        workspace_response_context.get_env_var("omp-saml-response"),
        Some(&json!("workspace-resolved"))
    );

    for (variables, expected) in [
        (context, "gate"),
        (workspace_response_context, "workspace-resolved"),
    ] {
        let outcome = rust_api_client_lib::script::run_phase(
            &[],
            &[rust_api_client_lib::collection::Script {
                stage: rust_api_client_lib::collection::ScriptStage::BeforeRequest,
                code: "bru.setVar('observedResponse', bru.getEnvVar('omp-saml-response'));"
                    .to_string(),
            }],
            rust_api_client_lib::script::ScriptPhase::Before,
            variables,
            rust_api_client_lib::script::ScriptOptions::default(),
        )
        .expect("bru.getEnvVar resolves the SAML response");
        assert_eq!(
            outcome.variables.get_request_var("observedResponse"),
            Some(&json!(expected))
        );
    }
}

#[test]
fn request_process_env_reference_does_not_trigger_collection_environment_fallback() {
    use rust_api_client_lib::collection::{Environment, load_collection};
    use std::fs;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Request dotenv only\nconfig:\n  environments: []\n",
    )
    .expect("write root");
    fs::write(
        dir.path().join(".env"),
        "TROVE_FAKE_REQUEST_DOTENV=request-only\n",
    )
    .expect("write dotenv");
    fs::create_dir(dir.path().join("environments")).expect("environment directory");
    fs::write(
        dir.path().join("environments/03-staging.yml"),
        "name: 03-staging\nvariables:\n  - name: legacy-only\n    value: collection-value\n",
    )
    .expect("write collection environment");
    fs::write(
        dir.path().join("request.yml"),
        "info:\n  name: Request dotenv only\n  type: http\nhttp:\n  method: GET\n  url: \"https://{{process.env.TROVE_FAKE_REQUEST_DOTENV}}/\"\n",
    )
    .expect("write request");

    let collection = load_collection(dir.path()).expect("load collection");
    let request = collection.resolve_request("request").expect("request");
    let environment = Environment {
        name: "03-staging".to_string(),
        ..Environment::default()
    };
    let context = VariableContext::from_collection(&collection, Some(&environment), request);

    assert_eq!(
        context.interpolate("{{process.env.TROVE_FAKE_REQUEST_DOTENV}}"),
        Ok("request-only".to_string())
    );
    assert!(matches!(
        context.interpolate("{{legacy-only}}"),
        Err(VariableError::Missing { .. })
    ));
}

#[test]
fn missing_dotenv_value_does_not_block_an_unrelated_request() {
    use rust_api_client_lib::collection::load_collection;
    use std::fs;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Independent requests\nconfig:\n  environments: []\n",
    )
    .expect("write root");
    fs::write(
        dir.path().join("missing-dotenv.yml"),
        "info:\n  name: Missing dotenv\n  type: http\nhttp:\n  method: GET\n  url: \"https://{{process.env.TROVE_MISSING_DOTENV}}/\"\n",
    )
    .expect("write dotenv request");
    fs::write(
        dir.path().join("ordinary.yml"),
        "info:\n  name: Ordinary request\n  type: http\nhttp:\n  method: GET\n  url: https://ordinary.example/\nruntime:\n  variables:\n    - name: host\n      value: fake.local\n",
    )
    .expect("write ordinary request");

    let collection = load_collection(dir.path()).expect("load collection");
    let request = collection
        .resolve_request("ordinary")
        .expect("ordinary request");
    let context = VariableContext::from_collection(&collection, None, request);

    assert_eq!(
        context.interpolate("https://{{host}}/"),
        Ok("https://fake.local/".to_string())
    );
}

#[cfg(unix)]
#[test]
fn collection_dotenv_symlink_is_ignored() {
    use rust_api_client_lib::collection::load_collection;
    use std::fs;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Dotenv symlink\nconfig:\n  environments: []\n",
    )
    .expect("write root");
    let external = dir.path().join("external.env");
    fs::write(&external, "TROVE_FAKE_SYMLINK_VALUE=fake-target-value\n").expect("write target");
    symlink(&external, dir.path().join(".env")).expect("create dotenv symlink");
    fs::write(
        dir.path().join("request.yml"),
        "info:\n  name: Symlink request\n  type: http\nhttp:\n  method: GET\n  url: \"https://{{process.env.TROVE_FAKE_SYMLINK_VALUE}}/\"\n",
    )
    .expect("write request");

    let collection = load_collection(dir.path()).expect("load collection");
    let request = collection.resolve_request("request").expect("request");
    let context = VariableContext::from_collection(&collection, None, request);

    assert!(matches!(
        context.interpolate("{{process.env.TROVE_FAKE_SYMLINK_VALUE}}"),
        Err(VariableError::Missing { .. })
    ));
}

#[test]
fn request_draft_resolves_url_headers_and_query_in_order() {
    let context = {
        let mut context = VariableContext::default();
        context.set_env_file_var("host", json!("127.0.0.1:8080"));
        context.set_request_var("token", json!("secret"));
        context
    };
    let draft = RequestDraft {
        method: "GET".to_string(),
        url: "http://{{host}}/dealers".to_string(),
        headers: vec![
            Header {
                name: "X-Collection".to_string(),
                value: "{{token}}".to_string(),
                disabled: false,
            },
            Header {
                name: "X-Disabled".to_string(),
                value: "ignored".to_string(),
                disabled: true,
            },
            Header {
                name: "X-Collection".to_string(),
                value: "second".to_string(),
                disabled: false,
            },
        ],
        params: vec![
            Param {
                name: "tag".to_string(),
                value: "{{token}}".to_string(),
                kind: Some("query".to_string()),
                disabled: false,
            },
            Param {
                name: "skip".to_string(),
                value: "ignored".to_string(),
                kind: Some("query".to_string()),
                disabled: true,
            },
            Param {
                name: "tag".to_string(),
                value: "second".to_string(),
                kind: Some("query".to_string()),
                disabled: false,
            },
        ],
        auth: None,
        collection_auth: None,
        body: None,
    };

    let resolved = draft.resolve(&context).expect("resolve draft");
    assert_eq!(resolved.method, "GET");
    assert_eq!(resolved.url, "http://127.0.0.1:8080/dealers");
    assert_eq!(
        resolved.headers,
        vec![
            ("X-Collection".to_string(), "secret".to_string()),
            ("X-Collection".to_string(), "second".to_string())
        ]
    );
    assert_eq!(
        resolved.query,
        vec![
            ("tag".to_string(), "secret".to_string()),
            ("tag".to_string(), "second".to_string())
        ]
    );
}

#[test]
fn request_draft_resolves_path_parameters_without_sending_them_as_query() {
    let draft = RequestDraft {
        method: "GET".to_string(),
        url: "https://example.test/events/:eventId/venues/{{venueId}}".to_string(),
        headers: Vec::new(),
        params: vec![
            Param {
                name: "eventId".to_string(),
                value: "evt-1".to_string(),
                kind: Some("path".to_string()),
                disabled: false,
            },
            Param {
                name: "venueId".to_string(),
                value: "venue-2".to_string(),
                kind: Some("path".to_string()),
                disabled: false,
            },
            Param {
                name: "page".to_string(),
                value: "1".to_string(),
                kind: Some("query".to_string()),
                disabled: false,
            },
        ],
        auth: None,
        collection_auth: None,
        body: None,
    };

    let resolved = draft
        .resolve(&VariableContext::default())
        .expect("resolve path params");
    assert_eq!(
        resolved.url,
        "https://example.test/events/evt-1/venues/venue-2"
    );
    assert_eq!(resolved.query, vec![("page".to_string(), "1".to_string())]);
}

#[test]
fn request_draft_resolves_text_and_json_bodies() {
    let mut context = VariableContext::default();
    context.set_request_var("token", json!("he said \"hi\"\n"));
    context.set_request_var("port", json!(8080));

    let text_draft = RequestDraft {
        method: "POST".to_string(),
        url: "http://example.test".to_string(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: Some(json!({"type": "text", "data": "token={{token}}"})),
    };
    let resolved = text_draft.resolve(&context).expect("text body");
    assert_eq!(
        resolved.body,
        Some(ResolvedBody::Text("token=he said \"hi\"\n".to_string()))
    );

    let json_draft = RequestDraft {
        method: "POST".to_string(),
        url: "http://example.test".to_string(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: Some(json!({"type": "json", "data": "{\"token\":\"{{token}}\",\"port\":{{port}}}"})),
    };
    let resolved = json_draft.resolve(&context).expect("json body");
    let Some(ResolvedBody::Json(body)) = resolved.body else {
        panic!("expected JSON body");
    };
    let parsed: Value = serde_json::from_str(&body).expect("valid JSON");
    assert_eq!(parsed["token"], "he said \"hi\"\n");
    assert_eq!(parsed["port"], 8080);
}

#[test]
fn jsonc_removes_comments_outside_strings_and_preserves_string_contents() {
    let mut context = VariableContext::default();
    context.set_request_var("token", json!("he said \"hi\"\n"));
    context.set_request_var("port", json!(8080));
    context.set_request_var("payload", json!({"nested": [1, 2]}));

    let source = r#"{
  // remove this line comment
  "url": "http://example.test//path", /* remove this block comment */
  "token": "{{token}}",
  "port": {{port}},
  "payload": {{payload}},
  "big": 123456789012345678901234567890
}"#;

    let rendered = render_jsonc(source, &context).expect("render JSONC");
    assert!(!rendered.contains("remove this line comment"));
    assert!(!rendered.contains("remove this block comment"));
    assert!(rendered.contains("http://example.test//path"));
    assert!(rendered.contains("123456789012345678901234567890"));

    let parsed: Value = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(parsed["token"], "he said \"hi\"\n");
    assert_eq!(parsed["port"], 8080);
    assert_eq!(parsed["payload"], json!({"nested": [1, 2]}));
}

#[test]
fn jsonc_reports_invalid_json_and_missing_variables() {
    let context = VariableContext::default();
    let error = render_jsonc("{\n  \"a\": 1,\n  \"b\":\n}", &context).unwrap_err();
    match error {
        DraftError::InvalidJson { line, column, .. } => {
            assert!(line >= 2);
            assert!(column >= 1);
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let error = render_jsonc("{\"a\": \"{{missing}}\"}", &context).unwrap_err();
    assert!(matches!(
        error,
        DraftError::Variable(VariableError::Missing { .. })
    ));
}

#[test]
fn request_draft_rejects_missing_method_url_and_unsupported_bodies() {
    let context = VariableContext::default();
    let draft = RequestDraft {
        method: String::new(),
        url: "http://example.test".to_string(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: None,
    };
    assert_eq!(
        draft.resolve(&context).unwrap_err(),
        DraftError::MissingMethod
    );

    let draft = RequestDraft {
        method: "GET".to_string(),
        url: String::new(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: None,
    };
    assert_eq!(draft.resolve(&context).unwrap_err(), DraftError::MissingUrl);

    let draft = RequestDraft {
        method: "POST".to_string(),
        url: "http://example.test".to_string(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: Some(json!({"type": "xml", "data": "<a/>"})),
    };
    assert_eq!(
        draft.resolve(&context).unwrap_err(),
        DraftError::UnsupportedBody("xml".to_string())
    );
}

#[test]
fn resolves_form_multipart_and_file_bodies() {
    let mut context = VariableContext::default();
    context.set_request_var("token", json!("secret"));

    let base = RequestDraft {
        method: "POST".to_string(),
        url: "http://example.test".to_string(),
        headers: Vec::new(),
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: Some(json!({
            "type": "form-urlencoded",
            "data": [
                {"name": "tag", "value": "{{token}}"},
                {"name": "tag", "value": "second"},
                {"name": "skip", "value": "no", "disabled": true}
            ]
        })),
    };
    let resolved = base.resolve(&context).expect("form body");
    assert_eq!(
        resolved.body,
        Some(ResolvedBody::FormUrlEncoded(vec![
            ("tag".to_string(), "secret".to_string()),
            ("tag".to_string(), "second".to_string())
        ]))
    );

    let multipart = RequestDraft {
        body: Some(json!({
            "type": "multipart-form",
            "data": [
                {"name": "field", "type": "text", "value": "{{token}}"},
                {"name": "upload", "type": "file", "value": ["/tmp/a.txt", "/tmp/b.txt"], "contentType": "text/plain"},
                {"name": "skip", "type": "text", "value": "no", "disabled": true}
            ]
        })),
        ..base.clone()
    };
    let resolved = multipart.resolve(&context).expect("multipart body");
    let Some(ResolvedBody::Multipart(parts)) = resolved.body else {
        panic!("expected multipart body");
    };
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].name, "field");
    assert_eq!(
        parts[0].value,
        MultipartPartValue::Text("secret".to_string())
    );
    assert_eq!(
        parts[1].value,
        MultipartPartValue::File("/tmp/a.txt".into())
    );
    assert_eq!(
        parts[2].value,
        MultipartPartValue::File("/tmp/b.txt".into())
    );
    assert_eq!(parts[1].content_type.as_deref(), Some("text/plain"));

    let file_body = RequestDraft {
        body: Some(json!({
            "type": "file",
            "data": [
                {"filePath": "/tmp/not-selected.bin", "contentType": "application/octet-stream", "selected": false},
                {"filePath": "/tmp/selected.bin", "contentType": "application/octet-stream", "selected": true}
            ]
        })),
        ..base.clone()
    };
    let resolved = file_body.resolve(&context).expect("file body");
    assert_eq!(
        resolved.body,
        Some(ResolvedBody::File {
            path: "/tmp/selected.bin".into(),
            content_type: Some("application/octet-stream".to_string())
        })
    );
}

#[test]
fn url_and_header_interpolation_keep_raw_characters() {
    let mut context = VariableContext::default();
    context.set_request_var("value", json!("a\"b\nc"));

    let draft = RequestDraft {
        method: "GET".to_string(),
        url: "http://example.test/{{value}}".to_string(),
        headers: vec![Header {
            name: "X-Value".to_string(),
            value: "{{value}}".to_string(),
            disabled: false,
        }],
        params: Vec::new(),
        auth: None,
        collection_auth: None,
        body: None,
    };

    let resolved = draft.resolve(&context).expect("resolve draft");
    assert_eq!(resolved.url, "http://example.test/a\"b\nc");
    assert_eq!(resolved.headers[0].1, "a\"b\nc");
}
