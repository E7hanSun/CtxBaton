//! Real-time file watcher (`notify`) with debounce for live IDE session indexing.
//!
//! Watches Claude Code, OpenAI Codex, and Google Antigravity local directories,
//! debounces bursts of file writes, runs lock-free incremental sync, and emits
//! `ctxbaton://sessions-updated` to the frontend. Also owns the background backfill that
//! completes full-text indexing after a time-budgeted sync pass.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{AppHandle, Emitter};

use crate::adapters::sync_all_adapters_lockfree;
use crate::db::IndexDb;
use crate::ucf::SyncSummary;

const DEBOUNCE_WINDOW: Duration = Duration::from_secs(2);
pub const SESSIONS_UPDATED_EVENT: &str = "ctxbaton://sessions-updated";

static BACKFILL_RUNNING: AtomicBool = AtomicBool::new(false);

/// A sync pass only extracts full text for as many sessions as fit its time budget. When
/// `summary` reports sessions still waiting, keep syncing in the background until every one
/// is fully indexed. At most one backfill runs at a time.
pub fn spawn_backfill_if_pending(app: &AppHandle, db: &Arc<Mutex<IndexDb>>, summary: &SyncSummary) {
    if summary.pending_deep_index == 0 || BACKFILL_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let db = Arc::clone(db);
    let spawned = std::thread::Builder::new()
        .name("ctxbaton-index-backfill".to_string())
        .spawn(move || {
            loop {
                let pass = sync_all_adapters_lockfree(&db);
                if pass.has_visible_changes() {
                    let _ = app.emit(SESSIONS_UPDATED_EVENT, &pass);
                }
                // Every pass completes at least one waiting session; stop if one did not.
                if pass.pending_deep_index == 0 || pass.indexed_sessions == 0 {
                    break;
                }
            }
            BACKFILL_RUNNING.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        BACKFILL_RUNNING.store(false, Ordering::SeqCst);
    }
}

pub fn start_background_watcher(app: AppHandle, db: Arc<Mutex<IndexDb>>) {
    std::thread::Builder::new()
        .name("ctxbaton-file-watcher".to_string())
        .spawn(move || {
            if let Err(err) = run_watcher_loop(app, db) {
                eprintln!("[ctxbaton-watcher] stopped: {err}");
            }
        })
        .ok();
}

fn run_watcher_loop(app: AppHandle, db: Arc<Mutex<IndexDb>>) -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<()>();

    let mut watcher = RecommendedWatcher::new(
        move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res
                && is_relevant_event(&event)
            {
                let _ = tx.send(());
            }
        },
        Config::default(),
    )
    .map_err(|e| format!("failed to init watcher: {e}"))?;

    let targets = watch_targets();
    let mut watched_count = 0usize;
    for (path, mode) in targets {
        if path.exists() && watcher.watch(&path, mode).is_ok() {
            watched_count += 1;
        }
    }

    if watched_count == 0 {
        return Ok(());
    }

    loop {
        // Wait for the first file event
        if rx.recv().is_err() {
            break;
        }

        // Coalesce burst writes during the debounce window
        while rx.recv_timeout(DEBOUNCE_WINDOW).is_ok() {}

        let summary = sync_all_adapters_lockfree(&db);
        if summary.has_visible_changes() {
            let _ = app.emit(SESSIONS_UPDATED_EVENT, &summary);
        }
        spawn_backfill_if_pending(&app, &db, &summary);
    }

    Ok(())
}

fn watch_targets() -> Vec<(PathBuf, RecursiveMode)> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    vec![
        (home.join(".claude").join("projects"), RecursiveMode::Recursive),
        (home.join(".claude").join("history.jsonl"), RecursiveMode::NonRecursive),
        (home.join(".codex").join("sessions"), RecursiveMode::Recursive),
        (home.join(".codex").join("state_5.sqlite"), RecursiveMode::NonRecursive),
        (home.join(".codex").join("state_5.sqlite-wal"), RecursiveMode::NonRecursive),
        (
            home.join(".gemini").join("antigravity").join("brain"),
            RecursiveMode::Recursive,
        ),
        (
            home.join(".gemini")
                .join("antigravity")
                .join("conversation_summaries.db"),
            RecursiveMode::NonRecursive,
        ),
        (
            home.join(".gemini")
                .join("antigravity")
                .join("conversation_summaries.db-wal"),
            RecursiveMode::NonRecursive,
        ),
    ]
}

fn is_relevant_event(event: &Event) -> bool {
    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    ) && event.paths.iter().any(|p| is_session_file(p))
}

fn is_session_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.ends_with(".jsonl")
        || name.ends_with(".zst")
        || name.ends_with(".md")
        || name.ends_with(".sqlite")
        || name.ends_with(".sqlite-wal")
        || name.ends_with(".db")
        || name.ends_with(".db-wal")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_file_filter() {
        assert!(is_session_file(Path::new("/tmp/rollout.jsonl")));
        assert!(is_session_file(Path::new("/tmp/rollout.zst")));
        assert!(is_session_file(Path::new("/tmp/state_5.sqlite-wal")));
        assert!(!is_session_file(Path::new("/tmp/.DS_Store")));
        assert!(!is_session_file(Path::new("/tmp/lockfile.lock")));
    }
}
