# Platform Support

## macOS

| Feature | Status | Notes |
|---|---|---|
| Microphone capture | Implemented | Via `cpal` — requires `NSMicrophoneUsageDescription` entitlement |
| System audio capture | Implemented | Via ScreenCaptureKit (`screencapturekit` crate); requires macOS 12.3+ and Screen Recording permission |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | Detects interrupted sessions on startup |
| Durable audio segments | Pending M2 | Audio not yet written to disk — crash loses audio |
| Meeting speaker names | Implemented, not yet verified in live meetings | Reads the active speaker from Zoom, Teams and Google Meet (Chrome, Edge, Brave, Arc, Safari) windows through Accessibility (`speakers/macos.rs`); optional |
| Build | Not verified | Requires Rust toolchain (`rustup`) |

**Required permissions**:
- Microphone: granted via macOS permission dialog on first use
- Screen & System Audio Recording: manual grant in System Settings → Privacy & Security → Screen & System Audio Recording (macOS 13+)
- Accessibility (optional, for speaker names): Settings → Speaker Names → Grant Access, or System Settings → Privacy & Security → Accessibility. Without it meeting lines show as MTG.

**Speaker names**: while recording, the app polls the meeting window every 500 ms, records each change of active speaker in `speaker_events` (on the system-audio timeline), drops the user's own tile (marked `(Me)`/`(You)` by the app, or matching *Your name in meetings*), and gives each meeting line the name that overlaps it most. For Chromium browsers it sets `AXManualAccessibility` so web content is exposed. If names are missing, use Settings → Speaker Names → *Save meeting window snapshot* during a meeting to see what the meeting app exposes, then tune `speakers/parse.rs`.

**Note**: ScreenCaptureKit capture is implemented (`audio/macos/mod.rs`) but untested end-to-end. Verify on macOS 13+ Ventura and later.

---

## Linux

| Feature | Status | Notes |
|---|---|---|
| Microphone capture | Scaffolded | Via `cpal` + ALSA/PipeWire backend |
| System audio capture | Scaffolded (Phase 4) | Via PipeWire or PulseAudio monitor |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | |
| Build | Not verified | Requires `libwebkit2gtk-4.1-dev` etc. |

**Tested distributions**: None yet — Phase 4.

**Known limitation**: The PipeWire/PulseAudio adapter stubs detect the backend but do not yet deliver audio.

---

## Windows

| Feature | Status | Notes |
|---|---|---|
| Microphone capture | Implemented | Via `cpal` + WASAPI backend |
| System audio capture | Implemented | Via WASAPI loopback (`audio/windows/mod.rs`); naive decimation — upgrade to `rubato` in M3 |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | |
| Durable audio segments | Pending M2 | Audio not yet written to disk — crash loses audio |
| Build | Not verified | Requires Visual Studio Build Tools 2022 + Windows 10 SDK |

**Note**: WASAPI loopback capture is implemented but untested end-to-end. The resampler uses naive decimation (no anti-aliasing filter); replace with `rubato` in M3 to reduce aliasing on wide-bandwidth meeting audio.

---

## Phase 4 — Native audio completion checklist

- [ ] macOS: Implement ScreenCaptureKit capture via `screencapturekit` crate + Swift bridge
- [ ] macOS: Validate system audio + microphone simultaneously
- [ ] macOS: Handle permission denial and OS-version fallback gracefully
- [ ] Linux: Implement PipeWire capture via `pipewire` crate
- [ ] Linux: Implement PulseAudio monitor capture via `libpulse-binding` as fallback
- [ ] Windows: Implement WASAPI loopback via `windows` crate
- [ ] All: Forward audio chunks to frontend via Tauri events at real-time rate
- [ ] All: Wire AudioEventBridge in React to feed WhisperEngine
- [ ] All: Document tested OS versions, audio backends, and hardware

Do not remove the "Scaffolded (Phase 4)" labels until native capture is verified working on the target OS.
