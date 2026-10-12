# Platform Support

## macOS

| Feature | Status | Notes |
|---|---|---|
| Microphone capture | Scaffolded | Via `cpal` — requires `NSMicrophoneUsageDescription` entitlement |
| System audio capture | Scaffolded (Phase 4) | Via ScreenCaptureKit; requires macOS 12.3+ and Screen Recording permission |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | Detects interrupted sessions on startup |
| Build | Not verified | Requires Rust toolchain |

**Required permissions**:
- Microphone: granted via macOS permission dialog on first use
- Screen & System Audio Recording: manual grant in System Settings → Privacy & Security → Screen & System Audio Recording (macOS 13+)

**Known limitation**: The ScreenCaptureKit Phase 4 adapter is a stub. System audio capture will return an error until the Swift/ObjC bridge is implemented.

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
| Microphone capture | Scaffolded | Via `cpal` + WASAPI backend |
| System audio capture | Scaffolded (Phase 4) | Via WASAPI loopback |
| SQLite persistence | Implemented | Via `rusqlite` (bundled) |
| Crash recovery | Implemented | |
| Build | Not verified | Requires Visual Studio Build Tools |

**Known limitation**: The WASAPI loopback adapter is a stub. Enable the `windows-system-audio` feature and implement the capture loop to complete Phase 4.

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
