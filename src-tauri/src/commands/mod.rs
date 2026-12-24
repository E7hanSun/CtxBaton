//! Async Tauri IPC Commands exposed to the React frontend.
//! All I/O and SQLite work runs on Tauri's blocking thread pool so the UI thread never stalls.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

use crate::adapters::{adapter_for, sync_all_adapters_lockfree, DEFAULT_MAX_EVENTS};
use crate::config_sync::{
    inspect_workspace_config, sync_mcp_server, sync_project_rules, ConfigHubSnapshot,
    ConfigSyncResult, SyncMcpRequest, SyncRulesRequest,
};
use crate::db::{IndexDb, WorkspaceSummary};
use crate::handoff::launcher::{
    detect_installed_ides, launch_handoff, open_ide_app as launch_ide_app, DetectedIde,
    LaunchResult,
};
use crate::handoff::llm::compress_with_llm;
use crate::handoff::raw_transfer::{execute_raw_transfer, RawTarget, RawTransferResult};
use crate::handoff::redact::redact_secrets;
use crate::handoff::settings::AppSettings;
use crate::handoff::{
    generate_smart_handoff, write_handoff_file, HandoffOptions, HandoffPackage, HandoffTarget,
};
use crate::ucf::{SearchHit, Session, SessionDetail, SourceTool, SyncSummary};
use crate::updater::{check_updates, download_and_install_update, UpdateInfo, UpdaterState};
use crate::watcher::spawn_backfill_if_pending;

pub struct AppState {
    pub db: Arc<Mutex<IndexDb>>,
}

#[derive(Debug, Serialize)]
pub struct HealthStatus {
    pub app: &'static str,
    pub version: &'static str,
    pub status: &'static str,
}

#[tauri::command]
pub fn health_check() -> HealthStatus {
    HealthStatus {
        app: "CtxBaton",
        version: env!("CARGO_PKG_VERSION"),
        status: "ready",
    }
}

#[tauri::command]
pub async fn sync_sessions(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SyncSummary, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let summary = sync_all_adapters_lockfree(&db);
        spawn_backfill_if_pending(&app, &db, &summary);
        summary
    })
    .await
    .map_err(|e| format!("sync task failed: {e}"))
}

#[tauri::command]
pub async fn list_workspaces(state: State<'_, AppState>) -> Result<Vec<WorkspaceSummary>, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = db.lock().map_err(|e| e.to_string())?;
        guard.list_workspaces().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("list_workspaces task failed: {e}"))?
}

#[tauri::command]
pub async fn list_sessions(
    state: State<'_, AppState>,
    tool_filter: Option<SourceTool>,
    workspace_filter: Option<String>,
    include_archived: Option<bool>,
    include_subagents: Option<bool>,
    limit: Option<usize>,
) -> Result<Vec<Session>, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = db.lock().map_err(|e| e.to_string())?;
        guard
            .list_sessions(
                tool_filter,
                workspace_filter.as_deref(),
                include_archived.unwrap_or(true),
                include_subagents.unwrap_or(false),
                limit.unwrap_or(200),
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("list_sessions task failed: {e}"))?
}

#[tauri::command]
pub async fn search_sessions(
    state: State<'_, AppState>,
    query: String,
    tool_filter: Option<SourceTool>,
    limit: Option<usize>,
) -> Result<Vec<SearchHit>, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = db.lock().map_err(|e| e.to_string())?;
        guard
            .search_sessions(&query, tool_filter, limit.unwrap_or(50))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("search_sessions task failed: {e}"))?
}

/// One indexed session by id, or `None` once it has been pruned. `list_sessions`
/// returns only the newest page, so the UI uses this to tell a selection that
/// lies outside it (an older session, or a subagent run reached through search)
/// from one that was deleted at the source.
#[tauri::command]
pub async fn get_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<Session>, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = db.lock().map_err(|e| e.to_string())?;
        guard.get_session(&session_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("get_session task failed: {e}"))?
}

#[tauri::command]
pub async fn get_session_detail(
    state: State<'_, AppState>,
    session_id: String,
    max_events: Option<usize>,
) -> Result<SessionDetail, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let session = {
            let guard = db.lock().map_err(|e| e.to_string())?;
            guard
                .get_session(&session_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Session not found: {session_id}"))?
        };
        let adapter = adapter_for(session.source_tool);
        adapter
            .load_detail(&session, max_events.unwrap_or(DEFAULT_MAX_EVENTS))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("get_session_detail task failed: {e}"))?
}

#[tauri::command]
pub fn get_autostart_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| e.to_string())?;
    } else {
        mgr.disable().map_err(|e| e.to_string())?;
    }
    mgr.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_settings() -> Result<AppSettings, String> {
    tauri::async_runtime::spawn_blocking(AppSettings::load)
        .await
        .map_err(|e| format!("get_settings failed: {e}"))
}

#[tauri::command]
pub async fn save_settings(settings: AppSettings) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || settings.save())
        .await
        .map_err(|e| format!("save_settings failed: {e}"))?
}

#[tauri::command]
pub async fn detect_ides(state: State<'_, AppState>) -> Result<Vec<DetectedIde>, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let counts = db
            .lock()
            .ok()
            .and_then(|g| g.count_by_tool().ok())
            .unwrap_or((0, 0, 0));
        let settings = AppSettings::load();
        detect_installed_ides(counts, &settings)
    })
    .await
    .map_err(|e| format!("detect_ides failed: {e}"))
}

#[tauri::command]
pub async fn open_ide_app(tool: SourceTool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || launch_ide_app(tool))
        .await
        .map_err(|e| format!("open_ide_app failed: {e}"))?
}

