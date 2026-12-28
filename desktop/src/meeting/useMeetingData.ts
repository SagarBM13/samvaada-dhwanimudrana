import { useCallback, useEffect, useRef, useState } from "react";
import type { JobRecord, NoteRecord, TranscriptSegment } from "../types";
import * as ipc from "../storage/ipc";

const POLL_MS = 2500;
const SAVE_DEBOUNCE_MS = 600;

function inFlight(notes: NoteRecord[]): boolean {
  return notes.some((n) => n.status === "pending" || n.status === "generating");
}

function transcribing(jobs: JobRecord[]): boolean {
  return jobs.some(
    (j) => j.job_type === "final_transcribe" && (j.state === "queued" || j.state === "running"),
  );
}

/**
 * Stored data for one meeting: transcript, notes, background jobs and the
 * user's own notepad (autosaved). Polls while notes or the full transcript
 * are still being produced.
 */
export function useMeetingData(sessionId: string, live: boolean) {
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [notes, setNotes] = useState<NoteRecord[]>([]);
  const [jobs, setJobs] = useState<JobRecord[]>([]);
  const [userNotes, setUserNotesState] = useState("");
  const [loaded, setLoaded] = useState(false);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pendingSave = useRef<string | null>(null);
  const jobsRef = useRef<JobRecord[]>([]);

  const loadSegments = useCallback(async () => {
    const segs = await ipc.getMeetingTranscript(sessionId);
    setSegments([...segs].sort((a, b) => a.start_time_sec - b.start_time_sec));
  }, [sessionId]);

  const refresh = useCallback(async () => {
    const [ns, js] = await Promise.all([ipc.listNotes(sessionId), ipc.listJobsForSession(sessionId)]);
    setNotes([...ns].sort((a, b) => b.id - a.id));
    const finishedTranscript = transcribing(jobsRef.current) && !transcribing(js);
    jobsRef.current = js;
    setJobs(js);
    if (finishedTranscript) await loadSegments();
  }, [sessionId, loadSegments]);

  useEffect(() => {
    let cancelled = false;
    setLoaded(false);
    jobsRef.current = [];
    setSegments([]);
    setNotes([]);
    setJobs([]);
    Promise.all([loadSegments(), refresh(), ipc.getUserNotes(sessionId).then(setUserNotesState)])
      .catch(() => {})
      .finally(() => !cancelled && setLoaded(true));
    return () => {
      cancelled = true;
    };
  }, [sessionId, loadSegments, refresh]);

  const wasLive = useRef(live);
  useEffect(() => {
    if (wasLive.current && !live) void Promise.all([loadSegments(), refresh()]).catch(() => {});
    wasLive.current = live;
  }, [live, loadSegments, refresh]);

  const busy = inFlight(notes) || transcribing(jobs);
  useEffect(() => {
    if (!busy) return;
    const t = setInterval(() => void refresh().catch(() => {}), POLL_MS);
    return () => clearInterval(t);
  }, [busy, refresh]);

  const flushUserNotes = useCallback(async () => {
    clearTimeout(saveTimer.current);
    const text = pendingSave.current;
    pendingSave.current = null;
    if (text !== null) await ipc.setUserNotes(sessionId, text);
  }, [sessionId]);

  const setUserNotes = useCallback(
    (text: string) => {
      setUserNotesState(text);
      pendingSave.current = text;
      clearTimeout(saveTimer.current);
      saveTimer.current = setTimeout(() => void flushUserNotes().catch(() => {}), SAVE_DEBOUNCE_MS);
    },
    [flushUserNotes],
  );

  useEffect(() => () => void flushUserNotes().catch(() => {}), [flushUserNotes]);

  return {
    loaded,
    segments,
    notes,
    jobs,
    userNotes,
    setUserNotes,
    flushUserNotes,
    refresh,
    isTranscribing: transcribing(jobs),
    notesInFlight: inFlight(notes),
  };
}
