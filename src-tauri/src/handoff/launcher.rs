//! One-click target IDE / CLI launcher for Smart Handoff & Raw Resume.
//!
//! - Claude Code / Codex: writes `.ctxbaton/handoff.md` and opens macOS iTerm2 or Terminal.app
//!   directly in the workspace running `claude` / `codex`.
//! - Google Antigravity: calls local Connect HTTP+JSON `ConversationService/CreateConversation`
//!   when `ANTIGRAVITY_LS_ADDRESS` + `ANTIGRAVITY_CSRF_TOKEN` are available; otherwise falls back
//!   to exporting `.ctxbaton/handoff.md`, copying to clipboard, and opening the Antigravity app.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::db::{classify_workspace_group, SCRATCHPAD_WORKSPACE_ID};
use crate::handoff::settings::{
    AntigravityLaunchMode, AppSettings, ClaudeLaunchMode, CodexLaunchMode, LauncherSettings,
    TerminalPreference,
};
use crate::handoff::{stamp_handoff_target, write_handoff_file, HandoffTarget};
use crate::ucf::SourceTool;

#[derive(Debug, Clone, Serialize)]
pub struct HandoffProgressEvent {
    pub step: &'static str, // "preparing" | "seeding" | "opening" | "done" | "error"
    pub target: HandoffTarget,
    pub detail: String,
}

fn emit_progress(app: Option<&AppHandle>, step: &'static str, target: HandoffTarget, detail: impl Into<String>) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "ctxbaton://handoff-progress",
            HandoffProgressEvent {
                step,
                target,
                detail: detail.into(),
            },
        );
    }
}

#[cfg(target_os = "macos")]
const BUNDLED_CODEX_CANDIDATES: &[&str] = &[
    "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    "/Applications/Codex.app/Contents/Resources/codex",
    "/Applications/Codex.app/Contents/MacOS/codex",
];

/// Prefer an intact absolute Codex binary over a potentially broken PATH shim.
pub fn resolve_codex_binary() -> String {
    #[cfg(target_os = "macos")]
    {
        for candidate in BUNDLED_CODEX_CANDIDATES {
            if Path::new(candidate).is_file() {
                return (*candidate).to_string();
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("codex.cmd"));
            candidates.push(PathBuf::from(&appdata).join("npm").join("codex.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join("Programs").join("Codex").join("codex.exe"));
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("OpenAI Codex")
                    .join("resources")
                    .join("codex.exe"),
            );
        }
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("codex.exe"));
        }
        for p in candidates {
            if p.is_file() {
                return p.to_string_lossy().to_string();
            }
        }
    }
    "codex".to_string()
}

