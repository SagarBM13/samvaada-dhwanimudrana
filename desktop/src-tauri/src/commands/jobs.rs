use tauri::State;
use crate::storage::{Database, JobRow, list_jobs};

#[tauri::command]
pub fn cmd_list_jobs(
    db: State<'_, Database>,
    session_id: String,
) -> Result<Vec<JobRow>, String> {
    list_jobs(&db, &session_id).map_err(|e| e.to_string())
}
