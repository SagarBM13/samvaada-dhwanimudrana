import { useEffect, useState, type RefObject } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import * as ipc from "../storage/ipc";

const SPEEDS = [1, 1.25, 1.5, 2];

/** URL of the meeting's recording for an <audio> element; null while there is none. */
export function usePlaybackSrc(sessionId: string, live: boolean): string | null {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    setSrc(null);
    if (live) return;
    let cancelled = false;
    ipc
      .getPlaybackAudio(sessionId)
      .then((path) => !cancelled && setSrc(path ? convertFileSrc(path) : null))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sessionId, live]);
  return src;
}

export function formatClock(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const s = Math.floor(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

interface Props {
  src: string;
  audio: RefObject<HTMLAudioElement | null>;
}

/** Listen back to the meeting: play, scrub, and change speed. */
export function PlaybackBar({ src, audio }: Props) {
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [speed, setSpeed] = useState(1);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const el = audio.current;
    if (!el) return;
    const sync = () => {
      setPlaying(!el.paused);
      setTime(el.currentTime);
      if (Number.isFinite(el.duration)) setDuration(el.duration);
    };
    const fail = () => setFailed(true);
    const events = ["play", "pause", "timeupdate", "loadedmetadata", "durationchange", "ended", "seeked"] as const;
    events.forEach((e) => el.addEventListener(e, sync));
    el.addEventListener("error", fail);
    return () => {
      events.forEach((e) => el.removeEventListener(e, sync));
      el.removeEventListener("error", fail);
    };
  }, [audio, src]);

  useEffect(() => {
    if (audio.current) audio.current.playbackRate = speed;
  }, [audio, speed]);

  const toggle = () => {
    const el = audio.current;
    if (!el) return;
    if (el.paused) void el.play().catch(() => setFailed(true));
    else el.pause();
  };

  return (
    <div className="bottom-bar player-bar" role="toolbar" aria-label="Recording playback">
      <audio ref={audio} src={src} preload="metadata" />
      <div className="bottom-bar__row player-bar__row">
        <button
          className="player-bar__play"
          onClick={toggle}
          disabled={failed}
          aria-label={playing ? "Pause" : "Play recording"}
          title={playing ? "Pause" : "Play recording"}
        >
          {playing ? (
            <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
              <rect x="3" y="2.5" width="3" height="9" rx="1" />
              <rect x="8" y="2.5" width="3" height="9" rx="1" />
            </svg>
          ) : (
            <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
              <path d="M4 2.6v8.8a.6.6 0 0 0 .9.5l7-4.4a.6.6 0 0 0 0-1L4.9 2.1a.6.6 0 0 0-.9.5Z" />
            </svg>
          )}
        </button>
        {failed ? (
          <span className="player-bar__error">This recording can't be played.</span>
        ) : (
          <>
            <span className="player-bar__time">{formatClock(time)}</span>
            <input
              className="player-bar__scrub"
              type="range"
              min={0}
              max={duration || 0}
              step={0.1}
              value={Math.min(time, duration || 0)}
              aria-label="Position in recording"
              onChange={(e) => {
                if (audio.current) audio.current.currentTime = Number(e.target.value);
              }}
              style={{ "--played": `${duration ? (time / duration) * 100 : 0}%` } as React.CSSProperties}
            />
            <span className="player-bar__time">{formatClock(duration)}</span>
            <button
              className="player-bar__speed"
              title="Playback speed"
              onClick={() => setSpeed((s) => SPEEDS[(SPEEDS.indexOf(s) + 1) % SPEEDS.length]!)}
            >
              {speed}×
            </button>
          </>
        )}
      </div>
    </div>
  );
}
