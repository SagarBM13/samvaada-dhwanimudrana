# Architecture — Meeting Recorder Desktop

## Overview

```
┌─────────────────────────────────────────┐
│  React webview (Vite + TypeScript)      │
│                                         │
│  App → MainScreen / HistoryScreen /     │
│         SettingsScreen                  │
│                                         │
│  useRecordingSession ─┐                 │
│  useTranscription ─┐  │ SessionManager  │
│  (polls drain cmd)    │                 │
│                    IPC bridge           │
└───────────────────────┼─────────────────┘
                        │ Tauri invoke / events
┌───────────────────────┼─────────────────┐
│  Rust (src-tauri)     │                 │
│                       │                 │
│  Commands ←───────────┘                 │
│  ├── session.*        → storage::*      │
│  ├── audio_chunks.*   → storage::*      │
│  ├── transcript.*     → storage::*      │
│  ├── capture.*        → AudioCaptureManager │
│  └── export.*         → storage::* + WAV encoder  │
│                                         │
│  SttProcessor (whisper-rs)              │
│  ├── InferenceThread (mic)              │
│  └── InferenceThread (system_audio)     │
│      VadBuffer (energy VAD gate)        │
│                                         │
│  AudioCaptureManager                    │
│  ├── MicrophoneAdapter (cpal)           │
│  └── Platform system audio adapter     │
│      ├── macOS: ScreenCaptureKit        │
│      ├── Linux: PipeWire/PulseAudio     │
│      └── Windows: WASAPI loopback       │
│                                         │
│  storage::Database (SQLite via rusqlite)│
│  recovery::check_interrupted_sessions  │
└─────────────────────────────────────────┘
```

## Session lifecycle

```
INITIALIZING
     │
     ├── startNew() ──► RECORDING ──► PAUSED ──► RECORDING (loop)
     │                     │              │
     │                     └──────────────┴──► FINALIZING ──► COMPLETED
     │                                                      └──► FAILED
     │
     └── resumeExisting() ──► RECOVERING ──► RECORDING
                                          └──► FINALIZING
```

## Storage schema (SQLite)

### Schema v1 (current)
```sql
sessions            -- one row per session
audio_chunks        -- raw Float32 audio stored as BLOBs, keyed by (session_id, source, seq_num)
transcript_segments -- committed STT results, keyed by segment_id
```

### Schema v2 (M1 migration — adds durable recording + AI notes)
```sql
-- File-based audio segments replacing in-DB BLOBs
audio_segments      -- (session_id, source, seq_num, file_path, sha256, samples_count, duration_sec, status)

-- Meeting metadata
meetings            -- (session_id FK, title, calendar_event_id)

-- AI-generated notes
notes               -- (session_id FK, summary_json, provider, model_id, created_at, status)

-- Background job queue
jobs                -- (session_id FK, job_type, state, attempts, error, created_at, updated_at)

-- Full-text search
transcript_fts      -- FTS5 content table over transcript_segments.text
```

## STT pipeline

```
Audio frames (16 kHz mono f32)  [from AudioCaptureManager callbacks]
       │
       └── VadBuffer (energy gate, ~200 ms frames)
               │  utterance detected (silence after speech)
               └── mpsc::sync_channel → InferenceThread (whisper-rs)
                       │
                       └── TranscriptSegmentEvent → segments_out Vec
                                   │
                       frontend polls cmd_drain_segments every 500 ms
                                   │
                       useTranscription.ts saves to transcript_segments via IPC
```

**Known gaps (addressed in M2–M3):**
- Audio is not persisted to disk — a crash loses all recorded audio.
- `try_send` on a bounded(4) queue silently drops utterances under load.
- No post-meeting final pass over stored audio.

## Audio sources

| Source | Label | Rust source name |
|---|---|---|
| Microphone | `YOU` | `microphone` |
| System audio | `MTG` | `system_audio` |

Microphone capture uses `cpal` (all platforms). System audio capture is implemented for macOS (ScreenCaptureKit) and Windows (WASAPI loopback); Linux stubs exist but are out of scope for R1.

## Data privacy

- All audio and transcripts stored locally in `$APPDATA/meeting-recorder/`
- No audio, transcripts, or metadata sent to any external service
- The only network call is the one-time model download from HuggingFace CDN
- Recordings can be exported and deleted from the History screen
