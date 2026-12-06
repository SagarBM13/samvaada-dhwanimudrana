/**
 * useAiNotesSetup — how the user wants AI notes made (on this computer, Groq
 * or Gemini), the local model download, and saved API keys. Shared by the
 * first-run setup, Settings and the notes panel.
 */
import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as ipc from "../storage/ipc";
import type { AiNotesSetup, NotesChoice, NotesProvider } from "../types";

export interface AiNotesSetupState {
  setup: AiNotesSetup | null;
  hasKey: Record<"groq" | "gemini", boolean>;
  error: string | null;
  /** True when notes can be generated with `provider` right now. */
  isReady: (provider: NotesProvider) => boolean;
  chooseLocal: () => Promise<void>;
  saveKey: (provider: "groq" | "gemini", key: string) => Promise<void>;
  choose: (choice: NotesChoice) => Promise<void>;
}

export function useAiNotesSetup(): AiNotesSetupState {
  const [setup, setSetup] = useState<AiNotesSetup | null>(null);
  const [hasKey, setHasKey] = useState({ groq: false, gemini: false });
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const [s, groq, gemini] = await Promise.all([
      ipc.getAiNotesSetup(),
      ipc.hasApiKey("groq"),
      ipc.hasApiKey("gemini"),
    ]);
    setSetup(s);
    setHasKey({ groq, gemini });
  }, []);

  useEffect(() => {
    void refresh();
    const unlisteners: Array<Promise<() => void>> = [
      listen<number>("local-ai-progress", (ev) => {
        setSetup((prev) =>
          prev && {
            ...prev,
            local: {
              ...prev.local,
              model: { state: "downloading", percent: ev.payload },
            },
          },
        );
      }),
      listen("local-ai-ready", () => {
        setError(null);
        void refresh();
      }),
      listen<string>("local-ai-error", (ev) => {
        setError(ev.payload);
        void refresh();
      }),
    ];
    return () => {
      unlisteners.forEach((p) => void p.then((fn) => fn()));
    };
  }, [refresh]);

  const choose = useCallback(
    async (choice: NotesChoice) => {
      await ipc.setAiNotesProvider(choice);
      await refresh();
    },
    [refresh],
  );

  const chooseLocal = useCallback(async () => {
    setError(null);
    await ipc.setAiNotesProvider("local");
    await ipc.downloadLocalAi();
    await refresh();
  }, [refresh]);

  const saveKey = useCallback(
    async (provider: "groq" | "gemini", key: string) => {
      setError(null);
      try {
        await ipc.setApiKey(provider, key.trim());
        await ipc.setAiNotesProvider(provider);
        await refresh();
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
      }
    },
    [refresh],
  );

  const isReady = useCallback(
    (provider: NotesProvider) => {
      if (!setup) return false;
      if (provider === "local") {
        return setup.local.server_bundled && setup.local.model.state === "ready";
      }
      return hasKey[provider];
    },
    [setup, hasKey],
  );

  return { setup, hasKey, error, isReady, chooseLocal, saveKey, choose };
}
