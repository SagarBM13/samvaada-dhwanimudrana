import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";

vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

const recorder = vi.hoisted(() => ({ liveId: null as string | null }));
vi.mock("../../src/recorder/RecorderProvider", () => ({
  useRecorder: () => ({
    isLive: (id: string) => id === recorder.liveId,
    status: recorder.liveId ? "RECORDING" : "IDLE",
    segments: [],
    busy: null,
    elapsed: 0,
    errors: [],
    pause: vi.fn(),
    resume: vi.fn(),
    stopWithStats: vi.fn(),
  }),
}));

import { MeetingScreen } from "../../src/meeting/MeetingScreen";
import type { NoteRecord, SessionRecord, TranscriptSegment } from "../../src/types";
import { aiSetup, fakeBackend } from "./fakeBackend";

const SESSION: SessionRecord = {
  session_id: "s1",
  status: "completed",
  started_at: Date.UTC(2026, 11, 22, 10, 0),
  has_meeting_audio: true,
  title: "Launch planning",
  participants: ["Priya"],
};

const SEGMENTS: TranscriptSegment[] = [
  { segment_id: "a", session_id: "s1", source: "microphone", start_time_sec: 2, text: "Three things today.", is_final: true },
  { segment_id: "b", session_id: "s1", source: "system_audio", start_time_sec: 75.5, text: "Move the launch to March 17th.", is_final: true, speaker_name: "Priya" },
];

const TEMPLATES = [
  { id: "standup", label: "Standup", headings: ["Updates", "Blockers", "Next steps"] },
  { id: "retrospective", label: "Retrospective", headings: ["What went well", "Next steps"] },
];

function completeNote(over: Partial<NoteRecord> = {}): NoteRecord {
  return {
    id: 3,
    session_id: "s1",
    summary_md: "### Launch\n- Moves to March 17th",
    provider: "local",
    model_id: "gemma-3-4b-it-q4_k_m",
    template: "standup",
    edited_at: null,
    status: "complete",
    error_detail: null,
    created_at: 1,
    ...over,
  };
}

function backendFor(opts: { notes?: NoteRecord[]; playback?: string | null; extra?: Record<string, unknown> } = {}) {
  let notes = opts.notes ?? [];
  const backend = fakeBackend({
    cmd_get_meeting_transcript: SEGMENTS,
    cmd_list_notes: () => notes,
    cmd_list_jobs_for_session: [],
    cmd_get_user_notes: "",
    cmd_get_speaker_settings: { supported: true, accessibility: "granted", self_name: "Sam" },
    cmd_list_note_templates: TEMPLATES,
    cmd_get_ai_notes_setup: aiSetup({ provider: "local" }),
    cmd_get_playback_audio: opts.playback === undefined ? "/data/sessions/s1/playback.wav" : opts.playback,
    cmd_confirm: true,
    ...opts.extra,
  });
  return { ...backend, setNotes: (n: NoteRecord[]) => (notes = n) };
}

const renderMeeting = () => render(<MeetingScreen session={SESSION} onBack={() => {}} onChanged={() => {}} />);

let playMock: ReturnType<typeof vi.fn>;
beforeEach(() => {
  recorder.liveId = null;
  localStorage.clear();
  playMock = vi.fn().mockResolvedValue(undefined);
  HTMLMediaElement.prototype.play = playMock as unknown as HTMLMediaElement["play"];
});

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("MeetingScreen: templates", () => {
  it("generates notes with the chosen template and remembers the choice", async () => {
    const backend = backendFor({ extra: { cmd_generate_notes: 9 } });
    renderMeeting();
    const select = await screen.findByRole("combobox", { name: "Notes template" });
    expect(select).toHaveValue("");
    expect(within(select).getAllByRole("option").map((o) => o.textContent)).toEqual(["Auto layout", "Standup", "Retrospective"]);

    await userEvent.selectOptions(select, "retrospective");
    await userEvent.click(screen.getByRole("button", { name: /Generate notes/ }));

    await waitFor(() => expect(backend.called("cmd_generate_notes")).toHaveLength(1));
    expect(backend.called("cmd_generate_notes")[0]!.args).toEqual({
      input: { session_id: "s1", provider: "local", template: "retrospective" },
    });
    expect(localStorage.getItem("notes.template")).toBe("retrospective");
  });

  it("keeps the existing prompt when Auto layout is chosen", async () => {
    localStorage.setItem("notes.template", "no-longer-offered");
    const backend = backendFor({ extra: { cmd_generate_notes: 9 } });
    renderMeeting();
    expect(await screen.findByRole("combobox", { name: "Notes template" })).toHaveValue("");
    await userEvent.click(screen.getByRole("button", { name: /Generate notes/ }));
    await waitFor(() => expect(backend.called("cmd_generate_notes")).toHaveLength(1));
    expect(backend.called("cmd_generate_notes")[0]!.args).toEqual({
      input: { session_id: "s1", provider: "local", template: null },
    });
  });
});

describe("MeetingScreen: editing notes", () => {
  it("saves an edit of the AI notes and shows it as edited", async () => {
    const backend = backendFor({ notes: [completeNote()], extra: { cmd_update_note: null } });
    renderMeeting();
    expect(await screen.findByText("Moves to March 17th")).toBeInTheDocument();
    expect(screen.getByText(/Standup template/)).toBeInTheDocument();

    backend.setNotes([completeNote({ summary_md: "### Launch\n- Moves to March 24th", edited_at: 2 })]);
    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    const editor = screen.getByRole("textbox", { name: "Edit notes" });
    await userEvent.clear(editor);
    await userEvent.type(editor, "### Launch{enter}- Moves to March 24th");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Moves to March 24th")).toBeInTheDocument();
    expect(screen.getByText(/· edited/)).toBeInTheDocument();
    expect(backend.called("cmd_update_note")[0]!.args).toEqual({ noteId: 3, summaryMd: "### Launch\n- Moves to March 24th" });
  });
});

describe("MeetingScreen: playback", () => {
  it("shows the player for a finished meeting and plays from a clicked transcript line", async () => {
    backendFor();
    renderMeeting();
    expect(await screen.findByRole("toolbar", { name: "Recording playback" })).toBeInTheDocument();

    await userEvent.click(screen.getByRole("tab", { name: /Transcript/ }));
    await userEvent.click(await screen.findByRole("button", { name: "Move the launch to March 17th." }));

    expect((document.querySelector("audio") as HTMLAudioElement).currentTime).toBe(75.5);
    expect(playMock).toHaveBeenCalled();
  });

  it("has no player and plain transcript lines when there is no saved audio", async () => {
    const backend = backendFor({ playback: null });
    renderMeeting();
    await waitFor(() => expect(backend.called("cmd_get_playback_audio")).toHaveLength(1));
    await userEvent.click(screen.getByRole("tab", { name: /Transcript/ }));
    expect(await screen.findByText("Move the launch to March 17th.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Move the launch to March 17th." })).not.toBeInTheDocument();
    expect(screen.queryByRole("toolbar", { name: "Recording playback" })).not.toBeInTheDocument();
  });

  it("shows recording controls, not the player, while the meeting records", async () => {
    recorder.liveId = "s1";
    const backend = backendFor();
    renderMeeting();
    expect(await screen.findByRole("toolbar", { name: "Recording controls" })).toBeInTheDocument();
    expect(screen.queryByRole("toolbar", { name: "Recording playback" })).not.toBeInTheDocument();
    expect(backend.called("cmd_get_playback_audio")).toHaveLength(0);
  });
});
