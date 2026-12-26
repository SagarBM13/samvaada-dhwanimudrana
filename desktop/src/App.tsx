import { useCallback, useEffect, useRef, useState } from "react";
import type { SessionRecord } from "./types";
import * as ipc from "./storage/ipc";
import { SettingsScreen } from "./screens/settings/SettingsScreen";
import { SetupGate } from "./screens/setup/SetupGate";
import { RecorderProvider, useRecorder } from "./recorder/RecorderProvider";
import { HomeScreen } from "./home/HomeScreen";
import { MeetingScreen } from "./meeting/MeetingScreen";
import { HomeIcon, SettingsIcon, Sidebar, SidebarIcon, SidebarItem, savedSidebarWidth } from "./layout/Sidebar";
import { meetingTitle } from "./meeting/format";
import { UpdateProvider, useAppUpdate } from "./update/UpdateProvider";
import { useTrayActions } from "./tray/useTray";
import { UpdateNotice } from "./update/UpdateNotice";
import "./App.css";

type Route = { name: "home" } | { name: "meeting"; id: string } | { name: "settings" };

const RECENT_COUNT = 8;

export default function App() {
  const [setupDone, setSetupDone] = useState(false);
  const [route, setRoute] = useState<Route>({ name: "home" });

  if (!setupDone) {
    return (
      <div className="app" style={{ flexDirection: "column" }}>
        <SetupGate onComplete={() => setSetupDone(true)} />
      </div>
    );
  }

  return (
    <RecorderProvider onOpenNote={(id) => setRoute({ name: "meeting", id })}>
      <WithUpdates>
        <Shell route={route} setRoute={setRoute} />
      </WithUpdates>
    </RecorderProvider>
  );
}

function WithUpdates({ children }: { children: React.ReactNode }) {
  const { live } = useRecorder();
  return <UpdateProvider recording={live}>{children}</UpdateProvider>;
}

function Shell({ route, setRoute }: { route: Route; setRoute: (r: Route) => void }) {
  const recorder = useRecorder();
  const { checkNow } = useAppUpdate();
  useTrayActions({
    settings: () => setRoute({ name: "settings" }),
    updates: () => {
      setRoute({ name: "settings" });
      void checkNow();
    },
  });
  const [sessions, setSessions] = useState<SessionRecord[]>([]);
  const [sidebarWidth, setSidebarWidth] = useState(savedSidebarWidth);
  const [userOpen, setUserOpen] = useState(true);
  const [peek, setPeek] = useState(false);
  const [fetched, setFetched] = useState<SessionRecord | null>(null);
  const onMeeting = route.name === "meeting";
  const open = onMeeting ? peek : userOpen;

  const reload = useCallback(() => {
    ipc.listSessions().then(setSessions).catch(() => {});
  }, []);

  useEffect(reload, [reload, route, recorder.status]);
  useEffect(() => setPeek(false), [route]);

  const meetingId = onMeeting ? route.id : null;
  const listed = meetingId ? (sessions.find((s) => s.session_id === meetingId) ?? null) : null;
  const fetching = useRef<string | null>(null);
  useEffect(() => {
    if (!meetingId || listed || fetching.current === meetingId) return;
    fetching.current = meetingId;
    ipc.getSession(meetingId).then(setFetched).catch(() => setFetched(null));
  }, [meetingId, listed]);
  const current = listed ?? (fetched?.session_id === meetingId ? fetched : null);

  const toggle = useCallback(() => {
    if (onMeeting) setPeek((p) => !p);
    else setUserOpen((o) => !o);
  }, [onMeeting]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        toggle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggle]);

  const liveId = recorder.status === "RECORDING" || recorder.status === "PAUSED" ? recorder.sessionId : null;

  return (
    <div className="app app--shell">
      <Sidebar open={open} width={sidebarWidth} onWidthChange={setSidebarWidth} onToggle={toggle}>
        <nav className="sidebar__nav">
          <SidebarItem icon={<HomeIcon />} label="Home" current={route.name === "home"} onClick={() => setRoute({ name: "home" })} />
          {liveId && (
            <SidebarItem
              icon={<span className="side-item__live" />}
              label={recorder.status === "PAUSED" ? "Paused meeting" : "Recording now"}
              current={meetingId === liveId}
              onClick={() => setRoute({ name: "meeting", id: liveId })}
            />
          )}
        </nav>
        <div className="sidebar__section">
          <div className="sidebar__section-title">Recent notes</div>
          {sessions.slice(0, RECENT_COUNT).map((s) => (
            <SidebarItem
              key={s.session_id}
              icon={<NoteGlyph />}
              label={meetingTitle(s)}
              current={meetingId === s.session_id}
              onClick={() => setRoute({ name: "meeting", id: s.session_id })}
            />
          ))}
        </div>
        <div className="sidebar__footer">
          <UpdateNotice />
          <SidebarItem
            icon={<SettingsIcon />}
            label="Settings"
            current={route.name === "settings"}
            onClick={() => setRoute({ name: "settings" })}
          />
        </div>
      </Sidebar>

      <main className="app-content">
        {!open && (
          <button className="icon-btn sidebar-open-btn" onClick={toggle} title="Open sidebar (⌘S)" aria-label="Open sidebar">
            <SidebarIcon />
          </button>
        )}
        {route.name === "home" && (
          <HomeScreen sessions={sessions} onOpen={(id) => setRoute({ name: "meeting", id })} onDeleted={reload} />
        )}
        {route.name === "meeting" &&
          (current ? (
            <MeetingScreen
              key={current.session_id}
              session={current}
              onBack={() => setRoute({ name: "home" })}
              onChanged={reload}
            />
          ) : (
            <div className="app-loading">Loading…</div>
          ))}
        {route.name === "settings" && (
          <div className="settings-page">
            <SettingsScreen />
          </div>
        )}
      </main>
    </div>
  );
}

function NoteGlyph() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
      <rect x="3" y="2" width="10" height="12" rx="2" />
      <path d="M5.75 5.5h4.5M5.75 8h4.5" strokeLinecap="round" />
    </svg>
  );
}
