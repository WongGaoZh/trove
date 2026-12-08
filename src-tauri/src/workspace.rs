use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

const WORKSPACE_FILE_NAMES: [&str; 2] = ["workspace.yml", "workspace.yaml"];
const WORKSPACE_FILE: &str = "workspace.yml";
const OPENCOLLECTION_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceManifest {
    pub opencollection: String,
    pub info: WorkspaceInfo,
    #[serde(default)]
    pub collections: Vec<WorkspaceCollection>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceCollection {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMember {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceFailure {
    pub path: PathBuf,
    pub error: String,
}

#[derive(Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub name: String,
    pub members: Vec<WorkspaceMember>,
    pub failures: Vec<WorkspaceFailure>,
    manifest_path: PathBuf,
    manifest_hash: String,
}

#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("workspace path `{path}` is not a directory")]
    NotDirectory { path: PathBuf },
    #[error("failed to access workspace `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid workspace manifest `{path}`: {message}")]
    InvalidManifest { path: PathBuf, message: String },
    #[error("workspace collection `{path}` is already a member")]
    DuplicateCollection { path: PathBuf },
    #[error("invalid workspace name `{name}`: {reason}")]
    InvalidName { name: String, reason: String },
    #[error("workspace path `{path}` already exists")]
    AlreadyExists { path: PathBuf },
    #[error("workspace collection member `{path}` was not found")]
    MemberNotFound { path: PathBuf },
    #[error("workspace manifest changed on disk: {path}")]
    Conflict { path: PathBuf },
}

impl Workspace {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, WorkspaceError> {
        let requested = path.as_ref();
        let root = fs::canonicalize(requested).map_err(|source| WorkspaceError::Io {
            path: requested.to_path_buf(),
            source,
        })?;
        if !root.is_dir() {
            return Err(WorkspaceError::NotDirectory { path: root });
        }

        if let Some(manifest_path) = workspace_manifest_file(&root) {
            let (manifest, manifest_hash) = read_manifest(&manifest_path)?;
            return Ok(Self::from_manifest(
                root,
                manifest_path,
                manifest,
                manifest_hash,
            ));
        }

        let members = discover_legacy_members(&root)?;
        let manifest = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name: workspace_name(&root),
                kind: "workspace".to_string(),
            },
            collections: members
                .iter()
                .map(|member| WorkspaceCollection {
                    name: member.name.clone(),
                    path: serialize_member_path(&root, &member.path),
                })
                .collect(),
        };
        let manifest_path = root.join(WORKSPACE_FILE);
        let manifest_hash = write_manifest(&manifest_path, &manifest)?;
        Ok(Self::from_manifest(
            root,
            manifest_path,
            manifest,
            manifest_hash,
        ))
    }

    pub fn has_manifest(path: impl AsRef<Path>) -> bool {
        workspace_manifest_file(path.as_ref()).is_some()
    }

    pub fn create(
        parent: impl AsRef<Path>,
        folder_name: &str,
        name: &str,
    ) -> Result<Self, WorkspaceError> {
        let name = validate_workspace_name(name)?;
        crate::collection::validate_name(folder_name).map_err(|error| {
            WorkspaceError::InvalidName {
                name: folder_name.to_string(),
                reason: error.to_string(),
            }
        })?;
        let parent = fs::canonicalize(parent.as_ref()).map_err(|source| WorkspaceError::Io {
            path: parent.as_ref().to_path_buf(),
            source,
        })?;
        if !parent.is_dir() {
            return Err(WorkspaceError::NotDirectory { path: parent });
        }
        let root = parent.join(folder_name);
        if root.exists() {
            return Err(WorkspaceError::AlreadyExists { path: root });
        }
        fs::create_dir(&root).map_err(|source| WorkspaceError::Io {
            path: root.clone(),
            source,
        })?;
        if let Err(source) = fs::create_dir(root.join("collections")) {
            let _ = fs::remove_dir_all(&root);
            return Err(WorkspaceError::Io {
                path: root.join("collections"),
                source,
            });
        }
        let manifest = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name,
                kind: "workspace".to_string(),
            },
            collections: Vec::new(),
        };
        if let Err(error) = write_manifest(&root.join(WORKSPACE_FILE), &manifest) {
            let _ = fs::remove_dir_all(&root);
            return Err(error);
        }
        Self::open(root)
    }

    pub fn rename(&mut self, name: &str) -> Result<(), WorkspaceError> {
        let name = validate_workspace_name(name)?;
        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        manifest.info.name = name.clone();
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.name = name;
        self.manifest_hash = manifest_hash;
        Ok(())
    }

    pub fn register_member(
        &mut self,
        name: &str,
        path: impl AsRef<Path>,
    ) -> Result<(), WorkspaceError> {
        if name.trim().is_empty() {
            return Err(WorkspaceError::InvalidManifest {
                path: self.manifest_path.clone(),
                message: "collection name must not be empty".to_string(),
            });
        }
        let candidate = path.as_ref().to_path_buf();
        let resolved = resolve_collection_path(candidate.clone())?;
        if self.members.iter().any(|member| member.path == resolved) {
            return Err(WorkspaceError::DuplicateCollection { path: resolved });
        }

        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        manifest.collections.push(WorkspaceCollection {
            name: name.trim().to_string(),
            path: serialize_member_path(&self.root, &resolved),
        });
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.members.push(WorkspaceMember {
            name: name.trim().to_string(),
            path: resolved,
        });
        self.manifest_hash = manifest_hash;
        Ok(())
    }

    pub fn register_existing_member(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<(), WorkspaceError> {
        let resolved = resolve_collection_path(path.as_ref().to_path_buf())?;
        let name = collection_name(&resolved);
        self.register_member(&name, resolved)
    }

    pub fn remove_member(&mut self, path: impl AsRef<Path>) -> Result<(), WorkspaceError> {
        let resolved = resolve_collection_path(path.as_ref().to_path_buf())?;
        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        let Some(index) = manifest.collections.iter().position(|entry| {
            resolve_member_path(&self.root, &entry.path)
                .ok()
                .is_some_and(|candidate| candidate == resolved)
        }) else {
            return Err(WorkspaceError::MemberNotFound { path: resolved });
        };
        manifest.collections.remove(index);
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.members.retain(|member| member.path != resolved);
        self.failures.retain(|failure| failure.path != resolved);
        self.manifest_hash = manifest_hash;
        Ok(())
    }

    pub fn reorder_members(&mut self, ordered_paths: &[PathBuf]) -> Result<(), WorkspaceError> {
        if ordered_paths.len() != self.members.len() {
            return Err(WorkspaceError::InvalidManifest {
                path: self.manifest_path.clone(),
                message: "member reorder must include every loaded collection exactly once"
                    .to_string(),
            });
        }
        let mut ordered = Vec::with_capacity(ordered_paths.len());
        let mut seen = BTreeSet::new();
        for path in ordered_paths {
            let resolved = resolve_collection_path(path.clone())?;
            if !seen.insert(resolved.clone()) {
                return Err(WorkspaceError::InvalidManifest {
                    path: self.manifest_path.clone(),
                    message: "member reorder contains a duplicate collection".to_string(),
                });
            }
            let Some(member) = self.members.iter().find(|member| member.path == resolved) else {
                return Err(WorkspaceError::MemberNotFound { path: resolved });
            };
            ordered.push(member.clone());
        }

        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        let mut reordered = ordered
            .iter()
            .map(|member| WorkspaceCollection {
                name: member.name.clone(),
                path: serialize_member_path(&self.root, &member.path),
            })
            .collect::<Vec<_>>();
        for entry in manifest.collections.drain(..) {
            if resolve_member_path(&self.root, &entry.path).is_err() {
                reordered.push(entry);
            }
        }
        manifest.collections = reordered;
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.members = ordered;
        self.manifest_hash = manifest_hash;
        Ok(())
    }

    fn from_manifest(
        root: PathBuf,
        manifest_path: PathBuf,
        manifest: WorkspaceManifest,
        manifest_hash: String,
    ) -> Self {
        let mut members = Vec::new();
        let mut failures = Vec::new();
        let mut seen = BTreeSet::new();

        for entry in manifest.collections {
            let display_path = member_candidate_path(&root, &entry.path);
            let resolved = match resolve_member_path(&root, &entry.path) {
                Ok(path) => path,
                Err(error) => {
                    failures.push(WorkspaceFailure {
                        path: display_path,
                        error: error.to_string(),
                    });
                    continue;
                }
            };
            if !seen.insert(resolved.clone()) {
                failures.push(WorkspaceFailure {
                    path: resolved,
                    error: "workspace manifest contains a duplicate collection path".to_string(),
                });
                continue;
            }
            members.push(WorkspaceMember {
                name: entry.name,
                path: resolved,
            });
        }

        Self {
            root,
            name: manifest.info.name,
            members,
            failures,
            manifest_path,
            manifest_hash,
        }
    }
}

