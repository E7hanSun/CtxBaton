//! SQLite + FTS5 local session index and full-text search.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ucf::{SearchHit, Session, SourceTool};

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub const SCRATCHPAD_WORKSPACE_ID: &str = "__scratchpad__";

/// Version of the index layout and of what adapters put into it. The index is a pure cache of
/// the IDEs' own session stores, so a mismatch drops and rebuilds it instead of migrating.
/// Bump this when the schema changes or when adapters extract different text or metadata.
pub const SCHEMA_VERSION: i64 = 5;

/// Invisible separator put around every CJK character in indexed text and in queries.
/// `unicode61` splits tokens on it, which turns each such character into its own token.
const CJK_SEPARATOR: char = '\u{200B}';

/// Characters of scripts written without spaces between words (Han, Hiragana, Katakana).
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3005..=0x3007          // 々 〆 〇
            | 0x3040..=0x30FF    // Hiragana, Katakana
            | 0x3400..=0x4DBF    // CJK Extension A
            | 0x4E00..=0x9FFF    // CJK Unified Ideographs
            | 0xF900..=0xFAFF    // CJK Compatibility Ideographs
            | 0x20000..=0x2FA1F  // Extensions B and later
    )
}

/// `unicode61` treats an unbroken run of CJK characters as a single token, so a word inside
/// a sentence could never be found. Index and query one token per character instead: a query
/// like `登录` becomes the phrase `登 录`, which matches wherever those characters are adjacent.
fn segment_cjk(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_cjk) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() * 2);
    let mut at_boundary = true;
    for c in text.chars() {
        if c == CJK_SEPARATOR {
            // Keep one separator at most, so segmenting twice changes nothing.
            if !at_boundary {
                out.push(CJK_SEPARATOR);
                at_boundary = true;
            }
        } else if is_cjk(c) {
            if !at_boundary {
                out.push(CJK_SEPARATOR);
            }
            out.push(c);
            out.push(CJK_SEPARATOR);
            at_boundary = true;
        } else {
            out.push(c);
            at_boundary = false;
        }
    }
    Cow::Owned(out)
}

/// Undo `segment_cjk` in a snippet taken from indexed text, and join the per-character
/// highlights of one CJK match back into a single highlight.
fn clean_snippet(raw: String) -> String {
    if !raw.contains(CJK_SEPARATOR) {
        return raw;
    }
    let text: String = raw.chars().filter(|c| *c != CJK_SEPARATOR).collect();
    text.replace(&format!("{SNIPPET_MARK_CLOSE}{SNIPPET_MARK_OPEN}"), "")
}

/// One session row to write, with the text that goes into the full-text index.
#[derive(Debug, Clone)]
pub struct IndexEntry {
    pub session: Session,
    pub fts_body: String,
    /// `false` when `fts_body` is only the title and preview and the session's own text
    /// still has to be extracted by a later sync pass.
    pub fts_complete: bool,
}

/// What the index currently holds for a session, used to skip unchanged ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexedState {
    pub mtime_ms: i64,
    pub size_bytes: u64,
    pub fts_complete: bool,
}

/// Private-use sentinels wrapping matched terms in search snippets. The frontend splits on
/// them and renders highlights as elements, so indexed session text is never parsed as HTML.
pub const SNIPPET_MARK_OPEN: char = '\u{E000}';
pub const SNIPPET_MARK_CLOSE: char = '\u{E001}';

