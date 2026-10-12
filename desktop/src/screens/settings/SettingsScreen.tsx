import { useEffect, useState } from "react";
import type { AudioDevice } from "../../types";
import * as ipc from "../../storage/ipc";
import "./SettingsScreen.css";

export function SettingsScreen() {
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [loadingDevices, setLoadingDevices] = useState(false);
  const model = "ggml-tiny";

  const refreshDevices = async () => {
    setLoadingDevices(true);
    try {
      const devs = await ipc.listAudioDevices();
      setDevices(devs);
    } catch (e) {
      console.error("Failed to list devices:", e);
    } finally {
      setLoadingDevices(false);
    }
  };

  useEffect(() => {
    void refreshDevices();
  }, []);

  const micDevices = devices.filter((d) => d.source === "microphone");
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
          {micDevices.length === 0 && (
            <div className="device-empty">No microphone devices found.</div>
          )}
          {micDevices.map((d) => (
            <div
              key={d.id}
              className={`device-item ${d.is_default ? "default" : ""}`}
            >
              {d.name}
              {d.is_default && <span className="default-badge">Default</span>}
            </div>
          ))}
        </div>

        <div className="device-group">
          <div className="device-group-label">System Audio</div>
          {sysDevices.length === 0 && (
            <div className="device-empty">
              System audio capture not available on this platform or
              configuration.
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
          The model is downloaded from HuggingFace on first use and cached
          locally. After the initial download, transcription works offline.
        </p>
        <div className="settings-field">
          <label className="settings-label">Active model</label>
          <span className="settings-input" style={{ opacity: 0.6 }}>
            {model} (built-in)
          </span>
        </div>
        <div className="settings-models-info">
          <div className="model-option">
            <code>ggml-tiny</code> — active · ~75 MB · Metal-accelerated on
            Apple Silicon
          </div>
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">Platform Information</h3>
        <PlatformInfo />
      </section>
    </div>
  );
}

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
