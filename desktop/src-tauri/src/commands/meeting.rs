use tauri::{AppHandle, Manager, State};
use serde::Serialize;
use crate::storage::{
    Database, MeetingRow, SearchResultRow, JobRow,
    upsert_meeting_title, get_meeting, search_transcript, retry_job, list_jobs,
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
pub fn cmd_get_meeting(
    session_id: String,
    db: State<'_, Database>,
) -> Result<Option<MeetingRow>, String> {
    get_meeting(&db, &session_id).map_err(|e| e.to_string())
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
pub fn cmd_get_storage_stats(
    app: AppHandle,
    db: State<'_, Database>,
) -> Result<StorageStats, String> {
    let _ = db; // db.app_data_dir() available but we use AppHandle for consistency
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;

    let sessions_bytes = dir_size(&app_data.join("sessions"));
    let models_bytes   = dir_size(&app_data.join("models"));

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
