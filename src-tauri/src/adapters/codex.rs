//! Read-only adapter for OpenAI Codex (`~/.codex`).
//!
//! Strategy (calibrated against real local schema):
//! 1. Read-only query `~/.codex/state_5.sqlite` (`threads` table) for fast metadata discovery.
//! 2. Transparently stream both plain `.jsonl` and zstd-compressed `.zst` rollout files
//!    (98%+ of historical Codex sessions are `.zst`).
//! 3. Fallback to scanning `sessions/` and `archived_sessions/` if SQLite is absent.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use walkdir::WalkDir;

use crate::adapters::{
    collect_windowed_events, file_fingerprint, normalize_epoch_ms, open_maybe_zst,
    parse_timestamp_ms, AdapterError, DiscoveredSession, SessionAdapter, MAX_EVENT_CONTENT_BYTES,
};

/// Deep-index full rollout contents for the N most recent Codex sessions during sync;
/// older `.zst` archives index metadata/preview immediately and decompress lazily on open.
const CODEX_DEEP_INDEX_LIMIT: usize = 35;
use crate::ucf::{
    make_preview, truncate_utf8, Event, EventRole, Session, SessionDetail, SourceTool, ToolKind,
};

pub struct CodexAdapter {
    root_dir: PathBuf,
}

impl Default for CodexAdapter {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            root_dir: home.join(".codex"),
        }
    }
}

impl CodexAdapter {
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    fn state_db_path(&self) -> PathBuf {
        self.root_dir.join("state_5.sqlite")
    }

    fn discover_from_sqlite(&self) -> Result<Vec<Session>, AdapterError> {
        let db_path = self.state_db_path();
        if !db_path.is_file() {
            return Ok(Vec::new());
        }

        let conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;

        let mut stmt = conn.prepare(
            r#"
            SELECT t.id,
                   t.rollout_path,
                   COALESCE(t.created_at_ms, t.created_at),
                   COALESCE(t.updated_at_ms, t.updated_at),
                   CASE
                       WHEN (t.cwd LIKE '%/.codex/worktrees/%' OR t.cwd = '' OR t.cwd = '/')
                            AND pr.path IS NOT NULL AND pr.path != ''
                       THEN pr.path
                       ELSE t.cwd
                   END AS resolved_cwd,
                   COALESCE(NULLIF(t.name, ''), NULLIF(t.title, ''), NULLIF(t.first_user_message, ''), ''),
                   COALESCE(NULLIF(t.preview, ''), NULLIF(t.first_user_message, ''), t.title),
                   t.model,
                   t.tokens_used,
                   t.archived,
                   t.git_branch,
                   t.attached_thread_parent_id,
                   t.source,
                   t.thread_source,
                   t.has_user_event
            FROM threads t
            LEFT JOIN project_roots pr ON pr.project_id = t.project_id AND pr.position = 0
            ORDER BY COALESCE(t.updated_at_ms, t.updated_at) DESC
            "#,
        )?;

        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<String>>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, i64>(14)?,
            ))
        })?;

        let mut sessions = Vec::new();
        for row in rows {
            let (
                native_id,
                rollout_path,
                created_raw,
                updated_raw,
                cwd,
                title_raw,
                preview_raw,
                model,
                tokens_used,
                archived,
                git_branch,
                attached_parent_id,
                source_raw,
                thread_source,
                has_user_event,
            ) = row?;

            let is_subagent = thread_source.as_deref() == Some("subagent")
                || source_raw.trim_start().starts_with("{\"subagent\"");

            // Skip empty internal/draft threads with no user interaction and no title
            if has_user_event == 0 && title_raw.trim().is_empty() && !is_subagent {
                continue;
            }

            let resolved_parent = attached_parent_id
                .filter(|p| !p.is_empty())
                .or_else(|| extract_codex_subagent_parent(&source_raw))
                .or_else(|| {
                    if is_subagent {
                        Some("__subagent__".to_string())
                    } else {
                        None
                    }
                })
                .map(|p| Session::make_id(SourceTool::Codex, &p));

            let resolved_path = resolve_codex_rollout_path(&self.root_dir, &rollout_path);
            let (mtime_ms, size_bytes) = file_fingerprint(&resolved_path);
            let created_at = normalize_epoch_ms(created_raw);
            let updated_at = normalize_epoch_ms(updated_raw);

            let display_title = if title_raw.trim().is_empty() {
                format!("Codex Subagent {}", &native_id[..native_id.len().min(8)])
            } else {
                make_preview(&title_raw, 90)
            };

            sessions.push(Session {
                id: Session::make_id(SourceTool::Codex, &native_id),
                native_id,
                source_tool: SourceTool::Codex,
                workspace_path: if cwd.is_empty() { None } else { Some(cwd) },
                git_branch: git_branch.filter(|b| !b.is_empty()),
                title: display_title,
                preview: make_preview(&preview_raw, 180),
                model: model.filter(|m| !m.is_empty()),
                created_at,
                updated_at: if updated_at > 0 { updated_at } else { mtime_ms },
                token_estimate: tokens_used.max(0) as u64,
                message_count: 0,
                parent_session_id: resolved_parent,
                is_archived: archived != 0,
                source_path: resolved_path.to_string_lossy().to_string(),
                source_mtime_ms: mtime_ms,
                source_size_bytes: size_bytes,
            });
        }
        Ok(sessions)
    }

    fn discover_from_filesystem(&self) -> Vec<Session> {
        let mut sessions = Vec::new();
        for (sub, archived) in [("sessions", false), ("archived_sessions", true)] {
            let dir = self.root_dir.join(sub);
            if !dir.is_dir() {
                continue;
            }
            for entry in WalkDir::new(&dir).into_iter().filter_map(|e| e.ok()) {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if ext != "jsonl" && ext != "zst" {
                    continue;
                }
                if let Ok(Some(s)) = parse_codex_rollout_meta(path, archived) {
                    sessions.push(s);
                }
            }
        }
        sessions
    }
}

