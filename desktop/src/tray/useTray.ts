import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { SessionStatus } from "../types";

/** Menu bar icon → main window: a menu choice. */
export const TRAY_ACTION_EVENT = "tray-action";

export type TrayAction = "start" | "pause" | "resume" | "stop" | "settings" | "updates" | "quit";

type TrayStatus = "idle" | "recording" | "paused";

function trayStatus(status: SessionStatus): TrayStatus {
  if (status === "RECORDING") return "recording";
  if (status === "PAUSED") return "paused";
  return "idle";
}

/** Keeps the menu bar icon's controls in step with the recording. */
export function useTrayStatus(status: SessionStatus): void {
  const value = trayStatus(status);
  useEffect(() => {
    invoke("cmd_set_tray_status", { status: value }).catch((e) =>
      console.warn("[tray] status update failed:", e),
    );
  }, [value]);
}

/** Runs the given handlers for menu bar choices; other choices are left to other listeners. */
export function useTrayActions(handlers: Partial<Record<TrayAction, () => void>>): void {
  const ref = useRef(handlers);
  ref.current = handlers;

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<TrayAction>(TRAY_ACTION_EVENT, ({ payload }) => ref.current[payload]?.()).then((fn) =>
      disposed ? fn() : (unlisten = fn),
    );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}