#[tauri::command]
pub async fn generate_handoff(
    state: State<'_, AppState>,
    session_id: String,
    options: HandoffOptions,
) -> Result<HandoffPackage, String> {
    let db = Arc::clone(&state.db);
    let use_llm = options.use_llm;
    let target = options.target;
    let custom_next = options.custom_next_step.clone();

    let (detail, mut pkg) = tauri::async_runtime::spawn_blocking(move || {
        let session = {
            let guard = db.lock().map_err(|e| e.to_string())?;
            guard
                .get_session(&session_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Session not found: {session_id}"))?
        };
        let adapter = adapter_for(session.source_tool);
        let detail = adapter
            .load_detail(&session, DEFAULT_MAX_EVENTS)
            .map_err(|e| e.to_string())?;
        let pkg = generate_smart_handoff(&detail, &options);
        Ok::<_, String>((detail, pkg))
    })
    .await
    .map_err(|e| format!("generate_handoff task failed: {e}"))??;

    if use_llm {
        let app_settings = AppSettings::load();
        let (ai_md, model_label) = compress_with_llm(
            &app_settings.llm,
            &detail,
            pkg.repo_snapshot.as_ref(),
            target,
            custom_next.as_deref(),
        )
        .await?;

        // Ensure AI-compressed briefs retain the canonical CtxBaton header & metadata
        // so `stamp_handoff_target` stamps the chosen target identically to rule drafts.
        let final_md = if ai_md.trim_start().starts_with("# Context Handoff (") {
            ai_md
        } else {
            let mut header = if target == HandoffTarget::Generic {
                format!(
                    "# Context Handoff (from {})\n\n",
                    detail.session.source_tool.display_name()
                )
            } else {
                format!(
                    "# Context Handoff ({} → {})\n\n",
                    detail.session.source_tool.display_name(),
                    target.display_name()
                )
            };
            header.push_str("## 0. Session Metadata\n");
            header.push_str(&format!(
                "- **Source**: {} (`{}`)\n",
                detail.session.source_tool.display_name(),
                detail.session.native_id
            ));
            if let Some(ws) = &detail.session.workspace_path {
                header.push_str(&format!("- **Workspace**: `{ws}`\n"));
            }
            if let Some(branch) = pkg
                .repo_snapshot
                .as_ref()
                .and_then(|r| r.git_branch.as_deref())
                .or(detail.session.git_branch.as_deref())
            {
                header.push_str(&format!("- **Git Branch**: `{branch}`\n"));
            }
            header.push('\n');
            header.push_str(&ai_md);
            header
        };

        pkg.estimated_tokens = (final_md.chars().count() as f64 / 3.8).ceil() as usize;
        pkg.markdown = final_md;
        pkg.compression_mode = format!("llm:{model_label}");
    }

    Ok(pkg)
}

#[tauri::command]
pub async fn launch_handoff_target(
    app: AppHandle,
    target: HandoffTarget,
    workspace_path: Option<String>,
    title: String,
    markdown: String,
) -> Result<LaunchResult, String> {
    let settings = AppSettings::load();
    // The title is derived from the first user message and is passed on to the target tool.
    let (title, _) = redact_secrets(&title);
    launch_handoff(
        Some(&app),
        target,
        workspace_path.as_deref(),
        &title,
        &markdown,
        &settings.launcher,
    )
    .await
}

#[tauri::command]
pub async fn raw_native_transfer(
    state: State<'_, AppState>,
    session_id: String,
    target: RawTarget,
    launch_now: bool,
) -> Result<RawTransferResult, String> {
    let db = Arc::clone(&state.db);
    tauri::async_runtime::spawn_blocking(move || {
        let session = {
            let guard = db.lock().map_err(|e| e.to_string())?;
            guard
                .get_session(&session_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("Session not found: {session_id}"))?
        };
        let adapter = adapter_for(session.source_tool);
        let detail = adapter
            .load_detail(&session, DEFAULT_MAX_EVENTS)
            .map_err(|e| e.to_string())?;
        let settings = AppSettings::load();
        execute_raw_transfer(&detail, target, launch_now, settings.launcher.terminal)
    })
    .await
    .map_err(|e| format!("raw_native_transfer task failed: {e}"))?
}

#[tauri::command]
pub async fn export_handoff_file(
    workspace_path: String,
    markdown: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || write_handoff_file(&workspace_path, &markdown))
        .await
        .map_err(|e| format!("export_handoff_file task failed: {e}"))?
}

#[tauri::command]
pub async fn inspect_config_hub(workspace_path: String) -> Result<ConfigHubSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || inspect_workspace_config(&workspace_path))
        .await
        .map_err(|e| format!("inspect_config_hub task failed: {e}"))?
}

#[tauri::command]
pub async fn sync_rules(request: SyncRulesRequest) -> Result<ConfigSyncResult, String> {
    tauri::async_runtime::spawn_blocking(move || sync_project_rules(&request))
        .await
        .map_err(|e| format!("sync_rules task failed: {e}"))?
}

#[tauri::command]
pub async fn sync_mcp(request: SyncMcpRequest) -> Result<ConfigSyncResult, String> {
    tauri::async_runtime::spawn_blocking(move || sync_mcp_server(&request))
        .await
        .map_err(|e| format!("sync_mcp task failed: {e}"))?
}

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub async fn check_for_updates(
    app: AppHandle,
    state: State<'_, UpdaterState>,
) -> Result<UpdateInfo, String> {
    check_updates(&app, &state).await
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, UpdaterState>,
) -> Result<(), String> {
    download_and_install_update(&app, &state).await
}
