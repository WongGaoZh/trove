use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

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

    #[cfg(not(target_os = "macos"))]
    fn set(&self, _service: &str, _account: &str, _value: &str) -> Result<(), String> {
        Err("keychain storage is unavailable on this platform".to_string())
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

    #[cfg(not(target_os = "macos"))]
    fn get(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        Err("keychain storage is unavailable on this platform".to_string())
    }

    #[cfg(target_os = "macos")]
    fn delete(&self, service: &str, account: &str) -> Result<(), String> {
        match passwords::delete_generic_password(service, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == -25300 => Ok(()),
            Err(error) => Err(format!("keychain delete failed (status {})", error.code())),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn delete(&self, _service: &str, _account: &str) -> Result<(), String> {
        Err("keychain storage is unavailable on this platform".to_string())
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
}

#[derive(Clone)]
pub struct PrivateStore<B: SecretBackend = KeychainBackend> {
    path: PathBuf,
    service: String,
    backend: B,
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
        })
    }

    pub fn load(
        &self,
        environment: &str,
        secret_names: &[String],
    ) -> Result<BTreeMap<String, Value>, String> {
        let stored = self.read()?;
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
        let mut stored = self.read()?;
        stored.deleted_environments.remove(environment);
        let environment_id = stored
            .environment_ids
            .entry(environment.to_string())
            .or_insert_with(new_environment_id)
            .clone();
        for name in secret_names {
            if let Some(value) = values.get(name) {
                let text = match value {
                    Value::String(value) => value.clone(),
                    other => serde_json::to_string(other)
                        .map_err(|error| format!("failed to encode secret: {error}"))?,
                };
                self.backend
                    .set(&self.service, &format!("{environment_id}/{name}"), &text)?;
            }
        }

        let entry = stored
            .environments
            .entry(environment.to_string())
            .or_default();
        entry.clear();
        for (name, value) in values {
            if !secret_names.contains(name) {
                entry.insert(name.clone(), value.clone());
            }
        }
        self.write(&stored)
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

        let mut stored = self.read()?;
        let original = stored.clone();
        let values = self.load(old_name, secret_names)?;
        let old_id = stored.environment_ids.get(old_name).cloned();
        let stale_new_id = stored.environment_ids.get(new_name).cloned();
        let new_id = old_id.clone().unwrap_or_else(new_environment_id);

        // Legacy stores key secrets by environment name. Copy every available
        // secret to the stable account before changing metadata; this also
        // repairs a partially migrated account where load() had to fall back
        // to the legacy key. The old account is deleted only after the new
        // private record is durable.
        for name in secret_names {
            if let Some(value) = values.get(name) {
                let text = match value {
                    Value::String(value) => value.clone(),
                    other => serde_json::to_string(other)
                        .map_err(|error| format!("failed to encode secret: {error}"))?,
                };
                self.backend
                    .set(&self.service, &format!("{new_id}/{name}"), &text)?;
            }
        }

        let new_entry: BTreeMap<String, Value> = values
            .iter()
            .filter(|(name, _)| !secret_names.contains(name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        stored.environments.remove(old_name);
        stored.environment_ids.remove(old_name);
        stored.deleted_environments.remove(old_name);
        stored.environments.remove(new_name);
        stored.environment_ids.remove(new_name);
        stored.deleted_environments.remove(new_name);
        if !values.is_empty() || old_id.is_some() {
            stored.environments.insert(new_name.to_string(), new_entry);
            stored
                .environment_ids
                .insert(new_name.to_string(), new_id.clone());
        }
        self.write(&stored)?;

        for name in secret_names {
            // Legacy accounts are never retained by a stable-ID rename. The
            // stable account itself is deliberately preserved when old_id is
            // already present.
            if (old_id.is_none() || format!("{old_name}/{name}") != format!("{new_id}/{name}"))
                && let Err(error) = self
                    .backend
                    .delete(&self.service, &format!("{old_name}/{name}"))
            {
                self.rollback_rename(
                    &original,
                    old_id.as_deref(),
                    old_name,
                    &values,
                    secret_names,
                );
                return Err(error);
            }
            if let Some(stale_new_id) = &stale_new_id
                && stale_new_id != &new_id
                && let Err(error) = self
                    .backend
                    .delete(&self.service, &format!("{stale_new_id}/{name}"))
            {
                self.rollback_rename(
                    &original,
                    old_id.as_deref(),
                    old_name,
                    &values,
                    secret_names,
                );
                return Err(error);
            }
        }
        Ok(())
    }

    fn rollback_rename(
        &self,
        original: &Stored,
        old_id: Option<&str>,
        old_name: &str,
        values: &BTreeMap<String, Value>,
        secret_names: &[String],
    ) {
        let _ = self.write(original);
        if old_id.is_none() {
            for name in secret_names {
                if let Some(value) = values.get(name) {
                    let text = match value {
                        Value::String(value) => value.clone(),
                        other => match serde_json::to_string(other) {
                            Ok(value) => value,
                            Err(_) => continue,
                        },
                    };
                    let _ = self
                        .backend
                        .set(&self.service, &format!("{old_name}/{name}"), &text);
                }
            }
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
        let mut stored = self.read()?;
        let environment_id = stored.environment_ids.get(environment).cloned();
        for name in secret_names {
            if let Some(environment_id) = &environment_id {
                self.backend
                    .delete(&self.service, &format!("{environment_id}/{name}"))?;
            }
            self.backend
                .delete(&self.service, &format!("{environment}/{name}"))?;
        }
        stored.environments.remove(environment);
        stored.environment_ids.remove(environment);
        stored.deleted_environments.insert(environment.to_string());
        self.write(&stored)
    }

    /// Return whether a source collection has already had its legacy private
    /// values migrated into this workspace's store.
    pub fn legacy_migration_complete(&self, source_root: &Path) -> Result<bool, String> {
        Ok(self
            .read()?
            .migrated_legacy_sources
            .contains(&path_id(source_root)))
    }

    /// Mark one legacy collection as migrated only after all of its values
    /// have been copied successfully.
    pub fn mark_legacy_migration_complete(&self, source_root: &Path) -> Result<(), String> {
        let mut stored = self.read()?;
        stored.migrated_legacy_sources.insert(path_id(source_root));
        self.write(&stored)
    }

    /// Check a deletion tombstone without exposing the private record itself.
    pub fn is_deleted(&self, environment: &str) -> Result<bool, String> {
        Ok(self.read()?.deleted_environments.contains(environment))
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
            let file = fs::File::open(&temporary)?;
            file.sync_all()?;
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

fn path_id(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
