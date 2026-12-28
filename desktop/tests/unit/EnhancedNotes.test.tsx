import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { EnhancedNotes, creditLine } from "../../src/meeting/EnhancedNotes";
import type { NoteRecord } from "../../src/types";

const MD = "### Launch\n- Moves to March 17th\n\n### Next steps\n- Priya: tell beta customers";

function note(over: Partial<NoteRecord> = {}): NoteRecord {
  return {
    id: 7,
    session_id: "s",
    summary_md: MD,
    provider: "local",
    model_id: "gemma-3-4b-it-q4_k_m",
    template: null,
    edited_at: null,
    status: "complete",
    error_detail: null,
    created_at: 0,
    ...over,
  };
}

function renderNotes(onSave = vi.fn().mockResolvedValue(undefined), n = note(), templateLabel?: string) {
  render(
    <EnhancedNotes note={n} userNotes="" generating={false} onRetry={() => {}} onSave={onSave} templateLabel={templateLabel} />,
  );
  return onSave;
}

afterEach(cleanup);

describe("EnhancedNotes", () => {
  it("credits the writer, template and edit", () => {
    expect(creditLine(note())).toBe("Written on this computer by gemma-3-4b-it-q4_k_m");
    expect(creditLine(note({ provider: "groq", model_id: "llama-3.1-8b-instant" }), "Standup")).toBe(
      "Written by llama-3.1-8b-instant · Standup template",
    );
    expect(creditLine(note({ edited_at: 1 }))).toMatch(/· edited$/);
  });

  it("shows the notes with their credit and an Edit button", () => {
    renderNotes(undefined, note(), "Retrospective");
    expect(screen.getByRole("heading", { name: "Launch" })).toBeInTheDocument();
    expect(screen.getByText("Moves to March 17th")).toBeInTheDocument();
    expect(screen.getByText(/Retrospective template/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeInTheDocument();
  });

  it("edits the Markdown and saves it", async () => {
    const onSave = renderNotes();
    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    const editor = screen.getByRole("textbox", { name: "Edit notes" });
    expect(editor).toHaveValue(MD);
    expect(editor).toHaveFocus();

    await userEvent.clear(editor);
    await userEvent.type(editor, "### Launch{enter}- Moves to March 24th");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(onSave).toHaveBeenCalledWith("### Launch\n- Moves to March 24th");
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit notes" })).not.toBeInTheDocument());
  });

  it("saves with Cmd+Enter and cancels with Escape without saving", async () => {
    const onSave = renderNotes();
    await userEvent.dblClick(screen.getByText("Moves to March 17th"));
    await userEvent.type(screen.getByRole("textbox", { name: "Edit notes" }), "!{Escape}");
    expect(onSave).not.toHaveBeenCalled();
    expect(screen.getByText("Moves to March 17th")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Edit notes" }), "!{Meta>}{Enter}{/Meta}");
    expect(onSave).toHaveBeenCalledWith(`${MD}!`);
  });

  it("keeps the edit open and explains when saving fails", async () => {
    renderNotes(vi.fn().mockRejectedValue(new Error("These notes are still being written or no longer exist.")));
    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Edit notes" }), "x");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText(/still being written/)).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Edit notes" })).toHaveValue(`${MD}x`);
  });
});
