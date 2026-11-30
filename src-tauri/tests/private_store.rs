use rust_api_client_lib::private::{MemorySecretBackend, PrivateStore};
use serde_json::json;
use std::collections::BTreeMap;
use tempfile::TempDir;

#[test]
fn saves_private_values_and_secrets_separately() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");

    let mut values = BTreeMap::new();
    values.insert("baseUrl".to_string(), json!("http://localhost"));
    values.insert("token".to_string(), json!("secret-token"));
    store
        .save("dev", &values, &["token".to_string()])
        .expect("save");

    let loaded = store.load("dev", &["token".to_string()]).expect("load");
    assert_eq!(loaded.get("baseUrl"), Some(&json!("http://localhost")));
    assert_eq!(loaded.get("token"), Some(&json!("secret-token")));

    let json_files: Vec<_> = std::fs::read_dir(app_data.path().join("private"))
        .expect("private dir")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(json_files.len(), 1);
    let contents = std::fs::read_to_string(json_files[0].path()).expect("read json");
    assert!(!contents.contains("secret-token"));
    assert!(contents.contains("localhost"));
}
