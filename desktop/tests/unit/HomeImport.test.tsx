import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";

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
  }),
}));

import { HomeScreen } from "../../src/home/HomeScreen";
import { fakeBackend } from "./fakeBackend";

function renderHome(importAudio: unknown) {
  const onOpen = vi.fn();
  const onDeleted = vi.fn();
  const backend = fakeBackend({
    cmd_check_system_audio_permission: { state: "granted", message: "" },
    cmd_import_audio: importAudio,
  });
  render(<HomeScreen sessions={[]} onOpen={onOpen} onDeleted={onDeleted} />);
  return { backend, onOpen, onDeleted };
}

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("HomeScreen: import audio", () => {
  it("opens the new meeting made from the chosen file", async () => {
    let finish: (v: unknown) => void = () => {};
    const { onOpen, onDeleted } = renderHome(() => new Promise((r) => (finish = r)));
    await userEvent.click(screen.getByRole("button", { name: "Import audio" }));
    expect(screen.getByRole("button", { name: "Importing…" })).toBeDisabled();

    finish({ session_id: "imported-1" });
    await waitFor(() => expect(onOpen).toHaveBeenCalledWith("imported-1"));
    expect(onDeleted).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Import audio" })).toBeEnabled();
  });

  it("does nothing when the file picker is cancelled", async () => {
    const { backend, onOpen } = renderHome(null);
    await userEvent.click(screen.getByRole("button", { name: "Import audio" }));
    await waitFor(() => expect(backend.called("cmd_import_audio")).toHaveLength(1));
    expect(onOpen).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("explains a file that can't be imported", async () => {
    const { onOpen } = renderHome(() => {
      throw new Error("This file can't be read as audio. Try an MP3, M4A, WAV or FLAC file.");
    });
    await userEvent.click(screen.getByRole("button", { name: "Import audio" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("can't be read as audio");
    expect(onOpen).not.toHaveBeenCalled();
  });
});
