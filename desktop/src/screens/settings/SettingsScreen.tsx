import { useEffect, useState } from "react";
import type {
  AudioDevice,
  SpeakerSettings,
  SpeakerSnapshot,
  StorageStats,
} from "../../types";
import * as ipc from "../../storage/ipc";
import { useAiNotesSetup } from "../../notes/useAiNotesSetup";
import { AiNotesChooser } from "../../components/AiNotesChooser";
import { getVersion } from "@tauri-apps/api/app";
import { useAppUpdate } from "../../update/UpdateProvider";
import "./SettingsScreen.css";

const LANGUAGE_OPTIONS: [ipc.TranscriptionLanguage, string][] = [
  ["en", "English"],
  ["hi", "Hindi"],
  ["kn", "Kannada"],
];

export function SettingsScreen() {
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [loadingDevices, setLoading] = useState(false);
  const [model, setModel] = useState("");
  const [whisperInstalled, setWhisperInstalled] = useState<boolean | null>(null);
  const [languages, setLanguages] = useState<ipc.TranscriptionLanguage[] | null>(null);
  const [microphone, setMicrophoneState] = useState<string | null>(null);

  useEffect(() => {
    void ipc.sttModelStatus().then((st) => {
      setModel(st.model_id);
      setWhisperInstalled(st.installed);
    });
    void ipc.getTranscriptionLanguages().then(setLanguages).catch(() => setLanguages(["en"]));
    void ipc.getMicrophone().then(setMicrophoneState).catch(() => {});
  }, []);

  const chooseMicrophone = (name: string | null) => {
    const prev = microphone;
    setMicrophoneState(name);
    ipc.setMicrophone(name).catch(() => setMicrophoneState(prev));
  };

  const toggleLanguage = (code: ipc.TranscriptionLanguage) => {
    if (!languages) return;
    const next = languages.includes(code) ? languages.filter((l) => l !== code) : [...languages, code];
    if (next.length === 0) return;
    const prev = languages;
    setLanguages(next);
    ipc.setTranscriptionLanguages(next).catch(() => setLanguages(prev));
  };

  const refreshDevices = async () => {
    setLoading(true);
    try {
      setDevices(await ipc.listAudioDevices());
    } catch (e) {
      console.error("Failed to list devices:", e);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void refreshDevices();
  }, []);

  const micDevices = devices.filter((d) => d.source === "microphone");
  const defaultMic = micDevices.find((d) => d.is_default);
  const sysDevices = devices.filter((d) => d.source === "system_audio");

  return (
    <div className="settings-screen">
      <h2 className="settings-title">Settings</h2>

      <section className="settings-section">
        <h3 className="settings-section-title">Audio Devices</h3>
        <button
          className="settings-btn"
          onClick={() => void refreshDevices()}
          disabled={loadingDevices}
        >
          {loadingDevices ? "Loading…" : "Refresh Devices"}
        </button>

        <div className="device-group">
          <div className="device-group-label">Microphone</div>
          {micDevices.length === 0 ? (
            <div className="device-empty">No microphone devices found.</div>
          ) : (
            <>
              <select
                className="settings-select"
                value={microphone ?? ""}
                onChange={(e) => chooseMicrophone(e.target.value || null)}
                aria-label="Microphone"
              >
                <option value="">
                  System default{defaultMic ? ` (${defaultMic.name})` : ""}
                </option>
                {micDevices.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                  </option>
                ))}
                {microphone && !micDevices.some((d) => d.id === microphone) && (
                  <option value={microphone}>{microphone} (not connected)</option>
                )}
              </select>
              {microphone && !micDevices.some((d) => d.id === microphone) && (
                <div className="settings-desc">
                  This microphone isn't connected, so recordings use the system default until it is.
                </div>
              )}
            </>
          )}
        </div>

        <div className="device-group">
          <div className="device-group-label">System Audio</div>
          {sysDevices.length === 0 && (
            <div className="device-empty">
              System audio capture not available.
            </div>
          )}
          {sysDevices.map((d) => (
            <div
              key={d.id}
              className={`device-item ${d.is_default ? "default" : ""}`}
            >
              {d.name}
              {d.is_default && <span className="default-badge">Default</span>}
            </div>
          ))}
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">Transcription Model</h3>
        <p className="settings-desc">
          Downloaded on first use from HuggingFace. After download, works fully
          offline.
        </p>
        <div className="settings-field">
          <span className="settings-label">Languages spoken in your meetings</span>
          <div className="settings-checks">
            {LANGUAGE_OPTIONS.map(([code, name]) => (
              <label key={code} className="settings-check">
                <input
                  type="checkbox"
                  checked={languages?.includes(code) ?? false}
                  disabled={!languages || (languages.length === 1 && languages[0] === code)}
                  onChange={() => toggleLanguage(code)}
                />
                {name}
              </label>
            ))}
          </div>
          <span className="settings-desc">
            Each sentence is written in whichever of these it sounds like. Untick languages you never use for
            better accuracy.
          </span>
        </div>
        <div className="settings-field">
          <label className="settings-label">Active model</label>
          <code className="settings-code">{model}</code>
        </div>
        <div className="settings-field">
          <label className="settings-label">Status</label>
          {whisperInstalled === null ? null : whisperInstalled ? (
            <span className="api-key-set-badge">✓ Downloaded — works offline</span>
          ) : (
            <span className="settings-desc">
              Not downloaded yet — it downloads when setup asks.
            </span>
          )}
        </div>
      </section>

      <SpeakerNamesSection />

      <AiNotesSection />

      <StorageSection />

      <UpdatesSection />

      <section className="settings-section">
        <h3 className="settings-section-title">Platform Information</h3>
        <PlatformInfo />
      </section>
    </div>
  );
}

