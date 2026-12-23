//! Read-only adapter for Google Antigravity (`~/.gemini/antigravity`).
//!
//! Strategy (strictly read-only, never modifies private `.db` state):
//! 1. Read-only query `conversation_summaries.db` (`conversation_summaries` table) for fast metadata.
//! 2. Parse `brain/<conv-id>/.system_generated/logs/transcript.jsonl` for structured turns & tools.
//! 3. Prioritize `brain/<conv-id>/*.md` + `*.metadata.json` as high-signal `ArtifactRef` entries.

use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::adapters::{
    collect_events_near_ends, collect_windowed_events, file_fingerprint, fts_body_from_events,
    open_maybe_zst, parse_timestamp_ms, AdapterError, SessionAdapter, FTS_EVENT_WINDOW,
    FTS_TAIL_READ_BYTES, MAX_EVENT_CONTENT_BYTES,
};
use crate::ucf::{
    make_preview, truncate_utf8, ArtifactRef, Event, EventRole, Session, SessionDetail,
    SourceTool, ToolKind,
};

pub struct AntigravityAdapter {
    root_dir: PathBuf,
}

impl Default for AntigravityAdapter {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            root_dir: home.join(".gemini").join("antigravity"),
        }
    }
}

impl AntigravityAdapter {
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    fn summaries_db_path(&self) -> PathBuf {
        self.root_dir.join("conversation_summaries.db")
    }

    fn brain_dir(&self) -> PathBuf {
        self.root_dir.join("brain")
    }

    fn transcript_path(&self, conv_id: &str) -> PathBuf {
        self.brain_dir()
            .join(conv_id)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl")
    }

    fn load_summary_map(&self) -> HashMap<String, SummaryRow> {
        let db_path = self.summaries_db_path();
        let mut map = HashMap::new();
        if !db_path.is_file() {
            return map;
        }
        let Ok(conn) = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return map;
        };

        let Ok(mut stmt) = conn.prepare(
            r#"
            SELECT conversation_id, title, preview, step_count,
                   CAST(last_modified_time AS TEXT),
                   workspace_uris, parent_conversation_id, killed
            FROM conversation_summaries
            "#,
        ) else {
            return map;
        };

        let Ok(rows) = stmt.query_map([], |r| {
            Ok(SummaryRow {
                conversation_id: r.get(0)?,
                title: r.get::<_, String>(1).unwrap_or_default(),
                preview: r.get::<_, String>(2).unwrap_or_default(),
                step_count: r.get::<_, i64>(3).unwrap_or(0) as u32,
                last_modified_time: r.get::<_, String>(4).unwrap_or_default(),
                workspace_uris: r.get::<_, String>(5).unwrap_or_default(),
                parent_conversation_id: r.get::<_, String>(6).unwrap_or_default(),
                killed: r.get::<_, i64>(7).unwrap_or(0) != 0,
            })
        }) else {
            return map;
        };

        for row in rows.flatten() {
            map.insert(row.conversation_id.clone(), row);
        }
        map
    }

    fn discover_artifacts(&self, conv_id: &str) -> Vec<ArtifactRef> {
        let conv_dir = self.brain_dir().join(conv_id);
        let mut artifacts = Vec::new();
        let Ok(entries) = std::fs::read_dir(&conv_dir) else {
            return artifacts;
        };

        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if p.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("artifact.md")
                .to_string();

            let meta_path = PathBuf::from(format!("{}.metadata.json", p.to_string_lossy()));
            let mut summary = None;
            let mut updated_at = None;
            let mut user_facing = true;

            if let Ok(meta_text) = std::fs::read_to_string(&meta_path)
                && let Ok(mv) = serde_json::from_str::<Value>(&meta_text) {
                    summary = mv.get("summary").and_then(|s| s.as_str()).map(|s| s.to_string());
                    updated_at = mv
                        .get("updatedAt")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string());
                    if let Some(uf) = mv.get("userFacing").and_then(|b| b.as_bool()) {
                        user_facing = uf;
                    }
                }

            let content_preview = std::fs::read_to_string(&p)
                .ok()
                .map(|c| truncate_utf8(&c, 4096));

            artifacts.push(ArtifactRef {
                name,
                path: p.to_string_lossy().to_string(),
                summary,
                updated_at,
                user_facing,
                content_preview,
            });
        }

        artifacts.sort_by(|a, b| a.name.cmp(&b.name));
        artifacts
    }
}

