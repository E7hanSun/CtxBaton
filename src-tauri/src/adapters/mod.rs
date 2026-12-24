//! IDE Session Adapters (Claude Code / OpenAI Codex / Google Antigravity).
//! Every adapter implements `SessionAdapter` and maps strictly to UCF.

pub mod antigravity;
pub mod claude_code;
pub mod codex;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use chrono::DateTime;
use thiserror::Error;

use crate::db::{IndexDb, IndexEntry, IndexedState};
use crate::ucf::{truncate_utf8, Event, EventRole, Session, SessionDetail, SourceTool, SyncSummary};

pub const DEFAULT_FTS_BODY_BUDGET_BYTES: usize = 32 * 1024;
/// Events (opening + most recent) an adapter reads when building full-text for one session.
pub const FTS_EVENT_WINDOW: usize = 160;
/// How far from the end of an uncompressed transcript full-text extraction reads. A session
/// that is still being written is re-indexed on every change, so this keeps that cost flat
/// however large the file has grown.
pub const FTS_TAIL_READ_BYTES: u64 = 16 * 1024 * 1024;
/// Time one sync pass may spend extracting full text. Sessions that do not fit are indexed by
/// title and preview first and completed by later passes, so the first sync over a large
/// history returns quickly instead of decompressing every archive up front.
pub const DEEP_INDEX_BUDGET_PER_PASS: Duration = Duration::from_millis(400);

/// Syncs run one at a time: a pass that scanned earlier must not remove sessions that a
/// later pass has just added.
static SYNC_SERIAL: Mutex<()> = Mutex::new(());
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

    /// Every session of this tool that currently exists. Sync removes indexed sessions that
    /// are missing from the result, so a failed scan must return `Err`, never an empty list.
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
    sync_adapters(db_arc, &default_adapters(), DEEP_INDEX_BUDGET_PER_PASS)
}