/// Resolve `claude` binary across common install locations so packaged apps work
/// even when GUI apps do not inherit shell PATH.
pub fn resolve_claude_binary() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("claude.exe"));
            candidates.push(home.join(".claude").join("local").join("claude.exe"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("claude.cmd"));
            candidates.push(PathBuf::from(&appdata).join("npm").join("claude.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("claude-code")
                    .join("claude.exe"),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("claude"));
            candidates.push(home.join(".claude").join("local").join("claude"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
        candidates.push(PathBuf::from("/usr/local/bin/claude"));
    }

    for p in candidates {
        if p.is_file() {
            return p.to_string_lossy().to_string();
        }
    }
    "claude".to_string()
}

/// Resolve official `agy` (Antigravity CLI) binary if installed.
pub fn resolve_agy_binary() -> Option<String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("agy.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Programs")
                    .join("Antigravity")
                    .join("agy.exe"),
            );
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(&appdata).join("npm").join("agy.cmd"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".local").join("bin").join("agy"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
        candidates.push(PathBuf::from("/usr/local/bin/agy"));
    }

    for p in candidates {
        if p.is_file() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

pub fn has_codex_desktop_app() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex").is_file()
            || Path::new("/Applications/Codex.app").is_dir()
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs");
            return base.join("Codex").join("Codex.exe").is_file()
                || base.join("OpenAI Codex").join("Codex.exe").is_file();
        }
        false
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

pub fn has_claude_desktop_app() -> bool {
    detect_claude_desktop_path().is_some()
}

pub fn detect_codex_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/Codex.app",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
        ] {
            if Path::new(p).exists() {
                return Some(p.to_string());
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs");
            for p in [
                base.join("Codex").join("Codex.exe"),
                base.join("OpenAI Codex").join("Codex.exe"),
            ] {
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

pub fn detect_claude_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Claude.app").is_dir() {
            return Some("/Applications/Claude.app".to_string());
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let root = PathBuf::from(local);
            for p in [
                root.join("AnthropicClaude").join("Claude.exe"),
                root.join("Programs").join("Claude").join("Claude.exe"),
            ] {
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

pub fn detect_antigravity_desktop_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/Antigravity.app",
            "/Applications/Antigravity IDE.app",
        ] {
            if Path::new(p).is_dir() {
                return Some(p.to_string());
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let exe = PathBuf::from(local)
                .join("Programs")
                .join("Antigravity")
                .join("Antigravity.exe");
            if exe.is_file() {
                return Some(exe.to_string_lossy().to_string());
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

fn find_in_path(binary_name: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
        #[cfg(target_os = "windows")]
        {
            for ext in ["exe", "cmd", "bat"] {
                let win_candidate = dir.join(format!("{binary_name}.{ext}"));
                if win_candidate.is_file() {
                    return Some(win_candidate.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

fn detect_cli_binary(tool: SourceTool) -> Option<String> {
    match tool {
        SourceTool::ClaudeCode => {
            let resolved = resolve_claude_binary();
            if Path::new(&resolved).is_file() {
                Some(resolved)
            } else {
                find_in_path("claude")
            }
        }
        SourceTool::Codex => {
            let resolved = resolve_codex_binary();
            if Path::new(&resolved).is_file() {
                Some(resolved)
            } else {
                find_in_path("codex")
            }
        }
        SourceTool::Antigravity => resolve_agy_binary().or_else(|| find_in_path("agy")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedIde {
    pub tool: SourceTool,
    pub display_name: String,
    pub detected: bool,
    pub enabled: bool,
    pub desktop_app_installed: bool,
    pub desktop_app_path: Option<String>,
    pub cli_installed: bool,
    pub cli_path: Option<String>,
    pub data_dir_exists: bool,
    pub data_dir_path: Option<String>,
    pub session_count: usize,
}

/// Auto-detect which supported AI IDEs / CLIs are installed on this machine
/// and combine with user enable/disable overrides.
pub fn detect_installed_ides(
    counts: (usize, usize, usize),
    settings: &AppSettings,
) -> Vec<DetectedIde> {
    let home = dirs::home_dir();
    let (cc_count, codex_count, agy_count) = counts;

    let specs: [(SourceTool, Option<String>, Option<PathBuf>, usize); 3] = [
        (
            SourceTool::Antigravity,
            detect_antigravity_desktop_path(),
            home.as_ref().map(|h| h.join(".gemini").join("antigravity")),
            agy_count,
        ),
        (
            SourceTool::Codex,
            detect_codex_desktop_path(),
            home.as_ref().map(|h| h.join(".codex")),
            codex_count,
        ),
        (
            SourceTool::ClaudeCode,
            detect_claude_desktop_path(),
            home.as_ref().map(|h| h.join(".claude")),
            cc_count,
        ),
    ];

    let mut out = Vec::with_capacity(3);
    for (tool, desktop_path, data_dir, session_count) in specs {
        let cli_path = detect_cli_binary(tool);
        let data_dir_exists = data_dir.as_ref().map(|p| p.exists()).unwrap_or(false);
        let desktop_app_installed = desktop_path.is_some();
        let cli_installed = cli_path.is_some();
        let detected =
            desktop_app_installed || cli_installed || (data_dir_exists && session_count > 0);
        let enabled = settings
            .tool_overrides
            .get(tool.as_str())
            .copied()
            .unwrap_or(detected);

        out.push(DetectedIde {
            tool,
            display_name: tool.display_name().to_string(),
            detected,
            enabled,
            desktop_app_installed,
            desktop_app_path: desktop_path,
            cli_installed,
            cli_path,
            data_dir_exists,
            data_dir_path: data_dir.map(|p| p.to_string_lossy().to_string()),
            session_count,
        });
    }

    out.sort_by_key(|item| (!item.detected, !item.enabled));
    out
}

/// Launch or focus a supported IDE desktop app directly from Settings.
pub fn open_ide_app(tool: SourceTool) -> Result<(), String> {
    match tool {
        SourceTool::Antigravity => open_antigravity_app(None),
        SourceTool::ClaudeCode => open_claude_desktop_app(),
        SourceTool::Codex => open_codex_desktop_app(),
    }
}

fn open_codex_desktop_app() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Codex.app").is_dir() {
            Command::new("open")
                .args(["-a", "Codex"])
                .status()
                .map_err(|e| format!("open Codex failed: {e}"))?;
            return Ok(());
        }
        let codex_bin = resolve_codex_binary();
        if Path::new(&codex_bin).is_file() {
            let status = Command::new(&codex_bin)
                .arg("app")
                .status()
                .map_err(|e| format!("codex app failed: {e}"))?;
            if status.success() {
                return Ok(());
            }
        }
        open_url_or_path("codex://")
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(exe) = detect_codex_desktop_path() {
            Command::new(&exe)
                .spawn()
                .map_err(|e| format!("spawn Codex.exe failed: {e}"))?;
            return Ok(());
        }
        open_url_or_path("codex://")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        open_url_or_path("codex://")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchResult {
    pub launched: bool,
    pub method: String,
    pub message: String,
    pub handoff_file: Option<String>,
    pub conversation_id: Option<String>,
}

/// Resolve the working directory for launching the target IDE:
/// - If the source session has a real project workspace, strictly preserve it.
/// - If the source session is ephemeral / has no workspace, never inherit CtxBaton's
///   own process cwd (`src-tauri`); route into the target IDE's own native scratch directory.
pub fn resolve_target_cwd(
    target: HandoffTarget,
    workspace_path: Option<&str>,
    title: &str,
) -> Option<String> {
    let home = dirs::home_dir()?;
    resolve_target_cwd_in_home(&home, target, workspace_path, title)
}

fn resolve_target_cwd_in_home(
    home: &Path,
    target: HandoffTarget,
    workspace_path: Option<&str>,
    title: &str,
) -> Option<String> {
    if let Some(ws) = workspace_path.map(str::trim).filter(|s| !s.is_empty())
        && Path::new(ws).is_dir()
        && classify_workspace_group(ws) != SCRATCHPAD_WORKSPACE_ID
    {
        return Some(ws.to_string());
    }

    let slug = sanitize_slug(title);
    let date_str = Local::now().format("%Y-%m-%d").to_string();

    let dir: PathBuf = match target {
        HandoffTarget::Codex => home
            .join("Documents")
            .join("Codex")
            .join(&date_str)
            .join(&slug),
        HandoffTarget::ClaudeCode => home
            .join(".claude")
            .join("scratch")
            .join(format!("{date_str}-{slug}")),
        HandoffTarget::Antigravity | HandoffTarget::Generic => return None,
    };

    let _ = std::fs::create_dir_all(&dir);
    Some(dir.to_string_lossy().to_string())
}

fn sanitize_slug(title: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        format!("handoff-{}", Local::now().format("%H%M%S"))
    } else {
        trimmed.to_string()
    }
}

/// Strip repeated handoff prefixes (`交接：`, `Handoff:`) so multi-hop round-trip
/// handoffs never stack into `交接：交接：...`.
fn strip_handoff_prefix(title: &str) -> String {
    let mut cur = title.trim();
    while let Some(rest) = cur
        .strip_prefix("交接：")
        .or_else(|| cur.strip_prefix("交接:"))
        .or_else(|| cur.strip_prefix("Handoff:"))
        .or_else(|| cur.strip_prefix("Handoff："))
    {
        cur = rest.trim();
    }
    cur.to_string()
}

fn paste_shortcut_hint() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘V"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+V"
    }
}

pub async fn launch_handoff(
    app: Option<&AppHandle>,
    target: HandoffTarget,
    workspace_path: Option<&str>,
    title: &str,
    markdown: &str,
    settings: &LauncherSettings,
) -> Result<LaunchResult, String> {
    emit_progress(
        app,
        "preparing",
        target,
        "Writing .ctxbaton/handoff.md & resolving target workspace…",
    );
    let stamped_markdown = stamp_handoff_target(markdown, target);
    let markdown = stamped_markdown.as_str();
    let resolved_cwd = resolve_target_cwd(target, workspace_path, title);
    let handoff_file = match resolved_cwd.as_deref() {
        Some(ws) => Some(write_handoff_file(ws, markdown)?),
        None => None,
    };

    match target {
        HandoffTarget::ClaudeCode => {
            let _ = copy_to_clipboard(markdown);
            let use_desktop = match settings.claude_launch_mode {
                ClaudeLaunchMode::DesktopApp => true,
                ClaudeLaunchMode::TerminalCli => false,
                ClaudeLaunchMode::Auto => has_claude_desktop_app(),
            };

            let claude_bin = resolve_claude_binary();

            if use_desktop {
                // A session is created headlessly only where Claude already trusts the
                // folder: `claude -p` skips the trust prompt and runs the folder's hooks.
                let seedable = resolved_cwd
                    .clone()
                    .filter(|ws| claude_trusts_workspace(ws));
                let mut failure: Option<String> = None;
                if let Some(ws) = seedable {
                    emit_progress(
                        app,
                        "seeding",
                        target,
                        "Injecting handoff context into Claude Code & creating session…",
                    );
                    let seed_prompt = format!(
                        "{}\n\n{CLAUDE_SEED_TOOLS_NOTE}",
                        handoff_seed_prompt(title, markdown)
                    );
                    let bin = claude_bin.clone();
                    let seeded = tauri::async_runtime::spawn_blocking(move || {
                        seed_claude_session(&bin, &ws, &seed_prompt, CLAUDE_SEED_TIMEOUT)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("claude seed task failed: {e}")));

                    match seeded {
                        Ok(session_id) => {
                            emit_progress(
                                app,
                                "opening",
                                target,
                                "Opening the session in Claude Desktop…",
                            );
                            let (method, msg) = if open_url_or_path(&claude_resume_link(
                                &session_id,
                            ))
                            .is_ok()
                            {
                                (
                                    "claude_desktop_session",
                                    format!("已在 Claude 创建会话并打开（{session_id}）。"),
                                )
                            } else {
                                // The session exists; with no app to take the link,
                                // continue it in a terminal.
                                open_in_terminal(
                                    resolved_cwd.as_deref(),
                                    &claude_bin,
                                    &["--resume", &session_id],
                                    settings.terminal,
                                )
                                .map_err(|e| {
                                    format!("已创建会话（{session_id}），但未能打开：{e}")
                                })?;
                                (
                                    "claude_cli_session",
                                    format!(
                                        "已创建会话（{session_id}），未能在 Claude 桌面端打开，已在终端继续。"
                                    ),
                                )
                            };
                            emit_progress(app, "done", target, msg.clone());
                            return Ok(LaunchResult {
                                launched: true,
                                method: method.to_string(),
                                message: msg,
                                handoff_file,
                                conversation_id: Some(session_id),
                            });
                        }
                        Err(e) => failure = Some(e),
                    }
                }

                // No session: a draft in the workspace that asks Claude to read the brief
                // (Claude has the user confirm the folder), or failing that just the app.
                emit_progress(
                    app,
                    "opening",
                    target,
                    "Opening a Claude Desktop draft in the workspace…",
                );
                let draft_opened = resolved_cwd.as_deref().is_some_and(|ws| {
                    open_deep_link(&claude_draft_link(ws, CLAUDE_READ_HANDOFF_PROMPT)).is_ok()
                });
                let method = match (&failure, draft_opened) {
                    (Some(_), _) => "claude_desktop_fallback",
                    (None, true) => "claude_desktop_draft",
                    (None, false) => "claude_desktop",
                };
                let prefix = failure
                    .map(|reason| format!("自动建会话失败（{reason}），"))
                    .unwrap_or_default();
                let msg = if draft_opened {
                    format!("{prefix}已在 Claude 打开该工作区的草稿，发送即可继续。")
                } else {
                    open_claude_desktop_app()?;
                    format!(
                        "{prefix}已打开 Claude，交接包已复制（按 {} 粘贴即可继续）。",
                        paste_shortcut_hint()
                    )
                };
                emit_progress(app, "done", target, msg.clone());
                return Ok(LaunchResult {
                    launched: true,
                    method: method.to_string(),
                    message: msg,
                    handoff_file,
                    conversation_id: None,
                });
            }

            emit_progress(app, "seeding", target, "Preparing Claude Code CLI session…");
            let prompt = if handoff_file.is_some() {
                CLAUDE_READ_HANDOFF_PROMPT
            } else {
                "请继续此交接任务（交接包已复制到剪贴板）。"
            };
            emit_progress(app, "opening", target, "Opening terminal for Claude Code…");
            open_in_terminal(resolved_cwd.as_deref(), &claude_bin, &[prompt], settings.terminal)?;
            let msg = "已在终端启动 Claude Code。".to_string();
            emit_progress(app, "done", target, msg.clone());
            Ok(LaunchResult {
                launched: true,
                method: "terminal_cli".to_string(),
                message: msg,
                handoff_file,
                conversation_id: None,
            })
        }
        HandoffTarget::Codex => {
            let codex_bin = resolve_codex_binary();
            let use_desktop = match settings.codex_launch_mode {
                CodexLaunchMode::DesktopApp => true,
                CodexLaunchMode::TerminalCli => false,
                CodexLaunchMode::Auto => has_codex_desktop_app(),
            };

            if use_desktop {
                let _ = copy_to_clipboard(markdown);
                let seed_prompt = handoff_seed_prompt(title, markdown);
                let ws_owned = resolved_cwd.clone();
                let bin_clone = codex_bin.clone();

                emit_progress(
                    app,
                    "seeding",
                    target,
                    "Injecting handoff context into Codex & creating session…",
                );

                // Create a REAL persisted Codex thread via `codex exec --json` and open it directly in Codex Desktop via `codex://threads/<id>`!
                let seed_res = tauri::async_runtime::spawn_blocking(move || {
                    seed_codex_desktop_thread(&bin_clone, ws_owned.as_deref(), &seed_prompt)
                })
                .await
                .map_err(|e| format!("codex seed task failed: {e}"))?;

                match seed_res {
                    Ok(thread_id) => {
                        emit_progress(
                            app,
                            "opening",
                            target,
                            format!("Opening Codex thread {thread_id}…"),
                        );
                        let deep_link = format!("codex://threads/{thread_id}");
                        let _ = open_url_or_path(&deep_link);
                        let msg = format!("已在 Codex 创建会话并打开（{thread_id}）。");
                        emit_progress(app, "done", target, msg.clone());
                        return Ok(LaunchResult {
                            launched: true,
                            method: "codex_desktop_thread".to_string(),
                            message: msg,
                            handoff_file,
                            conversation_id: Some(thread_id),
                        });
                    }
                    Err(seed_err) => {
                        emit_progress(
                            app,
                            "opening",
                            target,
                            "Opening Codex Desktop App with clipboard fallback…",
                        );
                        let mut cmd = Command::new(&codex_bin);
                        cmd.arg("app");
                        if let Some(ws) = resolved_cwd.as_deref() {
                            cmd.arg(ws);
                        }
                        hide_windows_console(&mut cmd);
                        let _ = cmd.status();
                        let msg = format!(
                            "自动建会话失败（{seed_err}），已打开 Codex 并复制交接包。"
                        );
                        emit_progress(app, "done", target, msg.clone());
                        return Ok(LaunchResult {
                            launched: true,
                            method: "codex_desktop_fallback".to_string(),
                            message: msg,
                            handoff_file,
                            conversation_id: None,
                        });
                    }
                }
            }

            let _ = copy_to_clipboard(markdown);
            emit_progress(app, "seeding", target, "Preparing Codex CLI command…");
            let prompt = if handoff_file.is_some() {
                "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。"
            } else {
                "请继续此交接任务（交接包已复制到剪贴板）。"
            };
            emit_progress(app, "opening", target, "Opening terminal for Codex CLI…");
            open_in_terminal(resolved_cwd.as_deref(), &codex_bin, &[prompt], settings.terminal)?;
            let msg = "已在终端启动 OpenAI Codex CLI。".to_string();
            emit_progress(app, "done", target, msg.clone());
            Ok(LaunchResult {
                launched: true,
                method: "terminal_cli".to_string(),
                message: msg,
                handoff_file,
                conversation_id: None,
            })
        }
        HandoffTarget::Antigravity => {
            let _ = copy_to_clipboard(markdown);
            let real_ws = resolved_cwd.as_deref();

            // Optional CLI mode when explicitly chosen in Settings
            if settings.antigravity_launch_mode == AntigravityLaunchMode::TerminalCli
                && let Some(agy_bin) = resolve_agy_binary()
            {
                emit_progress(
                    app,
                    "seeding",
                    target,
                    "Starting official Antigravity CLI (`agy`) session…",
                );
                // Always write a handoff file when launching `agy` so we never stuff
                // multi-line Markdown into AppleScript / PowerShell command arguments.
                let cli_handoff_file = if let Some(ref f) = handoff_file {
                    Some(f.clone())
                } else {
                    dirs::home_dir()
                        .and_then(|h| write_handoff_file(&h.to_string_lossy(), markdown).ok())
                };
                let prompt = if handoff_file.is_some() {
                    "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。".to_string()
                } else if let Some(ref path) = cli_handoff_file {
                    format!(
                        "请先阅读 {path} 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。"
                    )
                } else {
                    "请继续此交接任务（交接包已复制到剪贴板）。".to_string()
                };
                let mut args: Vec<&str> = Vec::new();
                if let Some(ws) = real_ws {
                    args.push("--add-dir");
                    args.push(ws);
                }
                args.push("-i");
                args.push(&prompt);

                emit_progress(
                    app,
                    "opening",
                    target,
                    "Opening terminal with official `agy` CLI…",
                );
                if open_in_terminal(real_ws, &agy_bin, &args, settings.terminal).is_ok() {
                    let msg = "已在终端启动 Antigravity CLI。".to_string();
                    emit_progress(app, "done", target, msg.clone());
                    return Ok(LaunchResult {
                        launched: true,
                        method: "antigravity_cli".to_string(),
                        message: msg,
                        handoff_file: cli_handoff_file,
                        conversation_id: None,
                    });
                }
            }

            // Default Desktop App mode:
            // 1. If local ConversationService credentials are configured, create conversation directly
            let ls_addr = if !settings.antigravity_ls_address.trim().is_empty() {
                Some(settings.antigravity_ls_address.trim().to_string())
            } else {
                std::env::var("ANTIGRAVITY_LS_ADDRESS")
                    .ok()
                    .filter(|s| !s.is_empty())
            };
            let csrf = if !settings.antigravity_csrf_token.trim().is_empty() {
                Some(settings.antigravity_csrf_token.trim().to_string())
            } else {
                std::env::var("ANTIGRAVITY_CSRF_TOKEN")
                    .ok()
                    .filter(|s| !s.is_empty())
            };

            if let (Some(addr), Some(token)) = (ls_addr, csrf) {
                emit_progress(
                    app,
                    "seeding",
                    target,
                    "Creating Antigravity conversation via local API…",
                );
                if let Ok(conv_id) =
                    create_antigravity_conversation(&addr, &token, title, markdown).await
                {
                    emit_progress(app, "opening", target, "Focusing Antigravity Desktop…");
                    let _ = open_antigravity_app(real_ws);
                    let msg = format!("已在 Antigravity 创建会话并打开（{conv_id}）。");
                    emit_progress(app, "done", target, msg.clone());
                    return Ok(LaunchResult {
                        launched: true,
                        method: "antigravity_api".to_string(),
                        message: msg,
                        handoff_file,
                        conversation_id: Some(conv_id),
                    });
                }
            }

            // 2. Directly open & focus Antigravity Desktop App (no terminal popup)
            emit_progress(app, "opening", target, "Focusing Antigravity Desktop…");
            open_antigravity_app(real_ws)?;
            let msg = format!(
                "已打开 Antigravity，交接包已复制（按 {} 粘贴即可继续）。",
                paste_shortcut_hint()
            );
            emit_progress(app, "done", target, msg.clone());
            Ok(LaunchResult {
                launched: true,
                method: "antigravity_desktop".to_string(),
                message: msg,
                handoff_file,
                conversation_id: None,
            })
        }
        HandoffTarget::Generic => {
            let _ = copy_to_clipboard(markdown);
            emit_progress(app, "done", target, "Copied handoff brief to clipboard.");
            Ok(LaunchResult {
                launched: true,
                method: "clipboard".to_string(),
                message: "Exported .ctxbaton/handoff.md and copied brief to clipboard.".to_string(),
                handoff_file,
                conversation_id: None,
            })
        }
    }
}

pub fn launch_raw_resume_in_terminal(
    cli_binary: &str,
    resume_args: &[&str],
    workspace_path: Option<&str>,
    terminal: TerminalPreference,
) -> Result<(), String> {
    open_in_terminal(workspace_path, cli_binary, resume_args, terminal)
}

async fn create_antigravity_conversation(
    ls_address: &str,
    csrf_token: &str,
    title: &str,
    markdown: &str,
) -> Result<String, String> {
    let addr = ls_address
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    let url = format!("http://{addr}/product.v1.ConversationService/CreateConversation");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let clean_title = strip_handoff_prefix(title);
    let display_title = if clean_title.is_empty() {
        "Handoff".to_string()
    } else {
        format!("Handoff: {clean_title}")
    };
    let wrapped_prompt = format!(
        "以下是通过 CtxBaton 交接过来的上下文。请完整记住下面的背景、已完成工作与卡点，并用 2-3 句话简短确认你已接手且准备就绪（暂不要修改文件或执行命令，等待我的下一步指示）：\n\n{markdown}"
    );

    let resp = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .header("x-antigravity-csrf-token", csrf_token)
        .json(&json!({
            "title": display_title,
            "tags": ["ctxbaton-handoff"],
            "prompt": [{ "text": wrapped_prompt }]
        }))
        .send()
        .await
        .map_err(|e| format!("connect failed: {e}"))?;

    let status = resp.status();
    let body: Value = resp.json().await.map_err(|e| format!("bad json: {e}"))?;
    if !status.is_success() {
        return Err(format!("HTTP {status}: {body}"));
    }

    let id = body["conversation"]["id"]
        .as_str()
        .unwrap_or("created")
        .to_string();
    Ok(id)
}

#[allow(dead_code)]
fn build_posix_cli_command(workspace_path: Option<&str>, bin: &str, args: &[&str]) -> String {
    let mut parts = Vec::new();
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        parts.push(format!("cd {}", shell_quote(ws)));
    }
    let mut cmd_line = if bin.contains(' ') || bin.contains('/') {
        shell_quote(bin)
    } else {
        bin.to_string()
    };
    for arg in args {
        cmd_line.push(' ');
        cmd_line.push_str(&shell_quote(arg));
    }
    parts.push(cmd_line);
    parts.join(" && ")
}

#[allow(dead_code)]
fn shell_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

#[allow(dead_code)]
fn build_windows_ps_command(workspace_path: Option<&str>, bin: &str, args: &[&str]) -> String {
    let mut parts = Vec::new();
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        parts.push(format!("Set-Location -LiteralPath {}", ps_quote(ws)));
    }
    let mut invoke = format!("& {}", ps_quote(bin));
    for arg in args {
        invoke.push(' ');
        invoke.push_str(&ps_quote(arg));
    }
    parts.push(invoke);
    parts.join("; ")
}

#[allow(dead_code)]
fn ps_quote(s: &str) -> String {
    let escaped = s.replace('\'', "''");
    format!("'{escaped}'")
}

fn hide_windows_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

#[cfg(target_os = "macos")]
fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

fn open_in_terminal(
    workspace_path: Option<&str>,
    bin: &str,
    args: &[&str],
    pref: TerminalPreference,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let shell_cmd = build_posix_cli_command(workspace_path, bin, args);
        let use_iterm = match pref {
            TerminalPreference::Iterm => true,
            TerminalPreference::Terminal => false,
            TerminalPreference::Auto => Path::new("/Applications/iTerm.app").exists(),
        };

        let escaped = applescript_escape(&shell_cmd);
        let script = if use_iterm {
            format!(
                r#"tell application "iTerm"
                activate
                try
                    tell current window
                        create tab with default profile
                        tell current session to write text "{escaped}"
                    end tell
                on error
                    create window with default profile
                    tell current session of current window to write text "{escaped}"
                end try
            end tell"#
            )
        } else {
            format!(
                r#"tell application "Terminal"
                activate
                do script "{escaped}"
            end tell"#
            )
        };

        let output = Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .map_err(|e| format!("failed to run osascript: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("AppleScript launch failed: {stderr}"));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = pref;
        let ps_cmd = build_windows_ps_command(workspace_path, bin, args);
        let mut wt = Command::new("wt.exe");
        if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
            wt.args(["-d", ws]);
        }
        wt.args(["powershell.exe", "-NoExit", "-Command", &ps_cmd]);
        if wt.spawn().is_ok() {
            return Ok(());
        }

        let mut fallback = Command::new("cmd");
        fallback.args([
            "/C",
            "start",
            "",
            "powershell.exe",
            "-NoExit",
            "-Command",
            &ps_cmd,
        ]);
        hide_windows_console(&mut fallback);
        fallback
            .spawn()
            .map_err(|e| format!("failed to open Windows terminal: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = pref;
        let shell_cmd = build_posix_cli_command(workspace_path, bin, args);
        Command::new("x-terminal-emulator")
            .args(["-e", "sh", "-lc", &format!("{shell_cmd}; exec sh")])
            .spawn()
            .map_err(|e| format!("failed to launch terminal: {e}"))?;
        Ok(())
    }
}

fn open_url_or_path(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg(target)
            .status()
            .map_err(|e| format!("open {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open {target} exited with {status}"))
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", target]);
        hide_windows_console(&mut cmd);
        let status = cmd
            .status()
            .map_err(|e| format!("start {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("start {target} exited with {status}"))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let status = Command::new("xdg-open")
            .arg(target)
            .status()
            .map_err(|e| format!("xdg-open {target} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("xdg-open {target} exited with {status}"))
        }
    }
}

fn open_antigravity_app(workspace_path: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.args(["-a", "Antigravity"]);
        if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
            cmd.arg(ws);
        }
        cmd.status()
            .map_err(|e| format!("open Antigravity failed: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let exe = PathBuf::from(local)
                .join("Programs")
                .join("Antigravity")
                .join("Antigravity.exe");
            if exe.is_file() {
                let mut cmd = Command::new(&exe);
                if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
                    cmd.arg(ws);
                }
                cmd.spawn()
                    .map_err(|e| format!("spawn Antigravity.exe failed: {e}"))?;
                return Ok(());
            }
        }
        open_url_or_path("antigravity://")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = workspace_path;
        open_url_or_path("antigravity://")
    }
}

/// What a session created in the target tool is told first: the brief itself, and to
/// confirm it has taken over without acting yet.
fn handoff_seed_prompt(title: &str, markdown: &str) -> String {
    let clean_title = strip_handoff_prefix(title);
    let title_line = if clean_title.is_empty() {
        "交接任务".to_string()
    } else {
        format!("交接：{clean_title}")
    };
    format!(
        "{title_line}\n\n以下是通过 CtxBaton 交接过来的上下文。请完整记住下面的背景、已完成工作与卡点，并用 2-3 句话简短确认你已接手且准备就绪（暂不要修改文件或执行命令，等待我的下一步指示）：\n\n{markdown}"
    )
}

/// The prompt for a Claude session that starts without the brief in it.
const CLAUDE_READ_HANDOFF_PROMPT: &str =
    "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。";

/// How long the headless turn that creates a Claude session may take.
const CLAUDE_SEED_TIMEOUT: Duration = Duration::from_secs(120);

/// The only built-in tools the turn that creates a Claude session gets. It just takes the
/// brief in, so nothing that runs commands, edits files or reaches the network, whatever
/// the brief says and whatever the user's permission settings allow.
const CLAUDE_SEED_TOOLS: &str = "Read,Glob,Grep";

/// Keeps the first reply from telling the user that tools are missing: the limit ends
/// with the headless turn.
const CLAUDE_SEED_TOOLS_NOTE: &str =
    "（仅本轮只开放只读工具，之后的对话会恢复完整工具，回复中无需提及工具限制。）";

/// How long to wait, after a child exits, for the rest of its output. A process it left
/// behind can hold the pipe open, so this is not a wait for end of file.
const PIPE_GRACE: Duration = Duration::from_millis(300);

/// Whether Claude Code has the user's trust on record for `workspace` or a folder above
/// it, which is how the CLI itself decides. `claude -p` skips the trust prompt and runs
/// the folder's hooks and settings, so a headless turn is only started where the user
/// has already answered that prompt.
fn claude_trusts_workspace(workspace: &str) -> bool {
    let config_path = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(".claude.json"),
        _ => match dirs::home_dir() {
            Some(home) => home.join(".claude.json"),
            None => return false,
        },
    };
    let Ok(text) = std::fs::read_to_string(config_path) else {
        return false;
    };
    let Ok(config) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    // Claude records the folder under its real path.
    let Ok(real) = Path::new(workspace).canonicalize() else {
        return false;
    };
    workspace_trusted_in(&config, &real)
}

/// The trust lookup in Claude's `~/.claude.json`: `projects[<folder>].hasTrustDialogAccepted`.
fn workspace_trusted_in(config: &Value, workspace: &Path) -> bool {
    let Some(projects) = config.get("projects").and_then(Value::as_object) else {
        return false;
    };
    let trusted: Vec<String> = projects
        .iter()
        .filter(|(_, project)| {
            project.get("hasTrustDialogAccepted").and_then(Value::as_bool) == Some(true)
        })
        .map(|(folder, _)| trust_key(folder))
        .collect();
    workspace
        .ancestors()
        .any(|dir| trusted.contains(&trust_key(&dir.to_string_lossy())))
}

/// A folder path in the form the trust records are compared in: forward slashes, no
/// trailing one, and on Windows no `\\?\` prefix and no case.
fn trust_key(path: &str) -> String {
    let key = path.replace('\\', "/");
    let key = key.strip_prefix("//?/").unwrap_or(&key);
    let key = match key.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key.to_string()
    }
}

/// The tail of what a child writes to one of its pipes, collected on a thread.
struct PipeTail {
    buf: Arc<Mutex<Vec<u8>>>,
    closed: mpsc::Receiver<()>,
}

impl PipeTail {
    const KEEP: usize = 16 * 1024;

    fn collect(pipe: Option<impl Read + Send + 'static>) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let (on_close, closed) = mpsc::channel();
        if let Some(mut pipe) = pipe {
            let buf = Arc::clone(&buf);
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Ok(mut buf) = buf.lock() else { break };
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() > 2 * Self::KEEP {
                                let cut = buf.len() - Self::KEEP;
                                buf.drain(..cut);
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                let _ = on_close.send(());
            });
        }
        Self { buf, closed }
    }

    /// The last line that says something, skipping blank lines and `⚠` warnings.
    fn last_line(&self) -> Option<String> {
        let _ = self.closed.recv_timeout(PIPE_GRACE);
        let buf = self.buf.lock().ok()?;
        String::from_utf8_lossy(&buf)
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('⚠'))
            .map(|line| line.chars().take(160).collect())
    }
}

/// Kill `child` and what it started. On Unix this reaches the rest only when the child
/// was spawned as its own process group; on Windows `claude` can be a `.cmd` shim, whose
/// `cmd.exe` is not the CLI.
fn kill_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child is not reaped yet, so its group id cannot have been reused.
        // SAFETY: `kill` takes no pointers.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_windows_console(&mut cmd);
        let _ = cmd.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Wait for `child` to exit, killing it and what it started at `timeout`. A failure
/// carries the last line the process wrote to whichever of stdout and stderr is piped;
/// stdout first, where a CLI in print mode reports a turn that failed.
fn wait_with_timeout(mut child: Child, timeout: Duration, what: &str) -> Result<(), String> {
    let stdout = PipeTail::collect(child.stdout.take());
    let stderr = PipeTail::collect(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                kill_process_tree(&mut child);
                return Err(format!("{what} timed out after {}s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("waiting for {what} failed: {e}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    Err(match stdout.last_line().or_else(|| stderr.last_line()) {
        Some(line) => format!("{what}: {line}"),
        None => format!("{what} exited with {status}"),
    })
}

/// Run one headless `claude -p` turn in `workspace` under a session id chosen here, so
/// a real session exists for the desktop app to open. The prompt goes in through stdin:
/// a brief is too long, and too full of quotes, for a command line. The turn runs
/// without MCP servers and with read-only tools.
fn seed_claude_session(
    claude_bin: &str,
    workspace: &str,
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut cmd = Command::new(claude_bin);
    cmd.args([
        "-p",
        "--session-id",
        &session_id,
        "--tools",
        CLAUDE_SEED_TOOLS,
        "--strict-mcp-config",
    ])
    .current_dir(workspace)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    hide_windows_console(&mut cmd);
    #[cfg(unix)]
    {
        // Its own process group, so a timeout can kill what it started too.
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn `{claude_bin} -p` failed: {e}"))?;
    // Written from a thread so a child that never reads cannot block past the timeout.
    // A child that exits early breaks the pipe; its exit status and output say why.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    wait_with_timeout(child, timeout, "claude -p")?;
    Ok(session_id)
}

/// The link that makes the desktop app import a CLI session and show it. The CLI's own
/// `claude --desktop --resume <id>` does the same hand-over but refuses to run without a
/// terminal, which a GUI app does not have.
fn claude_resume_link(session_id: &str) -> String {
    format!("claude://resume?session={session_id}")
}

/// `claude://code/new` for a draft in `workspace` with `prompt` filled in. The app asks
/// the user to confirm the folder and never sends the prompt on its own.
fn claude_draft_link(workspace: &str, prompt: &str) -> String {
    format!(
        "claude://code/new?folder={}&q={}",
        percent_encode(workspace),
        percent_encode(prompt)
    )
}

/// Percent-encode everything but RFC 3986 unreserved characters.
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Open a deep link that has more than one query parameter. On Windows
/// `open_url_or_path` goes through `cmd.exe`, which would cut the URL at the first `&`.
fn open_deep_link(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("rundll32");
        cmd.args(["url.dll,FileProtocolHandler", url]);
        hide_windows_console(&mut cmd);
        let status = cmd
            .status()
            .map_err(|e| format!("open {url} failed: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open {url} exited with {status}"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        open_url_or_path(url)
    }
}

fn open_claude_desktop_app() -> Result<(), String> {
    if open_url_or_path("claude://code/new").is_ok() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Claude"])
            .status()
            .map_err(|e| format!("open Claude Desktop failed: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let root = PathBuf::from(local);
            for exe in [
                root.join("AnthropicClaude").join("Claude.exe"),
                root.join("Programs").join("Claude").join("Claude.exe"),
            ] {
                if exe.is_file() {
                    Command::new(&exe)
                        .spawn()
                        .map_err(|e| format!("spawn Claude.exe failed: {e}"))?;
                    return Ok(());
                }
            }
        }
        Err("Claude Desktop app not found.".to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Claude Desktop app is not supported on this platform.".to_string())
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("pbcopy spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("pbcopy write failed: {e}"))?;
        }
        child.wait().map_err(|e| format!("pbcopy wait failed: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; [Console]::In.ReadToEnd() | Set-Clipboard",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        hide_windows_console(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("powershell Set-Clipboard spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("clipboard write failed: {e}"))?;
        }
        child
            .wait()
            .map_err(|e| format!("clipboard wait failed: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut child = Command::new("wl-copy")
            .stdin(Stdio::piped())
            .spawn()
            .or_else(|_| {
                Command::new("xclip")
                    .args(["-selection", "clipboard"])
                    .stdin(Stdio::piped())
                    .spawn()
            })
            .map_err(|e| format!("clipboard tool unavailable: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("clipboard write failed: {e}"))?;
        }
        let _ = child.wait();
        Ok(())
    }
}

/// Spawn `codex exec --skip-git-repo-check --json` reading the handoff prompt from stdin,
/// wait until the first turn persists into Codex's local database, and return the real `thread_id`.
fn seed_codex_desktop_thread(
    codex_bin: &str,
    workspace_path: Option<&str>,
    prompt: &str,
) -> Result<String, String> {
    let mut cmd = Command::new(codex_bin);
    cmd.args(["exec", "--skip-git-repo-check", "--json"]);
    if let Some(ws) = workspace_path
        && Path::new(ws).is_dir()
    {
        cmd.args(["-C", ws]);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_windows_console(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn `{codex_bin} exec` failed: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .map_err(|e| format!("write prompt to codex stdin failed: {e}"))?;
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "codex exec stdout unavailable".to_string())?;
    let reader = BufReader::new(stdout);

    let mut thread_id: Option<String> = None;
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
            if typ == "thread.started"
                && let Some(id) = v.get("thread_id").and_then(|s| s.as_str())
            {
                thread_id = Some(id.to_string());
            } else if typ == "turn.completed" || typ == "turn.failed" {
                break;
            }
        }
    }

    let _ = child.wait();
    thread_id.ok_or_else(|| "codex exec did not emit a thread_id".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_quote_and_command_builder() {
        let cmd = build_posix_cli_command(
            Some("/Users/demo/my 'app'"),
            "claude",
            &["Read .ctxbaton/handoff.md"],
        );
        assert!(cmd.contains("cd '/Users/demo/my '\\''app'\\'''"));
        assert!(cmd.contains("claude 'Read .ctxbaton/handoff.md'"));

        let ps_cmd = build_windows_ps_command(
            Some(r"C:\Users\demo\my 'app'"),
            r"C:\Users\demo\AppData\Roaming\npm\claude.cmd",
            &["Read .ctxbaton/handoff.md"],
        );
        assert!(ps_cmd.contains("Set-Location -LiteralPath 'C:\\Users\\demo\\my ''app'''"));
        assert!(ps_cmd.contains("& 'C:\\Users\\demo\\AppData\\Roaming\\npm\\claude.cmd' 'Read .ctxbaton/handoff.md'"));
    }

    #[test]
    fn test_resolve_target_cwd_preserves_workspace_and_routes_scratch() {
        let fake_home = tempfile::tempdir().unwrap();
        assert_eq!(
            sanitize_slug("Connect Local iPhone Scanning"),
            "connect-local-iphone-scanning"
        );
        assert!(sanitize_slug("清理本机存储空间").starts_with("handoff-"));

        let codex_scratch = resolve_target_cwd_in_home(
            fake_home.path(),
            HandoffTarget::Codex,
            None,
            "Connect Local iPhone",
        )
        .unwrap_or_default()
        .replace('\\', "/");
        assert!(codex_scratch.contains("/Documents/Codex/"));

        let cc_scratch = resolve_target_cwd_in_home(
            fake_home.path(),
            HandoffTarget::ClaudeCode,
            None,
            "Connect Local iPhone",
        )
        .unwrap_or_default()
        .replace('\\', "/");
        assert!(cc_scratch.contains("/.claude/scratch/"));

        // Verify real existing workspace is preserved verbatim
        let real_ws = std::env::current_dir().unwrap();
        let kept = resolve_target_cwd_in_home(
            fake_home.path(),
            HandoffTarget::Codex,
            real_ws.to_str(),
            "Some task",
        );
        assert_eq!(kept.as_deref(), real_ws.to_str());
    }

    #[test]
    fn test_detect_installed_ides_respects_user_overrides() {
        let mut settings = AppSettings::default();
        settings.tool_overrides.insert("codex".to_string(), false);
        settings
            .tool_overrides
            .insert("claude_code".to_string(), true);

        let detected = detect_installed_ides((5, 12, 3), &settings);
        assert_eq!(detected.len(), 3);

        let codex = detected.iter().find(|d| d.tool == SourceTool::Codex).unwrap();
        assert!(!codex.enabled);
        assert_eq!(codex.session_count, 12);

        let claude = detected
            .iter()
            .find(|d| d.tool == SourceTool::ClaudeCode)
            .unwrap();
        assert!(claude.enabled);
        assert_eq!(claude.session_count, 5);
    }

    #[test]
    fn test_stamp_handoff_target_rewrites_header() {
        let from_draft = "# Context Handoff (from Google Antigravity)\n\n## 0. Session Metadata";
        let stamped = stamp_handoff_target(from_draft, HandoffTarget::Codex);
        assert!(stamped.starts_with("# Context Handoff (Google Antigravity → OpenAI Codex)\n"));

        let legacy_draft =
            "# Context Handoff (Google Antigravity → Claude Code)\n\n## 0. Session Metadata";
        let restamped = stamp_handoff_target(legacy_draft, HandoffTarget::Codex);
        assert!(restamped.starts_with("# Context Handoff (Google Antigravity → OpenAI Codex)\n"));
    }

    #[test]
    fn test_claude_draft_link_encodes_folder_and_prompt() {
        let link = claude_draft_link("/Users/demo/my app/项目", "读 a&b=c\n?");
        assert_eq!(
            link,
            "claude://code/new?folder=%2FUsers%2Fdemo%2Fmy%20app%2F%E9%A1%B9%E7%9B%AE\
             &q=%E8%AF%BB%20a%26b%3Dc%0A%3F"
        );
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(
            claude_resume_link("8725b0e4-a52d-4875-82dd-360eb891ce6a"),
            "claude://resume?session=8725b0e4-a52d-4875-82dd-360eb891ce6a"
        );
    }

    #[test]
    fn test_handoff_seed_prompt_carries_title_and_brief() {
        let prompt = handoff_seed_prompt("交接：Fix login", "# Context Handoff\nbody");
        assert!(prompt.starts_with("交接：Fix login\n\n"));
        assert!(prompt.ends_with("# Context Handoff\nbody"));
        assert!(handoff_seed_prompt("", "x").starts_with("交接任务\n\n"));
    }

    /// A stand-in for the `claude` binary: records its arguments, working directory and
    /// stdin next to itself, then runs `tail`.
    #[cfg(unix)]
    fn fake_claude(dir: &Path, tail: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("claude");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\npwd -P > \"$0.cwd\"\n\
                 cat > \"$0.stdin\"\n{tail}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin.to_string_lossy().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_runs_cli_in_workspace_with_prompt_on_stdin() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("my workspace");
        std::fs::create_dir_all(&ws).unwrap();
        let bin = fake_claude(tmp.path(), "exit 0");
        let prompt = "交接：demo\n\n\"quoted\" & 'brief'";

        let id = seed_claude_session(&bin, &ws.to_string_lossy(), prompt, Duration::from_secs(20))
            .unwrap();

        assert!(uuid::Uuid::parse_str(&id).is_ok());
        let read = |ext: &str| std::fs::read_to_string(format!("{bin}.{ext}")).unwrap();
        assert_eq!(read("args"), format!(
                "-p\n--session-id\n{id}\n--tools\n{CLAUDE_SEED_TOOLS}\n--strict-mcp-config\n"
            ));
        assert_eq!(read("stdin"), prompt);
        assert_eq!(
            Path::new(read("cwd").trim()),
            ws.canonicalize().unwrap().as_path()
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_reports_why_the_cli_failed() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().to_string_lossy().to_string();
        let seed = |bin: &str, prompt: &str| {
            seed_claude_session(bin, &ws, prompt, Duration::from_secs(20)).unwrap_err()
        };

        let on_stderr = fake_claude(tmp.path(), "echo 'Not logged in' >&2\nexit 3");
        assert_eq!(seed(&on_stderr, "x"), "claude -p: Not logged in");

        // A failed turn is reported on stdout; a warning on stderr is not the reason.
        let on_stdout = fake_claude(
            tmp.path(),
            "echo '⚠ connectors are disabled' >&2\necho 'Invalid API key · Please run /login'\nexit 1",
        );
        assert_eq!(
            seed(&on_stdout, "x"),
            "claude -p: Invalid API key · Please run /login"
        );

        let silent = fake_claude(tmp.path(), "exit 7");
        assert_eq!(seed(&silent, "x"), "claude -p exited with exit status: 7");

        // Exits without reading a prompt larger than a pipe buffer.
        let deaf = tmp.path().join("deaf");
        std::fs::write(&deaf, "#!/bin/sh\necho 'Not logged in' >&2\nexit 3\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&deaf, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            seed(&deaf.to_string_lossy(), &"x".repeat(1024 * 1024)),
            "claude -p: Not logged in"
        );

        // Fails while a process it started still holds its output open.
        let lingering = fake_claude(tmp.path(), "sleep 3 &\necho 'boom' >&2\nexit 1");
        let started = Instant::now();
        assert_eq!(seed(&lingering, "x"), "claude -p: boom");
        assert!(started.elapsed() < Duration::from_secs(2));

        let missing = tmp.path().join("no-such-claude");
        let err = seed(&missing.to_string_lossy(), "x");
        assert!(err.starts_with("spawn "), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn test_seed_claude_session_timeout_kills_what_the_cli_started() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().to_string_lossy().to_string();
        let hanging = fake_claude(tmp.path(), "sleep 30 &\necho $! > \"$0.child\"\nwait");

        let started = Instant::now();
        let err = seed_claude_session(&hanging, &ws, "x", Duration::from_secs(3)).unwrap_err();
        assert_eq!(err, "claude -p timed out after 3s");
        assert!(started.elapsed() < Duration::from_secs(10));

        let child_pid = std::fs::read_to_string(format!("{hanging}.child"))
            .expect("the fake CLI was killed before it recorded its child")
            .trim()
            .parse::<libc::pid_t>()
            .unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        let alive = || unsafe { libc::kill(child_pid, 0) == 0 };
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(), "the process the CLI started outlived the timeout");
    }

    #[test]
    fn test_workspace_trusted_in_follows_claude_trust_records() {
        let config = serde_json::json!({
            "projects": {
                "/Users/demo/code/app": { "hasTrustDialogAccepted": true },
                "/Users/demo/code/declined": { "hasTrustDialogAccepted": false },
                "/Users/demo/code/no-flag": {},
                "/Users/demo": { "hasTrustDialogAccepted": false },
                "C:/Users/demo/proj": { "hasTrustDialogAccepted": true }
            }
        });
        let trusted = |path: &str| workspace_trusted_in(&config, Path::new(path));

        assert!(trusted("/Users/demo/code/app"));
        assert!(trusted("/Users/demo/code/app/"));
        // A folder below a trusted one is trusted, as the CLI has it.
        assert!(trusted("/Users/demo/code/app/packages/web"));
        assert!(!trusted("/Users/demo/code/app-other"));
        assert!(!trusted("/Users/demo/code/declined"));
        assert!(!trusted("/Users/demo/code/no-flag"));
        assert!(!trusted("/Users/demo/code"));
        assert!(!trusted("/Users/demo"));
        assert!(!trusted("/"));

        assert!(!workspace_trusted_in(&serde_json::json!({}), Path::new("/Users/demo/code/app")));
        assert!(!workspace_trusted_in(
            &serde_json::json!({ "projects": [] }),
            Path::new("/Users/demo/code/app")
        ));

        assert_eq!(trust_key("/Users/demo/code/app/"), "/Users/demo/code/app");
        assert_eq!(trust_key("/"), "/");
        // Windows spellings of the same folder compare equal to Claude's record.
        assert_eq!(
            trust_key(r"\\?\C:\Users\demo\proj").to_lowercase(),
            trust_key("C:/Users/demo/proj").to_lowercase()
        );
    }

    #[test]
    fn test_strip_handoff_prefix_prevents_roundtrip_stacking() {
        assert_eq!(strip_handoff_prefix("交接：交接：清理磁盘空间"), "清理磁盘空间");
        assert_eq!(strip_handoff_prefix("Handoff: 交接：Fix auth"), "Fix auth");
        assert_eq!(strip_handoff_prefix("Normal title"), "Normal title");
    }
}
