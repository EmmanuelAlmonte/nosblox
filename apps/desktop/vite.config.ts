import { defineConfig } from 'vitest/config';

export default defineConfig({
  clearScreen: false,
  // The Rust build output is not frontend source. Watching it made the dev server exit
  // with EBUSY while the linker held the app binary (2026-11-16).
  server: { host: '127.0.0.1', port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**'] } },
  preview: {
    host: '127.0.0.1', port: 1421, strictPort: true,
    headers: { 'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'" },
  },
  test: { include: ['tests/**/*.test.{ts,mjs}'], environment: 'node' },
});
