import "./SourceBadge.css";

interface Props {
  label: string;
  active: boolean;
  optional?: boolean;
  /** RMS audio level 0–1, shown as a live bar when active */
  level?: number;
}

export function SourceBadge({ label, active, optional, level = 0 }: Props) {
  return (
    <div
      className={`source-badge ${active ? "active" : ""} ${optional ? "optional" : ""}`}
    >
      <span className="source-dot" />
      <span className="source-label">{label}</span>
      {active && (
        <span className="source-level-wrap">
          <span
            className="source-level-bar"
            style={{ width: `${Math.round(Math.min(level, 1) * 100)}%` }}
          />
        </span>
      )}
    </div>
  );
}
