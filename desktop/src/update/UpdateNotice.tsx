import { useAppUpdate } from "./UpdateProvider";
import "./UpdateNotice.css";

/** Sidebar card offering a newer version of the app. */
export function UpdateNotice() {
  const { phase, showNotice, blockedByRecording, install, dismiss } = useAppUpdate();
  if (!showNotice) return null;

  if (phase.kind === "installing") {
    return (
      <div className="update-notice" role="status">
        <div className="update-notice__title">Updating to {phase.version}…</div>
        <div className="update-notice__bar" aria-hidden="true">
          <span
            className={phase.percent === null ? "is-indeterminate" : ""}
            style={phase.percent === null ? undefined : { width: `${phase.percent}%` }}
          />
        </div>
        <div className="update-notice__text">The app restarts when it's done.</div>
      </div>
    );
  }
  if (phase.kind !== "available") return null;

  return (
    <div className="update-notice" role="status">
      <div className="update-notice__title">Update available</div>
      <div className="update-notice__text">
        {blockedByRecording
          ? `Version ${phase.version} can be installed after this recording.`
          : `Version ${phase.version} is ready to install.`}
      </div>
      <div className="update-notice__actions">
        <button className="update-notice__btn update-notice__btn--primary" onClick={() => void install()} disabled={blockedByRecording}>
          Restart to update
        </button>
        <button className="update-notice__btn" onClick={dismiss}>
          Later
        </button>
      </div>
    </div>
  );
}