/// Classify a raw workspace/cwd path into either a canonical project path or the
/// shared `__scratchpad__` bucket for ephemeral Codex/temp/root directories.
pub fn classify_workspace_group(raw_path: &str) -> String {
    let trimmed = raw_path.trim().trim_end_matches(['/', '\\']);
    let norm = trimmed.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();

    let is_win_drive_root = norm.len() == 2
        && norm.as_bytes()[0].is_ascii_alphabetic()
        && norm.as_bytes()[1] == b':';

    if norm.is_empty()
        || norm == "/"
        || is_win_drive_root
        || lower == "/tmp"
        || lower.starts_with("/tmp/")
        || lower == "/private/tmp"
        || lower.starts_with("/private/tmp/")
        || lower.contains("/appdata/local/temp/")
        || lower.ends_with("/appdata/local/temp")
        || lower.contains("/documents/codex/")
        || lower.ends_with("/documents/codex")
        || lower.contains("/.codex/worktrees/")
        || lower.contains("/.claude/scratch/")
        || lower.ends_with("/.claude/scratch")
        || lower.contains("/.gemini/antigravity/brain/")
        || lower.contains("/.gemini/antigravity/scratch")
    {
        return SCRATCHPAD_WORKSPACE_ID.to_string();
    }

    // Group anonymous hash/UUID folders (e.g. `.../d940296d6f8e9e3a...`) into scratchpad
    if let Some(last) = norm.rsplit('/').next()
        && is_hex_or_uuid_slug(last)
    {
        return SCRATCHPAD_WORKSPACE_ID.to_string();
    }

    trimmed.to_string()
}

