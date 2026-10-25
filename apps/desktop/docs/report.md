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
| node scripts/capture-screenshots.mjs | Passed; 26 local PNGs, latest regeneration 2026-10-06 |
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
| Main screens and nine scenario screenshots | Passed | 26 PNGs under docs/screenshots; index includes capture limits |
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

See the [26-image screenshot index](screenshots/README.md). Images are local Edge
web viewport captures, not native-window/game screenshots. Native screenshots and
transient interaction/result screenshots were not saved; the index lists the reason.
The saved main/scenario images were regenerated after the 2026-10-06 UI review.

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


## UI review implementation (2026-10-06)

Work Mode: standard. Scope: mock UI accessibility and review evidence only, in
`nosblox-ui-a11y` on `ui/ui-a11y`. No dependencies, native host, API, game,
network client or other worktree changes. Minimum Win: focus/contrast/keyboard
proof, updated images, four passing frontend checks and one local commit.
Stop After: this wave. Implementation/evaluation budget: one integrated self-review
with focused fixes and reruns; no separate agents.

Earlier integrated waves: ui-data added typed display/author/local/maturity,
independent ownership and maturity, featured/date/primary-action/joinability/profile
fields, two installed port fixtures and Casey. ui-cards added focus/hover action
overlays, grid launch, authors/chips, status text/icons, missing-game links,
game-badge tooltips and original colored port wordmarks. ui-header moved Settings,
tip preferences and dev scenarios into Emma’s avatar menu and consolidated the
connection indicator. ui-friends added presence avatars, ownership/missing-game
labels and networking/privacy tooltips. ui-discover added setup steps, Play,
All games, featured exclusion, filter counts, search, sort and the sticky rail.

### Owned review items

- **Done:** “Keyboard focus rings” — shared 3px focus-visible outline with a dark
  halo; matching 3px targeted rules for Discover, Friends and cards. Card Details
  uses an inset ring/halo so the card’s overflow does not clip it. Purple against
  the halo is 6.34:1; copper is 6.87:1 (both exceed 3:1).
- **Done:** “contrast of the small grey author text (looks < 4.5:1)” — the actual
  author pair already passes at **7.65:1**, so its token remains unchanged. GTA’s
  badge text, disabled labels and the tip placeholder failed and were fixed.
- **Done:** “tooltips reachable by keyboard everywhere” — 38 tooltip visits,
  14 distinct labels; each was reached with Tab, had an aria-describedby link to
  role=tooltip, appeared on focus and disappeared with Escape. Removed the redundant
  native title on Mock data, leaving its existing accessible tooltip.

The stage retains tabIndex=-1 and navigation’s programmatic focus move.
main#stage suppresses its outline and shadow even when the browser assigns
focus-visible during initial/programmatic focus. It is a reading landmark, not an
interactive control; actual controls and the skip link retain visible rings.
The initial Discover purple content frame is gone.

Disabled controls use a neutral --raised background, --muted readable labels,
a dashed neutral border and the not-allowed cursor. Accent fills are removed.
Playing keeps its distinct green state; Details blocked-action styling is preserved.
This avoids fading text below AA. The Playing
before value includes 55% opacity over the page; the invite/plan button before
value includes opacity over the dialog panel. Text placeholders use --muted at
full opacity. No layout or product-copy redesign was made in this wave.

### Contrast measurements

WCAG sRGB relative luminance, (lighter + .05)/(darker + .05), with source-over
alpha compositing and opacity applied to text/background groups. Ratios below
are rounded to two decimals; tests compare unrounded values. Every distinct
measured small-text pair is represented in tests/a11y.test.mjs (38 rendered AA pairs plus four source-derived transient/raised pairs and
two focus-halo pairs plus two disabled-opacity regressions). Existing security assertions and contrast list are unchanged.
Shared styles are grouped by foreground/background. Decorative canvas art and
intentionally dimmed inactive content behind modal backdrops are not text
readability claims. Port wordmark small text has an opaque background.

