import { invoke } from "@tauri-apps/api/core";
import type { SessionStatus } from "../types";

/** Main window → pill: current recording state, sent on change and every second. */
export const RECORDER_STATE_EVENT = "recorder-state";
/** Pill → main window: a control was pressed. */
export const NUB_COMMAND_EVENT = "nub-command";
/** Pill → main window: pill mounted and needs the current state. */
export const NUB_READY_EVENT = "nub-ready";
/** App → pill: whether the pointer is over the pill window. */
export const NUB_HOVER_EVENT = "nub-hover";

/** One transcript line shown in the pill's hover panel. */
export interface NubLine {
  id: string;
  speaker: string;
  self: boolean;
  text: string;
}

export interface RecorderState {
  status: SessionStatus;
  elapsedSec: number;
  /** Most recent transcript lines, oldest first, for the hover panel. */
  recent: NubLine[];
}

export type NubCommand = "pause" | "resume" | "stop";

export function setNubVisible(visible: boolean): Promise<void> {
  return invoke("cmd_set_nub_visible", { visible });
}

export function setNubExpanded(expanded: boolean): Promise<void> {
  return invoke("cmd_set_nub_expanded", { expanded });
}

export function focusMainWindow(): Promise<void> {
  return invoke("cmd_focus_main_window");
}

export function formatElapsed(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  const mmss = `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return h > 0 ? `${h}:${mmss}` : mmss;
}