impl SessionAdapter for CodexAdapter {
    fn tool(&self) -> SourceTool {
        SourceTool::Codex
    }

    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError> {
        if self.state_db_path().is_file() {
            match self.discover_from_sqlite() {
                Ok(list) if !list.is_empty() => return Ok(list),
                _ => {}
            }
        }
        Ok(self.discover_from_filesystem())
    }

    fn discover_with_bodies(&self) -> Result<Vec<DiscoveredSession>, AdapterError> {
        let mut sessions = self.discover_sessions()?;
        sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        Ok(sessions
            .into_iter()
            .enumerate()
            .map(|(idx, session)| {
                let inline_fts_body = if idx < CODEX_DEEP_INDEX_LIMIT {
                    None
                } else {
                    Some(format!("{}\n{}", session.title, session.preview))
                };
                DiscoveredSession {
                    session,
                    inline_fts_body,
                }
            })
            .collect())
    }

    fn load_detail(
        &self,
        session: &Session,
        max_events: usize,
    ) -> Result<SessionDetail, AdapterError> {
        let path = Path::new(&session.source_path);
        if !path.is_file() {
            return Ok(SessionDetail {
                session: session.clone(),
                events: Vec::new(),
                artifacts: Vec::new(),
            });
        }

        let events =
            collect_windowed_events(open_maybe_zst(path)?, max_events, parse_codex_rollout_line);

        let mut updated_session = session.clone();
        if updated_session.message_count == 0 {
            updated_session.message_count = events.len() as u32;
        }

        Ok(SessionDetail {
            session: updated_session,
            events,
            artifacts: Vec::new(),
        })
    }

    fn extract_fts_body(
        &self,
        session: &Session,
        max_bytes: usize,
    ) -> Result<String, AdapterError> {
        let path = Path::new(&session.source_path);
        if !path.is_file() {
            return Ok(session.preview.clone());
        }

        let reader = open_maybe_zst(path)?;
        let mut buf = String::new();

        // Stream until byte budget is met so 360MB rollouts are indexed in milliseconds
        for line in reader.lines().take(2500).flatten() {
            if buf.len() >= max_bytes {
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if v.get("type").and_then(|s| s.as_str()) != Some("response_item") {
                continue;
            }
            let Some(payload) = v.get("payload") else {
                continue;
            };
            if payload.get("type").and_then(|s| s.as_str()) == Some("message") {
                let role = payload.get("role").and_then(|s| s.as_str()).unwrap_or("");
                if role == "user" || role == "assistant" {
                    let txt = extract_codex_message_content(payload.get("content"));
                    if role == "user" && is_codex_injected_system_message(&txt) {
                        continue;
                    }
                    if !txt.trim().is_empty() {
                        buf.push_str(&truncate_utf8(&txt, 2048));
                        buf.push('\n');
                    }
                }
            }
        }
        Ok(truncate_utf8(&buf, max_bytes))
    }
}

/// Map one rollout JSONL line to UCF events.
fn parse_codex_rollout_line(line: &str, out: &mut Vec<Event>) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
        let ts = v
            .get("timestamp")
            .and_then(|s| s.as_str())
            .and_then(parse_timestamp_ms);

