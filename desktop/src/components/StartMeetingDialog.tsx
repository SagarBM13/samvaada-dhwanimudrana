import { useEffect, useRef, useState } from "react";
import { useModelReadiness, type ModelRow } from "../session/useModelReadiness";
import "./StartMeetingDialog.css";

interface Props {
  onStart: (title: string) => void;
  onCancel: () => void;
}

/**
 * Asks for the meeting name and makes sure the models the recording needs
 * are on this computer. Missing models are downloaded only after the user
 * agrees; the recording then starts by itself.
 */
export function StartMeetingDialog({ onStart, onCancel }: Props) {
  const [title, setTitle] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const models = useModelReadiness();
  // The user asked to download and start; start once recording can begin.
  const [startWhenReady, setStartWhenReady] = useState(false);

  useEffect(() => inputRef.current?.focus(), []);

  const { canRecord, allReady, checking, rows } = models;
  const failed = rows.some((r) => r.status.state === "failed");
  const downloading = rows.some((r) => r.status.state === "downloading");

  useEffect(() => {
    if (startWhenReady && canRecord) onStart(title.trim());
  }, [startWhenReady, canRecord, onStart, title]);

  const submit = () => {
    if (checking) return;
    if (allReady) {
      onStart(title.trim());
      return;
    }
    models.install();
    setStartWhenReady(true);
  };

  const needsModels = !checking && !allReady;
  const notesOnly = needsModels && canRecord;
  const primaryLabel = checking
    ? "Checking…"
    : allReady
      ? "Start Recording"
      : failed
        ? "Try again"
        : startWhenReady
          ? "Downloading…"
          : "Download and start";

  return (
    <div className="start-dialog-backdrop" onClick={onCancel}>
      <form
        className="start-dialog"
        role="dialog"
        aria-labelledby="start-dialog-title"
        onClick={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
        onKeyDown={(e) => e.key === "Escape" && onCancel()}
      >
        <h2 id="start-dialog-title" className="start-dialog-title">
          Name this meeting
        </h2>
        <input
          ref={inputRef}
          className="start-dialog-input"
          value={title}
          maxLength={200}
          placeholder="e.g. Weekly product sync"
          onChange={(e) => setTitle(e.target.value)}
        />
        <p className="start-dialog-hint">
          You can leave it blank and rename it later from the note.
        </p>

        {needsModels && (
          <div className="start-models">
            <div className="start-models-title">Needed before you start</div>
            {rows
              .filter((r) => r.status.state !== "ready")
              .map((r) => (
                <ModelLine key={r.id} row={r} />
              ))}
            <p className="start-models-hint">
              {notesOnly
                ? "Recording can start now. The AI notes model keeps downloading in the background."
                : "This is a one-time download. After that, everything works offline."}
            </p>
          </div>
        )}

        <div className="start-dialog-actions">
          <button type="button" className="start-dialog-cancel" onClick={onCancel}>
            Cancel
          </button>
          <button
            type="submit"
            className="btn-primary start-dialog-start"
            disabled={checking || (startWhenReady && downloading && !failed)}
          >
            {primaryLabel}
          </button>
        </div>
      </form>
    </div>
  );
}

function ModelLine({ row }: { row: ModelRow }) {
  const s = row.status;
  return (
    <div className={`start-model ${s.state}`}>
      <div className="start-model-head">
        <span className="start-model-name">{row.name}</span>
        <span className="start-model-size">{formatSize(row.sizeBytes)}</span>
      </div>
      <div className="start-model-purpose">{row.purpose}</div>
      {s.state === "downloading" && (
        <div className="start-model-bar">
          <div
            className={`start-model-fill ${s.percent === null ? "indeterminate" : ""}`}
            style={{ width: s.percent === null ? "30%" : `${s.percent}%` }}
          />
        </div>
      )}
      {s.state === "downloading" && s.percent !== null && (
        <div className="start-model-status">Downloading… {s.percent}%</div>
      )}
      {s.state === "failed" && <div className="start-model-error">{s.message}</div>}
    </div>
  );
}

function formatSize(bytes: number): string {
  if (!bytes) return "";
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`;
}
