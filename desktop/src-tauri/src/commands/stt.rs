use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State, Window};
use crate::stt::{SttProcessor, processor::{SttModelProgressEvent, TranscriptSegmentEvent}};
use crate::storage::Database;

const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";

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

    let models_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("models");

    tokio::fs::create_dir_all(&models_dir)
        .await
        .map_err(|e| e.to_string())?;

    let model_path = models_dir.join("ggml-small-q5_1.bin");

    log::info!("[stt] model path: {}", model_path.display());

    if !model_path.exists() {
        log::info!("[stt] model not cached — downloading");
        download_model(&window, MODEL_URL, &model_path).await?;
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
    .map_err(|e| e.to_string())?
    .map_err(|e| e)?;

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

async fn download_model(
    window: &Window,
    url: &str,
    dest: &std::path::Path,
) -> Result<(), String> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    log::info!("[stt] downloading model from {url}");
    window.emit("stt-model-progress", SttModelProgressEvent { percent: 0 }).ok();

    let resp = reqwest::get(url)
        .await
        .map_err(|e| format!("Model download failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Model download returned HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    log::info!("[stt] download size: {total_bytes} bytes");

    let mut downloaded: u64 = 0;
    let mut last_pct: u8 = 0;

    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("Cannot create model file: {e}"))?;

    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download stream error: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Write error: {e}"))?;
        downloaded += chunk.len() as u64;

        if total_bytes > 0 {
            let pct = (downloaded * 100 / total_bytes) as u8;
            if pct != last_pct {
                last_pct = pct;
                window
                    .emit("stt-model-progress", SttModelProgressEvent { percent: pct })
                    .ok();
            }
        }
    }

    file.flush().await.map_err(|e| format!("Flush error: {e}"))?;
    log::info!("[stt] download complete ({downloaded} bytes)");
    Ok(())
}