        match typ {
            "response_item" => {
                let Some(payload) = v.get("payload") else {
                    return;
                };
                let ptype = payload.get("type").and_then(|s| s.as_str()).unwrap_or("");
                match ptype {
                    "message" => {
                        let role_str = payload.get("role").and_then(|s| s.as_str()).unwrap_or("");
                        if role_str == "developer" || role_str == "system" {
                            return;
                        }
                        let role = if role_str == "user" {
                            EventRole::User
                        } else {
                            EventRole::Assistant
                        };
                        let text = extract_codex_message_content(payload.get("content"));
                        if role == EventRole::User && is_codex_injected_system_message(&text) {
                            return;
                        }
                        if !text.trim().is_empty() {
                            out.push(Event {
                                seq: 0,
                                role,
                                timestamp: ts,
                                content: truncate_utf8(&text, MAX_EVENT_CONTENT_BYTES),
                                tool_kind: None,
                                tool_name: None,
                                tool_input: None,
                                is_error: false,
                            });
                        }
                    }
                    "custom_tool_call" | "function_call" => {
                        let name = payload
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("tool")
                            .to_string();
                        let raw_input = payload
                            .get("input")
                            .or_else(|| payload.get("arguments"))
                            .map(|val| match val {
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            });
                        out.push(Event {
                            seq: 0,
                            role: EventRole::Tool,
                            timestamp: ts,
                            content: format!("Call `{name}`"),
                            tool_kind: Some(ToolKind::classify(&name)),
                            tool_name: Some(name),
                            tool_input: raw_input.map(|s| truncate_utf8(&s, 2048)),
                            is_error: false,
                        });
                    }
                    "custom_tool_call_output" | "function_call_output" => {
                        let output = payload
                            .get("output")
                            .and_then(|s| s.as_str())
                            .unwrap_or("");
                        if !output.trim().is_empty() {
                            out.push(Event {
                                seq: 0,
                                role: EventRole::Tool,
                                timestamp: ts,
                                content: truncate_utf8(output, 4096),
                                tool_kind: None,
                                tool_name: Some("tool_output".to_string()),
                                tool_input: None,
                                is_error: output.contains("exit code")
                                    && !output.contains("exit code: 0"),
                            });
                        }
                    }
                    _ => {}
                }
            }
            "compacted" => {
                if let Some(msg) = v
                    .get("payload")
                    .and_then(|p| p.get("message"))
                    .and_then(|s| s.as_str())
                    && !msg.trim().is_empty() {
                        out.push(Event {
                            seq: 0,
                            role: EventRole::System,
                            timestamp: ts,
                            content: format!(
                                "[Compacted Context] {}",
                                truncate_utf8(msg, 4096)
                            ),
                            tool_kind: None,
                            tool_name: None,
                            tool_input: None,
                            is_error: false,
                        });
                    }
            }
            _ => {}
        }
}

fn resolve_codex_rollout_path(root_dir: &Path, raw: &str) -> PathBuf {
    let direct = PathBuf::from(raw);
    if direct.is_file() {
        return direct;
    }
    // Codex compresses older `.jsonl` into `.jsonl.zst` or `.zst`
    let with_zst = PathBuf::from(format!("{raw}.zst"));
    if with_zst.is_file() {
        return with_zst;
    }
    if let Some(stem) = raw.strip_suffix(".jsonl") {
        let alt_zst = PathBuf::from(format!("{stem}.zst"));
        if alt_zst.is_file() {
            return alt_zst;
        }
    }
    // Check relative to root_dir as fallback
    let rel = root_dir.join(raw);
    if rel.is_file() {
        return rel;
    }
    direct
}