struct SummaryRow {
    conversation_id: String,
    title: String,
    preview: String,
    step_count: u32,
    last_modified_time: String,
    workspace_uris: String,
    parent_conversation_id: String,
    killed: bool,
}

impl SessionAdapter for AntigravityAdapter {
    fn tool(&self) -> SourceTool {
        SourceTool::Antigravity
    }

    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError> {
        let summaries = self.load_summary_map();
        let brain = self.brain_dir();
        if !brain.is_dir() {
            return Ok(Vec::new());
        }

        let mut sessions = Vec::new();
        for entry in std::fs::read_dir(&brain)?.flatten() {
            let conv_dir = entry.path();
            if !conv_dir.is_dir() {
                continue;
            }
            let Some(conv_id) = conv_dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let transcript = self.transcript_path(conv_id);
            if !transcript.is_file() {
                continue;
            }

            let (mtime_ms, size_bytes) = file_fingerprint(&transcript);
            let sum = summaries.get(conv_id);

            let (first_user, model, tokens, first_ts, line_count) =
                quick_scan_transcript(&transcript);

            let title = sum
                .map(|s| clean_antigravity_user_text(&s.title))
                .filter(|t| !t.is_empty())
                .map(|t| make_preview(&t, 90))
                .or_else(|| first_user.as_deref().map(|t| make_preview(t, 90)))
                .unwrap_or_else(|| format!("Antigravity {}", &conv_id[..conv_id.len().min(8)]));

            let preview = sum
                .map(|s| clean_antigravity_user_text(&s.preview))
                .filter(|p| !p.is_empty())
                .map(|p| make_preview(&p, 180))
                .or_else(|| first_user.as_deref().map(|t| make_preview(t, 180)))
                .unwrap_or_else(|| title.clone());

            let workspace_path = sum.and_then(|s| parse_first_workspace_uri(&s.workspace_uris));
            let updated_at = sum
                .and_then(|s| parse_timestamp_ms(&s.last_modified_time))
                .unwrap_or(mtime_ms)
                .max(mtime_ms);
            let parent_session_id = sum
                .map(|s| s.parent_conversation_id.trim())
                .filter(|p| !p.is_empty())
                .map(|p| Session::make_id(SourceTool::Antigravity, p));

            sessions.push(Session {
                id: Session::make_id(SourceTool::Antigravity, conv_id),
                native_id: conv_id.to_string(),
                source_tool: SourceTool::Antigravity,
                workspace_path,
                git_branch: None,
                title,
                preview,
                model,
                created_at: first_ts.unwrap_or(updated_at),
                updated_at,
                token_estimate: tokens,
                message_count: sum.map(|s| s.step_count).filter(|&c| c > 0).unwrap_or(line_count),
                parent_session_id,
                is_archived: sum.map(|s| s.killed).unwrap_or(false),
                source_path: transcript.to_string_lossy().to_string(),
                source_mtime_ms: mtime_ms,
                source_size_bytes: size_bytes,
            });
        }

        Ok(sessions)
    }

    fn load_detail(
        &self,
        session: &Session,
        max_events: usize,
    ) -> Result<SessionDetail, AdapterError> {
        let path = Path::new(&session.source_path);
        let events = if path.is_file() {
            collect_windowed_events(open_maybe_zst(path)?, max_events, parse_antigravity_line)
        } else {
            Vec::new()
        };

        let artifacts = self.discover_artifacts(&session.native_id);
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
        let mut buf = String::new();
        // Prioritize Markdown artifacts in search index
        for art in self.discover_artifacts(&session.native_id) {
            if buf.len() >= max_bytes {
                break;
            }
            buf.push_str(&art.name);
            buf.push('\n');
            if let Some(sum) = art.summary {
                buf.push_str(&sum);
                buf.push('\n');
            }
            if let Some(prev) = art.content_preview {
                buf.push_str(&prev);
                buf.push('\n');
            }
        }

        // Artifacts come first but may not use the whole budget: the transcript always gets a share.
        let mut buf = truncate_utf8(&buf, max_bytes / 2);
        let path = Path::new(&session.source_path);
        if path.is_file() {
            let events = collect_events_near_ends(
                path,
                FTS_EVENT_WINDOW,
                FTS_TAIL_READ_BYTES,
                parse_antigravity_line,
            )?;
            buf.push_str(&fts_body_from_events(&events, max_bytes.saturating_sub(buf.len())));
        }
        Ok(truncate_utf8(&buf, max_bytes))
    }
}

