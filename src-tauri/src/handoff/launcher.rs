//! One-click target IDE / CLI launcher for Smart Handoff & Raw Resume.
//!
//! - Claude Code / Codex: writes `.ctxbaton/handoff.md` and opens macOS iTerm2 or Terminal.app
//!   directly in the workspace running `claude` / `codex`.
//! - Google Antigravity: calls local Connect HTTP+JSON `ConversationService/CreateConversation`
//!   when `ANTIGRAVITY_LS_ADDRESS` + `ANTIGRAVITY_CSRF_TOKEN` are available; otherwise falls back
//!   to exporting `.ctxbaton/handoff.md`, copying to clipboard, and opening the Antigravity app.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::db::{classify_workspace_group, SCRATCHPAD_WORKSPACE_ID};
use crate::handoff::settings::{
    AntigravityLaunchMode, ClaudeLaunchMode, CodexLaunchMode, LauncherSettings, TerminalPreference,
};
use crate::handoff::{write_handoff_file, HandoffTarget};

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

const BUNDLED_CODEX_CANDIDATES: &[&str] = &[
    "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    "/Applications/Codex.app/Contents/Resources/codex",
    "/Applications/Codex.app/Contents/MacOS/codex",
];

/// Prefer the intact bundled Codex binary inside ChatGPT.app / Codex.app over a potentially
/// broken global npm shim.
pub fn resolve_codex_binary() -> String {
    for candidate in BUNDLED_CODEX_CANDIDATES {
        if Path::new(candidate).is_file() {
            return (*candidate).to_string();
        }
    }
    "codex".to_string()
}

