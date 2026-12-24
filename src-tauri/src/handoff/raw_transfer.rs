//! Raw Native Transfer engine: converts UCF `SessionDetail` directly into native
//! Claude Code or OpenAI Codex JSONL session files for `--resume` continuity.
//!
//! Strictly follows UCF -> Target Native (never N x N coupled).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::handoff::launcher::{
    launch_raw_resume_in_terminal, resolve_claude_binary, resolve_codex_binary, resolve_target_cwd,
};
use crate::handoff::redact::redacted_copy;
use crate::handoff::settings::TerminalPreference;
use crate::handoff::HandoffTarget;
use crate::ucf::{truncate_utf8, EventRole, SessionDetail};

const MAX_RAW_TURNS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawTarget {
    ClaudeCode,
    Codex,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawTransferResult {
    pub target: RawTarget,
    pub new_session_id: String,
    pub written_path: String,
    pub resume_command: String,
    pub transferred_messages: usize,
    pub launched: bool,
    pub warnings: Vec<String>,
    /// Secrets replaced with a placeholder before the transcript was written.
    #[serde(default)]
    pub redacted_secrets: usize,
}

/// Normalize UCF events into clean alternating User/Assistant turns so both Claude Code
/// and OpenAI Codex accept the resumed transcript without orphan tool_use_id errors.
fn normalize_turns(detail: &SessionDetail) -> Vec<(bool, String)> {
    let mut raw_turns: Vec<(bool, String)> = Vec::new();
    let mut pending_tools: Vec<String> = Vec::new();

    for ev in &detail.events {
        match ev.role {
            EventRole::User => {
                if !pending_tools.is_empty() {
                    let tool_note = format!(
                        "[Tool actions summary]\n{}",
                        pending_tools.join("\n")
                    );
                    push_merged(&mut raw_turns, false, tool_note);
                    pending_tools.clear();
                }
                let text = ev.content.trim();
                if !text.is_empty() {
                    push_merged(&mut raw_turns, true, truncate_utf8(text, 6000));
                }
            }
            EventRole::Assistant => {
                let mut combined = String::new();
                if !pending_tools.is_empty() {
                    combined.push_str("[Tool actions summary]\n");
                    combined.push_str(&pending_tools.join("\n"));
                    combined.push_str("\n\n");
                    pending_tools.clear();
                }
                let text = ev.content.trim();
                if !text.is_empty() {
                    combined.push_str(&truncate_utf8(text, 6000));
                }
                if !combined.trim().is_empty() {
                    push_merged(&mut raw_turns, false, combined);
                }
            }
            EventRole::Tool if pending_tools.len() < 8 => {
                let name = ev.tool_name.as_deref().unwrap_or("tool");
                if ev.is_error {
                    pending_tools.push(format!(
                        "- ERROR `{name}`: {}",
                        truncate_utf8(&ev.content, 240).replace('\n', " ")
                    ));
                } else if let Some(inp) = &ev.tool_input {
                    pending_tools.push(format!(
                        "- `{name}`({})",
                        truncate_utf8(inp, 180).replace('\n', " ")
                    ));
                }
            }
            _ => {}
        }
    }

    if !pending_tools.is_empty() {
        push_merged(
            &mut raw_turns,
            false,
            format!("[Tool actions summary]\n{}", pending_tools.join("\n")),
        );
    }

    if raw_turns.len() > MAX_RAW_TURNS {
        let start = raw_turns.len() - MAX_RAW_TURNS;
        raw_turns = raw_turns.split_off(start);
    }

    // Ensure conversation begins with a user turn
    if let Some((is_user, _)) = raw_turns.first()
        && !*is_user
    {
        raw_turns.insert(
            0,
            (
                true,
                format!(
                    "Transferred session from {}: {}",
                    detail.session.source_tool.display_name(),
                    detail.session.title
                ),
            ),
        );
    }

    raw_turns
}

fn push_merged(turns: &mut Vec<(bool, String)>, is_user: bool, text: String) {
    if let Some((last_is_user, last_text)) = turns.last_mut()
        && *last_is_user == is_user
    {
        last_text.push_str("\n\n");
        last_text.push_str(&text);
        return;
    }
    turns.push((is_user, text));
}

pub fn encode_claude_project_dir(workspace_path: &str) -> String {
    let mut encoded = String::with_capacity(workspace_path.len());
    for ch in workspace_path.chars() {
        if ch == '/' || ch == '\\' || ch == ' ' {
            encoded.push('-');
        } else {
            encoded.push(ch);
        }
    }
    if !encoded.starts_with('-') {
        encoded.insert(0, '-');
    }
    encoded
}

pub fn export_to_claude_code_in(
    claude_root: &Path,
    detail: &SessionDetail,
) -> Result<RawTransferResult, String> {
    // The transcript is about to be handed to another vendor's tool.
    let (detail, redacted_secrets) = redacted_copy(detail);
    let detail = &detail;
    let cwd = detail
        .session
        .workspace_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("/tmp");
    let encoded = encode_claude_project_dir(cwd);
    let proj_dir = claude_root.join("projects").join(&encoded);
    fs::create_dir_all(&proj_dir).map_err(|e| format!("create claude project dir failed: {e}"))?;

    let new_session_id = Uuid::new_v4().to_string();
    let out_path = proj_dir.join(format!("{new_session_id}.jsonl"));
    let now_iso = Utc::now().to_rfc3339();
    let branch = detail.session.git_branch.as_deref().unwrap_or("");

    let turns = normalize_turns(detail);
    let mut warnings = Vec::new();
    if detail.session.token_estimate > 30_000 {
        warnings.push(
            "Source session exceeded 30k tokens; transferred the most recent 60 normalized turns."
                .to_string(),
        );
    }

    let mut lines = Vec::with_capacity(turns.len() + 1);
    lines.push(
        json!({
            "type": "summary",
            "summary": format!("[CtxBaton from {}] {}", detail.session.source_tool.display_name(), detail.session.title),
            "sessionId": new_session_id,
            "timestamp": now_iso,
        })
        .to_string(),
    );

    let mut parent_uuid: Option<String> = None;
    for (is_user, text) in &turns {
        let msg_uuid = Uuid::new_v4().to_string();
        let line = if *is_user {
            json!({
                "type": "user",
                "uuid": msg_uuid,
                "parentUuid": parent_uuid,
                "isSidechain": false,
                "sessionId": new_session_id,
                "timestamp": now_iso,
                "cwd": cwd,
                "gitBranch": branch,
                "message": {
                    "role": "user",
                    "content": text,
                }
            })
        } else {
            json!({
                "type": "assistant",
                "uuid": msg_uuid,
                "parentUuid": parent_uuid,
                "isSidechain": false,
                "sessionId": new_session_id,
                "timestamp": now_iso,
                "cwd": cwd,
                "gitBranch": branch,
                "message": {
                    "role": "assistant",
                    "model": "ctxbaton-transfer",
                    "content": [{ "type": "text", "text": text }],
                }
            })
        };
        lines.push(line.to_string());
        parent_uuid = Some(msg_uuid);
    }

    fs::write(&out_path, format!("{}\n", lines.join("\n")))
        .map_err(|e| format!("write claude jsonl failed: {e}"))?;

    let resume_command = format!("cd \"{cwd}\" && claude --resume {new_session_id}");
    Ok(RawTransferResult {
        target: RawTarget::ClaudeCode,
        new_session_id,
        written_path: out_path.to_string_lossy().to_string(),
        resume_command,
        transferred_messages: turns.len(),
        launched: false,
        warnings,
        redacted_secrets,
    })
}

pub fn export_to_codex_in(
    codex_root: &Path,
    detail: &SessionDetail,
) -> Result<RawTransferResult, String> {
    // The transcript is about to be handed to another vendor's tool.
    let (detail, redacted_secrets) = redacted_copy(detail);
    let detail = &detail;
    let cwd = detail
        .session
        .workspace_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("/tmp");
    let now = Utc::now();
    let now_iso = now.to_rfc3339();
    let date_dir = codex_root
        .join("sessions")
        .join(now.format("%Y").to_string())
        .join(now.format("%m").to_string())
        .join(now.format("%d").to_string());
    fs::create_dir_all(&date_dir).map_err(|e| format!("create codex sessions dir failed: {e}"))?;

    let new_session_id = Uuid::new_v4().to_string();
    let ts_slug = now.format("%Y-%m-%dT%H-%M-%S").to_string();
    let out_path = date_dir.join(format!("rollout-{ts_slug}-{new_session_id}.jsonl"));

    let turns = normalize_turns(detail);
    let mut warnings = Vec::new();
    if detail.session.token_estimate > 30_000 {
        warnings.push(
            "Source session exceeded 30k tokens; transferred the most recent 60 normalized turns."
                .to_string(),
        );
    }

    let mut lines = Vec::with_capacity(turns.len() + 2);
    lines.push(
        json!({
            "ordinal": 0,
            "timestamp": now_iso,
            "type": "session_meta",
            "payload": {
                "id": new_session_id,
                "session_id": new_session_id,
                "cwd": cwd,
                "originator": "ctxbaton",
                "source": "cli",
                "timestamp": now_iso,
            }
        })
        .to_string(),
    );

    lines.push(
        json!({
            "ordinal": 1,
            "timestamp": now_iso,
            "type": "turn_context",
            "payload": {
                "cwd": cwd,
                "workspace_roots": [cwd],
                "approval_policy": "on-request",
                "sandbox_policy": { "mode": "workspace-write" },
            }
        })
        .to_string(),
    );

    for (idx, (is_user, text)) in turns.iter().enumerate() {
        let ordinal = idx + 2;
        let (role, block_type) = if *is_user {
            ("user", "input_text")
        } else {
            ("assistant", "output_text")
        };
        lines.push(
            json!({
                "ordinal": ordinal,
                "timestamp": now_iso,
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": role,
                    "content": [{ "type": block_type, "text": text }]
                }
            })
            .to_string(),
        );
    }

    fs::write(&out_path, format!("{}\n", lines.join("\n")))
        .map_err(|e| format!("write codex rollout jsonl failed: {e}"))?;

    // Append lightweight entry to session_index.jsonl if present (never mutating sqlite locks)
    let index_path = codex_root.join("session_index.jsonl");
    if index_path.is_file()
        && let Ok(mut f) = OpenOptions::new().append(true).open(&index_path)
    {
        let idx_line = json!({
            "id": new_session_id,
            "thread_name": format!("[CtxBaton] {}", detail.session.title),
            "updated_at": now_iso,
        });
        let _ = writeln!(f, "{idx_line}");
    }

    let resume_command = format!("cd \"{cwd}\" && codex resume {new_session_id}");
    Ok(RawTransferResult {
        target: RawTarget::Codex,
        new_session_id,
        written_path: out_path.to_string_lossy().to_string(),
        resume_command,
        transferred_messages: turns.len(),
        launched: false,
        warnings,
        redacted_secrets,
    })
}

