import { useEffect, useMemo, useRef, useState } from "react";
import type { PermissionState, SearchResult, SessionRecord } from "../types";
import * as ipc from "../storage/ipc";
import type { SystemAudioPermissionStatus } from "../storage/ipc";
import { useRecorder } from "../recorder/RecorderProvider";
import { RecoveryBanner } from "../components/RecoveryBanner";
import { PermissionBanner } from "../components/PermissionBanner";
import { attendeeSummary, groupByDay, meetingTitle, timeOfDay } from "../meeting/format";
import "./HomeScreen.css";

interface Props {
  sessions: SessionRecord[];
  onOpen: (sessionId: string) => void;
  onDeleted: () => void;
}

function platform(): "macos" | "linux" | "windows" | "unknown" {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes("mac")) return "macos";
  if (ua.includes("linux")) return "linux";
  if (ua.includes("win")) return "windows";
  return "unknown";
}

export function HomeScreen({ sessions, onOpen, onDeleted }: Props) {
  const recorder = useRecorder();
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<SearchResult[] | null>(null);
  const [permission, setPermission] = useState<SystemAudioPermissionStatus>({
    state: "unknown" as PermissionState,
    message: "",
  });
  const searchTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    ipc.checkSystemAudioPermission().then(setPermission).catch(() => {});
  }, []);

  useEffect(() => {
    clearTimeout(searchTimer.current);
    const q = query.trim();
    if (!q) {
      setMatches(null);
      return;
    }
    searchTimer.current = setTimeout(() => {
      ipc.searchTranscript(q).then(setMatches).catch(() => setMatches([]));
    }, 250);
    return () => clearTimeout(searchTimer.current);
  }, [query]);

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return sessions;
    const hit = new Set(matches?.map((m) => m.session_id));
    return sessions.filter((s) => hit.has(s.session_id) || meetingTitle(s).toLowerCase().includes(q));
  }, [sessions, query, matches]);

  const snippets = useMemo(() => {
    const out = new Map<string, string>();
    for (const m of matches ?? []) if (!out.has(m.session_id)) out.set(m.session_id, m.snippet);
    return out;
  }, [matches]);

  const groups = groupByDay(visible);
  const starting = recorder.busy === "start";
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);

  const importAudio = async () => {
    setImportError(null);
    setImporting(true);
    try {
      const imported = await ipc.importAudio();
      if (imported) {
        onDeleted();
        onOpen(imported.session_id);
      }
    } catch (e) {
      setImportError(e instanceof Error ? e.message : String(e));
    } finally {
      setImporting(false);
    }
  };

  const remove = async (s: SessionRecord) => {
    const ok = await ipc
      .confirmAction(`Delete “${meetingTitle(s)}”?`, "This deletes the recording, transcript and notes.", "Delete")
      .catch(() => false);
    if (!ok) return;
    await ipc.deleteSession(s.session_id).catch(() => {});
    onDeleted();
  };

  return (
    <div className="home">
      <div className="home__column">
        <header className="home__header">
          <h1 className="home__title">Home</h1>
          <button
            className="btn btn--ghost btn--lg home__import"
            onClick={() => void importAudio()}
            disabled={importing}
            title="Make a note from an audio file (MP3, M4A, WAV, FLAC…)"
          >
            {importing ? "Importing…" : "Import audio"}
          </button>
          <button
            className="btn btn--primary btn--lg"
            onClick={() => void recorder.startNewNote()}
            disabled={recorder.busy !== null || recorder.status === "RECORDING" || recorder.status === "PAUSED"}
          >
            <PlusIcon />
            {starting ? "Starting…" : "New note"}
          </button>
        </header>

        {importError && <p className="home__error" role="alert">{importError}</p>}

        <PermissionBanner state={permission.state} message={permission.message} platform={platform()} />

        {recorder.resumableSession && recorder.status === "INITIALIZING" && (
          <RecoveryBanner
            startedAt={recorder.resumableSession.started_at}
            durationSec={recorder.resumableDurationSec}
            onContinue={() => void recorder.continueExisting().then((id) => id && onOpen(id))}
            onDiscard={() => void recorder.discardExisting().then(onDeleted)}
          />
        )}

        <div className="home__search">
          <SearchIcon />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search meetings and transcripts"
            aria-label="Search meetings and transcripts"
          />
        </div>

        {groups.length === 0 && (
          <div className="home__empty">
            {query.trim() ? "No meetings match your search." : "Your notes will appear here. Press New note to start recording."}
          </div>
        )}

        {groups.map((g) => (
          <section key={g.label}>
            <div className="note-date-header" data-testid="note-date-header">
              {g.label}
            </div>
            {g.sessions.map((s) => (
              <NoteRow
                key={s.session_id}
                session={s}
                live={recorder.isLive(s.session_id)}
                snippet={snippets.get(s.session_id)}
                onOpen={() => onOpen(s.session_id)}
                onDelete={() => void remove(s)}
              />
            ))}
          </section>
        ))}
      </div>
    </div>
  );
}

function NoteRow({
  session,
  live,
  snippet,
  onOpen,
  onDelete,
}: {
  session: SessionRecord;
  live: boolean;
  snippet?: string;
  onOpen: () => void;
  onDelete: () => void;
}) {
  return (
    <div className="note-row" data-testid="note-list-item">
      <button className="note-row__line" onClick={onOpen}>
        <span className="note-row__avatar" aria-hidden="true">
          <NoteIcon />
        </span>
        <span className="note-row__text">
          <span className="note-row__title">{meetingTitle(session)}</span>
          <span className={`note-row__subtitle ${live ? "is-live" : ""}`}>
            {live ? "Transcribing" : attendeeSummary(session.participants ?? [])}
          </span>
          {snippet && <span className="note-row__snippet">{snippet}</span>}
        </span>
        <span className="note-row__time">{timeOfDay(session.started_at)}</span>
      </button>
      {!live && (
        <div className="note-row__menu">
          <button className="note-row__menu-btn" onClick={onDelete} title="Delete note" aria-label="Delete note">
            <TrashIcon />
          </button>
        </div>
      )}
    </div>
  );
}

function PlusIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" aria-hidden="true">
      <path d="M7 2.5v9M2.5 7h9" />
    </svg>
  );
}

function SearchIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <circle cx="6.25" cy="6.25" r="4.25" />
      <path d="m9.5 9.5 3 3" strokeLinecap="round" />
    </svg>
  );
}

function NoteIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <rect x="3" y="2" width="10" height="12" rx="2" />
      <path d="M5.75 5.5h4.5M5.75 8h4.5M5.75 10.5h2.5" strokeLinecap="round" />
    </svg>
  );
}

function TrashIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true">
      <path d="M2.75 4.25h10.5M6.25 4.25V2.75h3.5v1.5M4.25 4.25l.6 8.4a1 1 0 0 0 1 .93h4.3a1 1 0 0 0 1-.93l.6-8.4" />
    </svg>
  );
}
