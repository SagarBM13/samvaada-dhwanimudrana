use std::sync::Arc;
use tauri::{AppHandle, Emitter, State, Window};
use crate::stt::{self, SttProcessor, processor::{SttModelProgressEvent, TranscriptSegmentEvent}};
use crate::storage::Database;

/// Ensure the GGML model is downloaded (if needed) and loaded into the processor.
/// Emits `stt-model-progress` during download and `stt-model-ready` when done.
#[tauri::command]
pub async fn cmd_stt_setup(
    window: Window,
    app: AppHandle,
    stt: State<'_, Arc<SttProcessor>>,
    db: State<'_, Database>,
) -> Result<(), String> {
    if stt.is_model_loaded() {
        window.emit("stt-model-ready", ()).ok();
        return Ok(());
    }

    let stt_arc = Arc::clone(&*stt);

    let models_dir = crate::models::models_dir(&app)?;

    tokio::fs::create_dir_all(&models_dir)
        .await
        .map_err(|e| e.to_string())?;

    let model_path = models_dir.join(stt::MODEL_FILE_NAME);

    log::info!("[stt] model path: {}", model_path.display());

    // A partial file left by an interrupted download (or by older versions,
    // which downloaded in place) is removed and fetched again.
    stt::MODEL.remove_if_damaged(&model_path);

    if !stt::MODEL.is_installed(&model_path) {
        log::info!("[stt] model not cached — downloading");
        window.emit("stt-model-progress", SttModelProgressEvent { percent: 0 }).ok();
        let progress_window = window.clone();
        stt::MODEL
            .download(&model_path, |percent| {
                progress_window
                    .emit("stt-model-progress", SttModelProgressEvent { percent })
                    .ok();
            })
            .await?;
        log::info!("[stt] model downloaded and verified");
    } else {
        log::info!("[stt] model already cached — loading");
        // Emit a single progress event so JS knows we're loading from cache.
        window.emit("stt-model-progress", SttModelProgressEvent { percent: 100 }).ok();
    }

    // Load model on a blocking thread — WhisperContext::new blocks while mmap'ing the file.
    let win_clone = window.clone();
    let path_clone = model_path.clone();
    let db_clone = (*db).clone();
    tokio::task::spawn_blocking(move || {
        log::info!("[stt] loading model into memory...");
        let result = stt_arc.load_model(&path_clone, db_clone);
        log::info!("[stt] load_model returned: {:?}", result.is_ok());
        result
    })
    .await
    .map_err(|e| e.to_string())??;

    log::info!("[stt] emitting stt-model-ready");
    win_clone.emit("stt-model-ready", ()).ok();
    Ok(())
}

/// JS polls this every ~500 ms during recording to get new transcript segments.
#[tauri::command]
pub fn cmd_poll_stt_segments(
    stt: State<'_, Arc<SttProcessor>>,
    session_id: String,
) -> Vec<TranscriptSegmentEvent> {
    stt.drain_segments()
        .into_iter()
        .filter(|s| s.session_id == session_id)
        .collect()
}

#[derive(Debug, serde::Serialize)]
pub struct SttModelStatus {
    /// Which Whisper model this version uses.
    pub model_id: &'static str,
    /// A complete copy is on this computer; transcription works offline.
    pub installed: bool,
    /// Loaded into memory, so recording can transcribe right away.
    pub loaded: bool,
    pub size_bytes: u64,
}

/// Whether the Whisper model still needs downloading, so first-run setup can
/// ask the user before starting a download.
#[tauri::command]
pub fn cmd_stt_model_status(
    app: AppHandle,
    stt: State<'_, Arc<SttProcessor>>,
) -> Result<SttModelStatus, String> {
    let path = crate::models::models_dir(&app)?.join(stt::MODEL_FILE_NAME);
    stt::MODEL.remove_if_damaged(&path);
    Ok(SttModelStatus {
        model_id: stt::MODEL_ID,
        installed: stt::MODEL.is_installed(&path),
        loaded: stt.is_model_loaded(),
        size_bytes: stt::MODEL.size_bytes,
    })
}

/// The languages meetings are spoken in, e.g. ["en", "hi", "kn"].
#[tauri::command]
pub fn cmd_get_transcription_languages(db: State<'_, Database>) -> Vec<String> {
    stt::processor::transcription_languages(&db)
}

#[tauri::command]
pub fn cmd_set_transcription_languages(db: State<'_, Database>, languages: Vec<String>) -> Result<(), String> {
    if languages.is_empty() {
        return Err("choose at least one meeting language".into());
    }
    if let Some(bad) = languages.iter().find(|l| !stt::processor::SUPPORTED_LANGUAGES.contains(&l.as_str())) {
        return Err(format!("unsupported transcription language '{bad}'"));
    }
    crate::storage::set_setting(&db, stt::processor::LANGUAGES_KEY, Some(&languages.join(",")))
        .map_err(|e| e.to_string())
}
