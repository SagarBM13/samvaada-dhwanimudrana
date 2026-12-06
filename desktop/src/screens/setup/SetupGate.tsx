import { useEffect, useRef } from "react";
import { useSetup } from "./useSetup";
import { useAiNotesSetup } from "../../notes/useAiNotesSetup";
import { AiNotesChooser } from "../../components/AiNotesChooser";
import "./SetupGate.css";

interface Props {
  onComplete: () => void;
}

export function SetupGate({ onComplete }: Props) {
  const {
    mic,
    micMessage,
    sysAudio,
    sysAudioMessage,
    model,
    modelProgress,
    modelError,
    modelSizeBytes,
    isReady,
    requestMicPermission,
    recheckPermissions,
    openSysAudioSettings,
    openMicPermissionSettings,
    retryModelLoad,
    downloadModel,
  } = useSetup();
  const modelSizeMb = modelSizeBytes ? Math.round(modelSizeBytes / 1024 ** 2) : null;
  const aiNotes = useAiNotesSetup();
  // Until loaded, treat as "already chosen" so returning users aren't held here.
  const aiNotesChosen = aiNotes.setup ? aiNotes.setup.provider !== null : true;

  const mountTimeRef = useRef(Date.now());

  // Auto-advance silently if everything was already set up (cached model + granted mic)
  // and the AI notes question has been answered. If it takes more than 2s we stay on
  // this screen so the user can see progress.
  useEffect(() => {
    if (!isReady || !aiNotes.setup || !aiNotesChosen) return;
    const elapsed = Date.now() - mountTimeRef.current;
    if (elapsed < 2000) {
      onComplete();
    }
  }, [isReady, aiNotes.setup, aiNotesChosen, onComplete]);

  const finish = () => {
    // Continuing without a choice counts as "skip"; we ask again on first notes.
    if (!aiNotesChosen) void aiNotes.choose("skipped");
    onComplete();
  };

  const micIcon = () => {
    if (mic === "granted") return <span>✓</span>;
    if (mic === "denied" || mic === "no_device") return <span>✕</span>;
    return <span className="setup-spinner" />;
  };

  const micClass = () => {
    if (mic === "granted") return "ok";
    if (mic === "denied" || mic === "no_device") return "error";
    if (mic === "requesting") return "loading";
    return "pending";
  };

  const micDesc = () => {
    if (mic === "granted")
      return micMessage || "Access granted — ready to capture your voice.";
    if (mic === "no_device")
      return (
        micMessage || "No microphone device found. Connect a mic and restart."
      );
    if (mic === "denied")
      return (
        micMessage ||
        "Access denied. Open System Settings → Privacy & Security → Microphone, then click Re-check."
      );
    if (mic === "requesting")
      return "Requesting access — approve the dialog that appeared…";
    return "Checking microphone access…";
  };

  const modelIcon = () => {
    if (model === "ready") return <span>✓</span>;
    if (model === "error") return <span>✕</span>;
    if (model === "needs_download") return <span>↓</span>;
    return <span className="setup-spinner" />;
  };

  const modelClass = () => {
    if (model === "ready") return "ok";
    if (model === "error") return "error";
    if (model === "needs_download") return "pending";
    return "loading";
  };

  const modelDesc = () => {
    if (model === "ready")
      return "Whisper model ready — fully offline transcription enabled.";
    if (model === "error")
      return `Failed to load: ${modelError ?? "unknown error"}`;
    if (model === "needs_download")
      return `Turns speech into text on this computer. One-time ${
        modelSizeMb ? `${modelSizeMb} MB ` : ""
      }download — after that, recording works fully offline.`;
    if (model === "checking") return "Checking…";
    if (modelProgress !== null && modelProgress < 100)
      return `Downloading… ${modelProgress}%`;
    if (modelProgress === 100) return "Loading model into memory…";
    return "Preparing model…";
  };

  const sysIcon = () => {
    if (sysAudio === "granted") return <span>✓</span>;
    if (sysAudio === "unsupported") return <span>—</span>;
    if (sysAudio === "denied") return <span>!</span>;
    return <span className="setup-spinner" />;
  };

  const sysClass = () => {
    if (sysAudio === "granted") return "ok";
    if (sysAudio === "unsupported") return "muted";
    if (sysAudio === "denied") return "warn";
    return "loading";
  };

  const sysDesc = () => {
    if (sysAudio === "granted")
      return "System audio access granted — meeting audio will be captured.";
    if (sysAudio === "unsupported") return "Not required on this platform.";
    if (sysAudio === "denied")
      return (
        sysAudioMessage ||
        "Grant access in the dialog that appeared, then click Re-check."
      );
    return "Requesting system audio access…";
  };

  return (
    <div className="setup-gate">
      <div className="setup-header">
        <span className="setup-logo">🎙</span>
        <h1 className="setup-title">Meeting Recorder</h1>
        <p className="setup-subtitle">
          Complete setup before your first recording
        </p>
      </div>

      <div className="setup-card">
        {/* Microphone */}
        <div className="setup-row">
          <div className={`setup-icon-wrap ${micClass()}`}>{micIcon()}</div>
          <div className="setup-row-content">
            <div className="setup-row-title">
              Microphone
              <span className="setup-badge required">Required</span>
            </div>
            <div className="setup-row-desc">{micDesc()}</div>
          </div>
          <div className="setup-row-action">
            {mic === "prompt" && (
              <button
                className="setup-btn"
                onClick={() => void requestMicPermission()}
              >
                Grant Access
              </button>
            )}
            {mic === "denied" && (
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                <button
                  className="setup-btn"
                  onClick={() => void recheckPermissions()}
                >
                  Re-check
                </button>
                <button
                  className="setup-btn secondary"
                  onClick={() => void openMicPermissionSettings()}
                >
                  Open Settings
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="setup-divider" />

        {/* Whisper model */}
        <div className="setup-row">
          <div className={`setup-icon-wrap ${modelClass()}`}>{modelIcon()}</div>
          <div className="setup-row-content">
            <div className="setup-row-title">
              Whisper AI Model
              <span className="setup-badge required">Required</span>
            </div>
            <div className="setup-row-desc">{modelDesc()}</div>
            {model === "loading" && (
              <div className="setup-progress">
                <div
                  className={`setup-progress-bar ${modelProgress === null ? "indeterminate" : ""}`}
                  style={{
                    width: modelProgress !== null ? `${modelProgress}%` : "30%",
                  }}
                />
              </div>
            )}
          </div>
          <div className="setup-row-action">
            {model === "needs_download" && (
              <button className="setup-btn" onClick={downloadModel}>
                Download{modelSizeMb ? ` (${modelSizeMb} MB)` : ""}
              </button>
            )}
            {model === "error" && (
              <button className="setup-btn" onClick={retryModelLoad}>
                Retry
              </button>
            )}
          </div>
        </div>

        <div className="setup-divider" />

        {/* System audio */}
        <div className="setup-row">
          <div className={`setup-icon-wrap ${sysClass()}`}>{sysIcon()}</div>
          <div className="setup-row-content">
            <div className="setup-row-title">
              System Audio
              <span className="setup-badge optional">Optional</span>
            </div>
            <div className="setup-row-desc">{sysDesc()}</div>
          </div>
          <div className="setup-row-action">
            {sysAudio === "denied" && (
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                <button
                  className="setup-btn"
                  onClick={() => void recheckPermissions()}
                >
                  Re-check
                </button>
                <button
                  className="setup-btn secondary"
                  onClick={() => void openSysAudioSettings()}
                >
                  Open Settings
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <div className="setup-card setup-ai-card">
        <div className="setup-row-title">
          AI Notes
          <span className="setup-badge optional">Optional</span>
        </div>
        <div className="setup-row-desc">
          Summaries, decisions and action items after each meeting. Choose how
          they are made — you can change this later in Settings.
        </div>
        <AiNotesChooser notes={aiNotes} allowSkip />
      </div>

      <button
        className="setup-continue-btn"
        disabled={!isReady}
        onClick={finish}
      >
        {isReady ? "Start Recording →" : "Waiting for required setup…"}
      </button>
    </div>
  );
}