/// Map one `transcript.jsonl` line to UCF events.
fn parse_antigravity_line(line: &str, out: &mut Vec<Event>) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
        let ts = v
            .get("created_at")
            .and_then(|s| s.as_str())
            .and_then(parse_timestamp_ms);

        match typ {
            "USER_INPUT" => {
                let raw = v.get("content").and_then(|s| s.as_str()).unwrap_or("");
                let content = clean_antigravity_user_text(raw);
                if !content.is_empty() {
                    out.push(Event {
                        seq: 0,
                        role: EventRole::User,
                        timestamp: ts,
                        content: truncate_utf8(&content, MAX_EVENT_CONTENT_BYTES),
                        tool_kind: None,
                        tool_name: None,
                        tool_input: None,
                        is_error: false,
                    });
                }
            }
            "PLANNER_RESPONSE" => {
                if let Some(content) = v.get("content").and_then(|s| s.as_str())
                    && !content.trim().is_empty() {
                        out.push(Event {
                            seq: 0,
                            role: EventRole::Assistant,
                            timestamp: ts,
                            content: truncate_utf8(content, MAX_EVENT_CONTENT_BYTES),
                            tool_kind: None,
                            tool_name: None,
                            tool_input: None,
                            is_error: false,
                        });
                    }
                if let Some(tool_calls) = v.get("tool_calls").and_then(|a| a.as_array()) {
                    for tc in tool_calls {
                        let name = tc
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("tool")
                            .to_string();
                        let args = tc
                            .get("args")
                            .map(|a| truncate_utf8(&a.to_string(), 2048));
                        out.push(Event {
                            seq: 0,
                            role: EventRole::Tool,
                            timestamp: ts,
                            content: format!("Call `{name}`"),
                            tool_kind: Some(ToolKind::classify(&name)),
                            tool_name: Some(name),
                            tool_input: args,
                            is_error: false,
                        });
                    }
                }
            }
            "GENERIC" => {
                let exit_code = v.get("exit_code").and_then(|n| n.as_i64());
                let err = v.get("error").and_then(|s| s.as_str());
                let content = v.get("content").and_then(|s| s.as_str()).unwrap_or("");
                let is_error = err.is_some() || exit_code.map(|c| c != 0).unwrap_or(false);
                let body = if let Some(e) = err {
                    format!("Error: {e}\n{content}")
                } else {
                    content.to_string()
                };
                if !body.trim().is_empty() {
                    out.push(Event {
                        seq: 0,
                        role: EventRole::Tool,
                        timestamp: ts,
                        content: truncate_utf8(&body, 4096),
                        tool_kind: None,
                        tool_name: Some("tool_output".to_string()),
                        tool_input: None,
                        is_error,
                    });
                }
            }
            "ERROR_MESSAGE" => {
                let content = v.get("content").and_then(|s| s.as_str()).unwrap_or("");
                if !content.trim().is_empty() {
                    out.push(Event {
                        seq: 0,
                        role: EventRole::System,
                        timestamp: ts,
                        content: truncate_utf8(content, 4096),
                        tool_kind: None,
                        tool_name: None,
                        tool_input: None,
                        is_error: true,
                    });
                }
            }
            _ => {}
        }
}

