use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid YAML at line {line}, column {column}: {message}")]
    InvalidYaml {
        line: usize,
        column: usize,
        message: String,
    },
    #[error("file changed on disk (expected {expected}, found {actual})")]
    Conflict { expected: String, actual: String },
}

pub fn request_file_hash(path: &Path) -> Result<String, SaveError> {
    let bytes = fs::read(path).map_err(|source| SaveError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(hash_bytes(&bytes))
}

pub fn save_request_source(
    path: &Path,
    source: &str,
    expected_hash: Option<&str>,
) -> Result<String, SaveError> {
    let value: serde_json::Value =
        serde_yaml_ng::from_str(source).map_err(|error| match error.location() {
            Some(location) => SaveError::InvalidYaml {
                line: location.line(),
                column: location.column(),
                message: error.to_string(),
            },
            None => SaveError::InvalidYaml {
                line: 1,
                column: 1,
                message: error.to_string(),
            },
        })?;
    if !value.is_object() {
        return Err(SaveError::InvalidYaml {
            line: 1,
            column: 1,
            message: "request YAML must be a mapping".to_string(),
        });
    }

    let current_hash = request_file_hash(path)?;
    if let Some(expected) = expected_hash
        && expected != current_hash
    {
        return Err(SaveError::Conflict {
            expected: expected.to_string(),
            actual: current_hash,
        });
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "request.yml".to_string());
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temporary = parent.join(format!(".{file_name}.tmp-{}-{unique}", std::process::id()));

    let write_result = (|| -> Result<(), std::io::Error> {
        fs::write(&temporary, source)?;
        if let Ok(metadata) = fs::metadata(path) {
            fs::set_permissions(&temporary, metadata.permissions())?;
        }
        let file = fs::File::open(&temporary)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();

    if let Err(source_error) = write_result {
        let _ = fs::remove_file(&temporary);
        return Err(SaveError::Io {
            path: path.to_path_buf(),
            source: source_error,
        });
    }

    Ok(hash_bytes(source.as_bytes()))
}

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
