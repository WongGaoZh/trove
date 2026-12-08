use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const RECENT_STATE_FILE: &str = "recent-workspace.json";
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentTab {
    pub collection_root: String,
    pub request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentWorkspace {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub active_environment: String,
    pub path: String,
    pub environments: BTreeMap<String, String>,
    #[serde(default)]
    pub tabs: Vec<RecentTab>,
    #[serde(default)]
    pub active_tab: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentWorkspaces {
    #[serde(default)]
    pub workspaces: Vec<RecentWorkspace>,
    #[serde(default)]
    pub active_path: Option<String>,
}

pub fn load_recent_workspace(app_data: &Path) -> Result<Option<RecentWorkspace>, String> {
    let Some(state) = load_recent_workspaces(app_data)? else {
        return Ok(None);
    };
    let active = state
        .active_path
        .as_deref()
        .and_then(|path| state.workspaces.iter().find(|entry| entry.path == path))
        .or_else(|| state.workspaces.first());
    Ok(active.cloned())
}

pub fn save_recent_workspace(app_data: &Path, state: &RecentWorkspace) -> Result<(), String> {
    let mut state = state.clone();
    state.path = normalize_path(&state.path);
    save_recent_workspaces(
        app_data,
        &RecentWorkspaces {
            active_path: Some(state.path.clone()),
            workspaces: vec![state],
        },
    )
}

pub fn load_recent_workspaces(app_data: &Path) -> Result<Option<RecentWorkspaces>, String> {
    let path = app_data.join(RECENT_STATE_FILE);
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("failed to read recent workspace: {error}")),
    };
    let value: serde_json::Value = serde_json::from_str(&content)
        .map_err(|error| format!("invalid recent workspace state: {error}"))?;
    if value.get("workspaces").is_some() {
        serde_json::from_value(value)
            .map(Some)
            .map_err(|error| format!("invalid recent workspace state: {error}"))
    } else {
        let mut legacy: RecentWorkspace = serde_json::from_value(value)
            .map_err(|error| format!("invalid recent workspace state: {error}"))?;
        legacy.path = normalize_path(&legacy.path);
        Ok(Some(RecentWorkspaces {
            active_path: Some(legacy.path.clone()),
            workspaces: vec![legacy],
        }))
    }
}

pub fn save_recent_workspaces(app_data: &Path, state: &RecentWorkspaces) -> Result<(), String> {
    fs::create_dir_all(app_data)
        .map_err(|error| format!("failed to create app data directory: {error}"))?;
    let content = serde_json::to_vec_pretty(state)
        .map_err(|error| format!("failed to encode recent workspace: {error}"))?;
    let target = app_data.join(RECENT_STATE_FILE);
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = app_data.join(format!(
        ".{RECENT_STATE_FILE}.tmp-{}-{sequence}",
        std::process::id()
    ));
    fs::write(&temporary, content)
        .map_err(|error| format!("failed to write recent workspace: {error}"))?;
    fs::rename(&temporary, &target)
        .map_err(|error| format!("failed to save recent workspace: {error}"))
}

pub fn upsert_recent_workspace(
    app_data: &Path,
    entry: &RecentWorkspace,
) -> Result<RecentWorkspaces, String> {
    let mut entry = entry.clone();
    entry.path = normalize_path(&entry.path);
    if entry.name.trim().is_empty() {
        entry.name = workspace_name(&entry.path);
    }
    let mut state = load_recent_workspaces(app_data)?.unwrap_or_default();
    state
        .workspaces
        .retain(|candidate| candidate.path != entry.path);
    state.workspaces.insert(0, entry.clone());
    state.active_path = Some(entry.path);
    save_recent_workspaces(app_data, &state)?;
    Ok(state)
}

pub fn remove_recent_workspace(app_data: &Path, path: &str) -> Result<RecentWorkspaces, String> {
    let mut state = load_recent_workspaces(app_data)?.unwrap_or_default();
    let path = normalize_path(path);
    state.workspaces.retain(|entry| entry.path != path);
    if state.active_path.as_deref() == Some(path.as_str()) {
        state.active_path = state.workspaces.first().map(|entry| entry.path.clone());
    }
    save_recent_workspaces(app_data, &state)?;
    Ok(state)
}

