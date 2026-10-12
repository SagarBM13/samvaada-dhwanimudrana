/** Generate a UUID v4 using the Web Crypto API (available in Tauri webview). */
export function v4(): string {
  return crypto.randomUUID();
}
