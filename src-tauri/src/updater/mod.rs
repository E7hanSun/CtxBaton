//! Native OTA Auto-Updater powered by `tauri-plugin-updater`.
//! Checks GitHub Releases `latest.json` on demand (respecting local-first privacy),
//! streams download progress to the UI, verifies Minisign signatures, and installs + restarts.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::Serialize;
use tauri::async_runtime::Mutex;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

pub struct UpdaterState {
    pub pending: Arc<Mutex<Option<Update>>>,
}

impl Default for UpdaterState {
    fn default() -> Self {
        Self {
            pending: Arc::new(Mutex::new(None)),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub available: bool,
    pub version: Option<String>,
    pub date: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateProgressEvent {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
}

pub async fn check_updates(
    app: &AppHandle,
    state: &UpdaterState,
) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("Updater unavailable: {e}"))?;

    let maybe_update = updater
        .check()
        .await
        .map_err(|e| friendly_updater_error(&e.to_string()))?;

    let mut guard = state.pending.lock().await;
    match maybe_update {
        Some(update) => {
            let info = UpdateInfo {
                current_version,
                available: true,
                version: Some(update.version.clone()),
                date: update.date.map(|d| d.to_string()),
                body: update.body.clone(),
            };
            *guard = Some(update);
            Ok(info)
        }
        None => {
            *guard = None;
            Ok(UpdateInfo {
                current_version,
                available: false,
                version: None,
                date: None,
                body: None,
            })
        }
    }
}

pub async fn download_and_install_update(
    app: &AppHandle,
    state: &UpdaterState,
) -> Result<(), String> {
    let update = {
        let mut guard = state.pending.lock().await;
        guard.take()
    };

    let update = match update {
        Some(u) => u,
        None => {
            let updater = app
                .updater()
                .map_err(|e| format!("Updater unavailable: {e}"))?;
            updater
                .check()
                .await
                .map_err(|e| friendly_updater_error(&e.to_string()))?
                .ok_or_else(|| "Already up to date.".to_string())?
        }
    };

    let _ = app.emit(
        "ctxbaton://update-progress",
        UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: Some(0),
        },
    );

    let downloaded = Arc::new(AtomicU64::new(0));
    let app_chunk = app.clone();
    let downloaded_chunk = Arc::clone(&downloaded);
    let app_finish = app.clone();
    let downloaded_finish = Arc::clone(&downloaded);

    update
        .download_and_install(
            move |chunk_len, content_len| {
                let total_dl =
                    downloaded_chunk.fetch_add(chunk_len as u64, Ordering::Relaxed)
                        + chunk_len as u64;
                let percent = content_len.and_then(|total| {
                    total_dl
                        .saturating_mul(100)
                        .checked_div(total)
                        .map(|p| p.min(100) as u8)
                });
                let _ = app_chunk.emit(
                    "ctxbaton://update-progress",
                    UpdateProgressEvent {
                        stage: "downloading".to_string(),
                        downloaded_bytes: total_dl,
                        total_bytes: content_len,
                        percent,
                    },
                );
            },
            move || {
                let final_bytes = downloaded_finish.load(Ordering::Relaxed);
                let _ = app_finish.emit(
                    "ctxbaton://update-progress",
                    UpdateProgressEvent {
                        stage: "installing".to_string(),
                        downloaded_bytes: final_bytes,
                        total_bytes: Some(final_bytes),
                        percent: Some(100),
                    },
                );
            },
        )
        .await
        .map_err(|e| format!("Update install failed: {e}"))?;

    let _ = app.emit(
        "ctxbaton://update-progress",
        UpdateProgressEvent {
            stage: "restarting".to_string(),
            downloaded_bytes: downloaded.load(Ordering::Relaxed),
            total_bytes: None,
            percent: Some(100),
        },
    );

    app.restart();
}

fn friendly_updater_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("404") || lower.contains("not found") {
        "No published release manifest (latest.json) found yet. Publish a signed GitHub Release first."
            .to_string()
    } else if lower.contains("error sending request") || lower.contains("dns") {
        format!("Unable to reach update server: {raw}")
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_friendly_updater_error_404() {
        let msg = friendly_updater_error("HTTP status client error (404 Not Found)");
        assert!(msg.contains("latest.json"));
    }
}
