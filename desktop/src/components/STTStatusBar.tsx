import type { SttStatus } from "../screens/main/useTranscription";
import "./STTStatusBar.css";

interface Props {
  status: SttStatus;
  progress: number | null;
  error: string | null;
}

export function STTStatusBar({ status, progress, error }: Props) {
  if (status === "idle") return null;

  return (
    <div className={`stt-bar ${status}`}>
      {status === "loading" && (
        <>
          <span className="stt-spinner" />
          <span>
            Loading Whisper model…
            {progress !== null ? ` ${progress}%` : ""}
          </span>
        </>
      )}
      {status === "ready" && <span>STT ready · Whisper</span>}
      {status === "error" && (
        <span className="stt-error">STT error: {error}</span>
      )}
    </div>
  );
}
