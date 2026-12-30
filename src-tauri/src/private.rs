use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(target_os = "macos")]
use security_framework::passwords;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub trait SecretBackend: Send + Sync {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String>;
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String>;

    /// Remove one secret. Backends that do not persist secrets can keep the
    /// default no-op implementation; persistent backends should override it.
    fn delete(&self, _service: &str, _account: &str) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct KeychainBackend;

impl SecretBackend for KeychainBackend {
    #[cfg(target_os = "macos")]
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        passwords::set_generic_password(service, account, value.as_bytes())
            .map_err(|error| format!("keychain write failed (status {})", error.code()))
    }

    #[cfg(windows)]
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        windows_credentials::set(service, account, value)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn set(&self, _service: &str, _account: &str, _value: &str) -> Result<(), String> {
        Err("system credential storage is unavailable on this platform".to_string())
    }

    #[cfg(target_os = "macos")]
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        match passwords::get_generic_password(service, account) {
            Ok(value) => String::from_utf8(value)
                .map(Some)
                .map_err(|_| "keychain value is not valid UTF-8".to_string()),
            Err(error) if error.code() == -25300 => Ok(None),
            Err(error) => Err(format!("keychain read failed (status {})", error.code())),
        }
    }

    #[cfg(windows)]
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        windows_credentials::get(service, account)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn get(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        Err("system credential storage is unavailable on this platform".to_string())
    }

    #[cfg(target_os = "macos")]
    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        match passwords::delete_generic_password(service, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == -25300 => Ok(()),
            Err(error) => Err(format!("keychain delete failed (status {})", error.code())),
        }
    }

    #[cfg(windows)]
    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        windows_credentials::delete(service, account)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn delete(&self, _service: &str, _account: &str) -> Result<(), String> {
        Err("system credential storage is unavailable on this platform".to_string())
    }
}

#[cfg(windows)]
mod windows_credentials {
    use std::{ptr, slice};

    use sha2::{Digest, Sha256};
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::{
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
            CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
        },
    };

    // Generic target names are case-insensitive in Credential Manager. Hash
    // the original identifiers so distinct case-sensitive accounts stay distinct.
    fn target(service: &str, account: &str) -> Vec<u16> {
        let mut digest = Sha256::new();
        digest.update((service.len() as u64).to_le_bytes());
        digest.update(service.as_bytes());
        digest.update(account.as_bytes());
        let hash = digest.finalize();
        let name = format!(
            "Trove:{}",
            hash.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        name.encode_utf16().chain(Some(0)).collect()
    }

    fn error(operation: &str, code: u32) -> String {
        format!("Windows Credential Manager {operation} failed (error {code})")
    }

    pub(super) fn set(service: &str, account: &str, value: &str) -> Result<(), String> {
        if value.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err(format!(
                "Windows Credential Manager supports at most {CRED_MAX_CREDENTIAL_BLOB_SIZE} bytes per secret"
            ));
        }
        let mut target = target(service, account);
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: value.len() as u32,
            CredentialBlob: value.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // The target and blob remain valid throughout the synchronous call.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            return Err(error("write", unsafe { GetLastError() }));
        }
        Ok(())
    }

    pub(super) fn get(service: &str, account: &str) -> Result<Option<String>, String> {
        let target = target(service, account);
        let mut credential: *mut CREDENTIALW = ptr::null_mut();
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            let code = unsafe { GetLastError() };
            return if code == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(error("read", code))
            };
        }
        if credential.is_null() {
            return Err("Windows Credential Manager returned no credential".to_string());
        }
        // CredReadW owns the allocation until CredFree. Copy the blob before
        // releasing it, including on invalid UTF-8.
        let result = unsafe {
            let credential_ref = &*credential;
            if credential_ref.CredentialBlobSize == 0 {
                Ok(Some(String::new()))
            } else if credential_ref.CredentialBlob.is_null() {
                Err("Windows Credential Manager returned an invalid secret".to_string())
            } else {
                let bytes = slice::from_raw_parts(
                    credential_ref.CredentialBlob,
                    credential_ref.CredentialBlobSize as usize,
                );
                String::from_utf8(bytes.to_vec())
                    .map(Some)
                    .map_err(|_| "Windows credential value is not valid UTF-8".to_string())
            }
        };
        unsafe { CredFree(credential.cast()) };
        result
    }

    pub(super) fn delete(service: &str, account: &str) -> Result<(), String> {
        let target = target(service, account);
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let code = unsafe { GetLastError() };
            if code != ERROR_NOT_FOUND {
                return Err(error("delete", code));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct MemorySecretBackend {
    values: std::sync::Arc<std::sync::Mutex<BTreeMap<String, String>>>,
}

impl SecretBackend for MemorySecretBackend {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        self.values
            .lock()
            .map_err(|_| "secret store lock poisoned".to_string())?
            .insert(format!("{service}/{account}"), value.to_string());
        Ok(())
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        Ok(self
            .values
            .lock()
            .map_err(|_| "secret store lock poisoned".to_string())?
            .get(&format!("{service}/{account}"))
            .cloned())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        self.values
            .lock()
            .map_err(|_| "secret store lock poisoned".to_string())?
            .remove(&format!("{service}/{account}"));
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default)]
    environments: BTreeMap<String, BTreeMap<String, Value>>,
    /// Stable IDs keep a Keychain account tied to an environment across a
    /// rename. Older stores do not have this field and continue to read their
    /// legacy `<environment>/<name>` accounts until they are next migrated.
    #[serde(default)]
    environment_ids: BTreeMap<String, String>,
    /// Legacy collection stores are imported once per workspace. Keeping the
    /// source identity here prevents a later workspace open from restoring a
    /// value that the user deliberately deleted or renamed.
    #[serde(default)]
    migrated_legacy_sources: BTreeSet<String>,
    /// A tombstone prevents a legacy account from being read back after an
    /// environment is deleted and recreated with the same name.
    #[serde(default)]
    deleted_environments: BTreeSet<String>,
    /// Secret variable names currently declared by each environment. Values
    /// are kept in the platform secret backend; this index lets us remove
    /// accounts when a variable is no longer marked as secret.
    #[serde(default)]
    secret_names: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone)]
