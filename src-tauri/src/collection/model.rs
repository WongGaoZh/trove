use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Collection {
    pub root: PathBuf,
    pub info: CollectionInfo,
    pub defaults: RequestDefaults,
    pub proxy: Option<Value>,
    pub client_certificates: Vec<Value>,
    pub environments: Vec<Environment>,
    pub items: Vec<Item>,
    pub requests: BTreeMap<String, Request>,
    diagnostics: Vec<Diagnostic>,
}

impl Collection {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub(crate) fn push_diagnostic(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Script-bearing ancestors in collection-to-request order.
    pub fn script_folders(&self, request: &Request) -> Vec<&Folder> {
        let mut items = self.items.as_slice();
        let mut folders = Vec::new();
        for (index, _) in request.id.match_indices('/') {
            let path = &request.id[..index];
            let Some(folder) = items.iter().find_map(|item| match item {
                Item::Folder(folder) if folder.relative_path == path => Some(folder.as_ref()),
                _ => None,
            }) else {
                break;
            };
            if !folder.defaults.scripts.is_empty() {
                folders.push(folder);
            }
            items = &folder.items;
        }
        folders
    }

    /// Resolve a request by its collection-relative path, without the file extension.
    ///
    /// Paths are always interpreted relative to the collection root. Absolute paths,
    /// parent traversal and empty segments are rejected instead of being normalized
    /// into a different request.
    pub fn resolve_request(&self, relative_path: &str) -> Result<&Request, ResolveError> {
        let normalized = normalize_request_path(relative_path)?;
        self.requests
            .get(&normalized)
            .ok_or_else(|| ResolveError::NotFound {
                path: normalized.clone(),
            })
    }
}

fn normalize_request_path(relative_path: &str) -> Result<String, ResolveError> {
    if relative_path.is_empty() {
        return Err(ResolveError::OutsideCollection {
            path: relative_path.to_string(),
        });
    }
    if Path::new(relative_path).is_absolute() {
        return Err(ResolveError::OutsideCollection {
            path: relative_path.to_string(),
        });
    }

    let normalized = relative_path.replace('\\', "/");
    if normalized
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(ResolveError::OutsideCollection {
            path: relative_path.to_string(),
        });
    }

    let without_extension = normalized
        .strip_suffix(".yaml")
        .or_else(|| normalized.strip_suffix(".yml"))
        .unwrap_or(&normalized);

    Ok(without_extension.to_string())
}

#[derive(Debug, Clone, Default)]
pub struct CollectionInfo {
    pub name: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Item {
    Folder(Box<Folder>),
    Request(RequestRef),
    Unsupported(UnsupportedItem),
}

#[derive(Debug, Clone)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub relative_path: String,
    pub defaults: RequestDefaults,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct RequestRef {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct UnsupportedItem {
    pub name: String,
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestStatus {
    Executable,
    Blocked,
}

#[derive(Debug, Clone, Default)]
pub struct RequestDefaults {
    pub headers: Vec<Header>,
    pub variables: Vec<Variable>,
    pub scripts: Vec<Script>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
}

#[derive(Debug, Clone, Default)]
pub struct Environment {
    pub name: String,
    pub path: PathBuf,
    pub variables: Vec<Variable>,
    /// Raw environment file text; empty for inline root-file environments.
    pub source: String,
    pub source_hash: String,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub method: Option<String>,
    pub url: Option<String>,
    /// Headers inherited from the folder plus headers from the request file.
    pub headers: Vec<Header>,
    /// Only the headers written in the request file; editable in the form.
    pub own_headers: Vec<Header>,
    pub params: Vec<Param>,
    pub body: Option<Value>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
    /// Variables inherited from the folder plus variables from the request file.
    pub variables: Vec<Variable>,
    /// Only the variables written in the request file.
    pub own_variables: Vec<Variable>,
    pub scripts: Vec<Script>,
    pub status: RequestStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub raw: Value,
    pub source: String,
    pub source_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: Option<Value>,
    pub value_type: Option<String>,
    pub disabled: bool,
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub stage: ScriptStage,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptStage {
    BeforeRequest,
    AfterResponse,
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub path: PathBuf,
    pub field: Option<String>,
    pub kind: DiagnosticKind,
    pub message: String,
    pub blocks_execution: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    InvalidYaml,
    SchemaViolation,
    MissingExecutionField,
    UnsupportedFeature,
    DuplicatePath,
    Io,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("collection root file not found in {path}")]
    MissingRoot { path: PathBuf },
    #[error(
        "no OpenCollection found in {path}: expected opencollection.yml in the directory or one of its subdirectories"
    )]
    NoCollections { path: PathBuf },
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid collection root file {path}: {message}")]
    InvalidRoot { path: PathBuf, message: String },
    #[error("duplicate environment name `{name}` in {paths:?}")]
    DuplicateEnvironment { name: String, paths: Vec<PathBuf> },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("request path `{path}` is outside the collection root")]
    OutsideCollection { path: String },
    #[error("request `{path}` was not found")]
    NotFound { path: String },
}
