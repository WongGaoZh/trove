use rust_api_client_lib::collection::{
    SaveError, load_collection, request_file_hash, save_request_source,
};
use std::fs;
use tempfile::TempDir;

const ORIGINAL: &str = r#"
info:
  name: Original
  type: http
http:
  method: GET
  url: http://example.test
"#;

#[test]
fn saves_valid_yaml_atomically_and_returns_the_new_hash() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).expect("write original");
    let old_hash = request_file_hash(&path).expect("hash");

    let edited = ORIGINAL.replace("Original", "Edited");
    let new_hash = save_request_source(&path, &edited, Some(&old_hash)).expect("save");
    assert_eq!(fs::read_to_string(&path).expect("read saved"), edited);
    assert_eq!(request_file_hash(&path).expect("new hash"), new_hash);
    assert!(
        fs::read_dir(dir.path()).expect("dir").all(|entry| !entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .contains(".tmp-")),
        "atomic save must not leave temporary files"
    );
}

#[test]
fn invalid_yaml_leaves_the_file_untouched() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).expect("write original");

    let error = save_request_source(&path, "info: [unterminated\n", None).unwrap_err();
    assert!(matches!(error, SaveError::InvalidYaml { .. }));
    assert_eq!(fs::read_to_string(&path).expect("read"), ORIGINAL);
}

#[test]
fn stale_hash_is_a_conflict_and_does_not_overwrite() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).expect("write original");

    let error = save_request_source(&path, ORIGINAL, Some("stale-hash")).unwrap_err();
    assert!(matches!(error, SaveError::Conflict { .. }));
    assert_eq!(fs::read_to_string(&path).expect("read"), ORIGINAL);
}

const COLLECTION_ROOT: &str = r#"
opencollection: 1.0.0
info:
  name: Demo
request:
  headers:
    - name: X-Collection
      value: keep
  scripts:
    - type: before-request
      code: console.log("old")
"#;

#[test]
fn saving_collection_scripts_updates_defaults_and_keeps_headers() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("opencollection.yml");
    fs::write(&path, COLLECTION_ROOT).expect("write collection root");
    let old_hash = request_file_hash(&path).expect("hash");

    let edited = COLLECTION_ROOT.replace("old", "new");
    let new_hash = save_request_source(&path, &edited, Some(&old_hash)).expect("save");
    assert_eq!(fs::read_to_string(&path).expect("read saved"), edited);
    assert_eq!(request_file_hash(&path).expect("new hash"), new_hash);

    let collection = load_collection(dir.path()).expect("reload collection");
    assert_eq!(collection.defaults.headers[0].name, "X-Collection");
    assert_eq!(collection.defaults.scripts.len(), 1);
    assert!(collection.defaults.scripts[0].code.contains("new"));
}
