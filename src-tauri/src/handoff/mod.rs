//! Smart Handoff compression engine & RepoSnapshot collector.
//!
//! Produces a compact, structured 5-section handoff brief from UCF session detail,
//! Markdown artifacts, and live Git repository state.

pub mod launcher;
pub mod llm;
pub mod raw_transfer;
pub mod settings;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::ucf::{EventRole, RepoSnapshot, SessionDetail, SourceTool, ToolKind, truncate_utf8};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffTarget {
    ClaudeCode,
    Codex,
    Antigravity,
    Generic,
}

impl HandoffTarget {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "OpenAI Codex",
            Self::Antigravity => "Google Antigravity",
            Self::Generic => "Any AI Agent",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoffOptions {
    pub target: HandoffTarget,
    #[serde(default = "default_true")]
    pub include_git_snapshot: bool,
    #[serde(default = "default_true")]
    pub include_artifacts: bool,
    #[serde(default = "default_recent_turns")]
    pub max_recent_turns: usize,
    pub custom_next_step: Option<String>,
    #[serde(default)]
    pub use_llm: bool,
}

fn default_true() -> bool {
    true
}

fn default_recent_turns() -> usize {
    12
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoffPackage {
    pub markdown: String,
    pub estimated_tokens: usize,
    pub compression_mode: String,
    pub suggested_file_path: Option<String>,
    pub cli_launch_command: Option<String>,
    pub repo_snapshot: Option<RepoSnapshot>,
}

pub fn capture_repo_snapshot(workspace_path: &str) -> Option<RepoSnapshot> {
    let dir = Path::new(workspace_path);
    if !dir.is_dir() {
        return None;
    }

    let is_git = Command::new("git")
        .args(["-C", workspace_path, "rev-parse", "--is-inside-work-tree"])
        .output()
        .ok()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if !is_git {
        return None;
    }

    let git_branch = run_git(workspace_path, &["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let git_status = run_git(workspace_path, &["status", "--short"])
        .unwrap_or_default()
        .trim_end()
        .to_string();

    let git_diff_stat = run_git(workspace_path, &["diff", "--stat"])
        .unwrap_or_default()
        .trim_end()
        .to_string();

    let modified_files: Vec<String> = git_status
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.len() < 3 {
                None
            } else {
                Some(trimmed[2..].trim().to_string())
            }
        })
        .take(30)
        .collect();

    Some(RepoSnapshot {
        workspace_path: workspace_path.to_string(),
        git_branch,
        git_status: truncate_utf8(&git_status, 2048),
        git_diff_stat: truncate_utf8(&git_diff_stat, 2048),
        modified_files,
    })
}

fn run_git(cwd: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn generate_smart_handoff(detail: &SessionDetail, opts: &HandoffOptions) -> HandoffPackage {
    let session = &detail.session;
    let repo_snapshot = if opts.include_git_snapshot {
        session
            .workspace_path
            .as_deref()
            .and_then(capture_repo_snapshot)
    } else {
        None
    };

    let mut md = String::new();
    if opts.target == HandoffTarget::Generic {
        md.push_str(&format!(
            "# Context Handoff (from {})\n\n",
            session.source_tool.display_name()
        ));
    } else {
        md.push_str(&format!(
            "# Context Handoff ({} → {})\n\n",
            session.source_tool.display_name(),
            opts.target.display_name()
        ));
    }

    // Metadata header
    md.push_str("## 0. Session Metadata\n");
    md.push_str(&format!("- **Source**: {} (`{}`)\n", session.source_tool.display_name(), session.native_id));
    if let Some(ws) = &session.workspace_path {
        md.push_str(&format!("- **Workspace**: `{ws}`\n"));
    }
    if let Some(branch) = repo_snapshot
        .as_ref()
        .and_then(|r| r.git_branch.as_deref())
        .or(session.git_branch.as_deref())
    {
        md.push_str(&format!("- **Git Branch**: `{branch}`\n"));
    }
    if let Some(model) = &session.model {
        md.push_str(&format!("- **Previous Model**: `{model}`\n"));
    }
    md.push('\n');

    // 1. Core Goal
    md.push_str("## 1. Core Goal & Context\n");
    md.push_str(&format!("**Title**: {}\n\n", session.title));
    let user_msgs: Vec<&str> = detail
        .events
        .iter()
        .filter(|e| e.role == EventRole::User && !e.content.trim().is_empty())
        .map(|e| e.content.as_str())
        .collect();
    if let Some(first) = user_msgs.first() {
        md.push_str(&format!(
            "Initial request:\n> {}\n\n",
            truncate_utf8(first, 800).replace('\n', "\n> ")
        ));
    }

    // 2. Recent Conversation Highlights (put before noisy tool logs so context is immediately clear)
    let dialog: Vec<_> = detail
        .events
        .iter()
        .filter(|e| matches!(e.role, EventRole::User | EventRole::Assistant))
        .collect();
    let recent_count = opts.max_recent_turns.max(2);
    let slice_start = dialog.len().saturating_sub(recent_count);
    if !dialog[slice_start..].is_empty() {
        md.push_str("## 2. Recent Conversation Highlights\n");
        for ev in &dialog[slice_start..] {
            let who = match ev.role {
                EventRole::User => "User",
                EventRole::Assistant => "Assistant",
                _ => "System",
            };
            md.push_str(&format!(
                "- **{who}**: {}\n",
                truncate_utf8(&ev.content, 500).replace('\n', " ")
            ));
        }
        md.push('\n');
    }

    // 3. Completed Work & Key Actions (deduplicated & extracted cleanly from JSON args)
    let mut edited_targets = BTreeSet::new();
    let mut commands_seen = BTreeSet::new();
    let mut commands_run = Vec::new();
    for ev in &detail.events {
        if ev.role == EventRole::Tool {
            match &ev.tool_kind {
                Some(ToolKind::EditFile) => {
                    if let Some(inp) = &ev.tool_input {
                        for p in extract_edited_paths(inp) {
                            edited_targets.insert(truncate_utf8(&p, 120));
                        }
                    }
                }
                Some(ToolKind::RunCommand) => {
                    if let Some(inp) = &ev.tool_input {
                        let clean = extract_clean_tool_arg(inp, &["CommandLine", "command", "cmd"]);
                        let short = truncate_utf8(&clean, 140)
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if !short.is_empty() && commands_seen.insert(short.clone()) {
                            commands_run.push(short);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if !edited_targets.is_empty() || !commands_run.is_empty() {
        md.push_str("## 3. Completed Work & Key Actions\n");
        if !edited_targets.is_empty() {
            md.push_str("**Files modified**:\n");
            for t in edited_targets.iter().take(12) {
                md.push_str(&format!("- {}\n", format_inline_code(t)));
            }
            md.push('\n');
        }
        if !commands_run.is_empty() {
            md.push_str("**Key commands executed**:\n");
            for cmd in commands_run.iter().rev().take(6).rev() {
                md.push_str(&format!("- {}\n", format_inline_code(cmd)));
            }
            md.push('\n');
        }
    }

    // Key Artifacts (especially Antigravity plans/reports)
    if opts.include_artifacts && !detail.artifacts.is_empty() {
        md.push_str("## 3b. Key Artifacts\n");
        for art in detail.artifacts.iter().take(6) {
            md.push_str(&format!("- **{}** (`{}`)", art.name, art.path));
            if let Some(sum) = &art.summary {
                md.push_str(&format!(" — {}", truncate_utf8(sum, 200)));
            }
            md.push('\n');
        }
        md.push('\n');
    }

    // 4. Current Blockers / Errors & Live Repo Snapshot (omit empty section when neither exists)
    let errors: Vec<_> = detail
        .events
        .iter()
        .filter(|e| e.is_error)
        .rev()
        .take(3)
        .collect();
    if !errors.is_empty() || repo_snapshot.is_some() {
        md.push_str("## 4. Current State & Blockers\n");
        if !errors.is_empty() {
            md.push_str("**Recent Errors**:\n");
            for err in errors.into_iter().rev() {
                md.push_str(&format!(
                    "```text\n{}\n```\n",
                    truncate_utf8(&err.content, 600)
                ));
            }
        }

        if let Some(snap) = &repo_snapshot {
            if !snap.git_status.is_empty() {
                md.push_str("**Uncommitted `git status --short`**:\n```text\n");
                md.push_str(&snap.git_status);
                md.push_str("\n```\n");
            } else {
                md.push_str("- Working tree is clean.\n");
            }
            if !snap.git_diff_stat.is_empty() {
                md.push_str("**`git diff --stat`**:\n```text\n");
                md.push_str(&snap.git_diff_stat);
                md.push_str("\n```\n");
            }
        }
        md.push('\n');
    }

    // 5. Next Step Instructions
    md.push_str("## 5. Next Steps for Incoming Agent\n");
    if let Some(custom) = opts
        .custom_next_step
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        md.push_str(custom);
        md.push('\n');
    } else if let Some(last_user) = user_msgs.last() {
        md.push_str(&format!(
            "Continue from the latest user intent:\n> {}\n",
            truncate_utf8(last_user, 400).replace('\n', "\n> ")
        ));
    } else {
        md.push_str("Review the current workspace state and continue the task.\n");
    }

    let suggested_file_path = session
        .workspace_path
        .as_ref()
        .map(|ws| format!("{}/.ctxbaton/handoff.md", ws.trim_end_matches('/')));

    let cli_launch_command = build_launch_command(
        opts.target,
        session.workspace_path.as_deref(),
        suggested_file_path.as_deref(),
        session.source_tool,
    );

    // Rough token estimate (~3.8 chars per token for mixed CJK/English/code)
    let estimated_tokens = (md.chars().count() as f64 / 3.8).ceil() as usize;

    HandoffPackage {
        markdown: md,
        estimated_tokens,
        compression_mode: "rule_based".to_string(),
        suggested_file_path,
        cli_launch_command,
        repo_snapshot,
    }
}

fn build_launch_command(
    target: HandoffTarget,
    workspace: Option<&str>,
    handoff_file: Option<&str>,
    _source: SourceTool,
) -> Option<String> {
    let cd_prefix = workspace
        .map(|ws| format!("cd \"{ws}\" && "))
        .unwrap_or_default();
    let prompt_ref = handoff_file
        .map(|_| "Please read .ctxbaton/handoff.md first and continue from Section 5 (Next Steps).")
        .unwrap_or("Continue the task from the pasted handoff brief.");

    match target {
        HandoffTarget::ClaudeCode => Some(format!("{cd_prefix}claude \"{prompt_ref}\"")),
        HandoffTarget::Codex => Some(format!("{cd_prefix}codex \"{prompt_ref}\"")),
        HandoffTarget::Antigravity => {
            #[cfg(target_os = "windows")]
            let copy_cmd = "Get-Content .ctxbaton/handoff.md -Raw | Set-Clipboard";
            #[cfg(not(target_os = "windows"))]
            let copy_cmd = "cat .ctxbaton/handoff.md | pbcopy";
            Some(format!(
                "# Open workspace in Antigravity and reference `.ctxbaton/handoff.md`\n{cd_prefix}{copy_cmd}"
            ))
        }
        HandoffTarget::Generic => None,
    }
}

pub fn write_handoff_file(workspace_path: &str, markdown: &str) -> Result<String, String> {
    let dir = Path::new(workspace_path).join(".ctxbaton");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create .ctxbaton dir: {e}"))?;
    let file_path = dir.join("handoff.md");
    std::fs::write(&file_path, markdown)
        .map_err(|e| format!("Failed to write handoff.md: {e}"))?;
    Ok(file_path.to_string_lossy().to_string())
}

/// Stamp the actual handoff target into the `# Context Handoff (...)` header
/// so drafts generated before target selection always reflect the chosen destination.
pub fn stamp_handoff_target(markdown: &str, target: HandoffTarget) -> String {
    if target == HandoffTarget::Generic {
        return markdown.to_string();
    }
    let Some((first_line, rest)) = markdown.split_once('\n') else {
        return rewrite_handoff_header_line(markdown, target);
    };
    let updated = rewrite_handoff_header_line(first_line, target);
    format!("{updated}\n{rest}")
}

fn rewrite_handoff_header_line(line: &str, target: HandoffTarget) -> String {
    let trimmed = line.trim();
    let Some(inner) = trimmed
        .strip_prefix("# Context Handoff (")
        .and_then(|s| s.strip_suffix(')'))
    else {
        return line.to_string();
    };
    let source = if let Some(src) = inner.strip_prefix("from ") {
        src.trim()
    } else if let Some((src, _)) = inner.split_once(" → ") {
        src.trim()
    } else if let Some((src, _)) = inner.split_once(" -> ") {
        src.trim()
    } else {
        return line.to_string();
    };
    format!("# Context Handoff ({source} → {})", target.display_name())
}

fn extract_edited_paths(raw: &str) -> Vec<String> {
    // Handle Codex `apply_patch` unified patch payloads (`*** Update File: path`)
    let mut patch_files = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        for prefix in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let p = rest.trim();
                if !p.is_empty() {
                    patch_files.push(p.to_string());
                }
            }
        }
    }
    if !patch_files.is_empty() {
        return patch_files;
    }

    let single = extract_clean_tool_arg(raw, &["Path", "path", "file", "file_path", "TargetFile"]);
    if single.is_empty() || single.starts_with('{') {
        Vec::new()
    } else {
        vec![single]
    }
}

fn format_inline_code(s: &str) -> String {
    if !s.contains('`') {
        return format!("`{s}`");
    }
    let padded = if s.starts_with('`') || s.ends_with('`') {
        format!(" {s} ")
    } else {
        s.to_string()
    };
    format!("``{padded}``")
}

fn unwrap_json_string(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.starts_with('"')
        && trimmed.ends_with('"')
        && let Ok(inner) = serde_json::from_str::<String>(trimmed)
    {
        return inner.trim().to_string();
    }
    trimmed.trim_matches('"').to_string()
}

fn extract_clean_tool_arg(raw: &str, keys: &[&str]) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        for k in keys {
            if let Some(s) = v.get(*k).and_then(|val| val.as_str()) {
                return unwrap_json_string(s);
            }
        }
    }

    // Fallback for truncated JSON payloads (e.g. `{"CommandLine": "..."\n…[truncated]`)
    for k in keys {
        let key_token = format!("\"{k}\"");
        if let Some(key_pos) = raw.find(&key_token) {
            let after_key = raw[key_pos + key_token.len()..].trim_start();
            let Some(after_colon) = after_key.strip_prefix(':') else {
                continue;
            };
            let Some(after_quote) = after_colon.trim_start().strip_prefix('"') else {
                continue;
            };
            let mut buf = String::new();
            let mut chars = after_quote.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next() {
                        Some('n') => buf.push('\n'),
                        Some('t') => buf.push('\t'),
                        Some('"') => buf.push('"'),
                        Some('\\') => buf.push('\\'),
                        Some(other) => buf.push(other),
                        None => break,
                    }
                } else if c == '"' {
                    break;
                } else {
                    buf.push(c);
                }
            }
            let cleaned = unwrap_json_string(&buf);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }

    raw.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_clean_tool_arg_handles_truncated_and_double_encoded_json() {
        let raw = "{\"CommandLine\":\"\\\"set -euo pipefail\\\\nKUBE=$(mktemp)\\\"\",\"WaitMs\":5000\n…[truncated]";
        let cleaned = extract_clean_tool_arg(raw, &["CommandLine", "cmd"]);
        assert!(cleaned.starts_with("set -euo pipefail"));
        assert!(!cleaned.starts_with('{'));
    }

    #[test]
    fn test_extract_edited_paths_handles_codex_apply_patch() {
        let patch = "*** Begin Patch\n*** Update File: src/App.tsx\n@@\n*** Add File: src/New.tsx\n*** End Patch";
        let files = extract_edited_paths(patch);
        assert_eq!(files, vec!["src/App.tsx", "src/New.tsx"]);
    }
}
