# nosblox desktop

**Two modes.** The native Tauri window is the real client: it runs the nosblox CLI
for games, installs and BO2Rust sessions, and `nosblox-social` for identity, friends,
presence, invites and relays (`src/features.ts`). The browser dev server
(`npm run dev`) is a mock shell: no games, external files, wallets, Nostr, LNURL,
network clients, vaults, keys or Windows Hello are accessed there, and everything
below about scenarios, tips and examples describes that mock mode. Create, the example
catalog and the payment preview (NWC, send to my phone, caps, routing, Ctrl+Shift+T)
exist only in mock mode. Tips paid from your own wallet work in both modes
(`features.zapTips`).

Added on 2026-11-15 (docs/design/verification-and-tips.md): capability reports, their
diff and the local records on the consent screen of the setup stepper (SkyCraft's
Review and agree step and BO2Rust's, hub redesign HX5; it replaced the plan dialog), and
the tip dialog for friends and packages (QR, "Open in wallet", copy, and "Invoices
shown" in Settings). Tested with fixtures on Windows only: markup tests in the
frontend and backend tests against loopback stand-ins. Not tested: macOS, the dialogs
in a running window, any real Lightning provider, any real invoice or payment.

The shell began as a mock with typed mock flows. It is now wired to the CLI and to
`nosblox-social`; mock mode remains for UI work. The app makes no payment and
installs no system component.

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

On macOS, `scripts/start-macos.sh` builds the native app and CLI from your local
checkout and then opens the app. It uses the installed Node dependencies and
cached Rust crates. Build errors appear in Terminal. Emma’s Desktop shortcut,
**Nosblox.command**, runs this script. The app is started with `open` as its own
app (`~/Applications/nosblox-dev.app`), so macOS asks about Local Network access
for nosblox itself, once; the app’s output goes to `~/Library/Logs/nosblox-dev.log`.

## Lab build (regtest)

`lab/lightning/run-app.ps1` starts the lab build of the app (cargo feature `zap-lab`, off by
default; a debug build only, a release build does not compile): tips run on a private Lightning test
network on this PC (coins without value). It requires `NOSBLOX_DATA_DIR` to be the lab's own data
folder (absolute, named `app-data`, beside the lab's `ca.der`; never the default nosblox folder) and
`NOSBLOX_SOCIAL_RELAYS` to hold `ws://127.0.0.1:<port>` relays only; otherwise it answers `LAB_ENV_REQUIRED`.
It cannot reach a real Lightning provider: it accepts regtest invoices from the lab on this PC only.

## Review scenarios

In development, choose **Mock scenarios…** at the bottom of the left rail
or press **Ctrl+Shift+D** while the window has focus. Choose fresh install, manual files still needed, installed, playing,
game updated/version mismatch, required game missing, failed/rolled back,
game still running/uninstall blocked, or recovered after reboot. “Review SkyCraft”
opens the package. Scenarios reset package/invite fixtures but preserve preferences.

Screen-state selector: normal, loading, empty or error. Loading remains pending
until you switch state. Navigate among Home, My games, Discover, Play together, Create and Profile;
package, invite and tip views use the same review states. Production hides the
scenario controls. **Ctrl+Shift+T** opens the current package’s tip dialog only while
this window has focus. It is a window listener, never a global hotkey or overlay.

What you need simulates the easy setup for SKSE and Address Library. Get SKSE /
Get Address Library opens no browser in mock mode; about three seconds later the
simulated scan "finds" the file in Downloads and ticks the step off. The Manual
files still needed scenario adds a Vortex find and a wrong-file (GOG) example, and
SKSE already in the Skyrim folder shows the kept-in-place state. Dropping a file on
the browser window, or typing a path under Choose a file manually, checks it by
name only (no file is read; GOG, .crdownload and non-archive names are refused).
Fresh Play opens a plan. Add both prerequisites, confirm the plan, then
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

Production CSP: default deny, same-origin script/style/font/image, `connect-src` only
Tauri's own IPC origins (`ipc:`, `http://ipc.localhost`; ADR 0007), no frames, objects
or form submissions. Fonts are bundled. The Rust host
registers no plugins; its commands run the nosblox CLI without a shell. The window
never sends a web address: Get <component> sends only a component id, and the host
reads that component's page from `components list --json`, accepts it only if it
matches `https://www.nexusmods.com/skyrimspecialedition/mods/<digits>[?tab=files]`,
and hands it to the default browser with ShellExecuteW "open". Typed and dropped
paths must be absolute paths on a drive letter (no UNC, device or stream paths);
the CLI accepts a file only if its bytes match a recorded pin. Window drops use
Tauri's drag-drop events under `core:default`. Vite dev uses loopback HTTP/WebSocket for assets/HMR,
with dev-only inline style permission; this is tooling traffic, not app networking.
Production browser preview on port 1421 sets the strict production CSP header.
Opening a tip reads profiles from your relays only. A Lightning provider is contacted
only after you press Continue in the tip dialog, which first shows each provider's
domain. Those requests are made by `nosblox-social` in the Rust host, never by the
window; the window sends only ids, one amount, a comment and a mode.

## Credits and AI use

Unofficial fan project, unaffiliated with the games' developers or publishers.
Codex helped implement and verify this mock UI. Ten original environment covers
were made with Codex image generation and individually reviewed; no official
logos, characters or game assets are used. Titles use the system display font (no bundled fonts).
See [art prompts, review notes and hashes](docs/art-provenance.md).

The report records browser keyboard/state/layout checks, native-window launch and Emma’s native review. Native automation and packet-level network capture were not available.
