# SAMVIO

[![Latest release](https://img.shields.io/github/v/release/SagarBM13/samvaada-dhwanimudrana)](https://github.com/SagarBM13/samvaada-dhwanimudrana/releases/latest) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**AI Meeting Recorder** — *Every conversation has value.*

SAMVIO is an open-source, privacy-first meeting recorder for macOS, Windows and Linux. It records your meetings, transcribes speech on your own computer, writes meeting notes with action items, and makes every conversation searchable.

## Features

- **Recording** — your microphone and the meeting's audio, saved as it records so a crash loses at most a few seconds.
- **Transcription** — Whisper runs locally, live during the meeting and again in full quality when it ends. English, Hindi and Kannada.
- **Speaker identification** — your voice is labelled "Me"; on macOS, other participants are named from the meeting app's window.
- **AI summaries and action items** — your rough notes become structured meeting notes with next steps, using a model on your computer or a provider you choose. Templates for standups, 1:1s, customer calls, interviews, retrospectives and planning.
- **Searchable meeting memory** — search every transcript, listen back from any line, and export notes and transcripts.

## Values

- **Privacy first** — your recordings and conversations belong to you.
- **Local first** — no cloud service is required; transcription and notes can run entirely on your computer.
- **Intelligent** — transcription, summaries and meeting insights.
- **Searchable** — find what was said in earlier conversations.
- **Open source** — transparent and community-driven.

## Download

Get the installer for your computer from the [latest release](https://github.com/SagarBM13/samvaada-dhwanimudrana/releases/latest): `.dmg` for Mac (Apple chip or Intel), `.exe` or `.msi` for Windows, and `.AppImage`, `.deb` or `.rpm` for Linux. The release page explains the one-time security warning shown while the app isn't signed yet.

## Building from source

The desktop app lives in [`desktop/`](desktop). See [`desktop/docs/setup.md`](desktop/docs/setup.md) for building and running it, and [CONTRIBUTING.md](CONTRIBUTING.md) to help out.

## License

SAMVIO is released under the [MIT License](LICENSE). The AI models it downloads have their own terms; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
