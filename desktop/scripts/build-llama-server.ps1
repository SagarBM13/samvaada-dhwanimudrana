# Builds the llama.cpp `llama-server` sidecar for Windows and places it where
# Tauri's `externalBin` expects it:
#   src-tauri/binaries/llama-server-x86_64-pc-windows-msvc.exe
# Static build with the static MSVC runtime, so no extra DLLs or VC++
# redistributable are needed. Requires git, cmake and Visual Studio Build Tools.
$ErrorActionPreference = "Stop"

$LlamaCppTag = "b13032"
$Triple = "x86_64-pc-windows-msvc"

$Root = Split-Path -Parent $PSScriptRoot
$OutDir = Join-Path $Root "src-tauri/binaries"
$Out = Join-Path $OutDir "llama-server-$Triple.exe"
$Src = Join-Path $Root "src-tauri/target/llama.cpp-$LlamaCppTag"
$Build = Join-Path $Src "build-$Triple"

if ((Test-Path $Out) -and ((Get-Content "$Out.tag" -ErrorAction SilentlyContinue) -eq $LlamaCppTag)) {
  Write-Host "llama-server $LlamaCppTag already built: $Out"
  exit 0
}

if (-not (Test-Path (Join-Path $Src "CMakeLists.txt"))) {
  if (Test-Path $Src) { Remove-Item -Recurse -Force $Src }
  git clone --depth 1 --branch $LlamaCppTag https://github.com/ggml-org/llama.cpp $Src
}

cmake -S $Src -B $Build `
  -DBUILD_SHARED_LIBS=OFF `
  -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded `
  -DGGML_NATIVE=OFF `
  -DLLAMA_CURL=OFF `
  -DLLAMA_OPENSSL=OFF `
  -DLLAMA_BUILD_TESTS=OFF `
  -DLLAMA_BUILD_EXAMPLES=OFF `
  -DLLAMA_BUILD_SERVER=ON

cmake --build $Build --config Release --target llama-server --parallel

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Copy-Item (Join-Path $Build "bin/Release/llama-server.exe") $Out -Force
Set-Content -Path "$Out.tag" -Value $LlamaCppTag
Write-Host "Built $Out"
