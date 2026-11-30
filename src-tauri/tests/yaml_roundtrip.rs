use rust_api_client_lib::collection::load_collection;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/yaml-roundtrip")
        .join(name)
}

fn parse(path: &PathBuf) -> (Vec<u8>, Value) {
    let bytes = fs::read(path).expect("read YAML fixture");
    let value = serde_yaml_ng::from_str(std::str::from_utf8(&bytes).expect("fixture is UTF-8"))
        .expect("fixture is valid YAML");
    (bytes, value)
}

#[test]
fn rust_reads_the_file_edited_by_the_document_api() {
    let original_path = fixture("request.yml");
    let edited_path = fixture("request.edited.yml");
    let (original_bytes, original) = parse(&original_path);
    let (edited_bytes, edited) = parse(&edited_path);

    assert_eq!(original["info"]["name"], "登录请求");
    assert_eq!(edited["info"]["name"], "登录请求（新）");
    assert_eq!(
        edited["http"]["body"]["data"], original["http"]["body"]["data"],
        "multiline JSONC body must be preserved exactly"
    );
    assert_eq!(
        edited["runtime"]["scripts"][0]["code"], original["runtime"]["scripts"][0]["code"],
        "multiline script must be preserved exactly"
    );
    assert_eq!(
        edited["x-local-note"], original["x-local-note"],
        "unknown fields must be preserved"
    );

    let edited_text = std::str::from_utf8(&edited_bytes).expect("edited fixture is UTF-8");
    assert!(edited_text.contains("# Request fixture: keep this comment on round-trip."));
    assert!(edited_text.contains("# inline comment"));
    assert!(edited_text.contains("# JSONC comment must survive editing"));
    assert!(edited_text.contains("// Keep this script exactly as written."));

    // Reading and validating must not rewrite the file.
    assert_eq!(fs::read(&edited_path).expect("read again"), edited_bytes);
    assert_eq!(
        fs::read(&original_path).expect("read again"),
        original_bytes
    );
}

#[test]
fn collection_loader_reads_the_edited_request_file() {
    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Round-trip\nconfig:\n  environments: []\n",
    )
    .expect("write collection root");
    let edited_path = fixture("request.edited.yml");
    let edited_bytes = fs::read(&edited_path).expect("read edited fixture");
    let request_path = dir.path().join("request.yml");
    fs::write(&request_path, &edited_bytes).expect("copy edited fixture");

    let collection = load_collection(dir.path()).expect("collection loads");
    let request = collection
        .resolve_request("request")
        .expect("edited request resolves");

    assert_eq!(request.name, "登录请求（新）");
    assert_eq!(
        request
            .raw
            .pointer("/http/body/data")
            .and_then(Value::as_str),
        Some(
            "{\n  \"username\": \"demo\", # JSONC comment must survive editing\n  \"remember\": true,\n  \"roles\": [\"admin\", \"user\"]\n}\n"
        )
    );
    assert_eq!(fs::read(&request_path).expect("read again"), edited_bytes);
}
