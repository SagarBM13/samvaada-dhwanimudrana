//! LLM client — OpenAI-compatible chat completions for AI meeting notes.
//!
//! Supports three providers:
//!   - `local`  → the bundled llama-server sidecar (see `local.rs`)
//!   - `groq`   → Groq cloud (fast inference, requires API key in keyring)
//!   - `gemini` → Google Gemini (requires API key in keyring)
//!
//! All network calls use `reqwest::blocking` so they can be called from
//! `tokio::task::spawn_blocking` in the job runner.

pub mod local;
pub mod prompts;
pub mod transcript;

use serde::{Deserialize, Serialize};
use serde_json::json;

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

#[derive(Debug, Clone, PartialEq)]
pub enum LlmProvider {
    Local,
    Groq,
    Gemini,
}

impl LlmProvider {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "local"  => Ok(Self::Local),
            "groq"   => Ok(Self::Groq),
            "gemini" => Ok(Self::Gemini),
            other    => Err(format!("unknown provider: {other}")),
        }
    }

    /// Hosted API base URL; `None` for local, whose port is chosen at start.
    fn hosted_base_url(&self) -> Option<&'static str> {
        match self {
            Self::Local  => None,
            Self::Groq   => Some("https://api.groq.com/openai/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
        }
    }

    fn default_model(&self) -> &'static str {
        match self {
            Self::Local  => local::MODEL_ID,
            Self::Groq   => "llama-3.1-8b-instant",
            Self::Gemini => "gemini-2.0-flash",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local  => "local",
            Self::Groq   => "groq",
            Self::Gemini => "gemini",
        }
    }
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
    provider:  LlmProvider,
    base_url:  String,
    api_key:   Option<String>,
    http:      reqwest::blocking::Client,
}

impl LlmClient {
    fn new(provider: LlmProvider, base_url: String, api_key: Option<String>) -> Self {
        // Local models on slower machines can take minutes per request.
        let timeout_secs = if provider == LlmProvider::Local { 600 } else { 120 };
        let http = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()
            .expect("reqwest blocking client");
        Self { provider, base_url, api_key, http }
    }

    /// Client for the bundled local server running at `base_url`.
    pub fn local(base_url: &str) -> Self {
        Self::new(LlmProvider::Local, base_url.to_string(), None)
    }

    /// Client for a hosted provider, loading its API key from the keychain.
    pub fn hosted(provider: LlmProvider) -> Result<Self, String> {
        let base_url = provider
            .hosted_base_url()
            .ok_or("the local provider is not hosted; use LlmClient::local")?;
        let api_key = get_api_key(provider.as_str()).ok_or_else(|| {
            format!("No API key saved for {}. Add one in Settings → AI Notes.", provider.as_str())
        })?;
        Ok(Self::new(provider, base_url.to_string(), Some(api_key)))
    }

    fn model(&self) -> &str {
        self.provider.default_model()
    }

    pub fn model_id(&self) -> String {
        self.provider.default_model().to_string()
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

        let resp = req.json(&body).send().map_err(|e| format!("LLM request failed: {e}"))?;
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

    #[test]
    fn heading_cap_grows_with_length() {
        assert_eq!(max_headings(300), 4);
        assert_eq!(max_headings(3000), 6);
        assert_eq!(max_headings(9000), 8);
    }
}
