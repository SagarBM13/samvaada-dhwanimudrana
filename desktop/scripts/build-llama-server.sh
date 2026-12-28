#!/usr/bin/env bash
# Builds the llama.cpp `llama-server` sidecar that powers local AI notes and
# places it where Tauri's `externalBin` expects it:
#   src-tauri/binaries/llama-server-<target-triple>
#
# Usage: scripts/build-llama-server.sh [target-triple]
#   target-triple defaults to the host (from `rustc -vV`).
#   Supported: aarch64-apple-darwin, x86_64-apple-darwin,
#              x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu
#
# The binary is statically linked against llama.cpp/ggml (on macOS with the
# Metal shaders embedded; on Linux CPU-only with the C++ runtime linked in),
# so it is a single file with no extra libraries to bundle.
set -euo pipefail

LLAMA_CPP_TAG="b13032"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TRIPLE="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
OUT_DIR="$ROOT/src-tauri/binaries"
OUT="$OUT_DIR/llama-server-$TRIPLE"
SRC="$ROOT/src-tauri/target/llama.cpp-$LLAMA_CPP_TAG"
BUILD="$SRC/build-$TRIPLE"

case "$TRIPLE" in
  aarch64-apple-darwin) OS=macos; ARCH=arm64 ;;
  x86_64-apple-darwin)  OS=macos; ARCH=x86_64 ;;
  x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu) OS=linux ;;
  *) echo "Unsupported target for this script: $TRIPLE (use build-llama-server.ps1 on Windows)" >&2; exit 1 ;;
esac

if [[ -x "$OUT" && "$(cat "$OUT.tag" 2>/dev/null)" == "$LLAMA_CPP_TAG" ]]; then
  echo "llama-server $LLAMA_CPP_TAG already built: $OUT"
  exit 0
fi

if [[ ! -f "$SRC/CMakeLists.txt" ]]; then
  rm -rf "$SRC"
  git clone --depth 1 --branch "$LLAMA_CPP_TAG" https://github.com/ggml-org/llama.cpp "$SRC"
fi

if [[ "$OS" == macos ]]; then
  PLATFORM_FLAGS=(
    -DCMAKE_OSX_ARCHITECTURES="$ARCH"
    -DCMAKE_OSX_DEPLOYMENT_TARGET=12.3
    -DGGML_METAL=ON
    -DGGML_METAL_EMBED_LIBRARY=ON
  )
  JOBS="$(sysctl -n hw.ncpu)"
else
  PLATFORM_FLAGS=(
    -DGGML_OPENMP=OFF
    "-DCMAKE_EXE_LINKER_FLAGS=-static-libstdc++ -static-libgcc"
  )
  JOBS="$(nproc)"
fi

cmake -S "$SRC" -B "$BUILD" \
  -DCMAKE_BUILD_TYPE=Release \
  "${PLATFORM_FLAGS[@]}" \
  -DBUILD_SHARED_LIBS=OFF \
  -DGGML_NATIVE=OFF \
  -DLLAMA_CURL=OFF \
  -DLLAMA_OPENSSL=OFF \
  -DLLAMA_BUILD_TESTS=OFF \
  -DLLAMA_BUILD_EXAMPLES=OFF \
  -DLLAMA_BUILD_SERVER=ON

cmake --build "$BUILD" --config Release --target llama-server -j "$JOBS"

mkdir -p "$OUT_DIR"
cp "$BUILD/bin/llama-server" "$OUT"
chmod +x "$OUT"
echo "$LLAMA_CPP_TAG" > "$OUT.tag"
echo "Built $OUT"
# Fail if anything outside the OS is linked: users will not have it.
if [[ "$OS" == macos ]]; then
  FOREIGN="$(otool -L "$OUT" | sed -n '2,$p' | grep -v -E "^\s*(/System/Library/|/usr/lib/)" || true)"
else
  FOREIGN="$(ldd "$OUT" | grep -v -E "^\s*(linux-vdso|/lib.*/ld-linux|lib(c|m|dl|rt|pthread)\.so)" || true)"
fi
if [[ -n "$FOREIGN" ]]; then
  echo "$FOREIGN"
  echo "error: llama-server links non-system libraries (listed above)" >&2
  rm -f "$OUT" "$OUT.tag"
  exit 1
fi
