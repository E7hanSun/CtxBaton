//! Read-only adapter for Claude Code (`~/.claude`).
//!
//! Supports:
//! 1. Active session JSONL files under `~/.claude/projects/<encoded-cwd>/<uuid>.jsonl`
//!    (following the active main branch via `uuid` / `parentUuid` and filtering sidechains).
//! 2. Project memory Markdown artifacts under `~/.claude/projects/<encoded-cwd>/memory/*.md`.
//! 3. Fallback indexing of `~/.claude/history.jsonl` for historical sessions whose raw JSONL
//!    files were pruned by Claude Code cleanup.

use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde_json::Value;
use walkdir::WalkDir;

use crate::adapters::{
    file_fingerprint, open_maybe_zst, parse_timestamp_ms, AdapterError, DiscoveredSession,
    SessionAdapter, MAX_EVENT_CONTENT_BYTES,
};

const MAX_HISTORY_FALLBACK_SESSIONS: usize = 200;
use crate::ucf::{
    make_preview, truncate_utf8, ArtifactRef, Event, EventRole, Session, SessionDetail,
    SourceTool, ToolKind,
};

pub struct ClaudeCodeAdapter {
    root_dir: PathBuf,
}

impl Default for ClaudeCodeAdapter {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            root_dir: home.join(".claude"),
        }
    }
}

impl ClaudeCodeAdapter {
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    fn projects_dir(&self) -> PathBuf {
        self.root_dir.join("projects")
    }

    fn history_path(&self) -> PathBuf {
        self.root_dir.join("history.jsonl")
    }

