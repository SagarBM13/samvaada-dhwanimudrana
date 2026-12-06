import { useEffect, useRef, useState } from "react";
import "./StartMeetingDialog.css";

interface Props {
  onStart: (title: string) => void;
  onCancel: () => void;
}

/** Asks for the meeting name before a new recording starts. */
export function StartMeetingDialog({ onStart, onCancel }: Props) {
  const [title, setTitle] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => inputRef.current?.focus(), []);

  const start = () => onStart(title.trim());

  return (
    <div className="start-dialog-backdrop" onClick={onCancel}>
      <form
        className="start-dialog"
        role="dialog"
        aria-labelledby="start-dialog-title"
        onClick={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          start();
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
          You can leave it blank and rename it later in History.
        </p>
        <div className="start-dialog-actions">
          <button type="button" className="start-dialog-cancel" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="btn-primary start-dialog-start">
            Start Recording
          </button>
        </div>
      </form>
    </div>
  );
}
