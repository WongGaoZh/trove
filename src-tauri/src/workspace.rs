use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

use crate::collection::{Environment, Variable};

const WORKSPACE_FILE_NAMES: [&str; 2] = ["workspace.yml", "workspace.yaml"];
const WORKSPACE_FILE: &str = "workspace.yml";
const ENVIRONMENTS_DIR: &str = "environments";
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
    pub environments: Vec<Environment>,
    pub environment_conflicts: Vec<String>,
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
            let mut workspace = Self::from_manifest(root, manifest_path, manifest, manifest_hash);
            workspace.load_or_migrate_environments()?;
            return Ok(workspace);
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
        let mut workspace = Self::from_manifest(root, manifest_path, manifest, manifest_hash);
        workspace.load_or_migrate_environments()?;
        Ok(workspace)
    }

    /// MCP discovery must never initialize a directory or migrate environments.
    pub fn open_existing(root: PathBuf) -> Result<Self, WorkspaceError> {
        let manifest_path =
            workspace_manifest_file(&root).ok_or_else(|| WorkspaceError::InvalidManifest {
                path: root.clone(),
                message: "workspace manifest missing".into(),
            })?;
        let (manifest, hash) = read_manifest(&manifest_path)?;
        let mut workspace = Self::from_manifest(root, manifest_path, manifest, hash);
        workspace.reload_environments()?;
        Ok(workspace)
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
        self.register_members(vec![(name.to_string(), path.as_ref().to_path_buf())])
    }

    pub fn register_members(
        &mut self,
        entries: Vec<(String, PathBuf)>,
    ) -> Result<(), WorkspaceError> {
        let mut additions = Vec::with_capacity(entries.len());
        let mut seen = BTreeSet::new();
        for (name, path) in entries {
            if name.trim().is_empty() {
                return Err(WorkspaceError::InvalidManifest {
                    path: self.manifest_path.clone(),
                    message: "collection name must not be empty".to_string(),
                });
            }
            let resolved = resolve_collection_path(path)?;
            if self.members.iter().any(|member| member.path == resolved)
                || !seen.insert(resolved.clone())
            {
                return Err(WorkspaceError::DuplicateCollection { path: resolved });
            }
            additions.push(WorkspaceMember {
                name: name.trim().to_string(),
                path: resolved,
            });
        }
        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        manifest
            .collections
            .extend(additions.iter().map(|member| WorkspaceCollection {
                name: member.name.clone(),
                path: serialize_member_path(&self.root, &member.path),
            }));
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.members.extend(additions);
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
        let path = path.as_ref();
        let resolved = canonicalize_local_path(path).unwrap_or_else(|| path.to_path_buf());
        let (mut manifest, _current_hash) = read_manifest(&self.manifest_path)?;
        let Some(index) = manifest.collections.iter().position(|entry| {
            let candidate = member_candidate_path(&self.root, &entry.path);
            candidate == path
                || canonicalize_local_path(&candidate)
                    .is_some_and(|candidate| candidate == resolved)
        }) else {
            return Err(WorkspaceError::MemberNotFound { path: resolved });
        };
        let removed = manifest.collections.remove(index);
        let removed_path = member_candidate_path(&self.root, &removed.path);
        let manifest_hash =
            write_manifest_if_unchanged(&self.manifest_path, &self.manifest_hash, &manifest)?;
        self.members.retain(|member| member.path != resolved);
        self.failures.retain(|failure| {
            failure.path != resolved && failure.path != path && failure.path != removed_path
        });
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

    pub fn create_environment(&mut self, name: &str, source: &str) -> Result<(), WorkspaceError> {
        validate_new_environment_name(name)?;
        if self
            .environments
            .iter()
            .any(|environment| environment.name == name)
        {
            return Err(WorkspaceError::InvalidManifest {
                path: self.root.join(ENVIRONMENTS_DIR),
                message: format!("environment `{name}` already exists"),
            });
        }
        let path = write_environment_source(&self.root, name, source, None)?;
        self.reload_environments()?;
        if !self
            .environments
            .iter()
            .any(|environment| environment.path == path)
        {
            return Err(WorkspaceError::InvalidManifest {
                path,
                message: "created environment could not be reloaded".to_string(),
            });
        }
        Ok(())
    }

    pub fn save_environment_source(
        &mut self,
        name: &str,
        source: &str,
        expected_hash: Option<&str>,
    ) -> Result<String, WorkspaceError> {
        let environment = self
            .environments
            .iter()
            .find(|environment| environment.name == name)
            .cloned()
            .ok_or_else(|| WorkspaceError::InvalidManifest {
                path: self.root.join(ENVIRONMENTS_DIR),
                message: format!("environment `{name}` was not found"),
            })?;
        if environment.source.is_empty() {
            return Err(WorkspaceError::InvalidManifest {
                path: environment.path,
                message: "inline environments cannot be edited from the app".to_string(),
            });
        }
        if let Some(expected_hash) = expected_hash {
            let current = fs::read(&environment.path).map_err(|source| WorkspaceError::Io {
                path: environment.path.clone(),
                source,
            })?;
            if hash_bytes(&current) != expected_hash {
                return Err(WorkspaceError::Conflict {
                    path: environment.path,
                });
            }
        }
        let parsed = parse_workspace_environment(&environment.path, source)?;
        if parsed.name != name {
            return Err(WorkspaceError::InvalidManifest {
                path: environment.path,
                message: format!("environment source name does not match `{name}`"),
            });
        }
        let hash = write_text_file(&environment.path, source)?;
        self.reload_environments()?;
        Ok(hash)
    }

    pub fn rename_environment(
        &mut self,
        name: &str,
        new_name: &str,
        source: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), WorkspaceError> {
        validate_new_environment_name(new_name)?;
        let environment = self
            .environments
            .iter()
            .find(|environment| environment.name == name)
            .cloned()
            .ok_or_else(|| WorkspaceError::InvalidManifest {
                path: self.root.join(ENVIRONMENTS_DIR),
                message: format!("environment `{name}` was not found"),
            })?;
        if environment.source.is_empty() {
            return Err(WorkspaceError::InvalidManifest {
                path: environment.path,
                message: "inline environments cannot be renamed from the app".to_string(),
            });
        }
        if self
            .environments
            .iter()
            .any(|candidate| candidate.name == new_name)
        {
            return Err(WorkspaceError::InvalidManifest {
                path: self.root.join(ENVIRONMENTS_DIR),
                message: format!("environment `{new_name}` already exists"),
            });
        }
        let source = source.unwrap_or(&environment.source);
        let renamed_source = source_with_environment_name(source, new_name)?;
        if let Some(expected_hash) = expected_hash {
            let current = fs::read(&environment.path).map_err(|source| WorkspaceError::Io {
                path: environment.path.clone(),
                source,
            })?;
            if hash_bytes(&current) != expected_hash {
                return Err(WorkspaceError::Conflict {
                    path: environment.path,
                });
            }
        }
        let new_path = write_environment_source(
            &self.root,
            new_name,
            &renamed_source,
            Some(&environment.path),
        )?;
        if new_path != environment.path {
            fs::remove_file(&environment.path).map_err(|source| WorkspaceError::Io {
                path: environment.path,
                source,
            })?;
        }
        self.reload_environments()?;
        Ok(())
    }

    pub fn delete_environment(&mut self, name: &str) -> Result<(), WorkspaceError> {
        let environment = self
            .environments
            .iter()
            .find(|environment| environment.name == name)
            .cloned()
            .ok_or_else(|| WorkspaceError::InvalidManifest {
                path: self.root.join(ENVIRONMENTS_DIR),
                message: format!("environment `{name}` was not found"),
            })?;
        if environment.source.is_empty() {
            return Err(WorkspaceError::InvalidManifest {
                path: environment.path,
                message: "inline environments cannot be deleted from the app".to_string(),
            });
        }
        crate::collection::move_file_to_trash(&environment.path).map_err(|error| {
            WorkspaceError::InvalidManifest {
                path: environment.path,
                message: error.to_string(),
            }
        })?;
        self.reload_environments()?;
        Ok(())
    }

    fn load_or_migrate_environments(&mut self) -> Result<(), WorkspaceError> {
        if self.root.join(ENVIRONMENTS_DIR).is_dir() {
            self.reload_environments()
        } else {
            self.migrate_environments()
        }
    }

    fn migrate_environments(&mut self) -> Result<(), WorkspaceError> {
        let environment_root = self.root.join(ENVIRONMENTS_DIR);
        fs::create_dir_all(&environment_root).map_err(|source| WorkspaceError::Io {
            path: environment_root.clone(),
            source,
        })?;
        let existing = load_environment_files(&self.root)?;
        self.environments = existing;
        self.environment_conflicts.clear();

        for member in self.members.clone() {
            let collection = match crate::collection::load_collection(&member.path) {
                Ok(collection) => collection,
                Err(error) => {
                    self.environment_conflicts.push(format!(
                        "无法迁移 Collection {} 的环境：{error}",
                        member.name
                    ));
                    continue;
                }
            };
            for environment in collection.environments {
                if environment.path.starts_with(&environment_root) {
                    continue;
                }
                let source = if environment.source.is_empty() {
                    environment_source(&environment)?
                } else {
                    environment.source.clone()
                };
                if self.environments.iter().any(|candidate| {
                    candidate.name == environment.name
                        && environment_sources_equal(&candidate.source, &source)
                }) {
                    continue;
                }
                if self
                    .environments
                    .iter()
                    .any(|candidate| candidate.name == environment.name)
                {
                    let conflict_suffix = format!(" - {}", environment.name);
                    if self.environments.iter().any(|candidate| {
                        (candidate.name == environment.name
                            || candidate.name.ends_with(&conflict_suffix))
                            && environment_sources_equal(&candidate.source, &source)
                    }) {
                        continue;
                    }
                    let preferred_name = format!("{} - {}", member.name, environment.name);
                    let preferred_source = source_with_environment_name(&source, &preferred_name)?;
                    if self.environments.iter().any(|candidate| {
                        candidate.name == preferred_name
                            && environment_sources_equal(&candidate.source, &preferred_source)
                    }) {
                        continue;
                    }
                    let conflict_name =
                        unique_environment_name(&preferred_name, &self.environments);
                    let conflict_source = if conflict_name == preferred_name {
                        preferred_source
                    } else {
                        source_with_environment_name(&source, &conflict_name)?
                    };
                    write_environment_source(&self.root, &conflict_name, &conflict_source, None)?;
                    self.environment_conflicts.push(format!(
                        "环境 `{}` 内容冲突，已保留为 `{conflict_name}`（来源：{}）",
                        environment.name, member.name
                    ));
                } else {
                    write_environment_source(&self.root, &environment.name, &source, None)?;
                }
                self.environments = load_environment_files(&self.root)?;
            }
        }
        self.environments
            .sort_by(|left, right| left.name.cmp(&right.name));
        Ok(())
    }

    fn reload_environments(&mut self) -> Result<(), WorkspaceError> {
        self.environments = load_environment_files(&self.root)?;
        self.environments
            .sort_by(|left, right| left.name.cmp(&right.name));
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
            environments: Vec::new(),
            environment_conflicts: Vec::new(),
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
    let native_path = Path::new(path);
    if native_path.is_absolute() || is_foreign_member_path(path) {
        native_path.to_path_buf()
    } else {
        // Older Windows manifests may contain backslashes in relative paths.
        root.join(path.replace('\\', "/"))
    }
}

fn is_foreign_member_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let native_path = Path::new(path);
    (has_drive && !native_path.is_absolute())
        || (!cfg!(windows) && (has_drive || path.starts_with('\\')))
        || (cfg!(windows)
            && (path.starts_with('/') || path.starts_with('\\'))
            && !native_path.is_absolute())
}