/// Resolve `claude` binary across Homebrew / user-local locations so packaged `.app`
/// bundles work even when macOS GUI apps do not inherit shell PATH.
pub fn resolve_claude_binary() -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local").join("bin").join("claude"));
        candidates.push(home.join(".claude").join("local").join("claude"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
    candidates.push(PathBuf::from("/usr/local/bin/claude"));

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
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local").join("bin").join("agy"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
    candidates.push(PathBuf::from("/usr/local/bin/agy"));

    for p in candidates {
        if p.is_file() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

pub fn has_codex_desktop_app() -> bool {
    Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex").is_file()
        || Path::new("/Applications/Codex.app").is_dir()
}

pub fn has_claude_desktop_app() -> bool {
    Path::new("/Applications/Claude.app").is_dir()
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
    let resolved_cwd = resolve_target_cwd(target, workspace_path, title);
    let handoff_file = match resolved_cwd.as_deref() {
        Some(ws) => Some(write_handoff_file(ws, markdown)?),
        None => None,
    };

    match target {
        HandoffTarget::ClaudeCode => {
            let _ = copy_to_macos_clipboard(markdown);
            let use_desktop = match settings.claude_launch_mode {
                ClaudeLaunchMode::DesktopApp => true,
                ClaudeLaunchMode::TerminalCli => false,
                ClaudeLaunchMode::Auto => has_claude_desktop_app(),
            };

            if use_desktop {
                emit_progress(
                    app,
                    "opening",
                    target,
                    "Opening Claude Desktop App (Code)…",
                );
                open_claude_desktop_app()?;
                let msg = if handoff_file.is_some() {
                    "已唤起 Claude 桌面端（Code 标签页），写入 .ctxbaton/handoff.md 并复制交接包（直接 Cmd+V 粘贴即可）。"
                        .to_string()
                } else {
                    "已唤起 Claude 桌面端（Code 标签页）并复制交接包到剪贴板（直接 Cmd+V 粘贴即可）。"
                        .to_string()
                };
                emit_progress(app, "done", target, msg.clone());
                return Ok(LaunchResult {
                    launched: true,
                    method: "claude_desktop".to_string(),
                    message: msg,
                    handoff_file,
                    conversation_id: None,
                });
            }

            let claude_bin = resolve_claude_binary();
            emit_progress(app, "seeding", target, "Preparing Claude Code CLI session…");
            let prompt = if handoff_file.is_some() {
                "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。"
            } else {
                "请继续此交接任务（交接包已复制到剪贴板）。"
            };
            let shell_cmd =
                build_cli_shell_command(resolved_cwd.as_deref(), &claude_bin, &[prompt]);
            emit_progress(app, "opening", target, "Opening macOS terminal for Claude Code…");
            open_in_macos_terminal(&shell_cmd, settings.terminal)?;
            let msg = "已在终端自动启动 Claude Code 并载入 .ctxbaton/handoff.md 交接上下文。".to_string();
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
                let _ = copy_to_macos_clipboard(markdown);
                let seed_prompt = format!(
                    "以下是通过 CtxBaton 交接过来的上下文。请完整记住下面的背景、已完成工作与卡点，并用 2-3 句话简短确认你已接手且准备就绪（暂不要修改文件或执行命令，等待我的下一步指示）：\n\n{markdown}"
                );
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
                        let _ = Command::new("open").arg(&deep_link).status();
                        let msg = format!(
                            "已在 Codex 桌面端自动创建并打开带完整上下文的新会话（{thread_id}）！"
                        );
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
                        let _ = cmd.status();
                        let msg = format!(
                            "自动建会话失败（{seed_err}），已为你打开 Codex 桌面端并复制交接包到剪贴板，按 Cmd+V 粘贴即可。"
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

            emit_progress(app, "seeding", target, "Preparing Codex CLI command…");
            let prompt = if handoff_file.is_some() {
                "Please read .ctxbaton/handoff.md first and continue from Section 5 (Next Steps)."
            } else {
                "Continue the task from the handoff brief."
            };
            let shell_cmd = build_cli_shell_command(resolved_cwd.as_deref(), &codex_bin, &[prompt]);
            emit_progress(app, "opening", target, "Opening macOS terminal for Codex CLI…");
            open_in_macos_terminal(&shell_cmd, settings.terminal)?;
            emit_progress(app, "done", target, "OpenAI Codex CLI launched.");
            Ok(LaunchResult {
                launched: true,
                method: "terminal_cli".to_string(),
                message: "Opened terminal and started OpenAI Codex CLI with handoff context."
                    .to_string(),
                handoff_file,
                conversation_id: None,
            })
        }
        HandoffTarget::Antigravity => {
            let _ = copy_to_macos_clipboard(markdown);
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
                let prompt = if handoff_file.is_some() {
                    "请先阅读 .ctxbaton/handoff.md 中的交接上下文，简短确认你已接手并等待我的下一条指令（暂不要修改文件）。"
                } else {
                    markdown
                };
                let mut args: Vec<&str> = Vec::new();
                if let Some(ws) = real_ws {
                    args.push("--add-dir");
                    args.push(ws);
                }
                args.push("-i");
                args.push(prompt);

                let shell_cmd = build_cli_shell_command(real_ws, &agy_bin, &args);
                emit_progress(
                    app,
                    "opening",
                    target,
                    "Opening terminal with official `agy` CLI…",
                );
                if open_in_macos_terminal(&shell_cmd, settings.terminal).is_ok() {
                    let msg = "已通过官方 `agy` CLI 在终端启动带上下文的 Antigravity 会话。"
                        .to_string();
                    emit_progress(app, "done", target, msg.clone());
                    return Ok(LaunchResult {
                        launched: true,
                        method: "antigravity_cli".to_string(),
                        message: msg,
                        handoff_file,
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
                    let msg = format!(
                        "已在 Antigravity 桌面端创建带完整上下文的新会话（{conv_id}）！"
                    );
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
            let msg = if handoff_file.is_some() {
                "已唤起 Antigravity 桌面端，写入 .ctxbaton/handoff.md 并复制交接包（直接 Cmd+V 粘贴即可）。"
                    .to_string()
            } else {
                "已唤起 Antigravity 桌面端并复制交接包到剪贴板（直接 Cmd+V 粘贴即可）。"
                    .to_string()
            };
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
            let _ = copy_to_macos_clipboard(markdown);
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
    let cmd = build_cli_shell_command(workspace_path, cli_binary, resume_args);
    open_in_macos_terminal(&cmd, terminal)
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

    let resp = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .header("x-antigravity-csrf-token", csrf_token)
        .json(&json!({
            "title": format!("Handoff: {title}"),
            "tags": ["ctxbaton-handoff"],
            "prompt": [{ "text": markdown }]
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

fn build_cli_shell_command(workspace_path: Option<&str>, bin: &str, args: &[&str]) -> String {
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

fn shell_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn open_in_macos_terminal(shell_cmd: &str, pref: TerminalPreference) -> Result<(), String> {
    let use_iterm = match pref {
        TerminalPreference::Iterm => true,
        TerminalPreference::Terminal => false,
        TerminalPreference::Auto => Path::new("/Applications/iTerm.app").exists(),
    };

    let escaped = applescript_escape(shell_cmd);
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

fn open_antigravity_app(workspace_path: Option<&str>) -> Result<(), String> {
    let mut cmd = Command::new("open");
    cmd.args(["-a", "Antigravity"]);
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        cmd.arg(ws);
    }
    cmd.status()
        .map_err(|e| format!("open Antigravity failed: {e}"))?;
    Ok(())
}

fn open_claude_desktop_app() -> Result<(), String> {
    let deep_link_ok = Command::new("open")
        .arg("claude://code/new")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if deep_link_ok {
        return Ok(());
    }
    Command::new("open")
        .args(["-a", "Claude"])
        .status()
        .map_err(|e| format!("open Claude Desktop failed: {e}"))?;
    Ok(())
}

fn copy_to_macos_clipboard(text: &str) -> Result<(), String> {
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
        let cmd = build_cli_shell_command(
            Some("/Users/demo/my 'app'"),
            "claude",
            &["Read .ctxbaton/handoff.md"],
        );
        assert!(cmd.contains("cd '/Users/demo/my '\\''app'\\'''"));
        assert!(cmd.contains("claude 'Read .ctxbaton/handoff.md'"));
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
        );
        assert!(codex_scratch.as_deref().unwrap_or("").contains("/Documents/Codex/"));

        let cc_scratch = resolve_target_cwd_in_home(
            fake_home.path(),
            HandoffTarget::ClaudeCode,
            None,
            "Connect Local iPhone",
        );
        assert!(cc_scratch.as_deref().unwrap_or("").contains("/.claude/scratch/"));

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
}
