# nosblox desktop shell: final report

Date: 2026-10-05. Work Mode: standard. Mock shell implemented and validated.
Emma approved the first native opening and confirmed its layout and flow look
right. Both requested copy passes are complete, with no subsequent structure or
flow redesign. No core wiring or real game, file, Nostr, wallet or keychain action.

Minimum Win: isolated Tauri shell, typed mock API, requested flows and checks.
Stop After: mock shell only. No plugins, global installs, system components,
global hotkeys, separate tip window, updater, installer or code signing.

## Isolation and commits

The exact requested worktree was created at nosblox-ui on ui/mock-shell, from
520668d. Milestone 1's main checkout was not edited. Diff against 520668d contains
no root Cargo.toml, root Cargo.lock or crates change. The main checkout's final
git status was clean. No remote or push was added or used.

Checkpoint **5c94c7d** contains the initial shell and package-lock.json, committed
after the approved install. The final validation/copy checkpoint follows this
report; `git log ui/mock-shell` supplies its ID without a self-referential hash.
Root exceptions are the requested whitelist, notices, UI docs and ADR 0007;
Emma's later explicit copy request also updates ADR 0006 documentation on this
UI branch, without changing that document in the main working tree.
Parent goals/GOALS_INDEX.md was absent and was skipped, not recreated.

## Dependency approval and actual download size

Emma approved the exact set in [dependency-review.md](dependency-review.md) before
the first npm install/Cargo fetch. No later package additions occurred.

| Downloaded artifact | Count | Measured response/archive bytes |
|---|---:|---:|
| npm compressed package tarballs | 153 | 26,167,034 |
| Newly fetched Windows Cargo .crate archives | 136 | 17,102,646 |
| Font and OFL licence transfers | 7; 6 retained files | 1,363,267 |
| **Total artifacts** | | **44,632,947 bytes: 44.63 MB / 42.57 MiB** |

npm used a fresh task cache; gzip tarball blobs were summed. Cargo's new archives
were measured against a before-fetch cache listing; existing cached crates were
reused. These are actual artifact bytes, excluding registry/index metadata and
transport overhead; this is not a packet-level total network-byte measurement.
The font download includes a 191,556-byte italic JetBrains Mono variant replaced
by the regular one. Retained font/licence source is 1,171,709 bytes after trimming
two trailing licence spaces; licence wording and font bytes are unchanged.

Counts: **153 installed npm packages**, 213 all-platform npm lock entries;
**416 all-platform Cargo registry resolutions**, 246 Windows graph packages.
11 direct npm packages, 2 direct Rust crates, 0 plugins. No global installation.
The licence inventory contains 220 distinct discovered licence/NOTICE texts.
ESLint 9.39.2 reports deprecated support; it remains the approved exact pin.

## Commands and results

All commands ran in the separate UI worktree except the explicitly requested
git worktree creation and read-only references/environment checks.

| Command/check | Result |
|---|---|
| git -C nosblox worktree add ..\nosblox-ui -b ui/mock-shell | Passed; separate checkout |
| npm view exact pins; official crates registry metadata | Passed; versions verified without installation |
| cargo generate-lockfile | Passed; resolved index metadata only before fetch approval |
| npm install --cache .download-cache --no-audit --no-fund --loglevel http | Passed; added 153 packages |
| cargo fetch --locked --target x86_64-pc-windows-msvc | Passed; 136 new downloaded archives |
| Official Google Fonts repository font/OFL fetches | Passed; three locally bundled font families |
| node scripts/generate-icon.mjs | Passed; authored seam icon |
| npm run build | Passed; strict TS and production Vite output |
| npm run typecheck | Passed |
| npm run lint | Passed |
| npm test | Passed: **80 tests, 4 files** |
| cargo check --locked --offline | Passed |
| cargo clippy --locked --offline -- -D warnings | Passed |
| cargo fmt --check | Passed |
| cargo metadata --locked --offline --filter-platform x86_64-pc-windows-msvc | Passed; independent Windows graph |
| node scripts/collect-notices.mjs | Passed; 153 npm / 246 Cargo packages, 220 distinct licence texts |
| npm run dev | Passed; task-owned loopback server on 127.0.0.1:1420 |
| npm run tauri -- dev --no-watch --config .tauri-review.json | Passed after approval; reused that server, compiled in 54.29 seconds and opened native window |
| Get-Process native title/handle | Passed; “nosblox · Mock data”, nonzero window handle; Emma independently accepted layout/flow |
| Local Vite preview on 127.0.0.1:1421 | Passed under strict production CSP |
| Local response CSP header inspection | Passed; matches production default-deny policy |
| Browser keyboard/state/layout checks | Passed as detailed below |
| node scripts/capture-screenshots.mjs | Passed; 22 local PNGs, regenerated after copy fixes |
| git diff --check / final staged whitespace check | Passed after trimming removed-copy blank lines |