| Selector / shared small-text styles | Text before → after (unchanged if one value) | Background after (before → after if changed) | Before | After |
|---|---|---|---:|---:|
| .btn-play, .accept, .skip-link | `#120a24` | `#a37bff` | 6.24 | 6.24 |
| .btn, .small-btn, .amounts, .seg, .friend-tooltip | `#ecebf3` | `#1f1c29` | 14.12 | 14.12 |
| .nav button, input/textarea::placeholder | `#aaa5bb` | `#0d0c12` | 8.17 | 8.17 |
| .profile-avatar, .seg[aria-pressed] | `#ecebf3` | `#2a2142` | 12.72 | 12.72 |
| Small headings, .card-title, .lib-name, labels, select text, .header-tooltip | `#ecebf3` | `#16141d` | 15.40 | 15.40 |
| .card-sub, .meta, .status-line, .lib-sub, .friend .what, .friend-joinability, .filters, search::placeholder, sidebar row meta, legend | `#aaa5bb` | `#16141d` | 7.65 | 7.65 |
| .mock-badge, .b-warn, .ico-warn | `#f2a65a` | `#2e2216` | 7.65 | 7.65 |
| .icon-skyrim | `#dbe5e6` | `#3b4d56` | 6.87 | 6.87 |
| .icon-minecraft | `#10240a` | `#6aab3d` | 5.87 | 5.87 |
| .b-mashup | `#bb9eff` | `#2a2142` | 6.77 | 6.77 |
| .b-plain, .sidebar-game-badge, .seg span, .package-blocked-action | `#aaa5bb` | `#1f1c29` | 7.01 | 7.01 |
| .ok-text | `#5fd39a` | `#16141d` | 9.78 | 9.78 |
| Small body text, code, inputs, toast-independent labels | `#ecebf3` | `#0d0c12` | 16.45 | 16.45 |
| .filters[aria-pressed] | `#0d0c12` | `#ecebf3` | 16.45 | 16.45 |
| .icon-gtasa | `#2a1806 → #211305` | `#a87537` | 4.27 | 4.54 |
| .icon-skate3 | `#f2efe6` | `#45607f` | 5.65 | 5.65 |
| .warn-text, missing-game action | `#f2a65a` | `#16141d` | 9.01 | 9.01 |
| .port-art-dide span | `#fff5e9` | `#245347` | 8.11 | 8.11 |
| .icon-dide | `#f1e7cf` | `#45604f` | 5.62 | 5.62 |
| .b-port | `#e0814a` | `#33231a` | 5.31 | 5.31 |
| .icon-outerwilds | `#f4d58d` | `#24356b` | 8.21 | 8.21 |
| .icon-fallout4 | `#1f1c0b` | `#9d8f51` | 5.27 | 5.27 |
| .port-art-ror2 span | `#fff5e9` | `#44306b` | 10.36 | 10.36 |
| .icon-ror2 | `#f6dfa9` | `#5a3f7d` | 6.57 | 6.57 |
| .port-art-hl2 span | `#fff5e9` | `#71300d` | 9.15 | 9.15 |
| .icon-hl2 | `#2a1405` | `#e2782a` | 5.79 | 5.79 |
| .port-art-bo2 span | `#fff5e9` | `#69271d` | 10.21 | 10.21 |
| .icon-bo2 | `#f0d3c9` | `#3d464c` | 6.82 | 6.82 |
| .invite-card .friend-joinability, .notice, .seg[aria-pressed] span | `#aaa5bb` | `#2a2142` | 6.32 | 6.32 |
| .hint, .eyebrow outside panels | `#9b97ad` | `#0d0c12` | 6.88 | 6.88 |
| .hint, .eyebrow inside panels | `#9b97ad` | `#16141d` | 6.44 | 6.44 |
| .b-ok, .ico-ok, .toast | `#5fd39a` | `#15291f` | 8.23 | 8.23 |
| .btn-zap, .amounts[aria-pressed] | `#ffd23f` | `#1f1c29` | 11.57 | 11.57 |
| .btn-play.is-playing:disabled | `#091810 → #06210f` | `#5fd39a` | 3.57 | 9.15 |
| .error notice | `#ff6b6b` | `#321818` | 5.91 | 5.91 |
| .btn-zap-solid | `#2a2100` | `#ffd23f` | 11.05 | 11.05 |
| .game-tooltip, .card-playing | `#eeeaf7` | `#15141d` | 15.44 | 15.44 |
| .card-details-label | `#ecebf3` | `#15141d` | 15.43 | 15.43 |
| .card-live (transient grid launch) | `#eeeaf7` | `#16141d` | 15.41 | 15.41 |
| .card-error (transient grid launch) | `#ffb4b4` | `#16141d` | 10.80 | 10.80 |
| .error-text, .state-box.error p | `#ff6b6b` | `#16141d` | 6.57 | 6.57 |
| .hint inside raised confirmations | `#9b97ad` | `#1f1c29` | 5.91 | 5.91 |
| Disabled .btn-play / .accept (Send invite / plan approval) | `#140f21 → #aaa5bb` | `#644d99 → #1f1c29` | 2.73 | 7.01 |
| Disabled neutral .btn (Create / unavailable tip methods) | `#8c8a93 → #aaa5bb` | `#1b1824 → #1f1c29` | 5.13 | 7.01 |
| textarea::placeholder (Tip comment) | `#757575 → #aaa5bb` | `#0d0c12` | 4.23 | 8.17 |

