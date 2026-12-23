//! IDE Session Adapters (Claude Code / OpenAI Codex / Google Antigravity).
//! Every adapter implements `SessionAdapter` and maps strictly to UCF.

pub mod antigravity;
pub mod claude_code;
pub mod codex;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};

use chrono::DateTime;
use thiserror::Error;

use crate::db::IndexDb;
use crate::ucf::{truncate_utf8, Event, EventRole, Session, SessionDetail, SourceTool, SyncSummary};

pub const DEFAULT_FTS_BODY_BUDGET_BYTES: usize = 32 * 1024;
pub const DEFAULT_MAX_EVENTS: usize = 400;
pub const MAX_EVENT_CONTENT_BYTES: usize = 16 * 1024;

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub struct DiscoveredSession {
    pub session: Session,
    /// Optional pre-extracted FTS text (avoids re-opening large files or O(N^2) rescans).
    pub inline_fts_body: Option<String>,
}

pub trait SessionAdapter: Send + Sync {
    fn tool(&self) -> SourceTool;

    fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError>;

    fn discover_with_bodies(&self) -> Result<Vec<DiscoveredSession>, AdapterError> {
        Ok(self
            .discover_sessions()?
            .into_iter()
            .map(|session| DiscoveredSession {
                session,
                inline_fts_body: None,
            })
            .collect())
    }

    fn load_detail(
        &self,
        session: &Session,
        max_events: usize,
    ) -> Result<SessionDetail, AdapterError>;

    fn extract_fts_body(
        &self,
        session: &Session,
        max_bytes: usize,
    ) -> Result<String, AdapterError>;
}

pub fn default_adapters() -> Vec<Box<dyn SessionAdapter>> {
    vec![
        Box::new(claude_code::ClaudeCodeAdapter::default()),
        Box::new(codex::CodexAdapter::default()),
        Box::new(antigravity::AntigravityAdapter::default()),
    ]
}

pub fn adapter_for(tool: SourceTool) -> Box<dyn SessionAdapter> {
    match tool {
        SourceTool::ClaudeCode => Box::new(claude_code::ClaudeCodeAdapter::default()),
        SourceTool::Codex => Box::new(codex::CodexAdapter::default()),
        SourceTool::Antigravity => Box::new(antigravity::AntigravityAdapter::default()),
    }
}

/// Perform incremental sync across all adapters WITHOUT holding the SQLite mutex
/// during disk scanning or decompression, then commit changes in a single batch transaction.
pub fn sync_all_adapters_lockfree(db_arc: &Arc<Mutex<IndexDb>>) -> SyncSummary {
    let start = Instant::now();
    let existing_fps: HashMap<String, (i64, u64)> = {
        match db_arc.lock() {
            Ok(db) => db.load_all_fingerprints().unwrap_or_default(),
            Err(_) => HashMap::new(),
        }
    };

    let adapters = default_adapters();
    let mut to_upsert: Vec<(Session, String)> = Vec::new();
    let mut keep_history_ids: HashSet<String> = HashSet::new();
    let mut skipped_unchanged = 0usize;
    let mut warnings = Vec::new();

    for adapter in &adapters {
        match adapter.discover_with_bodies() {
            Ok(items) => {
                for item in items {
                    let session = item.session;
                    if session.source_path.starts_with("history:") {
                        keep_history_ids.insert(session.id.clone());
                    }

                    if let Some(&(mtime, size)) = existing_fps.get(&session.id)
                        && mtime == session.source_mtime_ms
                        && size == session.source_size_bytes
                        && (mtime != 0 || size != 0)
                    {
                        skipped_unchanged += 1;
                        continue;
                    }

                    let body = match item.inline_fts_body {
                        Some(inline) => inline,
                        None => adapter
                            .extract_fts_body(&session, DEFAULT_FTS_BODY_BUDGET_BYTES)
                            .unwrap_or_else(|_| session.preview.clone()),
                    };

                    to_upsert.push((session, body));
                }
            }
            Err(err) => {
                warnings.push(format!("{} scan error: {err}", adapter.tool().display_name()));
            }
        }
    }

    let indexed_sessions = to_upsert.len();
    let (claude_code_count, codex_count, antigravity_count) = match db_arc.lock() {
        Ok(mut db) => {
            if let Err(err) = db.upsert_sessions_batch(&to_upsert) {
                warnings.push(format!("batch upsert failed: {err}"));
            }
            if let Err(err) = db.prune_stale_history_sessions(&keep_history_ids) {
                warnings.push(format!("prune history failed: {err}"));
            }
            db.count_by_tool().unwrap_or((0, 0, 0))
        }
        Err(err) => {
            warnings.push(format!("db lock error: {err}"));
            (0, 0, 0)
        }
    };

    SyncSummary {
        total_sessions: claude_code_count + codex_count + antigravity_count,
        indexed_sessions,
        skipped_unchanged,
        claude_code_count,
        codex_count,
        antigravity_count,
        duration_ms: start.elapsed().as_millis() as u64,
        warnings,
    }
}

