# nosblox backlog

Source of truth for what is done and what is next. Criteria and their acceptance
checks are defined in `docs/design/multiplayer-m3.md` (S1–S8, P1–P3). Update this
file in the same commit as the evidence. Status values: `done`, `in-progress`,
`todo`, `needs-emma` (a decision or manual Windows/game check only Emma can give).

The next unfinished criterion is the first `todo` row whose dependencies are
`done`. Fixture success never closes a manual row.

## Active work

| Lane | Worktree / branch | Codex session | Started | State |
|---|---|---|---|---|
| S7.2 independent review (high risk: AUTH tells a relay who the player is) | main | — (Claude only) | 2026-10-25 | done: S8.1 wave 2, two reviewers; no identity leak found; fixes below |
| S8.1 wave 2 | main | — (Claude only) | 2026-10-25 | done: three reviews, fixes merged; open findings listed under "S8.1 open findings". The Codex reviewer half was not run (Claude-only instruction) |

Windows verification (2026-10-17, this PC, Rust 1.99.0): main 00741ed passed 834 desktop tests, typecheck, lint, build and 86 Tauri tests; it failed Tauri clippy (2 needless borrows) and the flood test (2 s timeout too short for Windows debug throughput). Merge of `fix/win-checks` (47957b7, 22df3c8; Codex 01a1488c) fixed both and gave throughput-bound tests a 30 s limit with a "finish within 15 s" guard. Coordinator re-run: 657 root tests, 86 Tauri tests, clippy and fmt for both, the flood and shared-budget tests 5 of 5 each.

S7.2 owns crates/nosblox-social only. S8.1 note: a small inbox whose last page only overlaps reports stoppedBy StalledPage on that relay's scan (S2 design); check whether the desktop should show it.

origin/main's 23 commits of 2026-10-08 are integrated (fbeb163). The 2026-10-09 work was done on macOS and pushed; the Windows checkout was fast-forwarded to it on 2026-10-17.

On macOS the Tauri crate's 7 `bridge::` tests fail on `main` too (they drive the Windows
CLI); its clippy fails on macOS on `main` too (`admit.rs` MAX_PATH_UNITS unused outside
Windows).

Codex's workspace sandbox blocks network sockets, so the coordinator runs relay and
socket tests outside it. nosblox-core and nosblox-cli suites need Windows: on macOS
they fail identically on `main` and on every branch (platform, not regressions).

