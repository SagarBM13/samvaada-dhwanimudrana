use tauri::State;
use crate::storage::{self, Database, TranscriptSegmentRow};

#[tauri::command]
pub fn cmd_save_transcript_segment(
    db: State<'_, Database>,
    segment: TranscriptSegmentRow,
) -> Result<(), String> {
    storage::save_transcript_segment(&db, &segment).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_save_transcript_segments(
    db: State<'_, Database>,
    segments: Vec<TranscriptSegmentRow>,
) -> Result<(), String> {
    storage::save_transcript_segments(&db, &segments).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_get_transcript_segments(
    db: State<'_, Database>,
    session_id: String,
) -> Result<Vec<TranscriptSegmentRow>, String> {
    storage::get_transcript_segments(&db, &session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_get_meeting_transcript(
    db: State<'_, Database>,
    session_id: String,
) -> Result<Vec<TranscriptSegmentRow>, String> {
    storage::get_meeting_transcript(&db, &session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_clear_transcript_segments(
    db: State<'_, Database>,
    session_id: String,
) -> Result<(), String> {
    storage::clear_transcript_segments(&db, &session_id).map_err(|e| e.to_string())
}
