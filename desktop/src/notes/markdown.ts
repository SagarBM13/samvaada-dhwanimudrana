/** One rendered line of meeting notes. */
export type NoteBlock =
  | { kind: "heading"; level: 1 | 2 | 3; text: string; generated: boolean }
  | { kind: "bullet"; depth: number; text: string; generated: boolean }
  | { kind: "paragraph"; text: string; generated: boolean };

const MATCH_THRESHOLD = 0.6;

function tokens(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/[*_`#>[\]()]/g, " ")
    .split(/[^\p{L}\p{N}']+/u)
    .filter((t) => t.length > 1);
}

/** Lines the user typed, as token sets, for matching against AI output. */
export function userLineTokens(userNotes: string): Set<string>[] {
  return userNotes
    .split("\n")
    .map((l) => l.replace(/^\s*(?:#+|[-*]|\d+\.)\s*/, ""))
    .map((l) => new Set(tokens(l)))
    .filter((s) => s.size > 0);
}

/**
 * True when an output line restates something the user typed: at least 60% of
 * the shorter line's words appear in the other.
 */
export function matchesUserLine(text: string, userLines: Set<string>[]): boolean {
  const words = new Set(tokens(text));
  if (words.size === 0) return false;
  return userLines.some((user) => {
    let shared = 0;
    for (const w of words) if (user.has(w)) shared++;
    return shared / Math.min(words.size, user.size) >= MATCH_THRESHOLD;
  });
}

/** Strips inline Markdown emphasis so lines read as plain text. */
export function plainInline(text: string): string {
  return text
    .replace(/\*\*(.+?)\*\*/g, "$1")
    .replace(/__(.+?)__/g, "$1")
    .replace(/(^|\W)\*(?!\s)(.+?)\*(?=\W|$)/g, "$1$2")
    .replace(/`([^`]+)`/g, "$1")
    .trim();
}

/**
 * Parses notes Markdown into blocks and marks each block `generated` unless
 * it matches a line from the user's own notes (shown grey vs black).
 */
export function parseNotes(markdown: string, userNotes = ""): NoteBlock[] {
  const userLines = userLineTokens(userNotes);
  const blocks: NoteBlock[] = [];
  for (const raw of markdown.split("\n")) {
    if (!raw.trim()) continue;
    const heading = raw.match(/^\s*(#{1,6})\s+(.*)$/);
    const bullet = raw.match(/^(\s*)(?:[-*+]|\d+\.)\s+(.*)$/);
    if (heading) {
      const text = plainInline(heading[2] ?? "");
      const level = Math.min(Math.max((heading[1] ?? "#").length - 2, 1), 3) as 1 | 2 | 3;
      blocks.push({ kind: "heading", level, text, generated: !matchesUserLine(text, userLines) });
    } else if (bullet) {
      const text = plainInline((bullet[2] ?? "").replace(/^\[[ xX]\]\s*/, ""));
      const depth = Math.floor((bullet[1] ?? "").replace(/\t/g, "  ").length / 2);
      blocks.push({ kind: "bullet", depth, text, generated: !matchesUserLine(text, userLines) });
    } else {
      const text = plainInline(raw);
      blocks.push({ kind: "paragraph", text, generated: !matchesUserLine(text, userLines) });
    }
  }
  return blocks;
}
