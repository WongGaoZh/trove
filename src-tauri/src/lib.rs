// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
pub mod bridge;
pub mod cancel;
pub mod collection;
pub mod draft;
pub mod execution;
pub mod execution_service;
pub mod http;
pub mod logs;
pub mod mcp;
pub mod mcp_settings;
pub mod postman_native;
pub mod private;
pub mod recent;
pub mod scheduler;
pub mod script;
pub mod variables;
pub mod watcher;
pub mod workspace;

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(bridge::AppState::default())
        .invoke_handler(tauri::generate_handler![
            greet,
            bridge::get_recent_workspace,
            bridge::get_recent_workspaces,
            bridge::open_collection,
            bridge::save_recent_workspace,
            bridge::remove_recent_workspace,
            bridge::get_mcp_settings,
            bridge::install_mcp_command,
            bridge::uninstall_mcp_command,
            bridge::install_mcp_client,
            bridge::remove_mcp_client,
            bridge::save_mcp_workspaces,
            bridge::create_workspace,
            bridge::rename_workspace,
            bridge::add_collection_member,
            bridge::validate_postman_import_targets,
            bridge::remove_collection_member,
            bridge::reorder_collection_members,
            bridge::get_request,
            bridge::get_variables,
            bridge::refresh_request,
            bridge::save_request,
            bridge::save_collection_source,
            bridge::create_folder,
            bridge::create_request,
            bridge::create_collection,
            bridge::import_postman_collection,
            bridge::import_postman_collections,
            bridge::export_postman_collection,
            bridge::read_postman_native_git_source,
            bridge::list_postman_native_git_collections,
            bridge::looks_like_postman_native_workspace,
            bridge::read_text_file,
            bridge::write_text_file,
            bridge::write_response_file,
            bridge::create_environment,
            bridge::clone_item,
            bridge::clone_request,
            bridge::move_item,
            bridge::rename_item,
            bridge::rename_request,
            bridge::rename_environment,
            bridge::get_item_source,
            bridge::delete_item,
            bridge::delete_environment,
            bridge::get_folder_config,
            bridge::save_folder_config,
            bridge::save_environment_source,
            bridge::save_environment_private,
            bridge::reload_collection,
            bridge::open_terminal,
            bridge::save_environment,
            bridge::send_request,
            bridge::cancel_execution,
            bridge::get_history
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
