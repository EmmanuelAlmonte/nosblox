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
| S7.1b fix 2 (wave 2 FAIL, cap reached: established sockets, cancellation) | `../nosblox-signal-s71b` / `signal/s71b-private` | 01a12155-44f2-7372-a182-3c3ccf0957a0 | 2026-10-09 | running; then coordinator-verified merge (not a review pass) |
| S4a (f9b1c22 + merge cfe6123 with Emma's signer API; review after S7.1b merges) | `../nosblox-desktop-s4a` / `desktop/s4a-invite-api` | — | 2026-10-09 | waiting |

S7.1b owns `crates/nosblox-social/src/signal/service.rs` and new `tests/signal_private.rs`; S4a owns
`apps/desktop/**` and never edits `crates/`. S4a depends on S7.1b only behaviourally (no API change),
so S7.1b merges first. origin/main's 23 commits of 2026-10-08 are integrated (fbeb163); main is ahead of origin/main, not behind.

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
| S4 | Desktop integration of invites and sessions (S4a commands + API, S4b UI) | S3b, S7.1b, P1 | in-progress | S4a running |
| S5 | Private presence over ephemeral gift wraps (kind 21059, S5.0) | S2 | todo | |
| S6.1–S6.3 | Connectivity candidates and reachability (fixtures) | — | done | merge 829ff67; 17 tests stable over 5 runs |
| S6.4 | Manual LAN join of SkyCraft through an invite | S4, S6.3 | needs-emma | |
| S6.5 | Manual WAN matrix with the game's own link; revisit D4 | S6.4 | needs-emma | |
| S7.1a + S7.3 | Private relay entries (never published), private-only mode, LAN `ws://` per D5, crate + desktop UI | M2 | done (not a review pass) | merge 6d7e77a; reviews 01a120af FAIL (fixed 43b90a5) and 01a120c9 FAIL → cap reached; mention guard de2ae41 (Codex 01a120d6 + coordinator shared-host rule, spec updated); coordinator-verified on main: 235 social, 594 desktop, 5 Tauri social tests, clippy, fmt, typecheck, lint; S8.1 re-checks |
| S7.1b | Signaling in private-only mode uses only private relays; private write relays added to sends (spec ac4d436); connection policy guard in the transport for both clients | S3b, S7.1a | in-progress | 35becc0 (Codex 01a1210b + coordinator store fix); review 01a1212a FAIL (SDK removal race) → transport guard 720b3f9 (Codex 01a1212f; race test fails with guard disabled); merge ec7b784 (sync rollback scope); 310 social tests; review wave 2 01a1214d FAIL (established sockets survive revocation; cancellation during drain; cancelled sync leaves pool/policy torn) → cap reached; fix 2 running |
| S7.2 | NIP-42 AUTH for user-added relays | S2 | todo | |
| S8.1 | Independent review of S1–S7 (2 waves max) | S1–S7 | todo | |
| H1 | Bounded WebSocket transport (frame/message limits) for social and signaling clients; ADR for direct deps (residual risk R1) | S2 | todo | ADR 0009 proposed (research 01a120ed): custom transport via ClientBuilder::websocket_transport, 128 KiB signaling / 2 MiB social, 4 locked crates promoted to direct; implement after the signal-crate lane frees service.rs |
| S8.2 | Two-PC live acceptance (guide 05) | S8.1, S6.4 | needs-emma | |
| S8.3 | README/report with tested versions | S8.2 | todo | |
| P2 | Refresh desktop screenshots | S4 | todo | |
| P3 | Windows check of title and crash screen | P1 | needs-emma | |

## Decisions

- D4 (Emma, 2026-10-09): no nosblox tunnel helper now; revisit only after S6.5.
- D5 (Emma, 2026-10-09): plaintext `ws://` only for RFC1918/link-local IP-literal
  relays after a per-relay warning; `wss://` everywhere else.

None pending.