The native review override set only beforeDevCommand to null because the task's
Vite server was already running. It did not change permissions or CSP. Standard
README commands start the dev server normally. MSVC Build Tools and WebView2
154.0.4258.53 were present; no toolchain/system component was installed.

Initial failures were corrected before the final passes: two unchecked string
indexes; a missing tests directory; the required Windows icon; Node type imports
in a structural test (moved to .mjs without a new dependency); and Edge's launcher
returning before capture (now waits for each file). No failed run is called passed.

## Test counts

| File | Passed |
|---|---:|
| mock.test.ts: API contract, lifecycle, rollback, drift, running/reboot recovery, trust, unwired stub | 26 |
| tips.test.ts: amounts, rounding, routing, visibility, confirmation consumption, caps/results | 32 |
| product-rules.test.ts: friends/privacy/invites, catalog order/trust, ungated install/launch, detection | 4 |
| security.test.mjs: workspace/window/CSP/capabilities/no runtime clients/fonts/dev controls and 10 AA text pairs | 18 |
| **Total** | **80** |

## Runtime evidence

Browser checks used the same frontend shown by Tauri:

- Keyboard entry to Discover, Library, Create, Settings, SkyCraft, invites and tips.
- Ctrl+Shift+D and keyboard select controls reached all **nine scenarios**.
- Fresh manual selections → confirmation plan → install → Playing completed.
- Uninstall default external removal was **false**. Recovered uninstall kept worlds,
  accounts and saves. Running-game uninstall was blocked with its remedy.
- Failed install reached rolled back; drift/missing-game fixtures blocked launch.
- Tab/Shift+Tab wrapped inside the native HTML dialog. Escape closed it; planning
  dialog focus returned to Play after the asynchronous planning step.
- Invite selection and mock sending completed.
- All **four payment methods** required Review tip and a recipient/domain/total
  confirmation. Public copy contained actual names, sats and package.
- QR invoices advanced separately. Phone toast, NWC Hello waiting and paid result,
  and lightning/copy result were observed. Every result is simulated.
- Saving Settings and the over-5,000-sat phone rule worked: a 5,001-sat tip routed
  to phone and still required explicit confirmation.
- **21 settled screen states** were inspected: loading/empty/error for Discover,
  Library, Create, Settings, package, invite and tip. Error views offered Retry.
  Held modal review states used existing dev-only review URLs; normal screen,
  dialog and fixture entry was exercised by keyboard.
- DOM layout checks at **1024×640, 1280×800 and 1920×1080** found no horizontal
  overflow; the rail hid at 1024 and showed at both larger sizes. Local fonts loaded.
- Production preview showed **one Mock data badge**, no scenario menu, local asset
  URLs, loaded fonts and **zero captured warning/error console entries**, including
  opening tipping under the strict CSP.

Browser automation could not access Performance resource timing. No packet capture
or native WebView network trace was performed. No claim is made about all OS-level
WebView background activity. Network enforcement evidence is the strict production
connect-src 'none' response/config, no remote runtime assets/clients or IPC/plugin
permissions in source, boundary tests, and successful production rendering.
Dev asset/HMR traffic is explicitly loopback-only tooling traffic.

## Acceptance status

