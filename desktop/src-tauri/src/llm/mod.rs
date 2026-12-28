//! LLM client — OpenAI-compatible chat completions for AI meeting notes.
//!
//! Providers:
//!   - `local`  → the bundled llama-server sidecar (see `local.rs`)
//!   - `ollama` → an Ollama server on this computer (or one the user names)
//!   - `custom` → any OpenAI-compatible server the user names
//!   - `groq`, `gemini`, `openai`, `claude`, `openrouter` → hosted services,
//!     each with an API key in the keyring
//!
//! Every provider except `local` can use a model the user names instead of
//! its default; `ollama` and `custom` also take a server address.
//!
//! All network calls use `reqwest::blocking` so they can be called from
//! `tokio::task::spawn_blocking` in the job runner.

pub mod local;
pub mod prompts;
pub mod transcript;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::storage::{get_setting, set_setting, Database};

const KEYRING_SERVICE: &str = "meeting-recorder";
/// Transcript words that fit one 8k-token local context with the prompt and a
/// full set of notes; longer meetings are noted per part and then merged.
const SINGLE_PASS_WORDS: usize = 3500;
const SHORT_TRANSCRIPT_CHARS: usize = 200;
const MAX_NOTES_TOKENS: u32 = 1500;
const TEMPERATURE: f64 = 0.3;

/// Everything the notes prompt needs about one meeting.
pub struct NotesInput {
    pub title: String,
    pub date: String,
    pub my_name: String,
    pub participants: Vec<String>,
    pub user_notes: String,
    /// Speaker turns from `transcript::speaker_turns`.
    pub turns: Vec<String>,
    /// Fixed headings for this kind of meeting; `None` lets the model choose.
    pub template: Option<&'static prompts::Template>,
}

/// Heading cap grows with meeting length (4 for short calls, up to 8).
fn max_headings(words: usize) -> usize {
    match words {
        0..=1500 => 4,
        1501..=4000 => 6,
        _ => 8,
    }
}

// ── Provider configuration ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LlmProvider {
    Local,
    Groq,
    Gemini,
    OpenAi,
    Claude,
    OpenRouter,
    Ollama,
    Custom,
}

impl LlmProvider {
    pub const ALL: [Self; 8] = [
        Self::Local, Self::Groq, Self::Gemini, Self::OpenAi,
        Self::Claude, Self::OpenRouter, Self::Ollama, Self::Custom,
    ];

    pub fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| format!("unknown provider: {s}"))
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local      => "local",
            Self::Groq       => "groq",
            Self::Gemini     => "gemini",
            Self::OpenAi     => "openai",
            Self::Claude     => "claude",
            Self::OpenRouter => "openrouter",
            Self::Ollama     => "ollama",
            Self::Custom     => "custom",
        }
    }

    /// Name shown to the person using the app.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Local      => "On this computer",
            Self::Groq       => "Groq",
            Self::Gemini     => "Google Gemini",
            Self::OpenAi     => "OpenAI",
            Self::Claude     => "Claude",
            Self::OpenRouter => "OpenRouter",
            Self::Ollama     => "Ollama",
            Self::Custom     => "Custom server",
        }
    }

    /// OpenAI-compatible base URL; `None` for local, whose port is chosen at
    /// start, and for custom, which has no default.
    pub fn default_base_url(&self) -> Option<&'static str> {
        match self {
            Self::Local      => None,
            Self::Groq       => Some("https://api.groq.com/openai/v1"),
            Self::Gemini     => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            Self::OpenAi     => Some("https://api.openai.com/v1"),
            Self::Claude     => Some("https://api.anthropic.com/v1"),
            Self::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Self::Ollama     => Some("http://localhost:11434/v1"),
            Self::Custom     => None,
        }
    }

    /// Model used unless the user names another. Empty when there is no
    /// sensible default (local picks its own; custom must be told).
    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Local      => "",
            Self::Groq       => "llama-3.1-8b-instant",
            Self::Gemini     => "gemini-2.0-flash",
            Self::OpenAi     => "gpt-4.1-mini",
            Self::Claude     => "claude-haiku-5-5",
            Self::OpenRouter => "openai/gpt-4.1-mini",
            Self::Ollama     => "llama3.2",
            Self::Custom     => "",
        }
    }

    /// Hosted services that refuse requests without an API key.
    pub fn needs_key(&self) -> bool {
        matches!(self, Self::Groq | Self::Gemini | Self::OpenAi | Self::Claude | Self::OpenRouter)
    }

    /// Providers whose server address the user can change.
    pub fn base_url_editable(&self) -> bool {
        matches!(self, Self::Ollama | Self::Custom)
    }

    /// Servers that may run on this computer, which can take minutes per
    /// request on slower machines.
    fn may_be_local(&self) -> bool {
        matches!(self, Self::Local | Self::Ollama | Self::Custom)
    }
}

fn model_key(provider: LlmProvider) -> String {
    format!("ai.provider.{}.model", provider.as_str())
}

fn base_url_key(provider: LlmProvider) -> String {
    format!("ai.provider.{}.base_url", provider.as_str())
}

