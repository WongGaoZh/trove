//! Desktop MCP settings: install the bundled `trove-mcp` command, manage the
//! Workspace alias config, and write `trove` entries into MCP client configs.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::mcp::SharedWorkspace;
use serde::Serialize;
use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item, Table, value};

pub const MCP_VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMAND_DIR: &str = ".trove/bin";
const COMMAND_NAME: &str = "trove-mcp";
const VERSION_FILE: &str = ".trove-mcp-version";
const CONFIG_DIR: &str = ".config/trove-mcp";
const CONFIG_FILE: &str = "config.json";
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn command_path(home: &Path) -> PathBuf {
    home.join(COMMAND_DIR).join(COMMAND_NAME)
}

pub fn version_file(home: &Path) -> PathBuf {
    home.join(COMMAND_DIR).join(VERSION_FILE)
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join(CONFIG_DIR).join(CONFIG_FILE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpClient {
    Codex,
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
}

impl McpClient {
    pub const ALL: [McpClient; 4] = [
        McpClient::Codex,
        McpClient::ClaudeCode,
        McpClient::ClaudeDesktop,
        McpClient::Cursor,
    ];

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "codex" => Some(Self::Codex),
            "claude-code" => Some(Self::ClaudeCode),
            "claude-desktop" => Some(Self::ClaudeDesktop),
            "cursor" => Some(Self::Cursor),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
            Self::ClaudeDesktop => "claude-desktop",
            Self::Cursor => "cursor",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Cursor => "Cursor",
        }
    }

    pub fn config_path(self, home: &Path) -> PathBuf {
        match self {
            Self::Codex => home.join(".codex/config.toml"),
            Self::ClaudeCode => home.join(".claude.json"),
            Self::ClaudeDesktop => {
                home.join("Library/Application Support/Claude/claude_desktop_config.json")
            }
            Self::Cursor => home.join(".cursor/mcp.json"),
        }
    }

    fn detection_root(self, home: &Path) -> PathBuf {
        match self {
            Self::Codex => home.join(".codex"),
            Self::ClaudeCode => home.join(".claude.json"),
            Self::ClaudeDesktop => home.join("Library/Application Support/Claude"),
            Self::Cursor => home.join(".cursor"),
        }
    }

    fn is_toml(self) -> bool {
        matches!(self, Self::Codex)
    }

    pub fn detected(self, home: &Path) -> bool {
        self.config_path(home).exists() || self.detection_root(home).exists()
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpClientView {
    pub id: String,
    pub name: String,
    pub detected: bool,
    pub configured: bool,
    pub needs_update: bool,
    pub config_path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpSettingsView {
    pub version: String,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub command_path: String,
    pub config_path: String,
    pub workspaces: BTreeMap<String, String>,
    pub shared: BTreeMap<String, SharedWorkspace>,
    pub discovered: Vec<DiscoveredWorkspace>,
    pub config_error: Option<String>,
    pub clients: Vec<McpClientView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiscoveredWorkspace {
    pub name: String,
    pub path: String,
    pub active: bool,
    pub available: bool,
}

pub fn settings_view(home: &Path) -> McpSettingsView {
    let command = command_path(home);
    let config = config_path(home);
    let installed = command.is_file();
    let installed_version = fs::read_to_string(version_file(home))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let (workspaces, mut config_error) = read_workspaces(home);
    let shared = match read_shared(home) {
        Ok(shared) => shared,
        Err(error) => {
            config_error = Some(error);
            BTreeMap::new()
        }
    };
    let clients = McpClient::ALL
        .iter()
        .map(|client| {
            let path = client.config_path(home);
            let (configured, needs_update) = client_state(*client, &path, &command, &config);
            McpClientView {
                id: client.id().to_string(),
                name: client.name().to_string(),
                detected: client.detected(home),
                configured,
                needs_update,
                config_path: path.display().to_string(),
            }
        })
        .collect();
    McpSettingsView {
        version: MCP_VERSION.to_string(),
        installed,
        installed_version,
        command_path: command.display().to_string(),
        config_path: config.display().to_string(),
        workspaces,
        shared,
        discovered: Vec::new(),
        config_error,
        clients,
    }
}

pub fn settings_view_with_recent(home: &Path, app_data: &Path) -> McpSettingsView {
    let mut view = settings_view(home);
    match crate::recent::load_recent_workspaces(app_data) {
        Ok(Some(recent)) => {
            let active = recent.active_path.as_deref();
            view.discovered = recent
                .workspaces
                .iter()
                .map(|entry| {
                    let path = PathBuf::from(&entry.path);
                    let canonical = fs::canonicalize(&path).unwrap_or(path);
                    let available =
                        canonical.is_dir() && crate::workspace::Workspace::has_manifest(&canonical);
                    DiscoveredWorkspace {
                        name: entry.name.clone(),
                        path: canonical.display().to_string(),
                        active: active == Some(entry.path.as_str()),
                        available,
                    }
                })
                .collect();
            view.discovered.sort_by_key(|entry| !entry.active);
        }
        Ok(None) => {}
        Err(error) => view.config_error = Some(error),
    }
    view
}

fn read_shared(home: &Path) -> Result<BTreeMap<String, SharedWorkspace>, String> {
    let path = config_path(home);
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(format!("failed to read {}: {error}", path.display())),
    };
    let root: Value =
        serde_json::from_str(&source).map_err(|error| format!("invalid MCP config: {error}"))?;
    match root.get("shared") {
        Some(value) => serde_json::from_value(value.clone()).map_err(|error| error.to_string()),
        None => Ok(BTreeMap::new()),
    }
}

pub fn install_command(home: &Path, source: &Path) -> Result<(), String> {
    if !source.is_file() {
        return Err(format!(
            "cannot find bundled trove-mcp at {}",
            source.display()
        ));
    }
    let target = command_path(home);
    let parent = target
        .parent()
        .ok_or_else(|| format!("invalid command path {}", target.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    let temporary = parent.join(format!(
        ".{COMMAND_NAME}.tmp-{}-{}",
        std::process::id(),
        TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::copy(source, &temporary).map_err(|error| format!("failed to copy trove-mcp: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("failed to mark trove-mcp executable: {error}"))?;
    }
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("failed to install trove-mcp: {error}"));
    }
    write_atomic(&version_file(home), format!("{MCP_VERSION}\n").as_bytes())
}

pub fn uninstall_command(home: &Path) -> Result<(), String> {
    for path in [command_path(home), version_file(home)] {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(format!("failed to remove {}: {error}", path.display())),
        }
    }
    Ok(())
}

pub fn save_workspaces(home: &Path, workspaces: &BTreeMap<String, String>) -> Result<(), String> {
    save_workspace_settings(home, workspaces, None)
}

pub fn save_workspace_settings(
    home: &Path,
    workspaces: &BTreeMap<String, String>,
    shared: Option<&BTreeMap<String, SharedWorkspace>>,
) -> Result<(), String> {
    let mut normalized = BTreeMap::new();
    for (alias, path) in workspaces {
        let alias = alias.trim();
        validate_alias(alias)?;
        let path = path.trim();
        if path.is_empty() {
            return Err(format!("workspace `{alias}` path cannot be empty"));
        }
        normalized.insert(alias.to_string(), path.to_string());
    }
    let path = config_path(home);
    let mut root = match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .map_err(|error| format!("invalid MCP config {}: {error}", path.display()))?,
        Err(error) if error.kind() == ErrorKind::NotFound => json!({}),
        Err(error) => return Err(format!("failed to read {}: {error}", path.display())),
    };
    let object = root
        .as_object_mut()
        .ok_or_else(|| format!("MCP config {} must be a JSON object", path.display()))?;
    if let Some(shared) = shared {
        let previous = read_shared(home)?;
        let mut normalized_shared = BTreeMap::new();
        for (name, entry) in shared {
            validate_alias(name)?;
            if normalized.contains_key(name) {
                return Err(format!("duplicate workspace name `{name}`"));
            }
            let canonical = fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
            if !canonical.is_absolute() {
                return Err(format!("workspace `{name}` requires an absolute path"));
            }
            if let Some(old) = previous.get(name) {
                if old.path != canonical {
                    return Err(format!(
                        "workspace name `{name}` already belongs to another path"
                    ));
                }
            } else {
                crate::workspace::Workspace::open_existing(canonical.clone())
                    .map_err(|error| format!("cannot share workspace `{name}`: {error}"))?;
            }
            normalized_shared.insert(
                name.clone(),
                SharedWorkspace {
                    path: canonical,
                    edit: entry.edit,
                    run: entry.run,
                },
            );
        }
        object.insert(
            "shared".to_string(),
            serde_json::to_value(normalized_shared)
                .map_err(|error| format!("failed to encode shared workspaces: {error}"))?,
        );
    } else {
        for name in read_shared(home)?.keys() {
            if normalized.contains_key(name) {
                return Err(format!("duplicate workspace name `{name}`"));
            }
        }
    }
    object.insert(
        "workspaces".to_string(),
        serde_json::to_value(&normalized)
            .map_err(|error| format!("failed to encode workspaces: {error}"))?,
    );
    write_json_atomic(&path, &root)
}

pub fn install_client(home: &Path, client_id: &str) -> Result<(), String> {
    let client =
        McpClient::from_id(client_id).ok_or_else(|| format!("unknown MCP client `{client_id}`"))?;
    if !client.detected(home) {
        return Err(format!("{} was not detected", client.name()));
    }
    let command = command_path(home);
    if !command.is_file() {
        return Err("trove-mcp is not installed".to_string());
    }
    let config = config_path(home);
    let path = client.config_path(home);
    if client.is_toml() {
        install_toml_client(&path, &command, &config)
    } else {
        install_json_client(&path, &command, &config)
    }
}

pub fn remove_client(home: &Path, client_id: &str) -> Result<(), String> {
    let client =
        McpClient::from_id(client_id).ok_or_else(|| format!("unknown MCP client `{client_id}`"))?;
    let path = client.config_path(home);
    if client.is_toml() {
        remove_toml_client(&path)
    } else {
        remove_json_client(&path)
    }
}

fn validate_alias(alias: &str) -> Result<(), String> {
    if alias.is_empty()
        || alias.contains('/')
        || alias.contains('\\')
        || alias == "."
        || alias == ".."
    {
        return Err(format!("invalid workspace alias `{alias}`"));
    }
    Ok(())
}

fn read_workspaces(home: &Path) -> (BTreeMap<String, String>, Option<String>) {
    let path = config_path(home);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return (BTreeMap::new(), None),
        Err(error) => {
            return (
                BTreeMap::new(),
                Some(format!("failed to read {}: {error}", path.display())),
            );
        }
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(root) => root,
        Err(error) => {
            return (
                BTreeMap::new(),
                Some(format!("invalid MCP config {}: {error}", path.display())),
            );
        }
    };
    let Some(object) = root.as_object() else {
        return (
            BTreeMap::new(),
            Some(format!(
                "MCP config {} must be a JSON object",
                path.display()
            )),
        );
    };
    let Some(workspaces) = object.get("workspaces") else {
        return (BTreeMap::new(), None);
    };
    let Some(workspaces) = workspaces.as_object() else {
        return (
            BTreeMap::new(),
            Some("`workspaces` must be an object".to_string()),
        );
    };
    let mut result = BTreeMap::new();
    for (alias, value) in workspaces {
        let Some(path) = value.as_str() else {
            return (
                BTreeMap::new(),
                Some(format!("workspace `{alias}` path must be a string")),
            );
        };
        result.insert(alias.clone(), path.to_string());
    }
    (result, None)
}

fn client_state(client: McpClient, path: &Path, command: &Path, config: &Path) -> (bool, bool) {
    let Ok(text) = fs::read_to_string(path) else {
        return (false, false);
    };
    let (configured, matches) = if client.is_toml() {
        let Ok(document) = text.parse::<DocumentMut>() else {
            return (false, false);
        };
        let Some(trove) = document
            .get("mcp_servers")
            .and_then(|item| item.get("trove"))
        else {
            return (false, false);
        };
        let command_text = command.to_string_lossy();
        let matches = trove.get("command").and_then(Item::as_str) == Some(command_text.as_ref())
            && toml_args_match(trove.get("args"), config);
        (true, matches)
    } else {
        let Ok(root) = serde_json::from_str::<Value>(&text) else {
            return (false, false);
        };
        let Some(trove) = root
            .get("mcpServers")
            .and_then(|servers| servers.get("trove"))
        else {
            return (false, false);
        };
        let command_text = command.to_string_lossy();
        let config_text = config.to_string_lossy();
        let matches = trove.get("command").and_then(Value::as_str) == Some(command_text.as_ref())
            && json_args_match(trove.get("args"), config_text.as_ref());
        (true, matches)
    };
    (configured, configured && !matches)
}

fn json_args_match(value: Option<&Value>, config: &str) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|args| args.len() == 1 && args[0].as_str() == Some(config))
}

fn toml_args_match(value: Option<&Item>, config: &Path) -> bool {
    let expected = config.to_string_lossy();
    value.and_then(Item::as_array).is_some_and(|args| {
        args.len() == 1 && args.get(0).and_then(toml_edit::Value::as_str) == Some(expected.as_ref())
    })
}

fn read_json_object(path: &Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| format!("invalid JSON in {}: {error}", path.display()))?;
            if !value.is_object() {
                return Err(format!("{} must contain a JSON object", path.display()));
            }
            Ok(value)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(json!({})),
        Err(error) => Err(format!("failed to read {}: {error}", path.display())),
    }
}

