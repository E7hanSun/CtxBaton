//! Google Antigravity Desktop, local ConversationService API, and `agy` CLI handoff launcher.

#[cfg(target_os = "windows")]
use std::path::PathBuf;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::AppHandle;

use crate::handoff::settings::{AntigravityLaunchMode, LauncherSettings};
use crate::handoff::{write_handoff_file, HandoffTarget};

use super::detect::resolve_agy_binary;
use super::terminal::{copy_to_clipboard, open_in_terminal};
#[cfg(not(target_os = "macos"))]
use super::terminal::open_url_or_path;
use super::{emit_progress, paste_shortcut_hint, strip_handoff_prefix, LaunchResult};

pub(super) async fn launch_antigravity(
    app: Option<&AppHandle>,
    resolved_cwd: Option<String>,
    handoff_file: Option<String>,
    title: &str,
    markdown: &str,
    settings: &LauncherSettings,
) -> Result<LaunchResult, String> {
    let target = HandoffTarget::Antigravity;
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
            "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。"
                .to_string()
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
        if let Ok(conv_id) = create_antigravity_conversation(&addr, &token, title, markdown).await {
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

pub(super) fn open_antigravity_app(workspace_path: Option<&str>) -> Result<(), String> {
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
