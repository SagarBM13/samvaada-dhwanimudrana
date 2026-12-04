use tauri::State;
use serde::{Deserialize, Serialize};
use crate::storage::{self, Database, AudioChunkRow, AudioSegmentRow};

#[derive(Debug, Deserialize)]
pub struct AppendChunkInput {
    pub session_id: String,
    pub source: String,
    pub seq_num: i64,
    /// Float32 samples as a flat array
    pub samples: Vec<f32>,
    pub sample_rate: i32,
}

#[tauri::command]
pub fn cmd_append_audio_chunk(
    db: State<'_, Database>,
    input: AppendChunkInput,
) -> Result<(), String> {
    let duration_sec = input.samples.len() as f64 / input.sample_rate as f64;
    let row = AudioChunkRow {
        id: None,
        session_id: input.session_id,
        source: input.source,
        seq_num: input.seq_num,
        samples: input.samples,
        sample_rate: input.sample_rate,
        channels: 1,
        duration_sec: Some(duration_sec),
        transcription_status: "pending".to_string(),
    };
    storage::append_audio_chunk(&db, &row).map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
pub struct LoadChunksInput {
    pub session_id: String,
    pub source: String,
    /// Load chunks after this sequence number (-1 = load from beginning)
    pub after_seq_num: i64,
    /// Target number of samples to load
    pub target_samples: usize,
}

#[derive(Debug, Serialize)]
pub struct LoadChunksResult {
    pub chunks: Vec<(i64, Vec<f32>)>,
}

#[tauri::command]
pub fn cmd_load_audio_chunks(
    db: State<'_, Database>,
    input: LoadChunksInput,
) -> Result<LoadChunksResult, String> {
    let chunks = storage::load_audio_chunks(
        &db,
        &input.session_id,
        &input.source,
        input.after_seq_num,
        input.target_samples,
    )
    .map_err(|e| e.to_string())?;
    Ok(LoadChunksResult { chunks })
}

#[tauri::command]
pub fn cmd_get_max_seq_num(
    db: State<'_, Database>,
    session_id: String,
    source: String,
) -> Result<i64, String> {
    storage::get_max_seq_num(&db, &session_id, &source).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_delete_processed_chunks(
    db: State<'_, Database>,
    session_id: String,
    source: String,
    up_to_seq_num: i64,
) -> Result<usize, String> {
    storage::delete_processed_chunks(&db, &session_id, &source, up_to_seq_num)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_estimate_session_duration(
    db: State<'_, Database>,
    session_id: String,
    sample_rate: i32,
) -> Result<f64, String> {
    storage::estimate_session_duration(&db, &session_id, sample_rate)
        .map_err(|e| e.to_string())
}

/// List all complete WAV segment files for a session (used by recovery + export).
#[tauri::command]
pub fn cmd_list_audio_segments(
    db: State<'_, Database>,
    session_id: String,
    source: String,
) -> Result<Vec<AudioSegmentRow>, String> {
    storage::list_audio_segments(&db, &session_id, &source)
        .map_err(|e| e.to_string())
}