fn normalize_path(path: &str) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| PathBuf::from(path))
        .display()
        .to_string()
}

fn workspace_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("My Workspace")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;

    #[test]
    fn missing_recent_state_is_empty() {
        let directory = tempfile::tempdir().expect("tempdir");
        assert_eq!(load_recent_workspace(directory.path()).expect("load"), None);
    }

    #[test]
    fn recent_workspace_round_trips_path_and_environments() {
        let directory = tempfile::tempdir().expect("tempdir");
        let state = RecentWorkspace {
            name: String::new(),
            active_environment: String::new(),
            path: "/tmp/workspace".into(),
            environments: BTreeMap::from([
                ("/tmp/workspace/Alpha".into(), "local".into()),
                ("/tmp/workspace/Beta".into(), "staging".into()),
            ]),
            tabs: vec![RecentTab {
                collection_root: "/tmp/workspace/Alpha".into(),
                request_id: "login".into(),
            }],
            active_tab: Some(0),
        };

        save_recent_workspace(directory.path(), &state).expect("save");

        assert_eq!(
            load_recent_workspace(directory.path()).expect("load"),
            Some(state)
        );
    }

    #[test]
    fn malformed_recent_state_returns_a_clear_error() {
        let directory = tempfile::tempdir().expect("tempdir");
        fs::write(directory.path().join(RECENT_STATE_FILE), "{").expect("write malformed file");

        let error = load_recent_workspace(directory.path()).expect_err("invalid JSON");

        assert!(error.contains("recent workspace"));
    }

    #[test]
    fn older_state_without_tabs_still_loads() {
        let directory = tempfile::tempdir().expect("tempdir");
        fs::write(
            directory.path().join(RECENT_STATE_FILE),
            r#"{"path":"/tmp/workspace","environments":{}}"#,
        )
        .expect("write old state");

        let state = load_recent_workspaces(directory.path())
            .expect("load")
            .expect("state");
        assert_eq!(state.workspaces.len(), 1);
        assert!(state.workspaces[0].tabs.is_empty());
        assert_eq!(state.active_path.as_deref(), Some("/tmp/workspace"));
    }

    #[test]
    fn upsert_keeps_multiple_workspaces_in_recent_order() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = RecentWorkspace {
            name: "First".into(),
            active_environment: String::new(),
            path: directory.path().join("first").display().to_string(),
            environments: BTreeMap::new(),
            tabs: Vec::new(),
            active_tab: None,
        };
        let second = RecentWorkspace {
            name: "Second".into(),
            active_environment: String::new(),
            path: directory.path().join("second").display().to_string(),
            environments: BTreeMap::new(),
            tabs: Vec::new(),
            active_tab: None,
        };

        upsert_recent_workspace(directory.path(), &first).expect("first");
        let state = upsert_recent_workspace(directory.path(), &second).expect("second");

        assert_eq!(state.active_path.as_deref(), Some(second.path.as_str()));
        assert_eq!(
            state
                .workspaces
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Second", "First"]
        );
    }

    #[test]
    fn removing_recent_workspace_does_not_touch_the_workspace_directory() {
        let directory = tempfile::tempdir().expect("tempdir");
        let workspace = directory.path().join("workspace");
        fs::create_dir(&workspace).expect("workspace dir");
        let marker = workspace.join("keep.txt");
        fs::write(&marker, "keep").expect("marker");
        let entry = RecentWorkspace {
            name: "Workspace".into(),
            active_environment: String::new(),
            path: workspace.display().to_string(),
            environments: BTreeMap::new(),
            tabs: Vec::new(),
            active_tab: None,
        };
        upsert_recent_workspace(directory.path(), &entry).expect("save");

        let state = remove_recent_workspace(directory.path(), &entry.path).expect("remove");

        assert!(state.workspaces.is_empty());
        assert!(marker.is_file());
        assert_eq!(fs::read_to_string(marker).expect("marker content"), "keep");
    }
}
