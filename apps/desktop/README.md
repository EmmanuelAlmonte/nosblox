# nosblox desktop mock shell

**Mock data only.** No games, external files, wallets, Nostr, LNURL, network clients,
vaults, keys or Windows Hello are accessed. All trust, ownership, friends, invites,
payment results and QR-like codes are examples. Settings live in memory and reset
on reload. SkyCraft metadata and the PC game list are static recon fixtures.

Work Mode: standard. Minimum Win: an isolated Tauri 2 shell with typed mock flows
and the requested frontend/Rust checks. Stop After: mock shell only. No core
wiring, launchers, real payments, installers, signing or system installation.

## Run

From `apps/desktop`, with Node and the existing Windows MSVC/WebView2 prerequisites:

```powershell
npm ci
npm run dev
# Browser frontend: http://127.0.0.1:1420
npm run tauri -- dev
```

Emma approved the pinned dependency set on 2026-10-05. Emma also approved the first Tauri window, which opened and passed her layout/flow review.
The CLI is a local dev dependency. Never install it globally. No Tauri plugins.
The Rust crate has its own workspace and Cargo.lock; root Cargo files are untouched.
Bundle/installer generation is disabled.

## Review scenarios

In development, open **Emma’s avatar menu → Mock scenarios…** at the top right
or press **Ctrl+Shift+D** while the window has focus. Choose fresh install, manual files still needed, installed, playing,
game updated/version mismatch, required game missing, failed/rolled back,
game still running/uninstall blocked, or recovered after reboot. “Review SkyCraft”
opens the package. Scenarios reset package/invite fixtures but preserve preferences.

Screen-state selector: normal, loading, empty or error. Loading remains pending
until you switch state. Navigate among Discover, Library, Create and Settings;
package, invite and tip views use the same review states. Production hides the
scenario controls. **Ctrl+Shift+T** opens the current package’s tip dialog only while
this window has focus. It is a window listener, never a global hotkey or overlay.

Choose file opens an example selection dialog; it never invokes a file picker.
The two manual component pins remain unresolved, so no real verification is claimed.
Fresh Play opens a plan. Import both example prerequisites, confirm the plan, then
watch install and session progress. Installed Play launches the mock session.
Uninstall preserves external state by default and is blocked while the game is
playing. Set Installed in the dev menu to simulate an ended session.

Tip flow: choose an amount/comment/visibility/method → Review tip → explicit
recipient/domain/amount confirmation → Confirm tip. QR-like illustrations
are sequential example codes, not real invoices. NWC displays a simulated Hello
wait and example proof result. External methods never claim payment completion.

## Checks

```powershell
npm run build
npm run typecheck
npm run lint
npm test
Set-Location src-tauri
cargo check --locked --offline
cargo clippy --locked --offline -- -D warnings
cargo fmt --check
```

See [the report](docs/report.md), [dependency approval](docs/dependency-review.md),
[API mapping](../../docs/ui/api-boundary.md), [state index](../../docs/ui/states.md)
and [ADR 0007](../../docs/adr/0007-desktop-shell.md). Visual source: the read-only
`docs/design/ui-prototype.html` (on main); fonts/tokens/cards/seam/copper hatch
retain its identity. Faint text is brighter to meet AA. No Melty assets or code.

## Network boundary

Production CSP: default deny, same-origin script/style/font/image, `connect-src
'none'`, no frames, objects or form submissions. Fonts are bundled. The Rust host
registers zero commands and zero plugins; its only task is showing the window.
No frontend IPC permissions. Vite dev uses loopback HTTP/WebSocket for assets/HMR,
with dev-only inline style permission; this is tooling traffic, not app networking.
Production browser preview on port 1421 sets the strict production CSP header.
No provider is contacted even when opening a tip or browsing a profile.

## Credits and AI use

Unofficial fan project, unaffiliated with the games' developers or publishers.
Codex helped implement and verify this mock UI. Ten original environment covers
were made with Codex image generation and individually reviewed; no official
logos, characters or game assets are used. Titles use our bundled Unbounded font.
See [art prompts, review notes and hashes](docs/art-provenance.md).

The report records browser keyboard/state/layout checks, native-window launch and Emma’s native review. Native automation and packet-level network capture were not available.
