import { useEffect, useRef } from "react";
import type { TranscriptSegment } from "../types";
import { speakerLabel } from "../transcript/speakerLabel";
import "./TranscriptView.css";

interface Props {
  segments: TranscriptSegment[];
  isTranscribing: boolean;
}

export function TranscriptView({ segments, isTranscribing }: Props) {
  const bottomRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [segments.length]);

  if (segments.length === 0 && !isTranscribing) {
    return (
      <div className="transcript-empty">
        Transcript will appear here during recording.
      </div>
    );
  }

  return (
    <div className="transcript-scroll">
      {segments.map((seg) => (
        <div key={seg.segment_id} className={`segment ${seg.source}`}>
          <span className="segment-time">
            {formatTime(seg.start_time_sec)}
          </span>
          <span
            className={`segment-source ${seg.source} ${seg.speaker_name ? "named" : ""}`}
          >
            {speakerLabel(seg)}
          </span>
          <span className="segment-text">{seg.text}</span>
        </div>
      ))}
      {isTranscribing && (
        <div className="transcribing-indicator">
          <span className="dot-1" />
          <span className="dot-2" />
          <span className="dot-3" />
        </div>
      )}
      <div ref={bottomRef} />
    </div>
  );
}

function formatTime(secs: number): string {
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}