pub fn execute_raw_transfer(
    detail: &SessionDetail,
    target: RawTarget,
    launch_now: bool,
    terminal: TerminalPreference,
) -> Result<RawTransferResult, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let handoff_target = match target {
        RawTarget::ClaudeCode => HandoffTarget::ClaudeCode,
        RawTarget::Codex => HandoffTarget::Codex,
    };
    let effective_ws = resolve_target_cwd(
        handoff_target,
        detail.session.workspace_path.as_deref(),
        &detail.session.title,
    );
    let mut detail_for_export = detail.clone();
    if effective_ws.is_some() {
        detail_for_export.session.workspace_path = effective_ws.clone();
    }

    let mut res = match target {
        RawTarget::ClaudeCode => export_to_claude_code_in(&home.join(".claude"), &detail_for_export)?,
        RawTarget::Codex => export_to_codex_in(&home.join(".codex"), &detail_for_export)?,
    };

    if launch_now {
        let ws = effective_ws.as_deref();
        match target {
            RawTarget::ClaudeCode => {
                let claude_bin = resolve_claude_binary();
                launch_raw_resume_in_terminal(
                    &claude_bin,
                    &["--resume", &res.new_session_id],
                    ws,
                    terminal,
                )?;
            }
            RawTarget::Codex => {
                let codex_bin = resolve_codex_binary();
                launch_raw_resume_in_terminal(
                    &codex_bin,
                    &["resume", &res.new_session_id],
                    ws,
                    terminal,
                )?;
            }
        }
        res.launched = true;
    }

    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::claude_code::ClaudeCodeAdapter;
    use crate::adapters::codex::CodexAdapter;
    use crate::adapters::SessionAdapter;
    use crate::ucf::{Event, Session, SourceTool, ToolKind};
    use tempfile::tempdir;

    fn mock_detail() -> SessionDetail {
        SessionDetail {
            session: Session {
                id: "antigravity:demo-1".to_string(),
                native_id: "demo-1".to_string(),
                source_tool: SourceTool::Antigravity,
                workspace_path: Some("/Users/demo/project".to_string()),
                git_branch: Some("feat/raw-transfer".to_string()),
                title: "Refactor auth middleware".to_string(),
                preview: "Refactor auth middleware".to_string(),
                model: Some("gemini-3-pro".to_string()),
                created_at: 1_765_000_000_000,
                updated_at: 1_765_000_010_000,
                token_estimate: 4200,
                message_count: 3,
                parent_session_id: None,
                is_archived: false,
                source_path: "/tmp/mock".to_string(),
                source_mtime_ms: 0,
                source_size_bytes: 0,
            },
            events: vec![
                Event {
                    seq: 1,
                    role: EventRole::User,
                    timestamp: None,
                    content: "Please switch middleware from HS256 to RS256.".to_string(),
                    tool_kind: None,
                    tool_name: None,
                    tool_input: None,
                    is_error: false,
                },
                Event {
                    seq: 2,
                    role: EventRole::Tool,
                    timestamp: None,
                    content: "Call edit_file".to_string(),
                    tool_kind: Some(ToolKind::EditFile),
                    tool_name: Some("edit_file".to_string()),
                    tool_input: Some("src/middleware/auth.rs".to_string()),
                    is_error: false,
                },
                Event {
                    seq: 3,
                    role: EventRole::Assistant,
                    timestamp: None,
                    content: "Updated auth.rs to verify RS256 public key.".to_string(),
                    tool_kind: None,
                    tool_name: None,
                    tool_input: None,
                    is_error: false,
                },
            ],
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn test_transferred_transcripts_contain_no_secrets() {
        // Assembled at runtime so the source holds no literal shaped like a real token.
        let key = format!("gh{}", "p_0123456789abcdefghijABCDEFGHIJ012345");
        let mut detail = mock_detail();
        detail.session.title = format!("deploy with {key}");
        detail.events[0].content = format!("My token is {key}. Switch middleware to RS256.");
        detail.events[1].tool_input = Some(format!("GITHUB_TOKEN={key} gh release create"));

        let claude = tempdir().unwrap();
        let res = export_to_claude_code_in(claude.path(), &detail).unwrap();
        assert_eq!(res.redacted_secrets, 3);
        let written = fs::read_to_string(&res.written_path).unwrap();
        assert!(!written.contains(&key));
        assert!(written.contains("Switch middleware to RS256."));

        let codex = tempdir().unwrap();
        let res = export_to_codex_in(codex.path(), &detail).unwrap();
        assert_eq!(res.redacted_secrets, 3);
        assert!(!fs::read_to_string(&res.written_path).unwrap().contains(&key));
    }

    #[test]
    fn test_roundtrip_ucf_to_claude_code_jsonl() {
        let dir = tempdir().unwrap();
        let detail = mock_detail();
        let res = export_to_claude_code_in(dir.path(), &detail).unwrap();
        assert_eq!(res.transferred_messages, 2);
        assert!(Path::new(&res.written_path).is_file());

        // Verify ClaudeCodeAdapter can cleanly parse the exported JSONL back into UCF
        let adapter = ClaudeCodeAdapter::new(dir.path().to_path_buf());
        let discovered = adapter.discover_sessions().unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].native_id, res.new_session_id);
        let loaded = adapter.load_detail(&discovered[0], 50).unwrap();
        assert!(loaded.events.iter().any(|e| e.content.contains("RS256")));
    }

    #[test]
    fn test_roundtrip_ucf_to_codex_rollout_jsonl() {
        let dir = tempdir().unwrap();
        let detail = mock_detail();
        let res = export_to_codex_in(dir.path(), &detail).unwrap();
        assert_eq!(res.transferred_messages, 2);
        assert!(Path::new(&res.written_path).is_file());

        // Verify CodexAdapter can cleanly parse the exported rollout JSONL back into UCF
        let adapter = CodexAdapter::new(dir.path().to_path_buf());
        let discovered = adapter.discover_sessions().unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].native_id, res.new_session_id);
        let loaded = adapter.load_detail(&discovered[0], 50).unwrap();
        assert_eq!(loaded.events.len(), 2);
        assert!(loaded.events[1].content.contains("auth.rs"));
    }
}