// ── App updates ───────────────────────────────────────────────────────────────

function UpdatesSection() {
  const { phase, blockedByRecording, checkNow, install } = useAppUpdate();
  const [version, setVersion] = useState("");

  useEffect(() => {
    void getVersion().then(setVersion).catch(() => {});
  }, []);

  const status = (() => {
    switch (phase.kind) {
      case "checking":
        return "Checking…";
      case "current":
        return "You have the latest version.";
      case "available":
        return blockedByRecording
          ? `Version ${phase.version} is available. Install it after this recording.`
          : `Version ${phase.version} is available.`;
      case "installing":
        return phase.percent === null ? "Downloading…" : `Downloading… ${phase.percent}%`;
      case "failed":
        return `Couldn't check for updates: ${phase.message}`;
      default:
        return null;
    }
  })();

  return (
    <section className="settings-section">
      <h3 className="settings-section-title">App updates</h3>
      <p className="settings-desc">Meeting Recorder {version && `version ${version}`}</p>
      {status && <p className="settings-desc">{status}</p>}
      <div className="settings-actions">
        {phase.kind === "available" ? (
          <button className="settings-btn" onClick={() => void install()} disabled={blockedByRecording}>
            Restart to update
          </button>
        ) : (
          <button
            className="settings-btn"
            onClick={() => void checkNow()}
            disabled={phase.kind === "checking" || phase.kind === "installing"}
          >
            Check for updates
          </button>
        )}
      </div>
    </section>
  );
}

// ── Speaker names ─────────────────────────────────────────────────────────────

