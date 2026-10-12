/**
 * IPC bridge to the Rust SQLite backend via Tauri commands.
 *
 * Each function maps 1:1 to a Tauri command. The frontend never touches
 * SQLite directly — all persistence goes through this module.
 */
import { invoke } from "@tauri-apps/api/core";
import type {
  SessionRecord,
  TranscriptSegment,
  AudioDevice,
  StartCaptureResult,
  CaptureStatusResponse,
} from "../types";

// ── Sessions ──────────────────────────────────────────────────────────────────

export async function createSession(
  sessionId: string,
  hasMeetingAudio: boolean,
): Promise<void> {
  await invoke("cmd_create_session", {
    input: { session_id: sessionId, has_meeting_audio: hasMeetingAudio },
  });
}

export async function updateSessionStatus(
  sessionId: string,
  status: string,
): Promise<void> {
  await invoke("cmd_update_session_status", {
    input: { session_id: sessionId, status },
  });
}

export async function updateSessionStats(
  sessionId: string,
  durationSec: number,
  chunkCount: number,
  liveSegmentCount: number,
): Promise<void> {
  await invoke("cmd_update_session_stats", {
    input: {
      session_id: sessionId,
      duration_sec: durationSec,
      chunk_count: chunkCount,
      live_segment_count: liveSegmentCount,
    },
  });
}

export async function getSession(
  sessionId: string,
): Promise<SessionRecord | null> {
  return invoke<SessionRecord | null>("cmd_get_session", { sessionId });
}

export async function listSessions(): Promise<SessionRecord[]> {
  return invoke<SessionRecord[]>("cmd_list_sessions");
}

export async function deleteSession(sessionId: string): Promise<void> {
  await invoke("cmd_delete_session", { sessionId });
}

export async function findInterruptedSession(): Promise<SessionRecord | null> {
  return invoke<SessionRecord | null>("cmd_find_interrupted_session");
}

// ── Audio chunks ──────────────────────────────────────────────────────────────

export async function appendAudioChunk(
  sessionId: string,
  source: "microphone" | "system_audio",
  seqNum: number,
  samples: Float32Array,
  sampleRate = 16_000,
): Promise<void> {
  await invoke("cmd_append_audio_chunk", {
    input: {
      session_id: sessionId,
      source,
      seq_num: seqNum,
      samples: Array.from(samples),
      sample_rate: sampleRate,
    },
  });
}

export async function loadAudioChunks(
  sessionId: string,
  source: "microphone" | "system_audio",
  afterSeqNum: number,
  targetSamples: number,
): Promise<{ chunks: Array<[number, number[]]> }> {
  return invoke("cmd_load_audio_chunks", {
    input: {
      session_id: sessionId,
      source,
      after_seq_num: afterSeqNum,
      target_samples: targetSamples,
    },
  });
}

export async function getMaxSeqNum(
  sessionId: string,
  source: "microphone" | "system_audio",
): Promise<number> {
  return invoke<number>("cmd_get_max_seq_num", { sessionId, source });
}

export async function deleteProcessedChunks(
  sessionId: string,
  source: "microphone" | "system_audio",
  upToSeqNum: number,
): Promise<number> {
  return invoke<number>("cmd_delete_processed_chunks", {
    sessionId,
    source,
    upToSeqNum,
  });
}

export async function estimateSessionDuration(
  sessionId: string,
  sampleRate = 16_000,
): Promise<number> {
  return invoke<number>("cmd_estimate_session_duration", {
    sessionId,
    sampleRate,
  });
}

// ── Transcript segments ───────────────────────────────────────────────────────

export async function saveTranscriptSegment(
  segment: TranscriptSegment,
): Promise<void> {
  await invoke("cmd_save_transcript_segment", { segment });
}

export async function saveTranscriptSegments(
  segments: TranscriptSegment[],
): Promise<void> {
  await invoke("cmd_save_transcript_segments", { segments });
}

export async function getTranscriptSegments(
  sessionId: string,
): Promise<TranscriptSegment[]> {
  return invoke<TranscriptSegment[]>("cmd_get_transcript_segments", {
    sessionId,
  });
}

export async function clearTranscriptSegments(
  sessionId: string,
): Promise<void> {
  await invoke("cmd_clear_transcript_segments", { sessionId });
}

// ── Capture ───────────────────────────────────────────────────────────────────

export async function listAudioDevices(): Promise<AudioDevice[]> {
  return invoke<AudioDevice[]>("cmd_list_audio_devices");
}

export async function startCapture(
  sessionId: string,
  micDeviceId?: string,
  systemDeviceId?: string,
): Promise<StartCaptureResult> {
  return invoke<StartCaptureResult>("cmd_start_capture", {
    input: {
      session_id: sessionId,
      mic_device_id: micDeviceId ?? null,
      system_device_id: systemDeviceId ?? null,
    },
  });
}

export async function stopCapture(): Promise<void> {
  await invoke("cmd_stop_capture");
}

export async function getCaptureStatus(): Promise<CaptureStatusResponse> {
  return invoke<CaptureStatusResponse>("cmd_get_capture_status");
}

// ── STT ───────────────────────────────────────────────────────────────────────

/** Download (if needed) and load the Whisper GGML model. Emits stt-model-progress / stt-model-ready events. */
export async function sttSetup(): Promise<void> {
  await invoke("cmd_stt_setup");
}

// ── Export ────────────────────────────────────────────────────────────────────

export async function exportTranscript(
  sessionId: string,
  format: "txt" | "json",
): Promise<string> {
  return invoke<string>("cmd_export_transcript", { sessionId, format });
}

export async function exportAudio(
  sessionId: string,
  source: "microphone" | "system_audio",
): Promise<Uint8Array> {
  const bytes = await invoke<number[]>("cmd_export_audio", {
    sessionId,
    source,
  });
  return new Uint8Array(bytes);
}

// ── Permissions ───────────────────────────────────────────────────────────────

export type PermissionState = "granted" | "denied" | "unknown" | "unsupported";

export interface SystemAudioPermissionStatus {
  state: PermissionState;
  message: string;
}

export async function checkSystemAudioPermission(): Promise<SystemAudioPermissionStatus> {
  return invoke<SystemAudioPermissionStatus>(
    "cmd_check_system_audio_permission",
  );
}

/** Triggers the macOS Screen & System Audio Recording dialog (adds app to list). */
export async function requestSystemAudioPermission(): Promise<SystemAudioPermissionStatus> {
  return invoke<SystemAudioPermissionStatus>(
    "cmd_request_system_audio_permission",
  );
}

export async function openPermissionSettings(): Promise<void> {
  await invoke("cmd_open_permission_settings");
}

// ── Microphone (native OS permission, not WebKit) ─────────────────────────────

export interface MicPermissionStatus {
  state: PermissionState;
  message: string;
}

/** Checks the native OS microphone permission (AVCaptureDevice on macOS). */
export async function checkMicPermission(): Promise<MicPermissionStatus> {
  return invoke<MicPermissionStatus>("cmd_check_mic_permission");
}

/** Triggers the macOS microphone permission dialog and awaits the user's response. */
export async function requestMicPermission(): Promise<MicPermissionStatus> {
  return invoke<MicPermissionStatus>("cmd_request_mic_permission");
}

/** Opens System Settings → Privacy & Security → Microphone. */
export async function openMicSettings(): Promise<void> {
  await invoke("cmd_open_mic_settings");
}
