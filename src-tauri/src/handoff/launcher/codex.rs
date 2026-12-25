//! OpenAI Codex Desktop and Codex CLI handoff launcher.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;
use tauri::AppHandle;

use crate::handoff::settings::{CodexLaunchMode, LauncherSettings};
use crate::handoff::HandoffTarget;

use super::detect::{has_codex_desktop_app, resolve_codex_binary};
#[cfg(target_os = "windows")]
use super::detect::detect_codex_desktop_path;
use super::terminal::{copy_to_clipboard, hide_windows_console, open_in_terminal, open_url_or_path};
use super::{emit_progress, handoff_seed_prompt, LaunchResult};

pub(super) async fn launch_codex(
    app: Option<&AppHandle>,
    resolved_cwd: Option<String>,
    handoff_file: Option<String>,
    title: &str,
    markdown: &str,
    settings: &LauncherSettings,
) -> Result<LaunchResult, String> {
    let target = HandoffTarget::Codex;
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
                let msg = format!("自动建会话失败（{seed_err}），已打开 Codex 并复制交接包。");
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
    open_in_terminal(
        resolved_cwd.as_deref(),
        &codex_bin,
        &[prompt],
        settings.terminal,
    )?;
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

pub(super) fn open_codex_desktop_app() -> Result<(), String> {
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