fn is_hex_or_uuid_slug(segment: &str) -> bool {
    let stripped = segment.replace('-', "");
    stripped.len() >= 16 && stripped.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSummary {
    pub workspace_path: String,
    pub session_count: u32,
    pub latest_updated_at: i64,
    pub tools: Vec<SourceTool>,
}

pub struct IndexDb {
    conn: Connection,
}

impl IndexDb {
    pub fn default_path() -> PathBuf {
        let base = dirs::data_local_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("CtxBaton").join("index.db")
    }

    pub fn open(path: &Path) -> Result<Self, DbError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), DbError> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            "#,
        )?;

        let ver: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        if ver != SCHEMA_VERSION {
            self.conn.execute_batch(
                r#"
                DROP TABLE IF EXISTS sessions;
                DROP TABLE IF EXISTS sessions_fts;
                "#,
            )?;
        }

        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                native_id TEXT NOT NULL,
                source_tool TEXT NOT NULL,
                workspace_path TEXT,
                git_branch TEXT,
                title TEXT NOT NULL,
                preview TEXT NOT NULL DEFAULT '',
                model TEXT,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                token_estimate INTEGER NOT NULL DEFAULT 0,
                message_count INTEGER NOT NULL DEFAULT 0,
                parent_session_id TEXT,
                is_archived INTEGER NOT NULL DEFAULT 0,
                source_path TEXT NOT NULL,
                source_mtime_ms INTEGER NOT NULL DEFAULT 0,
                source_size_bytes INTEGER NOT NULL DEFAULT 0,
                fts_complete INTEGER NOT NULL DEFAULT 1
            );

            CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_sessions_tool ON sessions(source_tool);
            CREATE INDEX IF NOT EXISTS idx_sessions_workspace ON sessions(workspace_path);

            CREATE VIRTUAL TABLE IF NOT EXISTS sessions_fts USING fts5(
                session_id UNINDEXED,
                title,
                workspace_path,
                preview,
                body,
                tokenize = 'unicode61 remove_diacritics 2'
            );
            "#,
        )?;
        self.conn
            .execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;

        Ok(())
    }

    pub fn upsert_sessions_batch(&mut self, items: &[IndexEntry]) -> Result<(), DbError> {
        if items.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut upsert_stmt = tx.prepare(
                r#"
                INSERT INTO sessions (
                    id, native_id, source_tool, workspace_path, git_branch,
                    title, preview, model, created_at, updated_at,
                    token_estimate, message_count, parent_session_id, is_archived,
                    source_path, source_mtime_ms, source_size_bytes, fts_complete
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, ?9, ?10,
                    ?11, ?12, ?13, ?14,
                    ?15, ?16, ?17, ?18
                )
                ON CONFLICT(id) DO UPDATE SET
                    native_id = excluded.native_id,
                    source_tool = excluded.source_tool,
                    workspace_path = excluded.workspace_path,
                    git_branch = excluded.git_branch,
                    title = excluded.title,
                    preview = excluded.preview,
                    model = excluded.model,
                    created_at = excluded.created_at,
                    updated_at = excluded.updated_at,
                    token_estimate = excluded.token_estimate,
                    message_count = excluded.message_count,
                    parent_session_id = excluded.parent_session_id,
                    is_archived = excluded.is_archived,
                    source_path = excluded.source_path,
                    source_mtime_ms = excluded.source_mtime_ms,
                    source_size_bytes = excluded.source_size_bytes,
                    fts_complete = excluded.fts_complete
                "#,
            )?;
            let mut del_fts =
                tx.prepare("DELETE FROM sessions_fts WHERE session_id = ?1")?;
            let mut ins_fts = tx.prepare(
                "INSERT INTO sessions_fts (session_id, title, workspace_path, preview, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;

            for IndexEntry {
                session,
                fts_body,
                fts_complete,
            } in items
            {
                upsert_stmt.execute(params![
                    session.id,
                    session.native_id,
                    session.source_tool.as_str(),
                    session.workspace_path,
                    session.git_branch,
                    session.title,
                    session.preview,
                    session.model,
                    session.created_at,
                    session.updated_at,
                    session.token_estimate as i64,
                    session.message_count as i64,
                    session.parent_session_id,
                    if session.is_archived { 1 } else { 0 },
                    session.source_path,
                    session.source_mtime_ms,
                    session.source_size_bytes as i64,
                    fts_complete,
                ])?;
                del_fts.execute(params![session.id])?;
                ins_fts.execute(params![
                    session.id,
                    segment_cjk(&session.title),
                    segment_cjk(session.workspace_path.as_deref().unwrap_or("")),
                    segment_cjk(&session.preview),
                    segment_cjk(fts_body),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_index_states(&self) -> Result<HashMap<String, IndexedState>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source_mtime_ms, source_size_bytes, fts_complete FROM sessions",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                IndexedState {
                    mtime_ms: r.get(1)?,
                    size_bytes: r.get::<_, i64>(2)? as u64,
                    fts_complete: r.get(3)?,
                },
            ))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (id, state) = r?;
            map.insert(id, state);
        }
        Ok(map)
    }

    /// Remove one tool's indexed sessions that its latest scan no longer found
    /// (deleted, cleaned up by the IDE, or aged out of the history fallback).
    pub fn prune_missing_sessions(
        &mut self,
        tool: SourceTool,
        keep_ids: &HashSet<String>,
    ) -> Result<usize, DbError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM sessions WHERE source_tool = ?1")?;
        let to_remove: Vec<String> = stmt
            .query_map(params![tool.as_str()], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .filter(|id| !keep_ids.contains(id))
            .collect();
        drop(stmt);
        if to_remove.is_empty() {
            return Ok(0);
        }

        let tx = self.conn.transaction()?;
        {
            let mut del_s = tx.prepare("DELETE FROM sessions WHERE id = ?1")?;
            let mut del_f = tx.prepare("DELETE FROM sessions_fts WHERE session_id = ?1")?;
            for id in &to_remove {
                del_s.execute(params![id])?;
                del_f.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(to_remove.len())
    }

    pub fn get_fingerprint(&self, session_id: &str) -> Result<Option<(i64, u64)>, DbError> {
        let row = self
            .conn
            .query_row(
                "SELECT source_mtime_ms, source_size_bytes FROM sessions WHERE id = ?1",
                params![session_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_session(&mut self, session: &Session, fts_body: &str) -> Result<(), DbError> {
        self.upsert_sessions_batch(&[IndexEntry {
            session: session.clone(),
            fts_body: fts_body.to_string(),
            fts_complete: true,
        }])
    }

    pub fn get_session(&self, session_id: &str) -> Result<Option<Session>, DbError> {
        let row = self
            .conn
            .query_row(
                r#"
                SELECT id, native_id, source_tool, workspace_path, git_branch,
                       title, preview, model, created_at, updated_at,
                       token_estimate, message_count, parent_session_id, is_archived,
                       source_path, source_mtime_ms, source_size_bytes
                FROM sessions WHERE id = ?1
                "#,
                params![session_id],
                row_to_session,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_sessions(
        &self,
        tool_filter: Option<SourceTool>,
        workspace_filter: Option<&str>,
        include_archived: bool,
        include_subagents: bool,
        limit: usize,
    ) -> Result<Vec<Session>, DbError> {
        let mut sql = String::from(
            r#"
            SELECT id, native_id, source_tool, workspace_path, git_branch,
                   title, preview, model, created_at, updated_at,
                   token_estimate, message_count, parent_session_id, is_archived,
                   source_path, source_mtime_ms, source_size_bytes
            FROM sessions
            WHERE 1=1
            "#,
        );
        let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(tool) = tool_filter {
            sql.push_str(" AND source_tool = ?");
            bind_values.push(tool.as_str().to_string().into());
        }
        let post_filter_ws = workspace_filter.filter(|ws| !ws.is_empty());
        if let Some(ws) = post_filter_ws
            && ws != SCRATCHPAD_WORKSPACE_ID
        {
            sql.push_str(" AND (workspace_path = ? OR workspace_path = ?)");
            bind_values.push(ws.to_string().into());
            bind_values.push(format!("{ws}/").into());
        }
        if !include_archived {
            sql.push_str(" AND is_archived = 0");
        }
        if !include_subagents {
            sql.push_str(" AND (parent_session_id IS NULL OR parent_session_id = '')");
        }

        sql.push_str(" ORDER BY updated_at DESC");
        if post_filter_ws != Some(SCRATCHPAD_WORKSPACE_ID) {
            sql.push_str(" LIMIT ?");
            bind_values.push((limit as i64).into());
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), row_to_session)?;
        let mut out = Vec::new();
        for r in rows {
            let s = r?;
            if post_filter_ws == Some(SCRATCHPAD_WORKSPACE_ID) {
                let is_scratch = s
                    .workspace_path
                    .as_deref()
                    .map(|p| classify_workspace_group(p) == SCRATCHPAD_WORKSPACE_ID)
                    .unwrap_or(false);
                if !is_scratch {
                    continue;
                }
                out.push(s);
                if out.len() >= limit {
                    break;
                }
            } else {
                out.push(s);
            }
        }
        Ok(out)
    }

    pub fn list_workspaces(&self) -> Result<Vec<WorkspaceSummary>, DbError> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT workspace_path, updated_at, source_tool
            FROM sessions
            WHERE workspace_path IS NOT NULL AND workspace_path != ''
              AND (parent_session_id IS NULL OR parent_session_id = '')
            "#,
        )?;

        let mut grouped: HashMap<String, WorkspaceSummary> = HashMap::new();

        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;

        for r in rows {
            let (raw_ws, updated_at, tool_str) = r?;
            let group_key = classify_workspace_group(&raw_ws);
            let tool = SourceTool::parse(&tool_str);

            let entry = grouped
                .entry(group_key.clone())
                .or_insert_with(|| WorkspaceSummary {
                    workspace_path: group_key,
                    session_count: 0,
                    latest_updated_at: updated_at,
                    tools: Vec::new(),
                });
            entry.session_count += 1;
            if updated_at > entry.latest_updated_at {
                entry.latest_updated_at = updated_at;
            }
            if let Some(t) = tool
                && !entry.tools.contains(&t)
            {
                entry.tools.push(t);
            }
        }

        let mut out: Vec<WorkspaceSummary> = grouped.into_values().collect();
        // Sort real projects by recency descending; place Scratchpad neatly at the bottom
        out.sort_by(|a, b| {
            let a_scratch = a.workspace_path == SCRATCHPAD_WORKSPACE_ID;
            let b_scratch = b.workspace_path == SCRATCHPAD_WORKSPACE_ID;
            a_scratch
                .cmp(&b_scratch)
                .then_with(|| b.latest_updated_at.cmp(&a.latest_updated_at))
        });
        Ok(out)
    }

    pub fn search_sessions(
        &self,
        raw_query: &str,
        tool_filter: Option<SourceTool>,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        let fts_query = build_safe_fts_query(raw_query);
        if fts_query.is_empty() {
            return Ok(Vec::new());
        }

        // CJK text is one token per character, so the same amount of context takes more tokens.
        let snippet_tokens = if raw_query.chars().any(is_cjk) { 48 } else { 24 };
        let mut sql = format!(
            r#"
            SELECT s.id, s.native_id, s.source_tool, s.workspace_path, s.git_branch,
                   s.title, s.preview, s.model, s.created_at, s.updated_at,
                   s.token_estimate, s.message_count, s.parent_session_id, s.is_archived,
                   s.source_path, s.source_mtime_ms, s.source_size_bytes,
                   snippet(sessions_fts, 4, '{SNIPPET_MARK_OPEN}', '{SNIPPET_MARK_CLOSE}', '…', {snippet_tokens}) AS snip,
                   bm25(sessions_fts, 0.0, 5.0, 2.0, 2.0, 1.0) AS rank
            FROM sessions_fts
            JOIN sessions s ON s.id = sessions_fts.session_id
            WHERE sessions_fts MATCH ?1
            "#,
        );

        let mut bind_values: Vec<rusqlite::types::Value> = vec![fts_query.into()];
        if let Some(tool) = tool_filter {
            sql.push_str(" AND s.source_tool = ?2");
            bind_values.push(tool.as_str().to_string().into());
            sql.push_str(" ORDER BY rank ASC, s.updated_at DESC LIMIT ?3");
        } else {
            sql.push_str(" ORDER BY rank ASC, s.updated_at DESC LIMIT ?2");
        }
        bind_values.push((limit as i64).into());

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), |r| {
            let session = row_to_session(r)?;
            let snippet = clean_snippet(r.get::<_, Option<String>>(17)?.unwrap_or_default());
            let rank: f64 = r.get(18)?;
            Ok(SearchHit {
                session,
                snippet,
                rank,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn count_by_tool(&self) -> Result<(usize, usize, usize), DbError> {
        let mut stmt = self
            .conn
            .prepare("SELECT source_tool, COUNT(*) FROM sessions GROUP BY source_tool")?;
        let mut cc = 0;
        let mut codex = 0;
        let mut agy = 0;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for r in rows {
            let (tool, cnt) = r?;
            match tool.as_str() {
                "claude_code" => cc = cnt as usize,
                "codex" => codex = cnt as usize,
                "antigravity" => agy = cnt as usize,
                _ => {}
            }
        }
        Ok((cc, codex, agy))
    }
}

fn row_to_session(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    let tool_str: String = r.get(2)?;
    let source_tool = SourceTool::parse(&tool_str).unwrap_or(SourceTool::ClaudeCode);
    Ok(Session {
        id: r.get(0)?,
        native_id: r.get(1)?,
        source_tool,
        workspace_path: r.get(3)?,
        git_branch: r.get(4)?,
        title: r.get(5)?,
        preview: r.get(6)?,
        model: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        token_estimate: r.get::<_, i64>(10)? as u64,
        message_count: r.get::<_, i64>(11)? as u32,
        parent_session_id: r.get(12)?,
        is_archived: r.get::<_, i64>(13)? != 0,
        source_path: r.get(14)?,
        source_mtime_ms: r.get(15)?,
        source_size_bytes: r.get::<_, i64>(16)? as u64,
    })
}

/// Convert arbitrary user query into safe FTS5 prefix tokens so punctuation like
/// `foo-bar`, `src/main.rs`, or `E0308:` never triggers SQLite FTS5 syntax errors.
/// Each whitespace-separated term becomes one phrase; CJK characters in it are segmented
/// the same way as the indexed text.
fn build_safe_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .filter_map(|tok| {
            let cleaned = tok.replace('"', "");
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{}\"*", segment_cjk(&cleaned)))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session(id: &str, tool: SourceTool, title: &str, ws: &str) -> Session {
        Session {
            id: Session::make_id(tool, id),
            native_id: id.to_string(),
            source_tool: tool,
            workspace_path: Some(ws.to_string()),
            git_branch: Some("main".to_string()),
            title: title.to_string(),
            preview: "preview text".to_string(),
            model: Some("test-model".to_string()),
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_001_000,
            token_estimate: 1200,
            message_count: 6,
            parent_session_id: None,
            is_archived: false,
            source_path: "/tmp/sample.jsonl".to_string(),
            source_mtime_ms: 1_700_000_001_000,
            source_size_bytes: 2048,
        }
    }

    #[test]
    fn test_upsert_and_fts_search() {
        let mut db = IndexDb::open_in_memory().unwrap();
        let s1 = sample_session("a1", SourceTool::Codex, "Fix OAuth refresh token", "/repo/app");
        let s2 = sample_session(
            "b2",
            SourceTool::Antigravity,
            "Design CtxBaton UCF",
            "/repo/ctxbaton",
        );

        db.upsert_session(&s1, "encountered 401 unauthorized in oauth_refresh.rs")
            .unwrap();
        db.upsert_session(&s2, "universal context format with sqlite fts5 search")
            .unwrap();

        let hits = db.search_sessions("oauth_refresh.rs", None, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session.native_id, "a1");
        assert!(hits[0].snippet.contains(SNIPPET_MARK_OPEN));
        assert!(hits[0].snippet.contains(SNIPPET_MARK_CLOSE));
        assert!(!hits[0].snippet.contains("<mark>"));

        let workspaces = db.list_workspaces().unwrap();
        assert_eq!(workspaces.len(), 2);

        let fp = db.get_fingerprint(&s1.id).unwrap();
        assert_eq!(fp, Some((1_700_000_001_000, 2048)));
    }

    #[test]
    fn test_scratchpad_workspace_grouping() {
        let mut db = IndexDb::open_in_memory().unwrap();
        let s_real = sample_session("r1", SourceTool::Codex, "Real repo", "/Users/demo/code/CtxBaton");
        let s_tmp1 = sample_session(
            "t1",
            SourceTool::Codex,
            "Quick chat 1",
            "/Users/demo/Documents/Codex/2026-08-01/a-s-l-d-k-j",
        );
        let s_tmp2 = sample_session(
            "t2",
            SourceTool::Codex,
            "Quick chat 2",
            "/Users/demo/Documents/Codex/2026-08-19/a-lo",
        );
        let s_hash = sample_session(
            "t3",
            SourceTool::Codex,
            "Hash dir",
            "/Users/demo/d940296d6f8e9e3a12345678",
        );

        assert_eq!(
            classify_workspace_group(r"C:\Users\demo\Documents\Codex\2026-12-23\quick-chat"),
            SCRATCHPAD_WORKSPACE_ID
        );
        assert_eq!(
            classify_workspace_group(r"C:\Users\demo\AppData\Local\Temp\scratch"),
            SCRATCHPAD_WORKSPACE_ID
        );
        assert_eq!(
            classify_workspace_group(r"C:\Users\demo\code\CtxBaton\"),
            r"C:\Users\demo\code\CtxBaton"
        );

        let entry = |session, body: &str| IndexEntry {
            session,
            fts_body: body.to_string(),
            fts_complete: true,
        };
        db.upsert_sessions_batch(&[
            entry(s_real, "real"),
            entry(s_tmp1, "tmp1"),
            entry(s_tmp2, "tmp2"),
            entry(s_hash, "hash"),
        ])
        .unwrap();

        let workspaces = db.list_workspaces().unwrap();
        assert_eq!(workspaces.len(), 2);
        assert_eq!(workspaces[0].workspace_path, "/Users/demo/code/CtxBaton");
        assert_eq!(workspaces[1].workspace_path, SCRATCHPAD_WORKSPACE_ID);
        assert_eq!(workspaces[1].session_count, 3);

        let scratch_sessions = db
            .list_sessions(None, Some(SCRATCHPAD_WORKSPACE_ID), true, false, 50)
            .unwrap();
        assert_eq!(scratch_sessions.len(), 3);
    }

    #[test]
    fn test_index_survives_reopen_and_rebuilds_on_version_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.db");
        let s1 = sample_session("a1", SourceTool::Codex, "Keep me", "/repo/app");

        {
            let mut db = IndexDb::open(&path).unwrap();
            db.upsert_session(&s1, "body").unwrap();
        }
        {
            // Same version: the index is kept, not rebuilt on every launch.
            let db = IndexDb::open(&path).unwrap();
            assert!(db.get_session(&s1.id).unwrap().is_some());
            assert_eq!(db.search_sessions("body", None, 10).unwrap().len(), 1);
            let ver: i64 = db
                .conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
        }

        // An index written by an older build (other version, no `fts_complete` column).
        let old = dir.path().join("old.db");
        {
            let conn = Connection::open(&old).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE sessions (id TEXT PRIMARY KEY, native_id TEXT NOT NULL,
                    source_tool TEXT NOT NULL, title TEXT NOT NULL, source_path TEXT NOT NULL);
                INSERT INTO sessions VALUES ('codex:stale', 'stale', 'codex', 'Stale', '/tmp/x');
                CREATE VIRTUAL TABLE sessions_fts USING fts5(session_id UNINDEXED, title);
                PRAGMA user_version = 2;
                "#,
            )
            .unwrap();
        }
        let mut db = IndexDb::open(&old).unwrap();
        assert!(db.get_session("codex:stale").unwrap().is_none());
        db.upsert_session(&s1, "body").unwrap();
        assert_eq!(db.search_sessions("body", None, 10).unwrap().len(), 1);
    }

    #[test]
    fn test_prune_missing_sessions_is_scoped_to_one_tool() {
        let mut db = IndexDb::open_in_memory().unwrap();
        let keep = sample_session("keep", SourceTool::Codex, "Keep", "/repo/app");
        let gone = sample_session("gone", SourceTool::Codex, "Gone", "/repo/app");
        let other = sample_session("other", SourceTool::ClaudeCode, "Other tool", "/repo/app");
        for s in [&keep, &gone, &other] {
            db.upsert_session(s, "needle").unwrap();
        }

        let keep_ids: HashSet<String> = [keep.id.clone()].into_iter().collect();
        assert_eq!(db.prune_missing_sessions(SourceTool::Codex, &keep_ids).unwrap(), 1);
        assert!(db.get_session(&keep.id).unwrap().is_some());
        assert!(db.get_session(&gone.id).unwrap().is_none());
        assert!(db.get_session(&other.id).unwrap().is_some());
        // The full-text rows go with them.
        let hits = db.search_sessions("needle", None, 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(db.prune_missing_sessions(SourceTool::Codex, &keep_ids).unwrap(), 0);
    }

    #[test]
    fn test_incomplete_flag_roundtrip_and_title_outranks_body() {
        let mut db = IndexDb::open_in_memory().unwrap();
        let in_title = sample_session("t", SourceTool::Codex, "Kubernetes rollout stuck", "/repo/a");
        let in_body = sample_session("b", SourceTool::Codex, "Misc chat", "/repo/b");
        db.upsert_sessions_batch(&[
            IndexEntry {
                session: in_body.clone(),
                fts_body: "we briefly mentioned kubernetes once".to_string(),
                fts_complete: false,
            },
            IndexEntry {
                session: in_title.clone(),
                fts_body: "unrelated text".to_string(),
                fts_complete: true,
            },
        ])
        .unwrap();

        let states = db.load_index_states().unwrap();
        assert!(!states[&in_body.id].fts_complete);
        assert!(states[&in_title.id].fts_complete);
        assert_eq!(states[&in_title.id].size_bytes, 2048);

        let hits = db.search_sessions("kubernetes", None, 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].session.id, in_title.id);
    }

    #[test]
    fn test_cjk_words_are_found_inside_sentences() {
        let mut db = IndexDb::open_in_memory().unwrap();
        let zh = sample_session("zh", SourceTool::Codex, "修复登录超时", "/repo/应用");
        let en = sample_session("en", SourceTool::Codex, "Fix OAuth refresh", "/repo/app");
        let ja = sample_session("ja", SourceTool::Codex, "Misc", "/repo/misc");
        db.upsert_session(&zh, "排查后发现是登录接口超时，改用指数退避重试bug已解决。")
            .unwrap();
        db.upsert_session(&en, "encountered 401 unauthorized in oauth_refresh.rs")
            .unwrap();
        db.upsert_session(&ja, "まずテストを実行する").unwrap();

        let ids = |q: &str| -> Vec<String> {
            db.search_sessions(q, None, 10)
                .unwrap()
                .into_iter()
                .map(|h| h.session.native_id)
                .collect()
        };

        // Words in the middle of a sentence, two characters or more, in the body.
        for q in ["登录", "超时", "指数退避", "接口超时", "已解决"] {
            assert_eq!(ids(q), ["zh"], "query {q}");
        }
        // Title and workspace path are segmented too.
        assert_eq!(ids("修复"), ["zh"]);
        assert_eq!(ids("应用"), ["zh"]);
        // Several terms must all match; a different character does not.
        assert_eq!(ids("接口 重试"), ["zh"]);
        assert!(ids("登陆").is_empty());
        assert!(ids("接口 部署").is_empty());
        // Characters must be adjacent and in order.
        assert!(ids("超登").is_empty());
        // Latin text next to CJK is its own token, with prefix matching as before.
        assert_eq!(ids("bug"), ["zh"]);
        assert_eq!(ids("重试bug"), ["zh"]);
        assert_eq!(ids("oauth_refresh.rs"), ["en"]);
        assert_eq!(ids("unauth"), ["en"]);
        // Kana.
        assert_eq!(ids("テスト"), ["ja"]);
        assert_eq!(ids("実行"), ["ja"]);

        // What is shown stays as written: no separators, one highlight per matched word.
        let hit = &db.search_sessions("登录接口", None, 10).unwrap()[0];
        assert!(!hit.snippet.contains(CJK_SEPARATOR));
        assert!(hit
            .snippet
            .contains(&format!("{SNIPPET_MARK_OPEN}登录接口{SNIPPET_MARK_CLOSE}")));
        assert!(hit.snippet.contains("改用指数退避重试bug已解决"));
        assert_eq!(hit.session.title, "修复登录超时");
        assert_eq!(hit.session.workspace_path.as_deref(), Some("/repo/应用"));
    }

    #[test]
    fn test_segment_cjk_only_touches_cjk_text() {
        assert!(matches!(segment_cjk("plain ascii_text.rs"), Cow::Borrowed(_)));
        let sep = CJK_SEPARATOR;
        assert_eq!(segment_cjk("登录"), format!("登{sep}录{sep}"));
        assert_eq!(segment_cjk("fix登录bug"), format!("fix{sep}登{sep}录{sep}bug"));
        // Already-separated input does not grow extra separators.
        let once = segment_cjk("修复 登录").into_owned();
        assert_eq!(segment_cjk(&once), once);
        assert_eq!(
            build_safe_fts_query("登录 \"oauth\""),
            format!("\"登{sep}录{sep}\"* \"oauth\"*")
        );
    }
}
