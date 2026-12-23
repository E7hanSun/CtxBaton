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
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;
use serde_json::Value;
use walkdir::WalkDir;

use crate::adapters::{
    collect_windowed_events, file_fingerprint, fts_body_from_events, lossy_lines, open_maybe_zst,
    parse_timestamp_ms, window_events, AdapterError, DiscoveredSession, SessionAdapter,
    FTS_EVENT_WINDOW, MAX_EVENT_CONTENT_BYTES,
};

/// Parsed metadata per session file, keyed by path and reused while the file's
/// `(mtime, size)` fingerprint is unchanged, so every sync only re-reads files that changed.
type MetaCache = HashMap<PathBuf, ((i64, u64), Option<Session>)>;

fn meta_cache() -> &'static Mutex<MetaCache> {
    static CACHE: OnceLock<Mutex<MetaCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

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
        let mut seen: HashSet<PathBuf> = HashSet::new();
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
            seen.insert(path.to_path_buf());

            let fingerprint = file_fingerprint(path);
            let cached = meta_cache()
                .lock()
                .ok()
                .and_then(|c| c.get(path).filter(|(fp, _)| *fp == fingerprint).cloned());
            let parsed = match cached {
                Some((_, session)) => session,
                None => {
                    let session = self.parse_session_metadata(path).ok().flatten();
                    if let Ok(mut c) = meta_cache().lock() {
                        c.insert(path.to_path_buf(), (fingerprint, session.clone()));
                    }
                    session
                }
            };
            if let Some(session) = parsed {
                sessions.push(session);
            }
        }
        if let Ok(mut c) = meta_cache().lock() {
            c.retain(|p, _| !p.starts_with(&proj_dir) || seen.contains(p));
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

        for line in lossy_lines(reader) {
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
                // Newer Claude Code versions record the generated title here; the latest wins.
                "ai-title" => {
                    if let Some(title) = v.get("aiTitle").and_then(|s| s.as_str())
                        && !title.trim().is_empty() {
                            summary_title = Some(title.trim().to_string());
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
            }
            return Ok(SessionDetail {
                session: session.clone(),
                events: window_events(events, max_events),
                artifacts: Vec::new(),
            });
        }

        let source = Path::new(&session.source_path);
        let abandoned = find_abandoned_branches(source);
        let events = collect_windowed_events(open_maybe_zst(source)?, max_events, |line, out| {
            parse_cc_line(line, &abandoned, out)
        });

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
        let detail = self.load_detail(session, FTS_EVENT_WINDOW)?;
        Ok(fts_body_from_events(&detail.events, max_bytes))
    }
}