fn install_json_client(path: &Path, command: &Path, config: &Path) -> Result<(), String> {
    let mut root = read_json_object(path)?;
    let object = root
        .as_object_mut()
        .ok_or_else(|| format!("{} must contain a JSON object", path.display()))?;
    let servers = object
        .entry("mcpServers".to_string())
        .or_insert_with(|| json!({}));
    let servers = servers
        .as_object_mut()
        .ok_or_else(|| format!("`mcpServers` in {} must be an object", path.display()))?;
    let trove = servers
        .entry("trove".to_string())
        .or_insert_with(|| json!({}));
    let trove = trove
        .as_object_mut()
        .ok_or_else(|| format!("`mcpServers.trove` in {} must be an object", path.display()))?;
    trove.insert(
        "command".to_string(),
        Value::String(command.display().to_string()),
    );
    trove.insert("args".to_string(), json!([config.display().to_string()]));
    write_json_atomic(path, &root)
}

fn remove_json_client(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let mut root = read_json_object(path)?;
    if let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) {
        servers.remove("trove");
    }
    write_json_atomic(path, &root)
}

fn install_toml_client(path: &Path, command: &Path, config: &Path) -> Result<(), String> {
    let mut document = match fs::read_to_string(path) {
        Ok(text) => text
            .parse::<DocumentMut>()
            .map_err(|error| format!("invalid TOML in {}: {error}", path.display()))?,
        Err(error) if error.kind() == ErrorKind::NotFound => DocumentMut::new(),
        Err(error) => return Err(format!("failed to read {}: {error}", path.display())),
    };
    let servers = document
        .entry("mcp_servers")
        .or_insert(Item::Table(Table::new()));
    let servers = servers
        .as_table_mut()
        .ok_or_else(|| format!("`mcp_servers` in {} must be a table", path.display()))?;
    let trove = servers.entry("trove").or_insert(Item::Table(Table::new()));
    let trove = trove
        .as_table_mut()
        .ok_or_else(|| format!("`mcp_servers.trove` in {} must be a table", path.display()))?;
    trove["command"] = value(command.display().to_string());
    let mut args = Array::new();
    args.push(config.display().to_string());
    trove["args"] = value(args);
    write_atomic(path, document.to_string().as_bytes())
}

