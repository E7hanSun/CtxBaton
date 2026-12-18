//! IDE Session Adapters (Claude Code / OpenAI Codex / Google Antigravity).
//! Every adapter implements `SessionAdapter` and maps strictly to UCF.

pub mod antigravity;
pub mod claude_code;
pub mod codex;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};

use chrono::DateTime;
use thiserror::Error;

use crate::db::IndexDb;
use crate::ucf::{Session, SessionDetail, SourceTool, SyncSummary};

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
