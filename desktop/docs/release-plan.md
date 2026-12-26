# Release Plan — Meeting Recorder Desktop

## Status — 2026-12-06

**All R1 milestones complete.** Branch `feature/release-plan` is pushed and CI is green. Ready to merge to `master` and tag `v0.1.0`.

### What was built

| Area | Delivered |
|---|---|
| CI / release | GitHub Actions: tsc + vitest (ubuntu), cargo test + clippy (macOS + Windows), Tauri build check, `release.yml` for signed dmg + msi on semver tag |
| Schema | v2 migration: `audio_segments`, `meetings`, `notes`, `jobs`, FTS5 (`transcript_fts`) |
| Durable recording | Rust `recorder` module — tee mic + system audio → 30-second WAV segments with fsync; crash-safe manifest in `audio_segments` |
| Transcription | Blocking STT queue (no silent drops), Rust-side `transcript_segments` persistence, final-pass job after Stop, RollingBuffer, reconcile dedup |
| AI Notes | `llm` module — OpenAI-compatible client, map-reduce for long transcripts, Local/Groq/Gemini providers, OS keychain via `keyring`, per-meeting consent UI |
| Meeting UX | History screen with FTS5 search, transcript/notes/jobs tabs, inline rename, Markdown + TXT export, storage gauge in Settings, job retry |
| Hardening | 16 integration tests (60-min soak, WAL durability, job lifecycle, FTS5), beta checklist |
| Bug fixes | Job runner panic, stop/pause IPC, history date display (ms vs s), stale session list on tab switch, reconcile duplicates, 10 clippy errors |

### Next step

```bash
# Merge and tag to trigger the release build
git checkout master && git merge feature/release-plan
git tag v0.1.0 && git push && git push --tags
```

Then run `docs/beta-checklist.md` on macOS and Windows before publishing the draft release.

---

## 0. Executive Summary

The app already has a working Tauri 2 + Rust prototype: mic and system audio capture on macOS (ScreenCaptureKit) and Windows (WASAPI loopback), live local Whisper transcription via `whisper-rs`, SQLite session storage, and a crash-recovery banner.

Three critical gaps block shipping: audio is never persisted to disk (a crash loses all audio), the inference queue drops utterances silently under load, and there is no post-meeting re-transcription pass.

**Release 1** (10–12 weeks + 4 contingency) fixes those gaps and adds: durable segment-file recording that survives crashes, a final post-meeting Whisper pass, one-click AI notes (local llama.cpp sidecar by default, Groq/Gemini opt-in), history with full-text search and Markdown/WAV export, and signed installers for macOS and Windows.

**Release 2** (+4–6 weeks) adds Google/Outlook calendar sync, meeting reminders that pre-link a recording to a calendar event, and Teams/Zoom/Meet join-URL detection.

Biggest risks: Windows system-audio quality under WASAPI loopback, local LLM inference speed on low-end machines, and macOS code-signing + notarisation lead time.

---

## 1. Minimum Viable Release 1

### Must-have (ship gate)

1. **Durable recording.** Rust writes mic and system audio to rolling 30-second WAV segment files under `$APPDATA/meeting-recorder/sessions/<id>/`. A manifest row in `audio_segments` is inserted per segment with an `fsync` guarantee. No audio passes through the frontend. Any segment written before a crash survives it.

2. **Crash recovery.** On restart, an interrupted session can be finalised: its on-disk segments are present, so the transcript can be completed from them without losing audio.

3. **Live transcript + final pass.** The inference queue uses backpressure (`send` with blocking) instead of `try_send` (silent drop) so no utterances are lost. After Stop, a background job re-runs Whisper over all stored segments to produce a more accurate final transcript. Segments are saved to `transcript_segments` in Rust as soon as they are produced — not via a 500 ms frontend poll.

4. **One-click AI notes.** Summary, decisions, action items, and open questions are generated per meeting. The default is a local LLM (llama.cpp `llama-server` Tauri sidecar, Qwen2.5-3B-Instruct Q4_K_M). Groq and Google AI Studio Gemini Flash are opt-in via the user's own API key, stored in the OS keychain (`keyring` crate). Long transcripts use map-reduce over 10-minute time chunks.

5. **Meetings list and detail view.** Rename, delete (removes audio files and DB rows), plain-text search over titles and transcripts (SQLite FTS5), and export as Markdown or TXT plus WAV.

