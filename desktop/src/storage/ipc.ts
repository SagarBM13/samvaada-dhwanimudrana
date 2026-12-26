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
  NoteRecord,
  JobRecord,
  SearchResult,
  StorageStats,
  PermissionState,
  SpeakerSettings,
  SpeakerSnapshot,
  AiNotesSetup,
  LocalModelVariant,
  NoteTemplate,
  NotesChoice,
  NotesProvider,
  RemoteProvider,
} from "../types";

// ── Sessions ──────────────────────────────────────────────────────────────────

export async function createSession(
  sessionId: string,
  hasMeetingAudio: boolean,
  title: string,
): Promise<void> {
  await invoke("cmd_create_session", {
    input: { session_id: sessionId, has_meeting_audio: hasMeetingAudio, title },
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

/** Microphone chosen in Settings (device name); null means the system default. */
export function getMicrophone(): Promise<string | null> {
  return invoke<string | null>("cmd_get_microphone");
}

export function setMicrophone(name: string | null): Promise<void> {
  return invoke("cmd_set_microphone", { name });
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

export async function stopCapture(sessionId?: string): Promise<void> {
  await invoke("cmd_stop_capture", { sessionId: sessionId ?? null });
}

export async function getCaptureStatus(): Promise<CaptureStatusResponse> {
  return invoke<CaptureStatusResponse>("cmd_get_capture_status");
}

// ── STT ───────────────────────────────────────────────────────────────────────

/** Whether the Whisper model is already on this computer (and its download size). */
export async function sttModelStatus(): Promise<{
  model_id: string;
  installed: boolean;
  loaded: boolean;
  size_bytes: number;
}> {
  return invoke("cmd_stt_model_status");
}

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

// Defined once in types; re-exported for existing importers of this module.
export type { PermissionState };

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

// ── Meetings ──────────────────────────────────────────────────────────────────

export async function renameSession(
  sessionId: string,
  title: string,
): Promise<void> {
  await invoke("cmd_rename_session", {
    input: { session_id: sessionId, title },
  });
}

export async function searchTranscript(query: string): Promise<SearchResult[]> {
  return invoke<SearchResult[]>("cmd_search_transcript", { query });
}

export async function retryJob(jobId: number): Promise<void> {
  await invoke("cmd_retry_job", { jobId });
}

export async function listJobsForSession(
  sessionId: string,
): Promise<JobRecord[]> {
  return invoke<JobRecord[]>("cmd_list_jobs_for_session", { sessionId });
}

export async function getStorageStats(): Promise<StorageStats> {
  return invoke<StorageStats>("cmd_get_storage_stats");
}

/** Removes model files this version no longer uses, then reports usage. */
export async function cleanStorage(): Promise<StorageStats> {
  return invoke<StorageStats>("cmd_clean_storage");
}

/** Deletes every downloaded model; they download again when next needed. */
export async function deleteDownloadedModels(): Promise<StorageStats> {
  return invoke<StorageStats>("cmd_delete_downloaded_models");
}

export async function exportMarkdown(sessionId: string): Promise<string> {
  return invoke<string>("cmd_export_markdown", { sessionId });
}

// ── AI Notes ──────────────────────────────────────────────────────────────────

export async function generateNotes(
  sessionId: string,
  provider: NotesProvider,
  template: string | null = null,
): Promise<number> {
  return invoke<number>("cmd_generate_notes", {
    input: { session_id: sessionId, provider, template },
  });
}

export async function listNoteTemplates(): Promise<NoteTemplate[]> {
  return invoke<NoteTemplate[]>("cmd_list_note_templates");
}

/** Saves the user's edit of finished AI notes. */
export async function updateNote(noteId: number, summaryMd: string): Promise<void> {
  await invoke("cmd_update_note", { noteId, summaryMd });
}

/** Model and, for Ollama and custom servers, address; empty restores defaults. */
export async function setProviderSettings(
  provider: RemoteProvider,
  model: string,
  baseUrl: string | null,
): Promise<void> {
  await invoke("cmd_set_provider_settings", { provider, model, baseUrl });
}

export async function setLocalAiModel(variant: LocalModelVariant): Promise<void> {
  await invoke("cmd_set_local_ai_model", { variant });
}

/** Path of one audio file with the whole meeting; null when there is none. */
export async function getPlaybackAudio(sessionId: string): Promise<string | null> {
  return invoke<string | null>("cmd_get_playback_audio", { sessionId });
}

/** Asks for an audio file and makes a meeting from it; null when cancelled. */
export async function importAudio(): Promise<{ session_id: string } | null> {
  return invoke<{ session_id: string } | null>("cmd_import_audio");
}

export async function listNotes(sessionId: string): Promise<NoteRecord[]> {
  return invoke<NoteRecord[]>("cmd_list_notes", { sessionId });
}

export async function setApiKey(provider: string, key: string): Promise<void> {
  await invoke("cmd_set_api_key", { input: { provider, key } });
}

export async function hasApiKey(provider: string): Promise<boolean> {
  return invoke<boolean>("cmd_has_api_key", { provider });
}

// ── Speaker names ─────────────────────────────────────────────────────────────

export async function getSpeakerSettings(): Promise<SpeakerSettings> {
  return invoke<SpeakerSettings>("cmd_get_speaker_settings");
}

/** Empty or null clears the name. Applies from the next recording start/resume. */
export async function setSelfName(name: string | null): Promise<void> {
  await invoke("cmd_set_self_name", { name });
}

export async function requestAccessibilityPermission(): Promise<PermissionState> {
  return invoke<PermissionState>("cmd_request_accessibility_permission");
}

export async function openAccessibilitySettings(): Promise<void> {
  await invoke("cmd_open_accessibility_settings");
}

/** Reads meeting windows once and saves every label to a local JSON file. */
export async function saveSpeakerSnapshot(): Promise<SpeakerSnapshot> {
  return invoke<SpeakerSnapshot>("cmd_save_speaker_snapshot");
}

// ── AI notes setup ────────────────────────────────────────────────────────────

export async function getAiNotesSetup(): Promise<AiNotesSetup> {
  return invoke<AiNotesSetup>("cmd_get_ai_notes_setup");
}

export async function setAiNotesProvider(provider: NotesChoice): Promise<void> {
  await invoke("cmd_set_ai_notes_provider", { provider });
}

/** Starts the background model download; listen for local-ai-* events. */
export async function downloadLocalAi(): Promise<void> {
  await invoke("cmd_download_local_ai");
}

/** Native confirm dialog (window.confirm is not shown in the app's webview). */
export async function confirmAction(
  title: string,
  message: string,
  confirmLabel: string,
): Promise<boolean> {
  return invoke<boolean>("cmd_confirm", { title, message, confirmLabel });
}

/** Save-as dialog that writes `contents`; resolves to the path, or null if cancelled. */
export async function saveTextFile(
  defaultName: string,
  extension: string,
  contents: string,
): Promise<string | null> {
  return invoke<string | null>("cmd_save_text_file", { defaultName, extension, contents });
}

/** The user's own rough notes for a meeting. */
export async function getUserNotes(sessionId: string): Promise<string> {
  return invoke<string>("cmd_get_user_notes", { sessionId });
}

export async function setUserNotes(sessionId: string, notes: string): Promise<void> {
  await invoke("cmd_set_user_notes", { sessionId, notes });
}

/** The transcript a meeting is read as (final lines once they exist, else live lines). */
export async function getMeetingTranscript(sessionId: string): Promise<TranscriptSegment[]> {
  return invoke<TranscriptSegment[]>("cmd_get_meeting_transcript", { sessionId });
}

export type TranscriptionLanguage = "en" | "hi" | "kn";

/** Languages meetings are spoken in; each clip is transcribed in the likeliest one. */
export async function getTranscriptionLanguages(): Promise<TranscriptionLanguage[]> {
  return invoke<TranscriptionLanguage[]>("cmd_get_transcription_languages");
}

export async function setTranscriptionLanguages(languages: TranscriptionLanguage[]): Promise<void> {
  await invoke("cmd_set_transcription_languages", { languages });
}

/** Re-runs full-quality transcription of a meeting's saved audio. */
export async function retranscribe(sessionId: string): Promise<void> {
  await invoke("cmd_retranscribe", { sessionId });
}
