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
│  useTranscription ─┐  │                 │
│                    │  │                 │
│  WhisperEngine ←───┘  │ SessionManager  │
│  (web worker)         │                 │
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
│  AudioCaptureManager                    │
│  ├── MicrophoneAdapter (cpal)           │
│  └── Platform system audio adapter     │
│      ├── macOS: ScreenCaptureKit (stub) │
│      ├── Linux: PipeWire/PulseAudio (stub) │
│      └── Windows: WASAPI loopback (stub)│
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

```sql
sessions            -- one row per session
audio_chunks        -- raw Float32 audio stored as BLOBs, keyed by (session_id, source, seq_num)
transcript_segments -- committed STT results, keyed by segment_id
```

## STT pipeline

```
Audio frames (16 kHz mono f32)
       │
       ├── RollingBuffer ──► WhisperEngine (web worker) ──► live segments
       │   (8s window, 2s overlap)                         (shown in real time)
       │
       └── Float32Array accumulator
               │
               └── [on stop] WhisperEngine.transcribeAsync()
                   (30s chunks, 5s stride, return_timestamps=true)
                              │
                              └── reconcileSegments() ──► final transcript
```

## Audio sources

| Source | Label | Description |
|---|---|---|
| Microphone | `YOU` | User's voice via cpal (cross-platform) |
| System audio | `MTG` | Meeting audio from platform-specific capture |

Microphone capture works on all platforms via the `cpal` crate.
System audio adapters are scaffolded (Phase 2); full implementation is Phase 4.

## Data privacy

- All audio and transcripts stored locally in `$APPDATA/meeting-recorder/`
- No audio, transcripts, or metadata sent to any external service
- The only network call is the one-time model download from HuggingFace CDN
- Recordings can be exported and deleted from the History screen