6. **Status and failure UI.** Model download progress, job processing state, per-job retry, and a "local / hosted" badge on each set of notes.

7. **Signed installers.** macOS `.dmg` signed and notarised (Apple Developer ID). Windows `.msi`/NSIS signed (EV certificate or self-signed for internal beta). Verified with a 60-minute recording on Apple Silicon, an Intel Mac, and Windows 11.

### Deferred to R1.1 or later

- Hosted transcription (Deepgram, Assembly AI).
- Model picker beyond small/base.
- Speaker diarization (R1 separates YOU / MTG only).
- Auto-update (Tauri updater).
- Meeting auto-detection.
- Echo cancellation.
- Linux.
- Note editing beyond plain text.

---

## 2. Technology Decisions

### STT
Keep `whisper-rs` (Metal on macOS). Model `ggml-large-v3-turbo-q5_0` for live and final transcription, chosen for Hindi and Kannada accuracy. Add **Silero VAD** ONNX via the `ort` crate behind the existing `VadBuffer` interface as stretch scope; the energy-RMS gate stays as a fallback.

Replace nearest-neighbour resampling in `microphone.rs` and `windows/mod.rs` with [`rubato`](https://crates.io/crates/rubato) (sinc interpolation) to reduce aliasing artefacts.

### Local LLM
Run `llama-server` (from `llama.cpp`) as a Tauri sidecar on `localhost:11434`. The LLM client speaks the OpenAI-compatible `/v1/chat/completions` API, so the same client talks to local and hosted providers.

| Tier | Model | Size |
|---|---|---|
| Default | Gemma 3 4B Instruct Q4_K_M | ~2.5 GB |
| Low-end fallback | Qwen2.5-1.5B Q4_K_M or Phi-3.5-mini | ~1 GB |
| Hosted (opt-in) | Groq `llama-3.3-70b-versatile` | API key |
| Hosted (opt-in) | Google AI Studio `gemini-flash-2.0` | API key |

Final model choice is confirmed by a benchmark in M4 (token/s on M-series, Intel, Windows).

API keys are stored in the OS keychain via the `keyring` crate (macOS Keychain, Windows Credential Manager). Each hosted provider call requires an **explicit per-meeting consent action** (not a global setting) so users know their transcript is leaving the device.

### Storage (schema v2)

**Audio**: 16 kHz mono 16-bit WAV segment files (~1.9 MB per 30 s per source, ~115 MB/hr for two sources). Metadata in `audio_segments`; the BLOB path in `audio_chunks` is deprecated after migration.

**New tables** (added in migration v2):
```
audio_segments   — file_path, sha256, samples_count, duration_sec, status
meetings         — title, calendar_event_id (placeholder for R2)
notes            — summary_json, provider, model_id, created_at, status
jobs             — job_type, state, attempts, error, created_at, updated_at
transcript_fts   — FTS5 content table over transcript_segments.text
```

### Jobs
A single Tokio task (Rust) polls a `jobs` table. Job types: `final_transcribe`, `summarize`. Jobs persist across restarts, can be retried up to 3 times, and are independent of the recording — Stop never waits on a job.

---

## 3. Milestones

| # | Weeks | Title | Status | Key deliverables |
|---|---|---|---|---|
| **M1** | 1 | Foundation | ✅ Done | Branch `feature/release-plan`, CI (GitHub Actions: `cargo test`, `vitest`, `tsc --noEmit`, macOS + Windows build matrix), schema v2 migration with tests, update stale docs |
| **M2** | 1–3 | Durable recording | ✅ Done | New `recorder` module: `AudioCallback` tee → WAV segment writer + STT; `fsync` per segment; `audio_segments` manifest rows; real pause in adapters; duplicate-session guard in Rust; recovery that finalises from segments |
| **M3** | 3–5 | Transcription reliability | ✅ Done | Rust-side segment persistence; blocking queue replaces `try_send(4)`; post-stop final-pass job over stored audio; RollingBuffer; reconcile dedup fix |
| **M4** | 5–7 | AI notes | ✅ Done | `llm` module: OpenAI-compatible client; prompts + JSON schema; map-reduce for long transcripts; Groq + Gemini providers; `keyring` key storage; hosted-provider consent UI |
| **M5** | 7–8 | Meeting UX | ✅ Done | Meeting detail (transcript, notes, action items), rename, FTS5 search, Markdown export, storage usage gauge + model manager in Settings, job status/retry UI |
| **M6** | 9–10 | Hardening & packaging | ✅ Done | 16 integration tests (60-min soak, WAL durability, FTS5, job lifecycle), CI pipeline green, release workflow (dmg arm64 + x86_64, msi), beta checklist |
| — | Post-M6 | Bug fixes (beta) | ✅ Done | Job runner panic (tokio→tauri runtime), stop/pause IPC broken (missing session_id), history not refreshing on tab switch, session dates showing year ~59000, reconcile keeping duplicate overlapping segments, missing RollingBuffer impl, 10 clippy errors |
| — | 11–14 | Contingency | 🔜 On deck | Windows audio issues, perf work, additional beta fixes |

### Milestone acceptance tests (addition to user's criteria)

- **M2**: Kill the process mid-recording → audio files written before that moment are intact on disk.
- **M3**: Synthetic load (1 000 utterances queued back-to-back) → zero dropped segments in `transcript_segments`.
- **M4**: Summarise a 60-min transcript with the network disabled (airplane mode) → notes generated from the local model.

---

## 4. Release 2 — Calendar + Teams (+4–6 weeks)

### Calendar sync
- OAuth 2.0 with PKCE via the system browser + loopback redirect (`tauri-plugin-shell` opens the browser; a local HTTP listener on `127.0.0.1:PORT` catches the callback). No backend needed.
- Tokens stored in the OS keychain.
- Google Calendar API and Microsoft Graph `/me/calendarView`, behind a `CalendarProvider` trait.
- Events stored in `calendar_events` table with upsert by `(provider, event_id)`.
- Poll every 5 minutes; refresh on window focus.

### Reminders
- Tauri notifications 5 minutes before a meeting.
- Notification actions: **Start recording** (opens app + starts capture) and **Dismiss**.
- Recording linked to the event via `meetings.calendar_event_id`; title pre-filled from the event.

### Teams / Zoom / Meet detection
- Parse join URLs from calendar event body and location fields.
- **Open** the join URL with `tauri-plugin-shell` (shell open — no embedded browser).
- Optionally prompt "Start recording?" when the Teams/Zoom/Meet process is detected running.
- **Out of scope** (and documented): Graph meeting bots, cloud transcripts, automatic recording start.

---

## 5. Risks

| Risk | Likelihood | Mitigation |
|---|---|---|
| Windows WASAPI loopback quality | Medium | Test on 3 machines in M2; fallback to mic-only if loopback fails |
| Local LLM too slow on low-end machines | Medium | Benchmark in M4; ship base model fallback; add hosted opt-in |
| macOS signing/notarisation lead time | Low | Apply for Developer ID in M1; allow 2-week buffer before M6 |
| Large model downloads (Whisper + LLM ≈ 3–4 GB) | Low | Show progress bar + SHA-256 verify; allow download resume |
| ScreenCaptureKit permission on macOS 13+ | Low | SetupGate already handles this; add graceful degradation |
| Disk usage (~115 MB/hr × 2 sources) | Low | Auto-delete audio after export; show storage gauge in Settings |

---

## 6. Out of Scope (all releases)

- Cloud transcription or storage.
- Mobile apps.
- Multi-user or team features.
- Automatic meeting joining via a bot.
- Real-time collaboration on notes.
- Speaker diarization (beyond YOU / MTG split) in R1.

---

## 7. Critical Files (code map)

| File | Why it matters |
|---|---|
| `src-tauri/src/commands/capture.rs` | Audio tee → segment writer goes here (M2 gap) |
| `src-tauri/src/stt/processor.rs` | Queue backpressure fix + Rust-side persistence (M3) |
| `src-tauri/src/storage/mod.rs` | Schema v2 migration (M1) |
| `src-tauri/src/recovery/mod.rs` | Finalise-from-segments logic (M2) |
| `src/screens/main/useTranscription.ts` | Frontend save path to remove (M3) |
| `src/session/SessionManager.ts` | Pause/resume wiring (M2) |
| `docs/architecture.md` | Update for v2 storage + jobs (M1) |
| `docs/platform-support.md` | Correct stale "stub" labels (M1) |
