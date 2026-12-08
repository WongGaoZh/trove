use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;

use crate::cancel::CancellationToken;
use crate::collection::{
    Collection, Diagnostic, Environment, Header, Item, Param, Request, RequestStatus, Script,
    ScriptStage, Variable,
};
use crate::execution::{ExecutionError, ExecutionResult, Executor};
use crate::logs::HistoryStatus;
use crate::private::{KeychainBackend, PrivateStore};
use crate::recent::{self, RecentWorkspace};
use crate::scheduler::{ExecutionScheduler, MAX_ACTIVE};
use crate::script::{ScriptLog, ScriptOptions};
use crate::variables::VariableContext;

#[derive(Default)]
pub struct AppState {
    inner: Arc<Mutex<Option<Arc<Workspace>>>>,
}

impl AppState {
    fn workspace(&self) -> Result<Arc<Workspace>, String> {
        self.inner
            .lock()
            .map_err(|_| "application state lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "no collection is open".to_string())
    }
}

struct Workspace {
    root: PathBuf,
    collections: Vec<Arc<Loaded>>,
    environments: Arc<RwLock<Vec<Environment>>>,
}

impl Workspace {
    fn collection(&self, root: &str) -> Result<Arc<Loaded>, String> {
        let requested = PathBuf::from(root);
        let canonical = std::fs::canonicalize(&requested).ok();
        self.collections
            .iter()
            .find(|loaded| {
                loaded.path == requested || canonical.as_deref() == Some(loaded.path.as_path())
            })
            .cloned()
            .ok_or_else(|| format!("collection `{root}` is not open"))
    }
}

struct Loaded {
    collection: RwLock<Collection>,
    path: PathBuf,
    display_name: String,
    shared_environments: Arc<RwLock<Vec<Environment>>>,
    active: Arc<Semaphore>,
    schedulers: Mutex<HashMap<String, ExecutionScheduler>>,
    executions: Mutex<HashMap<u64, CancellationToken>>,
    private: PrivateStore<KeychainBackend>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceView {
    pub name: String,
    pub root: String,
    pub collections: Vec<CollectionView>,
    pub failures: Vec<OpenFailureView>,
    pub environments: Vec<EnvironmentView>,
    pub environment_conflicts: Vec<String>,
}

type PreparedWorkspace = (
    crate::workspace::Workspace,
    Vec<Arc<Loaded>>,
    Vec<OpenFailureView>,
    Arc<RwLock<Vec<Environment>>>,
);

type LoadedWorkspace = (
    Vec<Arc<Loaded>>,
    Vec<OpenFailureView>,
    Arc<RwLock<Vec<Environment>>>,
);

#[derive(Debug, Serialize)]
pub struct RecentWorkspaceView {
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub environment: String,
    pub environments: BTreeMap<String, String>,
    pub tabs: Vec<crate::recent::RecentTab>,
    pub active_tab: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct RecentWorkspacesView {
    pub workspaces: Vec<RecentWorkspaceView>,
    pub active_path: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct OpenFailureView {
    pub path: String,
    pub error: String,
}

#[tauri::command]
pub async fn get_recent_workspace(app: AppHandle) -> Result<Option<RecentWorkspace>, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    tokio::task::spawn_blocking(move || recent::load_recent_workspace(&app_data))
        .await
        .map_err(|_| "failed to join recent workspace loading task".to_string())?
}

#[tauri::command]
pub async fn get_recent_workspaces(app: AppHandle) -> Result<RecentWorkspacesView, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    tokio::task::spawn_blocking(move || {
        let state = recent::load_recent_workspaces(&app_data)?.unwrap_or_default();
        Ok(recent_workspaces_view(state))
    })
    .await
    .map_err(|_| "failed to join recent workspace loading task".to_string())?
}

#[tauri::command]
pub async fn save_recent_workspace(
    path: String,
    name: Option<String>,
    environment: Option<String>,
    environments: BTreeMap<String, String>,
    tabs: Vec<crate::recent::RecentTab>,
    active_tab: Option<usize>,
    app: AppHandle,
) -> Result<(), String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    tokio::task::spawn_blocking(move || {
        recent::upsert_recent_workspace(
            &app_data,
            &RecentWorkspace {
                name: name.unwrap_or_default(),
                active_environment: environment.unwrap_or_default(),
                path,
                environments,
                tabs,
                active_tab,
            },
        )
        .map(|_| ())
    })
    .await
    .map_err(|_| "failed to join recent workspace save task".to_string())?
}

#[tauri::command]
pub async fn remove_recent_workspace(
    path: String,
    app: AppHandle,
) -> Result<RecentWorkspacesView, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    tokio::task::spawn_blocking(move || {
        Ok(recent_workspaces_view(recent::remove_recent_workspace(
            &app_data, &path,
        )?))
    })
    .await
    .map_err(|_| "failed to join recent workspace removal task".to_string())?
}

fn recent_workspaces_view(state: recent::RecentWorkspaces) -> RecentWorkspacesView {
    RecentWorkspacesView {
        active_path: state.active_path,
        workspaces: state
            .workspaces
            .into_iter()
            .map(|entry| {
                let name = if entry.name.trim().is_empty() {
                    Path::new(&entry.path)
                        .file_name()
                        .and_then(|value| value.to_str())
                        .unwrap_or("My Workspace")
                        .to_string()
                } else {
                    entry.name
                };
                RecentWorkspaceView {
                    exists: Path::new(&entry.path).is_dir(),
                    name,
                    path: entry.path,
                    environment: entry.active_environment,
                    environments: entry.environments,
                    tabs: entry.tabs,
                    active_tab: entry.active_tab,
                }
            })
            .collect(),
    }
}

fn apply_workspace_environments(
    runtime: &Workspace,
    model: &crate::workspace::Workspace,
) -> Result<WorkspaceEnvironmentResponse, String> {
    let environments = model.environments.clone();
    *runtime
        .environments
        .write()
        .map_err(|_| "workspace environment state lock poisoned".to_string())? =
        environments.clone();
    for loaded in &runtime.collections {
        let mut collection = loaded
            .collection
            .write()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        collection.environments = environments.clone();
    }
    Ok(WorkspaceEnvironmentResponse {
        environments: environments.iter().map(environment_view).collect(),
        conflicts: model.environment_conflicts.clone(),
    })
}

#[tauri::command]
pub async fn create_workspace(
    parent_path: String,
    folder_name: String,
    name: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        crate::workspace::Workspace::create(&parent_path, &folder_name, &name)
            .map(|workspace| workspace.root.display().to_string())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "failed to join workspace creation task".to_string())?
}

#[tauri::command]
pub async fn rename_workspace(path: String, name: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let mut workspace =
            crate::workspace::Workspace::open(&path).map_err(|error| error.to_string())?;
        workspace.rename(&name).map_err(|error| error.to_string())?;
        Ok(workspace.name)
    })
    .await
    .map_err(|_| "failed to join workspace rename task".to_string())?
}

#[tauri::command]
pub async fn add_collection_member(
    workspace_path: String,
    collection_path: String,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut workspace = crate::workspace::Workspace::open(&workspace_path)
            .map_err(|error| error.to_string())?;
        workspace
            .register_existing_member(&collection_path)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "failed to join collection member add task".to_string())?
}

#[tauri::command]
pub async fn validate_postman_import_targets(
    parent_path: String,
    names: Vec<String>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let parent = std::fs::canonicalize(&parent_path)
            .map_err(|error| format!("failed to resolve import target: {error}"))?;
        if !parent.is_dir() {
            return Err(format!(
                "import target `{}` is not a directory",
                parent.display()
            ));
        }
        let mut seen = BTreeSet::new();
        for name in names {
            crate::collection::validate_name(&name).map_err(|error| error.to_string())?;
            if !seen.insert(name.clone()) {
                return Err(format!("duplicate import target `{name}`"));
            }
            let target = parent.join(&name);
            if target.exists() {
                return Err(format!(
                    "import target `{}` already exists",
                    target.display()
                ));
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| "failed to join import target validation task".to_string())?
}

#[tauri::command]
pub async fn remove_collection_member(
    workspace_path: String,
    collection_path: String,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut workspace = crate::workspace::Workspace::open(&workspace_path)
            .map_err(|error| error.to_string())?;
        workspace
            .remove_member(&collection_path)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "failed to join collection member removal task".to_string())?
}

#[tauri::command]
pub async fn reorder_collection_members(
    workspace_path: String,
    collection_paths: Vec<String>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut workspace = crate::workspace::Workspace::open(&workspace_path)
            .map_err(|error| error.to_string())?;
        let collection_paths = collection_paths
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        workspace
            .reorder_members(&collection_paths)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "failed to join collection member reorder task".to_string())?
}

#[derive(Debug, Serialize)]
pub struct CollectionView {
    pub name: Option<String>,
    pub version: Option<String>,
    pub root: String,
    pub root_file: String,
    pub source: String,
    pub hash: String,
    pub headers: Vec<HeaderView>,
    pub variables: Vec<VariableView>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
    pub environments: Vec<EnvironmentView>,
    pub scripts: Vec<ScriptView>,
    pub items: Vec<ItemView>,
    pub diagnostics: Vec<DiagnosticView>,
}