/// Model and server address the user set for a provider, with defaults
/// filled in. `base_url` is `None` when none is known (custom, not set yet).
#[derive(Debug, Clone, Serialize)]
pub struct ProviderSettings {
    pub id: &'static str,
    pub label: &'static str,
    pub model: String,
    pub default_model: &'static str,
    pub base_url: Option<String>,
    pub base_url_editable: bool,
    pub needs_key: bool,
    pub has_key: bool,
}

impl ProviderSettings {
    pub fn load(db: &Database, provider: LlmProvider) -> Self {
        let saved = |key: String| {
            get_setting(db, &key).ok().flatten().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
        };
        let base_url = provider
            .base_url_editable()
            .then(|| saved(base_url_key(provider)))
            .flatten()
            .or_else(|| provider.default_base_url().map(str::to_string));
        ProviderSettings {
            id: provider.as_str(),
            label: provider.label(),
            model: saved(model_key(provider)).unwrap_or_else(|| provider.default_model().to_string()),
            default_model: provider.default_model(),
            base_url,
            base_url_editable: provider.base_url_editable(),
            needs_key: provider.needs_key(),
            has_key: provider != LlmProvider::Local && has_api_key(provider.as_str()),
        }
    }

    /// Why notes cannot be made with this provider yet, for the person using
    /// the app; `None` when it can be used. Not for `local`.
    pub fn missing(&self) -> Option<String> {
        if self.needs_key && !self.has_key {
            return Some(format!("No API key saved for {}. Add one in Settings → AI Notes.", self.label));
        }
        if self.base_url.is_none() {
            return Some(format!("Add the server address for {} in Settings → AI Notes.", self.label));
        }
        if self.model.is_empty() {
            return Some(format!("Name the model to use with {} in Settings → AI Notes.", self.label));
        }
        None
    }
}

/// Saves the model and server address for a provider. Empty values restore
/// the defaults. Addresses must be http(s) URLs.
pub fn save_provider_settings(
    db: &Database,
    provider: LlmProvider,
    model: &str,
    base_url: Option<&str>,
) -> Result<(), String> {
    if provider == LlmProvider::Local {
        return Err("The model on this computer is chosen under On this computer.".into());
    }
    let model = model.trim();
    set_setting(db, &model_key(provider), (!model.is_empty()).then_some(model)).map_err(|e| e.to_string())?;
    if provider.base_url_editable() {
        let url = base_url.map(|u| u.trim().trim_end_matches('/')).filter(|u| !u.is_empty());
        if let Some(u) = url {
            let parsed = reqwest::Url::parse(u).map_err(|_| format!("\"{u}\" is not a web address."))?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err("The server address must start with http:// or https://.".into());
            }
        }
        set_setting(db, &base_url_key(provider), url).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ── Keyring helpers ───────────────────────────────────────────────────────────

pub fn set_api_key(provider: &str, key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &format!("{provider}_api_key"))
        .map_err(|e| e.to_string())?;
    entry.set_password(key).map_err(|e| e.to_string())
}

pub fn get_api_key(provider: &str) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &format!("{provider}_api_key")).ok()?;
    entry.get_password().ok()
}

pub fn has_api_key(provider: &str) -> bool {
    get_api_key(provider).is_some()
}

// ── Client ────────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize)]
struct ChatMessage {
    role:    String,
    content: String,
}

pub struct LlmClient {
    base_url:  String,
    model:     String,
    api_key:   Option<String>,
    http:      reqwest::blocking::Client,
}

impl LlmClient {
    fn new(provider: LlmProvider, base_url: String, model: String, api_key: Option<String>) -> Self {
        let timeout_secs = if provider.may_be_local() { 600 } else { 120 };
        let http = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()
            .expect("reqwest blocking client");
        Self { base_url, model, api_key, http }
    }

    /// Client for the bundled local server running at `base_url`.
    pub fn local(base_url: &str, model_id: &str) -> Self {
        Self::new(LlmProvider::Local, base_url.to_string(), model_id.to_string(), None)
    }

    /// Client for any provider but `local`, with the user's model and server
    /// address and the API key from the keychain.
    pub fn configured(db: &Database, provider: LlmProvider) -> Result<Self, String> {
        if provider == LlmProvider::Local {
            return Err("the local provider runs its own server; use LlmClient::local".into());
        }
        let settings = ProviderSettings::load(db, provider);
        if let Some(reason) = settings.missing() {
            return Err(reason);
        }
        let base_url = settings.base_url.unwrap_or_default();
        Ok(Self::new(provider, base_url, settings.model, get_api_key(provider.as_str())))
    }

    fn model(&self) -> &str {
        &self.model
    }

    pub fn model_id(&self) -> String {
        self.model.clone()
    }