| Item | Status | Evidence or limitation |
|---|---|---|
| Isolated Tauri 2 / React / Vite / strict TS shell | Passed | Separate worktree and Rust workspace; no M1 implementation diff |
| LauncherApi, MockApi, throwing TauriApi stub, mapping docs | Passed | Contract tests and api-boundary.md |
| Persistent mock badge; no real actions | Passed | Single badge with tooltip; zero plugins/commands/IPC; source and tests |
| Discover, both package variants, Library, rail, Create, Settings | Passed | Browser review and screenshots; Emma native layout/flow review |
| Install/plan/play, failure/rollback, drift, uninstall/running/recovery | Passed | Tests and browser interactions/fixtures |
| Invite and four-method tipping/confirmation | Passed | API tests and keyboard browser flows |
| Payment settings/privacy/trust/identity/relays placeholders | Passed | In-memory API, validation, browser settings/routing checks |
| Each screen loading/empty/error | Passed | 21 settled browser states and fixture contract checks |
| All nine scenarios reachable by keyboard | Passed | Dev shortcut and keyboard selects in browser frontend |
| Dialog focus/Escape and visible focus | Passed | Shared native-dialog behavior observed; screenshots and reduced-motion CSS |
| AA dark-theme text contrast | Passed | 10 computed text/background pairs; rendered review |
| Minimum window / requested layouts and collapsed rail | Passed | Tauri minimum config, DOM measurements and PNGs at all three sizes |
| npm build / typecheck / lint / Vitest | Passed | 80/80 tests; all commands passed |
| cargo check / clippy denied warnings | Passed | Independent src-tauri workspace |
| Local fonts, licences and dependency notices | Passed | Bundled TTF/OFL files and licence inventory |
| First tauri dev opening after approval | Passed | Native title/handle and Emma review |
| Native-specific keyboard automation | Not run | Native automation unavailable; shared frontend keyboard checks passed |
| Main screens and nine scenario screenshots | Passed | 22 PNGs under docs/screenshots; index includes capture limits |
| No remote app networking / CSP verification | Passed | Config/header/source boundary checks; production UI renders without console errors |
| Packet-level/native WebView traffic capture | Not run | Tooling unavailable; not inferred from console or source checks |
| Prototype opened in a browser | Not run | Browser policy refused file:; source was read, no bypass attempted |
| Local commits / package-lock; no push | Passed | Initial checkpoint and final validation/copy checkpoint |

## Copy fixes and preserved rules

The requested privacy/disclosure/routing/missing-game text is in place. Duplicate
mock banners, creator/page “example” suffixes, ranking/ownership/friendship policy
disclaimers and the empty rule-only tips panel were removed. The badge tooltip and
dev controls explain simulation; only fake QR codes retain explicit example labels.

The **full before/after scan**, including additional “never/does not/cannot/No…”
statements and the useful state/consequence text retained, is in
[copy-review.md](copy-review.md), which is part of this report. Rules still have
dedicated tests: tips do not gate content; payment does not change social state,
catalog order or trust; detection does not grant ownership. docs/ui/states.md and
ADR 0006 document these boundaries. No payment or filesystem behavior was added.

## Screenshots and cleanup

See the [22-image screenshot index](screenshots/README.md). Images are local Edge
web viewport captures, not native-window/game screenshots. Native screenshots and
transient interaction/result screenshots were not saved; the index lists the reason.
The saved main/scenario images were regenerated after Emma's copy fixes.

Task-owned browser previews, native review window and temporary servers were stopped
through their owned sessions; process and listener checks found no remaining app
or servers. Node dependencies/build output and the independent Cargo target remain
ignored for local development. No user browser profile or game state was touched.

Automatic approval review rejected the combined cleanup command. A safer scoped
recursive deletion was also rejected with only “blocked by policy” as the stated
reason. No deletion workaround was attempted. These ignored task-owned folders
remain, outside the Git delivery:

- `C:\Users\emman\Documents\EmmaWorkShop\nosblox-ui\apps\desktop\.capture-profiles`
- `C:\Users\emman\Documents\EmmaWorkShop\nosblox-ui\apps\desktop\.download-cache`

Ignored review scratch files (.tauri-review.json, .download-measurements.json,
.cargo-metadata.json and src-tauri/.cargo-cache-before.txt) remain as well. They
were not staged. This cleanup limit does not affect source, builds or acceptance.

## Open questions for Emma

**None outstanding about layout or flows.** Emma accepted the native structure and
requested only the completed copy fixes. Future trusted core/vault transport,
confirmation tokens, real admission/ownership evidence, proof checking and daily
cap rollover remain outside this mock task and are not implemented or claimed.
