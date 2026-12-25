import { describe, expect, it } from "vitest";
import { matchesUserLine, parseNotes, userLineTokens } from "../../src/notes/markdown";

describe("parseNotes", () => {
  it("parses headings and nested bullets and strips emphasis", () => {
    const blocks = parseNotes("### Pricing\n- **Raise** plan to $20\n  - starts in May\n\nClosing words");
    expect(blocks).toEqual([
      { kind: "heading", level: 1, text: "Pricing", generated: true },
      { kind: "bullet", depth: 0, text: "Raise plan to $20", generated: true },
      { kind: "bullet", depth: 1, text: "starts in May", generated: true },
      { kind: "paragraph", text: "Closing words", generated: true },
    ]);
  });

  it("keeps lines that restate the user's notes un-generated", () => {
    const blocks = parseNotes("- Raise the plan price to $20 in May\n- Hire two engineers", "- plan price $20 may");
    expect(blocks.map((b) => b.generated)).toEqual([false, true]);
  });

  it("drops task checkboxes from bullets", () => {
    expect(parseNotes("- [ ] Sam: send deck")[0]).toMatchObject({ text: "Sam: send deck" });
  });
});

describe("matchesUserLine", () => {
  const user = userLineTokens("budget review\n\n# hiring plan");

  it("needs 60% overlap of the shorter line", () => {
    expect(matchesUserLine("We finished the budget review today", user)).toBe(true);
    expect(matchesUserLine("Budget is tight", user)).toBe(false);
  });

  it("never matches an empty line", () => {
    expect(matchesUserLine("—", user)).toBe(false);
    expect(matchesUserLine("anything", [])).toBe(false);
  });
});
