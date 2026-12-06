use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::llm::local::{LocalAi, LocalAiStatus};
use crate::storage::{self, Database};

/// `app_settings` key for how the user wants AI notes made:
/// "local", "groq", "gemini", or "skipped" (asked again on first use).
pub const NOTES_PROVIDER_KEY: &str = "ai.notes_provider";
const NOTES_PROVIDER_CHOICES: [&str; 4] = ["local", "groq", "gemini", "skipped"];

#[derive(Debug, Serialize)]
pub struct AiNotesSetup {
    /// `None` until the user has made a choice.
    pub provider: Option<String>,
    pub local: LocalAiStatus,
}

#[tauri::command]
pub fn cmd_get_ai_notes_setup(
    db: State<'_, Database>,
    local_ai: State<'_, Arc<LocalAi>>,
) -> Result<AiNotesSetup, String> {
    let provider = storage::get_setting(&db, NOTES_PROVIDER_KEY).map_err(|e| e.to_string())?;
    Ok(AiNotesSetup { provider, local: local_ai.status() })
}

#[tauri::command]
pub fn cmd_set_ai_notes_provider(db: State<'_, Database>, provider: String) -> Result<(), String> {
    if !NOTES_PROVIDER_CHOICES.contains(&provider.as_str()) {
        return Err(format!("unknown AI notes choice: {provider}"));
    }
    storage::set_setting(&db, NOTES_PROVIDER_KEY, Some(&provider)).map_err(|e| e.to_string())
}

/// Starts the local model download in the background. Progress arrives as
/// `local-ai-progress` (percent), then `local-ai-ready` or `local-ai-error`.
#[tauri::command]
pub fn cmd_download_local_ai(app: AppHandle, local_ai: State<'_, Arc<LocalAi>>) {
    let local_ai = Arc::clone(&local_ai);
    tauri::async_runtime::spawn(async move {
        let _ = local_ai.download(&app).await;
    });
}