fn quick_scan_transcript(path: &Path) -> (Option<String>, Option<String>, u64, Option<i64>, u32) {
    let Ok(reader) = open_maybe_zst(path) else {
        return (None, None, 0, None, 0);
    };
    let mut first_user = None;
    let mut model = None;
    let mut tokens = 0u64;
    let mut first_ts = None;
    let mut count = 0u32;

    for line in reader.lines().take(500).flatten() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        count += 1;
        if first_ts.is_none() {
            first_ts = v
                .get("created_at")
                .and_then(|s| s.as_str())
                .and_then(parse_timestamp_ms);
        }
        let typ = v.get("type").and_then(|s| s.as_str()).unwrap_or("");
        if typ == "USER_INPUT" && first_user.is_none() {
            first_user = v
                .get("content")
                .and_then(|s| s.as_str())
                .map(clean_antigravity_user_text)
                .filter(|s| !s.is_empty());
        } else if typ == "PLANNER_RESPONSE" {
            if model.is_none() {
                model = v
                    .get("model")
                    .and_then(|s| s.as_str())
                    .map(|s| s.to_string());
            }
            let inp = v.get("input_tokens").and_then(|n| n.as_u64()).unwrap_or(0);
            let out = v.get("output_tokens").and_then(|n| n.as_u64()).unwrap_or(0);
            tokens = tokens.saturating_add(inp + out);
        }
    }

    (first_user, model, tokens, first_ts, count)
}

/// Strip Antigravity's internal prompt wrapper tags (`<USER_REQUEST>`, `<ADDITIONAL_METADATA>`,
/// `<USER_SETTINGS_CHANGE>`, `<SYSTEM_MESSAGE>`, `<CONTEXT_SUMMARY>`) so only the user's real text remains.
fn clean_antigravity_user_text(raw: &str) -> String {
    let mut extracted = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<USER_REQUEST>") {
        let after = &rest[start + "<USER_REQUEST>".len()..];
        if let Some(end) = after.find("</USER_REQUEST>") {
            let chunk = after[..end].trim();
            if !chunk.is_empty() {
                extracted.push(chunk.to_string());
            }
            rest = &after[end + "</USER_REQUEST>".len()..];
        } else {
            let chunk = after.trim();
            if !chunk.is_empty() {
                extracted.push(chunk.to_string());
            }
            break;
        }
    }
    if !extracted.is_empty() {
        return extracted.join("\n\n");
    }

    let mut out = raw.to_string();
    for tag in [
        "ADDITIONAL_METADATA",
        "USER_SETTINGS_CHANGE",
        "SYSTEM_MESSAGE",
        "CONTEXT_SUMMARY",
    ] {
        out = strip_xml_block(&out, tag);
    }
    out.trim().to_string()
}

fn strip_xml_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = input.to_string();
    while let Some(start) = out.find(&open) {
        if let Some(rel_end) = out[start + open.len()..].find(&close) {
            let end = start + open.len() + rel_end + close.len();
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out
}

fn parse_first_workspace_uri(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // `workspace_uris` may be a JSON array `["file:///Users/..."]` or comma/newline separated string
    let candidate = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<String>>(trimmed)
            .ok()
            .and_then(|v| v.into_iter().next())
    } else {
        trimmed
            .split([',', '\n'])
            .map(|s| s.trim().trim_matches('"').to_string())
            .find(|s| !s.is_empty())
    }?;

    let stripped = candidate.strip_prefix("file://").unwrap_or(&candidate);
    let decoded = percent_decode_simple(stripped);
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        return Some(decoded[1..].to_string());
    }
    Some(decoded)
}