fn parse_codex_rollout_meta(path: &Path, is_archived: bool) -> Result<Option<Session>, AdapterError> {
    let (mtime_ms, size_bytes) = file_fingerprint(path);
    let reader = open_maybe_zst(path)?;

    let mut native_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("codex")
        .to_string();
    let mut cwd: Option<String> = None;
    let mut model: Option<String> = None;
    let mut first_user: Option<String> = None;
    let mut created_at: i64 = 0;

    for line in reader.lines().take(300).flatten() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
        if created_at == 0
            && let Some(ts) = v
                .get("timestamp")
                .and_then(|s| s.as_str())
                .and_then(parse_timestamp_ms)
            {
                created_at = ts;
            }
        match typ {
            "session_meta" => {
                if let Some(p) = v.get("payload") {
                    if let Some(id) = p
                        .get("id")
                        .or_else(|| p.get("session_id"))
                        .and_then(|s| s.as_str())
                    {
                        native_id = id.to_string();
                    }
                    if cwd.is_none() {
                        cwd = p.get("cwd").and_then(|s| s.as_str()).map(|s| s.to_string());
                    }
                }
            }
            "turn_context" => {
                if let Some(p) = v.get("payload") {
                    if model.is_none() {
                        model = p.get("model").and_then(|s| s.as_str()).map(|s| s.to_string());
                    }
                    if cwd.is_none() {
                        cwd = p.get("cwd").and_then(|s| s.as_str()).map(|s| s.to_string());
                    }
                }
            }
            "response_item" => {
                if first_user.is_none()
                    && let Some(p) = v.get("payload")
                        && p.get("type").and_then(|s| s.as_str()) == Some("message")
                            && p.get("role").and_then(|s| s.as_str()) == Some("user")
                        {
                            let txt = extract_codex_message_content(p.get("content"));
                            if !is_codex_injected_system_message(&txt) {
                                first_user = Some(txt);
                            }
                        }
            }
            _ => {}
        }
    }

    let title = first_user
        .as_deref()
        .map(|t| make_preview(t, 80))
        .unwrap_or_else(|| format!("Codex Session {}", &native_id[..native_id.len().min(8)]));
    let preview = first_user
        .as_deref()
        .map(|t| make_preview(t, 180))
        .unwrap_or_else(|| title.clone());

    Ok(Some(Session {
        id: Session::make_id(SourceTool::Codex, &native_id),
        native_id,
        source_tool: SourceTool::Codex,
        workspace_path: cwd,
        git_branch: None,
        title,
        preview,
        model,
        created_at: if created_at > 0 { created_at } else { mtime_ms },
        updated_at: mtime_ms,
        token_estimate: 0,
        message_count: 0,
        parent_session_id: None,
        is_archived,
        source_path: path.to_string_lossy().to_string(),
        source_mtime_ms: mtime_ms,
        source_size_bytes: size_bytes,
    }))
}

