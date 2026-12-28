import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";

vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

import { AiNotesChooser } from "../../src/components/AiNotesChooser";
import { useAiNotesSetup } from "../../src/notes/useAiNotesSetup";
import type { AiNotesSetup } from "../../src/types";
import { aiSetup, fakeBackend } from "./fakeBackend";

function Chooser() {
  return <AiNotesChooser notes={useAiNotesSetup()} />;
}

/** Renders the chooser over a backend whose setup can change between calls. */
async function renderWith(initial: AiNotesSetup, extra: Record<string, unknown> = {}) {
  let setup = initial;
  const backend = fakeBackend({
    cmd_get_ai_notes_setup: () => setup,
    ...extra,
  });
  render(<Chooser />);
  await screen.findByText("On this computer");
  return { backend, update: (next: AiNotesSetup) => (setup = next) };
}

const card = (title: string) => screen.getByText(title, { selector: ".ai-option-title" }).closest(".ai-option") as HTMLElement;

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("AiNotesChooser", () => {
  it("shows the built-in, Groq and Gemini options as before, with more providers folded away", async () => {
    await renderWith(aiSetup({ provider: "local" }));
    expect(within(card("On this computer")).getByText("✓ Ready")).toBeInTheDocument();
    expect(card("Groq")).toBeInTheDocument();
    expect(card("Google Gemini")).toBeInTheDocument();
    expect(screen.queryByText("OpenAI", { selector: ".ai-option-title" })).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: /More providers/ }));
    for (const title of ["OpenAI", "Claude", "OpenRouter", "Ollama", "Custom server"]) {
      expect(card(title)).toBeInTheDocument();
    }
  });

  it("opens more providers by itself when one of them is in use", async () => {
    await renderWith(aiSetup({ provider: "claude", keys: ["claude"] }));
    expect(within(card("Claude")).getByText("✓ Ready")).toBeInTheDocument();
  });

  it("offers Standard and Light and marks the one suited to this computer", async () => {
    const { backend } = await renderWith(aiSetup({ recommended: "light" }), { cmd_set_local_ai_model: null });
    const light = screen.getByRole("radio", { name: /Light · 1\.2 GB/ });
    expect(screen.getByRole("radio", { name: /Standard · 2\.3 GB/ })).toHaveAttribute("aria-checked", "true");
    expect(light).toHaveTextContent("best for this computer");

    await userEvent.click(light);
    await waitFor(() => expect(backend.called("cmd_set_local_ai_model")).toHaveLength(1));
    expect(backend.called("cmd_set_local_ai_model")[0]!.args).toEqual({ variant: "light" });
  });

  it("shows the terms of the chosen local model", async () => {
    await renderWith(aiSetup({ variant: "standard" }));
    expect(screen.getByText(/Gemma is provided under and subject to the Gemma Terms of Use found at ai\.google\.dev\/gemma\/terms/)).toBeInTheDocument();
    cleanup();
    await renderWith(aiSetup({ variant: "light" }));
    expect(screen.getByText("Light uses Qwen 3.5 2B, under the Apache 2.0 licence.")).toBeInTheDocument();
    expect(screen.queryByText(/Gemma Terms of Use/)).not.toBeInTheDocument();
  });

  it("locks the model choice while a model downloads", async () => {
    await renderWith(aiSetup({ model: { state: "downloading", percent: 40 } }));
    expect(screen.getByRole("radio", { name: /Light/ })).toBeDisabled();
    expect(screen.getByText(/Downloading… 40%/)).toBeInTheDocument();
  });

  it("saves a different model for Groq", async () => {
    const { backend } = await renderWith(aiSetup({ provider: "groq", keys: ["groq"] }), { cmd_set_provider_settings: null });
    const groq = card("Groq");
    expect(within(groq).getByText("llama-3.1-8b-instant")).toBeInTheDocument();

    await userEvent.click(within(groq).getByRole("button", { name: "Change" }));
    const model = within(groq).getByLabelText("Model");
    await userEvent.clear(model);
    await userEvent.type(model, "llama-3.3-70b-versatile");
    await userEvent.click(within(groq).getByRole("button", { name: "Save" }));

    await waitFor(() => expect(backend.called("cmd_set_provider_settings")).toHaveLength(1));
    expect(backend.called("cmd_set_provider_settings")[0]!.args).toEqual({
      provider: "groq",
      model: "llama-3.3-70b-versatile",
      baseUrl: null,
    });
  });

  it("asks for a key before a hosted provider can be used, then selects it", async () => {
    const { backend, update } = await renderWith(aiSetup({ provider: "local" }), {
      cmd_set_api_key: null,
      cmd_set_ai_notes_provider: null,
    });
    await userEvent.click(screen.getByRole("button", { name: /More providers/ }));
    const openai = card("OpenAI");
    expect(within(openai).queryByRole("button", { name: "Use this" })).not.toBeInTheDocument();

    update(aiSetup({ provider: "openai", keys: ["openai"] }));
    await userEvent.type(within(openai).getByPlaceholderText("Paste API key…"), "sk-test");
    await userEvent.click(within(openai).getByRole("button", { name: "Save" }));

    await waitFor(() => expect(within(card("OpenAI")).getByText("✓ Ready")).toBeInTheDocument());
    expect(backend.called("cmd_set_api_key")[0]!.args).toEqual({ input: { provider: "openai", key: "sk-test" } });
    expect(backend.called("cmd_set_ai_notes_provider")[0]!.args).toEqual({ provider: "openai" });
  });

  it("lets Ollama be used without a key", async () => {
    const { backend } = await renderWith(aiSetup({ provider: "local" }), { cmd_set_ai_notes_provider: null });
    await userEvent.click(screen.getByRole("button", { name: /More providers/ }));
    const ollama = card("Ollama");
    expect(within(ollama).getByText(/localhost:11434/)).toBeInTheDocument();

    await userEvent.click(within(ollama).getByRole("button", { name: "Use this" }));
    await waitFor(() => expect(backend.called("cmd_set_ai_notes_provider")[0]?.args).toEqual({ provider: "ollama" }));
  });

  it("asks for an address and model before a custom server can be used", async () => {
    const { backend } = await renderWith(aiSetup({ provider: "local" }), {
      cmd_set_provider_settings: null,
      cmd_set_api_key: null,
      cmd_set_ai_notes_provider: null,
    });
    await userEvent.click(screen.getByRole("button", { name: /More providers/ }));
    const custom = card("Custom server");
    expect(within(custom).queryByRole("button", { name: "Use this" })).not.toBeInTheDocument();
    expect(within(custom).queryByRole("button", { name: "Cancel" })).not.toBeInTheDocument();

    await userEvent.type(within(custom).getByLabelText("Server address"), "http://localhost:1234/v1");
    await userEvent.type(within(custom).getByLabelText("Model"), "qwen-7b");
    await userEvent.type(within(custom).getByLabelText("API key (optional)"), "secret");
    await userEvent.click(within(custom).getByRole("button", { name: "Save" }));

    await waitFor(() => expect(backend.called("cmd_set_api_key")).toHaveLength(1));
    expect(backend.called("cmd_set_provider_settings")[0]!.args).toEqual({
      provider: "custom",
      model: "qwen-7b",
      baseUrl: "http://localhost:1234/v1",
    });
  });

  it("shows the backend's refusal and keeps the form open", async () => {
    await renderWith(aiSetup({ provider: "local" }), {
      cmd_set_provider_settings: () => {
        throw new Error("The server address must start with http:// or https://.");
      },
    });
    await userEvent.click(screen.getByRole("button", { name: /More providers/ }));
    const custom = card("Custom server");
    await userEvent.type(within(custom).getByLabelText("Server address"), "ftp://x");
    await userEvent.type(within(custom).getByLabelText("Model"), "m");
    await userEvent.click(within(custom).getByRole("button", { name: "Save" }));

    expect(await screen.findByText(/must start with http/)).toBeInTheDocument();
    expect(within(card("Custom server")).getByLabelText("Server address")).toBeInTheDocument();
  });
});
