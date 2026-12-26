use rust_api_client_lib::collection::{
    MutationError, SaveError, load_collection, read_source_snapshot, request_file_hash,
    save_request_source, save_source_file_or_create,
};
use std::fs;
use std::thread;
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

#[test]
fn source_snapshot_returns_text_and_hash_for_the_same_bytes() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).expect("write original");

    let snapshot = read_source_snapshot(&path).expect("snapshot");
    assert_eq!(snapshot.source, ORIGINAL);
    assert_eq!(snapshot.hash, request_file_hash(&path).expect("hash"));
}

#[test]
fn creating_a_source_file_does_not_replace_a_file_that_appeared() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("folder.yml");
    fs::write(&path, "info:\n  name: External\n").expect("external write");

    let error = save_source_file_or_create(&path, "info:\n  name: Draft\n", None).unwrap_err();
    assert!(matches!(error, MutationError::Conflict(_)));
    assert_eq!(
        fs::read_to_string(&path).expect("read external source"),
        "info:\n  name: External\n"
    );
}

#[test]
fn concurrent_saves_with_one_open_version_leave_the_loser_draft_unwritten() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).expect("write original");
    let old_hash = request_file_hash(&path).expect("hash");
    let first = ORIGINAL.replace("Original", "First");
    let second = ORIGINAL.replace("Original", "Second");

    let first_path = path.clone();
    let first_hash = old_hash.clone();
    let first_source = first.clone();
    let first_handle =
        thread::spawn(move || save_request_source(&first_path, &first_source, Some(&first_hash)));
    let second_path = path.clone();
    let second_hash = old_hash;
    let second_source = second.clone();
    let second_handle = thread::spawn(move || {
        save_request_source(&second_path, &second_source, Some(&second_hash))
    });

    let first_result = first_handle.join().expect("first save thread");
    let second_result = second_handle.join().expect("second save thread");
    assert_eq!(first_result.is_ok() as u8 + second_result.is_ok() as u8, 1);
    assert!(first_result.is_err() || second_result.is_err());

    let disk = fs::read_to_string(&path).expect("read winner");
    assert!(disk == first || disk == second);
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

#[test]
fn deleted_request_is_a_conflict_and_is_not_recreated() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("request.yml");
    fs::write(&path, ORIGINAL).unwrap();
    let snapshot = read_source_snapshot(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        save_request_source(&path, ORIGINAL, Some(&snapshot.hash)),
        Err(SaveError::Conflict { .. })
    ));
    assert!(!path.exists());
}
