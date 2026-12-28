use std::sync::Arc;
use tauri::State;
use crate::storage::{Database, NoteRow, insert_note, list_notes, insert_job};
use crate::llm::{self, local::LocalAi, prompts};

#[derive(serde::Deserialize)]
pub struct GenerateNotesInput {
    pub session_id: String,
    pub provider:   String,
    /// A notes template id; absent for topic headings.
    #[serde(default)]
    pub template:   Option<String>,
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
    } else if let Some(reason) = llm::ProviderSettings::load(&db, provider).missing() {
        return Err(reason);
    }
    let template = match input.template.as_deref() {
        None => None,
        Some(id) => Some(prompts::template(id).ok_or_else(|| format!("unknown notes template: {id}"))?.id),
    };

    let note_id = insert_note(&db, &input.session_id, &input.provider, template)
        .map_err(|e| e.to_string())?;

    insert_job(&db, &input.session_id, "summarize")
        .map_err(|e| e.to_string())?;

    log::info!(
        "[notes] queued summarize job for session={} provider={} note_id={note_id}",
        input.session_id, input.provider
    );

    Ok(note_id)
}

#[derive(serde::Serialize)]
pub struct TemplateInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub headings: &'static [&'static str],
}

/// Notes templates the user can pick when generating notes.
#[tauri::command]
pub fn cmd_list_note_templates() -> Vec<TemplateInfo> {
    prompts::TEMPLATES
        .iter()
        .map(|t| TemplateInfo { id: t.id, label: t.label, headings: t.headings })
        .collect()
}

/// Saves the user's edit of finished AI notes.
#[tauri::command]
pub fn cmd_update_note(db: State<'_, Database>, note_id: i64, summary_md: String) -> Result<(), String> {
    match crate::storage::update_note_text(&db, note_id, &summary_md) {
        Ok(true) => Ok(()),
        Ok(false) => Err("These notes are still being written or no longer exist.".into()),
        Err(e) => Err(e.to_string()),
    }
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

/// Saves the model and, for Ollama and custom servers, the address to use
/// for a provider. Empty values restore the defaults.
#[tauri::command]
pub fn cmd_set_provider_settings(
    db: State<'_, Database>,
    provider: String,
    model: String,
    base_url: Option<String>,
) -> Result<(), String> {
    let provider = llm::LlmProvider::from_str(&provider)?;
    llm::save_provider_settings(&db, provider, &model, base_url.as_deref())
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