## Criteria

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| M1 | Milestone 1 SkyCraft install/launch/uninstall | — | done | `docs/report-m1.md` (live 2026-10-07) |
| M2 | Nostr identity and friends (phase 1) | — | done | `docs/design/social-m2.md`, merge c3a1f3a |
| M2.2 | NIP-46 remote signer (Emma, 2026-10-08, `docs/design/social-m2-signer.md`) integrated with M3 | M2 | done | origin/main 7c739fe merged via d05ec3e/fbeb163 (conflicts resolved by Codex 01a12131 under coordinator rules; locked nostr-connect 0.45.2 fetched with lock checksums); 286 social, 17 connect, 664 desktop tests, typecheck, lint, build, clippy, fmt; remote identities refuse signaling with IDENTITY_REMOTE; signer relays exempt from private-only (spec S7.1a) |
| P1 | Desktop polish: crash screens, toast tones, library art, real title | — | done | merge e81f09a; reviews 01a1204b (3 medium) and 01a12055 (2 medium), all fixed; last 2 fixes coordinator-verified (473 tests, 1024px check) |
| S1 | Signaling envelope and inbox policy | M2 | done | merge aeb6b93; reviews 01a12060 (FAIL, fixed) and 01a12074 (PASS); 122 social tests pass |
| S2 | Signaling service: send, fetch inbox, persist (replay by expiry, byte/event bounds, paging, honest accounting) | S1 | done (not a review pass) | merge 35ac3ca; reviews 01a12091 FAIL (fixed), 01a120b6 FAIL → cap reached, re-framed S2.2b c42f502 (Codex 01a120c1) and coordinator-verified (204 tests); residual risks R1/R2 accepted in spec, H1 tracked; S8.1 re-checks |
| S3a | Invite/session state machine with compatibility lock (pure logic) | S1 | done | merge 8058b71; 172 social tests pass (50 new) |
| S3b | Persist the flow and connect it to the signaling service | S2, S3a | done (not a clean review pass) | merge 8ead497; reviews 01a120e2 FAIL (raw send bypass, unvalidated book, lost early revoke → fixed 619e6fb, Codex 01a120eb) and 01a12100 (those resolved; 2 new findings fixed by coordinator 7817f08; cap reached); spec S3.5, R3 accepted; 267 social tests, clippy, fmt on main; S8.1 re-checks |
| S4 | Desktop integration of invites and sessions (S4a commands + API, S4b UI) | S3b, S7.1b, P1 | done (not a clean review pass) | S4a merge 494c4bb (reviews 01a12171, 01a12183; fixes 8233952, 3bcee15); S4b merge 698533c (review 01a1219e: prototype-name crash and bidi spoofing in game links fixed 06fde8c, mutation-checked); main: 796 desktop tests, typecheck, lint, build; visual check of panel and join dialog at 1280 px; S8.1 re-checks; P4 tracks the narrow-width sidebar |
| S5 | Private presence over ephemeral gift wraps (kind 21059, S5.0); picked friends only (S5.1, 09b26b0) | S2, S7.1b | done (not a clean review pass) | crate merge 1a071be (reviews 01a12191, 01a121ad; cap); desktop merge 7d87af5 (reviews 01a121db FAIL → 4e0c357, 01a12209 FAIL → 5df7842; cap; socket tests run by the coordinator); main: 386 social, 834 desktop, 63 Tauri tests; S8.1 re-checks |
| S6.1–S6.3 | Connectivity candidates and reachability (fixtures) | — | done | merge 829ff67; 17 tests stable over 5 runs |
| S6.4 | Manual LAN join of SkyCraft through an invite | S4, S6.3 | needs-emma | |
| S6.5 | Manual WAN matrix with the game's own link; revisit D4 | S6.4 | needs-emma | |
| S7.1a + S7.3 | Private relay entries (never published), private-only mode, LAN `ws://` per D5, crate + desktop UI | M2 | done (not a review pass) | merge 6d7e77a; reviews 01a120af FAIL (fixed 43b90a5) and 01a120c9 FAIL → cap reached; mention guard de2ae41 (Codex 01a120d6 + coordinator shared-host rule, spec updated); coordinator-verified on main: 235 social, 594 desktop, 5 Tauri social tests, clippy, fmt, typecheck, lint; S8.1 re-checks |
| S7.1b | Signaling in private-only mode uses only private relays; private write relays added to sends (spec ac4d436); connection policy transport for both clients (ADR 0009) | S3b, S7.1a | done (not a clean review pass) | merge 1a343d4; reviews 01a1212a FAIL (SDK removal race → transport guard 720b3f9) and 01a1214d FAIL (established sockets, cancellation → a85acf8, Codex 01a12155/01a12160); cap reached; coordinator-verified: 319 social tests, clippy, fmt, mutation checks on race and socket tests; S8.1 re-checks |
| S7.2 | NIP-42 AUTH for user-added relays only (spec 0dbe6d1) | S2 | done (reviewed in S8.1 wave 2) | redone from spec on 2026-10-17 by a Claude session (the Mac attempt was lost); commits ea2503f, d096955, merged via integrate/s81-wave1; both clients answer AUTH only for the player's own relays, local keys only; tests/auth.rs; open questions in `%LOCALAPPDATA%\codex-bg\reviews\s72-impl.md` (shared-URL overlap, presence subscription sign-in, all-relay sign-in error code) |
| S8.1 | Independent review of S1–S7 (2 waves max) | S1–S7 | done (cap reached; open findings recorded) | wave 1 (Claude, 3 sessions, 2026-10-17): 1 high, 10 medium, 9 low, reports `s81-signal.md`, `s81-presence.md`, `s81-desktop.md`; all fixed in 4 Claude lanes (c8f1716 F1–F5, f30b9df P1–P6, ecbff72 desktop 1/2/3/6/7/8/9, c41f06c desktop 4/5) plus integration glue c619044; coordinator-verified on Windows: 701 root, 91 Tauri, 851 desktop tests, clippy, fmt, typecheck, lint, build; open design questions: F3 far-ahead clock recovery, P1 settle window, P5 short-form false positives, one presence sender holding the hub lock; wave 2 (Claude, 3 sessions, 2026-10-25, reviewed HEAD 049bb68): S7.2 review `s81-w2-auth.md` and adversarial pass `s81-w2-auth-adversarial.md` (both PASS WITH FIXES, no identity leak), re-check `s81-w2-recheck.md` (PASS WITH FIXES; wave 1 fixed except the desktop half of P2); fixed: refused sign-in has its own code `RELAY_AUTH_REFUSED` and text (A2/B1), a relay added in a save is signed in during that save (A3/B3), every-relay sign-in failure reports `RELAY_AUTH_REQUIRED` (A4/B6), presence settle starts only on the recipient's relay (N1) and after a list (N2), own presence is sent when friends' presence cannot be received (P2 desktop); tests with negative controls; open: "S8.1 open findings" |
| H1 | Bounded WebSocket transport (frame/message/write limits) for social and signaling clients (residual risk R1) | S2 | done | merge cf87d4c; ADR 0009 accepted; Codex 01a121c0 + coordinator (signaling 1 MiB, R4 recorded, socket tests repaired); review 01a121d9 (unbounded write buffer → cap 8f0caed; scenario not reproducible, documented); 386 social tests, 34 transport-limit tests (limits removed → 7 fail); S8.1 re-checks |
| S8.2 | Two-PC live acceptance (guide 05) | S8.1, S6.4 | needs-emma | |
| S8.3 | README/report with tested versions | S8.2 | todo | |
| P2 | Refresh desktop screenshots | S4 | done | 2026-10-25: 32/32 mock-data web captures (26 refreshed, 6 new BO2Rust page states at 1280 x 1300); stale `review-port` list fixed; `apps/desktop/docs/report.md` "Screenshot refresh". Native-window screenshots not captured by the script. |
| P3 | Windows check of title and crash screen | P1 | needs-emma | |
| P4 | Sidebar (friends, invites) reachable at the window minimum width | S4b | done | styles.css hid `.rail` below 1100 px since 5c94c7d while tauri.conf.json minWidth is 1024; now a 240 px rail at 900–1099 px and hidden only below 900 px; tests/layout-css.test.mjs ties the rule to minWidth; visual check at 1024 px (no horizontal scroll) |