fn extract_codex_subagent_parent(source_raw: &str) -> Option<String> {
    let trimmed = source_raw.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let v: Value = serde_json::from_str(trimmed).ok()?;
    v.get("subagent")
        .and_then(|s| s.get("thread_spawn"))
        .and_then(|ts| ts.get("parent_thread_id"))
        .and_then(|id| id.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Filter out Codex's internal injected system/environment/plugin-catalog blocks
/// that are stored under `role: "user"` in rollout JSONL files.
fn is_codex_injected_system_message(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    if t.starts_with("<environment_context>")
        || t.starts_with("<permissions instructions>")
        || t.starts_with("<INSTRUCTIONS>")
        || t.starts_with("# AGENTS.md instructions")
        || t.starts_with("<user_instructions>")
        || t.starts_with("<collaboration_mode>")
        || t.starts_with("<skills_instructions>")
        || t.starts_with("<turn_aborted>")
        || t.starts_with("<app-context>")
        || t.starts_with("<subagent_notification>")
    {
        return true;
    }
    // Codex injects curated plugin catalogs containing many `@openai-curated-remote` lines
    if t.matches("@openai-curated-remote").count() >= 3 {
        return true;
    }
    false
}

fn extract_codex_message_content(content: Option<&Value>) -> String {
    let Some(c) = content else {
        return String::new();
    };
    if let Some(s) = c.as_str() {
        return s.to_string();
    }
    if let Some(arr) = c.as_array() {
        let mut parts = Vec::new();
        for blk in arr {
            if let Some(txt) = blk.get("text").and_then(|s| s.as_str()) {
                parts.push(txt.to_string());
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
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn test_codex_jsonl_and_zst_fixtures() {
        let dir = tempdir().unwrap();
        let sess_dir = dir.path().join("sessions").join("2026").join("12").join("18");
        fs::create_dir_all(&sess_dir).unwrap();

        let rollout = r#"{"ordinal":0,"timestamp":"2026-12-18T06:00:00Z","type":"session_meta","payload":{"id":"codex-1","cwd":"/Users/demo/ctxbaton"}}
{"ordinal":1,"timestamp":"2026-12-18T06:00:01Z","type":"turn_context","payload":{"model":"gpt-5.3-codex","cwd":"/Users/demo/ctxbaton"}}
{"ordinal":2,"timestamp":"2026-12-18T06:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Add zstd decompression"}]}}
{"ordinal":3,"timestamp":"2026-12-18T06:00:03Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"c1","name":"exec","input":"cargo test"}}
{"ordinal":4,"timestamp":"2026-12-18T06:00:04Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Added zstd streaming support."}]}}
"#;

        // Write zstd-compressed rollout file
        let zst_path = sess_dir.join("rollout-2026-12-18T06-00-00-codex-1.zst");
        let file = fs::File::create(&zst_path).unwrap();
        let mut encoder = zstd::stream::write::Encoder::new(file, 3).unwrap();
        encoder.write_all(rollout.as_bytes()).unwrap();
        encoder.finish().unwrap();

        let adapter = CodexAdapter::new(dir.path().to_path_buf());
        let sessions = adapter.discover_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].native_id, "codex-1");
        assert_eq!(sessions[0].model.as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(
            sessions[0].workspace_path.as_deref(),
            Some("/Users/demo/ctxbaton")
        );

        let detail = adapter.load_detail(&sessions[0], 50).unwrap();
        assert_eq!(detail.events.len(), 3);
        assert_eq!(detail.events[1].tool_kind, Some(ToolKind::RunCommand));

        let fts = adapter.extract_fts_body(&sessions[0], 4096).unwrap();
        assert!(fts.contains("zstd decompression"));
        assert!(fts.contains("streaming support"));
    }

    #[test]
    fn test_long_rollout_keeps_latest_messages() {
        let dir = tempdir().unwrap();
        let day = dir.path().join("sessions").join("2026").join("12").join("01");
        fs::create_dir_all(&day).unwrap();
        let mut lines = vec![
            r#"{"timestamp":"2026-12-01T10:00:00Z","type":"session_meta","payload":{"id":"long-1","cwd":"/Users/demo/app"}}"#.to_string(),
        ];
        let msg = |role: &str, kind: &str, text: &str| {
            serde_json::json!({
                "timestamp": "2026-12-01T10:00:01Z", "type": "response_item",
                "payload": { "type": "message", "role": role, "content": [{ "type": kind, "text": text }] }
            })
            .to_string()
        };
        lines.push(msg("user", "input_text", "Original goal: speed up the indexer"));
        for i in 0..4000 {
            lines.push(msg("assistant", "output_text", &format!("step {i}")));
            lines.push(r#"{"timestamp":"2026-12-01T10:00:02Z","type":"event_msg","payload":{"type":"token_count"}}"#.to_string());
        }
        lines.push(msg("user", "input_text", "Now profile the zstd path"));
        fs::write(
            day.join("rollout-2026-12-01T10-00-00-long-1.jsonl"),
            lines.join("\n") + "\n",
        )
        .unwrap();

        let adapter = CodexAdapter::new(dir.path().to_path_buf());
        let sessions = adapter.discover_sessions().unwrap();
        let detail = adapter.load_detail(&sessions[0], 400).unwrap();
        assert_eq!(detail.events.len(), 401);
        assert!(detail.events[0].content.starts_with("Original goal"));
        assert_eq!(detail.events.last().unwrap().content, "Now profile the zstd path");
        assert!(detail.events.iter().any(|e| e.content == "step 3999"));
    }

    #[test]
    fn test_codex_subagent_parent_and_system_block_filter() {
        let src = r#"{"subagent":{"thread_spawn":{"parent_thread_id":"parent-123","depth":1}}}"#;
        assert_eq!(
            extract_codex_subagent_parent(src).as_deref(),
            Some("parent-123")
        );
        assert!(is_codex_injected_system_message(
            "<environment_context>\n  <cwd>/repo</cwd>\n</environment_context>"
        ));
        assert!(is_codex_injected_system_message(
            "vidIQ (app-1@openai-curated-remote)\nWolfram (app-2@openai-curated-remote)\nAsana (app-3@openai-curated-remote)"
        ));
        assert!(!is_codex_injected_system_message("请帮我排查这个 500 报错"));
    }
}
