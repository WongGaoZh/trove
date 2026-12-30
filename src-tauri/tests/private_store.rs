#[cfg(windows)]
use rust_api_client_lib::private::KeychainBackend;
use rust_api_client_lib::private::{MemorySecretBackend, PrivateStore, SecretBackend};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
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

#[test]
fn rename_moves_values_and_removes_the_old_private_entry() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let backend = MemorySecretBackend::default();
    let store = PrivateStore::new(app_data.path(), root.path(), backend).expect("store");

    let values = BTreeMap::from([
        ("baseUrl".to_string(), json!("http://localhost")),
        ("token".to_string(), json!("secret-token")),
    ]);
    store
        .save("dev", &values, &["token".to_string()])
        .expect("save");
    store
        .rename_environment("dev", "staging", &["token".to_string()])
        .expect("rename");

    assert!(
        store
            .load("dev", &["token".to_string()])
            .expect("old load")
            .is_empty()
    );
    assert_eq!(
        store
            .load("staging", &["token".to_string()])
            .expect("new load"),
        values
    );

    let private_file = std::fs::read_dir(app_data.path().join("private"))
        .expect("private dir")
        .next()
        .expect("private file")
        .expect("private entry")
        .path();
    let contents = std::fs::read_to_string(private_file).expect("read private store");
    assert!(!contents.contains("\"dev\""));
    assert!(contents.contains("\"staging\""));
}

#[test]
fn deleting_an_environment_removes_values_before_same_name_rebuild() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");
    let secret_names = ["token".to_string()];
    let values = BTreeMap::from([("token".to_string(), json!("old-secret"))]);

    store.save("dev", &values, &secret_names).expect("save");
    store
        .delete_environment("dev", &secret_names)
        .expect("delete");
    assert!(
        store
            .load("dev", &secret_names)
            .expect("deleted load")
            .is_empty()
    );

    // Recreating an environment with the same name must not inherit either
    // the old JSON values or the old Keychain account.
    store
        .save("dev", &BTreeMap::new(), &secret_names)
        .expect("recreate");
    assert!(
        store
            .load("dev", &secret_names)
            .expect("recreated load")
            .is_empty()
    );
}

#[test]
fn private_values_are_isolated_by_workspace_root() {
    let app_data = TempDir::new().expect("app data");
    let first_root = TempDir::new().expect("first collection root");
    let second_root = TempDir::new().expect("second collection root");
    let backend = MemorySecretBackend::default();
    let first =
        PrivateStore::new(app_data.path(), first_root.path(), backend.clone()).expect("first");
    let second = PrivateStore::new(app_data.path(), second_root.path(), backend).expect("second");
    let secret_names = ["token".to_string()];

    first
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("first-secret"))]),
            &secret_names,
        )
        .expect("first save");
    second
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("second-secret"))]),
            &secret_names,
        )
        .expect("second save");

    assert_eq!(
        first.load("dev", &secret_names).expect("first load")["token"],
        json!("first-secret")
    );
    assert_eq!(
        second.load("dev", &secret_names).expect("second load")["token"],
        json!("second-secret")
    );
    assert_eq!(
        std::fs::read_dir(app_data.path().join("private"))
            .expect("private dir")
            .count(),
        2
    );
}

#[test]
fn same_named_secrets_are_isolated_and_can_be_replaced_and_deleted() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let backend = MemorySecretBackend::default();
    let store = PrivateStore::new(app_data.path(), root.path(), backend.clone()).expect("store");
    let names = ["token".to_string()];
    for (environment, value) in [("dev", "dev-token"), ("stage", "stage-token")] {
        store
            .save(
                environment,
                &BTreeMap::from([("token".to_string(), json!(value))]),
                &names,
            )
            .expect("save");
    }
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("updated-token"))]),
            &names,
        )
        .expect("replace");
    drop(store);

    let reopened = PrivateStore::new(app_data.path(), root.path(), backend).expect("reopen");
    assert_eq!(
        reopened.load("dev", &names).expect("dev")["token"],
        json!("updated-token")
    );
    assert_eq!(
        reopened.load("stage", &names).expect("stage")["token"],
        json!("stage-token")
    );
    reopened.clear_secrets("dev", &names).expect("delete");
    assert!(
        reopened
            .load("dev", &names)
            .expect("deleted dev")
            .is_empty()
    );
    assert_eq!(
        reopened.load("stage", &names).expect("stage")["token"],
        json!("stage-token")
    );
}

