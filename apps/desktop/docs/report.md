# Desktop mock shell acceptance report

Updated 2026-10-05. Work Mode: standard. Status: implementation and automated
checks passed; visual, keyboard and first native-window review are in progress.
Minimum Win: isolated shell and required checks. Stop After: mock shell only.

## Isolation

Created exactly the requested separate worktree/branch: nosblox-ui, ui/mock-shell,
from main commit 520668d. No main working-tree mutation, root Cargo.toml/Cargo.lock
or crates edit. Explicit root changes: whitelist .gitignore, requested UI docs,
ADR 0007 and font/dependency notices. No remote configured by this task and no push.
Parent goals/GOALS_INDEX.md is absent; skipped without creating infrastructure.

## Dependency approval and actual archive downloads

Emma approved the dependency review on 2026-10-05 and requested package-lock.json
be committed, with actual size/count reporting. First npm install used a fresh
local `.download-cache`, so every fetched package tarball was measured once from
its cached compressed bytes. Cargo counted new `.crate` archives relative to its
pre-fetch cache snapshot; cached M1 crates were reused without downloading again.

| Component | Count | Downloaded archive bytes |
|---|---:|---:|
| npm installed/fetched tarballs | 153 | 26,167,034 |
| Newly fetched Windows Cargo archives | 136 | 17,102,646 |
| Font/OF licence downloads | 7 transfers; 6 retained files | 1,363,267 |
| Total downloaded artifacts | | **44,632,947 bytes (44.63 MB / 42.57 MiB)** |

These are actual compressed package/archive and font response-body sizes, excluding
registry/index metadata and transport overhead; they are not a total network-byte
counter. Font total includes the 191,556-byte italic JetBrains Mono variant that
was replaced by the regular font. Retained font/licence bytes: 1,171,711.
npm lock: 213 package entries across platforms; 153 installed. Cargo lock: 416
registry resolutions across platforms; offline Windows metadata: 246 graph packages.
11 direct npm packages, 2 direct crates, no plugins. Installed ESLint 9.39.2
reports deprecated support; it remains the approved pin. No unapproved additions.

## Commands and results so far

| Command | Result |
|---|---|
| git worktree add ..\nosblox-ui -b ui/mock-shell | Passed; independent checkout |
| npm view pinned packages / crates registry metadata | Read exact versions; no install |
| cargo generate-lockfile | Passed after adding the missing native target; index metadata only |
| npm install --cache .download-cache --no-audit --no-fund --loglevel http | Passed; added 153 packages |
| cargo fetch --locked --target x86_64-pc-windows-msvc | Passed; 136 newly downloaded archives |
| Official Google Fonts repository font/licence fetches | Passed; fonts locally bundled |
| node scripts/generate-icon.mjs | Passed; authored seam icon |
| npm run build | Passed; TypeScript + Vite production output |
| npm run typecheck | Passed |
| npm run lint | Passed |
| npm test | Passed: 76 tests, 3 files (26 API/state, 32 tips/policy, 18 security/contrast) |
| cargo check --locked --offline | Passed after generating the required icon |
| cargo clippy --locked --offline -- -D warnings | Passed |
| cargo fmt --check | Passed |
| cargo metadata --locked --offline --filter-platform x86_64-pc-windows-msvc | Passed; notice inventory input |
| node scripts/collect-notices.mjs | Passed; 153 npm, 246 Windows Cargo, 220 distinct licence texts |
| git diff --check | Passed for tracked changes; final staged check pending |

Initial typecheck found two unchecked string indexes; corrected to charAt.
Initial lint had no tests directory; tests were then implemented.
Initial Cargo check required a Windows icon; generated from authored colours.
These initial failures are not counted as passing checks until their reruns above.

## Acceptance status

| Acceptance item | Status | Evidence/limit |
|---|---|---|
| Tauri 2, Vite, strict TS, React, own workspace | Passed | Source/config and automated structural checks |
| API and unwired Tauri stub | Passed | Contract tests; every stub method throws |
| Mock mode/no real actions | Passed structurally | Badge; no plugins/IPC; source boundary test |
| Screens and specified flows | Implemented; runtime review pending | Catalog/package/library/create/settings/rail/modal source |
| All nine scenarios + loading/empty/error | Passed API tests; runtime review pending | ScenarioControl and fixture tests |
| npm build/typecheck/lint/test | Passed | Commands above; 76 tests |
| API contract tests | Passed | Catalog, package, inventory, plans, components, social and settings |
| Lifecycle failure/rollback/drift/running/reboot tests | Passed | State machine tests |
| Split/rounding/routing/visibility tests | Passed | Total invariant and stricter routing; confirmation consumption |
| cargo check / clippy denied warnings | Passed | Independent native workspace |
| Local fonts and notices | Passed | OFL files, security test and licence inventory |
| Persistent mock badge / tips / trust / no rank by tips | Passed structurally | Fixed fixture order and policy/copy tests |
| AA contrast | Passed for 10 text/background pairs | Automated calculations; visual review pending |
| Full keyboard navigation, dialog trap/Escape | Not run yet | Requires browser/native interaction evidence |
| 1024×640 min; 1280×800/1920×1080 layout | Min passed structurally; layout not run yet | Native config; screenshot review pending |
| First tauri dev window | Not run; approval required | Emma's separate first-open gate |
| Main/scenario screenshots | Not captured yet | Local capture in progress; screenshot index will record results |
| No runtime network | Passed structurally; runtime observation pending | Production connect-src none, local fonts, no runtime clients |
| Local checkpoints/package-lock commit | Pending first checkpoint | Will record commit IDs after staging review |

## References and limitations

Browser policy refused the local file: protocol file: is not allowed. No workaround
was used to access that prototype via another browser surface. Its HTML/CSS/JS
source was read directly; a side-by-side rendered visual match is not claimed.
Melty's public UX page was read in the browser: one-click Play, paired game imagery,
invite links and plain copy informed flow review. No launcher or assets downloaded.
WebView2 154.0.4258.53 and MSVC Build Tools were found; no system component installed.

## Open questions for Emma

- Is the featured/card density right at the two requested window sizes?
- Should the friends rail hide entirely below 1100px, or gain a later drawer?
- Does the separate Review tip → confirmation step communicate split payments clearly?

Future core/vault integration must provide trusted confirmation tokens, recipient
integrity, proof checks, daily cap rollover and real permission/admission semantics.
None is implemented or claimed here. No separate tip window, updater or installer.
