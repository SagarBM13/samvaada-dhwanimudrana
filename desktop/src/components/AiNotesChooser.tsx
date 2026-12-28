import { useEffect, useState } from "react";
import { providerReady, type AiNotesSetupState } from "../notes/useAiNotesSetup";
import type { LocalModelVariant, ProviderSettings, RemoteProvider } from "../types";
import "./AiNotesChooser.css";

interface Props {
  notes: AiNotesSetupState;
  /** Show "Skip for now" (first-run setup). */
  allowSkip?: boolean;
}

const MORE: RemoteProvider[] = ["openai", "claude", "openrouter", "ollama", "custom"];

const HINT: Record<RemoteProvider, string> = {
  groq: "Fast. Free key at console.groq.com",
  gemini: "Free key at aistudio.google.com",
  openai: "Key at platform.openai.com",
  claude: "Key at platform.claude.com",
  openrouter: "One key for many models, at openrouter.ai",
  ollama: "Free. Needs Ollama installed",
  custom: "LM Studio, a company server, or any OpenAI-compatible server",
};

const SERVICE: Partial<Record<RemoteProvider, string>> = {
  groq: "Groq",
  gemini: "Google",
  openai: "OpenAI",
  claude: "Anthropic",
  openrouter: "OpenRouter",
};

const VARIANT_LABEL: Record<LocalModelVariant, string> = { standard: "Standard", light: "Light" };

const gb = (bytes: number) => (bytes / 1024 ** 3).toFixed(1);

/**
 * Lets the user pick how AI notes are made: a free, private model on this
 * computer (downloaded once), a hosted service with their own API key, or an
 * Ollama or other OpenAI-compatible server.
 */
export function AiNotesChooser({ notes, allowSkip }: Props) {
  const { setup, error } = notes;
  const chosenIsMore = !!setup?.provider && (MORE as string[]).includes(setup.provider);
  const [showMore, setShowMore] = useState(chosenIsMore);
  useEffect(() => {
    if (chosenIsMore) setShowMore(true);
  }, [chosenIsMore]);
  if (!setup) return null;

  const local = setup.local;
  const sizeGb = gb(local.model_size_bytes);
  const model = local.model;
  const option = (id: RemoteProvider) => {
    const p = notes.provider(id);
    return (
      p && (
        <ProviderOption
          key={id}
          settings={p}
          hint={HINT[id]}
          chosen={setup.provider === id}
          onSaveKey={(k) => notes.saveKey(id, k)}
          onSaveSettings={(m, u) => notes.saveSettings(id, m, u)}
          onUse={() => notes.choose(id)}
        />
      )
    );
  };

  return (
    <div className="ai-chooser">
      {error && <div className="ai-chooser-error">{error}</div>}

      {local.server_bundled && (
        <div className={`ai-option local ${setup.provider === "local" ? "chosen" : ""}`}>
          <div className="ai-option-head">
            <span className="ai-option-title">On this computer</span>
            <span className="ai-option-tag">Free · Private</span>
          </div>
          <p className="ai-option-desc">
            Your transcript never leaves this computer. Needs a one-time {sizeGb}{" "}
            GB download.
          </p>
          <div className="ai-variants" role="radiogroup" aria-label="Model on this computer">
            {local.options.map((o) => (
              <button
                key={o.variant}
                role="radio"
                aria-checked={local.variant === o.variant}
                className={`ai-variant ${local.variant === o.variant ? "is-on" : ""}`}
                disabled={model.state === "downloading"}
                onClick={() => void notes.chooseLocalModel(o.variant)}
              >
                {VARIANT_LABEL[o.variant]} · {gb(o.size_bytes)} GB
                {o.variant === local.recommended && <span className="ai-variant__note">best for this computer</span>}
              </button>
            ))}
          </div>
          {local.variant === "light" && (
            <p className="ai-option-desc">Light works on computers with less memory. Its notes are a little less exact.</p>
          )}
          <p className="ai-option-licence">
            {local.variant === "light"
              ? "Light uses Qwen 3.5 2B, under the Apache 2.0 licence."
              : "Standard uses Google's Gemma 3. Gemma is provided under and subject to the Gemma Terms of Use found at ai.google.dev/gemma/terms."}
          </p>
          {model.state === "ready" ? (
            setup.provider === "local" ? (
              <span className="ai-option-done">✓ Ready</span>
            ) : (
              <button className="ai-btn" onClick={() => void notes.choose("local")}>
                Use this
              </button>
            )
          ) : model.state === "downloading" ? (
            <div className="ai-progress-wrap">
              <div className="ai-progress">
                <div className="ai-progress-bar" style={{ width: `${model.percent}%` }} />
              </div>
              <span className="ai-progress-label">
                Downloading… {model.percent}% — you can keep using the app
              </span>
            </div>
          ) : (
            <button className="ai-btn" onClick={() => void notes.chooseLocal()}>
              {model.state === "failed" ? "Try download again" : `Download (${sizeGb} GB)`}
            </button>
          )}
        </div>
      )}

      {option("groq")}
      {option("gemini")}

      <button className="ai-more" aria-expanded={showMore} onClick={() => setShowMore((s) => !s)}>
        {showMore ? "Fewer providers" : "More providers: OpenAI, Claude, OpenRouter, Ollama, custom"}
      </button>
      {showMore && MORE.map(option)}

      {allowSkip && setup.provider === null && (
        <button className="ai-skip" onClick={() => void notes.choose("skipped")}>
          Skip for now — I'll choose when I first make notes
        </button>
      )}
    </div>
  );
}

