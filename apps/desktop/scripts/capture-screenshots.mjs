// Capture the requested local preview with the already-installed Edge binary.
// No browser/tool download, remote URL, game content or native Tauri launch.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync, statSync, unlinkSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const edge = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
if (!existsSync(edge)) throw new Error('Existing Edge not found. Screenshots are not captured; do not install a browser without approval.');
const output = join(root, 'docs/screenshots'); mkdirSync(output, { recursive: true });
const captures = [
  ...['installed', 'game-missing', 'playing'].map(s => [`discover-${s}`, 'discover', s]),
  ['package-hl2rs', 'package', 'installed', 'hl2rs'],
  ['discover', 'discover', 'fresh'], ['library', 'library', 'installed'], ['create', 'create', 'fresh'], ['settings', 'settings', 'fresh'], ['native-port', 'package', 'fresh', 'bo2rust'],
  ...['fresh', 'manual-needed', 'installed', 'playing', 'drift', 'game-missing', 'install-failed', 'game-running', 'recovered'].map(s => [`scenario-${s}`, 'package', s]),
  ['invite', 'package', 'installed', 'skycraft', 'normal', 'invite'], ['tip', 'package', 'installed', 'skycraft', 'normal', 'tip'],
  ...['loading', 'empty', 'error'].map(s => [`discover-${s}`, 'discover', 'fresh', 'skycraft', s]),
];
const rows = [];
for (const [name, page, scenario, pkg = 'skycraft', state = 'normal', modal = '', port = ''] of captures) await capture(name, page, scenario, pkg, state, modal, 1280, 800, port);
await capture('discover', 'discover', 'fresh', 'skycraft', 'normal', '', 1920, 1080);
await capture('package', 'package', 'installed', 'skycraft', 'normal', '', 1920, 1080);
await capture('minimum', 'discover', 'fresh', 'skycraft', 'normal', '', 1024, 640);
// The BO2Rust page through slice 2 (setup, Play and Host, hosting, joining, a failed join),
// tall enough to show the checklist and the session line.
for (const port of ['not-built', 'approval', 'ready', 'hosting', 'joining', 'join-failed']) await capture(`bo2rust-${port}`, 'package', 'fresh', 'bo2rust', 'normal', '', 1280, 1300, port);
async function capture(name, page, scenario, pkg, state, modal, width, height, port = '') {
  const file = `${name}-${width}x${height}.png`; const target = join(output, file);
  const params = new URLSearchParams({ 'review-view': page, 'review-scenario': scenario, 'review-package': pkg, 'review-state': state, 'review-modal': modal, 'review-port': port });
  const url = `http://127.0.0.1:1420/?${params}`;
  // Edge's Windows launcher can return before its renderer writes the image.
  // Use a unique disposable profile and wait for this one output to stabilize.
  const profile = join(root, '.capture-profiles', `${name}-${width}-${height}`); mkdirSync(profile, { recursive: true });
  if (existsSync(target)) unlinkSync(target);
  const result = spawnSync(edge, ['--headless', '--disable-gpu', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update', '--disable-sync', '--disable-extensions', '--hide-scrollbars', '--force-device-scale-factor=1', `--user-data-dir=${profile}`, `--window-size=${width},${height}`, '--virtual-time-budget=5000', `--screenshot=${target}`, url], { windowsHide: true, timeout: 25000, encoding: 'utf8' });
  for (let attempt = 0; attempt < 100 && !existsSync(target) && !result.error; attempt++) await new Promise(resolve => setTimeout(resolve, 100));
  if (existsSync(target)) await new Promise(resolve => setTimeout(resolve, 300));
  const captured = !result.error && existsSync(target) && statSync(target).size > 1000;
  rows.push(`| ${name} | ${width} × ${height} | ${captured ? `[Captured](${file})` : 'Not captured: ' + (result.error?.message ?? 'Edge produced no screenshot')} |`);
  process.stdout.write(`${file}: ${captured ? 'captured' : 'NOT CAPTURED'}\n`);
}
writeFileSync(join(output, 'README.md'), [
  '# Screenshot index', '', `Captured ${new Date().toISOString().slice(0, 10)} from the local Vite frontend with the installed Edge headless renderer.`,
  'These are web viewport images, not captures of the native Tauri window or game content.',
  'Dev-only review URLs select fixture/screen state and never confirm actions or payments.',
  'Actual keyboard/interactions are verified separately; images alone do not establish behavior.', '',
  '| Screen/scenario | Viewport | Result |', '|---|---|---|', ...rows, '',
  'Transient install steps and payment-result dialogs require interaction and are not captured by this static URL script.',
  'Native Tauri-window screenshots: not captured by this script; native automation is unavailable in this session.',
].join('\n'));
