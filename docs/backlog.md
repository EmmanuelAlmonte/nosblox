# nosblox backlog

Track open criteria here and update the row in the same commit as its evidence. Find closed dependencies and their evidence in the [2026-12-04 archive](archive/backlog-through-2026-12-04.md). Fixture tests and live verification are recorded separately. A fixture pass leaves a manual acceptance row open.

## Active work

Emma paused feature work on 2026-12-04. HX12 title additions, new game modes,
Nostr and curator features, and Lightning work are on hold. Bridgeworks is
frozen. Approved BO2Rust source scope covers SL3 and SD15 on
`nosblox/invites`. The primary BO2Rust checkout remains read-only.

1. Audit and clean up the repo and hosts.
2. Finish SL3 and session ownership, replace desktop CLI polling with core
   library calls, and split touched monoliths.
3. Expand fixture coverage, then run the [live acceptance plan](playtest-bo2rust.md#acceptance-test-plan).

Stop at each phase boundary and report Status, Changed, Verified, and Needs
Emma. See [session lifecycle](design/session-lifecycle.md) for A1–A13 and
[native ports](design/ports-m4.md) for SD15. See the
[Phase 1 audit](archive/repo-hygiene-2026-12-04.md) for repo,
Windows access and check results. The Mac and PC 1 automated gates passed at
`f937453`. Phase 2 adds the host-owned view, direct library reads and the SL3 source pin.
The full Mac and unelevated PC 1 fixture gates passed at `ba82669`. The
[Phase 2 results](../MODLOG.md#2026-12-04---phase-2-session-lifecycle-consolidation)
record both host checks. Phase 3 adds an active L11 fixture, SD15 concurrent
exchange checks, L15 join-details recovery, and portable check and trace tools.
The [Phase 3 automated gates](../MODLOG.md#2026-12-05---phase-3-lifecycle-fixtures-and-two-machine-acceptance)
passed on the 24 GB Mac and unelevated Windows PC 1 at `6ede324`. Emma restored
the 8 GB Mac to the live pass. Final acceptance requires the checks on a
common candidate across all three machines.
The first approved live startup found a regression in desktop Steam discovery.
The direct core read now uses the same discovery as the CLI when no game
folder is saved. A fixture covers both discovery and saved-folder precedence.
Both complete gates passed again on the corrected launcher at `2ee5c55`.
Emma approved the runtime hashes and live launch. Live startup on the Mac
and the corrected PC 1 launcher are recorded in [MODLOG](../MODLOG.md#approved-runtime-activation-and-launcher-startup).
On 2026-12-07 PC 1 hosted Raid Free-for-All with both Macs connected through
the match result. The Air passed in-game invite, return and rejoin checks.
The rerun invite appeared in both running Mac games in under one second.
Both Macs returned home after PC 1 stopped. The rematch verified Air-to-PC
aim synchronization, a PC-to-Air host switch and a revoked-invite refusal.
The automated rerun verified all three spawns. A separate Raid Domination
rematch verified active gameplay and lobby return on all three machines.
The team result remains unverified. Mac-to-Mac joining stays open. See the
[live result](../MODLOG.md#raid-domination-rematch-review) and the
[one-command runbook](playtest-bo2rust.md).

On December 8, A13 passed live. PC 1 and both Macs played Raid Free-for-All
through the score limit and returned to the shared lobby. PC 1 won with
30 kills. [Match evidence](../MODLOG.md#free-for-all-restart-on-2026-12-08).

BO2Rust build and Play run directly. Activation and launch verify output
hashes and enforce the blocklist. A real Windows rebuild activated and
launched through the supervisor on loopback without confirmation flags.
[Build workflow](design/ports-m4.md#p43-runtime-build-and-verification).

### Frontend dependency security

Emma approved the 14 Windows npm patch archives on 2026-12-09. Vite 7.3.8,
Vitest and its mocking package 4.1.12, and esbuild 0.28.2 were installed
offline with install scripts disabled. The full Windows automated suite
passed, including 1,582 frontend tests and both firewall audits.

Emma waived the release-age minimum for these updates on 2026-12-09. The
candidate lockfile selects cross-spawn 7.1.2, minimatch 11.0.10 for the
TypeScript parser, and typescript-eslint 8.74.0. It overrides Vitest's
es-module-lexer to 3.0.5, which removes the reported eval-based string
decoding. Emma approved 19 archives totalling 5,517,215 bytes. All matched
the approved sizes and lockfile SHA-512 digests. OSV returned no advisories
for the Windows and Mac dependency sets. Socket returned no malware flags
for the reviewed versions. PC 1 and both Macs installed offline with install
scripts disabled and passed the full check at `477fbef`, including the
lexer regression test.

### HUD pin acceptance

All three machines activated BO2Rust `f443a9e8`. The Windows HUD resize
fixture passed. In the five-point Free-for-All, all three clients joined,
spawned and returned to the shared lobby after the Pro won with five kills.
Emma confirmed the match result and Windows HUD alignment after resizing.
She accepted the live result. The Air frame marker, Mac-to-Mac invites,
and launcher close and reopen have no separate verification on this pin.
[Candidate evidence](../MODLOG.md#hud-pin-verification-on-2026-12-09).

## Criteria

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| S6.4 | Manual LAN join of SkyCraft through an invite | S4, S6.3 | needs-emma | |
| S6.5 | Manual WAN matrix with the game's own link; revisit D4 | S6.4 | needs-emma | |
| S8.2 | Two-PC live acceptance (guide 05) | S8.1, S6.4 | needs-emma | Blocked on PC 1, 2026-11-28 (read-only check): its Skyrim folder on `G:\SteamLibrary` holds only nosblox's 2026-10-07 files, `SkyrimSE.exe` and the Steam manifest are gone, `games` finds no Skyrim, and `status` still says SkyCraft `deployed` with a drift error (contradicts AGENTS.md; MODLOG.md 2026-11-28). Emma reinstalls through Steam (gate 1); the version must be 1.7.104.0. Kit: docs/playtest-kit.md (Decide first 0) |
| S8.3 | README/report with tested versions | S8.2 | partial: draft written | `docs/report-m3.md` (2026-11-28): exact versions, status by area, every untested item; S8.2 results and the README update wait for Emma's playtest |
| P3 | Windows check of title and crash screen | P1 | needs-emma | |

### Milestone 4: native port execution (`docs/design/ports-m4.md`, approved 2026-10-17)

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| P4.8 | Acceptance: fixtures, then Emma's one-PC and two-PC playtests | P4.7 | needs-emma | |

### Slice 2: join a friend in BO2Rust (Emma, 2026-10-25; `docs/design/ports-m4.md` "Slice 2")

Lanes B, A1 and A2 implemented 2026-10-25 (fixture scope); other lanes remain planned. Lanes and waves are in the spec ("Lanes"). Rows that touch BO2Rust's contract wait for `<PIN>`: BO2Rust `main` with `launcher-join` and `launcher-prepare` P1 and P2 merged and gated.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| JF7 | One-PC live journey: two debug desktops, two data folders and identities, LAN relay (JA18; gate 3) | JF0–JF6 | needs-emma | Coordinator, 2026-10-25, live on this PC: steps 1-11 pass (friend joins with no typing, roster 2, START, both in one match, late join into CHOOSE CLASS, revoke on host Stop). Times: Join to window 69 s, to lobby 87 s; accept to join details about 90 s. Failed then fixed: `READINESS_UNSUPPORTED` on Host (lobby held kinds); stale "Playing" presence (step 12). Not tested: one kill each, `HOST_NOT_RUNNING`. Presence fix rechecked live (JF5). Left for a player (Emma, JF8 or a one-PC rerun): one kill each. MODLOG.md 2026-10-25 JF7. Follow-ups fixed 2026-10-25: Stop closes a host window left on its main menu (real check: 0.8 s, exit 0, was 15 s and exit 1), "Joining:" label until admitted, stale "Not yet" text (MODLOG "JF7 follow-ups"); join details within one 5 s look of an accept instead of the 90 s check (fixture-tested; live at 710337c: accept to join details 6.1 s, and under 12 s in a first cycle, was about 90 s). |
| JF8 | Two-PC playtest, guide 05 (JA19) | JF7 | needs-emma | Readiness 2026-10-25: libclang found in `%ProgramFiles%\LLVM\bin` too, and `LIBCLANG_MISSING` says where to get it (MODLOG "Second-PC readiness"). |

Open for Emma (each changes what is built): Q2 lock on runtime output hashes (default: no, shown only).

### Mac play: Windows and Mac play BO2Rust together (Emma, 2026-10-26; `docs/design/macos.md`)

Emma chose "port nosblox to the Mac first, then do the first game through nosblox on both machines". Mac: Emma's MacBook (Apple M5, macOS 26.6), reached over SSH as `nosblox-mac`.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| MP4 | Desktop app on the Mac | MP2, MP3 | needs-emma | 2026-11-28 (coordinator, over SSH): the playtest app was stale (built from 68cee59, before the TV6 and HX16 changes to the CLI and front end) and the CLI binary was missing; both rebuilt offline from e907c0e at 10:43, then from 993bb4a (merge 62b9955: RV2 and HX16 desktop) at 13:01, then from 0c4c753 (RV3 932019a) at 13:39: front end `index-KMnkVnRM.js` built on the PC with matching hashes, app SHA-256 d157123d…, CLI bc5aa697… (playtest kit, "Mac app build"). The 10:43 build: e907c0e (`cargo build --locked --offline`; app with `--features tauri/custom-protocol`). The front end `dist` was built on the PC at e907c0e (vitest 1385 passed, typecheck, lint) and copied; SHA-256 of `index.html`, the JS and the CSS match on both machines, and the new JS asset name is in the app binary. Mac: Tauri 148 passed, 1 ignored, clippy and fmt clean; `port-status bo2rust` with the new CLI: 5211c776 built and approved, prepared folder digest 1167dc4b…, Black Ops II found. Not run: the window (an SSH session has no window server) and the keychain prompt; both stay Emma's (docs/playtest-kit.md A4-A7). The Mac cannot build `dist` itself: it has Node but no `node_modules`, and `npm ci` would be a download (gate 1). Earlier: 2026-11-19 (b5fedab): the app builds offline and its 127 backend tests pass; started in the Mac's desktop session it loaded its page, then macOS asked for access to the "nosblox identity key" (once per unsigned rebuild, ADR 0011). Only a person at the Mac can answer that prompt; nothing in the window was tested. Earlier: Builds on the Mac with `--offline` (Tauri crates already cached; frontend `dist` built on the PC). Mac: Tauri 95 passed, 1 ignored, clippy and fmt clean; SkyCraft bridge tests are Windows-only. MODLOG.md 2026-10-26 MP4. Not run: the real window on the Mac (Build, Approve, Import, Host, Join), which needs Emma's desktop session |
| MP7 | Mac one-machine check through the Mac app | MP4, MP6 | needs-emma | 2026-11-28 (coordinator, over SSH): the Black Ops II folder is back in `~/Games/SteamLibrary` (copied by a Codex session at Emma's request) and `port-status --steam-root ~/Games/SteamLibrary` finds it with nothing missing; the checkout `~/dev/nosblox` was recreated from a git bundle; the app was rebuilt from 0c4c753 at 13:39 (MP4; keychain prompt once per rebuild). Earlier: 2026-11-19 (b5fedab): Play needs the Black Ops 2 folder, which is missing on the Mac (`~/Games/SteamLibrary`); restoring it is Emma's, game files are never copied between machines by an agent. `port-status` still shows the 5211c776 runtime built and approved and the prepared folder complete. Earlier: Play through the nosblox CLI on the Mac: server and 2 windows connected in 3 s, both wrote sound to the device, Stop ended all (windows 143, server 1: connection reset by the SIGTERM-ended windows). The host window through the Mac app is MP8's first step |
| MP8 | First Windows + Mac game through nosblox | MP7 | needs-emma | 2026-11-28, Step 2 (Emma: "yes" to the Step 2 defaults): both machines now use only Emma's own relay `wss://[redacted]` (Netstr, NIP-42 sign-in required, allowlist of the two real identities; private-only), the LAN dev relay was removed from the Mac at her request; nosblox's own loader reads both `relay-privacy.json` files, the relay's Let's Encrypt IP certificate passes the webpki check and the relay answers a REQ with AUTH and `auth-required`. PC 1 fast-forwarded to b20e538 and its CLI and app rebuilt (MODLOG 2026-11-28 "Step 2"); the Mac app stays at its 6c1a391 build. Not yet: the two real identities follow each other, an invite through the relay, PC 1's 5211c776 build and approval (Emma, unelevated). Earlier, 2026-11-28: the checkout and the game folder are present again, the Mac's saved relay now points at its current address `ws://10.0.0.118:7777`; the Mac firewall is still on. Earlier: Not ready, 2026-11-14 (coordinator, over SSH): the Mac's nosblox checkout (`~/dev/nosblox`) and its Black Ops 2 library folder (`~/Games/SteamLibrary`) are missing, cause unknown; the Mac's nosblox data (5211c776 runtime, 2.1 GB assets, approvals, identity) is intact; its LAN address is now 10.0.0.118 (the plan says 10.0.0.32). Restore and recheck MP7 before MP8. No commit is lost (`mac/main` and `mac/fix-review` are in `main`). |

### Mod verification and zap tips (Emma, 2026-11-14; `docs/design/verification-and-tips.md`)

Emma's request, 2026-11-14: "focus on improving and implementing the Nosblox mods
validation/verification and zaps tipping features." On 2026-11-15 she approved the
`lightning-invoice` and `qrcode` download, considered the NDK, and chose the Rust
libraries ("Yes, use Rust"; spec 3.14, ADR 0012). Acceptance checks (VA, ZA) are in the
spec's section 6; `ZT9` is not used. Six read-only agents mapped the code and four
critics reviewed the first draft (55 findings, each checked by a second agent). An
editor applied the verification findings and part of the zap findings before its run
was cut off. A later audit of the verification half found 54 more gaps (13 that block
building); on Emma's instruction of 2026-11-15 ("implement changes quickly, correctly
and get things done") they were handed to the implementers instead of another spec
round. Findings and gaps: `%LOCALAPPDATA%\codex-bg\reviews\vt\`.

Built on 2026-11-15 in six parallel Claude lanes, then one independent review (23
findings: 0 critical, 3 high, 6 medium, 14 low; all fixed in one fix round) and one
full run by the coordinator. The recheck was not a second independent review: the
coordinator read the fix round's source changes in core, the CLI, `nosblox-social` and
the desktop bridge, took the changed test expectations from the agents' reports, made
four small follow-ups in the window itself, and ran every suite once on the result.
The review budget is spent: what is still open is in the rows below and in the spec's
"Not tested" list, not looped.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| TV9 | Antivirus scan at install | — | needs-emma | a real test trips Defender on her PC |
| ZT10 | Live: one small real tip to a friend by QR; the receipt appears | review of the zap work | needs-emma | approval gate 5: only Emma contacts a real provider or pays |
| ZT14 | Lab run: a real regtest tip, invoice to receipt | ZT13 | partial | done without the window: `up.ps1` then `check.ps1 -Sats 21` on Emma's PC, 2026-11-16: real invoice passed the 3.6 checks, "PAID, 21000 msat, fee 0 msat", receipt passed the 3.7 checks, exit 0 (ZL5). Not done: the same tip through the lab build's window over real IPC (needs a person at the window: `run-app.ps1`, tip `tips@pay.nosblox-lab.test`, `pay.ps1`). Later, own row if wanted: a third-party provider in the lab Mac, 2026-11-28: `lab.sh up` from nothing (containers, 101 blocks, funding, channel, provider on 8443) then `lab.sh check --sats 21`: "pay request ok", "invoice ok", "PAID, 21000 msat, fee 0 msat", "receipt ok", "PASSED", exit 0. Not tested on the Mac: the window (refused there) |

Not built in this work: NWC, a wallet vault, any wallet secret, any payment made by
nosblox, and nothing from the NDK. No real package can be tipped yet: `tipRecipients`
is empty in both manifests, and a real key is added only from the creator's official
source with Emma's approval.

### Later: Ready Player One direction (Emma, 2026-10-25)

Saved for later; not started. Each overturns a current rule, so each needs Emma's go-ahead and a spec first.

| ID | Idea | Status | Notes |
|---|---|---|---|
| V1 | Hub world with avatar: a small playable space where your identity is an avatar, friends appear, and doors launch games | todo (needs-emma) | Overturns "avatars out of scope" (AGENTS.md) and "launcher never steps simulation" (architecture §3); needs new engine dependencies (download approval, gate 1); much larger |
| V2 | Your identity in games: your nosblox name shows inside each game | BO2Rust: built, fixture-tested (2026-11-30); SkyCraft: todo | BO2Rust (ports-m4.md SD12 amended 2026-11-30, Q1 answered): the desktop passes the profile name as `launch --player-name=`, the CLI cleans it (printable ASCII, 24 characters) into this PC's `t6-userinfo/v1`; no profile name keeps `Host`/`Guest`. Friends page asks a player with no profile name for one. Not live-tested: three machines in one lobby, and none of the three identities has a profile name yet (Emma sets it on each). SkyCraft uses the Minecraft account |

## Decisions

- D4 (Emma, 2026-10-09): no nosblox tunnel helper now; revisit only after S6.5.
- D5 (Emma, 2026-10-09): plaintext `ws://` only for RFC1918/link-local IP-literal
  relays after a per-relay warning; `wss://` everywhere else.
- D8 (coordinator plan, 2026-10-25, for Emma's Slice 2 milestone): `port-lobby` join
  kind with the game session's own join code (multiplayer-m3.md D8).

Pending: Slice 2 Q1 and Q2 (above).

## Hub and UX redesign (docs/design/hub-redesign.md)

Emma, 2026-11-16: full redesign of the app as a plug-and-play hub; Opus 5.5 subagents
only. She delegated the decisions ("you pick and work"); the coordinator took the
section 0 defaults the same day.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| HX6 | In-app repair prompt at start-up (no terminal) | HX5 | partial (transactions fixture-tested; session recovery open) | `RepairBanner.tsx` in the shell (after the lab and signer banners) lists packages whose CLI status is unfinished (`interrupted`) with one Repair: a confirmation (finish, or roll back, off by default) then the existing `repair` call with `confirmed: true`; the result is said only from the final state (installed or restored). No `src-tauri` change: `status` and `repair` were already bridged. Not done: an unconfirmed game session (`session_error`) still needs `nosblox recover-sessions <id> --confirm-closed` in a terminal, because `recover-sessions` is not bridged; the banner says so and shows the command. Tests: `tests/repair-banner.test.ts` (6). Checks: typecheck, lint, 1314 tests in 42 files, build. Not tested in the Tauri window. |
| HX12 | First picks pinned and listed: OpenTTD, OpenRCT2, OpenMW | HX9-HX11 | needs-emma | each pin is a gate-1 download approval. Candidates prepared 2026-11-28 in `docs/design/hx12-pin-candidates.md` (exact files, URLs, sizes, GitHub digests): OpenTTD 15.3 and OpenRCT2 v0.5.7 have `.zip` files for Windows x64 and macOS; OpenMW 0.51.0 publishes only an `.exe` installer and a `.dmg`, which pinned releases cannot read. One unapproved fetch happened while sizing OpenTTD's macOS zip (discarded; recorded there) |
| LX4 | Join a friend while your own BO2Rust lobby runs (ports-m4.md SD13) | JF7 | built (fixture-tested); live two-PC run pending | Emma, 2026-11-29: both players press Play, then one joins the other; "Fix the actual root cause". Root cause: Play is the lobby host and BO2Rust runs one session per PC, so every Join after Play was refused (`SESSION_RUNNING`), and a Join while the lobby was still opening (3 min on the Mac at 00:02–00:05) was rejected as `PORT_BUSY` and dropped by Invites. Evidence: no joiner session folder on either PC; the Mac's own lobby 71120 ran 00:02:14–00:20 while PC 1's join details arrived at 00:05:21. Fix: the join dialog says BO2Rust closes first, then the window stops a Play still opening and waits, and `port_join` with `replace` stops the running session as Stop does and joins; Invites shows a refusal that never reached the page; `desktop/port-actions.log`. Tests: Tauri `sd13_*` (2), vitest invite-ui (4 new), port-setup (1 new). |
| LX5 | Invite to join on one PC: join details and Join where the player is | LX4 | built; live one-PC runs passed on a local relay and on Emma's relay (MODLOG 2026-11-29 "LX5"); the Mac pending | Emma, 2026-11-29: "clicked Join … nothing happened"; "confirm the invite join feature works on two real separate nosblox instances and two bo2 instances" on this PC. Root causes: join details reached the friend only at the 90 s check after Accept and Join was only in Play together; after Join the page read "In your lobby" while the own lobby closed; fresh invites also waited for the 90 s check. Fixed in 86cd13c and 3fd12e6 (backend 5 s details watch with `invites://changed`, friends' lobbies with Join on the BO2Rust page, "Joining your friend…", 15 s invite check, `details-*` lines in port-actions.log). Live, two instances and two BO2 windows on PC 1: invite 13 s, Join shown 6 s after Accept, joined 63 s after Join, roster 2, both in one TDM match. On Emma's relay (PC 1's real identity hosting, test B joining): invite 13 s, Join 11 s after Accept, joined 85 s after Join, one match. Not tested: the Mac. |
| LX11 | Session lifecycle: acceptance list A1-A13, platform identity table, lifecycle table (docs/design/session-lifecycle.md) | LX10 | in-progress (A1–A13, SL1, SL2 and SL4 previously approved; SL3 and the requested verification work authorized 2026-12-04) | Emma, 2026-11-30: stop and review; then "Yes, approve" for the 13-row acceptance list and nosblox staying open while a game runs. Review: `docs/review-multiplayer-2026-11-30.md` (a7d9acc). The acceptance list in the spec's section 2 is the only current copy: 6 pass, 3 fail (A6 rejoin, A7 host sees who joined, A8 closing nosblox), 2 partial (A4, A10), A12 an accepted limit, A13 (Windows) out of scope until Emma says. Found live 2026-11-30: restarting the app drops a running game from a friend's lobby and blocks its joins on macOS (seen once; MODLOG). Open from earlier rows and now tracked here: host-side "Joined" (LX9) becomes A7; 71ee38a and the Mac test fixes are not deployed; `start-macos.sh` not run end to end. |
| LX12 | Session lifecycle steps 1 and 2: check command, two-player and host-death tests, crash hook, SL1 nosblox stays open, one start script | LX11 | in-progress (step 1 done; step 2 built and `scripts/check.sh` green on f9888a2; A8's catchable paths passed live on both Macs; the Dock's own Quit is caught since 7fffd2a/e49be84, a real Dock click passed on the 8 GB Mac at 08:12Z (MODLOG 2026-12-01); still open in step 2: a live start-up look with a game running); step 5 remains open for live acceptance | Emma, 2026-11-30: "Yes, build 1 and 2". Commits 6a0cc3c, edb9cfc, 1ad3060, 3ff6ede, c6471c8, fb85a01, 4dd60f1, 1a5e1b2. Evidence and the not-tested list: MODLOG 2026-11-30 "Session lifecycle steps 1 and 2 built". The relay's firewall now also admits the 24 GB Mac's VPN address (Emma's instruction; MODLOG). Findings and follow-ups: (1) L11: the Phase 3 fixture passed on both hosts. Status reports a lost session host, new invites and switching are refused, and Stop clears the remaining game and its secrets; (2) fixed in f9888a2: `port_active a_repin…` failed while macOS assessed the just-launched app bundle; the Phase 2 platform gates passed, and the current pin still needs live replacement in the stable active path; (3) after Back to my lobby the game window still drew the lobby it left, although the game's records and status say it is home (seen three times, both Macs; may be a covered window not redrawing; touches A3); (4) `PORT_BUSY` covers builds, so closing during a build hides the window. The direct session-read fixture confirms game state without a CLI; (5) `tauri.conf.json` identifier `dev.nosblox.mock` differs from the signed `dev.nosblox.desktop`; (6) the start script does not stop a pinned-release game or a Play still starting. |
| LX13 | Session lifecycle step 3 (SL2 rejoin, SL4 one owner per fact), the Dock Quit catch, PC 1 back in, three-way match | LX12 | in-progress (step 3 built and `scripts/check.sh` green; A6 and A4 guest side passed live once; three-way match passed live; Step 4 built and source pinned. SL3 passed the Phase 3 fixture gates on both hosts. Native-hash approval and consolidated live pass pending) | Emma, 2026-11-30: "Yes, build step 3"; "include Windows again as PC1 and do the three-way multiplayer … game mode free for all". Commits c4a91bf, 7e6b0da, a6692f6, 3b06128, 7fffd2a, e49be84, c49cda0, 27a0025. Evidence, the not-tested list and what was left on the machines: MODLOG 2026-12-01. Free-for-All passed live with all three machines on `ae427ba1` (MODLOG 2026-12-01). Record two-player Free-for-All on the consolidation candidate. Repeat the original three-player A13 criterion separately. Findings logged: Friends' lobbies offered Join for a dead lobby for about 25 s until the revoke arrived (within SL2 rule 7); the older Windows `source_tags_cli va45` failure cleared in the phase checks; the operators' tools often see a covered game window as stale. |
| LX14 | In-game invites, launcher side (ports-m4.md SD15; BO2Rust `docs/designs/ingame-invites.md`) | LX13 | built (Phase 3 fixtures passed on both hosts); live pending; the window side is BO2Rust branch `nosblox/invites`; Phase 2 routes reads and exchanges through core without a CLI subprocess; review ACCEPT WITH FIXES (docs/review-sd15-ingame-invites.md): both must-fixes and should-fixes 3-6, 8-10 fixed, 7 left with its reason (SD15 note 12) | Emma, 2026-12-01: invites in the game screen with Join, while the game runs. Core: `ports::ingame` (`invites.json` and `answer-<seq>.json`, `answersSince`), `control/` made at lobby-host start, CLI `port-ingame`; tests `port_ingame` (4), `port_cli` (1 new), `diag_privacy` (extended), unit tests. Desktop: `ingame.rs` bridge, started by every look that sees a running lobby host, ended with the session; `join` refuses an in-game Join of an ended or other session (`GAME_ENDED`). Tests in ports_tests, all with a fake CLI and a local relay: `sd15_*` (8): pending → Accept → details → switch; busy → `BUSY` → offered again, dismiss, unknown answer; Test session and no `control/` end the bridge; a new session gets the offers; a bridge ended at start-up starts again and a window move rewrites the offers; an in-game Join never opens a lobby or moves another session; the app's Join of the same invite is waited for; a bridge that gives up leaves `[]`. Also signal_tests `sd15_*` (2) and ingame_tests (4). Implementation choices: ports-m4.md "SD15 implementation notes". |

[50-idea implementation audit (2026-12-09)](feature-audit-2026-12-09.md): current source evidence and gaps, including the Play/Friends/Invites keyboard shortcuts.

---

50 NosBlox Feature Ideas

Playing Together

Lobby presets. Save your usual map, mode, and rules.

Rematch button. Reuse the last match settings.

Invite the last group. Reassemble the same group in one click.

Lobby activity. See who joined, left, or returned.

Match history. Keep results the game reports locally.

Friends and Invites

Favorite friends. Pin frequent teammates.

Presence freshness. Show when a friend’s status last updated.

Invite snooze. Mute invites until the match ends.

Invite inbox. Keep pending, accepted, and expired invites visible.

Quiet hours. Schedule when invite notifications stay silent.

Launching and Troubleshooting

Startup timeline. Show which launch step is taking time.

Crash summary. Explain the last failure in plain language.

Previous build. Switch back to an approved local build.

Safe launch. Start with default launcher settings once.

Support export. Preview and redact logs before sharing.

Game Library

Resume setup. Continue an interrupted game setup.

Favorites shelf. Pin games and mods to Home.

Library filters. Find entries by platform or setup status.

Installation locations. Show where each game and mod lives.

Move an installation. Relink a moved library and verify it.

Mods and Updates

Update preview. Show files and settings an update will change.

Mod profiles. Save different mod sets for one game.

Conflict preview. Identify packages that touch the same files.

Archive picker. Identify which required component a file satisfies.

Uninstall preview. List files to restore, remove, or keep.

Approvals and Safety

Approval history. Show when each exact build was approved.

Capability details. Show which files triggered each finding.

Source links. Open official release and license pages.

Blocklist lookup. Explain why a specific build was blocked.

Integrity check. Verify installed files from the game page.

Tools for Creators

Manifest editor. Build package manifests with field-by-field help.

Catalog preview. See how a package will appear.

Compatibility table. List the game versions a package supports.

Release checklist. Catch missing hashes, licenses, and download details.

Tip recipient preview. Show who receives tips before release.

Playtesting

Playtest templates. Reuse a cross-platform test checklist.

Machine comparison. Compare build, app, and game versions.

Join timing report. Compare invite-to-lobby times across runs.

Evidence attachments. Link screenshots and logs to test results.

Result export. Generate a short Markdown playtest report.

Accessibility

Keyboard shortcuts. Reach Play, Friends, and Invites quickly.

Text scaling. Enlarge labels without clipping controls.

Screen reader announcements. Read out invite and session changes.

Reduced motion. Respect the system animation setting.

Controller-friendly navigation. Browse the launcher from the couch.

Settings and Maintenance

Relay health. Show connection status and recent failures.

Settings backup. Export preferences for another machine.

Storage breakdown. Show space used by builds, archives, and logs.

Cache cleanup. Remove unused downloads from a preview.

Portable presets. Export lobby and mod setups for friends.
