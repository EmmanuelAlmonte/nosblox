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
| S3b implementer | `../nosblox-signal-s3b` / `signal/s3b-connect` | 01a120d1-f9c2-7850-a4d5-2f1cb3d681a8 | 2026-10-09 | running |
| S7.1a mention guard (after wave 2) | `../nosblox-relays-s7a` / `social/s7a-private-relays` | 01a120d6-4235-7fc0-ba11-bdf494cd0791 | 2026-10-09 | running |

S2 and S7.1a run in parallel with disjoint files: S2 owns signal/service.rs, store.rs, inbox.rs,
error.rs, lib.rs re-exports and tests/signal_service.rs; S7.1a owns types.rs, relays.rs,
snapshot.rs, service.rs, tests/service.rs and the desktop relay editor. RelayEntry gains fields
in S7.1a, so whichever merges second gets a coordinator compile fix. On macOS the Tauri crate's
7 `bridge::` tests fail on `main` too (they drive the Windows CLI); 19 pass. Its clippy fails on
macOS on `main` too (`admit.rs` MAX_PATH_UNITS unused outside Windows).

Codex's workspace sandbox blocks network sockets, so the coordinator runs relay and
socket tests outside it. nosblox-core and nosblox-cli suites need Windows: on macOS
they fail identically on `main` and on every branch (platform, not regressions).

## Criteria

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| M1 | Milestone 1 SkyCraft install/launch/uninstall | — | done | `docs/report-m1.md` (live 2026-10-07) |
| M2 | Nostr identity and friends (phase 1) | — | done | `docs/design/social-m2.md`, merge c3a1f3a |
| P1 | Desktop polish: crash screens, toast tones, library art, real title | — | done | merge e81f09a; reviews 01a1204b (3 medium) and 01a12055 (2 medium), all fixed; last 2 fixes coordinator-verified (473 tests, 1024px check) |
| S1 | Signaling envelope and inbox policy | M2 | done | merge aeb6b93; reviews 01a12060 (FAIL, fixed) and 01a12074 (PASS); 122 social tests pass |
| S2 | Signaling service: send, fetch inbox, persist (replay by expiry, byte/event bounds, paging, honest accounting) | S1 | done (not a review pass) | merge 35ac3ca; reviews 01a12091 FAIL (fixed), 01a120b6 FAIL → cap reached, re-framed S2.2b c42f502 (Codex 01a120c1) and coordinator-verified (204 tests); residual risks R1/R2 accepted in spec, H1 tracked; S8.1 re-checks |
| S3a | Invite/session state machine with compatibility lock (pure logic) | S1 | done | merge 8058b71; 172 social tests pass (50 new) |
| S3b | Persist the flow and connect it to the signaling service | S2, S3a | in-progress | `signal/s3b-connect` |
| S4 | Desktop integration of invites and sessions | S3b, P1 | todo | |
| S5 | Private presence over ephemeral gift wraps (kind 21059, S5.0) | S2 | todo | |
| S6.1–S6.3 | Connectivity candidates and reachability (fixtures) | — | done | merge 829ff67; 17 tests stable over 5 runs |
| S6.4 | Manual LAN join of SkyCraft through an invite | S4, S6.3 | needs-emma | |
| S6.5 | Manual WAN matrix with the game's own link; revisit D4 | S6.4 | needs-emma | |
| S7.1a + S7.3 | Private relay entries (never published), private-only mode, LAN `ws://` per D5, crate + desktop UI | M2 | in-progress | c334319 + 7d77f6a (Codex 01a1208b, 01a1209b): 188 social, 537 desktop, 5 Tauri social tests pass outside sandbox; public relay observed untouched in private-only mode; review 01a120af FAIL (fail-open on snapshot corruption, private host in preserved content, pool rollback, TS/Rust parity); spec 1e92486; fixes 43b90a5 (Codex 01a120b8): 196 social, 589 desktop, 5 Tauri social tests pass; review wave 2 01a120c9 FAIL (expanded-IPv6 mentions, kind 0/3 carry-forward unguarded, unreleased-build migration [dismissed], generic desktop error); cap reached — mention guard (spec bf9fea5) being fixed, then coordinator-verified merge (not a review pass); S8.1 re-checks |
| S7.1b | Signaling prefers shared private relays | S2, S7.1a | todo | |
| S7.2 | NIP-42 AUTH for user-added relays | S2 | todo | |
| S8.1 | Independent review of S1–S7 (2 waves max) | S1–S7 | todo | |
| H1 | Bounded WebSocket transport (frame/message limits) for social and signaling clients; ADR for direct deps (residual risk R1) | S2 | todo | |
| S8.2 | Two-PC live acceptance (guide 05) | S8.1, S6.4 | needs-emma | |
| S8.3 | README/report with tested versions | S8.2 | todo | |
| P2 | Refresh desktop screenshots | S4 | todo | |
| P3 | Windows check of title and crash screen | P1 | needs-emma | |

## Decisions

- D4 (Emma, 2026-10-09): no nosblox tunnel helper now; revisit only after S6.5.
- D5 (Emma, 2026-10-09): plaintext `ws://` only for RFC1918/link-local IP-literal
  relays after a per-relay warning; `wss://` everywhere else.

None pending.
