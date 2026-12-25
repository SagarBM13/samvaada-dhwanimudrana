import { useEffect, useRef, type ReactNode } from "react";
import "./Sidebar.css";

export const SIDEBAR_MIN = 192;
export const SIDEBAR_MAX = 330;
const WIDTH_KEY = "sidebar-width";

export function savedSidebarWidth(): number {
  const n = Number(localStorage.getItem(WIDTH_KEY));
  return Number.isFinite(n) && n >= SIDEBAR_MIN && n <= SIDEBAR_MAX ? n : SIDEBAR_MIN;
}

interface Props {
  open: boolean;
  width: number;
  onWidthChange: (w: number) => void;
  onToggle: () => void;
  children: ReactNode;
}

/** Resizable left sidebar (192–330 px, saved), hidden with width 0. */
export function Sidebar({ open, width, onWidthChange, onToggle, children }: Props) {
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => localStorage.setItem(WIDTH_KEY, String(width)), 300);
    return () => clearTimeout(saveTimer.current);
  }, [width]);

  const startResize = (e: React.PointerEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startW = width;
    const move = (ev: PointerEvent) =>
      onWidthChange(Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, startW + ev.clientX - startX)));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.classList.remove("is-resizing");
    };
    document.body.classList.add("is-resizing");
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <aside
      className={`sidebar ${open ? "" : "sidebar--closed"}`}
      style={{ "--sidebar-width": `${width}px` } as React.CSSProperties}
      aria-hidden={!open}
    >
      <div className="sidebar__inner">
        <div className="sidebar__header">
          <button className="icon-btn" onClick={onToggle} title="Close sidebar (⌘S)" aria-label="Close sidebar">
            <SidebarIcon />
          </button>
        </div>
        {children}
      </div>
      {open && <div className="sidebar__resize" onPointerDown={startResize} />}
    </aside>
  );
}

interface ItemProps {
  icon: ReactNode;
  label: string;
  current?: boolean;
  badge?: ReactNode;
  onClick: () => void;
}

export function SidebarItem({ icon, label, current, badge, onClick }: ItemProps) {
  return (
    <button className="side-item" aria-current={current ? "page" : undefined} onClick={onClick}>
      <span className="side-item__icon">{icon}</span>
      <span className="side-item__label">{label}</span>
      {badge}
    </button>
  );
}

export function SidebarIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <rect x="2" y="2.75" width="12" height="10.5" rx="2.25" />
      <path d="M6 3v10" />
    </svg>
  );
}

export function HomeIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.75 7 8 2.75 13.25 7v5.5a.75.75 0 0 1-.75.75H9.5V9.75h-3v3.5H3.5a.75.75 0 0 1-.75-.75V7Z" />
    </svg>
  );
}

export function SettingsIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <circle cx="8" cy="8" r="2.1" />
      <path d="M8 1.75v1.6M8 12.65v1.6M14.25 8h-1.6M3.35 8h-1.6M12.42 3.58l-1.13 1.13M4.71 11.29l-1.13 1.13M12.42 12.42l-1.13-1.13M4.71 4.71 3.58 3.58" strokeLinecap="round" />
    </svg>
  );
}
