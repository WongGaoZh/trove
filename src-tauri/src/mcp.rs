//! Headless MCP configuration primitives.
//!
//! The protocol adapter will use this module to resolve only pre-authorized
//! workspace aliases. It deliberately does not read credentials or accept
//! arbitrary paths from a tool call.

mod access;
mod debug;
mod discovery;
mod history;
pub use debug::Overrides;
pub use discovery::SearchInput;
pub use history::{CompareInput, HistoryInput};
use serde_json::{Value, json};
mod redaction;
use access::Access;
use redaction::Redactions;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use yaml_edit::{Mapping as YamlMapping, ScalarValue as YamlScalar, YamlFile, YamlNode};

use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{ServerCapabilities, ServerConfig},
    schemars::JsonSchema,
    tool, tool_handler, tool_router,
};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct SharedWorkspace {
    pub path: PathBuf,
    #[serde(default)]
    pub edit: bool,
    #[serde(default)]
    pub run: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct McpConfig {
    pub workspaces: BTreeMap<String, PathBuf>,
}

impl McpConfig {
    pub fn resolve_workspace(&self, alias: &str) -> Result<PathBuf, McpConfigError> {
        let path = self
            .workspaces
            .get(alias)
            .ok_or_else(|| McpConfigError::UnknownWorkspace(alias.to_string()))?;
        let canonical =
            std::fs::canonicalize(path).map_err(|source| McpConfigError::WorkspaceUnavailable {
                alias: alias.to_string(),
                path: path.clone(),
                source: source.to_string(),
            })?;
        if !canonical.is_dir() {
            return Err(McpConfigError::WorkspaceUnavailable {
                alias: alias.to_string(),
                path: canonical,
                source: "workspace path is not a directory".to_string(),
            });
        }
        Ok(canonical)
    }

    pub fn validate(&self) -> Result<(), McpConfigError> {
        for alias in self.workspaces.keys() {
            if !valid_alias(alias) {
                return Err(McpConfigError::InvalidAlias(alias.clone()));
            }
        }
        Ok(())
    }

    pub fn prepare_workspaces(&self) -> Result<(), McpConfigError> {
        for alias in self.workspaces.keys() {
            let path = self.resolve_workspace(alias)?;
            crate::workspace::Workspace::open_existing(path).map_err(|error| {
                McpConfigError::WorkspaceUnavailable {
                    alias: alias.clone(),
                    path: self.workspaces[alias].clone(),
                    source: error.to_string(),
                }
            })?;
        }
        Ok(())
    }
}

fn valid_alias(alias: &str) -> bool {
    !alias.trim().is_empty() && !alias.contains(['/', '\\']) && !matches!(alias, "." | "..")
}

pub fn load_config(path: &Path) -> Result<McpConfig, McpConfigError> {
    let source = std::fs::read_to_string(path).map_err(|source| McpConfigError::Read {
        path: path.to_path_buf(),
        source: source.to_string(),
    })?;
    let config: McpConfig =
        serde_json::from_str(&source).map_err(|source| McpConfigError::Parse {
            path: path.to_path_buf(),
            source: source.to_string(),
        })?;
    config.validate()?;
    Ok(config)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpConfigError {
    Read {
        path: PathBuf,
        source: String,
    },
    Parse {
        path: PathBuf,
        source: String,
    },
    InvalidAlias(String),
    UnknownWorkspace(String),
    WorkspaceUnavailable {
        alias: String,
        path: PathBuf,
        source: String,
    },
}

impl std::fmt::Display for McpConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, source } => write!(
                formatter,
                "cannot read MCP config {}: {source}",
                path.display()
            ),
            Self::Parse { path, source } => write!(
                formatter,
                "cannot parse MCP config {}: {source}",
                path.display()
            ),
            Self::InvalidAlias(alias) => write!(formatter, "invalid workspace alias `{alias}`"),
            Self::UnknownWorkspace(alias) => write!(formatter, "unknown workspace alias `{alias}`"),
            Self::WorkspaceUnavailable {
                alias,
                path,
                source,
            } => {
                write!(
                    formatter,
                    "workspace `{alias}` at {} is unavailable: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for McpConfigError {}

#[derive(Debug, Clone)]
pub struct McpServer {
    pub config: McpConfig,
    config_path: Option<PathBuf>,
    history: history::History,
    pub tool_router: ToolRouter<Self>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct WorkspaceAliasInput {
    /// Configured Workspace alias.
    pub workspace: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunRequestInput {
    #[serde(default)]
    pub overrides: Overrides,
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
    /// Optional named environment. Empty means no environment.
    #[serde(default)]
    pub environment: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CollectionInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateRequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
    /// New URL template.
    pub url: Option<String>,
    /// New HTTP headers in OpenCollection format.
    pub headers: Option<serde_json::Value>,
    /// New query parameters in OpenCollection format.
    pub params: Option<serde_json::Value>,
    /// New request body in OpenCollection format.
    pub body: Option<serde_json::Value>,
    /// New request-level runtime scripts in OpenCollection format.
    pub scripts: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateRequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Parent folder path relative to the Collection root. Empty means the collection root.
    #[serde(default)]
    pub parent: Option<String>,
    /// Display name written into info.name.
    pub name: String,
    /// File name without extension. Defaults to `name`.
    #[serde(default)]
    pub filename: Option<String>,
    /// Optional HTTP method for the generated request template.
    #[serde(default)]
    pub method: Option<String>,
    /// Optional URL for the generated request template.
    #[serde(default)]
    pub url: Option<String>,
    /// Optional full request YAML source. When omitted a template is generated.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RenameRequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
    /// New request name; also becomes the file name.
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MoveRequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
    /// Target folder path relative to the Collection root. Empty means the collection root.
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CloneRequestInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Request path relative to the Collection root.
    pub request: String,
    /// New request name; also becomes the file name.
    pub name: String,
    /// Target folder path relative to the Collection root. Omit to clone beside the source.
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateFolderInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Parent folder path relative to the Collection root. Empty means the collection root.
    #[serde(default)]
    pub parent: Option<String>,
    /// New folder name.
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateCollectionInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection display name.
    pub name: String,
    /// Directory name under the Workspace root.
    pub folder_name: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateEnvironmentInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Environment name.
    pub name: String,
    /// Optional environment YAML source. Defaults to an empty variables list.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DeleteEnvironmentInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Environment name.
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SaveEnvironmentSourceInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Environment name.
    pub name: String,
    /// New environment YAML source.
    pub source: String,
    /// Optional expected file hash for conflict detection.
    #[serde(default)]
    pub expected_hash: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SaveFolderConfigInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// Folder path relative to the Collection root.
    pub path: String,
    /// New folder.yml YAML source.
    pub source: String,
    /// Optional expected file hash for conflict detection.
    #[serde(default)]
    pub expected_hash: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SaveCollectionSourceInput {
    /// Configured Workspace alias.
    pub workspace: String,
    /// Collection path relative to the Workspace root.
    pub collection: String,
    /// New opencollection.yml YAML source.
    pub source: String,
    /// Optional expected file hash for conflict detection.
    #[serde(default)]
    pub expected_hash: Option<String>,
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for McpServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        let ctx = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let response = match self.tool_router.call(ctx).await {
            Err(e) if e.code == rmcp::model::ErrorCode::INVALID_PARAMS => {
                return Ok(rmcp::model::CallToolResult::structured_error(json!({
                    "error":"invalid tool arguments","message":"Check required fields and argument types against tools/list",
                    "code":"invalid_input","retryable":false
                })).into());
            }
            result => result?,
        };
        if let rmcp::model::CallToolResponse::Complete(result) = &response
            && let Some(mut data) = result
                .content
                .first()
                .and_then(|c| c.as_text())
                .and_then(|t| serde_json::from_str::<Value>(&t.text).ok())
            && let Some(message) = data["error"].as_str().map(str::to_owned)
        {
            let code = error_code(&message);
            data["code"] = json!(code);
            data["message"] = json!(message);
            data["retryable"] = json!(matches!(code, "execution_timeout" | "connection_failed"));
            return Ok(rmcp::model::CallToolResult::structured_error(data).into());
        }
        Ok(response)
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Use trove.list_workspaces to discover shared names and manual aliases. Call trove.resolve_workspace for permissions. Prefer trove.search_requests for paged discovery.",
        )
    }
}

impl McpServer {
    pub fn new(config: McpConfig) -> Self {
        Self {
            config,
            config_path: None,
            history: history::History::default(),
            tool_router: Self::tool_router(),
        }
    }
}

async fn resolve_collection_root(
    server: &McpServer,
    access: Access,
    workspace_alias: &str,
    collection_path: &str,
) -> Result<(crate::workspace::Workspace, std::path::PathBuf), String> {
    let workspace = server.workspace(workspace_alias, access).await?;
    let member_path = workspace
        .members
        .iter()
        .find(|member| {
            let relative = member
                .path
                .strip_prefix(&workspace.root)
                .ok()
                .and_then(|path| path.to_str());
            relative.is_some_and(|path| {
                path == collection_path || (path.is_empty() && collection_path == ".")
            }) || member.path.to_string_lossy() == collection_path
        })
        .map(|member| member.path.clone())
        .ok_or_else(|| format!("collection `{collection_path}` was not found"))?;
    Ok((workspace, member_path))
}

fn collection_display_path(
    workspace: &crate::workspace::Workspace,
    path: &std::path::Path,
) -> String {
    path.strip_prefix(&workspace.root)
        .ok()
        .and_then(|relative| relative.to_str())
        .filter(|relative| !relative.is_empty())
        .map_or_else(|| path.display().to_string(), str::to_string)
}

fn sanitized_headers(
    headers: &[crate::collection::Header],
    redactions: &Redactions,
) -> Vec<serde_json::Value> {
    headers
        .iter()
        .map(|header| {
            serde_json::json!({
                "name": header.name,
                "value": redactions.header(&header.name, &header.value),
                "disabled": header.disabled
            })
        })
        .collect()
}

fn error_code(message: &str) -> &'static str {
    let m = message.to_lowercase();
    if m.contains("permission denied") {
        "permission_denied"
    } else if m.contains("unknown workspace") {
        "workspace_not_found"
    } else if m.contains("not found") && m.starts_with("collection") {
        "collection_not_found"
    } else if m.contains("not found") && m.starts_with("environment") {
        "environment_not_found"
    } else if m.contains("not found") && m.starts_with("request") {
        "request_not_found"
    } else if m.contains("blocked") || m.contains("unsupported") {
        "unsupported_request"
    } else if m.contains("timeout") || m.contains("timed out") {
        "execution_timeout"
    } else if m.contains("cancelled") {
        "execution_cancelled"
    } else if m.contains("connect") {
        "connection_failed"
    } else if m.contains("conflict") {
        "conflict"
    } else if m.starts_with("invalid") || m.contains("outside") {
        "invalid_input"
    } else if m.starts_with("history") {
        "history_not_found"
    } else {
        "execution_failed"
    }
}

fn output(result: Result<Value, String>) -> String {
    match result {
        Ok(v) => v.to_string(),
        Err(e) => tool_error(e),
    }
}

fn tool_error(error: impl ToString) -> String {
    serde_json::json!({"error": error.to_string()}).to_string()
}

fn relative_item_path(root: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .map_err(|_| format!("item `{}` is outside the collection root", path.display()))
}

fn request_id_from_path(path: &str) -> String {
    path.strip_suffix(".yaml")
        .or_else(|| path.strip_suffix(".yml"))
        .unwrap_or(path)
        .to_string()
}

fn request_template(name: &str, method: Option<&str>, url: Option<&str>) -> String {
    let mut info = serde_yaml_ng::Mapping::new();
    info.insert(
        serde_yaml_ng::Value::String("name".to_string()),
        serde_yaml_ng::Value::String(name.to_string()),
    );
    info.insert(
        serde_yaml_ng::Value::String("type".to_string()),
        serde_yaml_ng::Value::String("http".to_string()),
    );
    let mut http = serde_yaml_ng::Mapping::new();
    http.insert(
        serde_yaml_ng::Value::String("method".to_string()),
        serde_yaml_ng::Value::String(
            method
                .filter(|value| !value.trim().is_empty())
                .unwrap_or("GET")
                .to_string(),
        ),
    );
    http.insert(
        serde_yaml_ng::Value::String("url".to_string()),
        serde_yaml_ng::Value::String(
            url.filter(|value| !value.trim().is_empty())
                .unwrap_or("https://example.com")
                .to_string(),
        ),
    );
    let mut root = serde_yaml_ng::Mapping::new();
    root.insert(
        serde_yaml_ng::Value::String("info".to_string()),
        serde_yaml_ng::Value::Mapping(info),
    );
    root.insert(
        serde_yaml_ng::Value::String("http".to_string()),
        serde_yaml_ng::Value::Mapping(http),
    );
    serde_yaml_ng::to_string(&serde_yaml_ng::Value::Mapping(root)).unwrap_or_else(|_| {
        "info:\n  name: Request\n  type: http\nhttp:\n  method: GET\n  url: https://example.com\n"
            .to_string()
    })
}

fn collection_template(name: &str) -> String {
    let mut info = serde_yaml_ng::Mapping::new();
    info.insert(
        serde_yaml_ng::Value::String("name".to_string()),
        serde_yaml_ng::Value::String(name.to_string()),
    );
    let mut root = serde_yaml_ng::Mapping::new();
    root.insert(
        serde_yaml_ng::Value::String("opencollection".to_string()),
        serde_yaml_ng::Value::String("1.0.0".to_string()),
    );
    root.insert(
        serde_yaml_ng::Value::String("info".to_string()),
        serde_yaml_ng::Value::Mapping(info),
    );
    serde_yaml_ng::to_string(&serde_yaml_ng::Value::Mapping(root))
        .unwrap_or_else(|_| "opencollection: 1.0.0\ninfo:\n  name: Collection\n".to_string())
}

fn environment_template(name: &str) -> String {
    let mut mapping = serde_yaml_ng::Mapping::new();
    mapping.insert(
        serde_yaml_ng::Value::String("name".to_string()),
        serde_yaml_ng::Value::String(name.to_string()),
    );
    mapping.insert(
        serde_yaml_ng::Value::String("variables".to_string()),
        serde_yaml_ng::Value::Sequence(Vec::new()),
    );
    serde_yaml_ng::to_string(&serde_yaml_ng::Value::Mapping(mapping))
        .unwrap_or_else(|_| format!("name: {name}\nvariables: []\n"))
}

fn update_request_name_source(source: &str, name: &str) -> Result<String, String> {
    let file = YamlFile::from_str(source).map_err(|error| error.to_string())?;
    let document = file
        .document()
        .ok_or_else(|| "request source is empty".to_string())?;
    let root = document
        .as_mapping()
        .ok_or_else(|| "request source must be a mapping".to_string())?;
    match root.get_mapping("info") {
        Some(info) => {
            set_field(
                &info,
                "name",
                &serde_json::Value::String(name.to_string()),
                &[],
            )?;
        }
        None => {
            let info = YamlMapping::new();
            info.set("name", string_scalar_like(None, name));
            root.set("info", info);
        }
    }
    Ok(file.to_string())
}

fn update_request_source(
    collection_root: &std::path::Path,
    request_path: &str,
    input: &UpdateRequestInput,
) -> Result<String, String> {
    let collection =
        crate::collection::load_collection(collection_root).map_err(|error| error.to_string())?;
    let request = collection
        .resolve_request(request_path)
        .map_err(|error| error.to_string())?;
    let original = request.source.clone();
    let file = YamlFile::from_str(&original).map_err(|error| error.to_string())?;
    let document = file
        .document()
        .ok_or_else(|| "request source is empty".to_string())?;
    let root = document
        .as_mapping()
        .ok_or_else(|| "request source must be a mapping".to_string())?;
    let http = root
        .get_mapping("http")
        .ok_or_else(|| "request source is missing an http mapping".to_string())?;

    let mut changed = false;
    if let Some(url) = &input.url {
        if url.trim().is_empty() {
            return Err("URL must not be empty".to_string());
        }
        changed |= set_field(&http, "url", &serde_json::Value::String(url.clone()), &[])?;
    }
    if let Some(headers) = &input.headers {
        changed |= update_rows(
            &http,
            "headers",
            headers,
            &["name", "value", "description", "disabled"],
        )?;
    }
    if let Some(params) = &input.params {
        changed |= update_rows(
            &http,
            "params",
            params,
            &["name", "value", "type", "description", "disabled"],
        )?;
    }
    if let Some(body) = &input.body {
        changed |= update_body(&http, body)?;
    }
    if let Some(scripts) = &input.scripts {
        changed |= update_scripts(&root, scripts)?;
    }

    if !changed {
        return Ok(request.source_hash.clone());
    }
    let source = file.to_string();
    if source == original {
        return Ok(request.source_hash.clone());
    }
    crate::collection::save_request_source(
        &request.path,
        &source,
        (!request.source_hash.is_empty()).then_some(request.source_hash.as_str()),
    )
    .map_err(|error| error.to_string())
}

fn update_scripts(root: &YamlMapping, scripts: &serde_json::Value) -> Result<bool, String> {
    let rows = scripts
        .as_array()
        .ok_or_else(|| "scripts must be an array".to_string())?;
    for row in rows {
        if !row.is_object() {
            return Err("scripts entries must be objects".to_string());
        }
    }
    let runtime = root.get_mapping("runtime");
    if rows.is_empty() {
        let Some(runtime) = runtime else {
            return Ok(false);
        };
        if !runtime.contains_key("scripts") {
            return Ok(false);
        }
        runtime.remove("scripts");
        if runtime.is_empty() {
            root.remove("runtime");
        }
        return Ok(true);
    }
    let value = to_yaml_value(&serde_json::Value::Array(rows.clone()), &["type", "code"])?;
    let node = yaml_node_from_value(&value)?;
    match runtime {
        Some(runtime) => {
            if let Some(existing) = runtime.get("scripts")
                && yaml_edit::yaml_eq(&existing, &node)
            {
                return Ok(false);
            }
            runtime.set("scripts", node);
        }
        None => {
            let runtime = YamlMapping::new();
            runtime.set("scripts", node);
            root.set("runtime", runtime);
        }
    }
    Ok(true)
}

fn update_body(http: &YamlMapping, body: &serde_json::Value) -> Result<bool, String> {
    match body {
        serde_json::Value::Object(object) => {
            if object.get("type").and_then(serde_json::Value::as_str) == Some("none") {
                if http.contains_key("body") {
                    http.remove("body");
                    return Ok(true);
                }
                return Ok(false);
            }
            if let Some(existing) = http.get_mapping("body") {
                return apply_fields(&existing, object, &["type", "data"]);
            }
            let value = to_yaml_value(body, &["type", "data"])?;
            let node = yaml_node_from_value(&value)?;
            http.set("body", node);
            Ok(true)
        }
        serde_json::Value::Array(_) => {
            let value = to_yaml_value(body, &["type", "data"])?;
            let node = yaml_node_from_value(&value)?;
            if let Some(existing) = http.get("body")
                && yaml_edit::yaml_eq(&existing, &node)
            {
                return Ok(false);
            }
            http.set("body", node);
            Ok(true)
        }
        _ => Err("body must be an object or array".to_string()),
    }
}

fn update_rows(
    parent: &YamlMapping,
    key: &str,
    rows: &serde_json::Value,
    field_order: &[&str],
) -> Result<bool, String> {
    let rows = rows
        .as_array()
        .ok_or_else(|| format!("{key} must be an array"))?;
    for row in rows {
        if !row.is_object() {
            return Err(format!("{key} entries must be objects"));
        }
    }
    if rows.is_empty() {
        if parent.contains_key(key) {
            parent.remove(key);
            return Ok(true);
        }
        return Ok(false);
    }
    let mut changed = false;
    if let Some(sequence) = parent.get_sequence(key) {
        let existing_len = sequence.len();
        for (index, row) in rows.iter().enumerate() {
            let object = row
                .as_object()
                .ok_or_else(|| format!("{key} entries must be objects"))?;
            if index < existing_len {
                let item = sequence
                    .get(index)
                    .ok_or_else(|| format!("{key}[{index}] is missing"))?;
                let map = item
                    .as_mapping()
                    .ok_or_else(|| format!("{key}[{index}] must be a mapping"))?;
                changed |= apply_fields(map, object, field_order)?;
            } else {
                let value = to_yaml_value(row, field_order)?;
                sequence.push(yaml_node_from_value(&value)?);
                changed = true;
            }
        }
        while sequence.len() > rows.len() {
            sequence.remove(sequence.len() - 1);
            changed = true;
        }
        Ok(changed)
    } else if parent.contains_key(key) {
        Err(format!("{key} must be a sequence"))
    } else {
        let value = to_yaml_value(&serde_json::Value::Array(rows.clone()), field_order)?;
        parent.set(key, yaml_node_from_value(&value)?);
        Ok(true)
    }
}

fn apply_fields(
    map: &YamlMapping,
    object: &serde_json::Map<String, serde_json::Value>,
    field_order: &[&str],
) -> Result<bool, String> {
    let mut keys: Vec<&String> = object.keys().collect();
    keys.sort_by_key(|key| {
        field_order
            .iter()
            .position(|field| *field == key.as_str())
            .unwrap_or(usize::MAX)
    });
    let mut changed = false;
    for key in keys {
        let value = &object[key];
        if key == "disabled" && value == &serde_json::Value::Bool(false) {
            if map.contains_key(key.as_str()) {
                map.remove(key.as_str());
                changed = true;
            }
            continue;
        }
        changed |= set_field(map, key, value, field_order)?;
    }
    Ok(changed)
}

fn set_field(
    map: &YamlMapping,
    key: &str,
    value: &serde_json::Value,
    field_order: &[&str],
) -> Result<bool, String> {
    let existing = map.get(key);
    match value {
        serde_json::Value::String(text) => {
            if let Some(node) = &existing
                && let Some(scalar) = node.as_scalar()
                && !scalar.is_null()
                && scalar.as_string() == *text
            {
                return Ok(false);
            }
            map.set(key, string_scalar_like(existing.as_ref(), text));
            Ok(true)
        }
        serde_json::Value::Bool(flag) => {
            if existing.as_ref().and_then(YamlNode::to_bool) == Some(*flag) {
                return Ok(false);
            }
            map.set(key, YamlScalar::from(*flag));
            Ok(true)
        }
        serde_json::Value::Number(number) => {
            let same = if let Some(integer) = number.as_i64() {
                existing.as_ref().and_then(YamlNode::to_i64) == Some(integer)
            } else {
                existing.as_ref().and_then(YamlNode::to_f64) == number.as_f64()
            };
            if same {
                return Ok(false);
            }
            let scalar = if let Some(integer) = number.as_i64() {
                YamlScalar::from(integer)
            } else if let Some(float) = number.as_f64() {
                YamlScalar::from(float)
            } else {
                YamlScalar::string(number.to_string())
            };
            map.set(key, scalar);
            Ok(true)
        }
        serde_json::Value::Null => {
            if existing
                .as_ref()
                .and_then(YamlNode::as_scalar)
                .is_some_and(|scalar| scalar.is_null())
            {
                return Ok(false);
            }
            map.set(key, YamlScalar::null());
            Ok(true)
        }
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            let value = to_yaml_value(value, field_order)?;
            let node = yaml_node_from_value(&value)?;
            if let Some(existing) = &existing
                && yaml_edit::yaml_eq(existing, &node)
            {
                return Ok(false);
            }
            map.set(key, node);
            Ok(true)
        }
    }
}

fn string_scalar_like(existing: Option<&YamlNode>, value: &str) -> YamlScalar {
    if let Some(scalar) = existing.and_then(YamlNode::as_scalar) {
        if scalar.is_block() {
            return YamlScalar::literal(value);
        }
        if scalar.is_quoted() {
            if scalar.value().starts_with('"') {
                return YamlScalar::double_quoted(value);
            }
            if scalar.value().starts_with('\'') {
                return YamlScalar::single_quoted(value);
            }
        }
    }
    YamlScalar::string(value)
}

fn to_yaml_value(
    value: &serde_json::Value,
    field_order: &[&str],
) -> Result<serde_yaml_ng::Value, String> {
    match value {
        serde_json::Value::Null => Ok(serde_yaml_ng::Value::Null),
        serde_json::Value::Bool(flag) => Ok(serde_yaml_ng::Value::Bool(*flag)),
        serde_json::Value::Number(number) => {
            serde_yaml_ng::to_value(number).map_err(|error| error.to_string())
        }
        serde_json::Value::String(text) => Ok(serde_yaml_ng::Value::String(text.clone())),
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(to_yaml_value(item, field_order)?);
            }
            Ok(serde_yaml_ng::Value::Sequence(out))
        }
        serde_json::Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort_by_key(|key| {
                field_order
                    .iter()
                    .position(|field| *field == key.as_str())
                    .unwrap_or(usize::MAX)
            });
            let mut out = serde_yaml_ng::Mapping::new();
            for key in keys {
                let value = &object[key];
                if key == "disabled" && value == &serde_json::Value::Bool(false) {
                    continue;
                }
                out.insert(
                    serde_yaml_ng::Value::String(key.clone()),
                    to_yaml_value(value, field_order)?,
                );
            }
            Ok(serde_yaml_ng::Value::Mapping(out))
        }
    }
}