interface ProviderProps {
  settings: ProviderSettings;
  hint: string;
  chosen: boolean;
  onSaveKey: (key: string) => Promise<void>;
  onSaveSettings: (model: string, baseUrl: string | null) => Promise<boolean>;
  onUse: () => Promise<void>;
}

function privacyText(p: ProviderSettings): string {
  const service = SERVICE[p.id];
  if (service) return `Your transcript is sent to ${service} to make the notes. The key is kept in your computer's keychain.`;
  if (p.id === "ollama")
    return "Your transcript is sent to the Ollama server at the address below. When that is this computer, it never leaves it.";
  return "Your transcript is sent to the server at the address below. A key, if the server needs one, is kept in your computer's keychain.";
}

function ProviderOption({ settings: p, hint, chosen, onSaveKey, onSaveSettings, onUse }: ProviderProps) {
  const [key, setKey] = useState("");
  const [saving, setSaving] = useState(false);
  const needsSetup = (p.base_url_editable && !p.base_url) || !p.model.trim();
  const [editing, setEditing] = useState(needsSetup);
  const [model, setModel] = useState(p.model);
  const [address, setAddress] = useState(p.base_url ?? "");
  useEffect(() => {
    setModel(p.model);
    setAddress(p.base_url ?? "");
  }, [p.model, p.base_url]);

  const saveKey = async () => {
    if (!key.trim()) return;
    setSaving(true);
    await onSaveKey(key);
    setSaving(false);
    setKey("");
  };

  const saveSettings = async () => {
    setSaving(true);
    const ok = await onSaveSettings(model, p.base_url_editable ? address : null);
    if (ok && key.trim()) await onSaveKey(key);
    setSaving(false);
    if (ok) {
      setKey("");
      setEditing(false);
    }
  };

  const ready = providerReady(p);
  const askKey = p.needs_key && !p.has_key;

  return (
    <div className={`ai-option ${p.id} ${chosen ? "chosen" : ""}`}>
      <div className="ai-option-head">
        <span className="ai-option-title">{p.label}</span>
        <span className="ai-option-hint">{hint}</span>
      </div>
      <p className="ai-option-desc">{privacyText(p)}</p>

      {editing ? (
        <div className="ai-config">
          {p.base_url_editable && (
            <label className="ai-field">
              <span>Server address</span>
              <input
                className="ai-key-input"
                placeholder={p.id === "ollama" ? "http://localhost:11434/v1" : "http://localhost:1234/v1"}
                value={address}
                onChange={(e) => setAddress(e.target.value)}
              />
            </label>
          )}
          <label className="ai-field">
            <span>Model</span>
            <input
              className="ai-key-input"
              placeholder={p.default_model || "Model name"}
              value={model}
              onChange={(e) => setModel(e.target.value)}
            />
          </label>
          {p.id === "custom" && (
            <label className="ai-field">
              <span>API key (optional)</span>
              <input className="ai-key-input" type="password" value={key} onChange={(e) => setKey(e.target.value)} />
            </label>
          )}
          <div className="ai-config__actions">
            <button className="ai-btn" disabled={saving} onClick={() => void saveSettings()}>
              {saving ? "Saving…" : "Save"}
            </button>
            {!needsSetup && (
              <button className="ai-link" onClick={() => setEditing(false)}>
                Cancel
              </button>
            )}
          </div>
        </div>
      ) : (
        <p className="ai-model-line">
          {p.base_url_editable && <>{p.base_url} · </>}
          {p.model}
          <button className="ai-link" onClick={() => setEditing(true)}>
            Change
          </button>
        </p>
      )}

      {askKey ? (
        <div className="ai-key-row">
          <input
            className="ai-key-input"
            type="password"
            placeholder="Paste API key…"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void saveKey()}
          />
          <button className="ai-btn" disabled={!key.trim() || saving} onClick={() => void saveKey()}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      ) : ready && chosen ? (
        <span className="ai-option-done">✓ Ready</span>
      ) : ready && !editing ? (
        <button className="ai-btn" onClick={() => void onUse()}>
          Use this
        </button>
      ) : null}
    </div>
  );
}
