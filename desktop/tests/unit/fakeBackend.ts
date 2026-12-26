import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import type { AiNotesSetup, ProviderSettings, RemoteProvider } from "../../src/types";

export interface Call {
  cmd: string;
  args: Record<string, unknown>;
}

type Handler = (args: Record<string, unknown>) => unknown;

/**
 * Fakes Tauri commands: `handlers` answers by command name, anything else
 * returns null. Every call is recorded with its arguments.
 */
export function fakeBackend(handlers: Record<string, Handler | unknown>) {
  const calls: Call[] = [];
  mockConvertFileSrc("macos");
  mockIPC((cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    calls.push({ cmd, args: a });
    const h = handlers[cmd];
    return typeof h === "function" ? (h as Handler)(a) : (h ?? null);
  });
  return {
    calls,
    called: (cmd: string) => calls.filter((c) => c.cmd === cmd),
  };
}

const PROVIDER_DEFAULTS: Record<RemoteProvider, Omit<ProviderSettings, "id" | "has_key">> = {
  groq: { label: "Groq", model: "llama-3.1-8b-instant", default_model: "llama-3.1-8b-instant", base_url: "https://api.groq.com/openai/v1", base_url_editable: false, needs_key: true },
  gemini: { label: "Google Gemini", model: "gemini-2.0-flash", default_model: "gemini-2.0-flash", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", base_url_editable: false, needs_key: true },
  openai: { label: "OpenAI", model: "gpt-4.1-mini", default_model: "gpt-4.1-mini", base_url: "https://api.openai.com/v1", base_url_editable: false, needs_key: true },
  claude: { label: "Claude", model: "claude-haiku-5-5", default_model: "claude-haiku-5-5", base_url: "https://api.anthropic.com/v1", base_url_editable: false, needs_key: true },
  openrouter: { label: "OpenRouter", model: "openai/gpt-4.1-mini", default_model: "openai/gpt-4.1-mini", base_url: "https://openrouter.ai/api/v1", base_url_editable: false, needs_key: true },
  ollama: { label: "Ollama", model: "llama3.2", default_model: "llama3.2", base_url: "http://localhost:11434/v1", base_url_editable: true, needs_key: false },
  custom: { label: "Custom server", model: "", default_model: "", base_url: null, base_url_editable: true, needs_key: false },
};

/** An AI notes setup like the backend returns, with overrides. */
export function aiSetup(over: {
  provider?: string | null;
  keys?: RemoteProvider[];
  variant?: "standard" | "light";
  recommended?: "standard" | "light";
  model?: AiNotesSetup["local"]["model"];
} = {}): AiNotesSetup {
  const variant = over.variant ?? "standard";
  return {
    provider: (over.provider ?? null) as AiNotesSetup["provider"],
    local: {
      server_bundled: true,
      model: over.model ?? { state: "ready" },
      model_size_bytes: variant === "standard" ? 2_489_758_112 : 1_280_835_840,
      variant,
      recommended: over.recommended ?? "standard",
      memory_bytes: 17_179_869_184,
      options: [
        { variant: "standard", size_bytes: 2_489_758_112, installed: true },
        { variant: "light", size_bytes: 1_280_835_840, installed: false },
      ],
    },
    providers: (Object.keys(PROVIDER_DEFAULTS) as RemoteProvider[]).map((id) => ({
      id,
      ...PROVIDER_DEFAULTS[id],
      has_key: (over.keys ?? []).includes(id),
    })),
  };
}
