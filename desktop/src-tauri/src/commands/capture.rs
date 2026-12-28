use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use serde::{Deserialize, Serialize};
use crate::audio::{AudioCaptureManager, AudioDevice, CaptureStatus, AudioCallback};
use crate::audio::level::LevelMeter;
use crate::recorder::RecorderManager;
use crate::speakers::SpeakerTracker;
use crate::stt::SttProcessor;
use crate::storage::{Database, get_setting, insert_job, set_setting};

/// Setting holding the microphone chosen in Settings (its device name); unset means the system default.
const MICROPHONE_KEY: &str = "audio.microphone";

fn saved_microphone(db: &Database) -> Option<String> {
    get_setting(db, MICROPHONE_KEY).ok().flatten().filter(|name| !name.trim().is_empty())
}

#[tauri::command]
pub fn cmd_get_microphone(db: State<'_, Database>) -> Option<String> {
    saved_microphone(&db)
}

#[tauri::command]
pub fn cmd_set_microphone(db: State<'_, Database>, name: Option<String>) -> Result<(), String> {
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    set_setting(&db, MICROPHONE_KEY, name.as_deref()).map_err(|e| e.to_string())
}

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

/// Starting capture spins up ScreenCaptureKit and audio threads; run it off the
/// main thread so the window keeps responding.
#[tauri::command]
pub async fn cmd_start_capture(
    app: AppHandle,
    input: StartCaptureInput,
) -> Result<StartCaptureResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        start_capture(
            &app.state::<AudioCaptureManager>(),
            &app.state::<Arc<SttProcessor>>(),
            &app.state::<Arc<RecorderManager>>(),
            &app.state::<Arc<SpeakerTracker>>(),
            &app.state::<Database>(),
            &app.state::<Arc<LevelMeter>>(),
            input,
        )
    })
    .await
    .map_err(|e| format!("start capture task failed: {e}"))
}

fn start_capture(
    manager: &AudioCaptureManager,
    stt: &Arc<SttProcessor>,
    recorder: &Arc<RecorderManager>,
    speakers: &Arc<SpeakerTracker>,
    db: &Database,
    level: &Arc<LevelMeter>,
    input: StartCaptureInput,
) -> StartCaptureResult {
    let stt_arc = Arc::clone(stt);
    stt_arc.start_session(input.session_id.clone());

    // Start durable segment writers for this session.
    let sessions_dir = crate::storage::sessions_dir(db);
    recorder.start_session(&input.session_id, &sessions_dir);

    // ── Mic callback: tee → segment writer + STT ─────────────────────────────
    let stt_mic = Arc::clone(&stt_arc);
    let rec_mic = Arc::clone(recorder);
    let db_mic = db_arc(db);
    let level_mic = Arc::clone(level);
    let mic_cb: AudioCallback = Arc::new(move |source, samples| {
        level_mic.record(source, &samples);
        // Persist first — if the process is killed the STT result doesn't matter
        // but the audio on disk can be re-transcribed.
        if let Some(w) = rec_mic.mic_writer() {
            w.push(&samples, &db_mic);
        }
        stt_mic.add_mic_audio(&samples);
    });

    let chosen_mic = input.mic_device_id.clone().or_else(|| saved_microphone(db));
    let mic_result = {
        let mut mic = manager.mic.lock().unwrap();
        match mic.start(chosen_mic.as_deref(), Arc::clone(&mic_cb)) {
            Err(e) if chosen_mic.is_some() => {
                log::warn!("[capture] chosen microphone unavailable ({e}); using the system default");
                mic.start(None, mic_cb)
            }
            result => result,
        }
    };

    let (mic_started, mic_error) = match mic_result {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e)),
    };

    // ── System audio callback: tee → segment writer + STT ────────────────────
    let stt_sys = Arc::clone(&stt_arc);
    let rec_sys = Arc::clone(recorder);
    let db_sys = db_arc(db);
    let level_sys = Arc::clone(level);
    let sys_cb: AudioCallback = Arc::new(move |source, samples| {
        level_sys.record(source, &samples);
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

    level.set_active(mic_started || system_started);

    // Meeting speaker names are only useful when meeting audio is captured.
    if system_started {
        let stt_clock = Arc::clone(&stt_arc);
        let clock_session = input.session_id.clone();
        speakers.start(
            input.session_id.clone(),
            db_arc(db),
            Arc::new(move || stt_clock.system_elapsed_sec(&clock_session)),
        );
    }

    StartCaptureResult {
        mic_started,
        mic_error,
        system_started,
        system_error,
    }
}

/// Stopping joins the capture and speaker threads and flushes audio files;
/// run it off the main thread so the window keeps responding.
#[tauri::command]
pub async fn cmd_stop_capture(
    app: AppHandle,
    // Present only for a final stop; absent for pause (no job enqueued).
    session_id: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        stop_capture(
            &app.state::<AudioCaptureManager>(),
            &app.state::<Arc<SttProcessor>>(),
            &app.state::<Arc<RecorderManager>>(),
            &app.state::<Arc<SpeakerTracker>>(),
            &app.state::<Database>(),
            &app.state::<Arc<LevelMeter>>(),
            session_id,
        )
    })
    .await
    .map_err(|e| format!("stop capture task failed: {e}"))?
}

fn stop_capture(
    manager: &AudioCaptureManager,
    stt: &SttProcessor,
    recorder: &RecorderManager,
    speakers: &SpeakerTracker,
    db: &Database,
    level: &LevelMeter,
    session_id: Option<String>,
) -> Result<(), String> {
    level.set_active(false);
    speakers.stop();
    manager.mic.lock().unwrap().stop()?;
    if let Some(adapter) = manager.system.lock().unwrap().as_mut() {
        let _ = adapter.stop();
    }
    recorder.stop_session(db);
    stt.stop_session();
    if let Some(sid) = session_id {
        if let Err(e) = insert_job(db, &sid, "final_transcribe") {
            log::error!("[capture] failed to enqueue final_transcribe job: {e}");
        } else {
            log::info!("[capture] final_transcribe job queued for session {sid}");
        }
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
/// Wraps the Database in an Arc-like clone for use inside closures.
/// Database itself is `Arc<Mutex<Connection>>` underneath, so this is cheap.
fn db_arc(db: &Database) -> Database {
    db.clone()
}
