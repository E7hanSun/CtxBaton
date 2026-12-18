pub mod adapters;
pub mod commands;
pub mod config_sync;
pub mod db;
pub mod handoff;
pub mod ucf;
pub mod watcher;

use std::sync::{Arc, Mutex};

use crate::commands::AppState;
use crate::db::IndexDb;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let db_path = IndexDb::default_path();
    let index_db = IndexDb::open(&db_path).expect("failed to initialize CtxBaton SQLite index");

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            db: Arc::new(Mutex::new(index_db)),
        })
        .invoke_handler(tauri::generate_handler![
            commands::health_check,
            commands::sync_sessions,
            commands::list_workspaces,
            commands::list_sessions,
            commands::search_sessions,
            commands::get_session_detail,
            commands::get_settings,
            commands::save_settings,
            commands::generate_handoff,
            commands::launch_handoff_target,
            commands::export_handoff_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
