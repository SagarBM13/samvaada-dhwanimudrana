# Setup Guide — Meeting Recorder Desktop

## Prerequisites

### All platforms

| Requirement | Version | Notes |
|---|---|---|
| Node.js | ≥ 22 | Use `nvm` to match the project `.nvmrc` |
| npm | ≥ 9 | Bundled with Node |
| Rust | ≥ 1.77 | Install via rustup |
| CMake + git | any recent | Builds the bundled local-AI server (llama.cpp) |

### Install Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustup update stable
```

### macOS

- Xcode Command Line Tools: `xcode-select --install`
- macOS 12.3+ for ScreenCaptureKit system audio capture
- Grant Screen & System Audio Recording permission when prompted (System Settings → Privacy & Security)

### Linux

- `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`
- PipeWire or PulseAudio for system audio capture

```bash
# Ubuntu/Debian
sudo apt install build-essential cmake clang libclang-dev pkg-config \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev \
  libxdo-dev libssl-dev libasound2-dev libdbus-1-dev

# Fedora
sudo dnf install webkit2gtk4.1-devel gtk3-devel \
  libayatana-appindicator-gtk3-devel librsvg2-devel
```

### Windows

- Visual Studio Build Tools (C++ workload) or Visual Studio 2022
- Windows 10 v1903+ for WASAPI loopback

## Development

```bash
# From transcript/desktop/
npm install
# Once (and after the llama.cpp tag in the script changes): builds the local-AI
# server into src-tauri/binaries/. Any cargo/tauri build fails without it.
./scripts/build-llama-server.sh          # Windows: ./scripts/build-llama-server.ps1
npm run tauri:dev
```

This starts the Vite dev server (port 1420) and launches the Tauri window.
Hot reload works for the React frontend; Rust changes require a rebuild.

## Build

```bash
npm run tauri:build
```

Output:
- macOS: `src-tauri/target/release/bundle/macos/Meeting Recorder.app`
  and `.dmg`
- Linux: `.deb`, `.rpm`, and `.AppImage` in `src-tauri/target/release/bundle/`
- Windows: `.msi` and `.exe` in `src-tauri/target/release/bundle/`

## Tests

```bash
# TypeScript unit tests (no Rust required)
npm test

# Watch mode
npm run test:watch
```

Rust tests are run from the `src-tauri/` directory:
```bash
cd src-tauri && cargo test
```

## Model Download

On first launch the Whisper model (~150 MB for `whisper-small`) downloads
from HuggingFace and is cached by the browser engine. Subsequent launches
use the cached model and work offline.

To pre-download for offline use, you can copy the model files to the
browser cache directory or configure an alternate model in Settings.

### Local AI notes

The installer bundles llama.cpp's `llama-server` (Tauri `externalBin`). The
notes model is **not** bundled: the user chooses "On this computer" in first-run
setup, Settings → AI Notes, or when first generating notes, and the app
downloads it to `<app data>/models/` and checks its size and SHA-256. Two models
are offered:

- Standard: Gemma 3 4B Instruct, Q4_K_M, ~2.5 GB (`google_gemma-3-4b-it-Q4_K_M.gguf`)
- Light: Qwen 3.5 2B, Q4_K_M, ~1.3 GB (`Qwen3.5-2B-Q4_K_M.gguf`), run with
  thinking turned off

Light is the default on computers with less than 12 GB of memory; a model
already downloaded keeps being used. An interrupted or stalled download (no
data for 30 s) keeps its partial file and continues from there next time.
Each notes job starts the server on a free 127.0.0.1 port and stops it when the
job ends. Server output goes to `<app data>/models/llama-server.log`.

### Other ways to make notes

Settings → AI Notes also offers Groq, Google Gemini, OpenAI, Claude and
OpenRouter (each with an API key kept in the OS keychain), Ollama, and any
OpenAI-compatible server (address, model and optional key). Every provider's
model can be changed there.

## Troubleshooting

### "Microphone access denied"
- macOS: System Settings → Privacy & Security → Microphone → enable the app
- Windows: Settings → Privacy → Microphone → allow desktop apps

### "System audio capture not available" (macOS)
- Requires macOS 12.3+
- Grant permission: System Settings → Privacy & Security → Screen & System Audio Recording
- The ScreenCaptureKit adapter is completed in Phase 4

### "No supported audio server" (Linux)
- Install PipeWire: `sudo apt install pipewire pipewire-pulse wireplumber`
- Or PulseAudio: `sudo apt install pulseaudio`
- Ensure the audio server is running for your user session

### Build fails with "linker cc not found" (Linux)
```bash
sudo apt install build-essential
```