fn canonicalize_local_path(path: &Path) -> Option<PathBuf> {
    if is_foreign_member_path(&path.to_string_lossy()) {
        None
    } else {
        fs::canonicalize(path).ok()
    }
}

fn resolve_member_path(root: &Path, path: &str) -> Result<PathBuf, WorkspaceError> {
    if is_foreign_member_path(path) {
        return Err(WorkspaceError::InvalidManifest {
            path: PathBuf::from(path),
            message: "collection member uses a path from another platform or a drive-relative path"
                .to_string(),
        });
    }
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
                relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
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

fn validate_environment_name(name: &str) -> Result<(), WorkspaceError> {
    if name.trim().is_empty() {
        return Err(WorkspaceError::InvalidName {
            name: name.to_string(),
            reason: "environment name must not be empty".to_string(),
        });
    }
    if name.chars().any(char::is_control) {
        return Err(WorkspaceError::InvalidName {
            name: name.to_string(),
            reason: "environment name must not contain control characters".to_string(),
        });
    }
    Ok(())
}

fn environment_file_base(name: &str) -> String {
    let base = name
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_' | '.' | ' ') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    if base.is_empty() {
        "environment".to_string()
    } else {
        base
    }
}

fn validate_new_environment_name(name: &str) -> Result<(), WorkspaceError> {
    validate_environment_name(name)?;
    let file_name = format!("{}.yml", environment_file_base(name));
    crate::collection::validate_name(&file_name).map_err(|error| WorkspaceError::InvalidName {
        name: name.to_string(),
        reason: error.to_string(),
    })
}

