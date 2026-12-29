import { useEffect, useRef, useState } from "react";
import type { NoteTemplate, SessionRecord } from "../types";
import * as ipc from "../storage/ipc";
import { useRecorder } from "../recorder/RecorderProvider";
import { useAiNotesSetup } from "../notes/useAiNotesSetup";
import { AiNotesChooser } from "../components/AiNotesChooser";
import { AudioBars } from "../components/AudioBars";
import { formatElapsed } from "../nub/bridge";
import { useMeetingData } from "./useMeetingData";
import { NoteTabs, SparkleIcon, type NoteTab } from "./NoteTabs";
import { EnhancedNotes, enhanceStatus } from "./EnhancedNotes";
import { TranscriptTab } from "./TranscriptTab";
import { PlaybackBar, usePlaybackSrc } from "./PlaybackBar";
import { attendeeSummary, dayLabel, meetingTitle } from "./format";
import "./MeetingScreen.css";

interface Props {
  session: SessionRecord;
  onBack: () => void;
  onChanged: () => void;
}

const TEMPLATE_STORAGE_KEY = "notes.template";

export function exportBaseName(session: SessionRecord): string {
  return meetingTitle(session).replace(/[\\/:*?"<>|]+/g, "-");
}

export function MeetingScreen({ session, onBack, onChanged }: Props) {
  const id = session.session_id;
  const recorder = useRecorder();
  const live = recorder.isLive(id);
  const data = useMeetingData(id, live);
  const aiNotes = useAiNotesSetup();
  const listening = live && recorder.status === "RECORDING";
  const paused = live && recorder.status === "PAUSED";
  const latest = data.notes[0];
  const generating = data.notesInFlight;
  const hasNotes = latest?.status === "complete" && !!latest.summary_md;

  const [tab, setTab] = useState<NoteTab>("private");
  const [title, setTitle] = useState(session.title ?? "");
  const [chooser, setChooser] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [selfName, setSelfName] = useState<string | null>(null);
  const [templates, setTemplates] = useState<NoteTemplate[]>([]);
  const [template, setTemplate] = useState(() => localStorage.getItem(TEMPLATE_STORAGE_KEY) ?? "");
  const playbackSrc = usePlaybackSrc(id, live);
  const audio = useRef<HTMLAudioElement>(null);

  useEffect(() => {
    ipc.getSpeakerSettings().then((s) => setSelfName(s.self_name)).catch(() => {});
    ipc.listNoteTemplates().then(setTemplates).catch(() => {});
  }, []);

  const pickTemplate = (value: string) => {
    setTemplate(value);
    localStorage.setItem(TEMPLATE_STORAGE_KEY, value);
  };

  const seek = (sec: number) => {
    const el = audio.current;
    if (!el) return;
    el.currentTime = Math.max(0, sec);
    void el.play().catch(() => {});
  };

  const saveNotes = async (markdown: string) => {
    if (!latest) return;
    await ipc.updateNote(latest.id, markdown);
    await data.refresh();
  };
  const scroller = useRef<HTMLDivElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const wasGenerating = useRef(false);
  const pickedTab = useRef(false);

  useEffect(() => setTitle(session.title ?? ""), [session.title]);

  useEffect(() => {
    if (!data.loaded || pickedTab.current) return;
    pickedTab.current = true;
    if (!live && hasNotes) setTab("enhanced");
  }, [data.loaded, live, hasNotes]);

  useEffect(() => {
    if (wasGenerating.current && !generating && hasNotes) setTab("enhanced");
    wasGenerating.current = generating;
  }, [generating, hasNotes]);

  const flash = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast(null), 2500);
  };

  const saveTitle = async () => {
    const next = title.trim();
    if (next === (session.title ?? "").trim()) return;
    try {
      await ipc.renameSession(id, next);
      onChanged();
    } catch (e) {
      flash(`Couldn't rename: ${e}`);
    }
  };

  const generate = async () => {
    setError(null);
    const provider = aiNotes.setup?.provider;
    if (!provider || provider === "skipped" || !aiNotes.isReady(provider)) {
      setChooser(true);
      return;
    }
    if (hasNotes) {
      const ok = await ipc
        .confirmAction("Regenerate notes?", "This replaces the current AI notes.", "Regenerate")
        .catch(() => false);
      if (!ok) return;
    }
    setChooser(false);
    try {
      await data.flushUserNotes();
      await ipc.generateNotes(id, provider, templates.some((t) => t.id === template) ? template : null);
      setTab("enhanced");
      await data.refresh();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const redoTranscript = async () => {
    setExportOpen(false);
    const ok = await ipc
      .confirmAction(
        "Redo transcript?",
        "The saved audio is transcribed again and replaces the current transcript. Your notes are kept.",
        "Redo",
      )
      .catch(() => false);
    if (!ok) return;
    try {
      await ipc.retranscribe(id);
      setTab("transcript");
      await data.refresh();
    } catch (e) {
      flash(`Couldn't redo the transcript: ${e}`);
    }
  };

  const exportAs = async (kind: "md" | "txt") => {
    setExportOpen(false);
    try {
      const contents = kind === "md" ? await ipc.exportMarkdown(id) : await ipc.exportTranscript(id, "txt");
      const name = kind === "md" ? `${exportBaseName(session)}.md` : `${exportBaseName(session)} transcript.txt`;
      if (await ipc.saveTextFile(name, kind, contents)) flash("Saved");
    } catch (e) {
      flash(`Couldn't export: ${e}`);
    }
  };

  const segments = live ? recorder.segments : data.segments;
  const userHasNotes = data.userNotes.trim().length > 20;
  const showGenerate = !live && !generating && !data.isTranscribing && segments.length > 0;
  const generateLabel = userHasNotes ? "Enhance notes" : "Generate notes";

  return (
    <div className="meeting">
      <div className="meeting__toolbar" data-tauri-drag-region>
        <button className="icon-btn" onClick={onBack} title="Back to Home" aria-label="Back to Home">
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M10 3.5 5.5 8l4.5 4.5" />
          </svg>
        </button>
        <div className="meeting__toolbar-end">
          <div className="menu-anchor">
            <button className="btn btn--ghost btn--md" onClick={() => setExportOpen((o) => !o)} aria-expanded={exportOpen}>
              More
            </button>
            {exportOpen && (
              <div className="menu" role="menu" onMouseLeave={() => setExportOpen(false)}>
                <button role="menuitem" onClick={() => void exportAs("md")}>Notes and transcript (.md)</button>
                <button role="menuitem" onClick={() => void exportAs("txt")}>Transcript only (.txt)</button>
                <div className="menu__divider" role="separator" />
                <button role="menuitem" disabled={live || data.isTranscribing} onClick={() => void redoTranscript()}>
                  Redo transcript
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <div className="meeting__scroll" id="document-scroll-container" ref={scroller}>
        <div className="meeting__page">
          <header className="note-header">
            <div className="note-title-row">
              <input
                className="note-title"
                value={title}
                placeholder="New note"
                maxLength={200}
                onChange={(e) => setTitle(e.target.value)}
                onBlur={() => void saveTitle()}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void saveTitle();
                    setTab("private");
                    requestAnimationFrame(() => editor.current?.focus());
                  }
                  if (e.key === "Escape") onBack();
                }}
              />
            </div>
            <div className="note-meta">
              <NoteTabs value={tab} onChange={setTab} />
              <span className="meta-chip">
                <CalendarIcon />
                {dayLabel(session.started_at)}
                <PeopleIcon />
                {attendeeSummary(session.participants ?? [])}
              </span>
              {showGenerate && (
                <div className="note-actions">
                  {templates.length > 0 && (
                    <select
                      className="template-select"
                      value={templates.some((t) => t.id === template) ? template : ""}
                      onChange={(e) => pickTemplate(e.target.value)}
                      title="How the notes are laid out"
                      aria-label="Notes template"
                    >
                      <option value="">Auto layout</option>
                      {templates.map((t) => (
                        <option key={t.id} value={t.id}>
                          {t.label}
                        </option>
                      ))}
                    </select>
                  )}
                  <button className="btn btn--accent btn--md generate-btn" onClick={() => void generate()}>
                    <SparkleIcon />
                    {hasNotes ? "Regenerate" : generateLabel}
                  </button>
                </div>
              )}
            </div>
          </header>

          {(error || chooser) && (
            <div className="meeting__notice">
              {error && <p className="meeting__error">{error}</p>}
              {chooser && (
                <>
                  <p className="meeting__hint">Choose how to make AI notes. When it shows Ready, press {generateLabel} again.</p>
                  <AiNotesChooser notes={aiNotes} />
                </>
              )}
            </div>
          )}

          <div className={`meeting__body meeting__body--${tab}`}>
            {tab === "private" && (
              <div className="note-column">
                <textarea
                  ref={editor}
                  className="editor"
                  value={data.userNotes}
                  onChange={(e) => data.setUserNotes(e.target.value)}
                  placeholder={live ? "Write notes. Rough bullets are fine — they'll shape the AI notes." : "Write notes"}
                  spellCheck
                />
              </div>
            )}
            {tab === "enhanced" && (
              <>
                {generating && (
                  <div
                    className="enhance-status"
                    role="status"
                    data-slot="enhance-note-card"
                    onClick={() => scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" })}
                  >
                    <span className="enhance-status__spinner" />
                    {enhanceStatus(data.userNotes, latest?.status === "generating")}
                  </div>
                )}
                <EnhancedNotes
                  note={latest}
                  userNotes={data.userNotes}
                  generating={generating}
                  onRetry={() => void generate()}
                  onSave={saveNotes}
                  templateLabel={templates.find((t) => t.id === latest?.template)?.label}
                />
              </>
            )}
            {tab === "transcript" && (
              <div className="transcript-tab-content">
                <TranscriptTab
                  segments={segments}
                  startedAt={session.started_at}
                  listening={listening}
                  paused={paused}
                  selfName={selfName}
                  scroller={scroller}
                  onSeek={playbackSrc ? seek : undefined}
                />
                {data.isTranscribing && <p className="transcript-refining">Improving the transcript…</p>}
              </div>
            )}
          </div>
        </div>
      </div>

      <div className="meeting__fade" aria-hidden="true" />
      {live && <RecordingBar onShowTranscript={() => setTab(tab === "transcript" ? "private" : "transcript")} transcriptOpen={tab === "transcript"} />}
      {!live && playbackSrc && <PlaybackBar src={playbackSrc} audio={audio} />}
      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}

function RecordingBar({ onShowTranscript, transcriptOpen }: { onShowTranscript: () => void; transcriptOpen: boolean }) {
  const r = useRecorder();
  const paused = r.status === "PAUSED";
  return (
    <div className="bottom-bar" role="toolbar" aria-label="Recording controls">
      <div className="bottom-bar__row">
        <button className="bottom-bar__meter" onClick={onShowTranscript} title={transcriptOpen ? "Hide transcript" : "Show transcript"}>
          <AudioBars paused={paused} />
          <span className="bottom-bar__time">{formatElapsed(r.elapsed)}</span>
          <svg className={`bottom-bar__chevron ${transcriptOpen ? "is-open" : ""}`} width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" aria-hidden="true">
            <path d="m3 7.5 3-3 3 3" />
          </svg>
        </button>
        <span className="bottom-bar__state">{paused ? "Paused" : "Transcribing"}</span>
        <div className="bottom-bar__actions">
          <button
            className="btn btn--outline btn--md"
            disabled={r.busy !== null}
            onClick={() => void (paused ? r.resume() : r.pause())}
          >
            {r.busy === "pause" ? "Pausing…" : r.busy === "resume" ? "Resuming…" : paused ? "Resume" : "Pause"}
          </button>
          <button className="btn btn--primary btn--md" disabled={r.busy !== null} onClick={() => void r.stopWithStats()}>
            <span className="stop-square" aria-hidden="true" />
            {r.busy === "stop" ? "Stopping…" : "Stop"}
          </button>
        </div>
      </div>
      {r.errors.length > 0 && (
        <div className="bottom-bar__errors">
          {r.errors.map((e) => (
            <p key={e.message}>{e.message}</p>
          ))}
        </div>
      )}
    </div>
  );
}

function CalendarIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <rect x="2.5" y="3.5" width="11" height="10" rx="2" />
      <path d="M2.5 6.5h11M5.5 2v3M10.5 2v3" strokeLinecap="round" />
    </svg>
  );
}

function PeopleIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <circle cx="6" cy="5.5" r="2.25" />
      <path d="M2 13c.4-2.2 2-3.5 4-3.5s3.6 1.3 4 3.5M10.5 3.5a2.25 2.25 0 0 1 0 4.25M12 9.75c1 .5 1.7 1.6 2 3.25" strokeLinecap="round" />
    </svg>
  );
}
