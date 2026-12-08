use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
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
    pub path: String,
    pub environments: BTreeMap<String, String>,
    #[serde(default)]
    pub tabs: Vec<RecentTab>,
    #[serde(default)]
    pub active_tab: Option<usize>,
}

pub fn load_recent_workspace(app_data: &Path) -> Result<Option<RecentWorkspace>, String> {
    let path = app_data.join(RECENT_STATE_FILE);
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("failed to read recent workspace: {error}")),
    };
    serde_json::from_str(&content)
        .map(Some)
        .map_err(|error| format!("invalid recent workspace state: {error}"))
}

pub fn save_recent_workspace(app_data: &Path, state: &RecentWorkspace) -> Result<(), String> {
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

        let state = load_recent_workspace(directory.path())
            .expect("load")
            .expect("state");
        assert!(state.tabs.is_empty());
        assert_eq!(state.active_tab, None);
    }
}
