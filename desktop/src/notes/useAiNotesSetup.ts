/**
 * useAiNotesSetup — how the user wants AI notes made (on this computer, or a
 * provider such as Groq, Gemini, OpenAI, Claude, OpenRouter, Ollama or a
 * custom server), the local model download, models and saved API keys.
 * Shared by the first-run setup, Settings and the notes panel.
 */
import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as ipc from "../storage/ipc";
import type { AiNotesSetup, LocalModelVariant, NotesChoice, NotesProvider, ProviderSettings, RemoteProvider } from "../types";

export interface AiNotesSetupState {
  setup: AiNotesSetup | null;
  error: string | null;
  provider: (id: RemoteProvider) => ProviderSettings | undefined;
  /** True when notes can be generated with `provider` right now. */
  isReady: (provider: NotesProvider) => boolean;
  chooseLocal: () => Promise<void>;
  chooseLocalModel: (variant: LocalModelVariant) => Promise<void>;
  saveKey: (provider: RemoteProvider, key: string) => Promise<void>;
  saveSettings: (provider: RemoteProvider, model: string, baseUrl: string | null) => Promise<boolean>;
  choose: (choice: NotesChoice) => Promise<void>;
}

/** Whether a provider has what it needs: a key if required, an address and a model. */
export function providerReady(p: ProviderSettings): boolean {
  return (!p.needs_key || p.has_key) && !!p.base_url && p.model.trim().length > 0;
}

export function useAiNotesSetup(): AiNotesSetupState {
  const [setup, setSetup] = useState<AiNotesSetup | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setSetup(await ipc.getAiNotesSetup());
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

  const attempt = useCallback(
    async (work: () => Promise<void>): Promise<boolean> => {
      setError(null);
      try {
        await work();
        await refresh();
        return true;
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e));
        return false;
      }
    },
    [refresh],
  );

  const choose = useCallback(
    async (choice: NotesChoice) => {
      await attempt(() => ipc.setAiNotesProvider(choice));
    },
    [attempt],
  );

  const chooseLocal = useCallback(async () => {
    await attempt(async () => {
      await ipc.setAiNotesProvider("local");
      await ipc.downloadLocalAi();
    });
  }, [attempt]);

  const chooseLocalModel = useCallback(
    async (variant: LocalModelVariant) => {
      await attempt(() => ipc.setLocalAiModel(variant));
    },
    [attempt],
  );

  const saveKey = useCallback(
    async (provider: RemoteProvider, key: string) => {
      await attempt(async () => {
        await ipc.setApiKey(provider, key.trim());
        await ipc.setAiNotesProvider(provider);
      });
    },
    [attempt],
  );

  const saveSettings = useCallback(
    (provider: RemoteProvider, model: string, baseUrl: string | null) =>
      attempt(() => ipc.setProviderSettings(provider, model, baseUrl)),
    [attempt],
  );

  const provider = useCallback((id: RemoteProvider) => setup?.providers.find((p) => p.id === id), [setup]);

  const isReady = useCallback(
    (id: NotesProvider) => {
      if (!setup) return false;
      if (id === "local") return setup.local.server_bundled && setup.local.model.state === "ready";
      const p = setup.providers.find((x) => x.id === id);
      return !!p && providerReady(p);
    },
    [setup],
  );

  return { setup, error, provider, isReady, chooseLocal, chooseLocalModel, saveKey, saveSettings, choose };
}
