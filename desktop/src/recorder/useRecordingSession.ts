/**
 * useRecordingSession — React hook that wraps SessionManager and provides
 * the recording state machine to the app-wide recorder.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { SessionManager } from "../session/SessionManager";
import type { SessionStatus, SessionRecord } from "../types";
import * as ipc from "../storage/ipc";

export type RecorderAction = "start" | "pause" | "resume" | "stop";

interface SessionError {
  source: string;
  message: string;
}

export function useRecordingSession() {
  const managerRef = useRef(new SessionManager());
  const [status, setStatus] = useState<SessionStatus>("INITIALIZING");
  const [hasSystemAudio, setHasSystemAudio] = useState(false);
  const [errors, setErrors] = useState<SessionError[]>([]);
  const [elapsed, setElapsed] = useState(0);
  const [chunkCount, setChunkCount] = useState(0);
  const [resumableSession, setResumableSession] =
    useState<SessionRecord | null>(null);
  const [resumableDurationSec, setResumableDurationSec] = useState<
    number | null
  >(null);
  const timerRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const [busy, setBusy] = useState<RecorderAction | null>(null);
  const busyRef = useRef<RecorderAction | null>(null);

  // One control action at a time: repeat clicks are ignored while the
  // previous one runs, and failures are shown instead of dropped.
  const run = useCallback(
    async (action: RecorderAction, work: () => Promise<void>) => {
      if (busyRef.current) return;
      busyRef.current = action;
      setBusy(action);
      try {
        await work();
      } catch (e) {
        const message = e instanceof Error ? e.message : String(e);
        setErrors((prev) =>
          prev.some((p) => p.message === message) ? prev : [...prev, { source: action, message }],
        );
      } finally {
        busyRef.current = null;
        setBusy(null);
      }
    },
    [],
  );

  // Check for an interrupted session on mount
  useEffect(() => {
    void ipc.findInterruptedSession().then(async (session) => {
      if (!session) return;
      setResumableSession(session);
      const dur = await ipc.estimateSessionDuration(session.session_id);
      setResumableDurationSec(dur);
    });
  }, []);

  // Wire session events
  useEffect(() => {
    const manager = managerRef.current;
    const unlisten = manager.onEvent((event) => {
      if (event.type === "status_changed") {
        setStatus(event.status);
      } else if (event.type === "system_audio_available") {
        setHasSystemAudio(event.available);
      } else if (event.type === "error") {
        setErrors((prev) => [
          ...prev,
          { source: event.source, message: event.message },
        ]);
      }
    });
    return unlisten;
  }, []);

  // Elapsed timer
  useEffect(() => {
    if (status === "RECORDING") {
      timerRef.current = setInterval(() => setElapsed((e) => e + 1), 1000);
    } else {
      if (timerRef.current) {
        clearInterval(timerRef.current);
        timerRef.current = null;
      }
      if (status === "INITIALIZING") setElapsed(0);
    }
    return () => {
      if (timerRef.current) clearInterval(timerRef.current);
    };
  }, [status]);

  /** Starts recording a new meeting; resolves to its session id. */
  const startNew = useCallback(
    async (title: string) => {
      await run("start", async () => {
        setErrors([]);
        setChunkCount(0);
        setElapsed(0);
        await managerRef.current.startNew(false, title);
      });
      return managerRef.current.sessionId;
    },
    [run],
  );

  const continueExisting = useCallback(async () => {
    if (!resumableSession) return null;
    const id = resumableSession.session_id;
    await run("resume", async () => {
      setErrors([]);
      await managerRef.current.resumeExisting(id);
      setResumableSession(null);
      setResumableDurationSec(null);
    });
    return id;
  }, [resumableSession, run]);

  const discardExisting = useCallback(async () => {
    if (!resumableSession) return;
    await ipc.deleteSession(resumableSession.session_id);
    setResumableSession(null);
    setResumableDurationSec(null);
  }, [resumableSession]);

  const pause = useCallback(
    () => run("pause", () => managerRef.current.pause()),
    [run],
  );

  const resume = useCallback(
    () => run("resume", () => managerRef.current.resume()),
    [run],
  );

  const stop = useCallback(
    async (stats: {
      durationSec: number;
      chunkCount: number;
      liveSegmentCount: number;
    }) => run("stop", () => managerRef.current.stop(stats)),
    [run],
  );

  return {
    status,
    busy,
    hasSystemAudio,
    errors,
    elapsed,
    chunkCount,
    resumableSession,
    resumableDurationSec,
    startNew,
    continueExisting,
    discardExisting,
    pause,
    resume,
    stop,
    get sessionId() {
      return managerRef.current.sessionId;
    },
  };
}