#[derive(Clone, Copy)]
struct ReadDeniedBackend;

impl SecretBackend for ReadDeniedBackend {
    fn set(&self, _service: &str, _account: &str, _value: &str) -> Result<(), String> {
        Ok(())
    }

    fn get(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        Err("access denied".to_string())
    }
}

#[derive(Clone, Copy)]
struct WriteFailedBackend;

impl SecretBackend for WriteFailedBackend {
    fn set(&self, _service: &str, _account: &str, _value: &str) -> Result<(), String> {
        Err("write failed".to_string())
    }

    fn get(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
}

#[derive(Clone, Default)]
struct LimitedBackend(MemorySecretBackend);

impl SecretBackend for LimitedBackend {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        if value.len() > 2560 {
            return Err("credential exceeds 2560 bytes".to_string());
        }
        self.0.set(service, account, value)
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.0.get(service, account)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        self.0.delete(service, account)
    }
}

#[test]
fn rejected_credential_update_preserves_the_previous_secret() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store =
        PrivateStore::new(app_data.path(), root.path(), LimitedBackend::default()).expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("previous-secret"))]),
            &secret_names,
        )
        .expect("initial save");
    let oversized = "密".repeat(854);
    let error = store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!(oversized))]),
            &secret_names,
        )
        .expect_err("oversized update must fail");
    assert!(!error.contains(&oversized));
    assert_eq!(
        store.load("dev", &secret_names).expect("load")["token"],
        json!("previous-secret")
    );
    assert!(
        !std::fs::read_to_string(private_file(app_data.path()))
            .expect("private JSON")
            .contains("previous-secret")
    );
}

#[derive(Clone, Default)]
struct MapBackend {
    values: Arc<Mutex<BTreeMap<String, String>>>,
}

impl SecretBackend for MapBackend {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        self.values
            .lock()
            .map_err(|_| "backend lock poisoned".to_string())?
            .insert(format!("{service}/{account}"), value.to_string());
        Ok(())
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        Ok(self
            .values
            .lock()
            .map_err(|_| "backend lock poisoned".to_string())?
            .get(&format!("{service}/{account}"))
            .cloned())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        self.values
            .lock()
            .map_err(|_| "backend lock poisoned".to_string())?
            .remove(&format!("{service}/{account}"));
        Ok(())
    }
}

fn service_for(root: &Path) -> String {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    let id: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("rust-api-client:{id}")
}

fn remove_environment_ids(path: &Path) {
    let source = std::fs::read_to_string(path).expect("private store source");
    let mut document: serde_json::Value = serde_json::from_str(&source).expect("private JSON");
    document
        .as_object_mut()
        .expect("private object")
        .remove("environment_ids");
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&document).expect("private JSON encoding"),
    )
    .expect("rewrite private store");
}

fn private_file(app_data: &Path) -> std::path::PathBuf {
    std::fs::read_dir(app_data.join("private"))
        .expect("private dir")
        .next()
        .expect("private file")
        .expect("private entry")
        .path()
}

#[test]
fn legacy_secret_only_rename_keeps_the_secret_under_the_new_name() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let backend = MapBackend::default();
    let store = PrivateStore::new(app_data.path(), root.path(), backend.clone()).expect("store");
    store
        .save("dev", &BTreeMap::new(), &[])
        .expect("create private metadata");
    remove_environment_ids(&private_file(app_data.path()));
    backend
        .set(&service_for(root.path()), "dev/token", "legacy-secret")
        .expect("legacy secret");

    store
        .rename_environment("dev", "staging", &["token".to_string()])
        .expect("rename");
    assert_eq!(
        store.load("staging", &["token".to_string()]).expect("load")["token"],
        json!("legacy-secret")
    );
}

#[test]
fn stable_id_rename_repairs_a_legacy_fallback_before_cleanup() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let backend = MapBackend::default();
    let store = PrivateStore::new(app_data.path(), root.path(), backend.clone()).expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("stable-secret"))]),
            &secret_names,
        )
        .expect("save");
    // Simulate an interrupted migration: the stable account is gone, but the
    // legacy account still contains the value and the ID metadata remains.
    let document: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(private_file(app_data.path())).expect("read"),
    )
    .expect("private JSON");
    let id = document["environment_ids"]["dev"]
        .as_str()
        .expect("stable ID")
        .to_string();
    backend
        .delete(&service_for(root.path()), &format!("{id}/token"))
        .expect("remove stable account");
    backend
        .set(&service_for(root.path()), "dev/token", "legacy-secret")
        .expect("legacy secret");

    store
        .rename_environment("dev", "staging", &secret_names)
        .expect("rename");
    assert_eq!(
        store.load("staging", &secret_names).expect("load")["token"],
        json!("legacy-secret")
    );
    assert!(
        store
            .load("dev", &secret_names)
            .expect("old load")
            .is_empty()
    );
}

