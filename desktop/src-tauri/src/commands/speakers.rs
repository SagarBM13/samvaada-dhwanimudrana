use serde::Serialize;
use tauri::State;

use crate::commands::permissions::PermissionState;
use crate::speakers::{self, platform, AppLabels, SELF_NAME_KEY};
use crate::storage::{self, Database};

#[derive(Debug, Serialize)]
pub struct SpeakerSettings {
    /// Speaker names can be read on this platform (macOS only for now).
    pub supported: bool,
    pub accessibility: PermissionState,
    /// The user's own display name in meetings, used to skip their own tile.
    pub self_name: Option<String>,
}

#[tauri::command]
pub fn cmd_get_speaker_settings(db: State<'_, Database>) -> Result<SpeakerSettings, String> {
    let self_name = storage::get_setting(&db, SELF_NAME_KEY).map_err(|e| e.to_string())?;
    Ok(SpeakerSettings {
        supported: platform::SUPPORTED,
        accessibility: accessibility_state(platform::is_trusted()),
        self_name,
    })
}

/// Saves the user's meeting display name; an empty name clears it.
/// Takes effect from the next recording start or resume.
#[tauri::command]
pub fn cmd_set_self_name(db: State<'_, Database>, name: Option<String>) -> Result<(), String> {
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    storage::set_setting(&db, SELF_NAME_KEY, name.as_deref()).map_err(|e| e.to_string())
}

/// Shows the macOS prompt that lists this app under Accessibility.
#[tauri::command]
pub fn cmd_request_accessibility_permission() -> PermissionState {
    accessibility_state(platform::request_trust())
}

#[tauri::command]
pub fn cmd_open_accessibility_settings() {
    platform::open_settings();
}

#[derive(Debug, Serialize)]
pub struct SpeakerSnapshot {
    /// Local file holding every label read, for tuning the speaker parser.
    pub path: String,
    pub apps: Vec<SnapshotApp>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotApp {
    pub app: &'static str,
    pub label_count: usize,
    pub speakers: Vec<String>,
}

/// Reads the meeting windows once and saves all labels to a local JSON file.
/// Use during a live meeting when names are missing, to see what the meeting
/// app exposes. The file stays on this machine.
#[tauri::command]
pub fn cmd_save_speaker_snapshot(db: State<'_, Database>) -> Result<SpeakerSnapshot, String> {
    if !platform::SUPPORTED {
        return Err("Speaker names are only available on macOS.".to_string());
    }
    if !platform::is_trusted() {
        return Err("Accessibility permission is not granted.".to_string());
    }
    let self_name = storage::get_setting(&db, SELF_NAME_KEY).map_err(|e| e.to_string())?;
    let reading: Vec<AppLabels> = platform::read_meeting_labels();

    let dir = db.app_data_dir().join("speaker-snapshots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let path = dir.join(format!("snapshot-{stamp}.json"));
    let json = serde_json::to_string_pretty(&reading).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;

    let apps = reading
        .iter()
        .map(|a| SnapshotApp {
            app: a.app,
            label_count: a.labels.len(),
            speakers: speakers::parse::active_speakers(
                a.labels.iter().map(String::as_str),
                self_name.as_deref(),
            ),
        })
        .collect();
    Ok(SpeakerSnapshot { path: path.display().to_string(), apps })
}

fn accessibility_state(trusted: bool) -> PermissionState {
    if !platform::SUPPORTED {
        PermissionState::Unsupported
    } else if trusted {
        PermissionState::Granted
    } else {
        PermissionState::Denied
    }
}
