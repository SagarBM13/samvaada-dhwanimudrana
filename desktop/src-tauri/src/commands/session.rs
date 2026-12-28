use tauri::State;
use serde::Deserialize;
use crate::storage::{self, Database, SessionRow};

#[derive(Debug, Deserialize)]
pub struct CreateSessionInput {
    pub session_id: String,
    pub has_meeting_audio: bool,
    /// Meeting name entered when starting; blank means unnamed.
    #[serde(default)]
    pub title: Option<String>,
}

#[tauri::command]
pub fn cmd_create_session(
    db: State<'_, Database>,
    input: CreateSessionInput,
) -> Result<(), String> {
    let row = SessionRow {
        session_id: input.session_id,
        status: "recording".to_string(),
        started_at: chrono_now_millis(),
        ended_at: None,
        has_meeting_audio: input.has_meeting_audio,
        duration_sec: None,
        chunk_count: None,
        live_segment_count: None,
        title: input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
        participants: Vec::new(),
    };
    storage::insert_session(&db, &row).map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
pub struct UpdateStatusInput {
    pub session_id: String,
    pub status: String,
}

#[tauri::command]
pub fn cmd_update_session_status(
    db: State<'_, Database>,
    input: UpdateStatusInput,
) -> Result<(), String> {
    storage::update_session_status(&db, &input.session_id, &input.status)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
pub struct UpdateStatsInput {
    pub session_id: String,
    pub duration_sec: f64,
    pub chunk_count: i64,
    pub live_segment_count: i64,
}

#[tauri::command]
pub fn cmd_update_session_stats(
    db: State<'_, Database>,
    input: UpdateStatsInput,
) -> Result<(), String> {
    storage::update_session_stats(
        &db,
        &input.session_id,
        input.duration_sec,
        input.chunk_count,
        input.live_segment_count,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_get_session(
    db: State<'_, Database>,
    session_id: String,
) -> Result<Option<SessionRow>, String> {
    storage::get_session(&db, &session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_list_sessions(db: State<'_, Database>) -> Result<Vec<SessionRow>, String> {
    storage::list_sessions(&db).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_delete_session(
    db: State<'_, Database>,
    stt: State<'_, std::sync::Arc<crate::stt::SttProcessor>>,
    session_id: String,
) -> Result<(), String> {
    if stt.holds_session(&session_id) {
        return Err("This meeting is still recording. Stop the recording before deleting it.".into());
    }
    storage::delete_session(&db, &session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_find_interrupted_session(
    db: State<'_, Database>,
) -> Result<Option<SessionRow>, String> {
    storage::find_interrupted_session(&db).map_err(|e| e.to_string())
}

fn chrono_now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