pub struct PrivateStore<B: SecretBackend = KeychainBackend> {
    path: PathBuf,
    service: String,
    backend: B,
    lock: Arc<Mutex<()>>,
}

/// A successful private deletion can be restored if the corresponding public
/// workspace mutation fails. The account snapshot is deliberately kept in
/// memory only and is never serialized.
pub struct PrivateStoreBackup {
    stored: Stored,
    accounts: BTreeMap<String, Option<String>>,
}

fn lock_for(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut locks = locks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    locks
        .entry(path.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

impl<B: SecretBackend> PrivateStore<B> {
    pub fn new(app_data_dir: &Path, collection_root: &Path, backend: B) -> Result<Self, String> {
        let digest = Sha256::digest(collection_root.to_string_lossy().as_bytes());
        let id: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let directory = app_data_dir.join("private");
        fs::create_dir_all(&directory)
            .map_err(|error| format!("failed to create private store directory: {error}"))?;
        Ok(Self {
            path: directory.join(format!("{id}.json")),
            service: format!("rust-api-client:{id}"),
            backend,
            lock: lock_for(&directory.join(format!("{id}.json"))),
        })
    }

    pub fn same_storage(&self, other: &Self) -> bool {
        self.path == other.path
    }

    pub fn load(
        &self,
        environment: &str,
        secret_names: &[String],
    ) -> Result<BTreeMap<String, Value>, String> {
        let _guard = self.lock_guard()?;
        let stored = self.read()?;
        self.load_from_stored(&stored, environment, secret_names)
    }

    fn load_from_stored(
        &self,
        stored: &Stored,
        environment: &str,
        secret_names: &[String],
    ) -> Result<BTreeMap<String, Value>, String> {
        let mut values = stored
            .environments
            .get(environment)
            .cloned()
            .unwrap_or_default();
        if stored.deleted_environments.contains(environment) {
            return Ok(values);
        }
        let environment_id = stored.environment_ids.get(environment);
        for name in secret_names {
            let account = environment_id
                .map(|id| format!("{id}/{name}"))
                .unwrap_or_else(|| format!("{environment}/{name}"));
            let value = self.backend.get(&self.service, &account)?;
            // A store written by a newer version can have an ID while a
            // secret is still present under the old account. Read the legacy
            // account as a one-way compatibility fallback; writes always use
            // the stable ID account.
            let value = if value.is_some() || environment_id.is_none() {
                value
            } else {
                self.backend
                    .get(&self.service, &format!("{environment}/{name}"))?
            };
            if let Some(value) = value {
                values.insert(name.clone(), Value::String(value));
            }
        }
        Ok(values)
    }

    pub fn save(
        &self,
        environment: &str,
        values: &BTreeMap<String, Value>,
        secret_names: &[String],
    ) -> Result<(), String> {
        let _guard = self.lock_guard()?;
        let mut stored = self.read()?;
        let original = stored.clone();
        let current_names = secret_names.iter().cloned().collect::<BTreeSet<_>>();
        let previous_names = stored
            .secret_names
            .get(environment)
            .cloned()
            .unwrap_or_default();
        stored.deleted_environments.remove(environment);
        let environment_id = stored
            .environment_ids
            .entry(environment.to_string())
            .or_insert_with(new_environment_id)
            .clone();
        let account_names = self.account_names(
            environment,
            Some(&environment_id),
            previous_names.union(&current_names).cloned(),
        );
        let snapshot = self.capture_accounts(&account_names)?;
        let result = (|| -> Result<(), String> {
            for name in previous_names.difference(&current_names) {
                self.delete_secret_accounts(environment, &environment_id, name)?;
            }
            for name in &current_names {
                let existing_account = format!("{environment_id}/{name}");
                let legacy_account = format!("{environment}/{name}");
                let value = values.get(name).cloned().or_else(|| {
                    snapshot
                        .get(&existing_account)
                        .and_then(|value| value.as_ref())
                        .or_else(|| {
                            snapshot
                                .get(&legacy_account)
                                .and_then(|value| value.as_ref())
                        })
                        .cloned()
                        .map(Value::String)
                });
                if let Some(value) = value.as_ref() {
                    let text = value_to_secret(value)?;
                    self.backend
                        .set(&self.service, &format!("{environment_id}/{name}"), &text)?;
                }
                // Once the stable account has been written (or was already
                // present), remove the name-based compatibility account.
                self.backend.delete(&self.service, &legacy_account)?;
            }

            let entry = stored
                .environments
                .entry(environment.to_string())
                .or_default();
            entry.clear();
            for (name, value) in values {
                if !current_names.contains(name) {
                    entry.insert(name.clone(), value.clone());
                }
            }
            if current_names.is_empty() {
                stored.secret_names.remove(environment);
            } else {
                stored
                    .secret_names
                    .insert(environment.to_string(), current_names);
            }
            self.write(&stored)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.rollback_state(&original, &snapshot, error)),
        }
    }

    pub fn rename_environment(
        &self,
        old_name: &str,
        new_name: &str,
        secret_names: &[String],
    ) -> Result<(), String> {
        if old_name == new_name {
            return Ok(());
        }

        let _guard = self.lock_guard()?;
        let mut stored = self.read()?;
        let original = stored.clone();
        let values = self.load_from_stored(&stored, old_name, secret_names)?;
        let old_id = stored.environment_ids.get(old_name).cloned();
        let stale_new_id = stored.environment_ids.get(new_name).cloned();
        let new_id = old_id.clone().unwrap_or_else(new_environment_id);
        let previous_names = stored
            .secret_names
            .get(old_name)
            .cloned()
            .unwrap_or_default();
        let current_names = secret_names.iter().cloned().collect::<BTreeSet<_>>();
        let names = previous_names
            .union(&current_names)
            .cloned()
            .collect::<BTreeSet<_>>();
        let account_names = self
            .account_names(old_name, old_id.as_deref(), names.iter().cloned())
            .into_iter()
            .chain(self.account_names(new_name, stale_new_id.as_deref(), names.iter().cloned()))
            .chain(names.iter().map(|name| format!("{new_id}/{name}")))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let snapshot = self.capture_accounts(&account_names)?;
        let result = (|| -> Result<(), String> {
            // Legacy accounts are copied to stable IDs before the metadata is
            // changed. A blank current secret intentionally preserves the
            // existing stable account.
            for name in &current_names {
                if let Some(value) = values.get(name) {
                    let text = value_to_secret(value)?;
                    self.backend
                        .set(&self.service, &format!("{new_id}/{name}"), &text)?;
                }
            }

            let new_entry = values
                .iter()
                .filter(|(name, _)| !current_names.contains(*name))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect::<BTreeMap<_, _>>();
            stored.environments.remove(old_name);
            stored.environment_ids.remove(old_name);
            stored.secret_names.remove(old_name);
            stored.deleted_environments.remove(old_name);
            stored.environments.remove(new_name);
            stored.environment_ids.remove(new_name);
            stored.secret_names.remove(new_name);
            stored.deleted_environments.remove(new_name);
            if !values.is_empty() || old_id.is_some() || !current_names.is_empty() {
                stored.environments.insert(new_name.to_string(), new_entry);
                stored
                    .environment_ids
                    .insert(new_name.to_string(), new_id.clone());
                if !current_names.is_empty() {
                    stored
                        .secret_names
                        .insert(new_name.to_string(), current_names.clone());
                }
            }
            self.write(&stored)?;

            // Stable IDs survive a rename; all name-based and replaced-target
            // accounts are removed after the new metadata is durable.
            for name in &names {
                self.backend
                    .delete(&self.service, &format!("{old_name}/{name}"))?;
                self.backend
                    .delete(&self.service, &format!("{new_name}/{name}"))?;
                if let Some(stale_new_id) = &stale_new_id
                    && stale_new_id != &new_id
                {
                    self.backend
                        .delete(&self.service, &format!("{stale_new_id}/{name}"))?;
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.rollback_state(&original, &snapshot, error)),
        }
    }

    /// Remove both persisted non-secret values and Keychain values for an
    /// environment. Missing Keychain entries are intentionally treated as a
    /// successful delete so a partially migrated store can be retried.
    pub fn delete_environment(
        &self,
        environment: &str,
        secret_names: &[String],
    ) -> Result<(), String> {
        self.delete_environment_with_backup(environment, secret_names)
            .map(|_| ())
    }

    /// Delete an environment's private values and return enough state to
    /// restore them if the corresponding public source mutation fails.
    pub fn delete_environment_with_backup(
        &self,
        environment: &str,
        secret_names: &[String],
    ) -> Result<PrivateStoreBackup, String> {
        let _guard = self.lock_guard()?;
        let mut stored = self.read()?;
        let original = stored.clone();
        let names = stored
            .secret_names
            .get(environment)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .chain(secret_names.iter().cloned())
            .collect::<BTreeSet<_>>();
        let environment_id = stored.environment_ids.get(environment).cloned();
        let account_names = self.account_names(
            environment,
            environment_id.as_deref(),
            names.iter().cloned(),
        );
        let snapshot = self.capture_accounts(&account_names)?;
        let result = (|| -> Result<(), String> {
            for account in snapshot.keys() {
                self.backend.delete(&self.service, account)?;
            }
            stored.environments.remove(environment);
            stored.environment_ids.remove(environment);
            stored.secret_names.remove(environment);
            stored.deleted_environments.insert(environment.to_string());
            self.write(&stored)
        })();
        match result {
            Ok(()) => Ok(PrivateStoreBackup {
                stored: original,
                accounts: snapshot,
            }),
            Err(error) => Err(self.rollback_state(&original, &snapshot, error)),
        }
    }

    /// Restore a backup returned by `delete_environment_with_backup`.
    pub fn restore_environment_backup(&self, backup: PrivateStoreBackup) -> Result<(), String> {
        let _guard = self.lock_guard()?;
        let mut errors = Vec::new();
        if let Err(error) = self.write(&backup.stored) {
            errors.push(error);
        }
        if let Err(error) = self.restore_accounts(&backup.accounts) {
            errors.push(error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Explicitly clear selected secret values while leaving the environment
    /// and its non-secret values intact.
    pub fn clear_secrets(&self, environment: &str, secret_names: &[String]) -> Result<(), String> {
        let _guard = self.lock_guard()?;
        let mut stored = self.read()?;
        let original = stored.clone();
        let names = secret_names.iter().cloned().collect::<BTreeSet<_>>();
        let environment_id = stored.environment_ids.get(environment).cloned();
        let account_names = self.account_names(
            environment,
            environment_id.as_deref(),
            names.iter().cloned(),
        );
        let snapshot = self.capture_accounts(&account_names)?;
        let result = (|| -> Result<(), String> {
            for account in snapshot.keys() {
                self.backend.delete(&self.service, account)?;
            }
            if let Some(existing) = stored.secret_names.get_mut(environment) {
                existing.retain(|name| !names.contains(name));
                if existing.is_empty() {
                    stored.secret_names.remove(environment);
                }
            }
            self.write(&stored)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.rollback_state(&original, &snapshot, error)),
        }
    }

    /// Return whether a source collection has already had its legacy private
    /// values migrated into this workspace's store.
    pub fn legacy_migration_complete(&self, source_root: &Path) -> Result<bool, String> {
        let _guard = self.lock_guard()?;
        Ok(self
            .read()?
            .migrated_legacy_sources
            .contains(&path_id(source_root)))
    }

    /// Mark one legacy collection as migrated only after all of its values
    /// have been copied successfully.
    pub fn mark_legacy_migration_complete(&self, source_root: &Path) -> Result<(), String> {
        let _guard = self.lock_guard()?;
        let mut stored = self.read()?;
        stored.migrated_legacy_sources.insert(path_id(source_root));
        self.write(&stored)
    }

    /// Check a deletion tombstone without exposing the private record itself.
    pub fn is_deleted(&self, environment: &str) -> Result<bool, String> {
        let _guard = self.lock_guard()?;
        Ok(self.read()?.deleted_environments.contains(environment))
    }

    fn lock_guard(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.lock
            .lock()
            .map_err(|_| "private store lock poisoned".to_string())
    }

    fn account_names<I>(
        &self,
        environment: &str,
        environment_id: Option<&str>,
        names: I,
    ) -> Vec<String>
    where
        I: IntoIterator<Item = String>,
    {
        let mut accounts = BTreeSet::new();
        for name in names {
            if let Some(environment_id) = environment_id {
                accounts.insert(format!("{environment_id}/{name}"));
            }
            accounts.insert(format!("{environment}/{name}"));
        }
        accounts.into_iter().collect()
    }

    fn capture_accounts(
        &self,
        accounts: &[String],
    ) -> Result<BTreeMap<String, Option<String>>, String> {
        accounts
            .iter()
            .map(|account| {
                self.backend
                    .get(&self.service, account)
                    .map(|value| (account.clone(), value))
            })
            .collect()
    }

    fn restore_accounts(&self, accounts: &BTreeMap<String, Option<String>>) -> Result<(), String> {
        let mut errors = Vec::new();
        for (account, value) in accounts {
            let result = match value {
                Some(value) => self.backend.set(&self.service, account, value),
                None => self.backend.delete(&self.service, account),
            };
            if let Err(error) = result {
                errors.push(format!("{account}: {error}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "failed to restore secret accounts: {}",
                errors.join("; ")
            ))
        }
    }

    fn rollback_state(
        &self,
        original: &Stored,
        accounts: &BTreeMap<String, Option<String>>,
        error: String,
    ) -> String {
        let mut errors = Vec::new();
        if let Err(rollback_error) = self.write(original) {
            errors.push(rollback_error);
        }
        if let Err(rollback_error) = self.restore_accounts(accounts) {
            errors.push(rollback_error);
        }
        if errors.is_empty() {
            error
        } else {
            format!("{error}; rollback failed: {}", errors.join("; "))
        }
    }

    fn delete_secret_accounts(
        &self,
        environment: &str,
        environment_id: &str,
        name: &str,
    ) -> Result<(), String> {
        self.backend
            .delete(&self.service, &format!("{environment_id}/{name}"))?;
        self.backend
            .delete(&self.service, &format!("{environment}/{name}"))
    }

    fn read(&self) -> Result<Stored, String> {
        if !self.path.is_file() {
            return Ok(Stored::default());
        }
        let source = fs::read_to_string(&self.path)
            .map_err(|error| format!("failed to read private store: {error}"))?;
        serde_json::from_str(&source).map_err(|error| format!("invalid private store: {error}"))
    }

    fn write(&self, stored: &Stored) -> Result<(), String> {
        let encoded = serde_json::to_vec_pretty(stored)
            .map_err(|error| format!("failed to encode private store: {error}"))?;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let temporary = self
            .path
            .with_file_name(format!(".private-{}-{unique}.tmp", std::process::id()));
        let result = (|| -> Result<(), std::io::Error> {
            fs::write(&temporary, encoded)?;
            // Windows requires a writable handle for FlushFileBuffers.
            let file = fs::OpenOptions::new().write(true).open(&temporary)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &self.path)?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            return Err(format!("failed to replace private store: {error}"));
        }
        Ok(())
    }
}

fn new_environment_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn value_to_secret(value: &Value) -> Result<String, String> {
    match value {
        Value::String(value) => Ok(value.clone()),
        other => serde_json::to_string(other)
            .map_err(|error| format!("failed to encode secret: {error}")),
    }
}

fn path_id(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