function SpeakerNamesSection() {
  const [settings, setSettings] = useState<SpeakerSettings | null>(null);
  const [selfName, setSelfName] = useState("");
  const [snapshot, setSnapshot] = useState<SpeakerSnapshot | null>(null);
  const [msg, setMsg] = useState<string | null>(null);

  const refresh = async () => {
    const s = await ipc.getSpeakerSettings();
    setSettings(s);
    setSelfName(s.self_name ?? "");
  };

  useEffect(() => {
    void refresh().catch(() => setSettings(null));
  }, []);

  const flash = (m: string) => {
    setMsg(m);
    setTimeout(() => setMsg(null), 3000);
  };

  const grant = async () => {
    const state = await ipc.requestAccessibilityPermission();
    if (state !== "granted") await ipc.openAccessibilitySettings();
    await refresh();
  };

  const saveName = async () => {
    try {
      await ipc.setSelfName(selfName.trim() || null);
      flash("Saved. Used from the next recording.");
    } catch (e) {
      flash(`Error: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const takeSnapshot = async () => {
    try {
      setSnapshot(await ipc.saveSpeakerSnapshot());
    } catch (e) {
      flash(`Error: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  if (!settings) return null;

  return (
    <section className="settings-section">
      <h3 className="settings-section-title">Speaker Names</h3>
      {!settings.supported ? (
        <p className="settings-desc">
          Speaker names are available on macOS only. Meeting lines show as MTG.
        </p>
      ) : (
        <>
          <p className="settings-desc">
            Shows who is talking in Zoom, Teams and Google Meet by reading the
            meeting window on this Mac. Nothing leaves your computer. Needs the
            Accessibility permission.
          </p>
          {msg && <div className="settings-msg">{msg}</div>}

          <div className="settings-field">
            <label className="settings-label">Accessibility</label>
            {settings.accessibility === "granted" ? (
              <span className="api-key-set-badge">✓ granted</span>
            ) : (
              <>
                <button className="settings-btn" onClick={() => void grant()}>
                  Grant Access
                </button>
                <button
                  className="settings-btn"
                  onClick={() => void refresh()}
                >
                  Check again
                </button>
              </>
            )}
          </div>

          <div className="api-key-field">
            <div className="api-key-header">
              <span className="api-key-label">Your name in meetings</span>
              <span className="api-key-hint">
                so your own tile is never used for meeting lines
              </span>
            </div>
            <div className="api-key-row">
              <input
                className="api-key-input"
                type="text"
                placeholder="e.g. Sagar M"
                value={selfName}
                onChange={(e) => setSelfName(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void saveName()}
              />
              <button className="settings-btn" onClick={() => void saveName()}>
                Save
              </button>
            </div>
          </div>

          {settings.accessibility === "granted" && (
            <div className="settings-field">
              <label className="settings-label">Troubleshooting</label>
              <button
                className="settings-btn"
                onClick={() => void takeSnapshot()}
              >
                Save meeting window snapshot
              </button>
            </div>
          )}
          {snapshot && (
            <div className="settings-desc">
              {snapshot.apps.length === 0
                ? "No Zoom, Teams or Meet window found."
                : snapshot.apps
                    .map(
                      (a) =>
                        `${a.app}: ${a.label_count} labels, speaking: ${
                          a.speakers.join(", ") || "nobody detected"
                        }`,
                    )
                    .join(" · ")}
              <br />
              Saved to <code className="settings-code">{snapshot.path}</code>
            </div>
          )}
        </>
      )}
    </section>
  );
}

// ── AI Notes ──────────────────────────────────────────────────────────────────

function AiNotesSection() {
  const aiNotes = useAiNotesSetup();
  return (
    <section className="settings-section">
      <h3 className="settings-section-title">AI Notes</h3>
      <p className="settings-desc">
        Choose how meeting notes are made. The highlighted option is used by
        default.
      </p>
      <AiNotesChooser notes={aiNotes} />
    </section>
  );
}

// ── Storage ───────────────────────────────────────────────────────────────────

function StorageSection() {
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [busy, setBusy] = useState<"refresh" | "delete" | null>(null);
  const [msg, setMsg] = useState<string | null>(null);

  const run = async (kind: "refresh" | "delete", work: () => Promise<StorageStats>) => {
    setBusy(kind);
    setMsg(null);
    const before = stats?.models_bytes ?? null;
    try {
      const next = await work();
      setStats(next);
      if (before !== null && next.models_bytes < before) {
        setMsg(`Freed ${fmtBytes(before - next.models_bytes)}.`);
      }
    } catch (e) {
      setMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  };

  const refresh = () => run("refresh", ipc.cleanStorage);

  const deleteModels = async () => {
    const ok = await ipc
      .confirmAction(
        "Delete downloaded models?",
        "This deletes the speech and AI notes models. They download again, after asking, the next time you record or make notes. Recordings and notes are kept.",
        "Delete models",
      )
      .catch(() => false);
    if (ok) await run("delete", ipc.deleteDownloadedModels);
  };

  useEffect(() => {
    void ipc.getStorageStats().then(setStats).catch(() => {});
  }, []);

  return (
    <section className="settings-section">
      <h3 className="settings-section-title">Storage</h3>
      <p className="settings-desc">Refresh also removes model files this version no longer uses.</p>
      <div className="settings-actions">
        <button className="settings-btn" onClick={() => void refresh()} disabled={busy !== null}>
          {busy === "refresh" ? "Refreshing…" : "Refresh"}
        </button>
        <button className="settings-btn settings-btn--danger" onClick={() => void deleteModels()} disabled={busy !== null}>
          {busy === "delete" ? "Deleting…" : "Delete downloaded models"}
        </button>
      </div>
      {msg && <p className="settings-desc">{msg}</p>}
      {stats && (
        <div className="storage-rows">
          <StorageRow label="Recordings" bytes={stats.sessions_bytes} />
          <StorageRow label="Models" bytes={stats.models_bytes} />
          <StorageRow label="Total" bytes={stats.total_bytes} bold />
        </div>
      )}
    </section>
  );
}

function StorageRow({
  label,
  bytes,
  bold,
}: {
  label: string;
  bytes: number;
  bold?: boolean;
}) {
  return (
    <div className={`storage-row ${bold ? "bold" : ""}`}>
      <span className="storage-label">{label}</span>
      <span className="storage-value">{fmtBytes(bytes)}</span>
    </div>
  );
}

function fmtBytes(b: number): string {
  if (b < 1024) return `${b} B`;
  if (b < 1024 ** 2) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 ** 3) return `${(b / 1024 ** 2).toFixed(1)} MB`;
  return `${(b / 1024 ** 3).toFixed(2)} GB`;
}

// ── Platform Info ─────────────────────────────────────────────────────────────

function PlatformInfo() {
  const [info, setInfo] = useState<Record<string, string>>({});

  useEffect(() => {
    const ua = navigator.userAgent;
    const gpuInfo = (navigator as { gpu?: unknown }).gpu
      ? "WebGPU available"
      : "WASM only";
    const mem = (navigator as { deviceMemory?: number }).deviceMemory;
    setInfo({
      Platform: ua.includes("Mac")
        ? "macOS"
        : ua.includes("Win")
          ? "Windows"
          : "Linux",
      WebGPU: gpuInfo,
      "Device Memory": mem ? `${mem} GB` : "Unknown",
    });
  }, []);

  return (
    <div className="platform-info">
      {Object.entries(info).map(([k, v]) => (
        <div key={k} className="platform-row">
          <span className="platform-key">{k}</span>
          <span className="platform-value">{v}</span>
        </div>
      ))}
    </div>
  );
}