/// Open either a plain text `.jsonl` file or a `.zst` compressed JSONL file as a streaming `BufRead`.
pub fn open_maybe_zst(path: &Path) -> Result<Box<dyn BufRead>, AdapterError> {
    let file = File::open(path)?;
    let is_zst = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zst"))
        .unwrap_or(false);
    if is_zst {
        let decoder = zstd::stream::read::Decoder::new(file)?;
        Ok(Box::new(BufReader::new(decoder)))
    } else {
        Ok(Box::new(BufReader::new(file)))
    }
}

/// Raw tail lines buffered while streaming a transcript, so only the lines that
/// actually end up in the event window are JSON-parsed.
const TAIL_RING_MAX_BYTES: usize = 32 * 1024 * 1024;
const TAIL_RING_MAX_LINES: usize = 20_000;
/// Lines above this size (pasted images, huge tool output) are parsed right away and kept as
/// their already-truncated events, so a few of them cannot crowd everything else out.
const TAIL_RING_EAGER_PARSE_BYTES: usize = 256 * 1024;

enum TailEntry {
    Raw(String),
    Parsed(Vec<Event>),
}

impl TailEntry {
    fn cost(&self) -> usize {
        match self {
            Self::Raw(line) => line.len(),
            Self::Parsed(events) => events
                .iter()
                .map(|e| e.content.len() + e.tool_input.as_ref().map_or(0, String::len) + 64)
                .sum(),
        }
    }
}

/// How many of `max_events` are reserved for the start of the session (the original
/// request); the rest go to its most recent events.
fn head_quota(max_events: usize) -> usize {
    (max_events / 8).clamp(1, 60).min(max_events)
}

fn omitted_marker(seq: u32, omitted: Option<usize>) -> Event {
    let content = match omitted {
        Some(n) => format!("[… {n} earlier events omitted …]"),
        None => "[… earlier events omitted …]".to_string(),
    };
    Event {
        seq,
        role: EventRole::System,
        timestamp: None,
        content,
        tool_kind: None,
        tool_name: None,
        tool_input: None,
        is_error: false,
    }
}

/// Keep the first few and the most recent events of an already-loaded list.
pub fn window_events(events: Vec<Event>, max_events: usize) -> Vec<Event> {
    if events.len() <= max_events {
        return events;
    }
    let head = head_quota(max_events);
    let tail = max_events - head;
    let omitted = events.len() - head - tail;
    let tail_start = events.len() - tail;
    let mut out = Vec::with_capacity(max_events + 1);
    for (idx, ev) in events.into_iter().enumerate() {
        if idx == head {
            out.push(omitted_marker(ev.seq, Some(omitted)));
        }
        if idx < head || idx >= tail_start {
            out.push(ev);
        }
    }
    out
}