The disabled Playing background before was #3a795d, after #5fd39a.
The neutral disabled pair is #aaa5bb on #1f1c29 (7.01:1). No pair measured in
the final browser runs was below 4.5:1.

### Keyboard and checks

Installed Edge headless was driven through its local DevTools protocol by Node 24’s
built-in WebSocket, without installing automation dependencies. Scratch commands:
`node .review-shots/ui-a11y/browser.mjs before`,
`node .review-shots/ui-a11y/browser.mjs after`, and
`node .review-shots/ui-a11y/keyboard.mjs`. The first two recorded 1,721 before
and 1,639 after small-text samples across 19 screen/scenario/modal visits.
The keyboard run recorded 6,107 additional text samples with zero failures,
and **211 successful focus visits** across 15 groups:

| Keyboard group | Focus visits |
|---|---:|
| discover/ | 51 |
| library/ | 16 |
| create/ | 13 |
| settings/ | 31 |
| package/ | 22 |
| package/invite | 6 |
| package/tip | 16 |
| account-menu | 3 |
| mock-scenarios | 5 |
| dialog/Set up & play | 3 |
| dialog/Choose file | 3 |
| dialog/Uninstall | 4 |
| tip-confirm | 3 |
| tip-result | 3 |
| toast | 32 |

Tab and Shift+Tab stayed in modal dialogs; Escape dismissed tooltips/dialogs.
Account menu Enter, ArrowDown, Home and End navigation was exercised. Setup,
manual-file selection, uninstall confirmation, tip review/confirmation/QR-result,
dev scenarios and toast dismissal controls were reached by keyboard. All 211
checked controls had focus-visible and at least a 3px non-none outline.
Tooltips covered all ten game labels, connection, Mock data, Friends info and
private-list lock. Test setup reset focus to body; control selection used real
DevTools-dispatched keyboard events, not element.click().

Initial probe failures were in the scratch automation: the RGB parser omitted
opaque alpha, the initial Play lookup used stale copy, and Enter omitted its
character event. These were corrected; failed probes are not counted as passes.
Shorter fixture waits explain the differing before/after sample counts. No
accessibility verdict is inferred from sample count alone.

| Command (apps/desktop) | Result |
|---|---|
| npm run typecheck | Passed |
| npm run lint | Passed |
| npm test | Passed: 246 tests in 10 files (baseline 200 in 9; +46 a11y) |
| npm run build | Passed: 46 modules, production output generated |
| node scripts/capture-screenshots.mjs | Passed: 26/26 PNGs |
| git diff --check | Passed before staging/commit |

### Screenshots and limits

Before: apps/desktop/.review-shots/ui-a11y/before/ (22 PNGs, including all
19 existing 1280×800 captures). After: apps/desktop/.review-shots/ui-a11y/after/
(26 PNGs; 23 at 1280×800). Both sets used installed Edge and disposable profiles
with the same flags and 5,000ms virtual-time budget as the capture script.
No screenshot depicts a fabricated hover/focus state; static review URLs cannot
select those. Actual keyboard focus/tooltip states were checked separately.

