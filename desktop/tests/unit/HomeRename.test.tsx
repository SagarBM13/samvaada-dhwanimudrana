import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import type { SessionRecord } from "../../src/types";

vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
vi.mock("../../src/recorder/RecorderProvider", () => ({
  useRecorder: () => ({
    busy: null,
    status: "IDLE",
    startNewNote: vi.fn(),
    resumableSession: null,
    resumableDurationSec: 0,
    continueExisting: vi.fn(),
    discardExisting: vi.fn(),
    isLive: () => false,
  }),
}));

import { HomeScreen } from "../../src/home/HomeScreen";
import { fakeBackend } from "./fakeBackend";

const session: SessionRecord = {
  session_id: "m1",
  status: "stopped",
  started_at: Date.now(),
  has_meeting_audio: true,
  title: "Weekly sync",
  participants: [],
};

function renderHome() {
  const onOpen = vi.fn();
  const onChanged = vi.fn();
  const backend = fakeBackend({
    cmd_check_system_audio_permission: { state: "granted", message: "" },
    cmd_rename_session: null,
  });
  render(<HomeScreen sessions={[session]} onOpen={onOpen} onChanged={onChanged} />);
  return { backend, onOpen, onChanged };
}

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("HomeScreen: rename a meeting", () => {
  it("saves the new name typed in the list", async () => {
    const { backend, onOpen, onChanged } = renderHome();
    await userEvent.click(screen.getByRole("button", { name: "Rename note" }));
    const input = screen.getByRole("textbox", { name: "Meeting name" });
    expect(input).toHaveValue("Weekly sync");

    await userEvent.clear(input);
    await userEvent.type(input, "Design review{Enter}");

    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(backend.called("cmd_rename_session").map((c) => c.args)).toEqual([
      { input: { session_id: "m1", title: "Design review" } },
    ]);
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("keeps the old name when editing is cancelled", async () => {
    const { backend } = renderHome();
    await userEvent.click(screen.getByRole("button", { name: "Rename note" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Meeting name" }), " notes{Escape}");

    expect(screen.queryByRole("textbox", { name: "Meeting name" })).not.toBeInTheDocument();
    expect(backend.called("cmd_rename_session")).toHaveLength(0);
  });
});
