use crate::mcp_settings::{self, McpLocations, McpSettingsView};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn home_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .home_dir()
        .map_err(|error| format!("failed to resolve home directory: {error}"))
}

#[tauri::command]
pub async fn get_mcp_settings(app: AppHandle) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || mcp_settings_view(&home, &app))
        .await
        .map_err(|_| "failed to join MCP settings task".to_string())?
}

fn mcp_settings_view(home: &Path, app: &AppHandle) -> Result<McpSettingsView, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("failed to locate app data directory: {error}"))?;
    Ok(mcp_settings::settings_view_with_recent(
        &McpLocations::current(home),
        &app_data,
    ))
}

#[tauri::command]
pub async fn install_mcp_command(app: AppHandle) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || {
        let locations = McpLocations::current(&home);
        let executable = std::env::current_exe()
            .map_err(|error| format!("failed to locate Trove executable: {error}"))?;
        let source = locations.bundled_command_path(&executable);
        mcp_settings::install_command(&locations, &source)?;
        mcp_settings_view(&home, &app)
    })
    .await
    .map_err(|_| "failed to join MCP install task".to_string())?
}

#[tauri::command]
pub async fn uninstall_mcp_command(app: AppHandle) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || {
        mcp_settings::uninstall_command(&McpLocations::current(&home))?;
        mcp_settings_view(&home, &app)
    })
    .await
    .map_err(|_| "failed to join MCP uninstall task".to_string())?
}

#[tauri::command]
pub async fn install_mcp_client(client: String, app: AppHandle) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || {
        mcp_settings::install_client(&McpLocations::current(&home), &client)?;
        mcp_settings_view(&home, &app)
    })
    .await
    .map_err(|_| "failed to join MCP client install task".to_string())?
}

#[tauri::command]
pub async fn remove_mcp_client(client: String, app: AppHandle) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || {
        mcp_settings::remove_client(&McpLocations::current(&home), &client)?;
        mcp_settings_view(&home, &app)
    })
    .await
    .map_err(|_| "failed to join MCP client removal task".to_string())?
}

#[tauri::command]
pub async fn save_mcp_workspaces(
    workspaces: BTreeMap<String, String>,
    shared: Option<BTreeMap<String, crate::mcp::SharedWorkspace>>,
    app: AppHandle,
) -> Result<McpSettingsView, String> {
    let home = home_directory(&app)?;
    tokio::task::spawn_blocking(move || {
        mcp_settings::save_workspace_settings(&home, &workspaces, shared.as_ref())?;
        mcp_settings_view(&home, &app)
    })
    .await
    .map_err(|_| "failed to join MCP workspace save task".to_string())?
}