Committed capture list, all personally inspected:

- discover-installed-1280x800.png
- discover-game-missing-1280x800.png
- discover-playing-1280x800.png
- package-hl2rs-1280x800.png
- discover-1280x800.png
- library-1280x800.png
- create-1280x800.png
- settings-1280x800.png
- native-port-1280x800.png
- scenario-fresh-1280x800.png
- scenario-manual-needed-1280x800.png
- scenario-installed-1280x800.png
- scenario-playing-1280x800.png
- scenario-drift-1280x800.png
- scenario-game-missing-1280x800.png
- scenario-install-failed-1280x800.png
- scenario-game-running-1280x800.png
- scenario-recovered-1280x800.png
- invite-1280x800.png
- tip-1280x800.png
- discover-loading-1280x800.png
- discover-empty-1280x800.png
- discover-error-1280x800.png
- discover-1920x1080.png
- package-1920x1080.png
- minimum-1024x640.png

The index is dated 2026-10-06. Added Discover installed/game-missing/playing
and package hl2rs. The directory matches the produced list exactly; no obsolete
PNG needed removal. Inspection used seven labelled contact sheets covering every
image plus the full-size before Discover view. Scrolling content remains below
the viewport as expected.

Not verified: native Tauri window, native screen-reader announcements, and real
hover on touch devices. This task only ran the mock browser frontend. Cargo checks
were not run because no Rust/native files changed. No real game, file picker,
wallet or relay action was attempted. Temporary Vite and browser sessions are
stopped; no listeners remain on 1420
or 9333. Before/after PNGs and scratch browser evidence remain ignored in the
requested review folder.

Cleanup is **partial**. Automatic approval review rejected both the combined,
workspace-checked cleanup and a separate literal-path recursive profile deletion,
with only “blocked by policy” as the stated reason. No workaround was attempted.
These task-owned ignored paths remain in this worktree:

- apps/desktop/.review-shots/ui-a11y/profiles/ (disposable Edge profiles)
- apps/desktop/apps/ (empty nested scratch directories from a corrected relative-path mistake)
- apps/desktop/dist/ (verified production build output)

Open questions: no UI decisions outstanding. Coordinator/Emma can remove these
ignored leftovers manually and review/merge the local branch.


### UI review round 1 (2026-10-06)

Restored the committed screenshot script’s reusable .capture-profiles directory;
all four added captures and the 2026-10-06 index date remain. Disabled buttons
now use neutral --raised / --muted colors and a dashed neutral border. Disabled
.btn-play and .accept lose accent fills. Selected disabled tip methods also stay
neutral. .btn-play.is-playing:disabled retains green; the Details blocked-action
rule retains its existing solid neutral border.

| Disabled style | Text after | Background after | Round 1 before | After |
|---|---|---|---:|---:|
| .btn-play, .accept (invite/plan approval) | #aaa5bb | #1f1c29 | 6.24 | 7.01 |
| .btn, .btn-zap-solid, .seg button (neutral disabled) | #aaa5bb | #1f1c29 | 14.12 / 11.05 | 7.01 |
| .btn-play.is-playing | #06210f | #5fd39a | 9.15 | 9.15 |
| Details .package-blocked-action | #aaa5bb | #1f1c29 | 7.01 | 7.01 |

Updated the main contrast rows and a11y tests for the neutral disabled pair.
Commands passed: npm run typecheck; npm run lint; npm test (246 tests, 10 files,
including 46 a11y); npm run build (46 modules); git diff --check.
node scripts/capture-screenshots.mjs regenerated 26/26 images. Inspected all six
changed PNGs plus the regenerated, byte-identical tip PNG at full size. Invite
Send invite is visibly neutral. Playing stays green on Details.

Installed Edge computed-style checks passed on five screen/modal states and
four disabled CSS-cascade variants, including selected tip-method states. Evidence:
.review-shots/ui-a11y/round-1-disabled.json; command:
node .review-shots/ui-a11y/round-1-disabled.mjs. Cascade-only variants were temporary
DOM probes, not product-flow tests or screenshots.

