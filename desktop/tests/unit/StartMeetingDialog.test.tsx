import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";

// In-memory event bus: the installed mocks can't unregister listeners.
const handlers = vi.hoisted(() => new Map<string, Set<(ev: { payload: unknown }) => void>>());
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, fn: (ev: { payload: unknown }) => void) => {
    const set = handlers.get(name) ?? new Set();
    set.add(fn);
    handlers.set(name, set);
    return Promise.resolve(() => set.delete(fn));
  },
}));
const emit = async (name: string, payload: unknown) => {
  await act(async () => handlers.get(name)?.forEach((fn) => fn({ payload })));
};
import { StartMeetingDialog } from "../../src/components/StartMeetingDialog";

interface Backend {
  whisperInstalled: boolean;
  provider: string | null;
  notesModel: "ready" | "not_downloaded";
}

/** Fakes the Tauri commands the dialog uses; returns the commands called. */
function fakeBackend(b: Backend) {
  const calls: string[] = [];
  let resolveSetup: () => void = () => {};
  mockIPC(
    (cmd) => {
      calls.push(cmd);
      switch (cmd) {
        case "cmd_stt_model_status":
          return { installed: b.whisperInstalled, loaded: b.whisperInstalled, size_bytes: 190_085_487 };
        case "cmd_get_ai_notes_setup":
          return {
            provider: b.provider,
            local: { server_bundled: true, model: { state: b.notesModel }, model_size_bytes: 2_019_377_696 },
          };
        case "cmd_has_api_key":
          return false;
        case "cmd_stt_setup":
          return new Promise<void>((r) => (resolveSetup = r));
        default:
          return null;
      }
    },
  );
  return { calls, finishWhisper: () => resolveSetup() };
}

afterEach(() => {
  // Unmount first: hooks unlisten through the mocked IPC.
  cleanup();
  clearMocks();
  handlers.clear();
});

describe("StartMeetingDialog", () => {
  it("starts straight away when every model is ready", async () => {
    const { calls } = fakeBackend({ whisperInstalled: true, provider: "local", notesModel: "ready" });
    const onStart = vi.fn();
    render(<StartMeetingDialog onStart={onStart} onCancel={() => {}} />);

    const start = await screen.findByRole("button", { name: "Start Recording" });
    await userEvent.type(screen.getByRole("textbox"), "Weekly sync");
    await userEvent.click(start);

    expect(onStart).toHaveBeenCalledWith("Weekly sync");
    expect(screen.queryByText("Needed before you start")).toBeNull();
    expect(calls).not.toContain("cmd_stt_setup");
  });

  it("asks before downloading Whisper and starts once it is ready", async () => {
    const backend = fakeBackend({ whisperInstalled: false, provider: "groq", notesModel: "not_downloaded" });
    const onStart = vi.fn();
    render(<StartMeetingDialog onStart={onStart} onCancel={() => {}} />);

    expect(await screen.findByText("Transcription model")).toBeInTheDocument();
    expect(screen.getByText("190 MB")).toBeInTheDocument();
    // Hosted notes: the local notes model is not listed.
    expect(screen.queryByText("AI notes model")).toBeNull();
    expect(backend.calls).not.toContain("cmd_stt_setup");

    await userEvent.click(screen.getByRole("button", { name: "Download and start" }));
    expect(backend.calls).toContain("cmd_stt_setup");
    await emit("stt-model-progress", { percent: 40 });
    expect(await screen.findByText("Downloading… 40%")).toBeInTheDocument();
    expect(onStart).not.toHaveBeenCalled();

    backend.finishWhisper();
    await waitFor(() => expect(onStart).toHaveBeenCalledWith(""));
  });

  it("downloads a missing notes model in the background without holding up the recording", async () => {
    const { calls } = fakeBackend({ whisperInstalled: true, provider: "local", notesModel: "not_downloaded" });
    const onStart = vi.fn();
    render(<StartMeetingDialog onStart={onStart} onCancel={() => {}} />);

    expect(await screen.findByText("AI notes model")).toBeInTheDocument();
    expect(screen.queryByText("Transcription model")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Download and start" }));

    expect(calls).toContain("cmd_download_local_ai");
    await waitFor(() => expect(onStart).toHaveBeenCalledWith(""));
  });
});
