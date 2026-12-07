import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { URL, fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

describe('mock runtime boundary', () => {
  const config = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
  const manifest = readFileSync(new URL('../src-tauri/Cargo.toml', import.meta.url), 'utf8');
  // The one plugin is the Windows folder picker (ADR 0017): Windows-only and pinned.
  it('uses the local core and keeps the only Tauri plugin Windows-only', () => { expect(manifest).toContain('[workspace]'); expect(manifest).toContain('nosblox-core = { path = "../../../crates/nosblox-core" }'); const plugins = manifest.split('\n').filter(line => line.includes('tauri-plugin') && !line.trimStart().startsWith('#')); expect(plugins).toEqual(["[target.'cfg(windows)'.dependencies.tauri-plugin-dialog]"]); expect(manifest).toContain("[target.'cfg(windows)'.dependencies.tauri-plugin-dialog]\nversion = \"=2.8.4\"\ndefault-features = false\n"); });
  it('has minimum window size and bundles no installer', () => { expect(config.app.windows[0]).toMatchObject({ minWidth: 1024, minHeight: 640, width: 1280, height: 800 }); expect(config.bundle.active).toBe(false); });
  it('grants only local core IPC with no plugins or remote capabilities', () => { const capability = JSON.parse(readFileSync(new URL('../src-tauri/capabilities/mock-window.json', import.meta.url), 'utf8')); expect(capability.permissions).toEqual(['core:default']); expect(config.app.withGlobalTauri).toBe(true); expect(capability.remote).toBeUndefined(); const rust = readFileSync(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8'); expect(rust).toContain("invoke_handler"); expect(rust).not.toMatch(/reqwest/); expect(rust.match(/\.plugin\(/g) ?? []).toHaveLength(1); expect(rust).toContain("#[cfg(windows)]\n    let builder = builder.plugin(tauri_plugin_dialog::init());"); });
  // Tauri's IPC origins (ipc:, and http://ipc.localhost on Windows) are its only connections; without them macOS WebKit never delivers command replies.
  it('allows only Tauri IPC and blocks frames and remote scripts in the production CSP', () => { const csp = config.app.security.csp; expect(csp).toContain('connect-src ipc: http://ipc.localhost;'); expect(csp).toContain("default-src 'none'"); expect(csp).toContain("frame-src 'none'"); expect(csp.replace('http://ipc.localhost', '')).not.toMatch(/https?:|unsafe-inline|unsafe-eval|\*/); });
  it('only adds loopback HMR to Tauri IPC in the development CSP', () => { expect(config.app.security.devCsp).toContain('ipc: http://ipc.localhost ws://127.0.0.1:1420'); expect(config.app.security.devCsp).not.toMatch(/https:|unsafe-eval/); });
  it('contains no network, wallet, file-picker or real launch code in runtime sources', () => {
    const walk = (directory) => readdirSync(directory, { withFileTypes: true }).flatMap(entry => entry.isDirectory() ? walk(join(directory, entry.name)) : /\.(tsx?|css)$/.test(entry.name) ? [join(directory, entry.name)] : []);
    const files = walk(fileURLToPath(new URL('../src', import.meta.url)));
    for (const file of files) {
      const text = readFileSync(file, 'utf8');
      // Signer approval strings are data; opening stays behind the host command.
      const inspected = file.endsWith('mockSocial.ts')
        ? text.replace("const exampleSignerAuthUrl = 'https://signer.example.test/approve';", '') : text;
      expect(inspected, file).not.toMatch(/\bfetch\s*\(|new (WebSocket|XMLHttpRequest)|https:\/\/|window\.open\(|navigator\.credentials|type="file"|from ['"]@tauri/);
      // Copy lives in the identity settings, the tip dialog (Copy invoice) and Copy my key (the
      // public npub only, under a RELAY_RESTRICTED error).
      if (!/(SocialSettings|ZapDialog|CopyMyKey)\.tsx$/.test(file)) expect(text, file).not.toMatch(/navigator\.clipboard/);
    }
  });
  it('keeps social secrets out of logs, URLs and browser storage', () => {
    for (const name of ['SocialSettings.tsx', 'SocialFriends.tsx', 'SignerApprovalBanner.tsx']) {
      const text = readFileSync(new URL(`../src/components/${name}`, import.meta.url), 'utf8');
      expect(text).not.toMatch(/console\.|localStorage|sessionStorage|URLSearchParams|location\./);
    }
  });
  // The window draws an invoice and asks the host to open a wallet by id. It never builds a
  // payment link, never opens one itself and never keeps an invoice or a report in storage.
  it('keeps the tip and report components to drawing: no link, no storage, no inline style', () => {
    for (const name of ['ZapDialog.tsx', 'ZapHistory.tsx', 'QrCode.tsx', 'CapabilityReports.tsx']) {
      const text = readFileSync(new URL(`../src/components/${name}`, import.meta.url), 'utf8');
      expect(text, name).not.toMatch(/console\.|localStorage|sessionStorage|URLSearchParams|location\.|href=|lightning:|style=|dangerouslySetInnerHTML/);
    }
    for (const name of ['zap.ts', 'reports.ts', 'tauri.ts'])
      expect(readFileSync(new URL(`../src/api/${name}`, import.meta.url), 'utf8'), name).not.toMatch(/lightning:|localStorage|sessionStorage|dangerouslySetInnerHTML/);
  });
  it('bundles no fonts and requests none: system stacks only', () => { const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8'); expect(html).not.toMatch(/fonts\.googleapis|fonts\.gstatic|<link[^>]+font/i); expect(existsSync(new URL('../public/fonts', import.meta.url))).toBe(false); for (const name of ['styles.css', 'theme/tokens.css']) expect(readFileSync(new URL('../src/' + name, import.meta.url), 'utf8')).not.toMatch(/@font-face|url\([^)]*\.(ttf|woff2?|otf)/i); });
  it('keeps mock mode visible and scenario controls dev-only', () => { const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8'); expect(app).toContain('Mock data'); expect(app).toContain('import.meta.env.DEV'); expect(app).toContain("event.code === 'KeyD'"); });
});
// Text contrast for both themes is tested from tokens.css in a11y.test.mjs.
