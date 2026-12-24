pub mod adapters;
pub mod commands;
pub mod config_sync;
pub mod db;
pub mod handoff;
pub mod ucf;
pub mod updater;
pub mod watcher;

use std::sync::{Arc, Mutex};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::adapters::sync_all_adapters_lockfree;
use crate::commands::AppState;
use crate::db::IndexDb;
use crate::updater::UpdaterState;

fn focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn trigger_quick_handoff(app: &AppHandle) {
    focus_main_window(app);
    let _ = app.emit("ctxbaton://quick-handoff", ());
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let db_path = IndexDb::default_path();
    let index_db = IndexDb::open(&db_path).expect("failed to initialize CtxBaton SQLite index");
    let shared_db = Arc::new(Mutex::new(index_db));
    let setup_db = Arc::clone(&shared_db);

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState { db: shared_db })
        .manage(UpdaterState::default())
        .setup(move |app| {
            let handle = app.handle().clone();

            // 1. Start debounced real-time file watcher
            watcher::start_background_watcher(handle.clone(), Arc::clone(&setup_db));

            // 2. Setup System Tray Icon (macOS Menu Bar / Windows System Tray)
            #[cfg(target_os = "macos")]
            let quick_label = "Quick Handoff (⌘⇧H)";
            #[cfg(not(target_os = "macos"))]
            let quick_label = "Quick Handoff (Ctrl+Shift+H)";
            let quick_item =
                MenuItem::with_id(app, "quick_handoff", quick_label, true, None::<&str>)?;
            let show_item =
                MenuItem::with_id(app, "show", "Open CtxBaton", true, None::<&str>)?;
            let sync_item =
                MenuItem::with_id(app, "sync", "Sync Sessions Now", true, None::<&str>)?;
            let update_item =
                MenuItem::with_id(app, "check_updates", "Check for Updates…", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit CtxBaton", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&quick_item, &show_item, &sync_item, &update_item, &quit_item],
            )?;

            let tray_db = Arc::clone(&setup_db);
            let mut tray_builder = TrayIconBuilder::with_id("ctxbaton-tray")
                .tooltip("CtxBaton — Cross-IDE Context Hub")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "quick_handoff" => trigger_quick_handoff(app),
                    "show" => focus_main_window(app),
                    "sync" => {
                        let app_clone = app.clone();
                        let db_clone = Arc::clone(&tray_db);
                        std::thread::spawn(move || {
                            let summary = sync_all_adapters_lockfree(&db_clone);
                            let _ = app_clone.emit(watcher::SESSIONS_UPDATED_EVENT, &summary);
                            watcher::spawn_backfill_if_pending(&app_clone, &db_clone, &summary);
                        });
                    }
                    "check_updates" => {
                        focus_main_window(app);
                        let _ = app.emit("ctxbaton://check-updates", ());
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        focus_main_window(tray.app_handle());
                    }
                });

            #[cfg(target_os = "macos")]
            {
                if let Ok(tray_icon) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
                {
                    tray_builder = tray_builder.icon_templated(tray_icon);
                } else if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
            }
            let _ = tray_builder.build(app);

            // 3. Register Global Shortcut: Cmd+Shift+H (macOS) / Ctrl+Shift+H (Windows/Linux)
            #[cfg(target_os = "macos")]
            let shortcut = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyH);
            #[cfg(not(target_os = "macos"))]
            let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyH);
            let shortcut_handle = handle.clone();
            if let Err(err) = app.global_shortcut().on_shortcut(shortcut, move |_app, _sc, ev| {
                if ev.state == ShortcutState::Pressed {
                    trigger_quick_handoff(&shortcut_handle);
                }
            }) {
                eprintln!("[ctxbaton] global shortcut unavailable: {err}");
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep CtxBaton resident in the menu bar when user closes the window
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::health_check,
            commands::sync_sessions,
            commands::list_workspaces,
            commands::list_sessions,
            commands::search_sessions,
            commands::get_session,
            commands::get_session_detail,
            commands::get_autostart_enabled,
            commands::set_autostart_enabled,
            commands::get_settings,
            commands::save_settings,
            commands::detect_ides,
            commands::open_ide_app,
            commands::generate_handoff,
            commands::launch_handoff_target,
            commands::raw_native_transfer,
            commands::export_handoff_file,
            commands::inspect_config_hub,
            commands::sync_rules,
            commands::sync_mcp,
            commands::get_app_version,
            commands::check_for_updates,
            commands::install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