/// One sync pass over `adapters`:
/// - sessions whose `(mtime, size)` fingerprint is unchanged and fully indexed are skipped;
/// - new or changed sessions are indexed, newest first, with full text extracted until
///   `deep_index_budget` is spent (always at least one); the rest get title and preview only
///   and are reported in `pending_deep_index`;
/// - sessions a tool no longer reports are removed. A tool whose scan failed is left alone.
pub fn sync_adapters(
    db_arc: &Arc<Mutex<IndexDb>>,
    adapters: &[Box<dyn SessionAdapter>],
    deep_index_budget: Duration,
) -> SyncSummary {
    let _serial = SYNC_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let start = Instant::now();
    let indexed: HashMap<String, IndexedState> = match db_arc.lock() {
        Ok(db) => db.load_index_states().unwrap_or_default(),
        Err(_) => HashMap::new(),
    };

    struct Candidate<'a> {
        adapter: &'a dyn SessionAdapter,
        session: Session,
        inline_fts_body: Option<String>,
        /// Source unchanged since it was indexed; only its full text is still missing.
        unchanged: bool,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut scanned: Vec<(SourceTool, HashSet<String>)> = Vec::new();
    let mut skipped_unchanged = 0usize;
    let mut warnings = Vec::new();

    for adapter in adapters {
        match adapter.discover_with_bodies() {
            Ok(items) => {
                let mut ids = HashSet::with_capacity(items.len());
                for item in items {
                    let session = item.session;
                    ids.insert(session.id.clone());

                    let prior = indexed.get(&session.id);
                    let unchanged = prior.is_some_and(|p| {
                        p.mtime_ms == session.source_mtime_ms
                            && p.size_bytes == session.source_size_bytes
                            && (p.mtime_ms != 0 || p.size_bytes != 0)
                    });
                    if unchanged && prior.is_some_and(|p| p.fts_complete) {
                        skipped_unchanged += 1;
                        continue;
                    }
                    candidates.push(Candidate {
                        adapter: adapter.as_ref(),
                        session,
                        inline_fts_body: item.inline_fts_body,
                        unchanged,
                    });
                }
                scanned.push((adapter.tool(), ids));
            }
            Err(err) => {
                warnings.push(format!("{} scan error: {err}", adapter.tool().display_name()));
            }
        }
    }

    // Newest first: the budget goes to the sessions most likely to be searched or handed off.
    candidates.sort_by_key(|c| std::cmp::Reverse(c.session.updated_at));

    let mut entries: Vec<IndexEntry> = Vec::new();
    let mut backfilled_sessions = 0usize;
    let mut pending_deep_index = 0usize;
    let mut deep_indexed = 0usize;
    let deep_started = Instant::now();
    for c in candidates {
        let (fts_body, fts_complete) = match c.inline_fts_body {
            Some(inline) => (inline, true),
            None if deep_indexed == 0 || deep_started.elapsed() < deep_index_budget => {
                deep_indexed += 1;
                let body = c
                    .adapter
                    .extract_fts_body(&c.session, DEFAULT_FTS_BODY_BUDGET_BYTES)
                    .unwrap_or_else(|_| c.session.preview.clone());
                (body, true)
            }
            None => {
                pending_deep_index += 1;
                if c.unchanged {
                    // Already indexed by title and preview; nothing new to write yet.
                    continue;
                }
                (format!("{}\n{}", c.session.title, c.session.preview), false)
            }
        };
        if c.unchanged {
            backfilled_sessions += 1;
        }
        entries.push(IndexEntry {
            session: c.session,
            fts_body,
            fts_complete,
        });
    }

    let indexed_sessions = entries.len();
    let mut removed_sessions = 0usize;
    let (claude_code_count, codex_count, antigravity_count) = match db_arc.lock() {
        Ok(mut db) => {
            if let Err(err) = db.upsert_sessions_batch(&entries) {
                warnings.push(format!("batch upsert failed: {err}"));
            }
            for (tool, ids) in &scanned {
                match db.prune_missing_sessions(*tool, ids) {
                    Ok(n) => removed_sessions += n,
                    Err(err) => warnings.push(format!(
                        "{} prune failed: {err}",
                        tool.display_name()
                    )),
                }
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
        removed_sessions,
        backfilled_sessions,
        pending_deep_index,
        claude_code_count,
        codex_count,
        antigravity_count,
        duration_ms: start.elapsed().as_millis() as u64,
        warnings,
    }
}

fn is_zst(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zst"))
}

/// Open either a plain text `.jsonl` file or a `.zst` compressed JSONL file as a streaming `BufRead`.
pub fn open_maybe_zst(path: &Path) -> Result<Box<dyn BufRead>, AdapterError> {
    let file = File::open(path)?;
    if is_zst(path) {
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

/// Collects the opening events of a transcript eagerly, then buffers later lines so only the
/// ones that end up in the window are JSON-parsed.
struct WindowCollector {
    head_cap: usize,
    tail_cap: usize,
    head: Vec<Event>,
    ring: VecDeque<TailEntry>,
    ring_bytes: usize,
    /// Lines between the head and the buffered tail were skipped or evicted.
    gap: bool,
}

impl WindowCollector {
    fn new(max_events: usize) -> Self {
        let head_cap = head_quota(max_events);
        Self {
            head_cap,
            tail_cap: max_events.saturating_sub(head_cap),
            head: Vec::new(),
            ring: VecDeque::new(),
            ring_bytes: 0,
            gap: false,
        }
    }

    fn head_full(&self) -> bool {
        self.head.len() >= self.head_cap
    }

    fn push_raw(&mut self, raw: &[u8], parse_line: &mut impl FnMut(&str, &mut Vec<Event>)) {
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if !self.head_full() {
            parse_line(line, &mut self.head);
            return;
        }
        let entry = if line.len() > TAIL_RING_EAGER_PARSE_BYTES {
            let mut events = Vec::new();
            parse_line(line, &mut events);
            if events.is_empty() {
                return;
            }
            TailEntry::Parsed(events)
        } else {
            TailEntry::Raw(line.to_string())
        };
        self.ring_bytes += entry.cost();
        self.ring.push_back(entry);
        while self.ring.len() > 1
            && (self.ring_bytes > TAIL_RING_MAX_BYTES || self.ring.len() > TAIL_RING_MAX_LINES)
        {
            if let Some(old) = self.ring.pop_front() {
                self.ring_bytes -= old.cost();
                self.gap = true;
            }
        }
    }

    fn finish(self, parse_line: &mut impl FnMut(&str, &mut Vec<Event>)) -> Vec<Event> {
        // Parse buffered lines newest-first and stop once the tail is full.
        let mut tail_chunks: Vec<Vec<Event>> = Vec::new();
        let mut tail_len = 0usize;
        let mut lines_unparsed = 0usize;
        let mut ring_iter = self.ring.into_iter().rev();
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
            if tail_len >= self.tail_cap {
                lines_unparsed = ring_iter.len();
                break;
            }
        }
        let mut tail: Vec<Event> = tail_chunks.into_iter().rev().flatten().collect();
        let overflow = tail.len().saturating_sub(self.tail_cap);
        tail.drain(..overflow);

        let gap = self.gap || lines_unparsed > 0 || overflow > 0;
        let mut out = self.head;
        if gap && !tail.is_empty() {
            out.push(omitted_marker(0, None));
        }
        out.append(&mut tail);
        for (idx, ev) in out.iter_mut().enumerate() {
            ev.seq = idx as u32 + 1;
        }
        out
    }
}

/// Read one line (including its newline) into `raw`; `None` at end of input or on error.
fn read_raw_line(reader: &mut impl BufRead, raw: &mut Vec<u8>) -> Option<usize> {
    raw.clear();
    match reader.read_until(b'\n', raw) {
        Ok(0) | Err(_) => None,
        Ok(n) => Some(n),
    }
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
    let mut collector = WindowCollector::new(max_events);
    let mut raw = Vec::new();
    while read_raw_line(&mut reader, &mut raw).is_some() {
        collector.push_raw(&raw, &mut parse_line);
    }
    collector.finish(&mut parse_line)
}

/// Like [`collect_windowed_events`], but for an uncompressed file it reads only the opening
/// events and the last `tail_bytes`, skipping what lies between. The window may come back
/// with fewer recent events than `max_events` allows when the tail holds few of them, which
/// is fine for full-text extraction but not for showing or handing off a session.
/// Compressed files cannot be seeked and are streamed in full.
pub fn collect_events_near_ends(
    path: &Path,
    max_events: usize,
    tail_bytes: u64,
    mut parse_line: impl FnMut(&str, &mut Vec<Event>),
) -> Result<Vec<Event>, AdapterError> {
    if is_zst(path) {
        return Ok(collect_windowed_events(open_maybe_zst(path)?, max_events, parse_line));
    }
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut collector = WindowCollector::new(max_events);
    let mut raw = Vec::new();
    let mut consumed = 0u64;
    let mut in_head = true;
    while let Some(n) = read_raw_line(&mut reader, &mut raw) {
        collector.push_raw(&raw, &mut parse_line);
        if !in_head {
            continue;
        }
        consumed += n as u64;
        if collector.head_full() {
            in_head = false;
            if len.saturating_sub(consumed) > tail_bytes {
                reader.seek(SeekFrom::Start(len - tail_bytes))?;
                // Landed mid-line: drop the partial one.
                let _ = read_raw_line(&mut reader, &mut raw);
                collector.gap = true;
            }
        }
    }
    Ok(collector.finish(&mut parse_line))
}

/// Text an event contributes to the full-text index. For a tool call that is the tool name and
/// its arguments (the command run, the file edited), not the "Call tool X" label.
///
/// Tool calls and their output get a smaller share than what the user and the assistant wrote,
/// so a run of long command output cannot push the conversation out of the byte budget.
fn fts_text(ev: &Event) -> String {
    const PER_MESSAGE: usize = 2048;
    const PER_TOOL_EVENT: usize = 600;
    match (&ev.tool_kind, &ev.tool_name, &ev.tool_input) {
        (Some(_), Some(name), Some(input)) => {
            truncate_utf8(&format!("{name} {input}"), PER_TOOL_EVENT)
        }
        _ if ev.role == EventRole::Tool => truncate_utf8(&ev.content, PER_TOOL_EVENT),
        _ => truncate_utf8(&ev.content, PER_MESSAGE),
    }
}

/// Build FTS text from both ends of a session so late errors and conclusions are searchable,
/// not just whatever fit in the byte budget from the start.
pub fn fts_body_from_events(events: &[Event], max_bytes: usize) -> String {
    let head_budget = max_bytes / 4;
    let mut head = String::new();
    let mut next = 0usize;
    while next < events.len() && head.len() < head_budget {
        let text = fts_text(&events[next]);
        if !text.is_empty() {
            head.push_str(&text);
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
        let text = fts_text(ev);
        if !text.is_empty() {
            used += text.len() + 1;
            tail_parts.push(text);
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
    fn test_events_near_ends_seeks_to_the_tail_of_plain_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.jsonl");
        let mut src = String::new();
        for i in 0..50_000 {
            src.push_str(&format!("m{i}\n"));
        }
        std::fs::write(&path, &src).unwrap();
        let parse = |line: &str, out: &mut Vec<Event>| out.push(text_event(line));

        // Tail smaller than the file: head, a marker, then whole lines up to the last one.
        let ev = collect_events_near_ends(&path, 160, 600, parse).unwrap();
        assert_eq!(ev[0].content, "m0");
        assert_eq!(ev[19].content, "m19");
        assert_eq!(ev[20].role, EventRole::System);
        assert_eq!(ev.last().unwrap().content, "m49999");
        let tail: Vec<u32> = ev[21..].iter().map(|e| e.content[1..].parse().unwrap()).collect();
        assert!(tail.len() > 50 && tail.len() <= 140);
        assert!(tail.windows(2).all(|w| w[1] == w[0] + 1));

        // Tail covering the whole file gives exactly what streaming gives.
        let seeked = collect_events_near_ends(&path, 160, u64::MAX, parse).unwrap();
        let streamed = collect_windowed_events(Box::new(Cursor::new(src)), 160, parse);
        let contents = |v: &[Event]| v.iter().map(|e| e.content.clone()).collect::<Vec<_>>();
        assert_eq!(contents(&seeked), contents(&streamed));
        assert_eq!(seeked.len(), 161);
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

    fn fake_session(n: u32) -> Session {
        let native_id = format!("s{n}");
        Session {
            id: Session::make_id(SourceTool::Codex, &native_id),
            native_id,
            source_tool: SourceTool::Codex,
            workspace_path: Some("/repo/app".to_string()),
            git_branch: None,
            title: format!("Session {n}"),
            preview: "preview".to_string(),
            model: None,
            created_at: i64::from(n),
            updated_at: i64::from(n),
            token_estimate: 0,
            message_count: 1,
            parent_session_id: None,
            is_archived: false,
            source_path: format!("/tmp/fake-{n}.jsonl"),
            source_mtime_ms: 1_000 + i64::from(n),
            source_size_bytes: 10,
        }
    }

    /// Adapter over an in-memory session list that the test can change or make fail.
    #[derive(Clone, Default)]
    struct FakeAdapter {
        sessions: Arc<Mutex<Vec<Session>>>,
        fail: Arc<std::sync::atomic::AtomicBool>,
    }

    impl FakeAdapter {
        fn set(&self, ns: &[u32]) {
            *self.sessions.lock().unwrap() = ns.iter().map(|n| fake_session(*n)).collect();
        }
        fn boxed(&self) -> Vec<Box<dyn SessionAdapter>> {
            vec![Box::new(self.clone())]
        }
    }

    impl SessionAdapter for FakeAdapter {
        fn tool(&self) -> SourceTool {
            SourceTool::Codex
        }
        fn discover_sessions(&self) -> Result<Vec<Session>, AdapterError> {
            if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(AdapterError::Other("disk unavailable".to_string()));
            }
            Ok(self.sessions.lock().unwrap().clone())
        }
        fn load_detail(&self, session: &Session, _: usize) -> Result<SessionDetail, AdapterError> {
            Ok(SessionDetail {
                session: session.clone(),
                events: Vec::new(),
                artifacts: Vec::new(),
            })
        }
        fn extract_fts_body(&self, session: &Session, _: usize) -> Result<String, AdapterError> {
            Ok(format!("fulltext needle{}", session.native_id))
        }
    }

    fn hits(db: &Arc<Mutex<IndexDb>>, query: &str) -> usize {
        db.lock().unwrap().search_sessions(query, None, 50).unwrap().len()
    }

    #[test]
    fn test_sync_removes_sessions_gone_from_source_but_not_on_scan_error() {
        let db = Arc::new(Mutex::new(IndexDb::open_in_memory().unwrap()));
        let fake = FakeAdapter::default();
        let budget = Duration::from_secs(60);
        fake.set(&[1, 2, 3]);

        let first = sync_adapters(&db, &fake.boxed(), budget);
        assert_eq!((first.total_sessions, first.indexed_sessions, first.removed_sessions), (3, 3, 0));
        assert!(first.has_visible_changes());

        let again = sync_adapters(&db, &fake.boxed(), budget);
        assert_eq!((again.skipped_unchanged, again.indexed_sessions), (3, 0));
        assert!(!again.has_visible_changes());

        // A session deleted at the source disappears from the index and from search.
        fake.set(&[1, 3]);
        let pruned = sync_adapters(&db, &fake.boxed(), budget);
        assert_eq!((pruned.total_sessions, pruned.removed_sessions), (2, 1));
        assert!(pruned.has_visible_changes());
        assert!(db.lock().unwrap().get_session("codex:s2").unwrap().is_none());
        assert_eq!(hits(&db, "needles2"), 0);
        assert_eq!(hits(&db, "needles3"), 1);

        // A failed scan says nothing about what exists: keep what is indexed.
        fake.fail.store(true, std::sync::atomic::Ordering::SeqCst);
        let failed = sync_adapters(&db, &fake.boxed(), budget);
        assert_eq!((failed.total_sessions, failed.removed_sessions), (2, 0));
        assert_eq!(failed.warnings.len(), 1);

        fake.fail.store(false, std::sync::atomic::Ordering::SeqCst);
        fake.set(&[]);
        let emptied = sync_adapters(&db, &fake.boxed(), budget);
        assert_eq!((emptied.total_sessions, emptied.removed_sessions), (0, 2));
    }

    #[test]
    fn test_sync_time_budget_defers_full_text_then_backfills() {
        let db = Arc::new(Mutex::new(IndexDb::open_in_memory().unwrap()));
        let fake = FakeAdapter::default();
        fake.set(&[1, 2, 3, 4, 5]);

        // No budget: only the newest session gets its full text in the first pass, but every
        // session is listed and findable by title straight away.
        let first = sync_adapters(&db, &fake.boxed(), Duration::ZERO);
        assert_eq!(first.total_sessions, 5);
        assert_eq!((first.indexed_sessions, first.backfilled_sessions, first.pending_deep_index), (5, 0, 4));
        assert_eq!(hits(&db, "Session"), 5);
        assert_eq!(hits(&db, "fulltext"), 1);
        assert_eq!(hits(&db, "needles5"), 1);
        assert_eq!(hits(&db, "needles1"), 0);

        // Later passes fill in the rest, newest first, without touching finished rows.
        let second = sync_adapters(&db, &fake.boxed(), Duration::ZERO);
        assert_eq!((second.indexed_sessions, second.backfilled_sessions, second.pending_deep_index), (1, 1, 3));
        assert_eq!(second.skipped_unchanged, 1);
        assert!(!second.has_visible_changes());
        assert_eq!(hits(&db, "needles4"), 1);

        let mut pending = second.pending_deep_index;
        let mut passes = 0;
        while pending > 0 {
            let pass = sync_adapters(&db, &fake.boxed(), Duration::ZERO);
            assert!(pass.pending_deep_index < pending);
            pending = pass.pending_deep_index;
            passes += 1;
        }
        assert_eq!(passes, 3);
        assert_eq!(hits(&db, "fulltext"), 5);
        assert_eq!(hits(&db, "needles1"), 1);

        let settled = sync_adapters(&db, &fake.boxed(), Duration::ZERO);
        assert_eq!((settled.skipped_unchanged, settled.indexed_sessions, settled.pending_deep_index), (5, 0, 0));

        // With budget to spare everything is indexed in one pass.
        let roomy = Arc::new(Mutex::new(IndexDb::open_in_memory().unwrap()));
        let all = sync_adapters(&roomy, &fake.boxed(), Duration::from_secs(60));
        assert_eq!((all.indexed_sessions, all.pending_deep_index), (5, 0));
        assert_eq!(hits(&roomy, "fulltext"), 5);
    }

    #[test]
    fn test_sync_drops_deleted_claude_code_session_file() {
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("projects").join("-Users-demo-app");
        std::fs::create_dir_all(&proj).unwrap();
        let line = |id: &str, text: &str| {
            format!(
                r#"{{"type":"user","uuid":"u-{id}","parentUuid":null,"sessionId":"{id}","timestamp":"2026-12-01T10:00:00Z","cwd":"/Users/demo/app","message":{{"role":"user","content":"{text}"}}}}"#
            )
        };
        std::fs::write(proj.join("keep.jsonl"), line("keep", "tune the tokenizer") + "\n").unwrap();
        std::fs::write(proj.join("gone.jsonl"), line("gone", "obsolete spike") + "\n").unwrap();

        let db = Arc::new(Mutex::new(IndexDb::open_in_memory().unwrap()));
        let adapters = || -> Vec<Box<dyn SessionAdapter>> {
            vec![Box::new(claude_code::ClaudeCodeAdapter::new(dir.path().to_path_buf()))]
        };
        let first = sync_adapters(&db, &adapters(), Duration::from_secs(60));
        assert_eq!(first.total_sessions, 2);
        assert_eq!(hits(&db, "obsolete"), 1);

        std::fs::remove_file(proj.join("gone.jsonl")).unwrap();
        let second = sync_adapters(&db, &adapters(), Duration::from_secs(60));
        assert_eq!((second.total_sessions, second.removed_sessions), (1, 1));
        assert_eq!(hits(&db, "obsolete"), 0);
        assert_eq!(hits(&db, "tokenizer"), 1);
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
        // A scratch file rather than memory, so timings and the final size are realistic.
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("index.db");
        let db = Arc::new(Mutex::new(IndexDb::open(&db_path).unwrap()));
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
        println!("  first pass left {} session(s) for backfill", summary.pending_deep_index);
        // Backfill passes: what the background thread does after the first sync returns.
        let mut pending = summary.pending_deep_index;
        let (mut passes, mut backfill_ms) = (0u32, 0u64);
        while pending > 0 {
            let pass = sync_all_adapters_lockfree(&db);
            passes += 1;
            backfill_ms += pass.duration_ms;
            pending = pass.pending_deep_index;
        }
        println!("BACKFILL BENCH: passes={passes}, total={backfill_ms}ms");
        // Hit counts for a few queries; set CTXBATON_BENCH_QUERIES="a,b,c" to try others.
        let queries = std::env::var("CTXBATON_BENCH_QUERIES")
            .unwrap_or_else(|_| "报错,合并,分支,索引,修复,登录,error,cargo".to_string());
        let counts: Vec<String> = queries
            .split(',')
            .map(|q| {
                let started = Instant::now();
                let n = db.lock().unwrap().search_sessions(q, None, 1000).map(|h| h.len()).unwrap_or(0);
                format!("{q}={n} ({}ms)", started.elapsed().as_millis())
            })
            .collect();
        println!("SEARCH BENCH: {}", counts.join("  "));
        // A settled index should be nearly instant due to fingerprint skip
        let summary2 = sync_all_adapters_lockfree(&db);
        println!(
            "SECOND SYNC BENCH: skipped={}, indexed={}, duration={}ms",
            summary2.skipped_unchanged, summary2.indexed_sessions, summary2.duration_ms
        );
        // Closing the last connection checkpoints the WAL into the main file.
        drop(db);
        let bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
        println!("INDEX SIZE: {:.1} MB", bytes as f64 / 1_048_576.0);
    }
}
