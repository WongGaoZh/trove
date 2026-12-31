use super::{McpConfig, McpServer, SharedWorkspace};
use crate::workspace::Workspace;
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy)]
pub(super) enum Access {
    Read,
    Edit,
    Run,
}

#[derive(Deserialize, Default)]
struct Policy {
    #[serde(default)]
    workspaces: BTreeMap<String, PathBuf>,
    #[serde(default)]
    shared: BTreeMap<String, SharedWorkspace>,
}

impl McpServer {
    pub fn from_file(path: PathBuf) -> Self {
        let mut server = Self::new(McpConfig {
            workspaces: BTreeMap::new(),
        });
        server.config_path = Some(path);
        server
    }

    // Load once per tool call. Never reuse stale grants after a failed reload.
    fn policy(&self) -> Result<Policy, String> {
        let Some(path) = &self.config_path else {
            return Ok(Policy {
                workspaces: self.config.workspaces.clone(),
                ..Default::default()
            });
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Policy::default()),
            Err(e) => return Err(format!("cannot read MCP configuration: {e}")),
        };
        let policy: Policy =
            serde_json::from_slice(&bytes).map_err(|_| "invalid MCP configuration")?;
        if !policy
            .shared
            .keys()
            .chain(policy.workspaces.keys())
            .all(|key| super::valid_alias(key))
        {
            return Err("invalid workspace alias".into());
        }
        if policy
            .shared
            .keys()
            .any(|key| policy.workspaces.contains_key(key))
        {
            return Err("duplicate workspace alias".into());
        }
        Ok(policy)
    }

    pub(super) async fn names(&self) -> Result<Vec<String>, String> {
        let server = self.clone();
        tokio::task::spawn_blocking(move || {
            let policy = server.policy()?;
            let mut names: Vec<_> = policy
                .workspaces
                .into_keys()
                .chain(policy.shared.into_keys())
                .collect();
            names.sort();
            Ok(names)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(super) async fn workspace(&self, alias: &str, access: Access) -> Result<Workspace, String> {
        self.open_with_permissions(alias, access)
            .await
            .map(|(ws, _)| ws)
    }

    pub(super) async fn open_with_permissions(
        &self,
        alias: &str,
        access: Access,
    ) -> Result<(Workspace, serde_json::Value), String> {
        let server = self.clone();
        let alias = alias.to_owned();
        tokio::task::spawn_blocking(move || {
            let policy = server.policy()?;
            if let Some(grant) = policy.shared.get(&alias) {
                match access {
                    Access::Edit if !grant.edit => {
                        return Err("workspace edit permission denied".into());
                    }
                    Access::Run if !grant.run => {
                        return Err("workspace run permission denied".into());
                    }
                    _ => {}
                }
                let root = std::fs::canonicalize(&grant.path)
                    .map_err(|_| "shared workspace unavailable")?;
                if root != grant.path {
                    return Err("shared workspace path changed".into());
                }
                Workspace::open_existing(root)
                    .map(|ws| {
                        (
                            ws,
                            serde_json::json!({"read":true,"edit":grant.edit,"run":grant.run}),
                        )
                    })
                    .map_err(|e| e.to_string())
            } else {
                let config = McpConfig {
                    workspaces: policy.workspaces,
                };
                config.validate().map_err(|e| e.to_string())?;
                let root = config
                    .resolve_workspace(&alias)
                    .map_err(|e| e.to_string())?;
                Workspace::open_existing(root)
                    .map(|ws| (ws, serde_json::json!({"read":true,"edit":true,"run":true})))
                    .map_err(|e| e.to_string())
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn malformed_policy_never_reuses_previous_grants() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.json");
        let server = McpServer::from_file(file.clone());
        for (contents, valid) in [
            (r#"{"shared":{"demo":{"path":"/tmp/demo"}}}"#, true),
            ("{", false),
            (r#"{"shared":{"../bad":{"path":"/tmp/demo"}}}"#, false),
            (
                r#"{"shared":{"demo":{"path":"/tmp/demo"}},"workspaces":{"demo":"/tmp/demo"}}"#,
                false,
            ),
        ] {
            fs::write(&file, contents).unwrap();
            assert_eq!(server.names().await.is_ok(), valid, "{contents}");
        }
        fs::remove_file(file).unwrap();
        assert!(server.names().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn shared_defaults_to_read_only_without_environment_migration() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("config.json");
        fs::write(
            root.join("workspace.yml"),
            "opencollection: 1.0.0\ninfo: {name: Demo, type: workspace}\ncollections: []\n",
        )
        .unwrap();
        fs::write(
            &file,
            serde_json::json!({"shared":{"demo":{"path":root}}}).to_string(),
        )
        .unwrap();
        let server = McpServer::from_file(file);
        server.workspace("demo", Access::Read).await.unwrap();
        assert!(!root.join("environments").exists());
        for access in [Access::Run, Access::Edit] {
            assert!(server.workspace("demo", access).await.is_err());
        }
    }
}
