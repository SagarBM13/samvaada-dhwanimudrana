import { useMemo, type ReactElement } from "react";
import type { NoteRecord } from "../types";
import { parseNotes } from "../notes/markdown";

interface Props {
  note: NoteRecord | undefined;
  userNotes: string;
  generating: boolean;
  onRetry: () => void;
}

export function enhanceStatus(userNotes: string, started: boolean): string {
  if (!started) return "Analyzing transcript";
  return userNotes.trim().length > 20 ? "Enhancing notes" : "Writing notes";
}

/**
 * The AI notes: lines the model wrote are grey, lines that restate the user's
 * own notes stay black. While generating, the user's lines pulse as seeds.
 */
export function EnhancedNotes({ note, userNotes, generating, onRetry }: Props) {
  const blocks = useMemo(
    () => (note?.summary_md ? parseNotes(note.summary_md, userNotes) : []),
    [note?.summary_md, userNotes],
  );
  const seeds = useMemo(
    () =>
      userNotes
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean)
        .slice(0, 12),
    [userNotes],
  );

  if (generating) {
    return (
      <div className="pane pane--second" id="summary-generating">
        {seeds.length > 0 ? (
          <ul>
            {seeds.map((line, i) => (
              <li key={i} className="grayscale-text-pulse" style={{ animationDelay: `${i * 140}ms` }}>
                {line.replace(/^[-*]\s*/, "")}
              </li>
            ))}
          </ul>
        ) : (
          <div className="notes-skeleton" aria-hidden="true">
            {[72, 88, 64, 80, 56].map((w, i) => (
              <span key={i} style={{ width: `${w}%`, animationDelay: `${i * 140}ms` }} />
            ))}
          </div>
        )}
      </div>
    );
  }

  if (note?.status === "failed") {
    return (
      <div className="pane notes-state">
        <p className="notes-state__title">Failed to enhance notes</p>
        <p className="notes-state__body">Your original notes and transcript are safe.</p>
        {note.error_detail && <p className="notes-state__detail">{note.error_detail}</p>}
        <button className="btn btn--danger btn--lg" onClick={onRetry}>
          Retry generating notes
        </button>
      </div>
    );
  }

  if (blocks.length === 0) {
    return (
      <p className="pane notes-empty">
        No notes were generated for this meeting yet. Press Generate notes when the meeting is over.
      </p>
    );
  }

  return (
    <article className="pane pane--second enhanced" id="panel-editor">
      {renderBlocks(blocks)}
      {note?.model_id && <p className="enhanced__credit">Written on this computer by {note.model_id}</p>}
    </article>
  );
}

function renderBlocks(blocks: ReturnType<typeof parseNotes>) {
  const out: ReactElement[] = [];
  let list: ReactElement[] = [];
  const flush = () => {
    if (list.length) out.push(<ul key={`ul-${out.length}`}>{list}</ul>);
    list = [];
  };
  blocks.forEach((b, i) => {
    if (b.kind === "bullet") {
      list.push(
        <li key={i} data-generated={b.generated} style={b.depth ? { marginLeft: b.depth * 18 } : undefined}>
          {b.text}
        </li>,
      );
      return;
    }
    flush();
    if (b.kind === "heading") {
      const H = (`h${b.level}` as "h1" | "h2" | "h3");
      out.push(
        <H key={i} className="heading" data-generated={b.generated}>
          {b.text}
        </H>,
      );
    } else {
      out.push(
        <p key={i} data-generated={b.generated}>
          {b.text}
        </p>,
      );
    }
  });
  flush();
  return out;
}
