import type { ReactNode } from "react";

export type NoteTab = "private" | "enhanced" | "transcript";

const TAB_WIDTH: Record<NoteTab, number> = { private: 98, enhanced: 111, transcript: 104 };
const ICON_WIDTH = 32;
const ORDER: NoteTab[] = ["private", "enhanced", "transcript"];
const LABEL: Record<NoteTab, string> = { private: "My notes", enhanced: "Enhanced", transcript: "Transcript" };

interface Props {
  value: NoteTab;
  onChange: (tab: NoteTab) => void;
  hidden?: NoteTab[];
}

/** Sliding pill switcher: the active tab shows its label, others are icon-only. */
export function NoteTabs({ value, onChange, hidden = [] }: Props) {
  const tabs = ORDER.filter((t) => !hidden.includes(t));
  const widths = tabs.map((t) => (t === value ? TAB_WIDTH[t] : ICON_WIDTH));
  const index = Math.max(tabs.indexOf(value), 0);
  const offset = widths.slice(0, index).reduce((a, b) => a + b, 0);
  const total = widths.reduce((a, b) => a + b, 0);

  return (
    <div className="note-tabs" role="tablist" style={{ width: total }}>
      <span
        className="note-tabs__pill"
        style={{ width: widths[index], transform: `translateX(${offset}px)` }}
        aria-hidden="true"
      />
      <div className="note-tabs__row">
        {tabs.map((t, i) => (
          <button
            key={t}
            role="tab"
            aria-selected={t === value}
            className="note-tabs__btn"
            style={{ width: widths[i] }}
            title={t === value ? undefined : LABEL[t]}
            onClick={() => onChange(t)}
          >
            {ICON[t]}
            <span className="note-tabs__label">{LABEL[t]}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

const ICON: Record<NoteTab, ReactNode> = {
  private: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true">
      <path d="M10.75 2.75 13.25 5.25 6 12.5H3.5V10l7.25-7.25Z" strokeLinejoin="round" />
    </svg>
  ),
  enhanced: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <path d="M8 1.5c.3 2.9 1.6 4.2 4.5 4.5-2.9.3-4.2 1.6-4.5 4.5-.3-2.9-1.6-4.2-4.5-4.5 2.9-.3 4.2-1.6 4.5-4.5ZM12.5 10c.15 1.4.8 2.05 2.2 2.2-1.4.15-2.05.8-2.2 2.2-.15-1.4-.8-2.05-2.2-2.2 1.4-.15 2.05-.8 2.2-2.2Z" />
    </svg>
  ),
  transcript: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true">
      <path d="M3 4.5h10M3 8h7M3 11.5h8.5" />
    </svg>
  ),
};

export function SparkleIcon() {
  return <>{ICON.enhanced}</>;
}
