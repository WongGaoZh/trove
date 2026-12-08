use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{collection_root_file, load_collection};

#[derive(Debug, thiserror::Error)]
pub enum MutationError {
    #[error("invalid name `{name}`: {reason}")]
    InvalidName { name: String, reason: String },
    #[error("invalid path `{path}`: {reason}")]
    InvalidPath { path: String, reason: String },
    #[error("item `{path}` was not found")]
    NotFound { path: String },
    #[error("target `{path}` already exists")]
    AlreadyExists { path: String },
    #[error("too many existing directories named `{name}` in {parent}")]
    TooManyDuplicates { parent: PathBuf, name: String },
    #[error("collection root is invalid: {0}")]
    InvalidRoot(String),
    #[error("invalid YAML: {0}")]
    InvalidYaml(String),
    #[error("file changed on disk: {0}")]
    Conflict(String),
    #[error("failed to access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to move {path} to the Trash: {message}")]
    Trash { path: PathBuf, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationResult {
    pub path: PathBuf,
}

/// Validate a single user-controlled collection name before it becomes a path component.
pub fn validate_name(name: &str) -> Result<(), MutationError> {
    if name.trim().is_empty() {
        return Err(invalid_name(name, "name must not be empty"));
    }
    if name == "." || name == ".." {
        return Err(invalid_name(name, "dot path components are not allowed"));
    }
    if Path::new(name).is_absolute() || name.contains('/') || name.contains('\\') {
        return Err(invalid_name(name, "path separators are not allowed"));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid_name(name, "control characters are not allowed"));
    }
    Ok(())
}

fn invalid_name(name: &str, reason: &str) -> MutationError {
    MutationError::InvalidName {
        name: name.to_string(),
        reason: reason.to_string(),
    }
}

pub fn create_folder(
    root: &Path,
    parent: Option<&str>,
    name: &str,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    let root = collection_root(root)?;
    let parent = existing_directory(&root, parent)?;
    let path = parent.join(name);
    if path.exists() {
        return Err(MutationError::AlreadyExists {
            path: path.display().to_string(),
        });
    }
    fs::create_dir(&path).map_err(|source| io_error(&path, source))?;
    Ok(MutationResult { path })
}

pub fn create_request(
    root: &Path,
    parent: Option<&str>,
    name: &str,
    source: &str,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    validate_request_source(source)?;
    let root = collection_root(root)?;
    let parent = existing_directory(&root, parent)?;
    let path = parent.join(request_file_name(name));
    if path.exists() {
        return Err(MutationError::AlreadyExists {
            path: path.display().to_string(),
        });
    }
    write_new_file(&path, source)?;
    Ok(MutationResult { path })
}

pub fn create_environment(
    root: &Path,
    name: &str,
    source: &str,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    validate_request_source(source)?;
    let root = collection_root(root)?;
    let directory = root.join("environments");
    fs::create_dir_all(&directory).map_err(|error| io_error(&directory, error))?;
    let path = directory.join(request_file_name(name));
    ensure_target(&path)?;
    write_new_file(&path, source)?;
    Ok(MutationResult { path })
}

pub fn create_collection(
    parent: &Path,
    name: &str,
    folder_name: &str,
    source: &str,
) -> Result<MutationResult, MutationError> {
    if name.trim().is_empty() {
        return Err(invalid_name(name, "name must not be empty"));
    }
    validate_name(folder_name)?;
    validate_request_source(source)?;
    let parent = fs::canonicalize(parent).map_err(|error| io_error(parent, error))?;
    if !parent.is_dir() {
        return Err(MutationError::InvalidPath {
            path: parent.display().to_string(),
            reason: "parent is not a directory".to_string(),
        });
    }
    let (path, created) = prepare_collection_directory(&parent, folder_name)?;
    let root_file = path.join("opencollection.yml");
    if let Err(error) = write_new_file(&root_file, source) {
        if created {
            let _ = fs::remove_dir(&path);
        } else {
            let _ = fs::remove_file(&root_file);
        }
        return Err(error);
    }
    Ok(MutationResult { path })
}

const MAX_COLLECTION_DIRECTORY_ATTEMPTS: usize = 200;

/// Choose the directory for a new collection using Bruno's create semantics:
/// reuse an existing empty directory, otherwise create a numeric sibling.
fn prepare_collection_directory(
    parent: &Path,
    folder_name: &str,
) -> Result<(PathBuf, bool), MutationError> {
    let desired = parent.join(folder_name);
    match fs::symlink_metadata(&desired) {
        Ok(metadata) if metadata.file_type().is_dir() => {
            if is_effectively_empty(&desired)? {
                return Ok((desired, false));
            }
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&desired).map_err(|error| io_error(&desired, error))?;
            return Ok((desired, true));
        }
        Err(error) => return Err(io_error(&desired, error)),
    }

