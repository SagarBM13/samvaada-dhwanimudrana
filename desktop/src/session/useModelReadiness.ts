/**
 * useModelReadiness — the models a new recording depends on, checked when
 * the Start dialog opens:
 *
 * - Whisper (always): transcribes the meeting offline.
 * - Local AI notes model: only when the user chose to make notes on this
 *   computer.
 *
 * `install()` downloads whatever is missing; progress comes from the same
 * events first-run setup uses.
 */
import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as ipc from "../storage/ipc";
import { useAiNotesSetup } from "../notes/useAiNotesSetup";

export type ModelRowState =
  | { state: "checking" }
  | { state: "ready" }
  | { state: "missing" }
  | { state: "downloading"; percent: number | null }
  | { state: "failed"; message: string };

export interface ModelRow {
  id: "whisper" | "notes";
  name: string;
  purpose: string;
  sizeBytes: number;
  /** Recording cannot start until this is ready. */
  blocksRecording: boolean;
  status: ModelRowState;
}

export interface ModelReadiness {
  /** Models that matter for this recording; empty while checking. */
  rows: ModelRow[];
  checking: boolean;
  /** Everything that blocks recording is ready. */
  canRecord: boolean;
  /** Every listed model is ready. */
  allReady: boolean;
  install: () => void;
}

export function useModelReadiness(): ModelReadiness {
  const aiNotes = useAiNotesSetup();
  const [whisper, setWhisper] = useState<ModelRowState>({ state: "checking" });
  const [whisperSize, setWhisperSize] = useState(0);

  useEffect(() => {
    let cancelled = false;
    void ipc
      .sttModelStatus()
      .then((s) => {
        if (cancelled) return;
        setWhisperSize(s.size_bytes);
        // Installed but not loaded is fixed by `install()` without a download.
        setWhisper(s.installed && s.loaded ? { state: "ready" } : { state: "missing" });
      })
      .catch((e) => !cancelled && setWhisper({ state: "failed", message: String(e) }));
    const unlisten = listen<{ percent: number }>("stt-model-progress", (ev) =>
      setWhisper((prev) =>
        prev.state === "ready" ? prev : { state: "downloading", percent: ev.payload.percent },
      ),
    );
    return () => {
      cancelled = true;
      void unlisten.then((fn) => fn());
    };
  }, []);

  const installWhisper = useCallback(() => {
    setWhisper({ state: "downloading", percent: null });
    ipc
      .sttSetup()
      .then(() => setWhisper({ state: "ready" }))
      .catch((e) =>
        setWhisper({ state: "failed", message: e instanceof Error ? e.message : String(e) }),
      );
  }, []);

  const rows: ModelRow[] = [];
  rows.push({
    id: "whisper",
    name: "Transcription model",
    purpose: "Turns speech into text on this computer.",
    sizeBytes: whisperSize,
    blocksRecording: true,
    status: whisper,
  });

  const setup = aiNotes.setup;
  const notesLocal = setup?.provider === "local" && setup.local.server_bundled;
  if (notesLocal) {
    const m = setup.local.model;
    rows.push({
      id: "notes",
      name: "AI notes model",
      purpose: "Writes meeting notes on this computer after the meeting.",
      sizeBytes: setup.local.model_size_bytes,
      // Needed after the meeting, not during it.
      blocksRecording: false,
      status:
        m.state === "ready"
          ? { state: "ready" }
          : m.state === "downloading"
            ? { state: "downloading", percent: m.percent }
            : m.state === "failed"
              ? { state: "failed", message: aiNotes.error ?? m.message }
              : { state: "missing" },
    });
  }

  const checking = setup === null || rows.some((r) => r.status.state === "checking");
  const canRecord = !checking && rows.every((r) => !r.blocksRecording || r.status.state === "ready");
  const allReady = !checking && rows.every((r) => r.status.state === "ready");

  const install = useCallback(() => {
    if (whisper.state === "missing" || whisper.state === "failed") installWhisper();
    const notesState = notesLocal ? setup?.local.model.state : undefined;
    if (notesState === "not_downloaded" || notesState === "failed") void ipc.downloadLocalAi();
  }, [whisper.state, installWhisper, notesLocal, setup]);

  return { rows, checking, canRecord, allReady, install };
}
