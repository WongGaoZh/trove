use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub trait SecretBackend: Send + Sync {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String>;
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String>;
}

#[derive(Debug, Clone, Default)]
pub struct KeychainBackend;

impl SecretBackend for KeychainBackend {
    fn set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        let output = Command::new("security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                service,
                "-a",
                account,
                "-w",
                value,
            ])
            .output()
            .map_err(|error| format!("failed to run security: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        let output = Command::new("security")
            .args(["find-generic-password", "-s", service, "-a", account, "-w"])
            .output()
            .map_err(|error| format!("failed to run security: {error}"))?;
        if output.status.success() {
            Ok(Some(
                String::from_utf8_lossy(&output.stdout)
                    .trim_end()
                    .to_string(),
            ))
        } else {
            Ok(None)
        }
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
}

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    environments: BTreeMap<String, BTreeMap<String, Value>>,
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
        let mut values = self
            .read()?
            .environments
            .get(environment)
            .cloned()
            .unwrap_or_default();
        for name in secret_names {
            if let Some(value) = self
                .backend
                .get(&self.service, &format!("{environment}/{name}"))?
            {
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
        for name in secret_names {
            if let Some(value) = values.get(name) {
                let text = match value {
                    Value::String(value) => value.clone(),
                    other => serde_json::to_string(other)
                        .map_err(|error| format!("failed to encode secret: {error}"))?,
                };
                self.backend
                    .set(&self.service, &format!("{environment}/{name}"), &text)?;
            }
        }

        let mut stored = self.read()?;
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
        let values = self.load(old_name, secret_names)?;
        if !values.is_empty() {
            self.save(new_name, &values, secret_names)?;
        }
        Ok(())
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
