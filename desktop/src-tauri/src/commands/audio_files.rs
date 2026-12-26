use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::recorder::{import, playback};
use crate::storage::{self, Database, SessionRow};
use crate::stt::SttProcessor;

/// Path of one audio file with the whole meeting (microphone and meeting
/// audio mixed), for the player. `None` when the meeting has no saved audio.
#[tauri::command]
pub async fn cmd_get_playback_audio(
    db: State<'_, Database>,
    stt: State<'_, Arc<SttProcessor>>,
    session_id: String,
) -> Result<Option<String>, String> {
    if stt.holds_session(&session_id) {
        return Err("The recording can be played once it has stopped.".into());
    }
    let db = (*db).clone();
    tokio::task::spawn_blocking(move || playback::playback_file(&db, &session_id))
        .await
        .map_err(|e| e.to_string())?
        .map(|path| path.map(|p| p.to_string_lossy().into_owned()))
}

#[derive(Debug, Serialize)]
pub struct ImportedMeeting {
    pub session_id: String,
}

/// Asks for an audio file and turns it into a new meeting whose transcript
/// is then written in the background. `None` when the user cancels.
#[tauri::command]
pub async fn cmd_import_audio(app: AppHandle, db: State<'_, Database>) -> Result<Option<ImportedMeeting>, String> {
    let picker = app.clone();
    let picked = tokio::task::spawn_blocking(move || {
        picker
            .dialog()
            .file()
            .set_title("Import a recording")
            .add_filter("Audio", &import::EXTENSIONS)
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(picked) = picked else { return Ok(None) };
    let path: PathBuf = picked.into_path().map_err(|e| format!("Couldn't open that file: {e}"))?;

    let db = (*db).clone();
    let session_id = tokio::task::spawn_blocking(move || import_path(&db, &path))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some(ImportedMeeting { session_id }))
}

/// Creates the meeting, writes its audio and queues its transcript. On any
/// failure the half-made meeting is removed again.
fn import_path(db: &Database, path: &std::path::Path) -> Result<String, String> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let title = path
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty());
    storage::insert_session(db, &SessionRow {
        session_id: session_id.clone(),
        status: "completed".into(),
        started_at: chrono::Utc::now().timestamp_millis(),
        ended_at: None,
        has_meeting_audio: true,
        duration_sec: None,
        chunk_count: None,
        live_segment_count: None,
        title,
        participants: vec![],
    })
    .map_err(|e| e.to_string())?;

    let imported = import::import_file(db, &storage::sessions_dir(db), &session_id, path).and_then(|seconds| {
        let segments = (seconds / 30.0).ceil() as i64;
        storage::update_session_status(db, &session_id, "completed").map_err(|e| e.to_string())?;
        storage::update_session_stats(db, &session_id, seconds, segments, 0).map_err(|e| e.to_string())?;
        storage::insert_job(db, &session_id, "final_transcribe").map_err(|e| e.to_string())?;
        Ok(seconds)
    });
    match imported {
        Ok(seconds) => {
            log::info!("[import] {session_id}: {seconds:.0}s of audio queued for transcription");
            Ok(session_id)
        }
        Err(e) => {
            log::warn!("[import] failed: {e}");
            if let Err(cleanup) = storage::delete_session(db, &session_id) {
                log::warn!("[import] could not remove the half-made meeting {session_id}: {cleanup}");
            }
            Err(e)
        }
    }
}
