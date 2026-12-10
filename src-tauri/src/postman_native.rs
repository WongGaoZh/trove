use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

const COLLECTION_DEFINITION: &str = ".resources/definition.yaml";
const WORKSPACE_RESOURCES: &str = ".postman/resources.yaml";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanNativeFileView {
    pub relative_path: String,
    pub source: String,
}

#[derive(Serialize)]
pub struct PostmanNativeSourceView {
    pub files: Vec<PostmanNativeFileView>,
    pub environments: Vec<PostmanNativeFileView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostmanNativeCollectionView {
    pub path: String,
    pub name: String,
    #[serde(rename = "manifestBased")]
    pub manifest_based: bool,
}

#[derive(Clone, Copy)]
enum SourceKind {
    Collection,
    Environment,
}

/// List importable Postman Native Git v3 collections under the selected directory.
///
/// The selection may be a collection itself, the `collections` directory, the
/// `postman` directory, or a workspace root containing `postman/collections`.
pub fn list_postman_native_git_collections(
    selected_directory: impl AsRef<Path>,
) -> Result<Vec<PostmanNativeCollectionView>, String> {
    let selected_directory = selected_directory.as_ref();
    if !selected_directory.is_absolute() {
        return Err("selected collection path must be absolute".to_string());
    }

    let root = fs::canonicalize(selected_directory)
        .map_err(|_| "failed to resolve selected collection directory".to_string())?;
    if !root.is_dir() {
        return Err("selected Postman collection path is not a directory".to_string());
    }

    if is_collection_root(&root) {
        return Ok(vec![collection_view(&root, &root)?]);
    }

    if let Some(workspace_root) = find_workspace_root(&root) {
        let paths = manifest_collection_paths(&workspace_root)?;
        return paths
            .into_iter()
            .map(|path| {
                let mut view = collection_view(&path, &workspace_root)?;
                view.manifest_based = true;
                Ok(view)
            })
            .collect();
    }

    let candidates_root = collection_parent(&root);
    let canonical_candidates =
        canonicalize_within(&candidates_root, &root, "collections directory")?;
    if !canonical_candidates.is_dir() {
        return Ok(Vec::new());
    }

    let mut entries = fs::read_dir(&canonical_candidates)
        .map_err(|_| "failed to read Postman collections directory".to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "failed to enumerate Postman collections directory".to_string())?;
    entries.sort_by_key(|entry| entry.file_name());

    let mut collections = Vec::new();
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Postman collection path contains a non-UTF-8 name".to_string())?;
        if name.starts_with('.') {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(|_| "failed to inspect Postman collection entry".to_string())?;
        if !file_type.is_dir() {
            continue;
        }
        let path = entry.path();
        if !is_collection_root(&path) {
            continue;
        }
        collections.push(collection_view(&path, &root)?);
    }

    Ok(collections)
}

pub fn looks_like_postman_native_workspace(selected_directory: impl AsRef<Path>) -> bool {
    let Ok(root) = fs::canonicalize(selected_directory.as_ref()) else {
        return false;
    };
    let mut current = Some(root.as_path());
    while let Some(path) = current {
        if path.join("workspace.yml").is_file() || path.join("workspace.yaml").is_file() {
            return false;
        }
        if path.join(".postman").is_dir() {
            return true;
        }
        current = path.parent();
    }
    false
}

fn collection_parent(root: &Path) -> PathBuf {
    let postman_collections = root.join("postman").join("collections");
    if postman_collections.is_dir() {
        return postman_collections;
    }
    let collections = root.join("collections");
    if collections.is_dir() {
        return collections;
    }
    root.to_path_buf()
}

fn is_collection_root(directory: &Path) -> bool {
    let resources = directory.join(".resources");
    match fs::symlink_metadata(&resources) {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        _ => return false,
    }
    fs::symlink_metadata(resources.join("definition.yaml"))
        .is_ok_and(|metadata| metadata.file_type().is_file())
}

fn collection_view(
    directory: &Path,
    allowed_root: &Path,
) -> Result<PostmanNativeCollectionView, String> {
    let canonical = canonicalize_within(directory, allowed_root, "collection directory")?;
    let fallback_name = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Postman collection path contains a non-UTF-8 name".to_string())?;
    let name = collection_definition_name(&canonical).unwrap_or_else(|| fallback_name.to_string());
    let path = canonical
        .to_str()
        .ok_or_else(|| "Postman collection path contains a non-UTF-8 name".to_string())?;
    Ok(PostmanNativeCollectionView {
        path: path.to_string(),
        name,
        manifest_based: false,
    })
}

fn find_workspace_root(selected: &Path) -> Option<PathBuf> {
    let mut current = Some(selected);
    while let Some(path) = current {
        if path.join(WORKSPACE_RESOURCES).is_file() {
            return Some(path.to_path_buf());
        }
        current = path.parent();
    }
    None
}

fn manifest_collection_paths(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let manifest_path = workspace_root.join(WORKSPACE_RESOURCES);
    let source = fs::read_to_string(&manifest_path)
        .map_err(|_| "failed to read Postman workspace resources manifest".to_string())?;
    let value: Value = serde_yaml_ng::from_str(&source)
        .map_err(|_| "invalid Postman workspace resources manifest".to_string())?;
    let entries = value
        .pointer("/localResources/collections")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            "Postman workspace manifest has no localResources.collections".to_string()
        })?;
    let resources_root = workspace_root.join(".postman");
    let mut paths = Vec::new();
    for entry in entries {
        let relative = entry
            .as_str()
            .ok_or_else(|| "Postman workspace collection path must be a string".to_string())?;
        let path = canonicalize_within(
            &resources_root.join(relative),
            workspace_root,
            "workspace collection",
        )?;
        if !is_collection_root(&path) {
            return Err(format!(
                "Postman workspace member is not a Collection: {}",
                path.display()
            ));
        }
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn collection_definition_name(directory: &Path) -> Option<String> {
    let source = fs::read_to_string(directory.join(COLLECTION_DEFINITION)).ok()?;
    let value: Value = serde_yaml_ng::from_str(&source).ok()?;
    value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// Read supported Postman Native Git v3 YAML files without changing the source tree.
pub fn read_postman_native_git_source(
    selected_directory: impl AsRef<Path>,
) -> Result<PostmanNativeSourceView, String> {
    let selected_directory = selected_directory.as_ref();
    if !selected_directory.is_absolute() {
        return Err("selected collection path must be absolute".to_string());
    }

    let root = fs::canonicalize(selected_directory)
        .map_err(|_| "failed to resolve selected collection directory".to_string())?;
    if !root.is_dir() {
        return Err("selected Postman collection path is not a directory".to_string());
    }

    let definition = root.join(COLLECTION_DEFINITION);
    let resources_type = fs::symlink_metadata(root.join(".resources"))
        .map_err(|_| "selected directory is missing .resources/definition.yaml".to_string())?
        .file_type();
    if !resources_type.is_dir() {
        return Err("selected collection .resources path must be a directory".to_string());
    }
    let definition_type = fs::symlink_metadata(&definition)
        .map_err(|_| "selected directory is missing .resources/definition.yaml".to_string())?
        .file_type();
    if !definition_type.is_file() {
        return Err(
            "selected directory is missing a regular .resources/definition.yaml".to_string(),
        );
    }
    let canonical_definition = canonicalize_within(&definition, &root, "collection definition")?;
    if !canonical_definition.is_file() {
        return Err(
            "selected directory is missing a regular .resources/definition.yaml".to_string(),
        );
    }

    let files = collect_source_files(&root, &root, SourceKind::Collection)?;
    let environments = discover_environments(&root)?;

    Ok(PostmanNativeSourceView {
        files,
        environments,
    })
}

fn discover_environments(collection_root: &Path) -> Result<Vec<PostmanNativeFileView>, String> {
    let direct_parent = collection_root.parent();
    let mut candidate = direct_parent;
    let mut found_collections_workspace = false;
    while let Some(workspace_root) = candidate {
        let collections_path = workspace_root.join("collections");
        if collections_path.is_dir() && collection_root.starts_with(&collections_path) {
            found_collections_workspace = true;
            if let Some(environments) = collect_environments_at(workspace_root, collection_root)? {
                return Ok(environments);
            }
        }
        candidate = workspace_root.parent();
    }

    if !found_collections_workspace
        && let Some(workspace_root) = direct_parent
        && let Some(environments) = collect_environments_at(workspace_root, collection_root)?
    {
        return Ok(environments);
    }

    Ok(Vec::new())
}

fn collect_environments_at(
    workspace_root: &Path,
    collection_root: &Path,
) -> Result<Option<Vec<PostmanNativeFileView>>, String> {
    let environments_path = workspace_root.join("environments");
    if environments_path == collection_root {
        return Ok(None);
    }
    let metadata = match fs::symlink_metadata(&environments_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("failed to inspect workspace environments directory".to_string()),
    };
    if !metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
        return Ok(None);
    }

    let environments_root = canonicalize_within(
        &environments_path,
        workspace_root,
        "workspace environments directory",
    )?;
    if !environments_root.is_dir() {
        return Ok(None);
    }

    collect_source_files(&environments_root, workspace_root, SourceKind::Environment).map(Some)
}

fn collect_source_files(
    scan_root: &Path,
    allowed_root: &Path,
    kind: SourceKind,
) -> Result<Vec<PostmanNativeFileView>, String> {
    let canonical_root = canonicalize_within(scan_root, allowed_root, "source directory")?;
    if !canonical_root.is_dir() {
        return Err("Postman source path is not a directory".to_string());
    }

    let mut files = Vec::new();
    scan_directory(
        &canonical_root,
        &canonical_root,
        allowed_root,
        kind,
        0,
        &mut files,
    )?;
    files.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(files)
}

fn scan_directory(
    directory: &Path,
    relative_root: &Path,
    allowed_root: &Path,
    kind: SourceKind,
    depth: usize,
    files: &mut Vec<PostmanNativeFileView>,
) -> Result<(), String> {
    if depth > 64 {
        return Err("Postman source directory nesting exceeds the supported depth".to_string());
    }
    let canonical_directory = canonicalize_within(directory, allowed_root, "source directory")?;
    if !canonical_directory.is_dir() {
        return Err("Postman source path is not a directory".to_string());
    }

    let mut entries = fs::read_dir(&canonical_directory)
        .map_err(|_| "failed to read Postman source directory".to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "failed to enumerate Postman source directory".to_string())?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Postman source path contains a non-UTF-8 name".to_string())?;
        if name.starts_with('.')
            && (name != ".resources" || matches!(kind, SourceKind::Environment))
        {
            continue;
        }
        if name.eq_ignore_ascii_case("examples") {
            continue;
        }

        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|_| "failed to inspect Postman source entry".to_string())?;
        if file_type.is_symlink() {
            canonicalize_within(&path, allowed_root, "symbolic link")?;
            continue;
        }

        let relative = path
            .strip_prefix(relative_root)
            .map_err(|_| "Postman source path escapes its selected directory".to_string())?;
        let relative_path = validate_relative_path(relative)?;

        if file_type.is_dir() {
            let canonical_child = canonicalize_within(&path, allowed_root, "source directory")?;
            if !canonical_child.is_dir() {
                return Err("Postman source path is not a directory".to_string());
            }
            scan_directory(
                &canonical_child,
                relative_root,
                allowed_root,
                kind,
                depth + 1,
                files,
            )?;
        } else if file_type.is_file() && is_supported_source(&relative_path, kind) {
            let canonical_file = canonicalize_within(&path, allowed_root, "source file")?;
            if !canonical_file.is_file() {
                return Err("Postman source entry is not a regular file".to_string());
            }
            let source = fs::read_to_string(canonical_file)
                .map_err(|_| "failed to read Postman YAML source file".to_string())?;
            files.push(PostmanNativeFileView {
                relative_path,
                source,
            });
        }
    }

    Ok(())
}