    /// Single blocking chat completion. Returns the assistant reply text.
    fn chat_completion(&self, system: String, user: String) -> Result<String, String> {
        let url = format!("{}/chat/completions", self.base_url);
        let messages = vec![
            ChatMessage { role: "system".into(), content: system },
            ChatMessage { role: "user".into(), content: user },
        ];
        let body = json!({
            "model": self.model(),
            "messages": messages,
            "temperature": TEMPERATURE,
            "max_tokens": MAX_NOTES_TOKENS,
        });

        let mut req = self.http.post(&url).header("Content-Type", "application/json");
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let resp = req
            .json(&body)
            .send()
            .map_err(|e| format!("Couldn't reach the AI at {}. Check that it is running and the address is right. ({e})", self.base_url))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body_text = resp.text().unwrap_or_default();
            return Err(format!("LLM returned HTTP {status}: {body_text}"));
        }

        let json: serde_json::Value =
            resp.json().map_err(|e| format!("LLM response parse error: {e}"))?;
        json["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "LLM response missing content field".to_string())
    }

    /// Markdown meeting notes. Meetings that do not fit one local context are
    /// noted part by part, then merged with the same rules.
    pub fn generate_notes(&self, input: &NotesInput) -> Result<String, String> {
        let transcript_words: usize = input.turns.iter().map(|t| t.split_whitespace().count()).sum();
        let transcript_chars: usize = input.turns.iter().map(String::len).sum();
        let ctx = prompts::PromptContext {
            max_headings: max_headings(transcript_words),
            my_name: &input.my_name,
            has_user_notes: !input.user_notes.trim().is_empty(),
            is_short_transcript: transcript_chars < SHORT_TRANSCRIPT_CHARS,
            template: input.template,
        };
        let header = prompts::meeting_header(
            &input.title,
            &input.date,
            &input.participants.join(", "),
            &input.user_notes,
        );

        let chunks = transcript::chunk_turns(&input.turns, SINGLE_PASS_WORDS);
        if chunks.len() <= 1 {
            let raw = self.chat_completion(
                prompts::notes_system(&ctx),
                prompts::notes_user(&header, chunks.first().map(String::as_str).unwrap_or("")),
            )?;
            return clean_notes(&raw);
        }

        log::info!("[llm] notes over {} parts ({transcript_words} words)", chunks.len());
        let mut partial = Vec::with_capacity(chunks.len());
        for (i, chunk) in chunks.iter().enumerate() {
            log::info!("[llm] noting part {}/{}", i + 1, chunks.len());
            let raw = self.chat_completion(
                prompts::chunk_system(&ctx, i + 1, chunks.len()),
                prompts::chunk_user(&header, chunk),
            )?;
            partial.push(clean_notes(&raw)?);
        }
        let raw = self.chat_completion(
            prompts::merge_system(&ctx),
            prompts::merge_user(&header, &partial),
        )?;
        clean_notes(&raw)
    }
}

/// Drops code fences and any chatter before the first heading or bullet.
fn clean_notes(raw: &str) -> Result<String, String> {
    let body: Vec<&str> = raw
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .skip_while(|l| {
            let t = l.trim_start();
            !(t.starts_with('#') || t.starts_with("- ") || t.starts_with("* "))
        })
        .collect();
    let notes = body.join("\n").trim().to_string();
    if notes.is_empty() {
        return Err(format!("The model returned no notes. Raw reply: {}", raw.trim()));
    }
    Ok(notes)
}

#[cfg(test)]
mod notes_tests {
    use super::*;

    #[test]
    fn clean_notes_strips_preamble_and_fences() {
        let raw = "Sure! Here are your notes:\n```markdown\n### Launch\n- Beta in 40 workspaces\n```\n";
        assert_eq!(clean_notes(raw).unwrap(), "### Launch\n- Beta in 40 workspaces");
    }

    #[test]
    fn clean_notes_rejects_empty_reply() {
        assert!(clean_notes("I could not find anything.").is_err());
    }

    /// Writes notes for a meeting described in JSON (the `NotesInput` fields)
    /// with a running OpenAI-compatible server, printing time and notes:
    /// `NOTES_INPUT=<meeting.json> LLM_BASE_URL=http://127.0.0.1:<port>/v1
    ///  cargo test --lib -- --ignored notes_from_running_server --nocapture`
    #[test]
    #[ignore = "needs a running local model server and a meeting JSON file"]
    fn notes_from_running_server() {
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(std::env::var("NOTES_INPUT").expect("NOTES_INPUT")).unwrap(),
        )
        .unwrap();
        let text = |key: &str| json[key].as_str().unwrap_or_default().to_string();
        let list = |key: &str| -> Vec<String> {
            json[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
        };
        let input = NotesInput {
            title: text("title"),
            date: text("date"),
            my_name: text("my_name"),
            participants: list("participants"),
            user_notes: text("user_notes"),
            turns: list("turns"),
            template: std::env::var("NOTES_TEMPLATE").ok().and_then(|t| prompts::template(&t)),
        };
        let client = LlmClient::local(&std::env::var("LLM_BASE_URL").expect("LLM_BASE_URL"), "local");
        let started = std::time::Instant::now();
        let notes = client.generate_notes(&input).unwrap();
        println!("NOTES ({:.1}s)\n{notes}", started.elapsed().as_secs_f64());
    }

    #[test]
    fn heading_cap_grows_with_length() {
        assert_eq!(max_headings(300), 4);
        assert_eq!(max_headings(3000), 6);
        assert_eq!(max_headings(9000), 8);
    }
}