fn load_environment_files(root: &Path) -> Result<Vec<Environment>, WorkspaceError> {
    let directory = root.join(ENVIRONMENTS_DIR);
    if !directory.is_dir() {
        return Ok(Vec::new());
    }
    let mut paths = fs::read_dir(&directory)
        .map_err(|source| WorkspaceError::Io {
            path: directory.clone(),
            source,
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        extension.eq_ignore_ascii_case("yml")
                            || extension.eq_ignore_ascii_case("yaml")
                    })
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let source = fs::read_to_string(&path).map_err(|source| WorkspaceError::Io {
                path: path.clone(),
                source,
            })?;
            parse_workspace_environment(&path, &source)
        })
        .collect()
}

fn parse_workspace_environment(path: &Path, source: &str) -> Result<Environment, WorkspaceError> {
    let value: Value =
        serde_yaml_ng::from_str(source).map_err(|error| WorkspaceError::InvalidManifest {
            path: path.to_path_buf(),
            message: format!("invalid environment YAML: {error}"),
        })?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| WorkspaceError::InvalidManifest {
            path: path.to_path_buf(),
            message: "environment name must not be empty".to_string(),
        })?;
    let variables = value
        .get("variables")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variable| {
            Some(Variable {
                name: variable.get("name")?.as_str()?.to_string(),
                value: variable.get("value").cloned(),
                value_type: variable
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                disabled: variable
                    .get("disabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                secret: variable
                    .get("secret")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect();
    Ok(Environment {
        name: name.to_string(),
        path: path.to_path_buf(),
        variables,
        source: source.to_string(),
        source_hash: hash_bytes(source.as_bytes()),
    })
}

fn environment_source(environment: &Environment) -> Result<String, WorkspaceError> {
    let variables = environment
        .variables
        .iter()
        .map(|variable| {
            json!({
                "name": variable.name,
                "value": if variable.secret {
                    Value::Null
                } else {
                    variable.value.clone().unwrap_or(Value::Null)
                },
                "type": variable.value_type,
                "disabled": variable.disabled,
                "secret": variable.secret,
            })
        })
        .collect::<Vec<_>>();
    serde_yaml_ng::to_string(&json!({
        "name": environment.name,
        "variables": variables,
    }))
    .map_err(|error| WorkspaceError::InvalidManifest {
        path: environment.path.clone(),
        message: error.to_string(),
    })
}

pub fn redacted_environment_source(environment: &Environment) -> String {
    if environment.source.is_empty() {
        return String::new();
    }
    let Ok(mut value) = serde_yaml_ng::from_str::<Value>(&environment.source) else {
        return String::new();
    };
    let Some(variables) = value.get_mut("variables").and_then(Value::as_array_mut) else {
        return environment.source.clone();
    };
    for variable in variables {
        if variable
            .get("secret")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && let Some(object) = variable.as_object_mut()
        {
            object.insert("value".to_string(), Value::Null);
        }
    }
    serde_yaml_ng::to_string(&value).unwrap_or_default()
}

fn source_with_environment_name(source: &str, name: &str) -> Result<String, WorkspaceError> {
    let mut value: Value =
        serde_yaml_ng::from_str(source).map_err(|error| WorkspaceError::InvalidManifest {
            path: PathBuf::from("environment"),
            message: format!("invalid environment YAML: {error}"),
        })?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| WorkspaceError::InvalidManifest {
            path: PathBuf::from("environment"),
            message: "environment must be a YAML mapping".to_string(),
        })?;
    object.insert("name".to_string(), Value::String(name.to_string()));
    serde_yaml_ng::to_string(&value).map_err(|error| WorkspaceError::InvalidManifest {
        path: PathBuf::from("environment"),
        message: error.to_string(),
    })
}

fn environment_sources_equal(left: &str, right: &str) -> bool {
    match (
        serde_yaml_ng::from_str::<Value>(left),
        serde_yaml_ng::from_str::<Value>(right),
    ) {
        (Ok(mut left), Ok(mut right)) => {
            if let Some(object) = left.as_object_mut() {
                object.remove("name");
            }
            if let Some(object) = right.as_object_mut() {
                object.remove("name");
            }
            left == right
        }
        _ => left == right,
    }
}

fn write_environment_source(
    root: &Path,
    name: &str,
    source: &str,
    existing_path: Option<&Path>,
) -> Result<PathBuf, WorkspaceError> {
    validate_environment_name(name)?;
    let path_for_validation = existing_path
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("environment"));
    let parsed = parse_workspace_environment(&path_for_validation, source)?;
    if parsed.name != name {
        return Err(WorkspaceError::InvalidManifest {
            path: path_for_validation,
            message: format!("environment source name does not match `{name}`"),
        });
    }
    let directory = root.join(ENVIRONMENTS_DIR);
    fs::create_dir_all(&directory).map_err(|source| WorkspaceError::Io {
        path: directory.clone(),
        source,
    })?;
    let base = environment_file_base(name);
    let base = if crate::collection::validate_name(&format!("{base}.yml")).is_err() {
        // Existing environments can have names that are invalid on Windows.
        format!("_{base}")
    } else {
        base
    };
    let path = if let Some(existing_path) = existing_path {
        existing_path.to_path_buf()
    } else {
        let mut candidate = directory.join(format!("{base}.yml"));
        let mut counter = 2;
        while candidate.exists() {
            candidate = directory.join(format!("{base} {counter}.yml"));
            counter += 1;
        }
        candidate
    };
    write_text_file(&path, source)?;
    Ok(path)
}

fn unique_environment_name(name: &str, environments: &[Environment]) -> String {
    if !environments
        .iter()
        .any(|environment| environment.name == name)
    {
        return name.to_string();
    }
    let mut counter = 2;
    loop {
        let candidate = format!("{name} ({counter})");
        if !environments
            .iter()
            .any(|environment| environment.name == candidate)
        {
            return candidate;
        }
        counter += 1;
    }
}

fn write_text_file(path: &Path, source: &str) -> Result<String, WorkspaceError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let sequence = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("environment.yml");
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const COLLECTION_SOURCE: &str =
        include_str!("../../fixtures/workspace/collection/opencollection.yml");
    const DEV_ENVIRONMENT_SOURCE: &str =
        include_str!("../../fixtures/workspace/environments/dev.yml");
    const LATE_ENVIRONMENT_SOURCE: &str =
        include_str!("../../fixtures/workspace/environments/late.yml");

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
        assert!(
            workspace.failures[0]
                .path
                .ends_with(Path::new("collections").join("missing"))
        );
    }

    #[test]
    fn foreign_absolute_member_is_reported_without_rewriting_the_manifest() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let internal = write_collection(&workspace.root, "collections/内部");
        workspace
            .register_member("Internal", &internal)
            .expect("register");
        let manifest_path = workspace.root.join(WORKSPACE_FILE);
        let source = fs::read_to_string(&manifest_path).expect("manifest");
        let mut manifest: WorkspaceManifest = serde_yaml_ng::from_str(&source).expect("yaml");
        let foreign_path = if cfg!(windows) {
            "/Users/example/外部"
        } else {
            r"C:\Users\example\外部"
        };
        manifest.collections.push(WorkspaceCollection {
            name: "Foreign".into(),
            path: foreign_path.into(),
        });
        let source = format!(
            "# keep this comment\n{}",
            serde_yaml_ng::to_string(&manifest).unwrap()
        );
        fs::write(&manifest_path, &source).expect("write");

        let mut reopened = Workspace::open(&workspace.root).expect("reopen");
        assert_eq!(reopened.members.len(), 1);
        assert_eq!(reopened.failures.len(), 1);
        assert_eq!(reopened.failures[0].path, PathBuf::from(foreign_path));
        assert!(reopened.failures[0].error.contains("another platform"));
        assert_eq!(fs::read_to_string(manifest_path).unwrap(), source);
        let failed_path = reopened.failures[0].path.clone();
        reopened
            .remove_member(failed_path)
            .expect("remove foreign reference");
        assert!(
            Workspace::open(&workspace.root)
                .expect("reopen")
                .failures
                .is_empty()
        );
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
    fn internal_members_use_portable_paths_and_accept_windows_separators() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "中文 workspace", "Workspace").expect("create");
        let collection = write_collection(&workspace.root, "collections/接口 集合");
        workspace
            .register_member("Collection", &collection)
            .expect("register");
        let manifest_path = workspace.root.join(WORKSPACE_FILE);
        let source = fs::read_to_string(&manifest_path).expect("manifest");
        let mut manifest: WorkspaceManifest = serde_yaml_ng::from_str(&source).expect("yaml");
        assert_eq!(manifest.collections[0].path, "collections/接口 集合");

        manifest.collections[0].path = "collections\\接口 集合".to_string();
        let windows_source = serde_yaml_ng::to_string(&manifest).expect("yaml");
        fs::write(&manifest_path, &windows_source).expect("write Windows manifest");
        let reopened = Workspace::open(&workspace.root).expect("reopen");
        assert!(reopened.failures.is_empty());
        assert_eq!(
            reopened.members[0].path,
            fs::canonicalize(collection).unwrap()
        );
        assert_eq!(fs::read_to_string(manifest_path).unwrap(), windows_source);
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
        assert!(workspace.root.join(ENVIRONMENTS_DIR).is_dir());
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
    fn removing_a_missing_external_member_preserves_other_members() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let internal = write_collection(&workspace.root, "collections/内部");
        workspace
            .register_member("Internal", &internal)
            .expect("register");
        let missing = directory.path().join("missing external");
        let manifest_path = workspace.root.join(WORKSPACE_FILE);
        let source = fs::read_to_string(&manifest_path).expect("manifest");
        let mut manifest: WorkspaceManifest = serde_yaml_ng::from_str(&source).expect("yaml");
        manifest.collections.push(WorkspaceCollection {
            name: "Missing".into(),
            path: missing.display().to_string(),
        });
        fs::write(&manifest_path, serde_yaml_ng::to_string(&manifest).unwrap()).expect("write");

        let mut reopened = Workspace::open(&workspace.root).expect("reopen");
        assert_eq!(reopened.failures.len(), 1);
        let failed_path = reopened.failures[0].path.clone();
        reopened
            .remove_member(&failed_path)
            .expect("remove missing reference");

        let reopened = Workspace::open(&workspace.root).expect("reopen after removal");
        assert_eq!(reopened.members.len(), 1);
        assert_eq!(
            reopened.members[0].path,
            fs::canonicalize(internal).unwrap()
        );
        assert!(reopened.failures.is_empty());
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
    fn reopening_reflects_external_manifest_and_environment_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Before").expect("create");
        let first = write_collection(&workspace.root, "collections/first");
        let second = write_collection(&workspace.root, "collections/second");
        workspace
            .register_member("First", &first)
            .expect("register first");
        workspace
            .register_member("Second", &second)
            .expect("register second");
        let environments = workspace.root.join(ENVIRONMENTS_DIR);
        fs::write(environments.join("dev.yml"), DEV_ENVIRONMENT_SOURCE).expect("dev env");
        fs::write(
            environments.join("stale.yml"),
            "name: stale\nvariables: []\n",
        )
        .expect("stale env");
        Workspace::open(&workspace.root).expect("initial open");

        let changed_manifest = WorkspaceManifest {
            opencollection: OPENCOLLECTION_VERSION.to_string(),
            info: WorkspaceInfo {
                name: "Renamed Externally".to_string(),
                kind: "workspace".to_string(),
            },
            collections: vec![WorkspaceCollection {
                name: "Second Renamed".to_string(),
                path: "collections/second".to_string(),
            }],
        };
        fs::write(
            workspace.root.join(WORKSPACE_FILE),
            serde_yaml_ng::to_string(&changed_manifest).expect("manifest source"),
        )
        .expect("external manifest edit");
        let changed_environment =
            "name: dev\nvariables:\n  - name: base-url\n    value: http://changed.test\n";
        fs::write(environments.join("dev.yml"), changed_environment).expect("modify dev");
        fs::remove_file(environments.join("stale.yml")).expect("delete stale");
        fs::write(environments.join("qa.yaml"), "name: qa\nvariables: []\n").expect("add qa");

        let reopened = Workspace::open(&workspace.root).expect("reopen after external edit");

        assert_eq!(reopened.name, "Renamed Externally");
        assert_eq!(reopened.members.len(), 1);
        assert_eq!(reopened.members[0].name, "Second Renamed");
        assert_eq!(reopened.members[0].path, fs::canonicalize(second).unwrap());
        assert_eq!(
            reopened
                .environments
                .iter()
                .map(|environment| environment.name.as_str())
                .collect::<Vec<_>>(),
            vec!["dev", "qa"]
        );
        assert_eq!(reopened.environments[0].source, changed_environment);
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
    fn legacy_collection_environment_is_migrated_to_workspace_scope() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let collection = write_collection(&root, "collection");
        let environments = collection.join(ENVIRONMENTS_DIR);
        fs::create_dir(&environments).expect("environment dir");
        let source = serde_yaml_ng::to_string(&json!({
            "name": "dev",
            "variables": [{ "name": "base-url", "value": "http://dev" }]
        }))
        .expect("environment source");
        fs::write(environments.join("dev.yml"), &source).expect("environment");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert_eq!(workspace.environments.len(), 1);
        assert_eq!(workspace.environments[0].name, "dev");
        assert!(root.join(ENVIRONMENTS_DIR).join("dev.yml").is_file());
        assert!(environments.join("dev.yml").is_file());
    }

    #[test]
    fn deleted_workspace_environment_is_not_recreated_from_collection_on_reopen() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let collection = write_collection(&root, "collection");
        let collection_environments = collection.join(ENVIRONMENTS_DIR);
        fs::create_dir(&collection_environments).expect("collection environment dir");
        fs::write(
            collection_environments.join("dev.yml"),
            DEV_ENVIRONMENT_SOURCE,
        )
        .expect("collection environment");

        let workspace = Workspace::open(&root).expect("open workspace");
        let workspace_environment = root.join(ENVIRONMENTS_DIR).join("dev.yml");
        assert!(workspace_environment.is_file());
        fs::remove_file(&workspace_environment).expect("delete workspace environment");

        let reopened = Workspace::open(&workspace.root).expect("reopen workspace");

        assert!(reopened.environments.is_empty());
        assert!(reopened.environment_conflicts.is_empty());
        assert!(collection_environments.join("dev.yml").is_file());
    }

    #[test]
    fn existing_empty_workspace_environment_directory_suppresses_legacy_migration() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let collection = write_collection(&root, "collection");
        let collection_environments = collection.join(ENVIRONMENTS_DIR);
        fs::create_dir(&collection_environments).expect("collection environment dir");
        fs::write(
            collection_environments.join("dev.yml"),
            DEV_ENVIRONMENT_SOURCE,
        )
        .expect("collection environment");
        fs::create_dir(root.join(ENVIRONMENTS_DIR)).expect("workspace environment dir");

        let workspace = Workspace::open(&root).expect("open workspace");

        assert!(workspace.environments.is_empty());
        assert!(collection_environments.join("dev.yml").is_file());
    }

    #[test]
    fn collection_environments_are_not_migrated_after_workspace_scope_exists() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let first = write_collection(&root, "first");
        let first_environments = first.join(ENVIRONMENTS_DIR);
        fs::create_dir(&first_environments).expect("first environment dir");
        fs::write(first_environments.join("dev.yml"), DEV_ENVIRONMENT_SOURCE)
            .expect("first environment");

        let mut workspace = Workspace::open(&root).expect("open workspace");
        let second = write_collection(&root, "second");
        let second_environments = second.join(ENVIRONMENTS_DIR);
        fs::create_dir(&second_environments).expect("second environment dir");
        fs::write(
            second_environments.join("late.yml"),
            LATE_ENVIRONMENT_SOURCE,
        )
        .expect("second environment");
        workspace
            .register_member("Second", &second)
            .expect("register second collection");

        let reopened = Workspace::open(&workspace.root).expect("reopen workspace");
        let names = reopened
            .environments
            .iter()
            .map(|environment| environment.name.as_str())
            .collect::<Vec<_>>();

        assert_eq!(names, vec!["dev"]);
        assert!(second_environments.join("late.yml").is_file());
    }

    #[test]
    fn same_named_different_environment_content_is_preserved_with_a_conflict_name() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let first = write_collection(&root, "first");
        let second = write_collection(&root, "second");
        for (collection, value) in [(&first, "http://first"), (&second, "http://second")] {
            let environments = collection.join(ENVIRONMENTS_DIR);
            fs::create_dir(&environments).expect("environment dir");
            let source = serde_yaml_ng::to_string(&json!({
                "name": "dev",
                "variables": [{ "name": "base-url", "value": value }]
            }))
            .expect("environment source");
            fs::write(environments.join("dev.yml"), source).expect("environment");
        }

        let workspace = Workspace::open(&root).expect("open workspace");
        let names = workspace
            .environments
            .iter()
            .map(|environment| environment.name.as_str())
            .collect::<Vec<_>>();

        assert!(names.contains(&"dev"));
        assert!(names.iter().any(|name| name.contains(" - dev")));
        assert!(!workspace.environment_conflicts.is_empty());
        assert!(root.join(ENVIRONMENTS_DIR).join("dev.yml").is_file());
        let reopened = Workspace::open(&root).expect("reopen workspace");
        assert_eq!(reopened.environments.len(), workspace.environments.len());
    }

    #[test]
    fn equivalent_environment_conflicts_share_one_workspace_copy() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        let first = write_collection(&root, "first");
        let second = write_collection(&root, "second");
        let third = write_collection(&root, "third");
        for (collection, name) in [(&first, "first"), (&second, "second"), (&third, "third")] {
            fs::write(
                collection.join("opencollection.yml"),
                format!("opencollection: 1.0.0\ninfo:\n  name: {name}\n"),
            )
            .expect("named collection root");
        }
        for (collection, value) in [
            (&first, "http://first"),
            (&second, "http://second"),
            (&third, "http://second"),
        ] {
            let environments = collection.join(ENVIRONMENTS_DIR);
            fs::create_dir(&environments).expect("environment dir");
            let source = serde_yaml_ng::to_string(&json!({
                "name": "dev",
                "variables": [{ "name": "base-url", "value": value }]
            }))
            .expect("environment source");
            fs::write(environments.join("dev.yml"), source).expect("environment");
        }

        let workspace = Workspace::open(&root).expect("open workspace");
        let names = workspace
            .environments
            .iter()
            .map(|environment| environment.name.as_str())
            .collect::<Vec<_>>();

        assert_eq!(names, vec!["dev", "second - dev"]);
        assert_eq!(workspace.environment_conflicts.len(), 1);
    }

    #[test]
    fn migrating_environment_source_redacts_secret_values() {
        let environment = Environment {
            name: "dev".to_string(),
            path: PathBuf::from("environment.yml"),
            variables: vec![Variable {
                name: "token".to_string(),
                value: Some(Value::String("secret".to_string())),
                value_type: Some("string".to_string()),
                disabled: false,
                secret: true,
            }],
            source: "name: dev\nvariables:\n  - name: token\n    value: secret\n    secret: true\n"
                .to_string(),
            source_hash: String::new(),
        };

        let redacted = redacted_environment_source(&environment);

        assert!(redacted.contains("secret: true"));
        assert!(!redacted.contains("value: secret"));
    }

    #[test]
    fn invalid_environment_save_does_not_replace_existing_source() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        let source = "name: dev\nvariables: []\n";
        workspace
            .create_environment("dev", source)
            .expect("create environment");
        let before = workspace.environments[0].source.clone();
        let expected_hash = workspace.environments[0].source_hash.clone();

        let error = workspace
            .save_environment_source("dev", "name: [", Some(&expected_hash))
            .expect_err("invalid source should fail");

        assert!(error.to_string().contains("invalid"));
        let reopened = Workspace::open(&workspace.root).expect("reopen");
        assert_eq!(reopened.environments[0].source, before);
    }

    #[test]
    fn new_environment_names_cannot_produce_reserved_windows_filenames() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        workspace
            .create_environment("dev", "name: dev\nvariables: []\n")
            .expect("create dev");
        let original = workspace.environments[0].path.clone();
        let original_source = fs::read(&original).expect("read dev");

        for name in ["CON", "con.txt", "NUL", "COM1", "LPT¹", " AUX "] {
            let source = serde_yaml_ng::to_string(&json!({"name": name, "variables": []}))
                .expect("environment source");
            assert!(
                workspace.create_environment(name, &source).is_err(),
                "{name}"
            );
            assert!(
                workspace
                    .rename_environment("dev", name, None, None)
                    .is_err(),
                "{name}"
            );
        }
        assert_eq!(fs::read(original).expect("read dev"), original_source);
        assert_eq!(workspace.environments.len(), 1);
        assert_eq!(workspace.environments[0].name, "dev");
    }

    #[test]
    fn environment_names_keep_existing_filename_sanitization() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut workspace =
            Workspace::create(directory.path(), "workspace", "Workspace").expect("create");
        workspace
            .create_environment("team/dev", "name: team/dev\nvariables: []\n")
            .expect("create environment");
        assert_eq!(
            workspace.environments[0].path.file_name().unwrap(),
            "team_dev.yml"
        );
        assert_eq!(workspace.environments[0].name, "team/dev");
    }

    #[test]
    fn migrating_an_existing_reserved_environment_name_uses_a_portable_filename() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace");
        let collection = write_collection(&root, "collection");
        let environments = collection.join(ENVIRONMENTS_DIR);
        fs::create_dir(&environments).expect("environments");
        fs::write(environments.join("dev.yml"), "name: CON\nvariables: []\n")
            .expect("legacy environment");

        let workspace = Workspace::open(&root).expect("open workspace");
        assert_eq!(workspace.environments[0].name, "CON");
        assert_eq!(
            workspace.environments[0].path.file_name().unwrap(),
            "_CON.yml"
        );
        assert!(environments.join("dev.yml").is_file());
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
