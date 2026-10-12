use std::sync::Arc;
use tauri::State;
use serde::{Deserialize, Serialize};
use crate::audio::{AudioCaptureManager, AudioDevice, CaptureStatus, AudioCallback};
use crate::stt::SttProcessor;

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
    input: StartCaptureInput,
) -> StartCaptureResult {
    let stt_arc = Arc::clone(&*stt);
    stt_arc.start_session(input.session_id.clone());

    // Mic callback — feeds raw audio into the STT processor (no IPC, stays in Rust).
    let stt_mic = Arc::clone(&stt_arc);
    let mic_cb: AudioCallback = Arc::new(move |_source, samples| {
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

    // System audio callback.
    let stt_sys = Arc::clone(&stt_arc);
    let sys_cb: AudioCallback = Arc::new(move |_source, samples| {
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

#[tauri::command]
pub fn cmd_stop_capture(
    manager: State<'_, AudioCaptureManager>,
    stt: State<'_, Arc<SttProcessor>>,
) -> Result<(), String> {
    manager.mic.lock().unwrap().stop()?;
    if let Some(adapter) = manager.system.lock().unwrap().as_mut() {
        let _ = adapter.stop();
    }
    // Flush remaining audio and deactivate session.
    stt.stop_session();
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