/// Stream a JSONL transcript and return at most `max_events` events (plus one marker):
/// the opening events and the most recent ones. A handoff needs where the session ended
/// up, so the middle of a long session is what gets dropped, never its tail.
///
/// `parse_line` appends the events found on one line; `seq` is assigned here.
pub fn collect_windowed_events(
    mut reader: Box<dyn BufRead>,
    max_events: usize,
    mut parse_line: impl FnMut(&str, &mut Vec<Event>),
) -> Vec<Event> {
    let head_cap = head_quota(max_events);
    let tail_cap = max_events.saturating_sub(head_cap);

    let mut head: Vec<Event> = Vec::new();
    let mut ring: VecDeque<TailEntry> = VecDeque::new();
    let mut ring_bytes = 0usize;
    let mut lines_evicted = false;
    let mut raw = Vec::new();

    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if head.len() < head_cap {
            parse_line(line, &mut head);
            continue;
        }
        let entry = if line.len() > TAIL_RING_EAGER_PARSE_BYTES {
            let mut events = Vec::new();
            parse_line(line, &mut events);
            if events.is_empty() {
                continue;
            }
            TailEntry::Parsed(events)
        } else {
            TailEntry::Raw(line.to_string())
        };
        ring_bytes += entry.cost();
        ring.push_back(entry);
        while ring.len() > 1
            && (ring_bytes > TAIL_RING_MAX_BYTES || ring.len() > TAIL_RING_MAX_LINES)
        {
            if let Some(old) = ring.pop_front() {
                ring_bytes -= old.cost();
                lines_evicted = true;
            }
        }
    }

    // Parse buffered lines newest-first and stop once the tail is full.
    let mut tail_chunks: Vec<Vec<Event>> = Vec::new();
    let mut tail_len = 0usize;
    let mut lines_unparsed = 0usize;
    let mut ring_iter = ring.into_iter().rev();
    for entry in ring_iter.by_ref() {
        let chunk = match entry {
            TailEntry::Parsed(events) => events,
            TailEntry::Raw(line) => {
                let mut events = Vec::new();
                parse_line(&line, &mut events);
                events
            }
        };
        tail_len += chunk.len();
        tail_chunks.push(chunk);
        if tail_len >= tail_cap {
            lines_unparsed = ring_iter.len();
            break;
        }
    }
    let mut tail: Vec<Event> = tail_chunks.into_iter().rev().flatten().collect();
    let overflow = tail.len().saturating_sub(tail_cap);
    tail.drain(..overflow);

    let gap = lines_evicted || lines_unparsed > 0 || overflow > 0;
    let mut out = head;
    if gap && !tail.is_empty() {
        out.push(omitted_marker(0, None));
    }
    out.append(&mut tail);
    for (idx, ev) in out.iter_mut().enumerate() {
        ev.seq = idx as u32 + 1;
    }
    out
}

/// Build FTS text from both ends of a session so late errors and conclusions are searchable,
/// not just whatever fit in the byte budget from the start.
pub fn fts_body_from_events(events: &[Event], max_bytes: usize) -> String {
    const PER_EVENT: usize = 2048;
    let head_budget = max_bytes / 4;
    let mut head = String::new();
    let mut next = 0usize;
    while next < events.len() && head.len() < head_budget {
        let content = &events[next].content;
        if !content.is_empty() {
            head.push_str(&truncate_utf8(content, PER_EVENT));
            head.push('\n');
        }
        next += 1;
    }

    let mut tail_parts: Vec<String> = Vec::new();
    let mut used = head.len();
    for ev in events[next..].iter().rev() {
        if used >= max_bytes {
            break;
        }
        if !ev.content.is_empty() {
            let part = truncate_utf8(&ev.content, PER_EVENT);
            used += part.len() + 1;
            tail_parts.push(part);
        }
    }
    for part in tail_parts.iter().rev() {
        head.push_str(part);
        head.push('\n');
    }
    truncate_utf8(&head, max_bytes)
}

/// Iterate lines of a transcript, replacing invalid UTF-8 instead of stopping at it
/// (`BufRead::lines` ends the whole scan on the first bad byte).
pub fn lossy_lines(mut reader: Box<dyn BufRead>) -> impl Iterator<Item = String> {
    let mut raw = Vec::new();
    std::iter::from_fn(move || {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(String::from_utf8_lossy(&raw).into_owned()),
        }
    })
}

pub fn file_fingerprint(path: &Path) -> (i64, u64) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            (mtime_ms, meta.len())
        }
        Err(_) => (0, 0),
    }
}

pub fn parse_timestamp_ms(raw: &str) -> Option<i64> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(n) = raw.parse::<i64>() {
        return Some(normalize_epoch_ms(n));
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        return Some(ndt.and_utc().timestamp_millis());
    }
    if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f") {
        return Some(ndt.and_utc().timestamp_millis());
    }
    None
}

