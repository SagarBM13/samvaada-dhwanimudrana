use std::sync::Arc;
use tauri::State;
use serde::{Deserialize, Serialize};
use crate::audio::{AudioCaptureManager, AudioDevice, CaptureStatus, AudioCallback};
use crate::recorder::RecorderManager;
use crate::stt::SttProcessor;
use crate::storage::{Database, insert_job};

#[derive(Debug, Serialize)]
pub struct CaptureStatusResponse {
    pub mic: String,
    pub system: String,
}

#[tauri::command]
pub fn cmd_list_audio_devices(
    manager: State<'_, AudioCaptureManager>,
) -> Vec<AudioDevice> {
    let mic_devices = manager.mic.lock().unwrap().list_devices();
    let sys_devices = manager
        .system
        .lock()
        .unwrap()
        .as_ref()
        .map(|a| a.list_devices())
        .unwrap_or_default();

    let mut all = mic_devices;
    all.extend(sys_devices);
    all
}

#[derive(Debug, Deserialize)]
pub struct StartCaptureInput {
    pub session_id: String,
    pub mic_device_id: Option<String>,
    pub system_device_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StartCaptureResult {
    pub mic_started: bool,
    pub mic_error: Option<String>,
    pub system_started: bool,
    pub system_error: Option<String>,
}

#[tauri::command]
pub fn cmd_start_capture(
    manager: State<'_, AudioCaptureManager>,
    stt: State<'_, Arc<SttProcessor>>,
    recorder: State<'_, Arc<RecorderManager>>,
    db: State<'_, Database>,
    input: StartCaptureInput,
) -> StartCaptureResult {
    let stt_arc = Arc::clone(&*stt);
    stt_arc.start_session(input.session_id.clone());

    // Start durable segment writers for this session.
    let sessions_dir = db_sessions_dir(&db);
    recorder.start_session(&input.session_id, &sessions_dir);

    // ── Mic callback: tee → segment writer + STT ─────────────────────────────
    let stt_mic = Arc::clone(&stt_arc);
    let rec_mic = Arc::clone(&*recorder);
    let db_mic = db_arc(&db);
    let mic_cb: AudioCallback = Arc::new(move |_source, samples| {
        // Persist first — if the process is killed the STT result doesn't matter
        // but the audio on disk can be re-transcribed.
        if let Some(w) = rec_mic.mic_writer() {
            w.push(&samples, &db_mic);
        }
        stt_mic.add_mic_audio(&samples);
    });

    let mic_result = manager
        .mic
        .lock()
        .unwrap()
        .start(input.mic_device_id.as_deref(), mic_cb);

    let (mic_started, mic_error) = match mic_result {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e)),
    };

    // ── System audio callback: tee → segment writer + STT ────────────────────
    let stt_sys = Arc::clone(&stt_arc);
    let rec_sys = Arc::clone(&*recorder);
    let db_sys = db_arc(&db);
    let sys_cb: AudioCallback = Arc::new(move |_source, samples| {
        if let Some(w) = rec_sys.system_writer() {
            w.push(&samples, &db_sys);
        }
        stt_sys.add_sys_audio(&samples);
    });

    let (system_started, system_error) = {
        let mut sys_guard = manager.system.lock().unwrap();
        match sys_guard.as_mut() {
            None => (false, Some("System audio not supported on this platform".to_string())),
            Some(adapter) => match adapter.start(input.system_device_id.as_deref(), sys_cb) {
                Ok(()) => (true, None),
                Err(e) => (false, Some(e)),
            },
        }
    };

    StartCaptureResult {
        mic_started,
        mic_error,
        system_started,
        system_error,
    }
}

#[derive(Debug, Deserialize)]
pub struct StopCaptureInput {
    pub session_id: String,
}

#[tauri::command]
pub fn cmd_stop_capture(
    manager: State<'_, AudioCaptureManager>,
    stt: State<'_, Arc<SttProcessor>>,
    recorder: State<'_, Arc<RecorderManager>>,
    db: State<'_, Database>,
    input: StopCaptureInput,
) -> Result<(), String> {
    manager.mic.lock().unwrap().stop()?;
    if let Some(adapter) = manager.system.lock().unwrap().as_mut() {
        let _ = adapter.stop();
    }
    // Flush remaining audio to disk before stopping STT.
    recorder.stop_session(&*db);
    // Flush remaining audio and deactivate session.
    stt.stop_session();
    // Enqueue final transcription pass over stored WAV segments.
    if let Err(e) = insert_job(&*db, &input.session_id, "final_transcribe") {
        log::error!("[capture] failed to enqueue final_transcribe job: {e}");
    } else {
        log::info!("[capture] final_transcribe job queued for session {}", input.session_id);
    }
    Ok(())
}

#[tauri::command]
pub fn cmd_get_capture_status(manager: State<'_, AudioCaptureManager>) -> CaptureStatusResponse {
    let mic_status = manager.mic.lock().unwrap().status();
    let sys_status = manager
        .system
        .lock()
        .unwrap()
        .as_ref()
        .map(|a| a.status())
        .unwrap_or(CaptureStatus::Idle);

    CaptureStatusResponse {
        mic: format!("{mic_status:?}"),
        system: format!("{sys_status:?}"),
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Returns the sessions directory path derived from the DB file location.
fn db_sessions_dir(db: &Database) -> std::path::PathBuf {
    db.app_data_dir().join("sessions")
}

/// Wraps the Database in an Arc-like clone for use inside closures.
/// Database itself is `Arc<Mutex<Connection>>` underneath, so this is cheap.
fn db_arc(db: &Database) -> Database {
    db.clone()
}
