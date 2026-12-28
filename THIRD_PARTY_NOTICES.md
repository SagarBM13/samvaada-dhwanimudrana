# Third-party notices

SAMVIO is released under the [MIT License](LICENSE). It is built on the open-source projects below, and it downloads AI models that come with their own terms.

## AI models (downloaded by the app, not included in this repository)

| Model | Used for | Licence |
|---|---|---|
| [Whisper large-v3-turbo](https://huggingface.co/ggerganov/whisper.cpp) (OpenAI, converted by whisper.cpp) | Speech to text | [MIT](https://github.com/openai/whisper/blob/main/LICENSE) |
| [Gemma 3 4B](https://huggingface.co/google/gemma-3-4b-it) (Google; [GGUF build](https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF)) | Meeting notes, "Standard" | [Gemma Terms of Use](https://ai.google.dev/gemma/terms) |
| Qwen 3.5 2B (Alibaba Cloud; [GGUF build](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF)) | Meeting notes, "Light" | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) |

Gemma is provided under and subject to the Gemma Terms of Use found at [ai.google.dev/gemma/terms](https://ai.google.dev/gemma/terms), including the [Gemma Prohibited Use Policy](https://ai.google.dev/gemma/prohibited_use_policy).

## Main components

| Component | Licence |
|---|---|
| [Tauri](https://github.com/tauri-apps/tauri) | MIT or Apache-2.0 |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and [whisper-rs](https://github.com/tazz4843/whisper-rs) | MIT / Unlicense |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) (bundled as `llama-server`) | MIT |
| [Symphonia](https://github.com/pdeljanov/Symphonia) (audio file import) | MPL-2.0 |
| [React](https://github.com/facebook/react) | MIT |
| [SQLite](https://sqlite.org) via [rusqlite](https://github.com/rusqlite/rusqlite) | Public domain / MIT |

The full list of Rust dependencies is in [`desktop/src-tauri/Cargo.lock`](desktop/src-tauri/Cargo.lock) and of JavaScript dependencies in [`desktop/package-lock.json`](desktop/package-lock.json); each package's licence is in its published metadata. Components under the MPL-2.0 (Symphonia and parts of Tauri's HTML parsing) are used unmodified; their source code is available at the links above and on [crates.io](https://crates.io).
