# Milestone 3 and later work: tested versions and what remains untested

Written 2026-11-28 against `main` 3142e6d (S8.3, multiplayer-m3.md S8: "README/report record
exact tested versions and what remains untested").

Status: **draft. The S8.2 results are pending Emma's playtest.** S8.3 depends on S8.2, so
this report is final only after that playtest.

Sources: docs/backlog.md, docs/report-m1.md, README.md, MODLOG.md and the spec status lines.
Every status is copied from them and none is upgraded. "Fixture-tested" means automated
tests with synthetic data, fake binaries, loopback sockets or in-process relays.

## 1. Exact tested versions

**Games, mods and ports**

| Item | Version | Live test | Source |
|---|---|---|---|
| Skyrim SE (Steam 489830) | 1.7.104.0; SkyrimSE.exe 37,910,440 bytes, SHA-256 846efccf0c1374d71f892907f46549560f2fcb0a75cb87a3eed438baa0f1402f; build hint 24914197 | Emma's PC, 2026-10-07 | report-m1.md |
| SKSE64 (Steam) | 2.3.1 (PE 0.2.3.1); 952,607 bytes, SHA-256 7bad616e…ae250 | Emma's PC, 2026-10-07 | report-m1.md, manifests/components.json |
| Address Library AIO (1.7.104.0) | v13; 6,640,552 bytes, SHA-256 be0c7c07…055f | Emma's PC, 2026-10-07 | report-m1.md |
| SkyCraft | 0.1.2; SkyCraft-0.1.2.zip 25,111,237 bytes, SHA-256 1133ecde…392c3; Prism 11.1.1, Minecraft 26.3, Fabric API 0.161.0+26.3, e4mc 6.2.2 | Emma's PC, 2026-10-07 | report-m1.md |
| BO2Rust | pin 5211c776; earlier d60deaa7 (2026-10-25) and 26e88487 (2026-10-17) | d60deaa7: PC, coordinator, 2026-10-25 (JF1P, JF7). 5211c776: Mac, CLI Play only, 2026-10-26, coordinator | AGENTS.md; backlog MP6, MP7, JF0 |
| BO2Rust prepared folder | digest 1167dc4b… | imported on the Mac and a PC test profile, 2026-10-26 | backlog MP6 |
| Black Ops II (Steam 202970/202990/212910) | read-only content source, no version pin | PC 2026-10-25; Mac folder found by `port-status` 2026-11-28 | backlog P4.1 |

Live BO2Rust runs on Windows used d60deaa7. 5211c776 was built and approved on a PC test
profile; no Windows launch of it is recorded.

**Machines and toolchains**

| Item | Version |
|---|---|
| PC | Windows 11 Pro 10.0.26200, x64 MSVC |
| Mac | MacBook, Apple M5, arm64, 24 GB; macOS 26.7.2 (25G332) on 2026-11-28 (the 2026-10-26 runs were on 26.6) |
| Rust | PC 1.99.0; Mac 1.95.0; minimum 1.93 (Cargo.toml) |
| Node.js | v24.22.2 on the PC; v24.22.2 also present on the Mac (Homebrew `node@24`) |
| Front end | React 19.2.4, TypeScript 5.9.3, Vite 7.3.1 |
| Tauri | 2.12.1 |

Key crates (Cargo.lock at 3142e6d): nostr 0.45.5, nostr-sdk 0.45.4, nostr-connect 0.45.2,
rustls 0.23.46, lightning-invoice 0.34.2, qrcode 0.14.1, zip 8.6.0, sevenz-rust2 0.23.0,
windows 0.58.0 (root) and 0.62.2 (desktop). Regtest lab images: bitcoin/bitcoin:32.1 and
lightninglabs/lnd:v0.21.8-beta, pinned by digest.

**Latest automated runs (each with its own date):**
- PC, 2026-11-28: root 1365 passed, 13 ignored; Tauri 163; desktop 1351 vitest; clippy and
  fmt clean.
- PC, 2026-11-28, after the TV6 merge (283b720 plus test-only fixes): root 1437 passed;
  Tauri 177; desktop 1385 vitest, tsc, lint, build; clippy and fmt clean.
- Mac, 2026-11-28 (e907c0e): whole workspace 1327 passed, 0 failed, 11 ignored; Tauri 148,
  1 ignored; clippy and fmt clean; Windows-only tests gated with a reason. The front end is
  built on the PC (the Mac has no `node_modules`).

## 2. Status by area

**Milestone 1 (Windows):** install, SKSE start, SkyCraft load, hidden Minecraft, launch
through nosblox and exact uninstall: live, 2026-10-07, Emma ran every write and launch.
Fixture only: uninstall that keeps game-created files. Not run live: `verify --full`, the CLI
direct-download branch.

**Milestone 2:** identity and friends, NIP-46 signer: fixture-tested (no dated live relay
run recorded). MP3 Mac keychain: real round trip in the Mac desktop session, 2026-11-19, by a
delegated agent.

**Milestone 3:** fixture-tested: S1-S3b signaling and invites, S5 presence, S6.1-S6.3
candidates, S7.1a, S7.1b and S7.3 private relays, S7.2/S7.2a relay sign-in (no live relay),
S7.2b F3 and P5, H1 transport. S4 desktop invites: fixture-tested plus a 1280 px visual check.
LAN dev relay: live on one PC, coordinator, 2026-10-25 (JF7). S8.1: done (reviews of
2026-10-17, 2026-10-25 and 2026-11-28); every open finding is fixed and fixture-tested (backlog "S8.1 findings after wave 2"). Not tested,
need Emma: S6.4, S6.5, S8.2.

**Desktop (Windows):** P1 fixture-tested; P2 mock captures only; P4 fixture-tested plus a
1024 px check; P3 not tested. BO2Rust page in the real window: live, coordinator, 2026-10-25
(JF6).

**Milestone 4 (BO2Rust):** P4.3, P4.5, JF1P live on the PC, 2026-10-25 (d60deaa7). JF2-JF6
fixture-tested then live on one PC. JF7: steps 1-11 live; one kill each and
HOST_NOT_RUNNING not tested. P4.4 removal: fixture only. JF8, P4.8: not tested. JF9: mock only.

**Mac:** MP1, MP2 fixture-tested on the Mac (root refusal not tested). MP4: builds, tests
pass; the playtest app was rebuilt from e907c0e on 2026-11-28; real window and keychain
prompt untested (Emma). MP6 built, approved and imported on both machines, 2026-10-26.
MP7: CLI Play on the Mac, 2026-10-26; not through the app. MP8: not tested.

**Verification and tips:** TV1 fixture-tested, real SkyCraft archive read once
(2026-11-15). TV2-TV5 fixture-tested; TV1-TV5 and ZT1-ZT7, ZT11 now also pass on the Mac
(2026-11-28, e907c0e; Windows-only cases are named in the backlog rows). TV7 fixture-tested on both machines, real Mac outputs
read 2026-11-28. TV8 markup tests only. TV12 fixture-tested, Windows only. TV6: fixture-tested,
merged 2026-11-28 with Emma's approval; VA33 read the real SkyCraft archive (three approvals);
no live install under the new rule (gate 2). HX15, TV10, TV11: local slice fixture-tested,
no real record shipped. TV9: needs Emma. ZT1-ZT8, ZT11 fixture-tested;
dialogs not seen in a running window. ZT12 built and tested on Windows and the Mac (lab build, 2026-11-28); ZT13 built (Windows). ZT14 partial: one 21-sat
regtest tip without the window, Emma's PC, 2026-11-16. ZT10 not tested (gate 5).

**Hub redesign:** HX1, HX2 done (vision wording awaits Emma's read). HX3-HX7, HX13 fixture
or mock tested, not in the Tauri window. HX8-HX11 fixture-tested, no real release pinned or
run. HX12 not built (gate 1). HX14 fixture-tested with mock and fake/real CLI, not in the Tauri
window. HX16 fixture-tested: commit signature fact and signed source tags; no key check.

## 3. S8.2 results: pending Emma's playtest

| Check | Result |
|---|---|
| Two Windows PCs, separate npubs, live relays: invite, accept, descriptor, join SkyCraft | pending |
| S6.4 LAN join through an invite | pending |
| P3 title and crash screens | pending |
| Uninstall and restore on both PCs | pending |

The playtest kit is prepared by the coordinator for Emma's session.

## 4. What remains untested

Needs Emma: S8.2, S6.4, S6.5, P3, JF7 (kills, HOST_NOT_RUNNING), JF8, P4.8, MP4, MP7, MP8,
ZT10, TV9, HX12, the first live install under the TV6 rule (gate 2).

Other "not tested" notes in the backlog: `verify --full` live; Get and drag-and-drop in the
native window; Steam offline mode; other Skyrim versions and stores; native-window
screenshots (P2); real LAN bind with the firewall on a second PC (JF2); JF3 codes read as
OTHER; the joiner-side watcher (JF5); the real window for JF9; P4.4 on the real data
folder; MP1 root refusal; the Mac app (MP2, MP3); a downloading fetch (TV4); a running window
(TV8, ZT8); TLS against the bundled web roots (ZT1); public and anonymous zaps and the wallet
handoff (ZT7); `reset.ps1 -Yes`, `pay.ps1 -Show` and a start after reboot (ZT13); a tip
through the window and a third-party provider (ZT14); a live relay (SEC1); HX3 and HX13 not
reviewed by Emma; HX4-HX7 and HX13 not run in the app; HX6 session recovery still needs the
terminal.

## 5. README changes

README lines 24 and 26 (macOS "not tested", Mach-O "not analysed", the SkyCraft archive "not
run through it") were corrected on 2026-11-28. The S8.2 results and the rest of the README
update land with the final S8.3.