### S8.1 open findings (after wave 2; not fixed)

Reports in `%LOCALAPPDATA%\codex-bg\reviews\s81-w2-*.md`. None leaks the identity today.

| ID | Finding | Why open |
|---|---|---|
| A1/B2 | The desktop never names the player's public relays to signaling, so signaling signs in only to private relays; wiring them would also sign in to a friend's inbox relay that is the same URL | needs a per-URL "may sign in" rule first (spec change) |
| A5 | A cancelled sign-in can block later sign-ins on that connection | needs a drop guard; Plausible, not reproduced |
| A6/B4 | Presence never signs in; a relay that requires it drops presence without a per-relay report | spec gap: one sign-in and resubscribe |
| B5 | A relay that becomes the player's keeps its old, not-signed-in connection until it reconnects | fails closed |
| B7 | No test for the 4-answers-per-connection cap or an independent write-time role check | test gap |
| F3 | A far-ahead clock floor has no recovery action | design question |
| P5 | Short-form match can be a false positive (host position only) | narrow |
| Hub lock | A presence batch holds the hub lock and delays invite sync and port commands | Plausible; no live timing |

### Milestone 4: native port execution (`docs/design/ports-m4.md`, approved 2026-10-17)

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| P4.0 | Spec, BO2Rust pin and provenance; AGENTS.md and ADR 0001 amended | — | done | spec 4f3eebe (E1–E7 defaults); rules 3ef1963; pin 26e88487 and `execution: local-dev` de43f18 (Claude session p40-pin; coordinator re-run: 251 core/CLI tests, clippy, fmt); findings in the spec's "Slice 1" section |
| P4.1 | Black Ops 2 as a read-only content source | P4.0 | done | slice 1 (fixtures): BO2 Steam 202970/202990/212910 as read-only content source, auto-detect wired (38b7df6, d1657e0). Slice 2 live, 2026-10-25: the page found the Steam BO2 folder by itself (JF7), and every launch verifies the prepared folder against it read-only (`prepare-verify`, JF1). Closed 2026-10-25 (coordinator). |
| P4.2 | Port manifest execution fields (closed vocabulary) | P4.0 | done | slice 1 minimum (5729388); replaced by JF0: manifest 0.2.0 with the eight roles, closed placeholders and generated-file schemas, each rechecked against BO2Rust `d60deaa7` with negative controls. Closed 2026-10-25 (coordinator). |
| P4.3 | Runtime build and native-hash approval | P4.2 | done | slice 1 (fixtures, 38b7df6): export of the pin, MSVC build, recorded and approved hashes, drift blocks launch. Live 2026-10-25 (JF1): the pinned `d60deaa7` build exit 0 in 92 s, three outputs approved, then Build and Approve from the desktop (JF6). Closed 2026-10-25 (coordinator). |
| P4.4 | Assets and saves | P4.3 | done | Assets done by JF1: `t6-prepare` answers the open question (it writes the profile and transform), the seeded prepared folder is imported into `assets/` and verified before every launch (live), per-session files go to `sessions/<id>/`. Removal (2026-10-25): `nosblox remove bo2rust` deletes `runtime/` and `assets/` after confirmation; saves stay unless `--remove-saves`; session logs and approvals stay; refused while a session runs; every folder is moved aside first, so a file in use stops it before anything is deleted; a linked folder is refused. `crates/nosblox-core/tests/port_remove.rs` (7 tests, 4 negative controls). Not run on the real data folder (the plan was). |
| P4.5 | Supervised multi-role sessions | P4.2 | done | slice 1 (fixtures, 5729388). The 2026-10-20 real failure (clients refused ADS, server barrier timeout) was fixed in BO2Rust launcher-prepare and launcher-join. Live 2026-10-25: Play ran 1 server and 2 connected windows and Stop ended all with exit 0 (JF1P); lobby host and joiner sessions (JF7); Stop now also closes a main-menu window (0.8 s, exit 0). Closed 2026-10-25 (coordinator). |
| P4.6 | CLI and desktop | P4.3–P4.5 | done | Desktop done and live (JF5, JF6, JF7): Import, Build, Approve, Play, Host for friends, Invite, Join and Stop in the real window. CLI: `prepare`, `port-assets`, `launch` (Play, `--host`, `--join-stdin`), `port-invite`, `stop`, `port-status`. 2026-10-25: `plan bo2rust` (read-only: each step's command and folders, done or not, the next step, what `remove` would delete) and `remove bo2rust`; `uninstall bo2rust` points to `remove`. port_cli tests; live `plan bo2rust` on this PC's real data folder: next "launch", removal would delete runtime (3,073 files) and assets (10,370 files) and keep saves and sessions; nothing changed. |
| P4.7 | LAN host and join through M3 invites | P4.6, M3 S6.4 | done | Replaced by slice 2 JF2–JF7 (all done): LAN bind, invite over M3, automatic join details, join with no typing; one-PC live journey over the LAN address and a LAN relay (JF7). Two-PC acceptance is JF8 and P4.8 (needs-emma). Closed 2026-10-25 (coordinator). |
| P4.8 | Acceptance: fixtures, then Emma's one-PC and two-PC playtests | P4.7 | needs-emma | |

### Slice 2: join a friend in BO2Rust (Emma, 2026-10-25; `docs/design/ports-m4.md` "Slice 2")

Lanes B, A1 and A2 implemented 2026-10-25 (fixture scope); other lanes remain planned. Lanes and waves are in the spec ("Lanes"). Rows that touch BO2Rust's contract wait for `<PIN>`: BO2Rust `main` with `launcher-join` and `launcher-prepare` P1 and P2 merged and gated.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| JF0 | Repin BO2Rust to `<PIN>`: manifest 0.2.0, `t6-prepare.exe` output, `prepared-root` mode, the eight roles, new placeholders and schemas, each rechecked against `<PIN>` (JA1); AGENTS.md pin line | BO2Rust merge of launcher-join + launcher-prepare P1 and P2 | done | Repinned to BO2Rust `d60deaa7` (local `main` merge of launcher-prepare P2; launcher-join and P1 before it): `runtime.rev`, provenance row (`checked_on` 2026-10-25), AGENTS.md pin line, catalog test, desktop mock rev. JA1 recheck with `git show`: all seven non-verify roles equal `launch_with` in `t6-prepare/src/recipe.rs`; client-launch members and schema names match; negative controls (one changed argument, the old rev) fail. Lane A1 fixture work as before (MODLOG.md 2026-10-25 lane A1 and JF0 repin). |
| JF1 | Prepared folder: import by copy, verify before every launch, digest, world splice and drift check; Play moves to the prepared folder (lane A1; JA2–JA6, JA17) | JF0 (fixture work may start after BO2Rust launcher-join and P1 merge) | done | Lane A1 fixtures (JA2-JA6; MODLOG.md lane A1). Live JA17 on this PC, 2026-10-25: pinned build exit 0 in 92 s (needs `LIBCLANG_PATH`; see MODLOG), three outputs approved, `T6_PROTOCOL 43`; import of the seeded folder exit 0 in 64.5 s and 67.6 s; Play from the prepared folder ran with verify exit 0 and the drift check (JF1P). MODLOG.md 2026-10-25 JF0 repin. |
| JF1P | Play checkpoint (Emma, 2026-10-25): right after JF0, the coordinator imports the prepared folder and launches Play from the nosblox desktop on Emma's PC, and checks it (logs, markers, screenshots), before lanes C1 and JF7 | JF0, JF1 | done | Coordinator, 2026-10-25, real debug desktop: Play -> 1 server and 2 windows running about 51 s after the click; both clients connected (zone_install weapon source, ADS admitted, names Host and Guest); player 1 screenshot shows textured mp_raid with HUD; Stop -> all exit 0 within 5 s. Player 2 captured black while the PC was locked (unproven, not a confirmed failure). MODLOG.md 2026-10-25 JF0 repin. |
| JF2 | Lobby host session: LAN bind, user-only secret files, protocol probe, invite, `port-invite`, cleanup and code scan (lane A2; JA7, JA10, JA11) | JF1 | done | Lane A2 fixture-tested (fake binaries, loopback TCP, synthetic bytes): JA5 (`port_join`: codes, user-only DACL rules, code scan, removal), JA7 (`port_session`: run order, tokens, user-only files, `port-invite` golden, code absent from plan/state/logs/launch file/`describe()`/report, stop cleanup, `codeScan` clean and found, wrong IP and port 0, bad probe, window close, crash-left secrets), JA10 two loopback sessions, JA11 CLI; 43 negative controls, all failed their test (MODLOG.md 2026-10-25 lane A2). Not done: real BO2Rust contract (needs JF0 `<PIN>`), a real LAN bind and firewall, desktop wiring (lane C1: `host`, `codeScan`), live JA18/JA19. Live 2026-10-25 (JF7, real BO2Rust d60deaa7): lobby bound 10.0.0.197, user-only secret files (one ACE), probe, invite, cleanup (no token left) and `codeScan: clean`. The real lobby server reports held `[death_machine, war_machine]`; nosblox now accepts exactly that for a lobby plan (`session::LOBBY_HELD`). Firewall and a second PC: JF8. Fixtures as before. |
| JF3 | Joiner session: stdin invite, rev/digest/verify/protocol checks, identity-only, outcome parsing (lane A2; JA8–JA11) | JF1 | done | Lane A2 fixture-tested: JA8 refusals (`INVITE_INVALID` cases, `REV_MISMATCH`, `PREPARED_MISMATCH`, verify before probe, `DIFFERENT_BUILD`, identity timeout/exit/malformed), JA9 outcomes (admitted, `BAD_CODE:19`, failure then marker, `CANCELLED`, `OTHER`, hostile `arg` dropped, code file gone, leaked code found), JA10, JA11 `--join-stdin` refusals and goldens (`port_join` 28, `port_session` 41, `port_cli` 9). Not done: real BO2Rust at `<PIN>`; BO2Rust's extra IDs `ADDR_FORMAT`, `GAME_ENDED`, `RULES_REJECTED` read as `OTHER` (open question); desktop `inviteId` (lane C1); live JA18/JA19. Live 2026-10-25 (JF7): stdin invite, verify, protocol probe and identity-only all exit 0; joined the host lobby (admitted) and, later, a running match straight into CHOOSE CLASS. MODLOG.md 2026-10-25 JF7. |
| JF4 | M3 `port-lobby` join kind (multiplayer-m3.md D8) and the dev relay example (lane B; JA12, JA16) | — | done | Lane B fixtures done: JA12 (8 integration tests; 42 stored-corruption cases), JA16 refusal (4 unit tests; executable refusal). Negative control failed with key list removed, passed restored. Locked SDK relay builder; no dependency/lock changes. See MODLOG.md (2026-10-25). Coordinator's live JA16 remains. Live 2026-10-25 (JA16): dev relay on 10.0.0.197:7777 carried follows, presence, invites and join details between two identities on this PC. MODLOG.md 2026-10-25 JF7. |
| JF5 | Desktop backend: host and join commands, stdin transport (ADR 0008 paragraph), automatic session send, revoke on stop, port compatibility, presence "Playing BO2Rust" (lane C1; JA13) | JF2, JF3, JF4 | done | Lane C1 fixture-tested (stand-in CLI compiled at test time, in-process loopback relay, two hubs, synthetic code): JA13 code scan of 17 IPC bodies and errors over the host, invite, join, admit and stop journey with a CLI that adds the code to every result; `invite_send_session` refuses `port-lobby` and every BO2Rust join; one session per accepted invite after hosting and after an invite sync, none while not hosting; Stop revokes; `port_join` refuses revoked, expired and unknown invites before any CLI call (the same invite before the revoke reaches the CLI); port check (version, rev with short revs, digest); presence "Playing BO2Rust" end to end; stdin payload (4 KiB, closed) never in errors; JA15: Tauri 117 passed, 1 ignored, clippy and fmt clean; workspace 838 passed, 8 ignored; npm 881 passed, typecheck, lint, build. 14 negative controls, all failed their tests and were restored (MODLOG.md 2026-10-25 lane C1). Implementation notes (C1, unreviewed) under ports-m4.md P4.6. ADR 0008 stdin paragraph added (coordinator, 2026-10-25). Coordinator rerun: Tauri 117 after a fixture-name fix (MODLOG.md JF0 repin). Not done: real CLI, BO2Rust, LAN address, relay and native window (JF7); `inviteId` tracking is memory-only; a host window that closes by itself revokes nothing until the next Stop. Live 2026-10-25 (JF7): host, automatic session send, join, revoke on Stop and presence work in the real app. Found: a session that ends by itself left presence "Playing" and invites unrevoked until a page asked for status. Fixed with `ports::watch` (every 5 s) and revoke on end in `port_status`; fixture e2e with negative controls; Tauri 118 passed. MODLOG.md 2026-10-25 JF7. Live recheck 2026-10-25: a host window closed with no page open; the friend saw Online within 10 s and the invite Revoked within 13 s. Joiner side: same watcher, fixture only. |
| JF6 | Desktop UI: Import prepared folder, Host for friends, Join from invite, plain-text failures (Claude session, lane C2; JA14) | JF4 (mock first), JF5 for the real app | done | Lane C2 committed 7f0db17 (mock and Tauri API contract; covered by npm 881 passed). Live 2026-10-25: Import, Build, Approve, Play, Host for friends, Invite, Accept, Join and Stop all worked in the real window (JF1P, JF7). Fixed 2026-10-25 and checked live: the open page follows a Join from Invites; a private-only relay save says it was saved on this PC; folders show without the verbatim prefix (MODLOG.md desktop page fixes). MODLOG.md 2026-10-25 JF7. |
| JF7 | One-PC live journey: two debug desktops, two data folders and identities, LAN relay (JA18; gate 3) | JF0–JF6 | needs-emma | Coordinator, 2026-10-25, live on this PC: steps 1-11 pass (friend joins with no typing, roster 2, START, both in one match, late join into CHOOSE CLASS, revoke on host Stop). Times: Join to window 69 s, to lobby 87 s; accept to join details about 90 s. Failed then fixed: `READINESS_UNSUPPORTED` on Host (lobby held kinds); stale "Playing" presence (step 12). Not tested: one kill each, `HOST_NOT_RUNNING`. Presence fix rechecked live (JF5). Left for a player (Emma, JF8 or a one-PC rerun): one kill each. MODLOG.md 2026-10-25 JF7. Follow-ups fixed 2026-10-25: Stop closes a host window left on its main menu (real check: 0.8 s, exit 0, was 15 s and exit 1), "Joining:" label until admitted, stale "Not yet" text (MODLOG "JF7 follow-ups"); join details within one 5 s look of an accept instead of the 90 s check (fixture-tested; live at 710337c: accept to join details 6.1 s, and under 12 s in a first cycle, was about 90 s). |
| JF8 | Two-PC playtest, guide 05 (JA19) | JF7 | needs-emma | Readiness 2026-10-25: libclang found in `%ProgramFiles%\LLVM\bin` too, and `LIBCLANG_MISSING` says where to get it (MODLOG "Second-PC readiness"). |
| JF9 | Player-first page (Emma, 2026-10-26): Play = lobby host, Invite, two-window test only in Developer mode, setup and release details collapsed (ports-m4.md "Page: Play and Invite") | JF6 | done | Fixture/mock-tested 2026-10-26: tsc 0 errors, vitest 893 passed (port-setup 33, 5 new: dev mode off/on, incomplete step above disabled Play, Details collapsed, storage throws reads off), lint clean. Licence text removed from the page byline (Emma). Not tested: the real Tauri window. |

Open for Emma (each changes what is built): Q1 in-game names `Host`/`Guest` or nosblox profile names (V2); Q2 lock on runtime output hashes (default: no, shown only).

### Mac play: Windows and Mac play BO2Rust together (Emma, 2026-10-26; `docs/design/macos.md`)

Emma chose "port nosblox to the Mac first, then do the first game through nosblox on both machines". Mac: Emma's MacBook (Apple M5, macOS 26.6), reached over SSH as `nosblox-mac`.

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| MP0 | Plan, AGENTS.md scope line, ADR 0011 | — | in-progress | `docs/design/macos.md`; BO2Rust builds and the lobby-host roles run on the Mac (plan "Evidence so far") |
| MP1 | Core on macOS: secrets, installation lock, child paths, environment, elevation, runtime build, executable names | MP0 | done | Fixture-tested on both machines (MODLOG.md 2026-10-26 MP1 and MP2). Mac: `port_unix` secret mode, lock and output-stamp tests with negative controls; `port_runtime` builds the synthetic port with the Mac's git and cargo. Not tested: root refusal (needs root); the real BO2Rust build through nosblox (MP6) |
| MP2 | Session host on macOS (Play, lobby host, joiner, stop, status) | MP1 | done | Mac: `port_session` 43, `port_join` 26, `port_prepared` 17, `port_remove` 5, `port_scan` 7, `port_cli` 11 and `port_unix` 5, three clean runs in a row; Windows unchanged (full workspace). Process-group and reused-PID tests with negative controls. Not tested: real BO2Rust windows through nosblox on the Mac (MP7) |
| MP3 | Keychain identity protector; desktop social init | MP0 | in-progress | `KeychainProtector` and the desktop's macOS store and data folder (MODLOG.md 2026-10-26 MP3). Mac: `nosblox-social` 131 passed, 1 ignored; 4 negative controls failed their tests. Not tested: the real login keychain (an SSH session gets status -25308); run `login_keychain_round_trip` in a desktop session, or create an identity in the Mac app (MP4) |
| MP4 | Desktop app on the Mac | MP2, MP3 | in-progress | Builds on the Mac with `--offline` (Tauri crates already cached; frontend `dist` built on the PC). Mac: Tauri 95 passed, 1 ignored, clippy and fmt clean; SkyCraft bridge tests are Windows-only. MODLOG.md 2026-10-26 MP4. Not run: the real window on the Mac (Build, Approve, Import, Host, Join), which needs Emma's desktop session |
| MP5 | BO2Rust `mac-native` merged (Metal, paths, data folder, sound) | — | done | BO2Rust main adac19b6 (mac-native, gate mac-native-1 PASS) and 5211c776 (mac-audio: AudioQueue sound, gate mac-audio-4 PASS); Mac game session wrote sound to the device, 0 starvations; hearing it is MP8 |
| MP6 | Repin to that BO2Rust `main`; both machines build and approve | MP5, MP1 | done | pin 5211c776 (manifest rev and provenance, catalog test, AGENTS, desktop example rev). `prepare` built and approved 5211c776 on the Mac and on the PC test profile; both imported a prepared folder with digest 1167dc4b… (MODLOG.md 2026-10-26 MP6 and MP7) |
| MP7 | Mac one-machine check through the Mac app | MP4, MP6 | in-progress | Play through the nosblox CLI on the Mac: server and 2 windows connected in 3 s, both wrote sound to the device, Stop ended all (windows 143, server 1: connection reset by the SIGTERM-ended windows). The host window through the Mac app is MP8's first step |
| MP8 | First Windows + Mac game through nosblox | MP7 | needs-emma | Not ready, 2026-11-14 (coordinator, over SSH): the Mac's nosblox checkout (`~/dev/nosblox`) and its Black Ops 2 library folder (`~/Games/SteamLibrary`) are missing, cause unknown; the Mac's nosblox data (5211c776 runtime, 2.1 GB assets, approvals, identity) is intact; its LAN address is now 10.0.0.118 (the plan says 10.0.0.32). Restore and recheck MP7 before MP8. No commit is lost (`mac/main` and `mac/fix-review` are in `main`). |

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

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| VT0 | Spec, scope lines (AGENTS.md, ADR 0006), ADR 0012, zap dependency lines | — | in-progress | 2026-11-15: verification half revised; zap half partly revised (ZA rows still first draft). Dependency lines landed in `crates/nosblox-social/Cargo.toml`; both lockfiles gained exactly the nine approved crates (plus the SEC1 update); `ring` is the only crypto provider; with the nine crates and before SEC1, `nosblox-social` 453 tests passed, clippy and fmt clean, desktop backend check and clippy clean |
| TV1 | Capability analyser in `nosblox-core` (`inspect`): PE imports, class files, nested archives, bounded | VT0 | todo | |
| TV2 | Report store, lineage and capability diff | TV1 | todo | |
| TV3 | Evidence and level computed by nosblox | TV1 | todo | |
| TV4 | CLI: `plan`, `port-status`, `prepare`, `status` members; `inspect`; `fetch` (download before native consent) | TV2, TV3 | todo | |
| TV5 | `blocklist add`, `remove`, `list` | VT0 | todo | |
| TV6 | Content-based native rule replaces the id and extension rule (high risk: deploy approval gate) | TV1 reviewed | todo | not started on purpose; `SkyCraft-Minecraft.zip` (36 PE files, 51 JARs) is covered only by the outer archive hash today |
| TV7 | Mach-O import analysis for the Mac's BO2Rust outputs | TV1 | todo | until then the Mac shows "not analysed" |
| TV8 | Desktop: report, diff and evidence in the plan dialog and port checklist | TV4 | todo | |
| TV9 | Antivirus scan at install | — | needs-emma | a real test trips Defender on her PC |
| TV10 | Online revocation and malware reports (NIP-56) | — | todo (later) | needs events that hold the file |
| TV11 | Curator attestations and reproducible-build evidence | — | todo (later) | needs a verifier service and curators |
| TV12 | Authenticode verification | — | todo (later) | new `windows` feature and an ADR |
| ZT1 | Address policy and HTTPS client for LNURL, in Rust | zap half of the spec finished and audited | todo | |
| ZT2 | Pay request (`lud16`, `lud06`, LUD-06/12/16 rules) | ZT1 | todo | |
| ZT3 | Zap request: public (identity or remote signer), anonymous (one-time key), private tip | ZT2 | todo | |
| ZT4 | Invoice checks with `lightning-invoice` | ZT3 | todo | download approved by Emma and done on the PC, 2026-11-15 (nine crates, ADR 0012) |
| ZT5 | Receipt validation and watch | ZT4 | todo | |
| ZT6 | Local zap history | VT0 | todo | |
| ZT7 | Desktop backend commands, wallet handoff sink, QR matrix (`qrcode`) | ZT3–ZT6 | todo | |
| ZT8 | Desktop UI: tip a friend, real-mode dialog | ZT7 | todo | |
| ZT11 | Package tips: recipients from the manifest and the split | ZT7 | todo | no real package has recipients yet |
| ZT10 | Live: one small real tip to a friend by QR; the receipt appears | review of the zap work | needs-emma | approval gate 5: only Emma contacts a real provider or pays |
| SEC1 | Update `rustls` 0.23.45 to 0.23.46 (relay transport and zap client) | — | done (fixture and build checks; no live relay check yet) | found 2026-11-15 in the OSV database: eight low or moderate advisories (four GHSA, RUSTSEC-2026-0346 to 0349), all fixed in 0.23.46. Emma approved the download on 2026-11-15; one crate, 386,227 bytes. Both lockfiles changed only that package; OSV lists no advisory for 0.23.46; `cargo check -p nosblox-social --offline --locked` passed with `ring` as the only provider. With the nine crates and the update: root workspace 853 tests passed, 0 failed, 8 ignored; desktop backend 120 passed, 0 failed, 1 ignored; clippy and fmt clean in both (coordinator, 2026-11-15). Not done: the Mac's cache, and a live relay connection with the new version |

Not built in this work: NWC, a wallet vault, any wallet secret, any payment made by
nosblox, and nothing from the NDK. No real package can be tipped yet: `tipRecipients`
is empty in both manifests, and a real key is added only from the creator's official
source with Emma's approval.

### Later: Ready Player One direction (Emma, 2026-10-25)

Saved for later; not started. Each overturns a current rule, so each needs Emma's go-ahead and a spec first.

| ID | Idea | Status | Notes |
|---|---|---|---|
| V1 | Hub world with avatar: a small playable space where your identity is an avatar, friends appear, and doors launch games | todo (needs-emma) | Overturns "avatars out of scope" (AGENTS.md) and "launcher never steps simulation" (architecture §3); needs new engine dependencies (download approval, gate 1); much larger |
| V2 | Your identity in games: your nosblox name shows inside each game | todo (needs-emma) | Needs game-side changes: BO2Rust at 26e88487 has no player-name option; SkyCraft uses the Minecraft account |
| M5 | Vision alignment, docs only: AGENTS.md "Product vision" (existing and new games on Nostr) and milestone-scoped limits; architecture.md launcher-process rule and a `native` package kind; ADR 0010 "Three package kinds"; README status; backlog rows M5-M10 and research R1-R6 | todo (starts after slice 2 merges) | Emma approved on 2026-10-25 (relayed by the ChatGPT browser session; plan in that session's scratchpad `m5-vision-alignment-plan.md`). Work mode simple_proof; Emma reviews the vision wording before merge. Written 2026-10-25 on branch `docs/m5-vision` (8e955b7, on origin, not merged). On 2026-11-14 a merge of `main` into it conflicted in AGENTS.md and this file, and its status text predates the Mac work; Emma chose verification and tips first, so it is parked with the branch intact. |

## Decisions

- D4 (Emma, 2026-10-09): no nosblox tunnel helper now; revisit only after S6.5.
- D5 (Emma, 2026-10-09): plaintext `ws://` only for RFC1918/link-local IP-literal
  relays after a per-relay warning; `wss://` everywhere else.
- D8 (coordinator plan, 2026-10-25, for Emma's Slice 2 milestone): `port-lobby` join
  kind with the game session's own join code (multiplayer-m3.md D8).

Pending: Slice 2 Q1 and Q2 (above).