/// Map one session JSONL line to UCF events, skipping sidechains and abandoned branches.
fn parse_cc_line(line: &str, abandoned: &HashSet<String>, out: &mut Vec<Event>) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if v.get("isSidechain").and_then(|b| b.as_bool()).unwrap_or(false) {
            return;
        }
        if let Some(id) = v.get("uuid").and_then(|s| s.as_str())
            && abandoned.contains(id)
        {
            return;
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
                            out.push(Event {
                                seq: 0,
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
                                            out.push(Event {
                                                seq: 0,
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
                                        out.push(Event {
                                            seq: 0,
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
                                        out.push(Event {
                                            seq: 0,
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
                                out.push(Event {
                                    seq: 0,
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
                    out.push(Event {
                        seq: 0,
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
}

#[derive(Deserialize)]
struct LinkRow {
    uuid: Option<String>,
    #[serde(rename = "parentUuid")]
    parent_uuid: Option<String>,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: bool,
    #[serde(rename = "type", default)]
    typ: String,
}

/// Find entries on branches the user abandoned by rewinding or editing an earlier prompt.
///
/// Entries form a tree through `uuid` / `parentUuid`, but a fork is not always a rewind:
/// parallel tool calls also give one parent several children. So only a sibling branch that
/// starts with a real user prompt (not a tool result) and does not lead to the session's
/// latest message is treated as abandoned; everything else is kept.
fn find_abandoned_branches(path: &Path) -> HashSet<String> {
    struct Node {
        parent: Option<String>,
        is_prompt: bool,
    }
    let Ok(mut reader) = open_maybe_zst(path) else {
        return HashSet::new();
    };

    let mut nodes: HashMap<String, Node> = HashMap::new();
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    let mut leaf: Option<String> = None;
    let mut dialog_count = 0usize;
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&raw);
        if !line.contains("\"parentUuid\"") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<LinkRow>(line.trim()) else {
            continue;
        };
        let Some(uuid) = row.uuid else { continue };
        if row.is_sidechain {
            continue;
        }
        let is_dialog = row.typ == "user" || row.typ == "assistant";
        if is_dialog {
            dialog_count += 1;
            leaf = Some(uuid.clone());
        }
        if let Some(parent) = &row.parent_uuid {
            children.entry(parent.clone()).or_default().push(uuid.clone());
        }
        nodes.insert(
            uuid,
            Node {
                parent: row.parent_uuid,
                is_prompt: row.typ == "user" && !line.contains("\"tool_result\""),
            },
        );
    }

    if !children.values().any(|c| c.len() > 1) {
        return HashSet::new();
    }

    // Active path: from the latest user/assistant message back to the root.
    let mut active: HashSet<&str> = HashSet::new();
    let mut cursor = leaf.as_deref();
    while let Some(id) = cursor {
        if !active.insert(id) {
            break;
        }
        cursor = nodes.get(id).and_then(|n| n.parent.as_deref());
    }

    let mut stack: Vec<&str> = Vec::new();
    for siblings in children.values().filter(|c| c.len() > 1) {
        if !siblings.iter().any(|id| active.contains(id.as_str())) {
            continue;
        }
        for id in siblings {
            if !active.contains(id.as_str()) && nodes.get(id).is_some_and(|n| n.is_prompt) {
                stack.push(id);
            }
        }
    }
    let mut abandoned: HashSet<String> = HashSet::new();
    while let Some(id) = stack.pop() {
        if abandoned.insert(id.to_string())
            && let Some(kids) = children.get(id)
        {
            stack.extend(kids.iter().map(String::as_str));
        }
    }

    // If this would discard most of the conversation, the structure is not what we assume.
    let abandoned_dialog = abandoned.len();
    if abandoned_dialog * 2 > dialog_count.max(1) {
        return HashSet::new();
    }
    abandoned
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
        "local-command-caveat",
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

    fn cc_user(uuid: &str, parent: Option<&str>, text: &str) -> String {
        serde_json::json!({
            "type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": "s1",
            "timestamp": "2026-12-01T10:00:00Z", "cwd": "/Users/demo/app",
            "message": { "role": "user", "content": text }
        })
        .to_string()
    }

    fn cc_assistant(uuid: &str, parent: &str, block: Value) -> String {
        serde_json::json!({
            "type": "assistant", "uuid": uuid, "parentUuid": parent, "sessionId": "s1",
            "timestamp": "2026-12-01T10:00:01Z",
            "message": { "role": "assistant", "model": "claude", "content": [block],
                         "usage": { "input_tokens": 1, "output_tokens": 1 } }
        })
        .to_string()
    }

    fn cc_tool_result(uuid: &str, parent: &str, tool_id: &str, text: &str) -> String {
        serde_json::json!({
            "type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": "s1",
            "timestamp": "2026-12-01T10:00:02Z",
            "message": { "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": tool_id, "content": text }
            ] }
        })
        .to_string()
    }

    fn text(t: &str) -> Value {
        serde_json::json!({ "type": "text", "text": t })
    }

    fn tool_use(id: &str) -> Value {
        serde_json::json!({ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": "ls" } })
    }

    fn write_session(lines: &[String]) -> (tempfile::TempDir, ClaudeCodeAdapter, PathBuf) {
        let dir = tempdir().unwrap();
        let proj = dir.path().join("projects").join("-Users-demo-app");
        fs::create_dir_all(&proj).unwrap();
        let file = proj.join("s1.jsonl");
        fs::write(&file, lines.join("\n") + "\n").unwrap();
        let adapter = ClaudeCodeAdapter::new(dir.path().to_path_buf());
        (dir, adapter, file)
    }

    #[test]
    fn test_long_session_keeps_latest_events_and_full_metadata() {
        let mut lines = vec![cc_user("u0", None, "Original goal: migrate auth to RS256")];
        let mut parent = "u0".to_string();
        for i in 0..1500 {
            let a = format!("a{i}");
            lines.push(cc_assistant(&a, &parent, text(&format!("answer {i}"))));
            let u = format!("u{}", i + 1);
            lines.push(cc_user(&u, Some(&a), &format!("follow-up {i}")));
            parent = u;
        }
        lines.push(r#"{"type":"ai-title","aiTitle":"Migrate auth to RS256","sessionId":"s1"}"#.to_string());
        lines.push(cc_assistant("final", &parent, text("Blocked: token refresh fails with 401")));
        let (_dir, adapter, file) = write_session(&lines);

        let sessions = adapter.discover_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        // Counted over the whole file, not just its first 2000 lines.
        assert_eq!(sessions[0].message_count, 3002);
        assert_eq!(sessions[0].token_estimate, 3002);
        assert_eq!(sessions[0].title, "Migrate auth to RS256");

        let detail = adapter.load_detail(&sessions[0], 400).unwrap();
        assert_eq!(detail.events.len(), 401);
        assert!(detail.events[0].content.starts_with("Original goal"));
        assert_eq!(
            detail.events.last().unwrap().content,
            "Blocked: token refresh fails with 401"
        );
        assert!(detail.events.iter().any(|e| e.content == "follow-up 1499"));
        assert!(!detail.events.iter().any(|e| e.content == "follow-up 700"));

        // The end of the session is searchable, not only its beginning.
        let body = adapter.extract_fts_body(&sessions[0], 32 * 1024).unwrap();
        assert!(body.contains("Original goal"));
        assert!(body.contains("token refresh fails with 401"));

        // Metadata is cached per fingerprint and refreshed when the file grows.
        let mut more = fs::read_to_string(&file).unwrap();
        more.push_str(&cc_user("late", Some("final"), "one more"));
        more.push('\n');
        fs::write(&file, more).unwrap();
        assert_eq!(adapter.discover_sessions().unwrap()[0].message_count, 3003);
    }

    #[test]
    fn test_rewound_prompt_branch_is_dropped_but_parallel_tools_are_kept() {
        let lines = vec![
            cc_user("u1", None, "Add a retry helper"),
            cc_assistant("a1", "u1", text("Which backoff do you want?")),
            // First attempt, later rewound and re-asked.
            cc_user("u2-old", Some("a1"), "Use a fixed 5s delay"),
            cc_assistant("a2-old", "u2-old", text("Implemented fixed delay")),
            // The prompt that replaced it: same parent, different branch.
            cc_user("u2", Some("a1"), "Use exponential backoff"),
            // Parallel tool calls also fork the tree and must not be treated as a rewind.
            cc_assistant("a3", "u2", tool_use("t1")),
            cc_assistant("a4", "a3", tool_use("t2")),
            cc_tool_result("r1", "a3", "t1", "first tool output"),
            cc_tool_result("r2", "a4", "t2", "second tool output"),
            cc_assistant("a5", "r2", text("Exponential backoff is in place")),
        ];
        let (_dir, adapter, _file) = write_session(&lines);
        let sessions = adapter.discover_sessions().unwrap();
        let detail = adapter.load_detail(&sessions[0], 400).unwrap();
        let contents: Vec<&str> = detail.events.iter().map(|e| e.content.as_str()).collect();

        assert!(!contents.contains(&"Use a fixed 5s delay"));
        assert!(!contents.contains(&"Implemented fixed delay"));
        assert!(contents.contains(&"Use exponential backoff"));
        assert!(contents.contains(&"first tool output"));
        assert!(contents.contains(&"second tool output"));
        assert_eq!(*contents.last().unwrap(), "Exponential backoff is in place");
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
