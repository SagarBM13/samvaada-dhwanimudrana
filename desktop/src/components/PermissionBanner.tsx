import { openPermissionSettings } from "../storage/ipc";
import type { PermissionState } from "../storage/ipc";
import "./PermissionBanner.css";

interface Props {
  state: PermissionState;
  message: string;
  platform: "macos" | "linux" | "windows" | "unknown";
}

function platformSteps(platform: Props["platform"]): React.ReactNode {
  if (platform === "macos") {
    return (
      <ol className="perm-steps">
        <li>
          Click <strong>Open Settings</strong> below
        </li>
        <li>
          Find <strong>Meeting Recorder</strong> in the list
        </li>
        <li>
          Toggle it <strong>ON</strong>
        </li>
        <li>Come back to the app — system audio will start working</li>
      </ol>
    );
  }
  if (platform === "linux") {
    return (
      <ol className="perm-steps">
        <li>Open a terminal</li>
        <li>
          Run:{" "}
          <code className="perm-code">sudo apt install pulseaudio-utils</code>
          <br />
          <span className="perm-muted">
            (Fedora: dnf install pulseaudio-utils)
          </span>
        </li>
        <li>Restart the app</li>
      </ol>
    );
  }
  return null;
}

export function PermissionBanner({ state, message, platform }: Props) {
  if (state === "granted" || state === "unsupported") return null;

  const isWarning = state === "unknown";

  return (
    <div
      className={`perm-banner ${isWarning ? "perm-banner--warn" : "perm-banner--error"}`}
    >
      <div className="perm-icon">{isWarning ? "⚠" : "🔒"}</div>
      <div className="perm-body">
        <p className="perm-title">
          {platform === "macos"
            ? "Screen & System Audio Recording permission needed"
            : platform === "linux"
              ? "Audio capture tool not found"
              : "System audio unavailable"}
        </p>
        <p className="perm-message">{message}</p>
        {platformSteps(platform)}
      </div>
      {(platform === "macos" || platform === "linux") && (
        <button
          className="perm-btn"
          onClick={() => void openPermissionSettings()}
        >
          {platform === "macos" ? "Open Settings" : "Learn More"}
        </button>
      )}
    </div>
  );
}
