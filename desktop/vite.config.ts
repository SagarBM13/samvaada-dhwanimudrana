import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port in dev mode
const TAURI_DEV_PORT = 1420;

export default defineConfig(({ command }) => ({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: TAURI_DEV_PORT,
    strictPort: true,
    // Rust build output (incl. the cloned llama.cpp source) is not frontend code.
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // Tauri supports ES2021 on all targets
    target:
      process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari13",
    minify: command === "build" ? "esbuild" : false,
    sourcemap: command !== "build",
  },
  // Allow the Tauri webview to access local model files via the asset protocol
  envPrefix: ["VITE_", "TAURI_ENV_"],
  test: {
    environment: "happy-dom",
    globals: true,
    setupFiles: ["./tests/unit/setup.ts"],
    include: ["tests/**/*.test.{ts,tsx}"],
  },
}));
