use rust_api_client_lib::collection::{Header, Param};
use rust_api_client_lib::draft::{DraftError, RequestDraft};
use rust_api_client_lib::variables::VariableContext;
use serde_json::{Value, json};

fn draft(
    auth: Option<Value>,
    collection_auth: Option<Value>,
    headers: Vec<Header>,
) -> RequestDraft {
    RequestDraft {
        method: "GET".to_string(),
        url: "http://example.test".to_string(),
        headers,
        params: Vec::new(),
        body: None,
        auth,
        collection_auth,
    }
}

fn header(name: &str, value: &str) -> Header {
    Header {
        name: name.to_string(),
        value: value.to_string(),
        disabled: false,
    }
}

#[test]
fn basic_auth_generates_the_authorization_header() {
    let draft = draft(
        Some(json!({"type": "basic", "username": "user", "password": "pass"})),
        None,
        Vec::new(),
    );

    let resolved = draft
        .resolve(&VariableContext::default())
        .expect("resolve basic auth");

    assert_eq!(resolved.header("authorization"), Some("Basic dXNlcjpwYXNz"));
}

#[test]
fn bearer_auth_interpolates_the_raw_token_and_adds_the_prefix() {
    let mut context = VariableContext::default();
    context.set_request_var("token", json!("secret-token"));
    let draft = draft(
        Some(json!({"type": "bearer", "token": "{{token}}"})),
        None,
        Vec::new(),
    );

    let resolved = draft.resolve(&context).expect("resolve bearer auth");
    assert_eq!(
        resolved.header("Authorization"),
        Some("Bearer secret-token")
    );
}

#[test]
fn api_key_auth_adds_a_configured_header() {
    let draft = draft(
        Some(json!({
            "type": "apikey",
            "key": "X-API-Key",
            "value": "{{apiKey}}",
            "placement": "header"
        })),
        None,
        Vec::new(),
    );
    let mut context = VariableContext::default();
    context.set_env_private_var("apiKey", json!("private-key"));

    let resolved = draft.resolve(&context).expect("resolve API key auth");

    assert_eq!(resolved.header("x-api-key"), Some("private-key"));
}

#[test]
fn api_key_auth_adds_a_query_parameter_without_replacing_existing_query() {
    let mut draft = draft(
        Some(json!({
            "type": "apikey",
            "key": "api_key",
            "value": "secret value",
            "placement": "query"
        })),
        None,
        Vec::new(),
    );
    draft.params.push(Param {
        name: "page".to_string(),
        value: "2".to_string(),
        kind: Some("query".to_string()),
        disabled: false,
    });

    let resolved = draft
        .resolve(&VariableContext::default())
        .expect("resolve query API key auth");

    assert_eq!(
        resolved.query,
        vec![
            ("page".to_string(), "2".to_string()),
            ("api_key".to_string(), "secret value".to_string())
        ]
    );
}

#[test]
fn oauth2_uses_an_environment_token_named_by_token_config_id() {
    let draft = draft(
        Some(json!({
            "type": "oauth2",
            "flow": "client_credentials",
            "tokenConfig": {
                "id": "accessToken",
                "placement": {"header": "Authorization"}
            }
        })),
        None,
        Vec::new(),
    );
    let mut context = VariableContext::default();
    context.set_env_private_var("accessToken", json!("fresh-token"));

    let resolved = draft
        .resolve(&context)
        .expect("resolve cached OAuth2 token");

    assert_eq!(resolved.header("Authorization"), Some("Bearer fresh-token"));
}

#[test]
fn manual_authorization_wins_case_insensitively() {
    let draft = draft(
        Some(json!({"type": "bearer", "token": "generated"})),
        None,
        vec![header("authorization", "Custom value")],
    );

    let resolved = draft.resolve(&VariableContext::default()).expect("resolve");
    assert_eq!(resolved.headers.len(), 1);
    assert_eq!(resolved.header("Authorization"), Some("Custom value"));
    assert_eq!(resolved.header("authorization"), Some("Custom value"));
}

#[test]
fn inherit_uses_collection_auth_and_missing_inherit_adds_nothing() {
    let with_collection_auth = draft(
        Some(json!("inherit")),
        Some(json!({"type": "bearer", "token": "collection-token"})),
        Vec::new(),
    );
    let resolved = with_collection_auth
        .resolve(&VariableContext::default())
        .expect("resolve inherited auth");
    assert_eq!(
        resolved.header("Authorization"),
        Some("Bearer collection-token")
    );

    let without_collection_auth = draft(Some(json!("inherit")), None, Vec::new());
    let resolved = without_collection_auth
        .resolve(&VariableContext::default())
        .expect("resolve missing inherit");
    assert_eq!(resolved.header("Authorization"), None);
}

#[test]
fn no_auth_adds_nothing_and_keeps_manual_headers() {
    let no_auth = draft(None, None, Vec::new());
    let resolved = no_auth
        .resolve(&VariableContext::default())
        .expect("resolve no auth");
    assert_eq!(resolved.header("Authorization"), None);

    let manual = draft(None, None, vec![header("Authorization", "manual")]);
    let resolved = manual
        .resolve(&VariableContext::default())
        .expect("resolve manual header");
    assert_eq!(resolved.header("authorization"), Some("manual"));
}

#[test]
fn header_lookup_is_case_insensitive_and_keeps_duplicates() {
    let draft = draft(
        None,
        None,
        vec![header("X-Test", "first"), header("X-Test", "second")],
    );

    let resolved = draft
        .resolve(&VariableContext::default())
        .expect("resolve headers");
    assert_eq!(resolved.headers.len(), 2);
    assert_eq!(resolved.header("x-test"), Some("first"));
    assert_eq!(resolved.header("X-TEST"), Some("first"));
    assert_eq!(
        resolved.headers[1],
        ("X-Test".to_string(), "second".to_string())
    );
}

#[test]
fn unsupported_digest_auth_is_an_explicit_error() {
    let draft = draft(
        Some(json!({"type": "digest", "username": "alice", "password": "secret"})),
        None,
        Vec::new(),
    );
    assert_eq!(
        draft.resolve(&VariableContext::default()).unwrap_err(),
        DraftError::UnsupportedAuth("digest".to_string())
    );
}