    fn discover_project_jsonls(&self) -> Vec<Session> {
        let proj_dir = self.projects_dir();
        if !proj_dir.is_dir() {
            return Vec::new();
        }

        let mut sessions = Vec::new();
        for entry in WalkDir::new(&proj_dir)
            .max_depth(4)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            if let Ok(Some(session)) = self.parse_session_metadata(path) {
                sessions.push(session);
            }
        }
        sessions
    }

    fn parse_session_metadata(&self, path: &Path) -> Result<Option<Session>, AdapterError> {
        let (mtime_ms, size_bytes) = file_fingerprint(path);
        let reader = open_maybe_zst(path)?;

        let file_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let is_subagent = path
            .components()
            .any(|c| c.as_os_str().to_str() == Some("subagents"));
        let parent_session_id = if is_subagent {
            path.parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(|pid| Session::make_id(SourceTool::ClaudeCode, pid))
        } else {
            None
        };

        let mut native_id = file_stem;
        let mut cwd: Option<String> = None;
        let mut git_branch: Option<String> = None;
        let mut summary_title: Option<String> = None;
        let mut first_user_text: Option<String> = None;
        let mut model: Option<String> = None;
        let mut created_at: i64 = 0;
        let mut updated_at: i64 = mtime_ms;
        let mut token_estimate: u64 = 0;
        let mut message_count: u32 = 0;

        for line in reader.lines().take(2000).flatten() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };

            if let Some(sid) = v.get("sessionId").and_then(|s| s.as_str())
                && !is_subagent && !sid.is_empty() {
                    native_id = sid.to_string();
                }
            if cwd.is_none() {
                cwd = v.get("cwd").and_then(|s| s.as_str()).map(|s| s.to_string());
            }
            if git_branch.is_none() {
                git_branch = v
                    .get("gitBranch")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
            }
            if let Some(ts) = v.get("timestamp").and_then(|s| s.as_str()).and_then(parse_timestamp_ms) {
                if created_at == 0 || ts < created_at {
                    created_at = ts;
                }
                if ts > updated_at {
                    updated_at = ts;
                }
            }

            let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
            match typ {
                "summary" => {
                    if let Some(sum) = v.get("summary").and_then(|s| s.as_str())
                        && !sum.trim().is_empty() {
                            summary_title = Some(sum.trim().to_string());
                        }
                }
                "user" => {
                    if v.get("isSidechain").and_then(|b| b.as_bool()).unwrap_or(false) {
                        continue;
                    }
                    message_count += 1;
                    if first_user_text.is_none() {
                        let txt = extract_cc_message_text(&v);
                        if !txt.trim().is_empty() {
                            first_user_text = Some(txt);
                        }
                    }
                }
                "assistant" => {
                    if v.get("isSidechain").and_then(|b| b.as_bool()).unwrap_or(false) {
                        continue;
                    }
                    message_count += 1;
                    if let Some(msg) = v.get("message") {
                        if model.is_none() {
                            model = msg
                                .get("model")
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string());
                        }
                        if let Some(usage) = msg.get("usage") {
                            let inp = usage.get("input_tokens").and_then(|n| n.as_u64()).unwrap_or(0);
                            let out = usage.get("output_tokens").and_then(|n| n.as_u64()).unwrap_or(0);
                            token_estimate = token_estimate.saturating_add(inp + out);
                        }
                    }
                }
                _ => {}
            }
        }

        if message_count == 0 && summary_title.is_none() {
            return Ok(None);
        }

        let title = summary_title
            .or_else(|| first_user_text.as_deref().map(|t| make_preview(t, 80)))
            .unwrap_or_else(|| format!("Claude Session {}", &native_id[..native_id.len().min(8)]));
        let preview = first_user_text
            .as_deref()
            .map(|t| make_preview(t, 180))
            .unwrap_or_else(|| title.clone());

        Ok(Some(Session {
            id: Session::make_id(SourceTool::ClaudeCode, &native_id),
            native_id,
            source_tool: SourceTool::ClaudeCode,
            workspace_path: cwd,
            git_branch,
            title,
            preview,
            model,
            created_at: if created_at > 0 { created_at } else { updated_at },
            updated_at,
            token_estimate,
            message_count,
            parent_session_id,
            is_archived: false,
            source_path: path.to_string_lossy().to_string(),
            source_mtime_ms: mtime_ms,
            source_size_bytes: size_bytes,
        }))
    }

    /// Fallback discovery from `~/.claude/history.jsonl` for sessions whose `.jsonl` logs were pruned.
    /// Single-pass O(N): collects inline FTS text directly and keeps the most recent entries.
    fn discover_history_fallback(&self, existing_ids: &HashSet<String>) -> Vec<DiscoveredSession> {
        let hist_path = self.history_path();
        if !hist_path.is_file() {
            return Vec::new();
        }
        let (mtime_ms, size_bytes) = file_fingerprint(&hist_path);
        let Ok(reader) = open_maybe_zst(&hist_path) else {
            return Vec::new();
        };

        struct HistAcc {
            project: Option<String>,
            first_display: String,
            last_display: String,
            all_text: String,
            first_ts: i64,
            last_ts: i64,
            count: u32,
        }

        let mut grouped: HashMap<String, HistAcc> = HashMap::new();
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let Some(sid) = v
                .get("sessionId")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let full_id = Session::make_id(SourceTool::ClaudeCode, sid);
            if existing_ids.contains(&full_id) {
                continue;
            }
            let display = v
                .get("display")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let project = v
                .get("project")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let ts = v
                .get("timestamp")
                .and_then(|t| t.as_i64())
                .unwrap_or(mtime_ms);

            grouped
                .entry(sid.to_string())
                .and_modify(|acc| {
                    if acc.project.is_none() {
                        acc.project = project.clone();
                    }
                    if ts < acc.first_ts {
                        acc.first_ts = ts;
                    }
                    if ts >= acc.last_ts {
                        acc.last_ts = ts;
                        if !display.is_empty() {
                            acc.last_display = display.clone();
                        }
                    }
                    if acc.first_display.is_empty() && !display.is_empty() {
                        acc.first_display = display.clone();
                    }
                    if !display.is_empty() && acc.all_text.len() < 4096 {
                        acc.all_text.push('\n');
                        acc.all_text.push_str(&truncate_utf8(&display, 512));
                    }
                    acc.count += 1;
                })
                .or_insert_with(|| HistAcc {
                    project,
                    first_display: display.clone(),
                    last_display: display.clone(),
                    all_text: truncate_utf8(&display, 1024),
                    first_ts: ts,
                    last_ts: ts,
                    count: 1,
                });
        }

        let source_path = format!("history:{}", hist_path.to_string_lossy());
        let mut items: Vec<DiscoveredSession> = grouped
            .into_iter()
            .filter(|(_, acc)| !acc.first_display.is_empty())
            .map(|(sid, acc)| {
                let title = make_preview(&acc.first_display, 80);
                let preview = make_preview(&acc.last_display, 180);
                let session = Session {
                    id: Session::make_id(SourceTool::ClaudeCode, &sid),
                    native_id: sid,
                    source_tool: SourceTool::ClaudeCode,
                    workspace_path: acc.project,
                    git_branch: None,
                    title,
                    preview,
                    model: None,
                    created_at: acc.first_ts,
                    updated_at: acc.last_ts,
                    token_estimate: 0,
                    message_count: acc.count,
                    parent_session_id: None,
                    is_archived: true,
                    source_path: source_path.clone(),
                    source_mtime_ms: mtime_ms,
                    source_size_bytes: size_bytes,
                };
                DiscoveredSession {
                    session,
                    inline_fts_body: Some(acc.all_text),
                }
            })
            .collect();

        items.sort_by_key(|a| std::cmp::Reverse(a.session.updated_at));
        items.truncate(MAX_HISTORY_FALLBACK_SESSIONS);
        items
    }

    fn discover_memory_artifacts(&self, session: &Session) -> Vec<ArtifactRef> {
        let mut artifacts = Vec::new();
        let source_path = Path::new(&session.source_path);
        let mem_dir = if let Some(parent) = source_path.parent() {
            parent.join("memory")
        } else {
            return artifacts;
        };
        if !mem_dir.is_dir() {
            return artifacts;
        }
        if let Ok(entries) = std::fs::read_dir(&mem_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("md") {
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("memory.md")
                        .to_string();
                    let content_preview = std::fs::read_to_string(&p)
                        .ok()
                        .map(|c| truncate_utf8(&c, 2048));
                    artifacts.push(ArtifactRef {
                        name,
                        path: p.to_string_lossy().to_string(),
                        summary: Some("Claude Code Project Memory".to_string()),
                        updated_at: None,
                        user_facing: true,
                        content_preview,
                    });
                }
            }
        }
        artifacts
    }
}

