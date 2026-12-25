use std::sync::Arc;
use tauri::State;
use crate::storage::{Database, NoteRow, insert_note, list_notes, insert_job};
use crate::llm::{self, local::LocalAi};

#[derive(serde::Deserialize)]
pub struct GenerateNotesInput {
    pub session_id: String,
    pub provider:   String,
}

/// Queue a background note-generation job. Returns the notes row id.
/// The job runner will pick it up, call the LLM, and update the row.
#[tauri::command]
pub fn cmd_generate_notes(
    input: GenerateNotesInput,
    db: State<'_, Database>,
    local_ai: State<'_, Arc<LocalAi>>,
) -> Result<i64, String> {
    // Reject unsupported providers early.
    let provider = llm::LlmProvider::from_str(&input.provider)?;

    if provider == llm::LlmProvider::Local {
        if let Some(reason) = local_ai.unavailable_reason() {
            return Err(reason);
        }
    } else if !llm::has_api_key(&input.provider) {
        return Err(format!(
            "No API key saved for {}. Add one in Settings → AI Notes.",
            input.provider
        ));
    }

    let note_id = insert_note(&db, &input.session_id, &input.provider)
        .map_err(|e| e.to_string())?;

    insert_job(&db, &input.session_id, "summarize")
        .map_err(|e| e.to_string())?;

    log::info!(
        "[notes] queued summarize job for session={} provider={} note_id={note_id}",
        input.session_id, input.provider
    );

    Ok(note_id)
}

#[tauri::command]
pub fn cmd_list_notes(
    session_id: String,
    db: State<'_, Database>,
) -> Result<Vec<NoteRow>, String> {
    list_notes(&db, &session_id).map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
pub struct SetApiKeyInput {
    pub provider: String,
    pub key:      String,
}

/// Store an API key in the OS keychain. The key is never sent anywhere until
/// the user explicitly triggers note generation with that provider.
#[tauri::command]
pub fn cmd_set_api_key(input: SetApiKeyInput) -> Result<(), String> {
    llm::LlmProvider::from_str(&input.provider)?;
    llm::set_api_key(&input.provider, &input.key)
}

/// Returns true when an API key is stored in the OS keychain for this provider.
#[tauri::command]
pub fn cmd_has_api_key(provider: String) -> bool {
    if provider == "local" { return true; }
    llm::has_api_key(&provider)
}

/// The user's own rough notes for a meeting (the notepad on the note page).
#[tauri::command]
pub fn cmd_get_user_notes(db: State<'_, Database>, session_id: String) -> Result<String, String> {
    crate::storage::get_user_notes(&db, &session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_set_user_notes(
    db: State<'_, Database>,
    session_id: String,
    notes: String,
) -> Result<(), String> {
    crate::storage::set_user_notes(&db, &session_id, &notes).map_err(|e| e.to_string())
}
