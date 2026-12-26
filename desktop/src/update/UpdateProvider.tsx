import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

const FIRST_CHECK_DELAY_MS = 10_000;
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
const DISMISSED_KEY = "update-dismissed-version";

export type UpdatePhase =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "current" }
  | { kind: "available"; version: string; notes: string }
  | { kind: "installing"; version: string; percent: number | null }
  | { kind: "failed"; message: string };

interface UpdateApi {
  phase: UpdatePhase;
  /** True when a found update should be offered in the sidebar. */
  showNotice: boolean;
  /** Installing is held back while a meeting is recording. */
  blockedByRecording: boolean;
  checkNow: () => Promise<void>;
  install: () => Promise<void>;
  dismiss: () => void;
}

const UpdateContext = createContext<UpdateApi | null>(null);

export function useAppUpdate(): UpdateApi {
  const api = useContext(UpdateContext);
  if (!api) throw new Error("useAppUpdate must be used inside UpdateProvider");
  return api;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/**
 * Looks for a newer release shortly after launch and every few hours, and
 * installs it on request, never while a meeting is recording.
 */
export function UpdateProvider({ recording, children }: { recording: boolean; children: ReactNode }) {
  const [phase, setPhase] = useState<UpdatePhase>({ kind: "idle" });
  const [dismissed, setDismissed] = useState(() => localStorage.getItem(DISMISSED_KEY));
  const found = useRef<Update | null>(null);
  const busy = useRef(false);

  const runCheck = useCallback(async (manual: boolean) => {
    if (busy.current) return;
    busy.current = true;
    if (manual) setPhase({ kind: "checking" });
    try {
      const update = await check();
      await found.current?.close().catch(() => {});
      found.current = update;
      setPhase(
        update
          ? { kind: "available", version: update.version, notes: update.body ?? "" }
          : { kind: "current" },
      );
    } catch (e) {
      console.warn("[update] check failed:", e);
      if (manual) setPhase({ kind: "failed", message: message(e) });
    } finally {
      busy.current = false;
    }
  }, []);

  useEffect(() => {
    const first = setTimeout(() => void runCheck(false), FIRST_CHECK_DELAY_MS);
    const every = setInterval(() => void runCheck(false), CHECK_EVERY_MS);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [runCheck]);

  const install = useCallback(async () => {
    const update = found.current;
    if (!update || recording || busy.current) return;
    busy.current = true;
    let total = 0;
    let received = 0;
    setPhase({ kind: "installing", version: update.version, percent: null });
    try {
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? 0;
        if (event.event === "Progress") {
          received += event.data.chunkLength;
          const percent = total > 0 ? Math.min(100, Math.round((received / total) * 100)) : null;
          setPhase({ kind: "installing", version: update.version, percent });
        }
      });
      await relaunch();
    } catch (e) {
      console.error("[update] install failed:", e);
      setPhase({ kind: "failed", message: message(e) });
    } finally {
      busy.current = false;
    }
  }, [recording]);

  const dismiss = useCallback(() => {
    if (phase.kind !== "available") return;
    localStorage.setItem(DISMISSED_KEY, phase.version);
    setDismissed(phase.version);
  }, [phase]);

  const value = useMemo<UpdateApi>(
    () => ({
      phase,
      showNotice:
        (phase.kind === "available" && phase.version !== dismissed) || phase.kind === "installing",
      blockedByRecording: recording,
      checkNow: () => runCheck(true),
      install,
      dismiss,
    }),
    [phase, dismissed, recording, runCheck, install, dismiss],
  );

  return <UpdateContext.Provider value={value}>{children}</UpdateContext.Provider>;
}
