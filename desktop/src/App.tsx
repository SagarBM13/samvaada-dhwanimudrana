import { useState } from "react";
import { MainScreen } from "./screens/main/MainScreen";
import { HistoryScreen } from "./screens/history/HistoryScreen";
import { SettingsScreen } from "./screens/settings/SettingsScreen";
import { SetupGate } from "./screens/setup/SetupGate";
import "./App.css";

type Screen = "main" | "history" | "settings";

function screenStyle(active: boolean): React.CSSProperties {
  return { display: active ? "contents" : "none" };
}

export default function App() {
  const [setupDone, setSetupDone] = useState(false);
  const [screen, setScreen] = useState<Screen>("main");
  const [isRecording, setIsRecording] = useState(false);

  if (!setupDone) {
    return (
      <div className="app" style={{ flexDirection: "column" }}>
        <SetupGate onComplete={() => setSetupDone(true)} />
      </div>
    );
  }

  return (
    <div className="app">
      <nav className="app-nav">
        <span className="app-nav-brand">Meeting Recorder</span>
        <div className="app-nav-links">
          <button
            className={`nav-btn ${screen === "main" ? "active" : ""}`}
            onClick={() => setScreen("main")}
          >
            Record
            {isRecording && screen !== "main" && (
              <span className="recording-dot" aria-label="Recording active" />
            )}
          </button>
          <button
            className={`nav-btn ${screen === "history" ? "active" : ""}`}
            onClick={() => setScreen("history")}
          >
            History
          </button>
          <button
            className={`nav-btn ${screen === "settings" ? "active" : ""}`}
            onClick={() => setScreen("settings")}
          >
            Settings
          </button>
        </div>
      </nav>

      <main className="app-content">
        <div style={screenStyle(screen === "main")}>
          <MainScreen onStatusChange={setIsRecording} />
        </div>
        <div style={screenStyle(screen === "history")}>
          <HistoryScreen active={screen === "history"} />
        </div>
        <div style={screenStyle(screen === "settings")}>
          <SettingsScreen />
        </div>
      </main>
    </div>
  );
}
