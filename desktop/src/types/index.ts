export type Speaker = "YOU" | "OTHER";
export type AudioSource = "microphone" | "system_audio";

export type SessionStatus =
  | "INITIALIZING"
  | "RECORDING"
  | "PAUSED"
  | "INTERRUPTED"
  | "RECOVERING"
  | "FINALIZING"
  | "COMPLETED"
  | "FAILED";

export interface SessionRecord {
  session_id: string;
  status: string;
  started_at: number;
  ended_at?: number;
  has_meeting_audio: boolean;
  duration_sec?: number;
  chunk_count?: number;
  live_segment_count?: number;
  /** Meeting name; null when the meeting was never named. */
  title: string | null;
}

export interface TranscriptSegment {
  segment_id: string;
  session_id: string;
  source: AudioSource;
  start_time_sec: number;
  end_time_sec?: number;
  text: string;
  is_final: boolean;
  model_id?: string;
  /** 16-bucket normalized energy fingerprint from the audio window. */
  audio_fp?: number[];
  /** Meeting participant shown as speaking (system audio only); null when unknown. */
  speaker_name?: string | null;
}

export interface AudioDevice {
  id: string;
  name: string;
  source: AudioSource;
  is_default: boolean;
}

export type EngineStatus =
  "idle" | "loading" | "ready" | "transcribing" | "error";

export interface ModelProgress {
  percent: number;
  file?: string;
}

export interface InferencePerf {
  inferenceMs: number;
  backend: string;
  audioWindowSec: number;
  newChars: number;
}

export interface TimestampedChunk {
  text: string;
  timestamp: [number, number];
}

export interface CaptureStatusResponse {
  mic: string;
  system: string;
}

export interface NoteRecord {
  id: number;
  session_id: string;
  summary_json: string | null;
  provider: string;
  model_id: string | null;
  status: "pending" | "generating" | "complete" | "failed";
  error_detail: string | null;
  created_at: number;
}

export interface JobRecord {
  id: number;
  session_id: string;
  job_type: string;
  state: "queued" | "running" | "complete" | "failed";
  attempts: number;
  error_detail: string | null;
}

export interface SearchResult {
  session_id: string;
  snippet: string;
  start_time_sec: number;
}

export interface StorageStats {
  sessions_bytes: number;
  models_bytes: number;
  total_bytes: number;
}

export interface NotesContent {
  summary: string;
  decisions: string[];
  action_items: Array<{ task: string; owner: string }>;
  open_questions: string[];
}

export type PermissionState = "granted" | "denied" | "unknown" | "unsupported";

export interface SpeakerSettings {
  supported: boolean;
  accessibility: PermissionState;
  self_name: string | null;
}

export interface SpeakerSnapshot {
  path: string;
  apps: Array<{ app: string; label_count: number; speakers: string[] }>;
}

export type NotesProvider = "local" | "groq" | "gemini";
export type NotesChoice = NotesProvider | "skipped";

export type LocalModelState =
  | { state: "not_downloaded" }
  | { state: "downloading"; percent: number }
  | { state: "ready" }
  | { state: "failed"; message: string };

export interface AiNotesSetup {
  /** null until the user has chosen how AI notes are made. */
  provider: NotesChoice | null;
  local: {
    server_bundled: boolean;
    model: LocalModelState;
    model_size_bytes: number;
  };
}

export interface StartCaptureResult {
  mic_started: boolean;
  mic_error?: string;
  system_started: boolean;
  system_error?: string;
}
