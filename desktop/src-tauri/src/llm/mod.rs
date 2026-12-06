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

use serde::{Deserialize, Serialize};
use serde_json::json;

const KEYRING_SERVICE: &str = "meeting-recorder";
const CHUNK_WORDS: usize = 1500;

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
    fn chat_completion(&self, messages: Vec<ChatMessage>) -> Result<String, String> {
        let url = format!("{}/chat/completions", self.base_url);
        let body = json!({
            "model": self.model(),
            "messages": messages,
            "response_format": { "type": "json_object" },
            "temperature": 0.3,
        });

        let mut req = self.http
            .post(&url)
            .header("Content-Type", "application/json");

        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let resp = req.json(&body).send()
            .map_err(|e| format!("LLM request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body_text = resp.text().unwrap_or_default();
            return Err(format!("LLM returned HTTP {status}: {body_text}"));
        }

        let json: serde_json::Value = resp.json()
            .map_err(|e| format!("LLM response parse error: {e}"))?;

        let content = json["choices"][0]["message"]["content"]
            .as_str()
            .ok_or("LLM response missing content field")?
            .to_string();

        Ok(content)
    }

    /// Generate structured meeting notes from a transcript.
    /// Uses map-reduce when the transcript exceeds CHUNK_WORDS.
    /// Returns the notes JSON string.
    pub fn generate_notes(&self, transcript: &str) -> Result<String, String> {
        let words: Vec<&str> = transcript.split_whitespace().collect();

        if words.len() <= CHUNK_WORDS {
            self.single_pass_notes(transcript)
        } else {
            self.map_reduce_notes(transcript, &words)
        }
    }

    fn single_pass_notes(&self, transcript: &str) -> Result<String, String> {
        let user_content = prompts::NOTES_USER_TPL
            .replace("{transcript}", transcript);

        let messages = vec![
            ChatMessage { role: "system".into(), content: prompts::NOTES_SYSTEM.into() },
            ChatMessage { role: "user".into(),   content: user_content },
        ];

        let raw = self.chat_completion(messages)?;
        validate_notes_json(&raw)
    }

    fn map_reduce_notes(&self, _transcript: &str, words: &[&str]) -> Result<String, String> {
        let chunks: Vec<String> = words
            .chunks(CHUNK_WORDS)
            .map(|w| w.join(" "))
            .collect();

        log::info!("[llm] map-reduce over {} chunks ({} words total)", chunks.len(), words.len());

        let mut summaries = Vec::with_capacity(chunks.len());
        for (i, chunk) in chunks.iter().enumerate() {
            log::info!("[llm] summarizing chunk {}/{}", i + 1, chunks.len());
            let messages = vec![
                ChatMessage { role: "system".into(), content: prompts::CHUNK_SYSTEM.into() },
                ChatMessage { role: "user".into(),   content: format!("Transcript segment:\n\n{chunk}") },
            ];
            // Plain text summary (not JSON) — combine step produces JSON
            let req = json!({
                "model": self.model(),
                "messages": messages,
                "temperature": 0.3,
            });
            let url = format!("{}/chat/completions", self.base_url);
            let mut r = self.http.post(&url).header("Content-Type", "application/json");
            if let Some(key) = &self.api_key { r = r.bearer_auth(key); }
            let resp = r.json(&req).send()
                .map_err(|e| format!("chunk {i} request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("chunk {i} returned HTTP {}", resp.status()));
            }
            let j: serde_json::Value = resp.json()
                .map_err(|e| format!("chunk {i} parse error: {e}"))?;
            let summary = j["choices"][0]["message"]["content"]
                .as_str()
                .ok_or("missing content in chunk response")?
                .to_string();
            summaries.push(summary);
        }

        let combined = summaries.iter()
            .enumerate()
            .map(|(i, s)| format!("[Segment {}]\n{}", i + 1, s))
            .collect::<Vec<_>>()
            .join("\n\n");

        let user_content = prompts::COMBINE_USER_TPL.replace("{summaries}", &combined);
        let messages = vec![
            ChatMessage { role: "system".into(), content: prompts::COMBINE_SYSTEM.into() },
            ChatMessage { role: "user".into(),   content: user_content },
        ];

        let raw = self.chat_completion(messages)?;
        validate_notes_json(&raw)
    }
}

/// Strip any markdown fences and validate the JSON has required fields.
fn validate_notes_json(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let v: serde_json::Value = serde_json::from_str(cleaned)
        .map_err(|e| format!("LLM returned invalid JSON: {e}\nRaw: {cleaned}"))?;

    if !v["summary"].is_string() {
        return Err(format!("notes JSON missing 'summary' field. Got: {cleaned}"));
    }

    Ok(cleaned.to_string())
}