fn workspace_manifest_file(root: &Path) -> Option<PathBuf> {
    WORKSPACE_FILE_NAMES
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
}

fn read_manifest(path: &Path) -> Result<(WorkspaceManifest, String), WorkspaceError> {
    let source = fs::read_to_string(path).map_err(|source| WorkspaceError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let manifest: WorkspaceManifest =
        serde_yaml_ng::from_str(&source).map_err(|error| WorkspaceError::InvalidManifest {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    validate_manifest(&manifest).map_err(|message| WorkspaceError::InvalidManifest {
        path: path.to_path_buf(),
        message,
    })?;
    Ok((manifest, hash_bytes(source.as_bytes())))
}

fn validate_manifest(manifest: &WorkspaceManifest) -> Result<(), String> {
    if manifest.opencollection != OPENCOLLECTION_VERSION {
        return Err(format!(
            "expected opencollection version {OPENCOLLECTION_VERSION}, got `{}`",
            manifest.opencollection
        ));
    }
    if manifest.info.kind != "workspace" {
        return Err(format!(
            "expected info.type `workspace`, got `{}`",
            manifest.info.kind
        ));
    }
    if manifest.info.name.trim().is_empty() {
        return Err("info.name must not be empty".to_string());
    }
    for collection in &manifest.collections {
        if collection.name.trim().is_empty() {
            return Err("collection name must not be empty".to_string());
        }
        if collection.path.trim().is_empty() {
            return Err(format!("collection `{}` must have a path", collection.name));
        }
    }
    Ok(())
}

fn validate_workspace_name(name: &str) -> Result<String, WorkspaceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(WorkspaceError::InvalidName {
            name: name.to_string(),
            reason: "name must not be empty".to_string(),
        });
    }
    if name.chars().any(char::is_control) {
        return Err(WorkspaceError::InvalidName {
            name: name.to_string(),
            reason: "name must not contain control characters".to_string(),
        });
    }
    Ok(name.to_string())
}

fn discover_legacy_members(root: &Path) -> Result<Vec<WorkspaceMember>, WorkspaceError> {
    let candidate_roots = if crate::collection::collection_root_file(root).is_some() {
        vec![root.to_path_buf()]
    } else {
        let mut roots = Vec::new();
        let entries = fs::read_dir(root).map_err(|source| WorkspaceError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| WorkspaceError::Io {
                path: root.to_path_buf(),
                source,
            })?;
            let path = entry.path();
            let name = entry.file_name();
            if name.to_str().is_some_and(|name| name.starts_with('.'))
                || !entry
                    .file_type()
                    .map_err(|source| WorkspaceError::Io {
                        path: path.clone(),
                        source,
                    })?
                    .is_dir()
                || crate::collection::collection_root_file(&path).is_none()
            {
                continue;
            }
            roots.push(path);
        }
        roots.sort();
        roots
    };

    candidate_roots
        .into_iter()
        .map(|path| {
            let path = fs::canonicalize(&path).map_err(|source| WorkspaceError::Io {
                path: path.clone(),
                source,
            })?;
            Ok(WorkspaceMember {
                name: collection_name(&path),
                path,
            })
        })
        .collect()
}