#[derive(Debug, Serialize)]
pub struct EnvironmentView {
    pub name: String,
    pub path: String,
    pub source: String,
    pub hash: String,
    pub variables: Vec<VariableView>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceEnvironmentResponse {
    pub environments: Vec<EnvironmentView>,
    pub conflicts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceEnvironmentSaveResponse {
    pub hash: String,
    pub environments: Vec<EnvironmentView>,
    pub conflicts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct FolderConfigView {
    pub name: String,
    pub path: String,
    pub source: String,
    pub hash: String,
    pub headers: Vec<HeaderView>,
    pub variables: Vec<VariableView>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct ItemView {
    pub kind: String,
    pub id: Option<String>,
    pub name: String,
    pub path: String,
    pub method: Option<String>,
    pub url: Option<String>,
    pub status: Option<String>,
    pub reason: Option<String>,
    pub children: Vec<ItemView>,
}

#[derive(Debug, Serialize)]
pub struct RequestView {
    pub id: String,
    pub name: String,
    pub path: String,
    pub method: Option<String>,
    pub url: Option<String>,
    pub headers: Vec<HeaderView>,
    pub own_headers: Vec<HeaderView>,
    pub params: Vec<ParamView>,
    pub body: Option<Value>,
    pub auth: Option<Value>,
    pub settings: Option<Value>,
    pub variables: Vec<VariableView>,
    pub own_variables: Vec<VariableView>,
    pub scripts: Vec<ScriptView>,
    pub status: String,
    pub diagnostics: Vec<DiagnosticView>,
    pub raw: Value,
    pub source: String,
    pub hash: String,
}

#[derive(Debug, Serialize)]
pub struct HeaderView {
    pub name: String,
    pub value: String,
    pub disabled: bool,
}

#[derive(Debug, Serialize)]
pub struct ParamView {
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub disabled: bool,
}

#[derive(Debug, Serialize)]
pub struct VariableView {
    pub name: String,
    pub value: Option<Value>,
    pub value_type: Option<String>,
    pub disabled: bool,
    pub secret: bool,
}

#[derive(Debug, Serialize)]
pub struct VariableValueView {
    pub name: String,
    pub value: Option<String>,
    pub source: String,
    pub secret: bool,
}

#[derive(Debug, Serialize)]
pub struct ScriptView {
    pub stage: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct DiagnosticView {
    pub path: String,
    pub field: Option<String>,
    pub kind: String,
    pub message: String,
    pub blocks_execution: bool,
}

#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub execution_id: u64,
}

#[derive(Debug, Serialize)]
pub struct SaveResponse {
    pub hash: String,
}

#[derive(Debug, Serialize)]
pub struct CollectionMutationResponse {
    pub path: String,
    #[serde(rename = "requestId")]
    pub request_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CollectionImportResponse {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct PostmanCollectionImportInput {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct PostmanWorkspaceTarget {
    pub parent_path: String,
    pub folder_name: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct PostmanCollectionImportBatchResponse {
    pub workspace_path: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct PostmanExportResponse {
    pub json: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ItemSourceResponse {
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RequestDraftInput {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<HeaderInput>,
    #[serde(default)]
    pub params: Vec<ParamInput>,
    pub body_type: Option<String>,
    pub body_data: Option<String>,
    pub before_script: Option<String>,
    pub after_script: Option<String>,
    #[serde(default)]
    pub auth: Option<Value>,
    #[serde(default)]
    pub settings: Option<Value>,
    #[serde(default)]
    pub variables: Vec<VariableInput>,
}

#[derive(Debug, Deserialize)]
pub struct VariableInput {
    pub name: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub value_type: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Deserialize)]
pub struct HeaderInput {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct ParamInput {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExecutionEventView {
    pub execution_id: u64,
    pub request_id: String,
    pub status: String,
    pub logs: Vec<LogView>,
    pub response: Option<ResponseView>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogView {
    pub level: String,
    pub message: String,
    pub timestamp_millis: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResponseView {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub duration_ms: u64,
    pub truncated: bool,
    pub original_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub chain_id: u64,
    pub request_id: String,
    pub key: String,
    pub status: String,
    pub log_count: usize,
    pub duration_ms: u64,
}

#[tauri::command]
pub async fn open_collection(
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<WorkspaceView, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to resolve app data directory: {error}"))?;
    let (workspace, collections, failures, shared_environments) =
        tokio::task::spawn_blocking(move || open_workspace_sync(&path, &app_data))
            .await
            .map_err(|_| "failed to join workspace loading task".to_string())??;

    let views = collections
        .iter()
        .map(|loaded| {
            let collection = loaded
                .collection
                .read()
                .map_err(|_| "collection state lock poisoned".to_string())?;
            Ok(collection_view_with_name(
                &collection,
                Some(&loaded.display_name),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    *state
        .inner
        .lock()
        .map_err(|_| "application state lock poisoned".to_string())? = Some(Arc::new(Workspace {
        root: workspace.root.clone(),
        collections,
        environments: shared_environments,
    }));
    Ok(WorkspaceView {
        name: workspace.name,
        root: workspace.root.display().to_string(),
        collections: views,
        failures,
        environments: workspace
            .environments
            .iter()
            .map(environment_view)
            .collect(),
        environment_conflicts: workspace.environment_conflicts,
    })
}

fn open_workspace_sync(
    path: &str,
    app_data: &std::path::Path,
) -> Result<PreparedWorkspace, String> {
    let workspace = crate::workspace::Workspace::open(path).map_err(|error| error.to_string())?;
    let (collections, failures, shared_environments) = load_workspace(&workspace, app_data);

    if collections.is_empty() && (!workspace.members.is_empty() || !failures.is_empty()) {
        let details = failures
            .iter()
            .map(|failure| format!("{}: {}", failure.path, failure.error))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("没有可打开的集合。{details}"));
    }

    Ok((workspace, collections, failures, shared_environments))
}

fn load_workspace(
    workspace: &crate::workspace::Workspace,
    app_data: &std::path::Path,
) -> LoadedWorkspace {
    let active = Arc::new(Semaphore::new(MAX_ACTIVE));
    let shared_environments = Arc::new(RwLock::new(workspace.environments.clone()));
    let mut collections = Vec::new();
    let mut failures = workspace
        .failures
        .iter()
        .map(|failure| OpenFailureView {
            path: failure.path.display().to_string(),
            error: failure.error.clone(),
        })
        .collect::<Vec<_>>();

    for member in &workspace.members {
        let mut collection = match crate::collection::load_collection(&member.path) {
            Ok(collection) => collection,
            Err(error) => {
                failures.push(OpenFailureView {
                    path: member.path.display().to_string(),
                    error: error.to_string(),
                });
                continue;
            }
        };
        let legacy_environments = collection.environments.clone();
        let root = collection.root.clone();
        let private = match PrivateStore::new(app_data, &workspace.root, KeychainBackend) {
            Ok(private) => private,
            Err(error) => {
                failures.push(OpenFailureView {
                    path: root.display().to_string(),
                    error,
                });
                continue;
            }
        };
        if let Ok(legacy_private) = PrivateStore::new(app_data, &member.path, KeychainBackend) {
            for environment in &legacy_environments {
                let secret_names = environment
                    .variables
                    .iter()
                    .filter(|variable| variable.secret)
                    .map(|variable| variable.name.clone())
                    .collect::<Vec<_>>();
                if secret_names.is_empty() {
                    continue;
                }
                if let Ok(values) = legacy_private.load(&environment.name, &secret_names) {
                    let preferred = format!("{} - {}", member.name, environment.name);
                    let target_name = if workspace
                        .environments
                        .iter()
                        .any(|candidate| candidate.name == preferred)
                    {
                        preferred
                    } else {
                        environment.name.clone()
                    };
                    let _ = private.save(&target_name, &values, &secret_names);
                }
            }
        }
        if let Ok(environments) = shared_environments.read() {
            collection.environments = environments.clone();
        }
        collections.push(Arc::new(Loaded {
            collection: RwLock::new(collection),
            path: root,
            display_name: member.name.clone(),
            shared_environments: shared_environments.clone(),
            active: active.clone(),
            schedulers: Mutex::new(HashMap::new()),
            executions: Mutex::new(HashMap::new()),
            private,
        }));
    }

    (collections, failures, shared_environments)
}

#[tauri::command]
pub fn save_request(
    collection_root: String,
    request_id: String,
    source: String,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<SaveResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let path = {
        let collection = loaded
            .collection
            .read()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        collection
            .resolve_request(&request_id)
            .map_err(|error| error.to_string())?
            .path
            .clone()
    };
    let hash = crate::collection::save_request_source(&path, &source, expected_hash.as_deref())
        .map_err(|error| error.to_string())?;
    Ok(SaveResponse { hash })
}

#[tauri::command]
pub fn save_collection_source(
    collection_root: String,
    source: String,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<SaveResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let root_file = crate::collection::collection_root_file(&loaded.path)
        .ok_or_else(|| "collection root file not found".to_string())?;
    let hash =
        crate::collection::save_request_source(&root_file, &source, expected_hash.as_deref())
            .map_err(|error| error.to_string())?;
    Ok(SaveResponse { hash })
}

#[tauri::command]
pub fn create_folder(
    collection_root: String,
    parent_path: Option<String>,
    name: String,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let result = crate::collection::create_folder(&loaded.path, parent_path.as_deref(), &name)
        .map_err(|error| error.to_string())?;
    Ok(mutation_response(&loaded.path, result.path))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_request(
    collection_root: String,
    parent_path: Option<String>,
    name: String,
    filename: Option<String>,
    method: Option<String>,
    url: Option<String>,
    source: Option<String>,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let source =
        source.unwrap_or_else(|| request_template(&name, method.as_deref(), url.as_deref()));
    let filename = filename.unwrap_or_else(|| name.clone());
    let result =
        crate::collection::create_request(&loaded.path, parent_path.as_deref(), &filename, &source)
            .map_err(|error| error.to_string())?;
    Ok(mutation_response(&loaded.path, result.path))
}

#[tauri::command]
pub fn create_collection(
    parent_path: String,
    name: String,
    folder_name: String,
) -> Result<String, String> {
    if !crate::workspace::Workspace::has_manifest(&parent_path) {
        return Err("请先在 Workspace 中创建或打开 Collection".to_string());
    }
    let mut workspace =
        crate::workspace::Workspace::open(&parent_path).map_err(|error| error.to_string())?;
    let source = serde_yaml_ng::to_string(&json!({
        "opencollection": "1.0.0",
        "info": { "name": name },
    }))
    .map_err(|error| error.to_string())?;
    let result = crate::collection::create_collection(
        std::path::Path::new(&parent_path),
        &name,
        &folder_name,
        &source,
    )
    .map_err(|error| error.to_string())?;
    workspace
        .register_member(&name, &result.path)
        .map_err(|error| error.to_string())?;
    Ok(result.path.display().to_string())
}

/// Import a normalized bundled OpenCollection source into a new directory.
/// This command only writes after the caller explicitly invokes it; duplicate
/// target directories are rejected by the collection mutation layer.
#[tauri::command]
pub fn import_postman_collection(
    parent_path: String,
    name: String,
    source: String,
) -> Result<CollectionImportResponse, String> {
    let target_workspace = if crate::workspace::Workspace::has_manifest(&parent_path) {
        Some(crate::workspace::Workspace::open(&parent_path).map_err(|error| error.to_string())?)
    } else {
        None
    };
    let result = crate::collection::create_collection_from_source(
        std::path::Path::new(&parent_path),
        &name,
        &source,
    )
    .map_err(|error| error.to_string())?;
    if let Some(mut workspace) = target_workspace {
        workspace
            .register_member(&name, &result.path)
            .map_err(|error| error.to_string())?;
    }
    Ok(CollectionImportResponse {
        path: result.path.display().to_string(),
    })
}

#[tauri::command]
pub async fn import_postman_collections(
    parent_path: String,
    items: Vec<PostmanCollectionImportInput>,
    new_workspace: Option<PostmanWorkspaceTarget>,
) -> Result<PostmanCollectionImportBatchResponse, String> {
    tokio::task::spawn_blocking(move || {
        if items.is_empty() {
            return Err("至少选择一个 Postman Collection".to_string());
        }
        for item in &items {
            crate::collection::validate_name(&item.name).map_err(|error| error.to_string())?;
        }
        let is_new_workspace = new_workspace.is_some();
        let target_root = if let Some(target) = new_workspace {
            crate::workspace::Workspace::create(
                &target.parent_path,
                &target.folder_name,
                &target.name,
            )
            .map_err(|error| error.to_string())?
            .root
        } else {
            std::fs::canonicalize(&parent_path)
                .map_err(|error| format!("failed to resolve import target: {error}"))?
        };
        let mut workspace = match crate::workspace::Workspace::open(&target_root) {
            Ok(workspace) => workspace,
            Err(error) => {
                if is_new_workspace {
                    let _ = std::fs::remove_dir_all(&target_root);
                }
                return Err(error.to_string());
            }
        };
        let mut seen = BTreeSet::new();
        for item in &items {
            if !seen.insert(item.name.clone()) {
                if is_new_workspace {
                    let _ = std::fs::remove_dir_all(&target_root);
                }
                return Err(format!("duplicate import target `{}`", item.name));
            }
            let target = target_root.join(&item.name);
            if target.exists() {
                if is_new_workspace {
                    let _ = std::fs::remove_dir_all(&target_root);
                }
                return Err(format!(
                    "import target `{}` already exists",
                    target.display()
                ));
            }
        }
        let mut created = Vec::new();
        for item in items {
            match crate::collection::create_collection_from_source(
                &target_root,
                &item.name,
                &item.source,
            ) {
                Ok(result) => created.push((item.name, result.path)),
                Err(error) => {
                    for (_, path) in &created {
                        let _ = std::fs::remove_dir_all(path);
                    }
                    if is_new_workspace {
                        let _ = std::fs::remove_dir_all(&target_root);
                    }
                    return Err(error.to_string());
                }
            }
        }
        let registrations = created.clone();
        if let Err(error) = workspace.register_members(registrations) {
            for (_, path) in &created {
                let _ = std::fs::remove_dir_all(path);
            }
            if is_new_workspace {
                let _ = std::fs::remove_dir_all(&target_root);
            }
            return Err(error.to_string());
        }
        Ok(PostmanCollectionImportBatchResponse {
            workspace_path: target_root.display().to_string(),
            paths: created
                .into_iter()
                .map(|(_, path)| path.display().to_string())
                .collect(),
        })
    })
    .await
    .map_err(|_| "failed to join Postman Workspace import task".to_string())?
}

/// Return a Postman v2.1 JSON snapshot of the currently loaded collection.
/// No file-system write occurs; callers that want a file must invoke an
/// explicit file-writing command after presenting their own confirmation UI.
#[tauri::command]
pub fn export_postman_collection(
    collection_root: String,
    state: State<'_, AppState>,
) -> Result<PostmanExportResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let collection = loaded
        .collection
        .read()
        .map_err(|_| "collection state lock poisoned".to_string())?;
    let (document, warnings) = postman_document(&collection);
    let json = serde_json::to_string_pretty(&document)
        .map_err(|error| format!("failed to serialize Postman JSON: {error}"))?;
    Ok(PostmanExportResponse { json, warnings })
}

#[tauri::command]
pub async fn read_postman_native_git_source(
    path: String,
) -> Result<crate::postman_native::PostmanNativeSourceView, String> {
    tokio::task::spawn_blocking(move || crate::postman_native::read_postman_native_git_source(path))
        .await
        .map_err(|_| "failed to join Postman directory scan".to_string())?
}

#[tauri::command]
pub async fn list_postman_native_git_collections(
    path: String,
) -> Result<Vec<crate::postman_native::PostmanNativeCollectionView>, String> {
    tokio::task::spawn_blocking(move || {
        crate::postman_native::list_postman_native_git_collections(path)
    })
    .await
    .map_err(|_| "failed to join Postman collection scan".to_string())?
}

#[tauri::command]
pub async fn looks_like_postman_native_workspace(path: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        Ok(crate::postman_native::looks_like_postman_native_workspace(
            path,
        ))
    })
    .await
    .map_err(|_| "failed to join Postman workspace inspection task".to_string())?
}

#[tauri::command]
pub fn read_text_file(path: String) -> Result<String, String> {
    let path = std::fs::canonicalize(&path)
        .map_err(|error| format!("failed to resolve file `{path}`: {error}"))?;
    if !path.is_file() {
        return Err(format!("`{}` is not a file", path.display()));
    }
    std::fs::read_to_string(&path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))
}

#[tauri::command]
pub fn write_text_file(path: String, source: String) -> Result<(), String> {
    let path = std::path::PathBuf::from(path);
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("export.json");
    let temporary = parent.join(format!(".{file_name}.tmp-{}-{unique}", std::process::id()));
    let result = (|| -> Result<(), std::io::Error> {
        std::fs::write(&temporary, source)?;
        let file = std::fs::File::open(&temporary)?;
        file.sync_all()?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("failed to write {}: {error}", path.display()));
    }
    Ok(())
}

#[tauri::command]
pub fn get_folder_config(
    collection_root: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<FolderConfigView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let folder_path = crate::collection::resolve_item_path(&loaded.path, &path)
        .map_err(|error| error.to_string())?;
    if !folder_path.is_dir() {
        return Err(format!("`{path}` is not a folder"));
    }
    let folder_file = ["folder.yml", "folder.yaml"]
        .iter()
        .map(|name| folder_path.join(name))
        .find(|candidate| candidate.is_file());
    let (source, hash) = match folder_file {
        Some(file) => {
            let source = std::fs::read_to_string(&file)
                .map_err(|error| format!("failed to read {}: {error}", file.display()))?;
            let hash =
                crate::collection::request_file_hash(&file).map_err(|error| error.to_string())?;
            (source, hash)
        }
        None => (
            serde_yaml_ng::to_string(&json!({
                "info": {
                    "name": folder_path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.clone()),
                    "type": "folder",
                }
            }))
            .map_err(|error| error.to_string())?,
            String::new(),
        ),
    };
    let value: Value = serde_yaml_ng::from_str(&source)
        .map_err(|error| format!("invalid folder YAML: {error}"))?;
    let defaults = crate::collection::parse_request_defaults(value.get("request"));
    let name = value
        .pointer("/info/name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            folder_path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| path.clone());
    Ok(FolderConfigView {
        name,
        path: folder_path.display().to_string(),
        source,
        hash,
        headers: defaults.headers.iter().map(header_view).collect(),
        variables: defaults.variables.iter().map(variable_view).collect(),
        auth: defaults.auth.clone(),
        settings: defaults.settings.clone(),
    })
}

#[tauri::command]
pub fn save_folder_config(
    collection_root: String,
    path: String,
    source: String,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<SaveResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let folder_path = crate::collection::resolve_item_path(&loaded.path, &path)
        .map_err(|error| error.to_string())?;
    if !folder_path.is_dir() {
        return Err(format!("`{path}` is not a folder"));
    }
    let folder_file = ["folder.yml", "folder.yaml"]
        .iter()
        .map(|name| folder_path.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| folder_path.join("folder.yml"));
    let hash = crate::collection::save_source_file(&folder_file, &source, expected_hash.as_deref())
        .map_err(|error| error.to_string())?;
    Ok(SaveResponse { hash })
}

#[tauri::command]
pub async fn create_environment(
    collection_root: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<WorkspaceEnvironmentResponse, String> {
    let _ = collection_root;
    let runtime = state.workspace()?;
    tokio::task::spawn_blocking(move || {
        let source = serde_yaml_ng::to_string(&json!({
            "name": name,
            "variables": [],
        }))
        .map_err(|error| error.to_string())?;
        let mut model =
            crate::workspace::Workspace::open(&runtime.root).map_err(|error| error.to_string())?;
        model
            .create_environment(&name, &source)
            .map_err(|error| error.to_string())?;
        apply_workspace_environments(&runtime, &model)
    })
    .await
    .map_err(|_| "failed to join environment creation task".to_string())?
}

#[tauri::command]
pub async fn rename_environment(
    collection_root: String,
    name: String,
    new_name: String,
    source: Option<String>,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<WorkspaceEnvironmentResponse, String> {
    let _ = collection_root;
    let runtime = state.workspace()?;
    tokio::task::spawn_blocking(move || {
        let secret_names = runtime
            .environments
            .read()
            .map_err(|_| "workspace environment state lock poisoned".to_string())?
            .iter()
            .find(|environment| environment.name == name)
            .map(|environment| {
                environment
                    .variables
                    .iter()
                    .filter(|variable| variable.secret)
                    .map(|variable| variable.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut model =
            crate::workspace::Workspace::open(&runtime.root).map_err(|error| error.to_string())?;
        model
            .rename_environment(
                &name,
                &new_name,
                source.as_deref(),
                expected_hash.as_deref(),
            )
            .map_err(|error| error.to_string())?;
        if let Some(loaded) = runtime.collections.first() {
            loaded
                .private
                .rename_environment(&name, &new_name, &secret_names)?;
        }
        apply_workspace_environments(&runtime, &model)
    })
    .await
    .map_err(|_| "failed to join environment rename task".to_string())?
}

#[tauri::command]
pub async fn delete_environment(
    collection_root: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<WorkspaceEnvironmentResponse, String> {
    let _ = collection_root;
    let runtime = state.workspace()?;
    tokio::task::spawn_blocking(move || {
        let mut model =
            crate::workspace::Workspace::open(&runtime.root).map_err(|error| error.to_string())?;
        model
            .delete_environment(&name)
            .map_err(|error| error.to_string())?;
        apply_workspace_environments(&runtime, &model)
    })
    .await
    .map_err(|_| "failed to join environment deletion task".to_string())?
}

#[tauri::command]
pub async fn save_environment_source(
    collection_root: String,
    name: String,
    source: String,
    expected_hash: Option<String>,
    state: State<'_, AppState>,
) -> Result<WorkspaceEnvironmentSaveResponse, String> {
    let _ = collection_root;
    let runtime = state.workspace()?;
    tokio::task::spawn_blocking(move || {
        let mut model =
            crate::workspace::Workspace::open(&runtime.root).map_err(|error| error.to_string())?;
        let hash = model
            .save_environment_source(&name, &source, expected_hash.as_deref())
            .map_err(|error| error.to_string())?;
        let response = apply_workspace_environments(&runtime, &model)?;
        Ok(WorkspaceEnvironmentSaveResponse {
            hash,
            environments: response.environments,
            conflicts: response.conflicts,
        })
    })
    .await
    .map_err(|_| "failed to join environment save task".to_string())?
}

#[tauri::command]
pub async fn save_environment_private(
    collection_root: String,
    environment: String,
    values: BTreeMap<String, String>,
    secret_names: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    tokio::task::spawn_blocking(move || {
        let values = values
            .into_iter()
            .map(|(name, value)| (name, Value::String(value)))
            .collect();
        loaded.private.save(&environment, &values, &secret_names)
    })
    .await
    .map_err(|_| "failed to join environment private save task".to_string())?
}

#[tauri::command]
pub fn clone_item(
    collection_root: String,
    source_path: String,
    parent_path: Option<String>,
    name: String,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let result =
        crate::collection::clone_item(&loaded.path, &source_path, parent_path.as_deref(), &name)
            .map_err(|error| error.to_string())?;
    Ok(mutation_response(&loaded.path, result.path))
}

/// Clone an open request while allowing the caller to update `info.name` in
/// the source through the YAML document API before the new file is written.
#[tauri::command]
pub fn clone_request(
    collection_root: String,
    request_id: String,
    name: String,
    source: Option<String>,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let (source_path, parent_path) = {
        let collection = loaded
            .collection
            .read()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        let request = collection
            .resolve_request(&request_id)
            .map_err(|error| error.to_string())?;
        let source_path = request.path.clone();
        let parent_path = source_path
            .parent()
            .and_then(|parent| parent.strip_prefix(&loaded.path).ok())
            .map(|parent| parent.to_string_lossy().replace('\\', "/"))
            .filter(|parent| !parent.is_empty());
        (source_path, parent_path)
    };
    let source_path = relative_item_path(&loaded.path, &source_path)?;
    if let Some(source) = source.as_deref() {
        validate_request_source_for_bridge(source)?;
    }
    let result =
        crate::collection::clone_item(&loaded.path, &source_path, parent_path.as_deref(), &name)
            .map_err(|error| error.to_string())?;
    if let Some(source) = source {
        crate::collection::save_request_source(&result.path, &source, None)
            .map_err(|error| error.to_string())?;
    }
    Ok(mutation_response(&loaded.path, result.path))
}

#[tauri::command]
pub fn rename_item(
    collection_root: String,
    source_path: String,
    name: String,
    source: Option<String>,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let result =
        crate::collection::rename_item(&loaded.path, &source_path, &name, source.as_deref())
            .map_err(|error| error.to_string())?;
    Ok(mutation_response(&loaded.path, result.path))
}

#[tauri::command]
pub fn rename_request(
    collection_root: String,
    request_id: String,
    name: String,
    source: Option<String>,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let source_path = {
        let collection = loaded
            .collection
            .read()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        collection
            .resolve_request(&request_id)
            .map_err(|error| error.to_string())?
            .path
            .clone()
    };
    let source_path = relative_item_path(&loaded.path, &source_path)?;
    if let Some(source) = source.as_deref() {
        validate_request_source_for_bridge(source)?;
    }
    let result =
        crate::collection::rename_item(&loaded.path, &source_path, &name, source.as_deref())
            .map_err(|error| error.to_string())?;
    Ok(mutation_response(&loaded.path, result.path))
}

#[tauri::command]
pub fn get_item_source(
    collection_root: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<ItemSourceResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let item = crate::collection::resolve_item_path(&loaded.path, &path)
        .map_err(|error| error.to_string())?;
    let metadata = if item.is_dir() {
        ["folder.yml", "folder.yaml"]
            .iter()
            .map(|name| item.join(name))
            .find(|candidate| candidate.is_file())
    } else {
        Some(item)
    };
    let source = metadata
        .map(|path| {
            std::fs::read_to_string(&path)
                .map_err(|error| format!("failed to read {}: {error}", path.display()))
        })
        .transpose()?;
    Ok(ItemSourceResponse { source })
}

#[tauri::command]
pub fn delete_item(
    collection_root: String,
    path: String,
    #[allow(unused_variables)] kind: Option<String>,
    state: State<'_, AppState>,
) -> Result<CollectionMutationResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let absolute_path = crate::collection::resolve_item_path(&loaded.path, &path)
        .map_err(|error| error.to_string())?;
    let response = mutation_response(&loaded.path, absolute_path);
    crate::collection::delete_item(&loaded.path, &path).map_err(|error| error.to_string())?;
    Ok(response)
}

#[tauri::command]
pub fn reload_collection(
    collection_root: String,
    state: State<'_, AppState>,
) -> Result<CollectionView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let fresh = reload_loaded_collection(&loaded)?;
    Ok(collection_view_with_name(
        &fresh,
        Some(&loaded.display_name),
    ))
}

#[tauri::command]
pub fn open_terminal(path: String) -> Result<(), String> {
    let path = std::fs::canonicalize(&path)
        .map_err(|error| format!("failed to resolve terminal path `{path}`: {error}"))?;
    if !path.is_dir() {
        return Err(format!(
            "terminal path `{}` is not a directory",
            path.display()
        ));
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.args(["-a", "Terminal"]);
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = std::process::Command::new("x-terminal-emulator");
    command.arg(path);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("failed to open terminal: {error}"))
}

fn request_template(name: &str, method: Option<&str>, url: Option<&str>) -> String {
    let value = json!({
        "info": { "name": name, "type": "http" },
        "http": {
            "method": method.filter(|value| !value.trim().is_empty()).unwrap_or("GET"),
            "url": url.filter(|value| !value.trim().is_empty()).unwrap_or("https://example.com"),
        },
    });
    serde_yaml_ng::to_string(&value).unwrap_or_else(|_| {
        "info:\n  name: Request\n  type: http\nhttp:\n  method: GET\n  url: https://example.com\n".to_string()
    })
}

fn relative_item_path(root: &std::path::Path, path: &std::path::Path) -> Result<String, String> {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .map_err(|_| format!("item `{}` is outside the collection root", path.display()))
}

fn validate_request_source_for_bridge(source: &str) -> Result<(), String> {
    let value: Value = serde_yaml_ng::from_str(source).map_err(|error| error.to_string())?;
    if value.is_object() {
        Ok(())
    } else {
        Err("request YAML must be a mapping".to_string())
    }
}

fn mutation_response(root: &std::path::Path, path: PathBuf) -> CollectionMutationResponse {
    let request_id = if path.is_file() {
        path.strip_prefix(root).ok().and_then(|relative| {
            let value = relative.to_string_lossy().replace('\\', "/");
            value
                .strip_suffix(".yaml")
                .or_else(|| value.strip_suffix(".yml"))
                .map(str::to_string)
        })
    } else {
        None
    };
    CollectionMutationResponse {
        path: path.display().to_string(),
        request_id,
    }
}

fn reload_loaded_collection(loaded: &Loaded) -> Result<Collection, String> {
    let mut fresh =
        crate::collection::reload_collection(&loaded.path).map_err(|error| error.to_string())?;
    fresh.environments = loaded
        .shared_environments
        .read()
        .map_err(|_| "workspace environment state lock poisoned".to_string())?
        .clone();
    {
        let mut collection = loaded
            .collection
            .write()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        *collection = fresh.clone();
    }
    let schedulers = loaded
        .schedulers
        .lock()
        .map_err(|_| "scheduler state lock poisoned".to_string())?
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for scheduler in schedulers {
        scheduler.replace_collection(&fresh);
    }
    Ok(fresh)
}

#[tauri::command]
pub async fn save_environment(
    collection_root: String,
    environment: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    tokio::task::spawn_blocking(move || {
        let environment_record = {
            let collection = loaded
                .collection
                .read()
                .map_err(|_| "collection state lock poisoned".to_string())?;
            collection
                .environments
                .iter()
                .find(|candidate| candidate.name == environment)
                .cloned()
                .ok_or_else(|| format!("environment `{environment}` was not found"))?
        };
        let key = format!("{}::{}", loaded.path.display(), environment);
        let scheduler = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?
            .get(&key)
            .cloned()
            .ok_or_else(|| "environment has not been used yet".to_string())?;
        let context = scheduler
            .environment_state(&key)
            .ok_or_else(|| "environment has no variables to save".to_string())?;

        let mut values = BTreeMap::new();
        for (name, value) in &context.environment_private {
            values.insert(name.clone(), value.clone());
        }
        for (name, value) in &context.environment_session {
            values.insert(name.clone(), value.clone());
        }
        let secret_names: Vec<String> = environment_record
            .variables
            .iter()
            .filter(|variable| variable.secret)
            .map(|variable| variable.name.clone())
            .collect();
        loaded.private.save(&environment, &values, &secret_names)
    })
    .await
    .map_err(|_| "failed to join environment save task".to_string())?
}

#[tauri::command]
pub fn refresh_request(
    collection_root: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<RequestView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let fresh = reload_loaded_collection(&loaded)?;
    let request = fresh
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?;
    Ok(request_view(request))
}

#[tauri::command]
pub fn get_request(
    collection_root: String,
    request_id: String,
    state: State<'_, AppState>,
) -> Result<RequestView, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let collection = loaded
        .collection
        .read()
        .map_err(|_| "collection state lock poisoned".to_string())?;
    let request = collection
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?;
    Ok(request_view(request))
}

#[tauri::command]
pub async fn get_variables(
    collection_root: String,
    request_id: String,
    environment: String,
    state: State<'_, AppState>,
) -> Result<Vec<VariableValueView>, String> {
    let runtime = state.workspace()?;
    tokio::task::spawn_blocking(move || {
        let loaded = runtime.collection(&collection_root)?;
        let collection = loaded
            .collection
            .read()
            .map_err(|_| "collection state lock poisoned".to_string())?;
        let environment_record = if environment.is_empty() {
            None
        } else {
            Some(
                collection
                    .environments
                    .iter()
                    .find(|candidate| candidate.name == environment)
                    .cloned()
                    .ok_or_else(|| format!("environment `{environment}` was not found"))?,
            )
        };
        let request = collection
            .resolve_request(&request_id)
            .map_err(|error| error.to_string())?;
        let mut variables =
            VariableContext::from_collection(&collection, environment_record.as_ref(), request);
        let secret_names: Vec<String> = environment_record
            .as_ref()
            .map(|environment| {
                environment
                    .variables
                    .iter()
                    .filter(|variable| variable.secret)
                    .map(|variable| variable.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        if !environment.is_empty() {
            let saved = loaded.private.load(&environment, &secret_names)?;
            for (name, value) in saved {
                variables.environment_private.insert(name, value);
            }
        }
        let key = format!("{}::{}", loaded.path.display(), environment);
        let session = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?
            .get(&key)
            .cloned()
            .and_then(|scheduler| scheduler.environment_state(&key));
        if let Some(session) = session {
            variables.environment_session = session.environment_session;
            variables.environment_private = session.environment_private;
        }

        Ok(variable_value_views(&variables, &secret_names))
    })
    .await
    .map_err(|_| "failed to join variable resolution task".to_string())?
}

fn variable_value_views(
    variables: &VariableContext,
    secret_names: &[String],
) -> Vec<VariableValueView> {
    variables
        .entries()
        .into_iter()
        .map(|entry| {
            let secret = secret_names.iter().any(|name| name.as_str() == entry.name);
            let value = if secret {
                None
            } else {
                Some(match variables.resolve_value(entry.name) {
                    Ok(value) => value_to_string(&value),
                    Err(_) => value_to_string(entry.value),
                })
            };
            VariableValueView {
                name: entry.name.to_string(),
                value,
                source: entry.source.as_str().to_string(),
                secret,
            }
        })
        .collect()
}

#[tauri::command]
pub async fn send_request(
    collection_root: String,
    draft: RequestDraftInput,
    environment: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<SendResponse, String> {
    let loaded = state.workspace()?.collection(&collection_root)?;
    let mut fresh =
        crate::collection::load_collection(&loaded.path).map_err(|error| error.to_string())?;
    fresh.environments = loaded
        .shared_environments
        .read()
        .map_err(|_| "workspace environment state lock poisoned".to_string())?
        .clone();
    let environment_record = if environment.is_empty() {
        None
    } else {
        Some(
            fresh
                .environments
                .iter()
                .find(|candidate| candidate.name == environment)
                .cloned()
                .ok_or_else(|| format!("environment `{environment}` was not found"))?,
        )
    };

    let request_id = draft.id.clone();
    let base = fresh
        .resolve_request(&request_id)
        .map_err(|error| error.to_string())?
        .clone();
    if base.status == RequestStatus::Blocked {
        let details = base
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.blocks_execution)
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "request is blocked by unsupported configuration: {details}"
        ));
    }
    let body = match draft.body_type.as_deref() {
        None | Some("") | Some("none") => None,
        Some("json" | "text") => Some(json!({
            "type": draft.body_type,
            "data": draft.body_data.clone().unwrap_or_default(),
        })),
        Some(kind @ ("form-urlencoded" | "multipart-form" | "file")) => {
            let source = draft.body_data.clone().unwrap_or_default();
            let data: Value = serde_json::from_str(&source)
                .map_err(|error| format!("请求体 JSON 无效: {error}"))?;
            Some(json!({ "type": kind, "data": data }))
        }
        Some(other) => Some(json!({
            "type": other,
            "data": draft.body_data.clone().unwrap_or_default(),
        })),
    };
    let mut scripts = Vec::new();
    if let Some(code) = draft.before_script.filter(|code| !code.trim().is_empty()) {
        scripts.push(Script {
            stage: ScriptStage::BeforeRequest,
            code,
        });
    }
    if let Some(code) = draft.after_script.filter(|code| !code.trim().is_empty()) {
        scripts.push(Script {
            stage: ScriptStage::AfterResponse,
            code,
        });
    }
    let inherited_header_count = base.headers.len().saturating_sub(base.own_headers.len());
    let (headers, own_headers) =
        merge_draft_headers(&base.headers[..inherited_header_count], &draft.headers);
    let inherited_variable_count = base
        .variables
        .len()
        .saturating_sub(base.own_variables.len());
    let (variables, own_variables) = merge_draft_variables(
        &base.variables[..inherited_variable_count],
        &draft.variables,
    );
    let request = Request {
        id: request_id.clone(),
        name: if draft.name.is_empty() {
            base.name.clone()
        } else {
            draft.name.clone()
        },
        path: base.path.clone(),
        method: Some(draft.method.clone()),
        url: Some(draft.url.clone()),
        headers,
        own_headers,
        params: draft
            .params
            .iter()
            .map(|param| Param {
                name: param.name.clone(),
                value: param.value.clone(),
                kind: Some("query".to_string()),
                disabled: param.disabled,
            })
            .collect(),
        body,
        auth: draft.auth.clone(),
        settings: draft.settings.clone(),
        variables,
        own_variables,
        scripts,
        status: RequestStatus::Executable,
        diagnostics: Vec::new(),
        raw: base.raw.clone(),
        source: base.source.clone(),
        source_hash: base.source_hash.clone(),
    };
    let mut variables =
        VariableContext::from_collection(&fresh, environment_record.as_ref(), &request);
    let secret_names: Vec<String> = environment_record
        .as_ref()
        .map(|environment| {
            environment
                .variables
                .iter()
                .filter(|variable| variable.secret)
                .map(|variable| variable.name.clone())
                .collect()
        })
        .unwrap_or_default();
    if !environment.is_empty() {
        let saved = loaded.private.load(&environment, &secret_names)?;
        for (name, value) in saved {
            variables.environment_private.insert(name, value);
        }
    }
    let initial_redactions = redactions_for(&secret_names, &variables);
    let key = format!("{}::{}", loaded.path.display(), environment);

    let scheduler = {
        let mut schedulers = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?;
        if !schedulers.contains_key(&key) {
            let executor = Executor::new(
                fresh.clone(),
                environment_record.clone(),
                ScriptOptions::default(),
                tokio::runtime::Handle::current(),
            )
            .map_err(|error| error.to_string())?;
            schedulers.insert(
                key.clone(),
                ExecutionScheduler::with_semaphore(executor, loaded.active.clone()),
            );
        }
        schedulers
            .get(&key)
            .cloned()
            .ok_or_else(|| "scheduler was not created".to_string())?
    };

    scheduler.replace_context(&fresh, environment_record);
    scheduler.ensure_environment_state(key.clone(), variables.clone());
    let handle = scheduler
        .submit_request_stateful(key, request, variables)
        .map_err(|error| error.to_string())?;
    let execution_id = handle.id;
    let cancel = handle.cancel_token();
    loaded
        .executions
        .lock()
        .map_err(|_| "execution state lock poisoned".to_string())?
        .insert(execution_id, cancel);

    let app_handle = app.clone();
    let loaded_for_task = loaded.clone();
    let secret_names_for_task = secret_names.clone();
    tauri::async_runtime::spawn(async move {
        let result = handle.wait().await;
        let mut redactions = initial_redactions;
        if let Some(variables) = result_variables(&result) {
            redactions.extend(redactions_for(&secret_names_for_task, variables));
        }
        redactions.sort();
        redactions.dedup();
        let event = execution_event(execution_id, &request_id, result, &redactions);
        let _ = app_handle.emit("execution-event", event);
        if let Ok(mut executions) = loaded_for_task.executions.lock() {
            executions.remove(&execution_id);
        }
    });

    Ok(SendResponse { execution_id })
}

#[tauri::command]
pub fn cancel_execution(execution_id: u64, state: State<'_, AppState>) -> Result<bool, String> {
    let workspace = state.workspace()?;
    for loaded in &workspace.collections {
        let cancel = loaded
            .executions
            .lock()
            .map_err(|_| "execution state lock poisoned".to_string())?
            .get(&execution_id)
            .cloned();
        if let Some(cancel) = cancel {
            cancel.cancel();
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
pub fn get_history(state: State<'_, AppState>) -> Result<Vec<HistoryView>, String> {
    let workspace = state.workspace()?;
    let mut history = Vec::new();
    for loaded in &workspace.collections {
        let schedulers = loaded
            .schedulers
            .lock()
            .map_err(|_| "scheduler state lock poisoned".to_string())?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for scheduler in schedulers {
            let logs = scheduler.logs();
            let logs = logs
                .lock()
                .map_err(|_| "log state lock poisoned".to_string())?;
            for entry in logs.history() {
                history.push(HistoryView {
                    chain_id: entry.chain_id,
                    request_id: entry.request_id.clone(),
                    key: entry.key.clone(),
                    status: history_status(entry.status),
                    log_count: entry.log_count,
                    duration_ms: entry.duration_ms,
                });
            }
        }
    }
    history.sort_by_key(|entry| entry.chain_id);
    Ok(history)
}

fn collection_view_with_name(
    collection: &Collection,
    display_name: Option<&str>,
) -> CollectionView {
    let root_file = crate::collection::collection_root_file(&collection.root);
    let source = root_file
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let hash = root_file
        .as_ref()
        .and_then(|path| crate::collection::request_file_hash(path).ok())
        .unwrap_or_default();
    CollectionView {
        name: display_name
            .map(str::to_string)
            .or_else(|| collection.info.name.clone()),
        version: collection.info.version.clone(),
        root: collection.root.display().to_string(),
        root_file: root_file
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        source,
        hash,
        headers: collection
            .defaults
            .headers
            .iter()
            .map(header_view)
            .collect(),
        variables: collection
            .defaults
            .variables
            .iter()
            .map(variable_view)
            .collect(),
        auth: collection.defaults.auth.clone(),
        settings: collection.defaults.settings.clone(),
        environments: collection
            .environments
            .iter()
            .map(environment_view)
            .collect(),
        scripts: collection
            .defaults
            .scripts
            .iter()
            .map(script_view)
            .collect(),
        items: collection
            .items
            .iter()
            .map(|item| item_view(collection, item))
            .collect(),
        diagnostics: collection
            .diagnostics()
            .iter()
            .map(diagnostic_view)
            .collect(),
    }
}

fn postman_document(collection: &Collection) -> (Value, Vec<String>) {
    let mut warnings = BTreeSet::new();
    let items = collection
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            postman_item(collection, item, &format!("item[{index}]"), &mut warnings)
        })
        .collect::<Vec<_>>();
    let mut document = json!({
        "info": {
            "name": collection
                .info
                .name
                .clone()
                .unwrap_or_else(|| "Exported Collection".to_string()),
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": items,
    });

    if let Some(auth) = postman_auth(
        collection.defaults.auth.as_ref(),
        "collection.request.auth",
        &mut warnings,
    ) {
        document["auth"] = auth;
    }
    let variables = collection
        .defaults
        .variables
        .iter()
        .map(|variable| {
            let mut value = serde_json::Map::new();
            value.insert("key".to_string(), Value::String(variable.name.clone()));
            if let Some(variable_value) = &variable.value {
                value.insert("value".to_string(), variable_value.clone());
            }
            if variable.disabled {
                value.insert("disabled".to_string(), Value::Bool(true));
            }
            Value::Object(value)
        })
        .collect::<Vec<_>>();
    if !variables.is_empty() {
        document["variable"] = Value::Array(variables);
    }
    (document, warnings.into_iter().collect())
}

fn postman_item(
    collection: &Collection,
    item: &Item,
    path: &str,
    warnings: &mut BTreeSet<String>,
) -> Option<Value> {
    match item {
        Item::Folder(folder) => {
            let children = folder
                .items
                .iter()
                .enumerate()
                .filter_map(|(index, child)| {
                    postman_item(
                        collection,
                        child,
                        &format!("{path}.items[{index}]"),
                        warnings,
                    )
                })
                .collect::<Vec<_>>();
            Some(json!({ "name": folder.name, "item": children }))
        }
        Item::Request(reference) => {
            let Some(request) = collection.requests.get(&reference.id) else {
                warnings.insert(format!("请求 {} 不存在，已跳过", reference.id));
                return None;
            };
            Some(postman_request(
                request,
                &format!("{path}.request({})", reference.id),
                warnings,
            ))
        }
        Item::Unsupported(unsupported) => {
            warnings.insert(format!(
                "忽略不支持的项目 {}: {}",
                unsupported.path.display(),
                unsupported.reason
            ));
            None
        }
    }
}

fn postman_request(request: &Request, path: &str, warnings: &mut BTreeSet<String>) -> Value {
    for diagnostic in &request.diagnostics {
        warnings.insert(format!(
            "{}: {}",
            diagnostic.path.display(),
            diagnostic.message
        ));
    }

    let mut request_value = serde_json::Map::new();
    request_value.insert(
        "method".to_string(),
        Value::String(request.method.clone().unwrap_or_else(|| "GET".to_string())),
    );
    let headers = request
        .headers
        .iter()
        .map(|header| {
            let mut value = serde_json::Map::new();
            value.insert("key".to_string(), Value::String(header.name.clone()));
            value.insert("value".to_string(), Value::String(header.value.clone()));
            if header.disabled {
                value.insert("disabled".to_string(), Value::Bool(true));
            }
            Value::Object(value)
        })
        .collect::<Vec<_>>();
    if !headers.is_empty() {
        request_value.insert("header".to_string(), Value::Array(headers));
    }

    let mut url = serde_json::Map::new();
    url.insert(
        "raw".to_string(),
        Value::String(request.url.clone().unwrap_or_default()),
    );
    let query = request
        .params
        .iter()
        .filter_map(|param| {
            if param.kind.as_deref().is_some_and(|kind| kind != "query") {
                warnings.insert(format!("忽略不支持的参数 {path}.params.{}", param.name));
                return None;
            }
            let mut value = serde_json::Map::new();
            value.insert("key".to_string(), Value::String(param.name.clone()));
            value.insert("value".to_string(), Value::String(param.value.clone()));
            if param.disabled {
                value.insert("disabled".to_string(), Value::Bool(true));
            }
            Some(Value::Object(value))
        })
        .collect::<Vec<_>>();
    if !query.is_empty() {
        url.insert("query".to_string(), Value::Array(query));
    }
    request_value.insert("url".to_string(), Value::Object(url));

    if let Some(body) = &request.body {
        match (body.get("type").and_then(Value::as_str), body.get("data")) {
            (Some(kind @ ("json" | "text" | "xml" | "sparql")), Some(data)) => {
                let raw = data.as_str().unwrap_or_default();
                request_value.insert(
                    "body".to_string(),
                    json!({
                        "mode": "raw",
                        "raw": raw,
                        "options": { "raw": { "language": kind } }
                    }),
                );
            }
            (Some(kind), _) => {
                warnings.insert(format!("忽略不支持的请求体类型 {path}.body.type={kind}"));
            }
            _ => {
                warnings.insert(format!("忽略无效请求体 {path}.body"));
            }
        }
    }

    let auth = request.auth.as_ref();
    if let Some(auth) = postman_auth(auth, &format!("{path}.auth"), warnings) {
        request_value.insert("auth".to_string(), auth);
    }
    json!({
        "name": request.name,
        "request": Value::Object(request_value),
    })
}

fn postman_auth(
    auth: Option<&Value>,
    path: &str,
    warnings: &mut BTreeSet<String>,
) -> Option<Value> {
    let auth = auth?;
    let object = auth.as_object()?;
    match object.get("type").and_then(Value::as_str) {
        Some("basic") => {
            let mut parameters = Vec::new();
            for key in ["username", "password"] {
                if let Some(value) = object.get(key) {
                    parameters.push(json!({ "key": key, "value": value }));
                }
            }
            Some(json!({ "type": "basic", "basic": parameters }))
        }
        Some("bearer") => Some(json!({
            "type": "bearer",
            "bearer": object
                .get("token")
                .map(|token| vec![json!({ "key": "token", "value": token })])
                .unwrap_or_default()
        })),
        Some("inherit") => None,
        Some(kind) => {
            warnings.insert(format!("忽略不支持的认证类型 {path}.type={kind}"));
            None
        }
        None => {
            warnings.insert(format!("忽略无效认证 {path}"));
            None
        }
    }
}

fn environment_view(environment: &Environment) -> EnvironmentView {
    EnvironmentView {
        name: environment.name.clone(),
        path: environment.path.display().to_string(),
        source: crate::workspace::redacted_environment_source(environment),
        hash: environment.source_hash.clone(),
        variables: environment
            .variables
            .iter()
            .map(|variable| {
                let mut view = variable_view(variable);
                if view.secret {
                    view.value = None;
                }
                view
            })
            .collect(),
    }
}

fn item_view(collection: &Collection, item: &Item) -> ItemView {
    match item {
        Item::Folder(folder) => ItemView {
            kind: "folder".to_string(),
            id: None,
            name: folder.name.clone(),
            path: folder.relative_path.clone(),
            method: None,
            url: None,
            status: None,
            reason: None,
            children: folder
                .items
                .iter()
                .map(|child| item_view(collection, child))
                .collect(),
        },
        Item::Request(reference) => {
            let request = collection.requests.get(&reference.id);
            let status = request
                .map(|request| request_status(request.status))
                .unwrap_or("blocked")
                .to_string();
            let method = request.and_then(|request| request.method.clone());
            let url = request.and_then(|request| request.url.clone());
            ItemView {
                kind: "request".to_string(),
                id: Some(reference.id.clone()),
                name: reference.name.clone(),
                path: reference.path.display().to_string(),
                method,
                url,
                status: Some(status),
                reason: None,
                children: Vec::new(),
            }
        }
        Item::Unsupported(item) => ItemView {
            kind: "unsupported".to_string(),
            id: None,
            name: item.name.clone(),
            path: item.path.display().to_string(),
            method: None,
            url: None,
            status: Some("blocked".to_string()),
            reason: Some(item.reason.clone()),
            children: Vec::new(),
        },
    }
}

fn merge_draft_headers(inherited: &[Header], draft: &[HeaderInput]) -> (Vec<Header>, Vec<Header>) {
    let own_headers: Vec<Header> = draft
        .iter()
        .map(|header| Header {
            name: header.name.clone(),
            value: header.value.clone(),
            disabled: header.disabled,
        })
        .collect();
    let mut headers = inherited.to_vec();
    headers.extend(own_headers.iter().cloned());
    (headers, own_headers)
}

fn merge_draft_variables(
    inherited: &[Variable],
    draft: &[VariableInput],
) -> (Vec<Variable>, Vec<Variable>) {
    let own_variables: Vec<Variable> = draft
        .iter()
        .map(|variable| Variable {
            name: variable.name.clone(),
            value: variable.value.clone(),
            value_type: variable.value_type.clone(),
            disabled: variable.disabled,
            secret: variable.secret,
        })
        .collect();
    let mut variables = inherited.to_vec();
    variables.extend(own_variables.iter().cloned());
    (variables, own_variables)
}

fn request_view(request: &Request) -> RequestView {
    RequestView {
        id: request.id.clone(),
        name: request.name.clone(),
        path: request.path.display().to_string(),
        method: request.method.clone(),
        url: request.url.clone(),
        headers: request.headers.iter().map(header_view).collect(),
        own_headers: request.own_headers.iter().map(header_view).collect(),
        params: request.params.iter().map(param_view).collect(),
        body: request.body.clone(),
        auth: request.auth.clone(),
        settings: request.settings.clone(),
        variables: request.variables.iter().map(variable_view).collect(),
        own_variables: request.own_variables.iter().map(variable_view).collect(),
        scripts: request.scripts.iter().map(script_view).collect(),
        status: request_status(request.status).to_string(),
        diagnostics: request.diagnostics.iter().map(diagnostic_view).collect(),
        raw: request.raw.clone(),
        source: request.source.clone(),
        hash: request.source_hash.clone(),
    }
}

fn header_view(header: &Header) -> HeaderView {
    HeaderView {
        name: header.name.clone(),
        value: header.value.clone(),
        disabled: header.disabled,
    }
}

fn param_view(param: &Param) -> ParamView {
    ParamView {
        name: param.name.clone(),
        value: param.value.clone(),
        kind: param.kind.clone(),
        disabled: param.disabled,
    }
}

fn variable_view(variable: &Variable) -> VariableView {
    VariableView {
        name: variable.name.clone(),
        value: variable.value.clone(),
        value_type: variable.value_type.clone(),
        disabled: variable.disabled,
        secret: variable.secret,
    }
}

fn script_view(script: &Script) -> ScriptView {
    ScriptView {
        stage: script_stage(script.stage.clone()),
        code: script.code.clone(),
    }
}

fn diagnostic_view(diagnostic: &Diagnostic) -> DiagnosticView {
    DiagnosticView {
        path: diagnostic.path.display().to_string(),
        field: diagnostic.field.clone(),
        kind: format!("{:?}", diagnostic.kind),
        message: diagnostic.message.clone(),
        blocks_execution: diagnostic.blocks_execution,
    }
}

fn request_status(status: RequestStatus) -> &'static str {
    match status {
        RequestStatus::Executable => "executable",
        RequestStatus::Blocked => "blocked",
    }
}

fn script_stage(stage: ScriptStage) -> String {
    match stage {
        ScriptStage::BeforeRequest => "before-request".to_string(),
        ScriptStage::AfterResponse => "after-response".to_string(),
        ScriptStage::Unsupported(stage) => stage,
    }
}

fn history_status(status: HistoryStatus) -> String {
    match status {
        HistoryStatus::Finished => "finished",
        HistoryStatus::Failed => "failed",
        HistoryStatus::Cancelled => "cancelled",
    }
    .to_string()
}

fn log_view(log: &ScriptLog, secrets: &[String]) -> LogView {
    LogView {
        level: format!("{:?}", log.level).to_lowercase(),
        message: redact(&log.message, secrets),
        timestamp_millis: log.timestamp_millis,
    }
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut redacted = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            redacted = redacted.replace(secret, "***");
        }
    }
    redacted
}

fn redactions_for(secret_names: &[String], variables: &VariableContext) -> Vec<String> {
    secret_names
        .iter()
        .flat_map(|name| {
            [
                &variables.environment_session,
                &variables.environment_private,
                &variables.environment_file,
                &variables.request_file,
                &variables.collection_defaults,
            ]
            .into_iter()
            .filter_map(|layer| layer.get(name))
            .map(value_to_string)
        })
        .collect()
}

fn result_variables(result: &Result<ExecutionResult, ExecutionError>) -> Option<&VariableContext> {
    match result {
        Ok(execution) => Some(&execution.variables),
        Err(ExecutionError::Script(failure)) => Some(&failure.outcome.variables),
        Err(ExecutionError::AfterScript { failure, .. }) => Some(&failure.outcome.variables),
        Err(ExecutionError::WithVariables { variables, .. }) => Some(variables.as_ref()),
        Err(_) => None,
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization" | "cookie" | "set-cookie" | "proxy-authorization"
    )
}

fn response_view(response: &crate::http::HttpResponse) -> ResponseView {
    const PREVIEW_LIMIT: usize = 2 * 1024 * 1024;
    let truncated = response.truncated || response.body.len() > PREVIEW_LIMIT;
    let preview = if response.body.len() > PREVIEW_LIMIT {
        &response.body[..PREVIEW_LIMIT]
    } else {
        &response.body
    };
    ResponseView {
        status: response.status,
        headers: response
            .headers
            .iter()
            .map(|(name, value)| {
                if sensitive_header(name) {
                    (name.clone(), "***".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect(),
        body: String::from_utf8_lossy(preview).to_string(),
        duration_ms: response.duration.as_millis() as u64,
        truncated,
        original_bytes: response.body.len(),
    }
}

fn execution_event(
    execution_id: u64,
    request_id: &str,
    result: Result<ExecutionResult, ExecutionError>,
    secrets: &[String],
) -> ExecutionEventView {
    match result {
        Ok(execution) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "finished".to_string(),
            logs: execution
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: Some(response_view(&execution.response)),
            error: None,
        },
        Err(ExecutionError::Script(failure)) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: failure
                .outcome
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: None,
            error: Some(redact(&failure.message, secrets)),
        },
        Err(ExecutionError::AfterScript { failure, response }) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: failure
                .outcome
                .logs
                .iter()
                .map(|log| log_view(log, secrets))
                .collect(),
            response: Some(response_view(&response)),
            error: Some(redact(&failure.message, secrets)),
        },
        Err(ExecutionError::Cancelled { response }) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "cancelled".to_string(),
            logs: Vec::new(),
            response: response.as_deref().map(response_view),
            error: None,
        },
        Err(error) => ExecutionEventView {
            execution_id,
            request_id: request_id.to_string(),
            status: "failed".to_string(),
            logs: Vec::new(),
            response: None,
            error: Some(redact(&error.to_string(), secrets)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn write_collection(parent: &Path, name: &str) -> PathBuf {
        let root = parent.join(name);
        fs::create_dir_all(&root).expect("create collection dir");
        fs::write(
            root.join("opencollection.yml"),
            format!("opencollection: 1.0.0\ninfo:\n  name: {name}\n"),
        )
        .expect("write root file");
        root
    }

    fn header(name: &str, value: &str) -> Header {
        Header {
            name: name.to_string(),
            value: value.to_string(),
            disabled: false,
        }
    }

    #[test]
    fn draft_headers_replace_only_the_request_owned_part() {
        let inherited = vec![header("X-Folder", "folder")];
        let draft = vec![HeaderInput {
            name: "X-Request".to_string(),
            value: "new".to_string(),
            disabled: true,
        }];

        let (headers, own) = merge_draft_headers(&inherited, &draft);

        assert_eq!(
            headers
                .iter()
                .map(|header| header.name.as_str())
                .collect::<Vec<_>>(),
            vec!["X-Folder", "X-Request"]
        );
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].name, "X-Request");
        assert!(own[0].disabled);
    }

    #[test]
    fn draft_variables_replace_only_the_request_owned_part() {
        let inherited = vec![Variable {
            name: "folderVar".to_string(),
            value: Some(Value::String("folder".to_string())),
            value_type: Some("string".to_string()),
            disabled: false,
            secret: false,
        }];
        let draft = vec![VariableInput {
            name: "requestVar".to_string(),
            value: Some(Value::Number(2.into())),
            value_type: Some("number".to_string()),
            disabled: false,
            secret: false,
        }];

        let (variables, own) = merge_draft_variables(&inherited, &draft);

        assert_eq!(
            variables
                .iter()
                .map(|variable| variable.name.as_str())
                .collect::<Vec<_>>(),
            vec!["folderVar", "requestVar"]
        );
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].value, Some(Value::Number(2.into())));
    }

    #[test]
    fn workspace_loading_isolates_broken_collections() {
        let directory = tempfile::tempdir().expect("tempdir");
        let app_data = directory.path().join("app-data");
        fs::create_dir_all(&app_data).expect("app data");
        write_collection(directory.path(), "Alpha");
        write_collection(directory.path(), "Beta");
        let broken = directory.path().join("Broken");
        fs::create_dir_all(&broken).expect("broken dir");
        fs::write(broken.join("opencollection.yml"), "info: [").expect("broken root");

        let workspace = crate::workspace::Workspace::open(directory.path()).expect("workspace");
        let (loaded, failures, _) = load_workspace(&workspace, &app_data);

        assert_eq!(loaded.len(), 2);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].path.ends_with("Broken"));
        let names: Vec<String> = loaded
            .iter()
            .map(|entry| {
                entry
                    .collection
                    .read()
                    .expect("collection lock")
                    .info
                    .name
                    .clone()
                    .unwrap()
            })
            .collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);
        assert!(loaded.iter().all(|entry| entry.path.is_absolute()));
    }

    #[test]
    fn workspace_manifest_loading_preserves_manifest_member_failures() {
        let directory = tempfile::tempdir().expect("tempdir");
        let app_data = directory.path().join("app-data");
        fs::create_dir_all(&app_data).expect("app data");
        let root = directory.path().join("workspace");
        fs::create_dir(&root).expect("workspace dir");
        write_collection(&root, "valid");
        let manifest = crate::workspace::WorkspaceManifest {
            opencollection: "1.0.0".to_string(),
            info: crate::workspace::WorkspaceInfo {
                name: "Workspace".to_string(),
                kind: "workspace".to_string(),
            },
            collections: vec![
                crate::workspace::WorkspaceCollection {
                    name: "Valid".to_string(),
                    path: "valid".to_string(),
                },
                crate::workspace::WorkspaceCollection {
                    name: "Missing".to_string(),
                    path: "missing".to_string(),
                },
            ],
        };
        fs::write(
            root.join("workspace.yml"),
            serde_yaml_ng::to_string(&manifest).expect("manifest source"),
        )
        .expect("workspace manifest");

        let workspace = crate::workspace::Workspace::open(&root).expect("open workspace");
        let (loaded, failures, _) = load_workspace(&workspace, &app_data);

        assert_eq!(loaded.len(), 1);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].path.ends_with("missing"));
    }

    #[test]
    fn recent_workspace_view_marks_missing_paths_without_touching_them() {
        let directory = tempfile::tempdir().expect("tempdir");
        let existing = directory.path().join("existing");
        fs::create_dir(&existing).expect("existing workspace");
        let state = crate::recent::RecentWorkspaces {
            active_path: Some(existing.display().to_string()),
            workspaces: vec![
                RecentWorkspace {
                    name: "Existing".to_string(),
                    active_environment: String::new(),
                    path: existing.display().to_string(),
                    environments: BTreeMap::new(),
                    tabs: Vec::new(),
                    active_tab: None,
                },
                RecentWorkspace {
                    name: "Missing".to_string(),
                    active_environment: String::new(),
                    path: directory.path().join("missing").display().to_string(),
                    environments: BTreeMap::new(),
                    tabs: Vec::new(),
                    active_tab: None,
                },
            ],
        };

        let view = recent_workspaces_view(state);

        assert_eq!(view.active_path, Some(existing.display().to_string()));
        assert!(view.workspaces[0].exists);
        assert!(!view.workspaces[1].exists);
        assert!(!directory.path().join("missing").exists());
    }

    #[test]
    fn collection_tree_rows_include_request_methods() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = write_collection(directory.path(), "Demo");
        fs::create_dir_all(root.join("dealers")).expect("folder dir");
        fs::write(
            root.join("dealers/folder.yml"),
            "info:\n  name: Dealers\n  type: folder\n",
        )
        .expect("write folder");
        fs::write(
            root.join("dealers/list.yml"),
            "info:\n  name: List dealers\n  type: http\nhttp:\n  method: GET\n  url: http://127.0.0.1:8080/dealers\n",
        )
        .expect("write request");

        let collection = crate::collection::load_collection(&root).expect("load collection");
        let view = collection_view_with_name(&collection, None);

        fn find<'a>(items: &'a [ItemView], name: &str) -> Option<&'a ItemView> {
            for item in items {
                if item.name == name {
                    return Some(item);
                }
                if let Some(found) = find(&item.children, name) {
                    return Some(found);
                }
            }
            None
        }

        let row = find(&view.items, "List dealers").expect("request row should exist");
        assert_eq!(row.method.as_deref(), Some("GET"));
        assert_eq!(row.url.as_deref(), Some("http://127.0.0.1:8080/dealers"));
        assert_eq!(row.kind, "request");
        let folder = find(&view.items, "Dealers").expect("folder row should exist");
        assert_eq!(folder.method, None);
    }

    #[test]
    fn collection_view_exposes_collection_level_scripts() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = write_collection(directory.path(), "Demo");
        fs::write(
            root.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Demo\nrequest:\n  scripts:\n    - type: before-request\n      code: console.log('collection pre')\n    - type: after-response\n      code: console.log('collection post')\n",
        )
        .expect("write collection scripts");

        let collection = crate::collection::load_collection(&root).expect("load collection");
        let view = collection_view_with_name(&collection, None);

        assert_eq!(view.scripts.len(), 2);
        assert_eq!(view.scripts[0].stage, "before-request");
        assert_eq!(view.scripts[1].stage, "after-response");
        assert!(view.scripts[0].code.contains("collection pre"));
        assert!(view.root_file.ends_with("opencollection.yml"));
        assert!(view.source.contains("collection pre"));
        assert!(!view.hash.is_empty());
    }

    #[test]
    fn postman_export_contains_http_request_parts_without_writing_a_file() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = write_collection(directory.path(), "Demo");
        fs::write(
            root.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Demo\nrequest:\n  auth:\n    type: basic\n    username: alice\n    password: secret\n",
        )
        .expect("write root");
        fs::create_dir_all(root.join("users")).expect("folder");
        fs::write(
            root.join("users/folder.yml"),
            "info:\n  name: Users\n  type: folder\n",
        )
        .expect("write folder");
        fs::write(
            root.join("users/list.yml"),
            "info:\n  name: List\n  type: http\nhttp:\n  method: POST\n  url: https://example.test/users\n  params:\n    - name: active\n      value: \"true\"\n      type: query\n  headers:\n    - name: Content-Type\n      value: application/json\n  body:\n    type: json\n    data: '{\"ok\":true}'\n",
        )
        .expect("write request");

        let collection = crate::collection::load_collection(&root).expect("load collection");
        let (document, warnings) = postman_document(&collection);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(document["info"]["name"], "Demo");
        assert_eq!(document["item"][0]["name"], "Users");
        assert_eq!(document["item"][0]["item"][0]["request"]["method"], "POST");
        assert_eq!(document["auth"]["type"], "basic");
        assert_eq!(
            document["item"][0]["item"][0]["request"]["url"]["query"][0]["key"],
            "active"
        );
        assert_eq!(
            document["item"][0]["item"][0]["request"]["body"]["raw"],
            "{\"ok\":true}"
        );
        assert!(root.join("users/list.yml").is_file());
    }

    #[test]
    fn variable_values_resolve_nested_names_and_mask_secrets() {
        let mut variables = VariableContext::default();
        variables.environment_file.insert(
            "base-url".to_string(),
            json!("https://gate.staging.porsche-preview.cn"),
        );
        variables
            .environment_file
            .insert("auth-url".to_string(), json!("https://auth.example"));
        variables
            .environment_file
            .insert("authorization".to_string(), json!("token-value"));
        variables
            .request_file
            .insert("endpoint".to_string(), json!("{{base-url}}/v1"));

        let values = variable_value_views(&variables, &["authorization".to_string()]);
        let by_name: BTreeMap<&str, &VariableValueView> = values
            .iter()
            .map(|value| (value.name.as_str(), value))
            .collect();

        assert_eq!(
            by_name["endpoint"].value.as_deref(),
            Some("https://gate.staging.porsche-preview.cn/v1")
        );
        assert_eq!(by_name["endpoint"].source, "request");
        assert_eq!(by_name["base-url"].source, "environment");
        assert_eq!(by_name["authorization"].value, None);
        assert!(by_name["authorization"].secret);
    }
}
