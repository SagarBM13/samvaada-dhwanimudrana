import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { emit, listen } from "@tauri-apps/api/event";
import { AudioBars } from "../components/AudioBars";
import {
  NUB_COMMAND_EVENT,
  NUB_HOVER_EVENT,
  NUB_READY_EVENT,
  RECORDER_STATE_EVENT,
  focusMainWindow,
  formatElapsed,
  setNubExpanded,
  type NubCommand,
  type NubLine,
  type RecorderState,
} from "./bridge";

const OPEN_DELAY_MS = 100;
const CLOSE_DELAY_MS = 600;
const PANEL_EXIT_MS = 160;

/**
 * Opens the transcript panel once the pointer rests on the pill and closes it
 * shortly after the pointer leaves. The window grows before the panel shows
 * and shrinks after it has faded out.
 */
function useHoverPanel(): boolean {
  const [open, setOpen] = useState(false);
  const openTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const closeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const wantOpen = useRef(false);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const clear = () => {
      clearTimeout(openTimer.current);
      clearTimeout(closeTimer.current);
    };
    void listen<boolean>(NUB_HOVER_EVENT, ({ payload: inside }) => {
      clear();
      if (inside) {
        openTimer.current = setTimeout(() => {
          wantOpen.current = true;
          void setNubExpanded(true)
            .then(() => wantOpen.current && setOpen(true))
            .catch(() => {});
        }, OPEN_DELAY_MS);
      } else {
        closeTimer.current = setTimeout(() => {
          wantOpen.current = false;
          setOpen(false);
          closeTimer.current = setTimeout(() => {
            if (!wantOpen.current) void setNubExpanded(false).catch(() => {});
          }, PANEL_EXIT_MS);
        }, CLOSE_DELAY_MS);
      }
    }).then((fn) => (disposed ? fn() : (unlisten = fn)));
    return () => {
      disposed = true;
      clear();
      unlisten?.();
    };
  }, []);

  return open;
}
import "./Nub.css";

function send(command: NubCommand) {
  void emit(NUB_COMMAND_EVENT, command);
}

/** Floating always-on-top recording pill (rendered in the "nub" window). */
export function NubApp() {
  const [state, setState] = useState<RecorderState | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<RecorderState>(RECORDER_STATE_EVENT, ({ payload }) => setState(payload)).then(
      (fn) => {
        if (disposed) fn();
        else {
          unlisten = fn;
          void emit(NUB_READY_EVENT);
        }
      },
    );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const panelOpen = useHoverPanel();
  const paused = state?.status === "PAUSED";

  return (
    <div className={`nub-stage ${panelOpen ? "is-open" : ""}`} data-tauri-drag-region>
      <div className={`nub-pill ${paused ? "is-paused" : "is-live"}`} data-tauri-drag-region>
        {!paused && <span className="nub-listening-rim" aria-hidden="true" />}

        <button
          className="nub-icon-btn nub-bars-btn"
          onClick={() => void focusMainWindow()}
          title="Open Meeting Recorder"
          aria-label="Open Meeting Recorder"
        >
          <AudioBars paused={paused} compact />
        </button>

        <span className={`nub-time ${paused ? "is-paused" : ""}`} data-tauri-drag-region title={paused ? "Paused" : "Recording"}>
          {formatElapsed(state?.elapsedSec ?? 0)}
        </span>

        <button
          className="nub-icon-btn"
          onClick={() => send(paused ? "resume" : "pause")}
          title={paused ? "Resume" : "Pause"}
          aria-label={paused ? "Resume recording" : "Pause recording"}
        >
          {paused ? <PlayIcon /> : <PauseIcon />}
        </button>

        <button
          className="nub-stop-btn"
          onClick={() => send("stop")}
          title="Stop recording"
          aria-label="Stop recording"
        >
          <span className="nub-stop-square" />
        </button>
      </div>
      {panelOpen && <TranscriptPanel lines={state?.recent ?? []} paused={paused} />}
    </div>
  );
}

/** Live transcript under the pill: newest lines at the bottom, speaker named on change. */
function TranscriptPanel({ lines, paused }: { lines: NubLine[]; paused: boolean }) {
  const scroller = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lines]);

  return (
    <section className="nub-panel" aria-label="Live transcript">
      <header className="nub-panel__head" data-tauri-drag-region>
        <span className="nub-panel__title" data-tauri-drag-region>{paused ? "Transcript paused" : "Live transcript"}</span>
        <button className="nub-panel__open" onClick={() => void focusMainWindow()}>
          Open note
        </button>
      </header>
      <div className="nub-panel__body" ref={scroller}>
        {lines.length === 0 ? (
          <p className="nub-panel__empty">Start talking and the transcript will appear here.</p>
        ) : (
          lines.map((line, i) => {
            const first = i === 0 || lines[i - 1]!.speaker !== line.speaker;
            const newest = i === lines.length - 1 && !paused;
            return (
              <div key={line.id} className={`nub-line ${first ? "has-label" : ""}`}>
                {first && <span className={`nub-line__speaker ${line.self ? "is-self" : ""}`}>{line.speaker}</span>}
                <p className={`nub-line__text ${newest ? "nub-shimmer" : ""}`}>{line.text}</p>
              </div>
            );
          })
        )}
      </div>
    </section>
  );
}

function PauseIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
      <rect x="3" y="2.5" width="2.6" height="9" rx="1.1" />
      <rect x="8.4" y="2.5" width="2.6" height="9" rx="1.1" />
    </svg>
  );
}

function PlayIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
      <path d="M4 2.9c0-.7.8-1.2 1.4-.8l6 3.9c.6.4.6 1.3 0 1.7l-6 3.9c-.6.4-1.4-.1-1.4-.8V2.9z" />
    </svg>
  );
}
