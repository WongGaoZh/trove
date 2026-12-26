use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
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

/// A source and its content hash read from one byte snapshot.
///
/// Callers use this when they need to display both values. Keeping the read
/// here avoids pairing text from one filesystem read with a hash from another
/// read while an external editor is replacing the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSnapshot {
    pub source: String,
    pub hash: String,
}

type PathLock = Arc<Mutex<()>>;

fn path_locks() -> &'static Mutex<HashMap<PathBuf, PathLock>> {
    static PATH_LOCKS: OnceLock<Mutex<HashMap<PathBuf, PathLock>>> = OnceLock::new();
    PATH_LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_key(path: &Path) -> PathBuf {
    if let Ok(path) = fs::canonicalize(path) {
        return path;
    }
    if let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) {
        let parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        return parent.join(file_name);
    }
    path.to_path_buf()
}

fn with_path_lock<T>(
    path: &Path,
    operation: impl FnOnce() -> Result<T, SaveError>,
) -> Result<T, SaveError> {
    let lock = {
        let mut locks = path_locks()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        // The map owns one reference to every lock. Once no operation retains
        // a lock, discard that idle entry before adding another path so a long
        // running workspace does not accumulate one mutex per historical file.
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        locks
            .entry(lock_key(path))
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    };
    let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
    operation()
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, SaveError> {
    fs::read(path).map_err(|source| SaveError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Read a UTF-8 source and its hash from exactly one filesystem byte read.
pub fn read_source_snapshot(path: &Path) -> Result<SourceSnapshot, SaveError> {
    let bytes = read_bytes(path)?;
    let hash = hash_bytes(&bytes);
    let source = String::from_utf8(bytes).map_err(|error| SaveError::Io {
        path: path.to_path_buf(),
        source: io::Error::new(io::ErrorKind::InvalidData, error),
    })?;
    Ok(SourceSnapshot { source, hash })
}

pub fn request_file_hash(path: &Path) -> Result<String, SaveError> {
    let bytes = read_bytes(path)?;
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

    if expected_hash.is_some() {
        return save_source_file(path, source, expected_hash);
    }
    with_path_lock(path, || {
        read_bytes(path)?;
        write_atomic_replacement(path, source)?;
        Ok(hash_bytes(source.as_bytes()))
    })
}

/// Save a source file, optionally checking its expected version.
///
/// This preserves the collection mutation API's historical behavior: `None`
/// updates an existing file unconditionally or creates a missing file, while
/// `Some(hash)` requires that the file exists at that version. The create path
/// still uses a no-replace filesystem operation, so a file that appears before
/// the write is reported as a conflict rather than overwritten.
pub(crate) fn save_source_file(
    path: &Path,
    source: &str,
    expected_hash: Option<&str>,
) -> Result<String, SaveError> {
    with_path_lock(path, || {
        match read_bytes(path) {
            Ok(bytes) => {
                if let Some(expected) = expected_hash {
                    let actual = hash_bytes(&bytes);
                    if expected != actual {
                        return Err(SaveError::Conflict {
                            expected: expected.to_string(),
                            actual,
                        });
                    }
                }
                write_atomic_replacement(path, source)?;
            }
            Err(SaveError::Io { source: error, .. }) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(expected) = expected_hash {
                    return Err(SaveError::Conflict {
                        expected: expected.to_string(),
                        actual: "<missing>".to_string(),
                    });
                }
                write_atomic_create(path, source)?;
            }
            Err(error) => return Err(error),
        }
        Ok(hash_bytes(source.as_bytes()))
    })
}

/// Save a file that was opened as either absent or at a specific version.
///
/// `None` means the caller observed that the file did not exist and therefore
/// creation must fail if another writer creates it first. `Some(hash)` means
/// the caller observed that version and replacement is allowed only when the
/// same bytes are still on disk.
pub(crate) fn save_source_file_or_create(
    path: &Path,
    source: &str,
    expected_hash: Option<&str>,
) -> Result<String, SaveError> {
    if expected_hash.is_some() {
        return save_source_file(path, source, expected_hash);
    }
    create_source_file(path, source)?;
    Ok(hash_bytes(source.as_bytes()))
}

/// Atomically create a new file without replacing a path that appeared after
/// the caller checked it. This is used by collection mutations such as
/// creating a request or folder configuration.
pub(crate) fn create_source_file(path: &Path, source: &str) -> Result<(), SaveError> {
    with_path_lock(path, || write_atomic_create(path, source))
}

/// Replace a source file while participating in the per-path write lock.
/// Collection mutations use this for metadata updates that are not exposed as
/// optimistic, hash-checked saves.
pub(crate) fn replace_source_file(path: &Path, source: &str) -> Result<(), SaveError> {
    with_path_lock(path, || write_atomic_replacement(path, source))
}

fn temporary_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "source.yml".to_string());
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    path.parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{file_name}.tmp-{}-{unique}", std::process::id()))
}

fn write_temporary(path: &Path, source: &str) -> Result<PathBuf, SaveError> {
    let temporary = temporary_path(path);
    let mut file = fs::File::create_new(&temporary).map_err(|source| SaveError::Io {
        path: temporary.clone(),
        source,
    })?;
    let result = (|| -> Result<(), io::Error> {
        file.write_all(source.as_bytes())?;
        if let Ok(metadata) = fs::metadata(path) {
            fs::set_permissions(&temporary, metadata.permissions())?;
        }
        file.sync_all()?;
        Ok(())
    })();
    if let Err(source) = result {
        let _ = fs::remove_file(&temporary);
        return Err(SaveError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(temporary)
}

fn write_atomic_replacement(path: &Path, source: &str) -> Result<(), SaveError> {
    let temporary = write_temporary(path, source)?;
    if let Err(source_error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(SaveError::Io {
            path: path.to_path_buf(),
            source: source_error,
        });
    }
    Ok(())
}

fn write_atomic_create(path: &Path, source: &str) -> Result<(), SaveError> {
    let temporary = write_temporary(path, source)?;
    let result = fs::hard_link(&temporary, path);
    let _ = fs::remove_file(&temporary);
    match result {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => Err(SaveError::Conflict {
            expected: "<missing>".to_string(),
            actual: "<present>".to_string(),
        }),
        Err(source) => Err(SaveError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