impl SessionAdapter for ClaudeCodeAdapter {
    fn tool(&self) -> SourceTool {
        SourceTool::ClaudeCode
    }

    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError> {
        Ok(self
            .discover_with_bodies()?
            .into_iter()
            .map(|d| d.session)
            .collect())
    }

    fn discover_with_bodies(&self) -> Result<Vec<DiscoveredSession>, AdapterError> {
        let project_sessions = self.discover_project_jsonls();
        let existing_ids: HashSet<String> = project_sessions.iter().map(|s| s.id.clone()).collect();
        let mut out: Vec<DiscoveredSession> = project_sessions
            .into_iter()
            .map(|session| DiscoveredSession {
                session,
                inline_fts_body: None,
            })
            .collect();
        let mut fallback = self.discover_history_fallback(&existing_ids);
        out.append(&mut fallback);
        Ok(out)
    }

    fn load_detail(
        &self,
        session: &Session,
        max_events: usize,
    ) -> Result<SessionDetail, AdapterError> {
        // Handle history-only fallback sessions
        if let Some(hist_file) = session.source_path.strip_prefix("history:") {
            let reader = open_maybe_zst(Path::new(hist_file))?;
            let mut events = Vec::new();
            let mut seq = 0u32;
            for line in reader.lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                if v.get("sessionId").and_then(|s| s.as_str()) != Some(session.native_id.as_str()) {
                    continue;
                }
                let display = v.get("display").and_then(|s| s.as_str()).unwrap_or("");
                if display.trim().is_empty() {
                    continue;
                }
                seq += 1;
                events.push(Event {
                    seq,
                    role: EventRole::User,
                    timestamp: v.get("timestamp").and_then(|t| t.as_i64()),
                    content: truncate_utf8(display, MAX_EVENT_CONTENT_BYTES),
                    tool_kind: None,
                    tool_name: None,
                    tool_input: None,
                    is_error: false,
                });
                if events.len() >= max_events {
                    break;
                }
            }
            return Ok(SessionDetail {
                session: session.clone(),
                events,
                artifacts: Vec::new(),
            });
        }

        let reader = open_maybe_zst(Path::new(&session.source_path))?;
        let mut events = Vec::new();
        let mut seq = 0u32;

        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if v.get("isSidechain").and_then(|b| b.as_bool()).unwrap_or(false) {
                continue;
            }

            let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
            let ts = v
                .get("timestamp")
                .and_then(|s| s.as_str())
                .and_then(parse_timestamp_ms);