fn remove_toml_client(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let mut document = text
        .parse::<DocumentMut>()
        .map_err(|error| format!("invalid TOML in {}: {error}", path.display()))?;
    let mut changed = false;
    if let Some(servers) = document.get_mut("mcp_servers").and_then(Item::as_table_mut) {
        changed = servers.remove("trove").is_some();
    }
    if changed {
        write_atomic(path, document.to_string().as_bytes())?;
    }
    Ok(())
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    let mut content = serde_json::to_string_pretty(value)
        .map_err(|error| format!("failed to encode {}: {error}", path.display()))?;
    content.push('\n');
    write_atomic(path, content.as_bytes())
}

fn write_atomic(path: &Path, content: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid path {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config");
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(
        ".{file_name}.tmp-{}-{sequence}",
        std::process::id()
    ));
    fs::write(&temporary, content)
        .map_err(|error| format!("failed to write {}: {error}", temporary.display()))?;
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("failed to save {}: {error}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        fs::write(path, text).expect("write");
    }

    #[test]
    fn discovers_active_workspace_and_keeps_unavailable_shared_entries() {
        let home = tempdir().unwrap();
        let app_data = tempdir().unwrap();
        let root = tempdir().unwrap();
        write(
            &root.path().join("workspace.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Demo\n  type: workspace\ncollections: []\n",
        );
        let missing = home.path().join("missing");
        write(&config_path(home.path()), &serde_json::json!({"workspaces":{},"shared":{"old":{"path":missing,"edit":false,"run":true}}}).to_string());
        write(&app_data.path().join(crate::recent::RECENT_STATE_FILE), &serde_json::json!({"active_path":root.path(),"workspaces":[{"name":"Demo","path":root.path(),"environments":{}}]}).to_string());
        let view = settings_view_with_recent(home.path(), app_data.path());
        assert_eq!(view.discovered.len(), 1);
        assert!(view.discovered[0].active && view.discovered[0].available);
        assert!(view.shared.contains_key("old"));
    }

    #[test]
    fn shared_paths_cannot_be_rebound_or_collide_with_aliases() {
        let home = tempdir().unwrap();
        let root = tempdir().unwrap();
        write(
            &root.path().join("workspace.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Demo\n  type: workspace\ncollections: []\n",
        );
        let shared = BTreeMap::from([(
            "Demo".to_string(),
            SharedWorkspace {
                path: root.path().canonicalize().unwrap(),
                edit: false,
                run: false,
            },
        )]);
        save_workspace_settings(home.path(), &BTreeMap::new(), Some(&shared)).unwrap();
        let changed = BTreeMap::from([(
            "Demo".to_string(),
            SharedWorkspace {
                path: home.path().to_path_buf(),
                edit: true,
                run: true,
            },
        )]);
        assert!(save_workspace_settings(home.path(), &BTreeMap::new(), Some(&changed)).is_err());
        assert!(
            save_workspace_settings(
                home.path(),
                &BTreeMap::from([("Demo".to_string(), "/tmp/demo".to_string())]),
                None
            )
            .is_err()
        );
        assert_eq!(read_shared(home.path()).unwrap(), shared);
    }

    #[test]
    fn installs_and_uninstalls_the_bundled_command() {
        let home = tempdir().expect("home");
        let source = home.path().join("bundle/trove-mcp");
        write(&source, "#!/bin/sh\n");

        install_command(home.path(), &source).expect("install");

        assert!(command_path(home.path()).is_file());
        assert_eq!(
            fs::read_to_string(version_file(home.path())).expect("version"),
            format!("{MCP_VERSION}\n")
        );
        let view = settings_view(home.path());
        assert!(view.installed);
        assert_eq!(view.installed_version.as_deref(), Some(MCP_VERSION));

        uninstall_command(home.path()).expect("uninstall");
        assert!(!command_path(home.path()).exists());
        assert!(!version_file(home.path()).exists());
    }

    #[test]
    fn saves_workspace_aliases_and_preserves_other_config_fields() {
        let home = tempdir().expect("home");
        let config = config_path(home.path());
        write(
            &config,
            r#"{"workspaces":{"old":"/old"},"policy":{"mode":"read"}}"#,
        );

        save_workspaces(
            home.path(),
            &BTreeMap::from([("demo".to_string(), "/tmp/demo".to_string())]),
        )
        .expect("save");

        let root: Value =
            serde_json::from_str(&fs::read_to_string(&config).expect("read")).expect("json");
        assert_eq!(root["workspaces"]["demo"], "/tmp/demo");
        assert!(root["workspaces"].get("old").is_none());
        assert_eq!(root["policy"]["mode"], "read");
    }

    #[test]
    fn rejects_invalid_aliases_without_overwriting_config() {
        let home = tempdir().expect("home");
        let config = config_path(home.path());
        let original = r#"{"workspaces":{"keep":"/keep"}}"#;
        write(&config, original);

        let error = save_workspaces(
            home.path(),
            &BTreeMap::from([("../escape".to_string(), "/tmp/x".to_string())]),
        )
        .expect_err("invalid alias");
        assert!(error.contains("invalid workspace alias"));
        assert_eq!(fs::read_to_string(&config).expect("read"), original);
    }

    #[test]
    fn json_client_install_updates_only_the_trove_entry() {
        let home = tempdir().expect("home");
        let source = home.path().join("bundle/trove-mcp");
        write(&source, "#!/bin/sh\n");
        install_command(home.path(), &source).expect("install command");
        let cursor = McpClient::Cursor.config_path(home.path());
        write(
            &cursor,
            r#"{"mcpServers":{"other":{"command":"npx","args":["other"]}},"theme":"dark"}"#,
        );

        install_client(home.path(), "cursor").expect("install client");

        let root: Value =
            serde_json::from_str(&fs::read_to_string(&cursor).expect("read")).expect("json");
        assert_eq!(root["theme"], "dark");
        assert_eq!(root["mcpServers"]["other"]["command"], "npx");
        assert_eq!(
            root["mcpServers"]["trove"]["command"],
            command_path(home.path()).display().to_string()
        );
        assert_eq!(
            root["mcpServers"]["trove"]["args"][0],
            config_path(home.path()).display().to_string()
        );
        let view = settings_view(home.path());
        let client = view
            .clients
            .iter()
            .find(|client| client.id == "cursor")
            .expect("cursor");
        assert!(client.configured);
        assert!(!client.needs_update);

        remove_client(home.path(), "cursor").expect("remove client");
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&cursor).expect("read")).expect("json");
        assert!(root["mcpServers"].get("trove").is_none());
        assert_eq!(root["mcpServers"]["other"]["command"], "npx");
    }

    #[test]
    fn codex_toml_install_preserves_other_servers_and_removes_cleanly() {
        let home = tempdir().expect("home");
        let source = home.path().join("bundle/trove-mcp");
        write(&source, "#!/bin/sh\n");
        install_command(home.path(), &source).expect("install command");
        let codex = McpClient::Codex.config_path(home.path());
        write(
            &codex,
            "# keep this comment\n[mcp_servers.other]\ncommand = \"node\"\nargs = [\"other.js\"]\n\n[mcp_servers.trove]\ncommand = \"/old/trove-mcp\"\nargs = [\"/old/config.json\"]\n",
        );
        assert!(
            settings_view(home.path())
                .clients
                .iter()
                .find(|client| client.id == "codex")
                .is_some_and(|client| client.needs_update)
        );

        install_client(home.path(), "codex").expect("install codex");

        let text = fs::read_to_string(&codex).expect("read");
        assert!(text.contains("# keep this comment"));
        assert!(text.contains("[mcp_servers.other]"));
        assert!(text.contains(&command_path(home.path()).display().to_string()));
        let view = settings_view(home.path());
        let client = view
            .clients
            .iter()
            .find(|client| client.id == "codex")
            .expect("codex");
        assert!(client.configured);
        assert!(!client.needs_update);

        remove_client(home.path(), "codex").expect("remove codex");
        let text = fs::read_to_string(&codex).expect("read");
        assert!(!text.contains("[mcp_servers.trove]"));
        assert!(text.contains("[mcp_servers.other]"));
    }

    #[test]
    fn malformed_config_is_reported_and_never_overwritten() {
        let home = tempdir().expect("home");
        let config = config_path(home.path());
        write(&config, "{ broken");

        let view = settings_view(home.path());
        assert!(view.config_error.is_some());

        let error = save_workspaces(
            home.path(),
            &BTreeMap::from([("demo".to_string(), "/tmp/demo".to_string())]),
        )
        .expect_err("malformed config");
        assert!(error.contains("invalid MCP config"));
        assert_eq!(fs::read_to_string(&config).expect("read"), "{ broken");
    }
}
