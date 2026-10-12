import type { SessionStatus } from "../types";
import "./RecordingControls.css";

interface Props {
  status: SessionStatus;
  onStart: () => void;
  onPause: () => void;
  onResume: () => void;
  onStop: () => void;
}

export function RecordingControls({ status, onStart, onPause, onResume, onStop }: Props) {
  return (
    <div className="recording-controls">
      {(status === "INITIALIZING" || status === "COMPLETED" || status === "FAILED") && (
        <button className="ctrl-btn ctrl-start" onClick={onStart}>
          Start Recording
        </button>
      )}

      {status === "RECORDING" && (
        <>
          <button className="ctrl-btn ctrl-pause" onClick={onPause}>
            Pause
          </button>
          <button className="ctrl-btn ctrl-stop" onClick={onStop}>
            Stop
          </button>
        </>
      )}

      {status === "PAUSED" && (
        <>
          <button className="ctrl-btn ctrl-resume" onClick={onResume}>
            Resume
          </button>
          <button className="ctrl-btn ctrl-stop" onClick={onStop}>
            Stop
          </button>
        </>
      )}

      {(status === "FINALIZING" || status === "RECOVERING") && (
        <div className="ctrl-status">Processing…</div>
      )}
    </div>
  );
}