fn yaml_node_from_value(value: &serde_yaml_ng::Value) -> Result<YamlNode, String> {
    let text = serde_yaml_ng::to_string(value).map_err(|error| error.to_string())?;
    let file = YamlFile::from_str(&text).map_err(|error| error.to_string())?;
    let document = file
        .document()
        .ok_or_else(|| "failed to parse generated YAML".to_string())?;
    if let Some(mapping) = document.as_mapping() {
        return Ok(YamlNode::Mapping(mapping));
    }
    if let Some(sequence) = document.as_sequence() {
        return Ok(YamlNode::Sequence(sequence));
    }
    if let Some(scalar) = document.as_scalar() {
        return Ok(YamlNode::Scalar(scalar));
    }
    Err("failed to parse generated YAML".to_string())
}

#[tool_router(router = tool_router)]
impl McpServer {
    /// Lists the configured Workspace aliases without exposing filesystem paths.
    #[tool(
        name = "trove.list_workspaces",
        description = "List shared Trove workspaces and manual aliases."
    )]
    pub async fn list_workspaces(&self) -> String {
        match self.names().await {
            Ok(names) => serde_json::json!(names).to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Checks that a Workspace alias is configured and available.
    #[tool(
        name = "trove.resolve_workspace",
        description = "Check workspace availability and read/edit/run permissions."
    )]
    pub async fn resolve_workspace(
        &self,
        Parameters(input): Parameters<WorkspaceAliasInput>,
    ) -> String {
        match self.open_with_permissions(&input.workspace, Access::Read).await {
            Ok((_,permissions)) => serde_json::json!({"workspace": input.workspace, "available": true,"permissions":permissions}).to_string(),
            Err(error) => serde_json::json!({"workspace": input.workspace, "available": false, "error": error.to_string()}).to_string(),
        }
    }

    /// Lists collections in a configured Workspace.
    #[tool(
        name = "trove.list_collections",
        description = "List collections in a configured Trove Workspace."
    )]
    pub async fn list_collections(
        &self,
        Parameters(input): Parameters<WorkspaceAliasInput>,
    ) -> String {
        match self.workspace(&input.workspace,Access::Read).await {
            Ok(workspace) => serde_json::json!({
                "workspace": input.workspace,
                "collections": workspace.members.iter().map(|member| serde_json::json!({
                    "name": member.name,
                    "path": collection_display_path(&workspace, &member.path)
                })).collect::<Vec<_>>(),
                "failures": workspace.failures.iter().map(|failure| failure.error.clone()).collect::<Vec<_>>()
            }).to_string(),
            Err(error) => serde_json::json!({"error": error.to_string()}).to_string(),
        }
    }

    /// Lists requests in an existing Collection.
    #[tool(
        name = "trove.list_requests",
        description = "List requests in one required collection. Use limit (1..100), offset and fields to reduce output. Unpaged returns all."
    )]
    pub async fn list_requests(&self, Parameters(input): Parameters<SearchInput>) -> String {
        if input.collection.is_none() {
            return tool_error("invalid input: collection required");
        }
        output(discovery::search(self, input, true).await)
    }

    #[tool(
        name = "trove.search_requests",
        description = "Search across collections by name, sanitized URL, method and folder. Defaults to 25 rows. Pass next_offset as offset."
    )]
    pub async fn search_requests(&self, Parameters(input): Parameters<SearchInput>) -> String {
        output(discovery::search(self, input, false).await)
    }

    #[tool(
        name = "trove.validate_collection",
        description = "Check configuration offline, returning file, field, reason, blocking status and repair hints."
    )]
    pub async fn validate_collection(
        &self,
        Parameters(input): Parameters<CollectionInput>,
    ) -> String {
        let (_, root) =
            match resolve_collection_root(self, Access::Read, &input.workspace, &input.collection)
                .await
            {
                Ok(v) => v,
                Err(e) => return tool_error(e),
            };
        output(
            tokio::task::spawn_blocking(move || {
                crate::collection::load_collection(root)
                    .map(|c| discovery::validation(&c))
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|_| Err("validation failed".into())),
        )
    }

    /// Returns a sanitized request summary without private environment values.
    #[tool(
        name = "trove.get_request",
        description = "Read a sanitized existing Trove request."
    )]
    pub async fn get_request(&self, Parameters(input): Parameters<RequestInput>) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Read, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return serde_json::json!({"error": error}).to_string(),
            };
        let collection = match crate::collection::load_collection(&collection_root) {
            Ok(collection) => collection,
            Err(error) => return serde_json::json!({"error": error.to_string()}).to_string(),
        };
        match collection.resolve_request(&input.request) {
            Ok(request) => {
                let variables =
                    crate::variables::VariableContext::from_collection(&collection, None, request);
                let redactions = Redactions::for_request(&collection, None, request, &variables);
                serde_json::json!({
                "workspace": input.workspace,
                "collection": input.collection,
                "path": request.id,
                "name": request.name,
                "method": request.method,
                "url": request.url.as_ref().map(|url| redactions.url(url)),
                "headers": sanitized_headers(&request.own_headers, &redactions),
                "params": request.params.iter().map(|param| serde_json::json!({
                    "name": param.name,
                    "value": redactions.parameter(&param.name, &param.value),
                    "kind": param.kind,
                    "disabled": param.disabled
                })).collect::<Vec<_>>(),
                "body": request.body.as_ref().map(|body| redactions.body(body)),
                "scripts": request.scripts.iter().map(|script| serde_json::json!({"stage": format!("{:?}", script.stage), "code": redactions.text(&script.code)})).collect::<Vec<_>>()
                }).to_string()
            }
            Err(error) => serde_json::json!({"error": error.to_string()}).to_string(),
        }
    }

    /// Updates and atomically saves allowed fields of an existing request.
    #[tool(
        name = "trove.update_request",
        description = "Update URL, query, headers, body or request scripts of an existing Trove request."
    )]
    pub async fn update_request(
        &self,
        Parameters(input): Parameters<UpdateRequestInput>,
    ) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return serde_json::json!({"error": error}).to_string(),
            };
        match update_request_source(&collection_root, &input.request, &input) {
            Ok(source_hash) => serde_json::json!({
                "updated": true,
                "workspace": input.workspace,
                "collection": input.collection,
                "request": input.request,
                "source_hash": source_hash
            })
            .to_string(),
            Err(error) => serde_json::json!({"updated": false, "error": error}).to_string(),
        }
    }

    /// Creates a new request inside an existing Collection folder.
    #[tool(
        name = "trove.create_request",
        description = "Create a request in a Trove Collection."
    )]
    pub async fn create_request(
        &self,
        Parameters(input): Parameters<CreateRequestInput>,
    ) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let source = input.source.unwrap_or_else(|| {
            request_template(&input.name, input.method.as_deref(), input.url.as_deref())
        });
        let filename = input.filename.unwrap_or_else(|| input.name.clone());
        let parent = input.parent.as_deref().filter(|value| !value.is_empty());
        match crate::collection::create_request(&collection_root, parent, &filename, &source) {
            Ok(result) => {
                let path = match relative_item_path(&collection_root, &result.path) {
                    Ok(path) => path,
                    Err(error) => return tool_error(error),
                };
                serde_json::json!({
                    "created": true,
                    "workspace": input.workspace,
                    "collection": input.collection,
                    "path": path,
                    "request": request_id_from_path(&path),
                    "name": input.name
                })
                .to_string()
            }
            Err(error) => tool_error(error),
        }
    }

    /// Moves an existing request to the trash.
    #[tool(
        name = "trove.delete_request",
        description = "Delete an existing Trove request by moving its file to the Trash."
    )]
    pub async fn delete_request(&self, Parameters(input): Parameters<RequestInput>) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let collection = match crate::collection::load_collection(&collection_root) {
            Ok(collection) => collection,
            Err(error) => return tool_error(error),
        };
        let request = match collection.resolve_request(&input.request) {
            Ok(request) => request,
            Err(error) => return tool_error(error),
        };
        let relative = match relative_item_path(&collection_root, &request.path) {
            Ok(relative) => relative,
            Err(error) => return tool_error(error),
        };
        match crate::collection::delete_item(&collection_root, &relative) {
            Ok(()) => serde_json::json!({
                "deleted": true,
                "workspace": input.workspace,
                "collection": input.collection,
                "request": request.id,
                "path": relative
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Renames an existing request file and its info.name.
    #[tool(
        name = "trove.rename_request",
        description = "Rename an existing Trove request and update its info.name."
    )]
    pub async fn rename_request(
        &self,
        Parameters(input): Parameters<RenameRequestInput>,
    ) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let collection = match crate::collection::load_collection(&collection_root) {
            Ok(collection) => collection,
            Err(error) => return tool_error(error),
        };
        let request = match collection.resolve_request(&input.request) {
            Ok(request) => request,
            Err(error) => return tool_error(error),
        };
        let relative = match relative_item_path(&collection_root, &request.path) {
            Ok(relative) => relative,
            Err(error) => return tool_error(error),
        };
        let updated = match update_request_name_source(&request.source, &input.name) {
            Ok(updated) => updated,
            Err(error) => return tool_error(error),
        };
        let updated_option = (updated != request.source).then_some(updated.as_str());
        match crate::collection::rename_item(
            &collection_root,
            &relative,
            &input.name,
            updated_option,
        ) {
            Ok(result) => {
                let path = match relative_item_path(&collection_root, &result.path) {
                    Ok(path) => path,
                    Err(error) => return tool_error(error),
                };
                serde_json::json!({
                    "renamed": true,
                    "workspace": input.workspace,
                    "collection": input.collection,
                    "name": input.name,
                    "path": path,
                    "request": request_id_from_path(&path)
                })
                .to_string()
            }
            Err(error) => tool_error(error),
        }
    }

    /// Moves an existing request into another folder of the same Collection.
    #[tool(
        name = "trove.move_request",
        description = "Move an existing Trove request to another folder in the same Collection."
    )]
    pub async fn move_request(&self, Parameters(input): Parameters<MoveRequestInput>) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let collection = match crate::collection::load_collection(&collection_root) {
            Ok(collection) => collection,
            Err(error) => return tool_error(error),
        };
        let request = match collection.resolve_request(&input.request) {
            Ok(request) => request,
            Err(error) => return tool_error(error),
        };
        let relative = match relative_item_path(&collection_root, &request.path) {
            Ok(relative) => relative,
            Err(error) => return tool_error(error),
        };
        let parent = input.parent.as_deref().filter(|value| !value.is_empty());
        match crate::collection::move_item(&collection_root, &relative, parent) {
            Ok(result) => {
                let path = match relative_item_path(&collection_root, &result.path) {
                    Ok(path) => path,
                    Err(error) => return tool_error(error),
                };
                serde_json::json!({
                    "moved": true,
                    "workspace": input.workspace,
                    "collection": input.collection,
                    "path": path,
                    "request": request_id_from_path(&path)
                })
                .to_string()
            }
            Err(error) => tool_error(error),
        }
    }

    /// Clones an existing request with a new name.
    #[tool(
        name = "trove.clone_request",
        description = "Clone an existing Trove request with a new name."
    )]
    pub async fn clone_request(&self, Parameters(input): Parameters<CloneRequestInput>) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let collection = match crate::collection::load_collection(&collection_root) {
            Ok(collection) => collection,
            Err(error) => return tool_error(error),
        };
        let request = match collection.resolve_request(&input.request) {
            Ok(request) => request,
            Err(error) => return tool_error(error),
        };
        let relative = match relative_item_path(&collection_root, &request.path) {
            Ok(relative) => relative,
            Err(error) => return tool_error(error),
        };
        let parent: Option<String> = match &input.parent {
            Some(parent) => (!parent.is_empty()).then(|| parent.clone()),
            None => request
                .path
                .parent()
                .and_then(|parent| parent.strip_prefix(&collection_root).ok())
                .map(|parent| parent.to_string_lossy().replace('\\', "/"))
                .filter(|parent| !parent.is_empty()),
        };
        let updated = match update_request_name_source(&request.source, &input.name) {
            Ok(updated) => updated,
            Err(error) => return tool_error(error),
        };
        let result = match crate::collection::clone_item(
            &collection_root,
            &relative,
            parent.as_deref(),
            &input.name,
        ) {
            Ok(result) => result,
            Err(error) => return tool_error(error),
        };
        if let Err(error) = crate::collection::save_request_source(&result.path, &updated, None) {
            let _ = std::fs::remove_file(&result.path);
            return tool_error(error);
        }
        let path = match relative_item_path(&collection_root, &result.path) {
            Ok(path) => path,
            Err(error) => return tool_error(error),
        };
        serde_json::json!({
            "cloned": true,
            "workspace": input.workspace,
            "collection": input.collection,
            "name": input.name,
            "path": path,
            "request": request_id_from_path(&path)
        })
        .to_string()
    }

    /// Creates a folder inside an existing Collection.
    #[tool(
        name = "trove.create_folder",
        description = "Create a folder in a Trove Collection."
    )]
    pub async fn create_folder(&self, Parameters(input): Parameters<CreateFolderInput>) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let parent = input.parent.as_deref().filter(|value| !value.is_empty());
        match crate::collection::create_folder(&collection_root, parent, &input.name) {
            Ok(result) => {
                let path = match relative_item_path(&collection_root, &result.path) {
                    Ok(path) => path,
                    Err(error) => return tool_error(error),
                };
                serde_json::json!({
                    "created": true,
                    "workspace": input.workspace,
                    "collection": input.collection,
                    "path": path,
                    "name": input.name
                })
                .to_string()
            }
            Err(error) => tool_error(error),
        }
    }

    /// Creates a collection in a configured Workspace.
    #[tool(
        name = "trove.create_collection",
        description = "Create a collection in the configured Trove Workspace."
    )]
    pub async fn create_collection(
        &self,
        Parameters(input): Parameters<CreateCollectionInput>,
    ) -> String {
        let mut workspace = match self.workspace(&input.workspace, Access::Edit).await {
            Ok(workspace) => workspace,
            Err(error) => return tool_error(error),
        };
        let source = collection_template(&input.name);
        let result = match crate::collection::create_collection(
            &workspace.root,
            &input.name,
            &input.folder_name,
            &source,
        ) {
            Ok(result) => result,
            Err(error) => return tool_error(error),
        };
        if let Err(error) = workspace.register_member(&input.name, &result.path) {
            return tool_error(error);
        }
        let path = match relative_item_path(&workspace.root, &result.path) {
            Ok(path) => path,
            Err(error) => return tool_error(error),
        };
        serde_json::json!({
            "created": true,
            "workspace": input.workspace,
            "name": input.name,
            "path": path,
            "collection": path
        })
        .to_string()
    }

    /// Lists environment names in a configured Workspace without returning values.
    #[tool(
        name = "trove.list_environments",
        description = "List environment names in a configured Trove Workspace."
    )]
    pub async fn list_environments(
        &self,
        Parameters(input): Parameters<WorkspaceAliasInput>,
    ) -> String {
        match self.workspace(&input.workspace, Access::Read).await {
            Ok(workspace) => serde_json::json!({
                "workspace": input.workspace,
                "environments": workspace.environments.iter().map(|environment| serde_json::json!({
                    "name": environment.name
                })).collect::<Vec<_>>()
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Creates an environment in a configured Workspace.
    #[tool(
        name = "trove.create_environment",
        description = "Create an environment in a configured Trove Workspace."
    )]
    pub async fn create_environment(
        &self,
        Parameters(input): Parameters<CreateEnvironmentInput>,
    ) -> String {
        let mut workspace = match self.workspace(&input.workspace, Access::Edit).await {
            Ok(workspace) => workspace,
            Err(error) => return tool_error(error),
        };
        let source = input
            .source
            .unwrap_or_else(|| environment_template(&input.name));
        match workspace.create_environment(&input.name, &source) {
            Ok(()) => serde_json::json!({
                "created": true,
                "workspace": input.workspace,
                "name": input.name
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Deletes an environment from a configured Workspace.
    #[tool(
        name = "trove.delete_environment",
        description = "Delete an environment from a configured Trove Workspace."
    )]
    pub async fn delete_environment(
        &self,
        Parameters(input): Parameters<DeleteEnvironmentInput>,
    ) -> String {
        let mut workspace = match self.workspace(&input.workspace, Access::Edit).await {
            Ok(workspace) => workspace,
            Err(error) => return tool_error(error),
        };
        match workspace.delete_environment(&input.name) {
            Ok(()) => serde_json::json!({
                "deleted": true,
                "workspace": input.workspace,
                "name": input.name
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Saves an environment YAML source with conflict detection.
    #[tool(
        name = "trove.save_environment_source",
        description = "Save an environment YAML source in a configured Trove Workspace."
    )]
    pub async fn save_environment_source(
        &self,
        Parameters(input): Parameters<SaveEnvironmentSourceInput>,
    ) -> String {
        let mut workspace = match self.workspace(&input.workspace, Access::Edit).await {
            Ok(workspace) => workspace,
            Err(error) => return tool_error(error),
        };
        match workspace.save_environment_source(
            &input.name,
            &input.source,
            input.expected_hash.as_deref(),
        ) {
            Ok(source_hash) => serde_json::json!({
                "saved": true,
                "workspace": input.workspace,
                "name": input.name,
                "source_hash": source_hash
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Saves a folder.yml source with conflict detection.
    #[tool(
        name = "trove.save_folder_config",
        description = "Save a folder configuration YAML source in a Trove Collection."
    )]
    pub async fn save_folder_config(
        &self,
        Parameters(input): Parameters<SaveFolderConfigInput>,
    ) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let folder_path = match crate::collection::resolve_item_path(&collection_root, &input.path)
        {
            Ok(path) => path,
            Err(error) => return tool_error(error),
        };
        if !folder_path.is_dir() {
            return tool_error(format!("`{}` is not a folder", input.path));
        }
        let folder_file = ["folder.yml", "folder.yaml"]
            .iter()
            .map(|name| folder_path.join(name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| folder_path.join("folder.yml"));
        match crate::collection::save_source_file_or_create(
            &folder_file,
            &input.source,
            input.expected_hash.as_deref(),
        ) {
            Ok(source_hash) => serde_json::json!({
                "saved": true,
                "workspace": input.workspace,
                "collection": input.collection,
                "path": input.path,
                "source_hash": source_hash
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    /// Saves the collection root opencollection.yml source with conflict detection.
    #[tool(
        name = "trove.save_collection_source",
        description = "Save the root opencollection.yml source of a Trove Collection."
    )]
    pub async fn save_collection_source(
        &self,
        Parameters(input): Parameters<SaveCollectionSourceInput>,
    ) -> String {
        let (_, collection_root) =
            match resolve_collection_root(self, Access::Edit, &input.workspace, &input.collection)
                .await
            {
                Ok(value) => value,
                Err(error) => return tool_error(error),
            };
        let root_file = match crate::collection::collection_root_file(&collection_root) {
            Some(path) => path,
            None => return tool_error("collection root file not found"),
        };
        match crate::collection::save_request_source(
            &root_file,
            &input.source,
            input.expected_hash.as_deref(),
        ) {
            Ok(source_hash) => serde_json::json!({
                "saved": true,
                "workspace": input.workspace,
                "collection": input.collection,
                "source_hash": source_hash
            })
            .to_string(),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        name = "trove.run_request",
        description = "Execute with optional temporary overrides (headers, query, body). Returns sanitized response and run_id. Does not save edits."
    )]
    pub async fn run_request(&self, Parameters(input): Parameters<RunRequestInput>) -> String {
        output(debug::inspect(self, input, debug::Mode::Run).await)
    }
    #[tool(
        name = "trove.preview_request",
        description = "Resolve variables and auth offline with optional overrides. No scripts or HTTP. Query pairs are shown separately."
    )]
    pub async fn preview_request(&self, Parameters(input): Parameters<RunRequestInput>) -> String {
        output(debug::inspect(self, input, debug::Mode::Preview).await)
    }
    #[tool(
        name = "trove.get_effective_config",
        description = "Show inherited auth type, sanitized headers and scripts without execution."
    )]
    pub async fn get_effective_config(
        &self,
        Parameters(input): Parameters<RunRequestInput>,
    ) -> String {
        output(debug::inspect(self, input, debug::Mode::Config).await)
    }
    #[tool(
        name = "trove.get_request_history",
        description = "List recent runs in this MCP session or fetch one sanitized snapshot by run_id. Requires run permission."
    )]
    pub async fn get_request_history(&self, Parameters(input): Parameters<HistoryInput>) -> String {
        output(self.history.read(self, input, false).await)
    }
    #[tool(
        name = "trove.get_timeline",
        description = "Inspect request chain, status and timings by run_id or latest matching MCP run. Requires run permission."
    )]
    pub async fn get_timeline(&self, Parameters(input): Parameters<HistoryInput>) -> String {
        output(self.history.read(self, input, true).await)
    }
    #[tool(
        name = "trove.compare_responses",
        description = "Compare two MCP run IDs (before and after) within one collection. Returns up to 100 JSON Pointer changes. Requires run permission."
    )]
    pub async fn compare_responses(&self, Parameters(input): Parameters<CompareInput>) -> String {
        output(self.history.compare(self, input).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn listing_does_not_initialize_missing_workspace() {
        let directory = tempdir().unwrap();
        let server = McpServer::new(McpConfig {
            workspaces: BTreeMap::from([("empty".into(), directory.path().into())]),
        });
        let result = server
            .list_collections(Parameters(WorkspaceAliasInput {
                workspace: "empty".into(),
            }))
            .await;
        assert!(!directory.path().join("workspace.yml").exists());
        assert!(result.contains("error"));
    }

    #[test]
    fn resolves_only_configured_workspace_aliases() {
        let directory = tempdir().expect("temp directory");
        let config = McpConfig {
            workspaces: BTreeMap::from([(String::from("demo"), directory.path().to_path_buf())]),
        };

        assert_eq!(
            config.resolve_workspace("demo").unwrap(),
            std::fs::canonicalize(directory.path()).unwrap()
        );
        assert_eq!(
            config.resolve_workspace("other"),
            Err(McpConfigError::UnknownWorkspace(String::from("other")))
        );
    }

    #[test]
    fn rejects_path_like_aliases() {
        let config = McpConfig {
            workspaces: BTreeMap::from([(String::from("../outside"), PathBuf::from("/tmp"))]),
        };
        assert_eq!(
            config.validate(),
            Err(McpConfigError::InvalidAlias(String::from("../outside")))
        );
    }
}
