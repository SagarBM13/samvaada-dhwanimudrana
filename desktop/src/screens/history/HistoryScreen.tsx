import { useEffect, useState } from "react";
import type { SessionRecord } from "../../types";
import * as ipc from "../../storage/ipc";
import "./HistoryScreen.css";

export function HistoryScreen() {
  const [sessions, setSessions] = useState<SessionRecord[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [transcript, setTranscript] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [exportMsg, setExportMsg] = useState<string | null>(null);

  useEffect(() => {
    void ipc.listSessions().then(setSessions);
  }, []);

  const openTranscript = async (sessionId: string) => {
    setSelectedId(sessionId);
    setTranscript(null);
    setLoading(true);
    try {
      const text = await ipc.exportTranscript(sessionId, "txt");
      setTranscript(text);
    } catch (e) {
      setTranscript(`Error: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setLoading(false);
    }
  };

  const deleteSession = async (sessionId: string) => {
    if (!confirm("Delete this session and all its data?")) return;
    await ipc.deleteSession(sessionId);
    setSessions((prev) => prev.filter((s) => s.session_id !== sessionId));
    if (selectedId === sessionId) {
      setSelectedId(null);
      setTranscript(null);
    }
  };

  const exportTxt = async (sessionId: string) => {
    try {
      const text = await ipc.exportTranscript(sessionId, "txt");
      const blob = new Blob([text], { type: "text/plain" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `transcript-${sessionId.slice(0, 8)}.txt`;
      a.click();
      URL.revokeObjectURL(url);
      setExportMsg("Exported successfully");
      setTimeout(() => setExportMsg(null), 2000);
    } catch (e) {
      setExportMsg(`Export failed: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  return (
    <div className="history-screen">
      <aside className="history-list">
        <div className="history-list-header">Sessions</div>
        {sessions.length === 0 && (
          <div className="history-empty">No recordings yet.</div>
        )}
        {sessions.map((s) => (
          <div
            key={s.session_id}
            className={`history-item ${selectedId === s.session_id ? "selected" : ""}`}
            onClick={() => void openTranscript(s.session_id)}
          >
            <div className="history-item-date">
              {new Date(s.started_at).toLocaleDateString()}{" "}
              {new Date(s.started_at).toLocaleTimeString()}
            </div>
            <div className="history-item-meta">
              <span className={`status-badge ${s.status}`}>{s.status}</span>
              {s.duration_sec !== undefined && (
                <span className="duration">
                  {Math.floor(s.duration_sec / 60)}m{" "}
                  {Math.round(s.duration_sec % 60)}s
                </span>
              )}
            </div>
            <div className="history-item-actions">
              <button
                className="action-btn"
                onClick={(e) => { e.stopPropagation(); void exportTxt(s.session_id); }}
              >
                Export
              </button>
              <button
                className="action-btn danger"
                onClick={(e) => { e.stopPropagation(); void deleteSession(s.session_id); }}
              >
                Delete
              </button>
            </div>
          </div>
        ))}
      </aside>

      <section className="history-detail">
        {exportMsg && <div className="export-msg">{exportMsg}</div>}
        {!selectedId && (
          <div className="history-detail-empty">Select a session to view its transcript.</div>
        )}
        {selectedId && loading && (
          <div className="history-detail-empty">Loading transcript…</div>
        )}
        {selectedId && !loading && transcript && (
          <pre className="transcript-pre">{transcript}</pre>
        )}
      </section>
    </div>
  );
}