#[test]
fn saving_without_a_previous_secret_name_removes_the_stale_account() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("stale-secret"))]),
            &secret_names,
        )
        .expect("initial save");
    store
        .save("dev", &BTreeMap::new(), &[])
        .expect("remove secret declaration");

    assert!(store.load("dev", &secret_names).expect("load").is_empty());
}

#[test]
fn saving_a_blank_secret_preserves_the_existing_value() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("secret"))]),
            &secret_names,
        )
        .expect("initial save");
    store
        .save("dev", &BTreeMap::new(), &secret_names)
        .expect("blank save");

    assert_eq!(
        store.load("dev", &secret_names).expect("load")["token"],
        json!("secret")
    );
}

#[test]
fn clear_secrets_removes_selected_values() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("secret"))]),
            &secret_names,
        )
        .expect("save");
    store.clear_secrets("dev", &secret_names).expect("clear");

    assert!(store.load("dev", &secret_names).expect("load").is_empty());
}

#[test]
fn delete_environment_backup_can_restore_values() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), MemorySecretBackend::default())
        .expect("store");
    let secret_names = ["token".to_string()];
    store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("secret"))]),
            &secret_names,
        )
        .expect("save");

    let backup = store
        .delete_environment_with_backup("dev", &secret_names)
        .expect("delete");
    assert!(
        store
            .load("dev", &secret_names)
            .expect("deleted load")
            .is_empty()
    );

    store.restore_environment_backup(backup).expect("restore");
    assert_eq!(
        store.load("dev", &secret_names).expect("restored load")["token"],
        json!("secret")
    );
}

#[test]
fn stores_sharing_a_path_do_not_lose_concurrent_environment_updates() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let backend = MemorySecretBackend::default();
    let first = PrivateStore::new(app_data.path(), root.path(), backend.clone()).expect("first");
    let second = PrivateStore::new(app_data.path(), root.path(), backend).expect("second");
    let first_values = BTreeMap::from([("token".to_string(), json!("first"))]);
    let second_values = BTreeMap::from([("token".to_string(), json!("second"))]);
    let first_thread = std::thread::spawn(move || {
        first
            .save("first", &first_values, &["token".to_string()])
            .expect("first save");
    });
    let second_thread = std::thread::spawn(move || {
        second
            .save("second", &second_values, &["token".to_string()])
            .expect("second save");
    });
    first_thread.join().expect("first thread");
    second_thread.join().expect("second thread");

    // Both names must survive the concurrent read-modify-write operations.
    let contents = std::fs::read_to_string(private_file(app_data.path())).expect("private JSON");
    assert!(contents.contains("\"first\""));
    assert!(contents.contains("\"second\""));
}

#[test]
fn backend_errors_are_not_mistaken_for_missing_values() {
    let app_data = TempDir::new().expect("app data");
    let root = TempDir::new().expect("collection root");
    let store = PrivateStore::new(app_data.path(), root.path(), ReadDeniedBackend).expect("store");
    let error = store
        .load("dev", &["token".to_string()])
        .expect_err("read denial must propagate");
    assert_eq!(error, "access denied");

    let store = PrivateStore::new(app_data.path(), root.path(), WriteFailedBackend).expect("store");
    let error = store
        .save(
            "dev",
            &BTreeMap::from([("token".to_string(), json!("secret"))]),
            &["token".to_string()],
        )
        .expect_err("write failure must propagate");
    assert_eq!(error, "write failed");
}

#[cfg(windows)]
#[test]
fn windows_credentials_reject_oversized_utf8_without_exposing_the_value() {
    // Credential Manager accepts at most 2560 bytes per generic credential.
    let value = "密".repeat(854);
    let error = KeychainBackend
        .set("test-service", "test-account", &value)
        .expect_err("oversized credentials must be rejected before writing");
    assert!(error.contains("2560"));
    assert!(!error.contains(&value));
}