fn is_supported_source(relative_path: &str, kind: SourceKind) -> bool {
    let lower = relative_path.to_ascii_lowercase();
    match kind {
        SourceKind::Collection => {
            let is_definition = lower == ".resources/definition.yaml"
                || lower.ends_with("/.resources/definition.yaml");
            let is_request = lower.ends_with(".request.yaml") || lower.ends_with(".request.yml");
            let is_resource_request = lower.split('/').any(|segment| segment == ".resources");
            is_definition || (is_request && !is_resource_request)
        }
        SourceKind::Environment => {
            lower.ends_with(".environment.yaml") || lower.ends_with(".environment.yml")
        }
    }
}

fn canonicalize_within(path: &Path, allowed_root: &Path, label: &str) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(path).map_err(|_| format!("failed to resolve {label}"))?;
    if canonical.strip_prefix(allowed_root).is_err() {
        return Err(format!("{label} resolves outside its allowed directory"));
    }
    Ok(canonical)
}

fn validate_relative_path(path: &Path) -> Result<String, String> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err("Postman source file has an invalid relative path".to_string());
    }

    let mut components = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => components.push(
                value
                    .to_str()
                    .ok_or_else(|| "Postman source path contains a non-UTF-8 name".to_string())?,
            ),
            _ => return Err("Postman source file has an invalid relative path".to_string()),
        }
    }
    if components.is_empty() {
        return Err("Postman source file has an invalid relative path".to_string());
    }
    Ok(components.join("/"))
}
