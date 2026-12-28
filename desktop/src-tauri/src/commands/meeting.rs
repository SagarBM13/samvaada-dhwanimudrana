use tauri::{AppHandle, Manager, State};
use serde::Serialize;
use crate::storage::{
    Database, SearchResultRow, JobRow,
    upsert_meeting_title, search_transcript, retry_job, list_jobs,
};

#[derive(serde::Deserialize)]
pub struct RenameInput {
    pub session_id: String,
    pub title:      String,
}

#[tauri::command]
pub fn cmd_rename_session(
    input: RenameInput,
    db: State<'_, Database>,
) -> Result<(), String> {
    upsert_meeting_title(&db, &input.session_id, &input.title)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_search_transcript(
    query: String,
    db: State<'_, Database>,
) -> Result<Vec<SearchResultRow>, String> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    search_transcript(&db, &query, 50).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_retry_job(
    job_id: i64,
    db: State<'_, Database>,
) -> Result<(), String> {
    retry_job(&db, job_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_list_jobs_for_session(
    session_id: String,
    db: State<'_, Database>,
) -> Result<Vec<JobRow>, String> {
    list_jobs(&db, &session_id).map_err(|e| e.to_string())
}

// ── Storage stats ─────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct StorageStats {
    pub sessions_bytes: u64,
    pub models_bytes:   u64,
    pub total_bytes:    u64,
}

#[tauri::command]
pub fn cmd_get_storage_stats(app: AppHandle) -> Result<StorageStats, String> {
    storage_stats(&app)
}

/// Removes model files this version no longer uses and audio left from deleted meetings, then reports usage.
#[tauri::command]
pub fn cmd_clean_storage(app: AppHandle) -> Result<StorageStats, String> {
    crate::models::remove_unused(&crate::models::models_dir(&app)?);
    if let Err(e) = crate::storage::remove_orphan_audio(&app.state::<Database>()) {
        log::warn!("[storage] leftover audio check failed: {e}");
    }
    storage_stats(&app)
}

/// Deletes every downloaded model. They download again, after asking, the
/// next time they are needed. Refused while recording or downloading.
#[tauri::command]
pub fn cmd_delete_downloaded_models(
    app: AppHandle,
    capture: State<'_, crate::audio::AudioCaptureManager>,
    local_ai: State<'_, std::sync::Arc<crate::llm::local::LocalAi>>,
) -> Result<StorageStats, String> {
    if !matches!(capture.mic.lock().unwrap().status(), crate::audio::CaptureStatus::Idle) {
        return Err("Stop the recording before deleting models.".into());
    }
    if matches!(local_ai.status().model, crate::llm::local::ModelState::Downloading { .. }) {
        return Err("Wait for the AI notes model to finish downloading before deleting models.".into());
    }
    crate::models::remove_all(&crate::models::models_dir(&app)?);
    storage_stats(&app)
}

fn storage_stats(app: &AppHandle) -> Result<StorageStats, String> {
    let sessions_bytes = dir_size(&crate::storage::sessions_dir(&app.state::<Database>()));
    let models_bytes   = dir_size(&crate::models::models_dir(app)?);

    Ok(StorageStats {
        sessions_bytes,
        models_bytes,
        total_bytes: sessions_bytes + models_bytes,
    })
}

/// Recursively sum the size of all files under a directory. Returns 0 if the
/// directory does not exist.
fn dir_size(path: &std::path::Path) -> u64 {
    if !path.exists() { return 0; }
    let Ok(entries) = std::fs::read_dir(path) else { return 0; };
    entries.flatten().map(|e| {
        let p = e.path();
        if p.is_dir() { dir_size(&p) }
        else { p.metadata().map(|m| m.len()).unwrap_or(0) }
    }).sum()
}

/// Queues a fresh full-quality transcription of a meeting's saved audio,
/// replacing its current final transcript when done.
#[tauri::command]
pub fn cmd_retranscribe(session_id: String, db: State<'_, Database>) -> Result<(), String> {
    crate::storage::insert_job(&db, &session_id, "final_transcribe")
        .map(|_| ())
        .map_err(|e| e.to_string())
}
