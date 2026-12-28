import { useEffect, useRef } from "react";
import { barOffset, subscribeAudioLevel } from "../audio/audioLevel";
import "./AudioBars.css";

const SILENCE_MS = 3000;
const BAR_GAINS = [2, 1, 2];

interface Props {
  /** Paused or idle: bars rest flat and turn grey. */
  paused?: boolean;
  /** Compact (pill) variant uses a shorter travel. */
  compact?: boolean;
  className?: string;
}

/**
 * Three mirrored bars driven by the live audio level. Turns red after 3 s of
 * silence so a dead mic is obvious.
 */
export function AudioBars({ paused = false, compact = false, className = "" }: Props) {
  const rootRef = useRef<HTMLDivElement>(null);
  const barRefs = useRef<(HTMLSpanElement | null)[]>([]);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const setOffsets = (offsets: number[]) => {
      offsets.forEach((y, i) => {
        barRefs.current[i]?.style.setProperty("--bar-y", `${y}px`);
      });
    };
    if (paused) {
      root.dataset.silent = "false";
      setOffsets(BAR_GAINS.map(() => 7));
      return;
    }
    const steps = compact ? 7 : 10;
    let silentSince: number | undefined = Date.now();
    const onLevel = (level: number) => {
      if (level > 0) silentSince = undefined;
      else silentSince ??= Date.now();
      const silent = silentSince !== undefined && Date.now() - silentSince > SILENCE_MS;
      root.dataset.silent = String(silent);
      setOffsets(BAR_GAINS.map((gain) => barOffset(level, gain, steps)));
    };
    onLevel(0);
    return subscribeAudioLevel(onLevel);
  }, [paused, compact]);

  return (
    <div
      ref={rootRef}
      className={`audio-bars ${paused ? "is-paused" : ""} ${className}`}
      aria-hidden="true"
    >
      {BAR_GAINS.map((_, i) => (
        <span key={i} ref={(el) => { barRefs.current[i] = el; }} className="audio-bar" />
      ))}
    </div>
  );
}
