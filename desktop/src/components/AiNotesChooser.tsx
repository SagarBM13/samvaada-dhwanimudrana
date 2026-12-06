import { useState } from "react";
import type { AiNotesSetupState } from "../notes/useAiNotesSetup";
import "./AiNotesChooser.css";

interface Props {
  notes: AiNotesSetupState;
  /** Show "Skip for now" (first-run setup). */
  allowSkip?: boolean;
}

/**
 * Lets the user pick how AI notes are made: a free, private model on this
 * computer (downloaded once), or Groq / Gemini with their own API key.
 */
export function AiNotesChooser({ notes, allowSkip }: Props) {
  const { setup, hasKey, error } = notes;
  if (!setup) return null;

  const local = setup.local;
  const sizeGb = (local.model_size_bytes / 1024 ** 3).toFixed(1);
  const model = local.model;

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

      <HostedOption
        kind="groq"
        title="Groq"
        hint="Fast. Free key at console.groq.com"
        service="Groq"
        chosen={setup.provider === "groq"}
        keySaved={hasKey.groq}
        onSave={(k) => notes.saveKey("groq", k)}
        onUse={() => notes.choose("groq")}
      />
      <HostedOption
        kind="gemini"
        title="Google Gemini"
        hint="Free key at aistudio.google.com"
        service="Google"
        chosen={setup.provider === "gemini"}
        keySaved={hasKey.gemini}
        onSave={(k) => notes.saveKey("gemini", k)}
        onUse={() => notes.choose("gemini")}
      />

      {allowSkip && setup.provider === null && (
        <button className="ai-skip" onClick={() => void notes.choose("skipped")}>
          Skip for now — I'll choose when I first make notes
        </button>
      )}
    </div>
  );
}

interface HostedProps {
  kind: "groq" | "gemini";
  title: string;
  hint: string;
  service: string;
  chosen: boolean;
  keySaved: boolean;
  onSave: (key: string) => Promise<void>;
  onUse: () => Promise<void>;
}

function HostedOption({ kind, title, hint, service, chosen, keySaved, onSave, onUse }: HostedProps) {
  const [key, setKey] = useState("");
  const [saving, setSaving] = useState(false);

  const save = async () => {
    if (!key.trim()) return;
    setSaving(true);
    await onSave(key);
    setSaving(false);
    setKey("");
  };

  return (
    <div className={`ai-option ${kind} ${chosen ? "chosen" : ""}`}>
      <div className="ai-option-head">
        <span className="ai-option-title">{title}</span>
        <span className="ai-option-hint">{hint}</span>
      </div>
      <p className="ai-option-desc">
        Your transcript is sent to {service} to make the notes. The key is kept in
        your computer's keychain.
      </p>
      {keySaved && chosen ? (
        <span className="ai-option-done">✓ Ready</span>
      ) : keySaved ? (
        <button className="ai-btn" onClick={() => void onUse()}>
          Use this
        </button>
      ) : (
        <div className="ai-key-row">
          <input
            className="ai-key-input"
            type="password"
            placeholder="Paste API key…"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void save()}
          />
          <button className="ai-btn" disabled={!key.trim() || saving} onClick={() => void save()}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      )}
    </div>
  );
}
