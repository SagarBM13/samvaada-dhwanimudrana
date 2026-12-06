import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type {
  NotesProvider,
  SessionRecord,
  TranscriptSegment,
  NoteRecord,
  JobRecord,
  NotesContent,
  SearchResult,
} from "../../types";
import * as ipc from "../../storage/ipc";
import { useAiNotesSetup } from "../../notes/useAiNotesSetup";
import { AiNotesChooser } from "../../components/AiNotesChooser";
import "./HistoryScreen.css";

type DetailTab = "transcript" | "notes" | "jobs";

interface HistoryScreenProps {
  active?: boolean;
}

export function HistoryScreen({ active }: HistoryScreenProps) {
  const [sessions, setSessions] = useState<SessionRecord[]>([]);
  const [selected, setSelected] = useState<SessionRecord | null>(null);
  const [tab, setTab] = useState<DetailTab>("transcript");

  // List data
  const [searchQuery, setSearchQuery] = useState("");
  const [searchResults, setSearchResults] = useState<SearchResult[] | null>(
    null,
  );
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Detail data
  const [segments, setSegments] = useState<TranscriptSegment[]>([]);
  const [notes, setNotes] = useState<NoteRecord[]>([]);
  const [jobs, setJobs] = useState<JobRecord[]>([]);
  const [loading, setLoading] = useState(false);
  const [title, setTitle] = useState("");
  const [renaming, setRenaming] = useState(false);

  // Notes generation
  const aiNotes = useAiNotesSetup();
  const [selectedProvider, setSelectedProvider] = useState<NotesProvider>("local");
  // Shown instead of an error when the chosen way of making notes isn't set up.
  const [showNotesChooser, setShowNotesChooser] = useState(false);

  // Default to the user's saved choice once it loads.
  const savedChoice = aiNotes.setup?.provider;
  useEffect(() => {
    if (savedChoice && savedChoice !== "skipped") setSelectedProvider(savedChoice);
  }, [savedChoice]);
  const [generating, setGenerating] = useState(false);
  const [notesError, setNotesError] = useState<string | null>(null);
  const notesPollRef = useRef<ReturnType<typeof setInterval> | null>(null);

  // Toast
  const [toast, setToast] = useState<string | null>(null);

  useEffect(() => {
    if (active !== false) {
      void ipc.listSessions().then(setSessions);
    }
  }, [active]);

  // Session list search with debounce
  useEffect(() => {
    if (searchTimer.current) clearTimeout(searchTimer.current);
    if (!searchQuery.trim()) {
      setSearchResults(null);
      return;
    }
    searchTimer.current = setTimeout(async () => {
      try {
        const r = await ipc.searchTranscript(searchQuery);
        setSearchResults(r);
      } catch {
        setSearchResults([]);
      }
    }, 300);
    return () => {
      if (searchTimer.current) clearTimeout(searchTimer.current);
    };
  }, [searchQuery]);

  const openSession = useCallback(async (session: SessionRecord) => {
    setSelected(session);
    setTab("transcript");
    setLoading(true);
    setSegments([]);
    setNotes([]);
    setJobs([]);
    setNotesError(null);
    if (notesPollRef.current) {
      clearInterval(notesPollRef.current);
      notesPollRef.current = null;
    }

    try {
      const [segs, ns, js] = await Promise.all([
        ipc.getTranscriptSegments(session.session_id),
        ipc.listNotes(session.session_id),
        ipc.listJobsForSession(session.session_id),
      ]);
      setSegments(
        segs
          .filter((s) => s.is_final)
          .sort((a, b) => a.start_time_sec - b.start_time_sec),
      );
      setNotes(ns);
      setJobs(js);
      setTitle(session.title ?? "");
    } finally {
      setLoading(false);
    }
  }, []);

  // Poll notes/jobs every 3s while generating
  useEffect(() => {
    if (!generating || !selected) return;
    notesPollRef.current = setInterval(async () => {
      const [ns, js] = await Promise.all([
        ipc.listNotes(selected.session_id),
        ipc.listJobsForSession(selected.session_id),
      ]);
      setNotes(ns);
      setJobs(js);
      const inFlight = ns.some(
        (n) => n.status === "pending" || n.status === "generating",
      );
      if (!inFlight) {
        setGenerating(false);
        if (notesPollRef.current) {
          clearInterval(notesPollRef.current);
          notesPollRef.current = null;
        }
      }
    }, 3000);
    return () => {
      if (notesPollRef.current) clearInterval(notesPollRef.current);
    };
  }, [generating, selected]);

  const handleGenerateNotes = async () => {
    if (!selected) return;
    if (!aiNotes.isReady(selectedProvider)) {
      setShowNotesChooser(true);
      return;
    }
    setShowNotesChooser(false);
    setGenerating(true);
    setNotesError(null);
    try {
      await ipc.generateNotes(selected.session_id, selectedProvider);
      const [ns, js] = await Promise.all([
        ipc.listNotes(selected.session_id),
        ipc.listJobsForSession(selected.session_id),
      ]);
      setNotes(ns);
      setJobs(js);
    } catch (e) {
      setNotesError(e instanceof Error ? e.message : String(e));
      setGenerating(false);
    }
  };

  const handleRetryJob = async (jobId: number) => {
    await ipc.retryJob(jobId);
    if (!selected) return;
    const js = await ipc.listJobsForSession(selected.session_id);
    setJobs(js);
    showToast("Job re-queued");
  };

  const handleDelete = async (sessionId: string) => {
    if (!confirm("Delete this session and all its data?")) return;
    await ipc.deleteSession(sessionId);
    setSessions((prev) => prev.filter((s) => s.session_id !== sessionId));
    if (selected?.session_id === sessionId) {
      setSelected(null);
      setSegments([]);
      setNotes([]);
      setJobs([]);
    }
  };

  const handleRename = async () => {
    if (!selected || !title.trim()) return;
    setRenaming(true);
    try {
      const newTitle = title.trim();
      await ipc.renameSession(selected.session_id, newTitle);
      const rename = (s: SessionRecord) =>
        s.session_id === selected.session_id ? { ...s, title: newTitle } : s;
      setSessions((prev) => prev.map(rename));
      setSelected((prev) => prev && rename(prev));
      setTitle(newTitle);
      showToast("Renamed");
    } finally {
      setRenaming(false);
    }
  };

  const handleExportTxt = async () => {
    if (!selected) return;
    try {
      const text = await ipc.exportTranscript(selected.session_id, "txt");
      downloadBlob(
        text,
        `transcript-${selected.session_id.slice(0, 8)}.txt`,
        "text/plain",
      );
      showToast("Exported TXT");
    } catch (e) {
      showToast(`Error: ${e}`);
    }
  };

  const handleExportMarkdown = async () => {
    if (!selected) return;
    try {
      const md = await ipc.exportMarkdown(selected.session_id);
      downloadBlob(
        md,
        `meeting-${selected.session_id.slice(0, 8)}.md`,
        "text/markdown",
      );
      showToast("Exported Markdown");
    } catch (e) {
      showToast(`Error: ${e}`);
    }
  };

  const showToast = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast(null), 2500);
  };

  // Filtered list for sidebar
  const displaySessions = searchResults
    ? sessions.filter((s) =>
        searchResults.some((r) => r.session_id === s.session_id),
      )
    : sessions;

  return (
    <div className="history-screen">
      {toast && <div className="history-toast">{toast}</div>}

      {/* ── Sidebar ── */}
      <aside className="history-list">
        <div className="history-search-wrap">
          <input
            className="history-search"
            type="search"
            placeholder="Search transcripts…"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
          />
        </div>

        {displaySessions.length === 0 && !searchQuery && (
          <div className="history-empty">No recordings yet.</div>
        )}
        {displaySessions.length === 0 && searchQuery && (
          <div className="history-empty">No matches.</div>
        )}

        {displaySessions.map((s) => (
          <div
            key={s.session_id}
            className={`history-item ${selected?.session_id === s.session_id ? "selected" : ""}`}
            onClick={() => void openSession(s)}
          >
            <div className={`history-item-title ${s.title ? "" : "untitled"}`}>
              {s.title || "Untitled meeting"}
            </div>
            <div className="history-item-date">
              {new Date(s.started_at).toLocaleString()}
            </div>
            <div className="history-item-meta">
              <span className={`status-badge ${s.status}`}>{s.status}</span>
              {s.duration_sec != null && (
                <span className="duration">
                  {Math.floor(s.duration_sec / 60)}m{" "}
                  {Math.round(s.duration_sec % 60)}s
                </span>
              )}
            </div>
            <button
              className="action-btn danger"
              onClick={(e) => {
                e.stopPropagation();
                void handleDelete(s.session_id);
              }}
            >
              Delete
            </button>
          </div>
        ))}
      </aside>

      {/* ── Detail panel ── */}
      <section className="history-detail">
        {!selected && (
          <div className="history-detail-empty">
            Select a recording to view details.
          </div>
        )}

        {selected && (
          <>
            {/* Header */}
            <div className="detail-header">
              <div className="detail-rename">
                <input
                  className="detail-title-input"
                  value={title}
                  placeholder="Untitled Meeting"
                  onChange={(e) => setTitle(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && void handleRename()}
                />
                <button
                  className="detail-rename-btn"
                  disabled={renaming}
                  onClick={() => void handleRename()}
                >
                  {renaming ? "…" : "Rename"}
                </button>
              </div>
              <div className="detail-meta">
                {new Date(selected.started_at).toLocaleString()}
                {selected.duration_sec != null && (
                  <>
                    {" "}
                    · {Math.floor(selected.duration_sec / 60)}m{" "}
                    {Math.round(selected.duration_sec % 60)}s
                  </>
                )}
              </div>
            </div>

            {/* Tabs */}
            <div className="detail-tabs">
              {(["transcript", "notes", "jobs"] as DetailTab[]).map((t) => (
                <button
                  key={t}
                  className={`detail-tab ${tab === t ? "active" : ""}`}
                  onClick={() => setTab(t)}
                >
                  {t.charAt(0).toUpperCase() + t.slice(1)}
                  {t === "jobs" && jobs.some((j) => j.state === "failed") && (
                    <span className="tab-err-dot" />
                  )}
                </button>
              ))}
            </div>

            {loading && <div className="detail-loading">Loading…</div>}

            {/* Transcript tab */}
            {!loading && tab === "transcript" && (
              <div className="detail-body">
                <div className="detail-actions">
                  <button
                    className="action-btn"
                    onClick={() => void handleExportTxt()}
                  >
                    Export TXT
                  </button>
                  <button
                    className="action-btn"
                    onClick={() => void handleExportMarkdown()}
                  >
                    Export Markdown
                  </button>
                </div>
                {segments.length === 0 && (
                  <div className="detail-empty">No transcript segments.</div>
                )}
                {segments.map((seg) => (
                  <div key={seg.segment_id} className="segment-row">
                    <span className="segment-time">
                      {fmt(seg.start_time_sec)}
                    </span>
                    <span className={`segment-src ${seg.source}`}>
                      {seg.source === "microphone" ? "🎤" : "🔊"}
                    </span>
                    {seg.speaker_name && (
                      <span className="segment-speaker">{seg.speaker_name}</span>
                    )}
                    <span className="segment-text">{seg.text}</span>
                  </div>
                ))}
              </div>
            )}

            {/* Notes tab */}
            {!loading && tab === "notes" && (
              <NotesPanel
                notes={notes}
                generating={generating}
                error={notesError}
                selectedProvider={selectedProvider}
                onProviderChange={setSelectedProvider}
                onGenerate={() => void handleGenerateNotes()}
                chooser={
                  showNotesChooser ? (
                    <div className="notes-chooser">
                      <p className="notes-hint">
                        Choose how to make AI notes. When it shows Ready, click
                        Generate Notes again.
                      </p>
                      <AiNotesChooser notes={aiNotes} />
                    </div>
                  ) : null
                }
              />
            )}

            {/* Jobs tab */}
            {!loading && tab === "jobs" && (
              <div className="detail-body">
                {jobs.length === 0 && (
                  <div className="detail-empty">No background jobs.</div>
                )}
                {jobs.map((job) => (
                  <div key={job.id} className={`job-row job-${job.state}`}>
                    <div className="job-info">
                      <span className="job-type">
                        {job.job_type.replace("_", " ")}
                      </span>
                      <span className={`job-state state-${job.state}`}>
                        {job.state}
                      </span>
                      {job.attempts > 0 && (
                        <span className="job-attempts">
                          attempt {job.attempts}
                        </span>
                      )}
                    </div>
                    {job.error_detail && (
                      <div className="job-error">{job.error_detail}</div>
                    )}
                    {job.state === "failed" && (
                      <button
                        className="action-btn"
                        onClick={() => void handleRetryJob(job.id)}
                      >
                        Retry
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )}
          </>
        )}
      </section>
    </div>
  );
}

// ── Notes panel ───────────────────────────────────────────────────────────────

interface NotesPanelProps {
  notes: NoteRecord[];
  generating: boolean;
  error: string | null;
  selectedProvider: NotesProvider;
  chooser: ReactNode;
  onProviderChange: (p: NotesProvider) => void;
  onGenerate: () => void;
}

function NotesPanel({
  notes,
  generating,
  error,
  selectedProvider,
  onProviderChange,
  onGenerate,
  chooser,
}: NotesPanelProps) {
  const complete = notes.find((n) => n.status === "complete");
  const inFlight = notes.find(
    (n) => n.status === "pending" || n.status === "generating",
  );
  const failed =
    !inFlight && !complete && notes.find((n) => n.status === "failed");

  if (inFlight || generating) {
    return (
      <div className="detail-body detail-empty">
        <div className="notes-spinner" />
        Generating notes…
      </div>
    );
  }

  if (complete?.summary_json) {
    let parsed: NotesContent | null = null;
    try {
      parsed = JSON.parse(complete.summary_json) as NotesContent;
    } catch {
      /* ignore */
    }
    if (parsed) {
      return (
        <div className="detail-body notes-view">
          <div className="notes-meta">
            Generated by <strong>{complete.model_id ?? "unknown"}</strong> via{" "}
            {complete.provider}
          </div>
          <section className="notes-section">
            <h4>Summary</h4>
            <p>{parsed.summary}</p>
          </section>
          {parsed.decisions.length > 0 && (
            <section className="notes-section">
              <h4>Decisions</h4>
              <ul>
                {parsed.decisions.map((d, i) => (
                  <li key={i}>{d}</li>
                ))}
              </ul>
            </section>
          )}
          {parsed.action_items.length > 0 && (
            <section className="notes-section">
              <h4>Action Items</h4>
              <ul>
                {parsed.action_items.map((a, i) => (
                  <li key={i}>
                    <span className="action-task">{a.task}</span>
                    {a.owner && a.owner !== "unassigned" && (
                      <span className="action-owner"> — {a.owner}</span>
                    )}
                  </li>
                ))}
              </ul>
            </section>
          )}
          {parsed.open_questions.length > 0 && (
            <section className="notes-section">
              <h4>Open Questions</h4>
              <ul>
                {parsed.open_questions.map((q, i) => (
                  <li key={i}>{q}</li>
                ))}
              </ul>
            </section>
          )}
        </div>
      );
    }
  }

  return (
    <div className="detail-body notes-generate">
      {failed && (
        <div className="notes-error">
          Last attempt failed: {failed.error_detail}
        </div>
      )}
      {error && <div className="notes-error">{error}</div>}
      <p className="notes-hint">
        Generate AI meeting notes — summary, decisions, action items, and open
        questions.
      </p>
      <div className="notes-provider-row">
        <label className="notes-provider-label">Provider</label>
        <select
          className="notes-provider-select"
          value={selectedProvider}
          onChange={(e) =>
            onProviderChange(e.target.value as NotesProvider)
          }
        >
          <option value="local">On this computer</option>
          <option value="groq">Groq</option>
          <option value="gemini">Google Gemini</option>
        </select>
      </div>
      {selectedProvider !== "local" && (
        <p className="notes-consent">
          ⚠️ Selecting a hosted provider will send your transcript to{" "}
          {selectedProvider === "groq" ? "Groq" : "Google"}. Your API key is
          stored locally in the OS keychain.
        </p>
      )}
      {chooser}
      <button
        className="btn-primary"
        onClick={onGenerate}
        disabled={generating}
      >
        Generate Notes
      </button>
    </div>
  );
}

// ── Helpers ───────────────────────────────────────────────────────────────────

function fmt(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function downloadBlob(content: string, filename: string, type: string) {
  const blob = new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}
