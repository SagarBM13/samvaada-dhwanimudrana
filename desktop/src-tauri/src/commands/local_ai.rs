use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::llm::{self, local::{LocalAi, LocalAiStatus}};
use crate::storage::{self, Database};

/// `app_settings` key for how the user wants AI notes made: a provider id
/// (see `llm::LlmProvider`) or "skipped" (asked again on first use).
pub const NOTES_PROVIDER_KEY: &str = "ai.notes_provider";
/// `app_settings` key for the local notes model: "standard" or "light".
/// Unset until the user picks one; see `local::LocalAi::new` for the default.
pub const LOCAL_MODEL_KEY: &str = "ai.local_model";

#[derive(Debug, Serialize)]
pub struct AiNotesSetup {
    /// `None` until the user has made a choice.
    pub provider: Option<String>,
    pub local: LocalAiStatus,
    /// Every provider but `local`, with its model, address and key state.
    pub providers: Vec<llm::ProviderSettings>,
}

#[tauri::command]
pub fn cmd_get_ai_notes_setup(
    db: State<'_, Database>,
    local_ai: State<'_, Arc<LocalAi>>,
) -> Result<AiNotesSetup, String> {
    let provider = storage::get_setting(&db, NOTES_PROVIDER_KEY).map_err(|e| e.to_string())?;
    let providers = llm::LlmProvider::ALL
        .into_iter()
        .filter(|p| *p != llm::LlmProvider::Local)
        .map(|p| llm::ProviderSettings::load(&db, p))
        .collect();
    Ok(AiNotesSetup { provider, local: local_ai.status(), providers })
}

#[tauri::command]
pub fn cmd_set_ai_notes_provider(db: State<'_, Database>, provider: String) -> Result<(), String> {
    if provider != "skipped" {
        llm::LlmProvider::from_str(&provider)?;
    }
    storage::set_setting(&db, NOTES_PROVIDER_KEY, Some(&provider)).map_err(|e| e.to_string())
}

/// Switches the local notes model ("standard" or "light"). The other model's
/// file is kept; it is used again if the user switches back.
#[tauri::command]
pub fn cmd_set_local_ai_model(
    db: State<'_, Database>,
    local_ai: State<'_, Arc<LocalAi>>,
    variant: String,
) -> Result<(), String> {
    local_ai.set_variant(&variant)?;
    storage::set_setting(&db, LOCAL_MODEL_KEY, Some(&variant)).map_err(|e| e.to_string())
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