pub fn normalize_epoch_ms(ts: i64) -> i64 {
    if ts <= 0 {
        0
    } else if ts < 10_000_000_000 {
        ts * 1000
    } else {
        ts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn text_event(content: &str) -> Event {
        Event {
            seq: 0,
            role: EventRole::User,
            timestamp: None,
            content: content.to_string(),
            tool_kind: None,
            tool_name: None,
            tool_input: None,
            is_error: false,
        }
    }

    fn collect(lines: usize, max_events: usize) -> Vec<Event> {
        let mut src = String::new();
        for i in 0..lines {
            src.push_str(&format!("m{i}\n\n"));
        }
        collect_windowed_events(Box::new(Cursor::new(src)), max_events, |line, out| {
            out.push(text_event(line))
        })
    }

    #[test]
    fn test_windowed_events_keep_head_and_latest_tail() {
        // Short sessions come back whole, in order, with no marker.
        let all = collect(40, 400);
        assert_eq!(all.len(), 40);
        assert_eq!(all[0].content, "m0");
        assert_eq!(all[39].content, "m39");
        assert!(all.iter().all(|e| e.role == EventRole::User));

        let ev = collect(5000, 400);
        assert_eq!(ev.len(), 401);
        assert_eq!(ev[0].content, "m0");
        assert_eq!(ev[49].content, "m49");
        assert_eq!(ev[50].role, EventRole::System);
        assert!(ev[50].content.contains("omitted"));
        assert_eq!(ev[51].content, "m4650");
        assert_eq!(ev.last().unwrap().content, "m4999");
        assert!(ev.iter().enumerate().all(|(i, e)| e.seq == i as u32 + 1));

        // One event over the limit still drops from the middle, not the end.
        let ev = collect(401, 400);
        assert_eq!(ev.last().unwrap().content, "m400");
        assert_eq!(ev[51].content, "m51");
    }

    #[test]
    fn test_windowed_events_tolerate_invalid_utf8_and_multi_event_lines() {
        let mut bytes = b"a\n".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);
        bytes.extend_from_slice(b"b\n");
        let ev = collect_windowed_events(Box::new(Cursor::new(bytes)), 400, |line, out| {
            out.push(text_event(line));
            out.push(text_event("extra"));
        });
        assert_eq!(ev.len(), 6);
        assert_eq!(ev[4].content, "b");
    }

    #[test]
    fn test_window_events_and_fts_body_cover_both_ends() {
        let events: Vec<Event> = (0..1000)
            .map(|i| Event { seq: i + 1, ..text_event(&format!("line-{i} {}", "x".repeat(200))) })
            .collect();
        let win = window_events(events.clone(), 100);
        assert_eq!(win.len(), 101);
        assert_eq!(win[12].role, EventRole::System);
        assert!(win[12].content.contains("900"));
        assert!(win.last().unwrap().content.starts_with("line-999 "));

        let body = fts_body_from_events(&events, 8 * 1024);
        assert!(body.len() <= 8 * 1024 + 32);
        assert!(body.contains("line-0 "));
        assert!(body.contains("line-999 "));
        assert!(!body.contains("line-500 "));
        assert!(body.find("line-0 ").unwrap() < body.find("line-999 ").unwrap());
    }

    /// `cargo test --release -- --ignored bench_load_detail --nocapture`
    #[test]
    #[ignore]
    fn bench_load_detail_largest_real_sessions() {
        for adapter in default_adapters() {
            let mut sessions = adapter.discover_sessions().unwrap_or_default();
            sessions.retain(|s| !s.source_path.starts_with("history:"));
            sessions.sort_by_key(|s| std::cmp::Reverse(s.source_size_bytes));
            for session in sessions.iter().take(3) {
                let start = Instant::now();
                let detail = adapter.load_detail(session, DEFAULT_MAX_EVENTS).unwrap();
                let detail_ms = start.elapsed().as_millis();
                let start = Instant::now();
                let body = adapter
                    .extract_fts_body(session, DEFAULT_FTS_BODY_BUDGET_BYTES)
                    .unwrap_or_default();
                println!(
                    "{:<18} {:>7.1} MB{}  load_detail={}ms events={} last_ts={:?}  fts={}ms ({} bytes)",
                    adapter.tool().display_name(),
                    session.source_size_bytes as f64 / 1_048_576.0,
                    if session.source_path.ends_with(".zst") { " zst" } else { "    " },
                    detail_ms,
                    detail.events.len(),
                    detail.events.iter().rev().find_map(|e| e.timestamp),
                    start.elapsed().as_millis(),
                    body.len(),
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn bench_local_sync_real_machine() {
        let db = Arc::new(Mutex::new(IndexDb::open_in_memory().unwrap()));
        let summary = sync_all_adapters_lockfree(&db);
        println!(
            "REAL SYNC BENCH: total={}, indexed={}, cc={}, codex={}, agy={}, duration={}ms, warnings={}",
            summary.total_sessions,
            summary.indexed_sessions,
            summary.claude_code_count,
            summary.codex_count,
            summary.antigravity_count,
            summary.duration_ms,
            summary.warnings.len()
        );
        // Second run should be nearly instant due to fingerprint skip
        let summary2 = sync_all_adapters_lockfree(&db);
        println!(
            "SECOND SYNC BENCH: skipped={}, indexed={}, duration={}ms",
            summary2.skipped_unchanged, summary2.indexed_sessions, summary2.duration_ms
        );
    }
}