    for counter in 1..MAX_COLLECTION_DIRECTORY_ATTEMPTS {
        let candidate = parent.join(format!("{folder_name} {counter}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok((candidate, true)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(io_error(&candidate, error)),
        }
    }
    Err(MutationError::TooManyDuplicates {
        parent: parent.to_path_buf(),
        name: folder_name.to_string(),
    })
}

fn is_effectively_empty(directory: &Path) -> Result<bool, MutationError> {
    let entries = fs::read_dir(directory).map_err(|error| io_error(directory, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_error(directory, error))?;
        let is_ds_store = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(".DS_Store"));
        if !is_ds_store {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Materialize a bundled OpenCollection document into a new directory.
///
/// The bundled `items` tree is deliberately removed from the root file before
/// writing. Trove's normal loader reads directory items, while the source
/// remains a valid OpenCollection root document after materialization.
pub fn create_collection_from_source(
    parent: &Path,
    name: &str,
    source: &str,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    let mut root: serde_json::Value = serde_yaml_ng::from_str(source)
        .map_err(|error| MutationError::InvalidYaml(error.to_string()))?;
    let root_object = root.as_object_mut().ok_or_else(|| {
        MutationError::InvalidYaml("collection source must be a mapping".to_string())
    })?;
    let items = root_object
        .get("items")
        .cloned()
        .unwrap_or_else(|| serde_json::Value::Array(Vec::new()));
    let items = items.as_array().ok_or_else(|| {
        MutationError::InvalidYaml("collection items must be an array".to_string())
    })?;

    let mut plan = ImportPlan::default();
    collect_import_items(items, Path::new(""), &mut plan)?;
    root_object.remove("items");
    root_object.insert("bundled".to_string(), serde_json::Value::Bool(false));
    let root_source = serde_yaml_ng::to_string(&root)
        .map_err(|error| MutationError::InvalidYaml(error.to_string()))?;

    let parent = fs::canonicalize(parent).map_err(|error| io_error(parent, error))?;
    if !parent.is_dir() {
        return Err(MutationError::InvalidPath {
            path: parent.display().to_string(),
            reason: "parent is not a directory".to_string(),
        });
    }
    let path = parent.join(name);
    ensure_target(&path)?;
    fs::create_dir(&path).map_err(|error| io_error(&path, error))?;

    let write_result = (|| -> Result<(), MutationError> {
        write_new_file(&path.join("opencollection.yml"), &root_source)?;
        for directory in &plan.directories {
            fs::create_dir_all(path.join(directory))
                .map_err(|error| io_error(&path.join(directory), error))?;
        }
        for file in &plan.files {
            let target = path.join(&file.relative_path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
            }
            write_new_file(&target, &file.source)?;
        }
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = fs::remove_dir_all(&path);
        return Err(error);
    }
    Ok(MutationResult { path })
}

#[derive(Default)]
struct ImportPlan {
    directories: Vec<PathBuf>,
    files: Vec<ImportedFile>,
    paths: HashSet<PathBuf>,
}

struct ImportedFile {
    relative_path: PathBuf,
    source: String,
}

fn collect_import_items(
    items: &[serde_json::Value],
    parent: &Path,
    plan: &mut ImportPlan,
) -> Result<(), MutationError> {
    for item in items {
        let object = item.as_object().ok_or_else(|| {
            MutationError::InvalidYaml("collection item must be a mapping".to_string())
        })?;
        let info = object
            .get("info")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| {
                MutationError::InvalidYaml("collection item.info is required".to_string())
            })?;
        let name = info
            .get("name")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                MutationError::InvalidYaml("collection item.info.name is required".to_string())
            })?;
        validate_name(name)?;

        if let Some(children) = object.get("items") {
            let children = children.as_array().ok_or_else(|| {
                MutationError::InvalidYaml(format!("folder `{name}` items must be an array"))
            })?;
            let relative = parent.join(name);
            register_import_path(plan, &relative)?;
            plan.directories.push(relative.clone());

            let folder_source = serde_yaml_ng::to_string(&serde_json::json!({
                "info": { "name": name, "type": "folder" },
                "request": object.get("request").cloned().unwrap_or(serde_json::Value::Null),
            }))
            .map_err(|error| MutationError::InvalidYaml(error.to_string()))?;
            let folder_source = if object.get("request").is_some() {
                folder_source
            } else {
                serde_yaml_ng::to_string(&serde_json::json!({
                    "info": { "name": name, "type": "folder" },
                }))
                .map_err(|error| MutationError::InvalidYaml(error.to_string()))?
            };
            plan.files.push(ImportedFile {
                relative_path: relative.join("folder.yml"),
                source: folder_source,
            });
            register_import_path(plan, &relative.join("folder.yml"))?;
            collect_import_items(children, &relative, plan)?;
            continue;
        }

        let request_value = object
            .get("request")
            .cloned()
            .or_else(|| object.get("http").map(|_| item.clone()))
            .ok_or_else(|| {
                MutationError::InvalidYaml(format!("item `{name}` must contain request or items"))
            })?;
        let request = request_value.as_object().ok_or_else(|| {
            MutationError::InvalidYaml(format!("request item `{name}` must be a mapping"))
        })?;
        let relative = parent.join(request_file_name(name));
        register_import_path(plan, &relative)?;
        let source = serde_yaml_ng::to_string(&serde_json::Value::Object(request.clone()))
            .map_err(|error| MutationError::InvalidYaml(error.to_string()))?;
        plan.files.push(ImportedFile {
            relative_path: relative,
            source,
        });
    }
    Ok(())
}

fn register_import_path(plan: &mut ImportPlan, path: &Path) -> Result<(), MutationError> {
    if !plan.paths.insert(path.to_path_buf()) {
        return Err(MutationError::AlreadyExists {
            path: path.display().to_string(),
        });
    }
    Ok(())
}

/// Save a config file atomically, creating it when it does not exist yet.
pub fn save_source_file(
    path: &Path,
    source: &str,
    expected_hash: Option<&str>,
) -> Result<String, MutationError> {
    validate_request_source(source)?;
    if path.exists() {
        return super::save::save_request_source(path, source, expected_hash).map_err(|error| {
            match error {
                super::SaveError::Conflict { .. } => MutationError::Conflict(error.to_string()),
                super::SaveError::InvalidYaml { message, .. } => {
                    MutationError::InvalidYaml(message)
                }
                super::SaveError::Io { path, source } => MutationError::Io { path, source },
            }
        });
    }
    if expected_hash.is_some() {
        return Err(MutationError::Conflict(
            "file no longer exists on disk".to_string(),
        ));
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
    write_new_file(path, source)?;
    Ok(super::save::hash_bytes(source.as_bytes()))
}

pub fn clone_item(
    root: &Path,
    source: &str,
    parent: Option<&str>,
    name: &str,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    let root = collection_root(root)?;
    let source = existing_item(&root, source)?;
    let parent = existing_directory(&root, parent)?;
    let target_name = if source.is_file() {
        request_file_name_with_extension(name, &source)
    } else {
        name.to_string()
    };
    let target = parent.join(target_name);
    ensure_target(&target)?;
    copy_item(&source, &target)?;
    Ok(MutationResult { path: target })
}

pub fn rename_item(
    root: &Path,
    source: &str,
    name: &str,
    updated_source: Option<&str>,
) -> Result<MutationResult, MutationError> {
    validate_name(name)?;
    if let Some(source) = updated_source {
        validate_request_source(source)?;
    }
    let root = collection_root(root)?;
    let source_path = existing_item(&root, source)?;
    let file_name = if source_path.is_file() {
        request_file_name_with_extension(name, &source_path)
    } else {
        name.to_string()
    };
    let target = source_path
        .parent()
        .unwrap_or(root.as_path())
        .join(file_name);
    if target != source_path {
        ensure_target(&target)?;
        fs::rename(&source_path, &target).map_err(|error| io_error(&source_path, error))?;
    }

    if let Some(updated_source) = updated_source {
        let metadata_path = if target.is_dir() {
            match ["folder.yml", "folder.yaml"]
                .iter()
                .map(|name| target.join(name))
                .find(|path| path.is_file())
            {
                Some(path) => path,
                None => {
                    if target != source_path {
                        let _ = fs::rename(&target, &source_path);
                    }
                    return Err(MutationError::InvalidPath {
                        path: target.display().to_string(),
                        reason: "folder metadata file not found".to_string(),
                    });
                }
            }
        } else {
            target.clone()
        };
        if let Err(error) = write_request_file(&metadata_path, updated_source) {
            if target != source_path {
                let _ = fs::rename(&target, &source_path);
            }
            return Err(error);
        }
    }
    Ok(MutationResult { path: target })
}

/// Move an item to the user's Trash on macOS. Other platforms use their safest
/// available local deletion fallback because the first release is macOS-only.
pub fn delete_item(root: &Path, item: &str) -> Result<(), MutationError> {
    let root = collection_root(root)?;
    let path = existing_item(&root, item)?;
    move_to_trash(&path)
}

/// Move an already-resolved user file to the system Trash.
pub fn move_file_to_trash(path: &Path) -> Result<(), MutationError> {
    move_to_trash(path)
}

pub fn resolve_item_path(root: &Path, item: &str) -> Result<PathBuf, MutationError> {
    let root = collection_root(root)?;
    existing_item(&root, item)
}

pub fn reload_collection(root: &Path) -> Result<super::Collection, super::LoadError> {
    load_collection(root)
}

fn collection_root(root: &Path) -> Result<PathBuf, MutationError> {
    let canonical = fs::canonicalize(root).map_err(|source| io_error(root, source))?;
    if !canonical.is_dir() {
        return Err(MutationError::InvalidRoot(canonical.display().to_string()));
    }
    if collection_root_file(&canonical).is_none() {
        return Err(MutationError::InvalidRoot(format!(
            "{} does not contain opencollection.yml or opencollection.yaml",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn existing_directory(root: &Path, relative: Option<&str>) -> Result<PathBuf, MutationError> {
    let path = existing_path(root, relative.unwrap_or(""))?;
    if !path.is_dir() {
        return Err(MutationError::NotFound {
            path: path.display().to_string(),
        });
    }
    Ok(path)
}

fn existing_item(root: &Path, item: &str) -> Result<PathBuf, MutationError> {
    let path = existing_path(root, item)?;
    if path == root {
        return Err(MutationError::NotFound {
            path: item.to_string(),
        });
    }
    Ok(path)
}

fn existing_path(root: &Path, value: &str) -> Result<PathBuf, MutationError> {
    let path = safe_path(root, value)?;
    if !path.exists() {
        return Err(MutationError::NotFound {
            path: value.to_string(),
        });
    }
    let canonical = fs::canonicalize(&path).map_err(|source| io_error(&path, source))?;
    if !canonical.starts_with(root) {
        return Err(MutationError::InvalidPath {
            path: value.to_string(),
            reason: "item is outside the collection root".to_string(),
        });
    }
    Ok(canonical)
}

fn safe_path(root: &Path, relative: &str) -> Result<PathBuf, MutationError> {
    if relative.is_empty() {
        return Ok(root.to_path_buf());
    }
    let candidate = Path::new(relative);
    if relative.contains('\\') || relative.split('/').any(str::is_empty) {
        return Err(MutationError::InvalidPath {
            path: relative.to_string(),
            reason: "empty path segments and backslashes are not allowed".to_string(),
        });
    }
    if candidate.is_absolute()
        || candidate.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(MutationError::InvalidPath {
            path: relative.to_string(),
            reason: "absolute paths and parent traversal are not allowed".to_string(),
        });
    }
    if candidate
        .components()
        .any(|component| matches!(component, Component::CurDir))
    {
        return Err(MutationError::InvalidPath {
            path: relative.to_string(),
            reason: "dot path components are not allowed".to_string(),
        });
    }
    let path = root.join(candidate);
    if path
        .components()
        .any(|component| matches!(component, Component::Normal(value) if value.to_string_lossy().chars().any(char::is_control)))
    {
        return Err(MutationError::InvalidPath {
            path: relative.to_string(),
            reason: "control characters are not allowed".to_string(),
        });
    }
    Ok(path)
}

fn ensure_target(path: &Path) -> Result<(), MutationError> {
    if path.exists() {
        Err(MutationError::AlreadyExists {
            path: path.display().to_string(),
        })
    } else {
        Ok(())
    }
}

fn request_file_name(name: &str) -> String {
    if name.ends_with(".yml") || name.ends_with(".yaml") {
        name.to_string()
    } else {
        format!("{name}.yml")
    }
}

fn request_file_name_with_extension(name: &str, source: &Path) -> String {
    if name.ends_with(".yml") || name.ends_with(".yaml") {
        name.to_string()
    } else {
        let extension = source
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("yml");
        format!("{name}.{extension}")
    }
}

fn validate_request_source(source: &str) -> Result<(), MutationError> {
    let value: serde_yaml_ng::Value = serde_yaml_ng::from_str(source)
        .map_err(|error| MutationError::InvalidYaml(error.to_string()))?;
    if !value.is_mapping() {
        return Err(MutationError::InvalidYaml(
            "request YAML must be a mapping".to_string(),
        ));
    }
    Ok(())
}

fn write_new_file(path: &Path, source: &str) -> Result<(), MutationError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temporary = parent.join(format!(
        ".{}.tmp-{}-{unique}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let result = (|| -> Result<(), std::io::Error> {
        fs::write(&temporary, source)?;
        let file = fs::File::open(&temporary)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if let Err(source) = result {
        let _ = fs::remove_file(&temporary);
        return Err(io_error(path, source));
    }
    Ok(())
}

fn write_request_file(path: &Path, source: &str) -> Result<(), MutationError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temporary = parent.join(format!(
        ".{}.tmp-{}-{unique}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let result = (|| -> Result<(), std::io::Error> {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(source.as_bytes())?;
        file.sync_all()?;
        if let Ok(metadata) = fs::metadata(path) {
            fs::set_permissions(&temporary, metadata.permissions())?;
        }
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if let Err(source) = result {
        let _ = fs::remove_file(&temporary);
        return Err(io_error(path, source));
    }
    Ok(())
}

fn copy_item(source: &Path, target: &Path) -> Result<(), MutationError> {
    if source.is_dir() {
        fs::create_dir(target).map_err(|error| io_error(target, error))?;
        for entry in fs::read_dir(source).map_err(|error| io_error(source, error))? {
            let entry = entry.map_err(|error| io_error(source, error))?;
            copy_item(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else {
        fs::copy(source, target).map_err(|error| io_error(target, error))?;
    }
    Ok(())
}

fn move_to_trash(path: &Path) -> Result<(), MutationError> {
    #[cfg(target_os = "macos")]
    {
        let home =
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or_else(|| MutationError::Trash {
                    path: path.to_path_buf(),
                    message: "HOME is not set".to_string(),
                })?;
        let trash = home.join(".Trash");
        fs::create_dir_all(&trash).map_err(|source| io_error(&trash, source))?;
        let file_name = path.file_name().ok_or_else(|| MutationError::Trash {
            path: path.to_path_buf(),
            message: "item has no file name".to_string(),
        })?;
        let mut target = trash.join(file_name);
        if target.exists() {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let name = file_name.to_string_lossy();
            target = trash.join(format!("{name} {}", unique));
        }
        fs::rename(path, &target).map_err(|source| MutationError::Trash {
            path: path.to_path_buf(),
            message: source.to_string(),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        if path.is_dir() {
            fs::remove_dir_all(path).map_err(|source| io_error(path, source))
        } else {
            fs::remove_file(path).map_err(|source| io_error(path, source))
        }
    }
}

fn io_error(path: &Path, source: std::io::Error) -> MutationError {
    MutationError::Io {
        path: path.to_path_buf(),
        source,
    }
}
