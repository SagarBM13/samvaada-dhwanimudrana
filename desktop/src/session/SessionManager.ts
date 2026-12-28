/**
 * SessionManager — coordinates session lifecycle, audio chunk persistence,
 * and STT orchestration.
 *
 * The session ID is created exactly once per session. Pause/resume reuses
 * the same ID and persists new audio segments under a monotonically increasing
 * sequence number. All storage calls go through the IPC bridge.
 */
import { v4 as uuidv4 } from "../utils/uuid";
import * as ipc from "../storage/ipc";
import type { SessionStatus, TranscriptSegment } from "../types";

export type SessionEventHandler = (event: SessionEvent) => void;

export type SessionEvent =
  | { type: "status_changed"; status: SessionStatus }
  | { type: "system_audio_available"; available: boolean }
  | {
      type: "error";
      source: "mic" | "system_audio" | "session";
      message: string;
    };

export class SessionManager {
  private _sessionId: string | null = null;
  private _status: SessionStatus = "INITIALIZING";
  private _micSeqNum = -1;
  private _sysSeqNum = -1;
  private _hasSystemAudio = false;
  private _listeners: SessionEventHandler[] = [];

  get sessionId(): string | null {
    return this._sessionId;
  }

  get status(): SessionStatus {
    return this._status;
  }

  get hasSystemAudio(): boolean {
    return this._hasSystemAudio;
  }

  onEvent(handler: SessionEventHandler): () => void {
    this._listeners.push(handler);
    return () => {
      this._listeners = this._listeners.filter((h) => h !== handler);
    };
  }

  private emit(event: SessionEvent): void {
    for (const h of this._listeners) h(event);
  }

  private setStatus(s: SessionStatus): void {
    this._status = s;
    this.emit({ type: "status_changed", status: s });
  }

  // ── Session lifecycle ──────────────────────────────────────────────────

  /** Starts a new session; a blank `title` leaves the meeting unnamed. */
  async startNew(hasMeetingAudio: boolean, title: string): Promise<void> {
    if (this._status === "RECORDING") return; // guard against duplicate starts
    this._sessionId = uuidv4();
    this._micSeqNum = -1;
    this._sysSeqNum = -1;
    this._hasSystemAudio = hasMeetingAudio;

    this.setStatus("INITIALIZING");
    await ipc.createSession(this._sessionId, hasMeetingAudio, title);

    const result = await ipc.startCapture(this._sessionId);
    if (!result.mic_started) {
      this.setStatus("FAILED");
      this.emit({
        type: "error",
        source: "mic",
        message: result.mic_error ?? "Microphone capture failed",
      });
      throw new Error(result.mic_error ?? "Microphone capture failed");
    }
    if (!result.system_started) {
      this._hasSystemAudio = false;
      this.emit({
        type: "error",
        source: "system_audio",
        message: result.system_error ?? "System audio unavailable",
      });
    }
    this._hasSystemAudio = result.system_started;
    this.emit({
      type: "system_audio_available",
      available: this._hasSystemAudio,
    });

    await ipc.updateSessionStatus(this._sessionId, "recording");
    this.setStatus("RECORDING");
  }

  async resumeExisting(sessionId: string): Promise<void> {
    if (this._status === "RECORDING") return;
    this._sessionId = sessionId;

    const session = await ipc.getSession(sessionId);
    this._hasSystemAudio = session?.has_meeting_audio ?? false;

    // Restore sequence numbers from existing chunks
    this._micSeqNum = await ipc.getMaxSeqNum(sessionId, "microphone");
    this._sysSeqNum = await ipc.getMaxSeqNum(sessionId, "system_audio");

    this.setStatus("RECOVERING");
    const result = await ipc.startCapture(sessionId);
    if (!result.mic_started) {
      this.setStatus("FAILED");
      this.emit({
        type: "error",
        source: "mic",
        message: result.mic_error ?? "Microphone capture failed",
      });
      throw new Error(result.mic_error ?? "Microphone capture failed");
    }
    this._hasSystemAudio = result.system_started;
    this.emit({
      type: "system_audio_available",
      available: this._hasSystemAudio,
    });

    await ipc.updateSessionStatus(sessionId, "recording");
    this.setStatus("RECORDING");
  }

  async pause(): Promise<void> {
    if (this._status !== "RECORDING" || !this._sessionId) return;
    await ipc.stopCapture();
    await ipc.updateSessionStatus(this._sessionId, "paused");
    this.setStatus("PAUSED");
  }

  async resume(): Promise<void> {
    if (this._status !== "PAUSED" || !this._sessionId) return;
    const result = await ipc.startCapture(this._sessionId);
    if (!result.mic_started) {
      this.emit({
        type: "error",
        source: "mic",
        message: result.mic_error ?? "Microphone failed on resume",
      });
      return;
    }
    await ipc.updateSessionStatus(this._sessionId, "recording");
    this.setStatus("RECORDING");
  }

  async stop(stats: {
    durationSec: number;
    chunkCount: number;
    liveSegmentCount: number;
  }): Promise<void> {
    if (!this._sessionId) return;
    await ipc.stopCapture(this._sessionId);
    this.setStatus("FINALIZING");
    await ipc.updateSessionStatus(this._sessionId, "finalizing");
    await ipc.updateSessionStats(
      this._sessionId,
      stats.durationSec,
      stats.chunkCount,
      stats.liveSegmentCount,
    );
    await ipc.updateSessionStatus(this._sessionId, "completed");
    this.setStatus("COMPLETED");
  }

  async markCompleted(): Promise<void> {
    if (!this._sessionId) return;
    await ipc.updateSessionStatus(this._sessionId, "completed");
    this.setStatus("COMPLETED");
  }

  async markFailed(reason: string): Promise<void> {
    if (!this._sessionId) return;
    await ipc.updateSessionStatus(this._sessionId, "failed");
    this.setStatus("FAILED");
    this.emit({ type: "error", source: "session", message: reason });
  }

  // ── Audio chunk persistence ────────────────────────────────────────────

  async persistMicChunk(samples: Float32Array): Promise<void> {
    if (!this._sessionId || this._status !== "RECORDING") return;
    this._micSeqNum++;
    await ipc.appendAudioChunk(
      this._sessionId,
      "microphone",
      this._micSeqNum,
      samples,
    );
  }

  async persistSystemChunk(samples: Float32Array): Promise<void> {
    if (!this._sessionId || this._status !== "RECORDING") return;
    this._sysSeqNum++;
    await ipc.appendAudioChunk(
      this._sessionId,
      "system_audio",
      this._sysSeqNum,
      samples,
    );
  }

  // ── Transcript segment persistence ────────────────────────────────────

  async persistSegment(segment: TranscriptSegment): Promise<void> {
    await ipc.saveTranscriptSegment(segment);
  }

  async persistSegments(segments: TranscriptSegment[]): Promise<void> {
    await ipc.saveTranscriptSegments(segments);
  }
}