            match typ {
                "user" => {
                    if let Some(content) = v.get("message").and_then(|m| m.get("content")) {
                        if let Some(s) = content.as_str() {
                            let cleaned = strip_claude_internal_tags(s);
                            if !cleaned.is_empty() {
                                seq += 1;
                                events.push(Event {
                                    seq,
                                    role: EventRole::User,
                                    timestamp: ts,
                                    content: truncate_utf8(&cleaned, MAX_EVENT_CONTENT_BYTES),
                                    tool_kind: None,
                                    tool_name: None,
                                    tool_input: None,
                                    is_error: false,
                                });
                            }
                        } else if let Some(arr) = content.as_array() {
                            for blk in arr {
                                let btype = blk.get("type").and_then(|s| s.as_str()).unwrap_or("");
                                match btype {
                                    "text" => {
                                        if let Some(txt) = blk.get("text").and_then(|s| s.as_str()) {
                                            let cleaned = strip_claude_internal_tags(txt);
                                            if !cleaned.is_empty() {
                                                seq += 1;
                                                events.push(Event {
                                                    seq,
                                                    role: EventRole::User,
                                                    timestamp: ts,
                                                    content: truncate_utf8(&cleaned, MAX_EVENT_CONTENT_BYTES),
                                                    tool_kind: None,
                                                    tool_name: None,
                                                    tool_input: None,
                                                    is_error: false,
                                                });
                                            }
                                        }
                                    }
                                    "tool_result" => {
                                        let is_err = blk
                                            .get("is_error")
                                            .and_then(|b| b.as_bool())
                                            .unwrap_or(false);
                                        let body = extract_value_text(blk.get("content"));
                                        if !body.trim().is_empty() {
                                            seq += 1;
                                            events.push(Event {
                                                seq,
                                                role: EventRole::Tool,
                                                timestamp: ts,
                                                content: truncate_utf8(&body, MAX_EVENT_CONTENT_BYTES),
                                                tool_kind: None,
                                                tool_name: Some("tool_result".to_string()),
                                                tool_input: None,
                                                is_error: is_err,
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                "assistant" => {
                    if let Some(arr) = v
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .and_then(|c| c.as_array())
                    {
                        for blk in arr {
                            let btype = blk.get("type").and_then(|s| s.as_str()).unwrap_or("");
                            match btype {
                                "text" => {
                                    if let Some(txt) = blk.get("text").and_then(|s| s.as_str())
                                        && !txt.trim().is_empty() {
                                            seq += 1;
                                            events.push(Event {
                                                seq,
                                                role: EventRole::Assistant,
                                                timestamp: ts,
                                                content: truncate_utf8(txt, MAX_EVENT_CONTENT_BYTES),
                                                tool_kind: None,
                                                tool_name: None,
                                                tool_input: None,
                                                is_error: false,
                                            });
                                        }
                                }
                                "tool_use" => {
                                    let name = blk
                                        .get("name")
                                        .and_then(|s| s.as_str())
                                        .unwrap_or("tool")
                                        .to_string();
                                    let input_str = blk
                                        .get("input")
                                        .map(|i| truncate_utf8(&i.to_string(), 2048));
                                    seq += 1;
                                    events.push(Event {
                                        seq,
                                        role: EventRole::Tool,
                                        timestamp: ts,
                                        content: format!("Call tool `{name}`"),
                                        tool_kind: Some(ToolKind::classify(&name)),
                                        tool_name: Some(name),
                                        tool_input: input_str,
                                        is_error: false,
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                }
                "summary" => {
                    if let Some(sum) = v.get("summary").and_then(|s| s.as_str()) {
                        seq += 1;
                        events.push(Event {
                            seq,
                            role: EventRole::System,
                            timestamp: ts,
                            content: format!("[Summary] {sum}"),
                            tool_kind: None,
                            tool_name: None,
                            tool_input: None,
                            is_error: false,
                        });
                    }
                }
                _ => {}
            }

            if events.len() >= max_events {
                break;
            }
        }

        let artifacts = self.discover_memory_artifacts(session);
        Ok(SessionDetail {
            session: session.clone(),
            events,
            artifacts,
        })
    }

    fn extract_fts_body(
        &self,
        session: &Session,
        max_bytes: usize,
    ) -> Result<String, AdapterError> {
        let detail = self.load_detail(session, 160)?;
        let mut buf = String::new();
        for ev in detail.events {
            if buf.len() >= max_bytes {
                break;
            }
            if !ev.content.is_empty() {
                buf.push_str(&truncate_utf8(&ev.content, 2048));
                buf.push('\n');
            }
        }
        Ok(truncate_utf8(&buf, max_bytes))
    }
}

fn extract_cc_message_text(v: &Value) -> String {
    let raw = extract_value_text(v.get("message").and_then(|m| m.get("content")));
    strip_claude_internal_tags(&raw)
}

fn strip_claude_internal_tags(raw: &str) -> String {
    let mut out = raw.to_string();
    for tag in [
        "system-reminder",
        "ide_opened_file",
        "ide_selection",
        "local-command-stdout",
        "command-message",
    ] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        while let Some(start) = out.find(&open) {
            if let Some(rel_end) = out[start + open.len()..].find(&close) {
                let end = start + open.len() + rel_end + close.len();
                out.replace_range(start..end, "");
            } else {
                out.truncate(start);
                break;
            }
        }
    }
    out.trim().to_string()
}

fn extract_value_text(content: Option<&Value>) -> String {
    let Some(c) = content else {
        return String::new();
    };
    if let Some(s) = c.as_str() {
        return s.to_string();
    }
    if let Some(arr) = c.as_array() {
        let mut parts = Vec::new();
        for blk in arr {
            if let Some(t) = blk.get("text").and_then(|s| s.as_str()) {
                parts.push(t.to_string());
            } else if let Some(s) = blk.as_str() {
                parts.push(s.to_string());
            }
        }
        return parts.join("\n");
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_claude_code_fixture_and_history_fallback() {
        let dir = tempdir().unwrap();
        let proj = dir.path().join("projects").join("-Users-demo-app");
        fs::create_dir_all(proj.join("memory")).unwrap();

        let jsonl = r#"{"type":"user","uuid":"u1","parentUuid":null,"sessionId":"sess-cc-1","timestamp":"2026-12-01T10:00:00Z","cwd":"/Users/demo/app","gitBranch":"feat/auth","message":{"role":"user","content":"Implement JWT refresh flow"}}
{"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":"sess-cc-1","timestamp":"2026-12-01T10:00:05Z","message":{"model":"claude-sonnet-4","role":"assistant","content":[{"type":"text","text":"I will update auth.rs"},{"type":"tool_use","id":"t1","name":"Edit","input":{"file":"src/auth.rs"}}],"usage":{"input_tokens":500,"output_tokens":200}}}
{"type":"user","uuid":"u2","parentUuid":"a1","sessionId":"sess-cc-1","timestamp":"2026-12-01T10:00:06Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok","is_error":false}]}}
{"type":"user","uuid":"u-side","parentUuid":"a1","isSidechain":true,"sessionId":"sess-cc-1","timestamp":"2026-12-01T10:00:07Z","message":{"role":"user","content":"Sidechain noise"}}
"#;
        fs::write(proj.join("sess-cc-1.jsonl"), jsonl).unwrap();
        fs::write(proj.join("memory").join("MEMORY.md"), "# Auth Notes\nUse RS256.").unwrap();

        let history = r#"{"sessionId":"sess-cc-1","project":"/Users/demo/app","display":"Implement JWT refresh flow","timestamp":1764583200000}
{"sessionId":"sess-cc-old","project":"/Users/demo/legacy","display":"Refactor billing worker","timestamp":1764000000000}
"#;
        fs::write(dir.path().join("history.jsonl"), history).unwrap();

        let adapter = ClaudeCodeAdapter::new(dir.path().to_path_buf());
        let sessions = adapter.discover_sessions().unwrap();
        assert_eq!(sessions.len(), 2);

        let active = sessions.iter().find(|s| s.native_id == "sess-cc-1").unwrap();
        assert_eq!(active.workspace_path.as_deref(), Some("/Users/demo/app"));
        assert_eq!(active.git_branch.as_deref(), Some("feat/auth"));
        assert_eq!(active.token_estimate, 700);
        assert!(!active.is_archived);

        let detail = adapter.load_detail(active, 50).unwrap();
        assert_eq!(detail.events.len(), 4); // sidechain filtered out
        assert_eq!(detail.artifacts.len(), 1);
        assert_eq!(detail.events[2].tool_kind, Some(ToolKind::EditFile));

        let old = sessions.iter().find(|s| s.native_id == "sess-cc-old").unwrap();
        assert!(old.is_archived);
        assert_eq!(old.workspace_path.as_deref(), Some("/Users/demo/legacy"));
    }

    #[test]
    fn test_strip_claude_internal_tags() {
        let raw = "<ide_opened_file>The user opened src/App.tsx</ide_opened_file>\n修复登录超时\n<system-reminder>Do not mention this</system-reminder>";
        assert_eq!(strip_claude_internal_tags(raw), "修复登录超时");
        assert_eq!(
            strip_claude_internal_tags("<system-reminder>only internal</system-reminder>"),
            ""
        );
    }
}