Current round screenshots are retained in .review-shots/ui-a11y/round-1-after/.
The earlier before/after evidence is preserved. Native and touch-device checks
remain unverified. The temporary Vite and Edge sessions are stopped at closeout.
Previously policy-blocked cleanup still leaves ignored task profiles/build output;
this script run additionally created apps/desktop/.capture-profiles/. Nothing
from those folders is staged. No open UI questions.

### Cover art (2026-10-06)

Ten original scene illustrations were generated with Codex `image_gen.imagegen`,
individually inspected and accepted on the first output. No rejected/regenerated
images. The tool did not report an underlying model. Installed Edge canvas encoded
1920×960 WebP files at quality 0.84, 132,394–236,146 bytes each, below the 400,000-byte
cap. Exact prompts, individual sizes and final SHA-256 hashes:
[art provenance](art-provenance.md).

Covers use same-origin decorative images, bundled Unbounded titles, preserved
badges/tooltips and the purple diagonal seam. Grid art is lazy; hero art is eager.
Canvas appears only after an image error. Browser request-blocking verified both
port fallback and one failed mashup half while the other image remained loaded.
All ten game images decoded at 1920×960 (12 rendered images in Discover).

Contrast from installed Edge computed styles and WCAG luminance calculations:

| Cover text | Minimum ratio | Method |
|---|---:|---|
| Large port name | 7.42:1 | Conservative translucent plate over a pure white image pixel; exceeds 3:1 |
| Small mashup names | 16.95:1 | Solid rendered pair |
| RUST PORT | 8.11:1 | Minimum across all four solid plates |
| Game badges | 4.54:1 | Minimum across all ten badges |
| Plus separator | 15.43:1 | Solid rendered pair |

Passed: `npm run typecheck`; `npm run lint` (0 warnings); `npm test`
(274 tests, 11 files, including 28 new art tests and 18 security tests);
`npm run build` (46 modules); `git diff --check`. The initial lint run found a
missing URL import in the new test; it was fixed and lint rerun successfully.

Before/after evidence: `.review-shots/ui-art/{before,after}/`, four 1280×800 PNGs
each: discover, discover-grid, package-hl2rs, package-skycraft. Grid capture used
actual DOM scrolling. All eight views were inspected. The standard script
regenerated 26/26 [documented screenshots](screenshots/README.md); all were
inspected in seven labelled contact sheets. Browser evidence is retained in
`.review-shots/ui-art/browser-evidence.json`; full branch diff statistics in
`.review-shots/ui-art/diff-main-stat.txt`.

Skipped: native Tauri/gameplay and Cargo checks (no native/core changes).
No new dependencies, downloads, CSP changes, real-game actions, remote or push.
No open art/UI questions. Temporary Vite servers and Edge review sessions stopped;
no listeners remain on 1420, 1435 or 9345.

Cleanup is partial: automatic approval review rejected deletion with only
“blocked by policy” as its reason. Ignored leftovers are
`apps/desktop/.review-shots/ui-art/profile/`, `apps/desktop/.capture-profiles/`,
`apps/desktop/dist/`, and the accidental task scratch `.review-shots/ui-art/`
at the worktree root. Requested originals/screenshots and review scripts remain
under `apps/desktop/.review-shots/ui-art/`; generator originals also remain in
Codex's generated_images directory as required by the tool. None are staged.

## Screenshot refresh (2026-10-25, backlog P2)

`node scripts/capture-screenshots.mjs` regenerated all 26 earlier images and added six
BO2Rust page states at 1280 x 1300 (not built, approval, ready, hosting, joining, failed
join), so the checklist and session line are in frame: 32/32 captured. The review URL's
`review-port` list was stale (it named a removed `assets-missing` state and lacked the
slice 2 states); it now accepts every `PortScenario` through the exhaustive
`portScenarioNames`. The joining and failed-join images were inspected: "Joining:
Connecting to your friend ..." with Stop, and the plain firewall/network alert with Play
and Host for friends. These are mock-data web captures, not native-window images.

