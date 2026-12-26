import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { TranscriptSegment } from "../types";
import { groupTranscript, speakerLabel, speakerSlots, type SpeakerKey } from "./format";

const STICK_PX = 48;
const JUMP_VIEWPORTS = 2;

interface Props {
  segments: TranscriptSegment[];
  startedAt: number;
  listening: boolean;
  paused: boolean;
  selfName: string | null;
  scroller: React.RefObject<HTMLDivElement | null>;
  /** When set, clicking a line plays the recording from there. */
  onSeek?: (sec: number) => void;
}

/**
 * Minute-grouped, left-aligned speaker bubbles. Sticks to the bottom while the
 * reader is within 48px of it; jump pills appear once they scroll two
 * screens away from an edge.
 */
export function TranscriptTab({ segments, startedAt, listening, paused, selfName, scroller, onSeek }: Props) {
  const groups = useMemo(() => groupTranscript(segments, startedAt), [segments, startedAt]);
  const slots = useMemo(
    () =>
      speakerSlots(
        segments.flatMap((s) => (s.source === "system_audio" && s.speaker_name?.trim() ? [s.speaker_name.trim()] : [])),
      ),
    [segments],
  );
  const stick = useRef(true);
  const lastTop = useRef(0);
  const [jump, setJump] = useState<{ top: boolean; bottom: boolean }>({ top: false, bottom: false });

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    const onScroll = () => {
      const max = el.scrollHeight - el.clientHeight;
      if (el.scrollTop < lastTop.current - 1) stick.current = false;
      if (el.scrollTop >= max - STICK_PX) stick.current = true;
      lastTop.current = el.scrollTop;
      const far = el.clientHeight * JUMP_VIEWPORTS;
      setJump({ top: el.scrollTop > far, bottom: max - el.scrollTop > far });
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [scroller]);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [segments.length, scroller]);

  if (groups.length === 0) {
    return (
      <div className="transcript-empty">
        {listening ? (
          <>
            <span className="transcript-empty__on">● Transcript on</span>
            <span className="transcript-empty__hint">Start talking and the transcript will appear here</span>
          </>
        ) : paused ? (
          <span>Transcription paused</span>
        ) : (
          <span>Transcript will appear here when the meeting starts</span>
        )}
      </div>
    );
  }

  return (
    <div className="transcript" data-slot="transcript-root">
      {jump.top && (
        <button className="jump-pill jump-pill--top" onClick={() => scroller.current?.scrollTo({ top: 0, behavior: "smooth" })}>
          ↑ Jump to top
        </button>
      )}
      {groups.map((g, gi) => (
        <section key={`${g.minute}-${gi}`} className={`t-section ${gi === 0 ? "is-first" : ""} ${g.turns[0]?.showLabel ? "has-label" : ""}`}>
          <div className="t-row">
            <time className="t-time">{g.minute}</time>
            <div className="t-rail" />
            <div className="t-turns">
              {g.turns.map((t) => (
                <div key={t.key} className={`t-turn ${t.showLabel ? "has-label" : ""}`} data-slot="transcript-turn">
                  {t.showLabel && (
                    <div className="t-speaker" style={{ color: labelColor(t.speaker, slots) }}>
                      {speakerLabel(t.speaker, selfName)}
                    </div>
                  )}
                  {onSeek ? (
                    <button
                      className={`t-bubble t-bubble--seek ${bubbleClass(t.speaker)}`}
                      style={bubbleStyle(t.speaker, slots)}
                      title="Play from here"
                      onClick={() => onSeek(t.startSec)}
                    >
                      <p dir="auto">{t.text}</p>
                    </button>
                  ) : (
                    <div className={`t-bubble ${bubbleClass(t.speaker)}`} style={bubbleStyle(t.speaker, slots)}>
                      <p dir="auto">{t.text}</p>
                    </div>
                  )}
                </div>
              ))}
            </div>
          </div>
        </section>
      ))}
      {listening && (
        <div className="t-row t-live">
          <div className="t-rail" />
          <span className="typing-dots" aria-label="Listening">
            <i />
            <i />
            <i />
          </span>
        </div>
      )}
      <div className="t-tail" />
      {jump.bottom && (
        <button
          className="jump-pill jump-pill--bottom"
          onClick={() => {
            stick.current = true;
            scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" });
          }}
        >
          ↓ Jump to bottom
        </button>
      )}
    </div>
  );
}

const SLOT_LABEL = ["#3e49b8", "#564391", "#a42962", "#bd4a30", "#8b4e23"];
const SLOT_TINT = ["#4691e2", "#a191ce", "#ff91e0", "#e95d3d", "#febe29"];

function slotOf(key: SpeakerKey, slots: Map<string, number>): number | null {
  return key.kind === "named" ? (slots.get(key.name) ?? 0) : null;
}

function labelColor(key: SpeakerKey, slots: Map<string, number>): string {
  if (key.kind === "self") return "var(--ink-accent)";
  const slot = slotOf(key, slots);
  return slot === null ? "var(--ink-tertiary)" : SLOT_LABEL[slot]!;
}

function bubbleClass(key: SpeakerKey): string {
  return key.kind === "self" ? "t-bubble--self" : key.kind === "named" ? "t-bubble--tinted" : "t-bubble--plain";
}

function bubbleStyle(key: SpeakerKey, slots: Map<string, number>): React.CSSProperties | undefined {
  const slot = slotOf(key, slots);
  return slot === null ? undefined : ({ "--speaker-bubble": SLOT_TINT[slot] } as React.CSSProperties);
}
