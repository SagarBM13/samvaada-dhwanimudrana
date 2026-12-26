import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useRecordingSession } from "./useRecordingSession";
import { useTranscription } from "./useTranscription";
import { useModelReadiness } from "../session/useModelReadiness";
import { StartMeetingDialog } from "../components/StartMeetingDialog";
import { useNubBridge } from "../nub/useNubBridge";
import type { NubLine } from "../nub/bridge";
import * as ipc from "../storage/ipc";
import { speakerLabel, speakerOf } from "../meeting/format";
import { exit } from "@tauri-apps/plugin-process";
import { useTrayActions, useTrayStatus } from "../tray/useTray";

const PILL_RECENT_LINES = 12;

type Recorder = ReturnType<typeof useRecordingSession> & {
  segments: ReturnType<typeof useTranscription>["segments"];
  /** True while this session is capturing or paused. */
  isLive: (sessionId: string) => boolean;
  /** True while any meeting is capturing or paused. */
  live: boolean;
  /** Starts a new note and recording; resolves to the new session id. */
  startNewNote: () => Promise<string | null>;
  stopWithStats: () => Promise<void>;
};

const RecorderContext = createContext<Recorder | null>(null);

export function useRecorder(): Recorder {
  const recorder = useContext(RecorderContext);
  if (!recorder) throw new Error("useRecorder must be used inside RecorderProvider");
  return recorder;
}

/**
 * Owns the one recording session for the whole app so it survives navigation,
 * and drives the floating pill (shown whenever a meeting is recording or paused).
 */
export function RecorderProvider({
  children,
  onOpenNote,
}: {
  children: ReactNode;
  onOpenNote: (sessionId: string) => void;
}) {
  const session = useRecordingSession();
  const { segments, resetSegments } = useTranscription(session.sessionId);
  const models = useModelReadiness();
  const [pendingStart, setPendingStart] = useState<((id: string | null) => void) | null>(null);
  const [selfName, setSelfName] = useState<string | null>(null);

  useEffect(() => {
    ipc.getSpeakerSettings().then((s) => setSelfName(s.self_name)).catch(() => {});
  }, []);

  const recent = useMemo<NubLine[]>(
    () =>
      segments
        .filter((s) => s.text.trim())
        .slice(-PILL_RECENT_LINES)
        .map((s) => {
          const speaker = speakerOf(s);
          return {
            id: s.segment_id,
            speaker: speakerLabel(speaker, selfName),
            self: speaker.kind === "self",
            text: s.text.trim(),
          };
        }),
    [segments, selfName],
  );

  const { status, elapsed, chunkCount, startNew, pause, resume, stop } = session;
  const live = status === "RECORDING" || status === "PAUSED";

  const begin = useCallback(
    async (title: string) => {
      resetSegments();
      const id = await startNew(title);
      if (id) onOpenNote(id);
      return id;
    },
    [resetSegments, startNew, onOpenNote],
  );

  const startNewNote = useCallback(async () => {
    if (models.allReady) return begin("");
    return new Promise<string | null>((resolve) => setPendingStart(() => resolve));
  }, [models.allReady, begin]);

  const stopWithStats = useCallback(
    () => stop({ durationSec: elapsed, chunkCount, liveSegmentCount: segments.length }),
    [stop, elapsed, chunkCount, segments.length],
  );

  useTrayStatus(status);
  useTrayActions({
    start: () => {
      if (!live) void startNewNote();
    },
    pause: () => void pause(),
    resume: () => void resume(),
    stop: () => void stopWithStats(),
    quit: () => {
      void (async () => {
        if (live) await stopWithStats().catch((e) => console.error("[tray] stop before quit failed:", e));
        await exit(0);
      })();
    },
  });

  useNubBridge(
    {
      status,
      elapsedSec: elapsed,
      recent,
    },
    live,
    {
      pause: () => void pause(),
      resume: () => void resume(),
      stop: () => void stopWithStats(),
    },
  );

  const sessionId = session.sessionId;
  const value = useMemo<Recorder>(
    () => ({
      ...session,
      sessionId,
      segments,
      isLive: (id: string) => live && id === sessionId,
      live,
      startNewNote,
      stopWithStats,
    }),
    [session, sessionId, segments, live, startNewNote, stopWithStats],
  );

  return (
    <RecorderContext.Provider value={value}>
      {children}
      {pendingStart && (
        <StartMeetingDialog
          onStart={(title) => {
            const resolve = pendingStart;
            setPendingStart(null);
            void begin(title).then(resolve);
          }}
          onCancel={() => {
            pendingStart(null);
            setPendingStart(null);
          }}
        />
      )}
    </RecorderContext.Provider>
  );
}
