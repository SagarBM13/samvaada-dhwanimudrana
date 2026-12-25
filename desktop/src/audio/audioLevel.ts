import { listen } from "@tauri-apps/api/event";

/** Peak levels (0–1) emitted by the Rust capture meter every 50 ms. */
export interface AudioLevelEvent {
  microphone: number;
  system: number;
}

const DECAY = 0.27;
const FLOOR = 200 / 32767;

/**
 * Fast-decay auto-gain: divides by a running peak that falls quickly, so quiet
 * speech still moves the meter while loud audio does not pin it.
 */
export function createNormaliser(): (value: number) => number {
  let peak = FLOOR;
  return (value) => {
    peak = Math.max(FLOOR, peak * DECAY, value);
    return value / peak;
  };
}

/**
 * Bar offset in px from the top of a 10 px track (0 = full height). The random
 * gain makes neighbouring bars "dance" instead of moving in lockstep.
 */
export function barOffset(
  level: number,
  gain = 1,
  steps = 10,
  random: () => number = Math.random,
): number {
  const r = (random() * 0.4 + 0.6) * gain;
  return 10 - Math.min(Math.floor((steps * level) / r) + 1.5, steps);
}

/** Subscribes to the loudest normalised source; returns an unsubscribe. */
export function subscribeAudioLevel(
  onLevel: (level: number) => void,
): () => void {
  const mic = createNormaliser();
  const system = createNormaliser();
  let disposed = false;
  let unlisten: (() => void) | undefined;
  void listen<AudioLevelEvent>("audio-level", ({ payload }) => {
    onLevel(Math.max(mic(payload.microphone), system(payload.system)));
  }).then((fn) => {
    if (disposed) fn();
    else unlisten = fn;
  });
  return () => {
    disposed = true;
    unlisten?.();
  };
}
