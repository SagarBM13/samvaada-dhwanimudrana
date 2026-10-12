import "./RecoveryBanner.css";

interface Props {
  startedAt: number;
  durationSec: number | null;
  onContinue: () => void;
  onDiscard: () => void;
}

export function RecoveryBanner({ startedAt, durationSec, onContinue, onDiscard }: Props) {
  const time = new Date(startedAt).toLocaleTimeString();
  const dur = durationSec !== null && durationSec >= 1
    ? ` · ${Math.floor(durationSec / 60)}m ${Math.round(durationSec % 60)}s recorded`
    : "";

  return (
    <div className="recovery-banner">
      <div className="recovery-banner-title">
        Unfinished session from {time}{dur}
      </div>
      <div className="recovery-banner-sub">
        Your audio is saved. Choose what to do with it.
      </div>
      <div className="recovery-banner-actions">
        <button className="recovery-btn-continue" onClick={onContinue}>
          Continue Recording
        </button>
        <button className="recovery-btn-discard" onClick={onDiscard}>
          Discard Recording
        </button>
      </div>
    </div>
  );
}
