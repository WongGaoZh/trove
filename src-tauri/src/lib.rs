// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
pub mod bridge;
pub mod cancel;
pub mod collection;
pub mod draft;
pub mod execution;
pub mod http;
pub mod logs;
pub mod private;
pub mod postman_native;
pub mod scheduler;
pub mod script;
pub mod variables;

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
            bridge::open_collection,
            bridge::get_request,
            bridge::refresh_request,
            bridge::save_request,
            bridge::save_environment,
            bridge::send_request,
            bridge::cancel_execution,
            bridge::get_history,
            bridge::read_postman_native_git_source
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
