//! One-click target IDE / CLI launcher for Smart Handoff & Raw Resume.
//!
//! Organized by responsibility:
//! - [`detect`]: local IDE / CLI binary detection & desktop app launchers
//! - [`terminal`]: cross-platform terminal, clipboard, deep-link, and process helpers
//! - [`claude`]: Claude Desktop / Claude Code CLI session seeding & deep-link launch
//! - [`codex`]: OpenAI Codex Desktop thread seeding & CLI launch
//! - [`antigravity`]: Google Antigravity Desktop, local `ConversationService` API & `agy` CLI

mod antigravity;
mod claude;
mod codex;
mod detect;
mod terminal;

use std::path::{Path, PathBuf};

use chrono::Local;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::db::{classify_workspace_group, SCRATCHPAD_WORKSPACE_ID};
use crate::handoff::settings::{LauncherSettings, TerminalPreference};
use crate::handoff::{stamp_handoff_target, write_handoff_file, HandoffTarget};

pub use detect::{
    detect_antigravity_desktop_path, detect_claude_desktop_path, detect_codex_desktop_path,
    detect_installed_ides, has_claude_desktop_app, has_codex_desktop_app, open_ide_app,
    resolve_agy_binary, resolve_claude_binary, resolve_codex_binary, DetectedIde,
};

#[derive(Debug, Clone, Serialize)]
pub struct HandoffProgressEvent {
    pub step: &'static str, // "preparing" | "seeding" | "opening" | "done" | "error"
    pub target: HandoffTarget,
    pub detail: String,
}

pub(crate) fn emit_progress(
    app: Option<&AppHandle>,
    step: &'static str,
    target: HandoffTarget,
    detail: impl Into<String>,
) {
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
pub(crate) fn strip_handoff_prefix(title: &str) -> String {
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

pub(crate) fn paste_shortcut_hint() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘V"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+V"
    }
}

/// What a session created in the target tool is told first: the brief itself, and to
/// confirm it has taken over without acting yet.
pub(crate) fn handoff_seed_prompt(title: &str, markdown: &str) -> String {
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
            claude::launch_claude(app, resolved_cwd, handoff_file, title, markdown, settings).await
        }
        HandoffTarget::Codex => {
            codex::launch_codex(app, resolved_cwd, handoff_file, title, markdown, settings).await
        }
        HandoffTarget::Antigravity => {
            antigravity::launch_antigravity(
                app,
                resolved_cwd,
                handoff_file,
                title,
                markdown,
                settings,
            )
            .await
        }
        HandoffTarget::Generic => {
            let _ = terminal::copy_to_clipboard(markdown);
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
    terminal_pref: TerminalPreference,
) -> Result<(), String> {
    terminal::open_in_terminal(workspace_path, cli_binary, resume_args, terminal_pref)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn test_handoff_seed_prompt_carries_title_and_brief() {
        let prompt = handoff_seed_prompt("交接：Fix login", "# Context Handoff\nbody");
        assert!(prompt.starts_with("交接：Fix login\n\n"));
        assert!(prompt.ends_with("# Context Handoff\nbody"));
        assert!(handoff_seed_prompt("", "x").starts_with("交接任务\n\n"));
    }

    #[test]
    fn test_strip_handoff_prefix_prevents_roundtrip_stacking() {
        assert_eq!(strip_handoff_prefix("交接：交接：清理磁盘空间"), "清理磁盘空间");
        assert_eq!(strip_handoff_prefix("Handoff: 交接：Fix auth"), "Fix auth");
        assert_eq!(strip_handoff_prefix("Normal title"), "Normal title");
    }
}
