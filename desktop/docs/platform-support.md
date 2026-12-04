# Platform Support

## macOS

| Feature | Status | Notes |
|---|---|---|
| Microphone capture | Implemented | Via `cpal` — requires `NSMicrophoneUsageDescription` entitlement |
| System audio capture | Implemented | Via ScreenCaptureKit (`screencapturekit` crate); requires macOS 12.3+ and Screen Recording permission |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | Detects interrupted sessions on startup |
| Durable audio segments | Pending M2 | Audio not yet written to disk — crash loses audio |
| Build | Not verified | Requires Rust toolchain (`rustup`) |

**Required permissions**:
- Microphone: granted via macOS permission dialog on first use
- Screen & System Audio Recording: manual grant in System Settings → Privacy & Security → Screen & System Audio Recording (macOS 13+)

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