fn percent_decode_simple(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_antigravity_transcript_and_artifact_fixture() {
        let dir = tempdir().unwrap();
        let conv_dir = dir.path().join("brain").join("conv-agy-1");
        let logs_dir = conv_dir.join(".system_generated").join("logs");
        fs::create_dir_all(&logs_dir).unwrap();

        let transcript = r#"{"step_index":0,"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":"2026-12-18T07:00:00Z","content":"Build CtxBaton MVP"}
{"step_index":1,"type":"PLANNER_RESPONSE","source":"MODEL","created_at":"2026-12-18T07:00:05Z","model":"gemini-3-pro","input_tokens":1200,"output_tokens":350,"content":"Let's start with UCF.","tool_calls":[{"name":"read_file","args":{"Path":"/repo/AGENTS.md"}}]}
{"step_index":2,"type":"GENERIC","source":"MODEL","created_at":"2026-12-18T07:00:06Z","content":"file contents here","exit_code":0}
"#;
        fs::write(logs_dir.join("transcript.jsonl"), transcript).unwrap();
        fs::write(conv_dir.join("plan.md"), "# MVP Plan\n1. UCF\n2. FTS5").unwrap();
        fs::write(
            conv_dir.join("plan.md.metadata.json"),
            r#"{"summary":"Phase 1 implementation plan","userFacing":true,"updatedAt":"2026-12-18T07:00:05Z"}"#,
        )
        .unwrap();

        let adapter = AntigravityAdapter::new(dir.path().to_path_buf());
        let sessions = adapter.discover_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].native_id, "conv-agy-1");
        assert_eq!(sessions[0].token_estimate, 1550);

        let detail = adapter.load_detail(&sessions[0], 50).unwrap();
        assert_eq!(detail.events.len(), 4);
        assert_eq!(detail.events[2].tool_kind, Some(ToolKind::ReadFile));
        assert_eq!(detail.artifacts.len(), 1);
        assert_eq!(detail.artifacts[0].name, "plan.md");
        assert_eq!(
            detail.artifacts[0].summary.as_deref(),
            Some("Phase 1 implementation plan")
        );
    }

    #[test]
    fn test_long_transcript_keeps_latest_steps() {
        let dir = tempdir().unwrap();
        let conv = dir.path().join("brain").join("conv-long");
        let logs = conv.join(".system_generated").join("logs");
        fs::create_dir_all(&logs).unwrap();
        let mut lines = vec![
            r#"{"type":"USER_INPUT","created_at":"2026-12-01T10:00:00Z","content":"<USER_REQUEST>Original goal: redesign onboarding</USER_REQUEST>"}"#.to_string(),
        ];
        for i in 0..900 {
            lines.push(
                serde_json::json!({ "type": "PLANNER_RESPONSE", "created_at": "2026-12-01T10:00:01Z", "content": format!("step {i}") })
                    .to_string(),
            );
        }
        lines.push(r#"{"type":"ERROR_MESSAGE","created_at":"2026-12-01T11:00:00Z","content":"build failed: missing asset"}"#.to_string());
        let transcript = AntigravityAdapter::new(dir.path().to_path_buf()).transcript_path("conv-long");
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::write(&transcript, lines.join("\n") + "\n").unwrap();

        let adapter = AntigravityAdapter::new(dir.path().to_path_buf());
        let sessions = adapter.discover_sessions().unwrap();
        let detail = adapter.load_detail(&sessions[0], 400).unwrap();
        assert_eq!(detail.events.len(), 401);
        assert!(detail.events[0].content.contains("Original goal"));
        let last = detail.events.last().unwrap();
        assert_eq!(last.content, "build failed: missing asset");
        assert!(last.is_error);

        // Search text: artifacts, then both ends of the transcript, even with a large artifact.
        fs::write(conv.join("plan.md"), format!("# Onboarding Plan\n{}", "detail ".repeat(20_000))).unwrap();
        let body = adapter.extract_fts_body(&sessions[0], 32 * 1024).unwrap();
        assert!(body.contains("Onboarding Plan"));
        assert!(body.contains("Original goal"));
        assert!(body.contains("build failed: missing asset"));
        assert!(body.len() <= 32 * 1024 + 32);
    }

    #[test]
    fn test_clean_antigravity_user_text_strips_internal_xml() {
        let raw = r#"<USER_REQUEST>
清理一下磁盘空间
</USER_REQUEST>
<ADDITIONAL_METADATA>
The current local time is: 2026-12-23T09:46:54+08:00.
</ADDITIONAL_METADATA>
<USER_SETTINGS_CHANGE>
The user changed setting Model Selection from None to Gemini Neon (High).
</USER_SETTINGS_CHANGE>"#;
        assert_eq!(clean_antigravity_user_text(raw), "清理一下磁盘空间");

        let plain = "Plain user prompt without tags";
        assert_eq!(clean_antigravity_user_text(plain), plain);
    }
}