fn collection_name(root: &Path) -> String {
    let fallback = || {
        root.file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Collection")
            .to_string()
    };
    let Some(root_file) = crate::collection::collection_root_file(root) else {
        return fallback();
    };
    let Ok(source) = fs::read_to_string(root_file) else {
        return fallback();
    };
    let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&source) else {
        return fallback();
    };
    value["info"]["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(fallback)
}

fn workspace_name(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("workspace")
        .to_string()
}

fn member_candidate_path(root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

fn resolve_member_path(root: &Path, path: &str) -> Result<PathBuf, WorkspaceError> {
    resolve_collection_path(member_candidate_path(root, path))
}

fn resolve_collection_path(candidate: PathBuf) -> Result<PathBuf, WorkspaceError> {
    let resolved = fs::canonicalize(&candidate).map_err(|source| WorkspaceError::Io {
        path: candidate.clone(),
        source,
    })?;
    if !resolved.is_dir() {
        return Err(WorkspaceError::NotDirectory { path: resolved });
    }
    if crate::collection::collection_root_file(&resolved).is_none() {
        return Err(WorkspaceError::InvalidManifest {
            path: candidate,
            message: "collection member has no opencollection root file".to_string(),
        });
    }
    crate::collection::load_collection(&resolved).map_err(|error| {
        WorkspaceError::InvalidManifest {
            path: candidate,
            message: format!("collection member is invalid: {error}"),
        }
    })?;
    Ok(resolved)
}

fn serialize_member_path(root: &Path, member: &Path) -> String {
    member
        .strip_prefix(root)
        .map(|relative| {
            if relative.as_os_str().is_empty() {
                ".".to_string()
            } else {
                relative.to_string_lossy().to_string()
            }
        })
        .unwrap_or_else(|_| member.display().to_string())
}

fn write_manifest(path: &Path, manifest: &WorkspaceManifest) -> Result<String, WorkspaceError> {
    let source =
        serde_yaml_ng::to_string(manifest).map_err(|error| WorkspaceError::InvalidManifest {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let sequence = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(WORKSPACE_FILE);
    let temporary = parent.join(format!(
        ".{file_name}.tmp-{}-{sequence}",
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|source| WorkspaceError::Io {
            path: temporary.clone(),
            source,
        })?;
    if let Err(source) = file.write_all(source.as_bytes()) {
        let _ = fs::remove_file(&temporary);
        return Err(WorkspaceError::Io {
            path: temporary,
            source,
        });
    }
    if let Err(source) = file.sync_all() {
        let _ = fs::remove_file(&temporary);
        return Err(WorkspaceError::Io {
            path: temporary,
            source,
        });
    }
    fs::rename(&temporary, path).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        WorkspaceError::Io {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(hash_bytes(source.as_bytes()))
}

fn write_manifest_if_unchanged(
    path: &Path,
    expected_hash: &str,
    manifest: &WorkspaceManifest,
) -> Result<String, WorkspaceError> {
    let current = fs::read(path).map_err(|source| WorkspaceError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if hash_bytes(&current) != expected_hash {
        return Err(WorkspaceError::Conflict {
            path: path.to_path_buf(),
        });
    }
    write_manifest(path, manifest)
}

fn hash_bytes(source: &[u8]) -> String {
    let digest = Sha256::digest(source);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const COLLECTION_SOURCE: &str =
        include_str!("../../fixtures/workspace/collection/opencollection.yml");

    fn write_collection(parent: &Path, directory: &str) -> PathBuf {
        let root = parent.join(directory);
        fs::create_dir_all(&root).expect("collection dir");
        fs::write(root.join("opencollection.yml"), COLLECTION_SOURCE).expect("collection root");
        root
    }

    #[test]
    fn opening_empty_legacy_directory_materializes_a_workspace() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert_eq!(workspace.name, "workspace");
        assert!(workspace.members.is_empty());
        let manifest = fs::read_to_string(root.join("workspace.yml"))
            .expect("workspace manifest should be created");
        let manifest: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&manifest).expect("manifest yaml");
        assert_eq!(manifest["info"]["type"].as_str(), Some("workspace"));
        assert_eq!(manifest["collections"].as_sequence().map(Vec::len), Some(0));
    }

    #[test]
    fn opening_legacy_directory_registers_existing_collections_without_moving_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("legacy");
        fs::create_dir(&root).expect("workspace dir");
        let alpha = write_collection(&root, "alpha");
        let beta = write_collection(&root, "beta");
        let marker = alpha.join("keep.request.yml");
        fs::write(&marker, "request marker").expect("marker");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert_eq!(workspace.members.len(), 2);
        assert!(
            workspace
                .members
                .iter()
                .all(|member| member.name == "Fixture Collection")
        );
        assert_eq!(workspace.members[0].path, fs::canonicalize(alpha).unwrap());
        assert_eq!(workspace.members[1].path, fs::canonicalize(beta).unwrap());
        let manifest: WorkspaceManifest = serde_yaml_ng::from_str(
            &fs::read_to_string(root.join("workspace.yml")).expect("manifest"),
        )
        .expect("manifest yaml");
        assert_eq!(
            manifest
                .collections
                .iter()
                .map(|collection| collection.path.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        assert!(marker.is_file());
    }

    #[test]
    fn opening_a_legacy_collection_directory_registers_the_root_as_a_member() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("single");
        fs::create_dir(&root).expect("collection dir");
        write_collection(directory.path(), "single");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert_eq!(workspace.members.len(), 1);
        assert_eq!(workspace.members[0].name, "Fixture Collection");
        assert_eq!(workspace.members[0].path, fs::canonicalize(&root).unwrap());
        let manifest: WorkspaceManifest = serde_yaml_ng::from_str(
            &fs::read_to_string(root.join(WORKSPACE_FILE)).expect("manifest"),
        )
        .expect("manifest yaml");
        assert_eq!(manifest.collections[0].path, ".");

        let collection = crate::collection::load_collection(&root).expect("load collection");
        let workspace_path = fs::canonicalize(root.join(WORKSPACE_FILE)).unwrap();
        assert!(!collection.items.iter().any(|item| match item {
            crate::collection::Item::Folder(_) => false,
            crate::collection::Item::Request(request) => request.path == workspace_path,
            crate::collection::Item::Unsupported(item) => item.path == workspace_path,
        }));
    }

    #[test]
    fn opening_manifest_resolves_external_members_and_keeps_missing_members_as_failures() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let internal = write_collection(&root, "collections/internal");
        let external_parent = directory.path().join("external-parent");
        fs::create_dir(&external_parent).expect("external parent");
        let external = write_collection(&external_parent, "external");
        let manifest = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name: "Configured Workspace".to_string(),
                kind: "workspace".to_string(),
            },
            collections: vec![
                WorkspaceCollection {
                    name: "Internal".to_string(),
                    path: "collections/internal".to_string(),
                },
                WorkspaceCollection {
                    name: "External".to_string(),
                    path: fs::canonicalize(&external).unwrap().display().to_string(),
                },
                WorkspaceCollection {
                    name: "Missing".to_string(),
                    path: "collections/missing".to_string(),
                },
            ],
        };
        fs::write(
            root.join(WORKSPACE_FILE),
            serde_yaml_ng::to_string(&manifest).expect("manifest source"),
        )
        .expect("write manifest");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert_eq!(workspace.name, "Configured Workspace");
        assert_eq!(workspace.members.len(), 2);
        assert_eq!(
            workspace.members[0].path,
            fs::canonicalize(internal).unwrap()
        );
        assert_eq!(
            workspace.members[1].path,
            fs::canonicalize(external).unwrap()
        );
        assert_eq!(workspace.failures.len(), 1);
        assert!(workspace.failures[0].path.ends_with("collections/missing"));
    }

    #[test]
    fn registering_a_member_persists_it_for_the_next_open() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let mut workspace = Workspace::open(&root).expect("open workspace");
        let collection = write_collection(&root, "collections/added");

        workspace
            .register_member("Added", &collection)
            .expect("register member");
        let reopened = Workspace::open(&workspace.root).expect("reopen workspace");

        assert_eq!(reopened.members.len(), 1);
        assert_eq!(reopened.members[0].name, "Added");
        assert_eq!(
            reopened.members[0].path,
            fs::canonicalize(collection).unwrap()
        );
    }

    #[test]
    fn creating_workspace_writes_an_empty_manifest_without_a_collection() {
        let directory = tempfile::tempdir().expect("tempdir");

        let workspace = Workspace::create(directory.path(), "new-workspace", "New Workspace")
            .expect("create workspace");

        assert_eq!(workspace.name, "New Workspace");
        assert!(workspace.members.is_empty());
        assert!(workspace.root.join("workspace.yml").is_file());
        assert!(workspace.root.join("collections").is_dir());
    }

    #[test]
    fn renaming_workspace_changes_only_manifest_metadata() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Before").expect("create");
        let root = workspace.root.clone();

        workspace.rename("After").expect("rename");
        let reopened = Workspace::open(&root).expect("reopen");

        assert_eq!(root, reopened.root);
        assert_eq!(reopened.name, "After");
        assert!(root.join("collections").is_dir());
    }

    #[test]
    fn adding_existing_external_collection_registers_it_without_copying() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let external_parent = directory.path().join("external-parent");
        fs::create_dir(&external_parent).expect("external parent");
        let external = write_collection(&external_parent, "external");
        let mut workspace = Workspace::open(&root).expect("open workspace");

        workspace
            .register_existing_member(&external)
            .expect("add external member");
        let reopened = Workspace::open(&root).expect("reopen workspace");

        assert_eq!(reopened.members.len(), 1);
        assert_eq!(
            reopened.members[0].path,
            fs::canonicalize(&external).unwrap()
        );
        assert!(external.join("opencollection.yml").is_file());
    }

    #[test]
    fn removing_member_updates_manifest_but_keeps_collection_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let collection = write_collection(&workspace.root, "collection");

        workspace
            .register_member("Collection", &collection)
            .expect("add");
        workspace.remove_member(&collection).expect("remove");
        let reopened = Workspace::open(&workspace.root).expect("reopen workspace");

        assert!(reopened.members.is_empty());
        assert!(collection.join("opencollection.yml").is_file());
    }

    #[test]
    fn reordering_members_persists_the_requested_order() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let first = write_collection(&root, "first");
        let second = write_collection(&root, "second");
        let mut workspace = Workspace::open(&root).expect("open workspace");
        let ordered = vec![second.clone(), first.clone()];

        workspace.reorder_members(&ordered).expect("reorder");
        let reopened = Workspace::open(&root).expect("reopen workspace");

        assert_eq!(reopened.members[0].path, fs::canonicalize(second).unwrap());
        assert_eq!(reopened.members[1].path, fs::canonicalize(first).unwrap());
    }

    #[test]
    fn member_mutation_rejects_an_external_manifest_change() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let collection = write_collection(&workspace.root, "collection");
        let changed = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name: "Changed Externally".to_string(),
                kind: "workspace".to_string(),
            },
            collections: Vec::new(),
        };
        fs::write(
            workspace.root.join(WORKSPACE_FILE),
            serde_yaml_ng::to_string(&changed).expect("manifest source"),
        )
        .expect("external edit");

        let error = workspace
            .register_member("Collection", &collection)
            .expect_err("external edit should conflict");

        assert!(matches!(error, WorkspaceError::Conflict { .. }));
        let reopened = Workspace::open(&workspace.root).expect("reopen");
        assert_eq!(reopened.name, "Changed Externally");
        assert!(reopened.members.is_empty());
    }

    #[test]
    fn adding_invalid_collection_does_not_create_a_manifest_member() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let invalid = workspace.root.join("invalid");
        fs::create_dir(&invalid).expect("invalid collection dir");
        fs::write(invalid.join("opencollection.yml"), "info: [").expect("invalid root");

        let error = workspace
            .register_existing_member(&invalid)
            .expect_err("invalid collection should fail");

        assert!(error.to_string().contains("invalid") || error.to_string().contains("failed"));
        let reopened = Workspace::open(&workspace.root).expect("reopen");
        assert!(reopened.members.is_empty());
    }

    #[test]
    fn invalid_manifest_is_not_replaced_by_legacy_discovery() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        write_collection(&root, "legacy");
        let invalid_manifest = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name: "Broken".to_string(),
                kind: "collection".to_string(),
            },
            collections: Vec::new(),
        };
        fs::write(
            root.join(WORKSPACE_FILE),
            serde_yaml_ng::to_string(&invalid_manifest).expect("manifest source"),
        )
        .expect("invalid manifest");

        let error = Workspace::open(&root).expect_err("invalid manifest should fail");

        assert!(error.to_string().contains("info.type"));
        let source = fs::read_to_string(root.join(WORKSPACE_FILE)).expect("manifest");
        assert!(source.contains("type: collection"));
        assert!(!source.contains("Fixture Collection"));
    }
}
