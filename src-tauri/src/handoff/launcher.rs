//! One-click target IDE / CLI launcher for Smart Handoff & Raw Resume.
//!
//! - Claude Code / Codex: writes `.ctxbaton/handoff.md` and opens macOS iTerm2 or Terminal.app
//!   directly in the workspace running `claude` / `codex`.
//! - Google Antigravity: calls local Connect HTTP+JSON `ConversationService/CreateConversation`
//!   when `ANTIGRAVITY_LS_ADDRESS` + `ANTIGRAVITY_CSRF_TOKEN` are available; otherwise falls back
//!   to exporting `.ctxbaton/handoff.md`, copying to clipboard, and opening the Antigravity app.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::handoff::settings::{CodexLaunchMode, LauncherSettings, TerminalPreference};
use crate::handoff::{write_handoff_file, HandoffTarget};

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

pub fn has_codex_desktop_app() -> bool {
    Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex").is_file()
        || Path::new("/Applications/Codex.app").is_dir()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchResult {
    pub launched: bool,
    pub method: String,
    pub message: String,
    pub handoff_file: Option<String>,
    pub conversation_id: Option<String>,
}

pub async fn launch_handoff(
    target: HandoffTarget,
    workspace_path: Option<&str>,
    title: &str,
    markdown: &str,
    settings: &LauncherSettings,
) -> Result<LaunchResult, String> {
    let handoff_file = match workspace_path.filter(|w| !w.trim().is_empty()) {
        Some(ws) => Some(write_handoff_file(ws, markdown)?),
        None => None,
    };

    match target {
        HandoffTarget::ClaudeCode => {
            let prompt = if handoff_file.is_some() {
                "Please read .ctxbaton/handoff.md first and continue from Section 5 (Next Steps)."
            } else {
                "Continue the task from the handoff brief."
            };
            let shell_cmd = build_cli_shell_command(workspace_path, "claude", &[prompt]);
            open_in_macos_terminal(&shell_cmd, settings.terminal)?;
            Ok(LaunchResult {
                launched: true,
                method: "terminal_cli".to_string(),
                message: "Opened terminal and started Claude Code with handoff context.".to_string(),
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
                let mut cmd = Command::new(&codex_bin);
                cmd.arg("app");
                if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
                    cmd.arg(ws);
                }
                match cmd.status() {
                    Ok(status) if status.success() => {
                        return Ok(LaunchResult {
                            launched: true,
                            method: "codex_desktop_app".to_string(),
                            message: "Opened Codex Desktop App for this workspace & copied handoff brief to clipboard (paste with Cmd+V).".to_string(),
                            handoff_file,
                            conversation_id: None,
                        });
                    }
                    Ok(status) => {
                        return Err(format!(
                            "Failed to open Codex Desktop App (exit code: {:?}).",
                            status.code()
                        ));
                    }
                    Err(e) => {
                        return Err(format!("Failed to run `{codex_bin} app`: {e}"));
                    }
                }
            }

            let prompt = if handoff_file.is_some() {
                "Please read .ctxbaton/handoff.md first and continue from Section 5 (Next Steps)."
            } else {
                "Continue the task from the handoff brief."
            };
            let shell_cmd = build_cli_shell_command(workspace_path, &codex_bin, &[prompt]);
            open_in_macos_terminal(&shell_cmd, settings.terminal)?;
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
            // Try official local ConversationService HTTP+JSON API first
            let ls_addr = if !settings.antigravity_ls_address.trim().is_empty() {
                Some(settings.antigravity_ls_address.trim().to_string())
            } else {
                std::env::var("ANTIGRAVITY_LS_ADDRESS").ok().filter(|s| !s.is_empty())
            };
            let csrf = if !settings.antigravity_csrf_token.trim().is_empty() {
                Some(settings.antigravity_csrf_token.trim().to_string())
            } else {
                std::env::var("ANTIGRAVITY_CSRF_TOKEN").ok().filter(|s| !s.is_empty())
            };

            if let (Some(addr), Some(token)) = (ls_addr, csrf) {
                match create_antigravity_conversation(&addr, &token, title, markdown).await {
                    Ok(conv_id) => {
                        return Ok(LaunchResult {
                            launched: true,
                            method: "antigravity_api".to_string(),
                            message: format!(
                                "Created Antigravity conversation ({conv_id}) with handoff context."
                            ),
                            handoff_file,
                            conversation_id: Some(conv_id),
                        });
                    }
                    Err(api_err) => {
                        // Fall through to app open + clipboard with informative message
                        let _ = copy_to_macos_clipboard(markdown);
                        let _ = open_antigravity_app(workspace_path);
                        return Ok(LaunchResult {
                            launched: true,
                            method: "antigravity_fallback".to_string(),
                            message: format!(
                                "API unavailable ({api_err}). Copied brief to clipboard, saved .ctxbaton/handoff.md, and focused Antigravity."
                            ),
                            handoff_file,
                            conversation_id: None,
                        });
                    }
                }
            }

            let _ = copy_to_macos_clipboard(markdown);
            let _ = open_antigravity_app(workspace_path);
            Ok(LaunchResult {
                launched: true,
                method: "antigravity_clipboard".to_string(),
                message: "Saved .ctxbaton/handoff.md, copied brief to clipboard, and focused Antigravity (paste with Cmd+V, or configure Antigravity LS Address in Settings for direct API creation).".to_string(),
                handoff_file,
                conversation_id: None,
            })
        }
        HandoffTarget::Generic => {
            let _ = copy_to_macos_clipboard(markdown);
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

fn copy_to_macos_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut child = Command::new("pbcopy")
        .stdin(std::process::Stdio::piped())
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
}
