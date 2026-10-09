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
| S1 review wave 2 of 2 (read-only) | `../nosblox-signal-s1` / `signal/s1-envelope` b8c4391 | 01a12074-46c8-7752-aa1c-c5c369d24d27 | 2026-10-09 | running |

Codex's workspace sandbox blocks network sockets, so the coordinator runs relay and
socket tests outside it. nosblox-core and nosblox-cli suites need Windows: on macOS
they fail identically on `main` and on every branch (platform, not regressions).

## Criteria

| ID | Criterion | Depends on | Status | Evidence |
|---|---|---|---|---|
| M1 | Milestone 1 SkyCraft install/launch/uninstall | — | done | `docs/report-m1.md` (live 2026-10-07) |
| M2 | Nostr identity and friends (phase 1) | — | done | `docs/design/social-m2.md`, merge c3a1f3a |
| P1 | Desktop polish: crash screens, toast tones, library art, real title | — | done | merge e81f09a; reviews 01a1204b (3 medium) and 01a12055 (2 medium), all fixed; last 2 fixes coordinator-verified (473 tests, 1024px check) |
| S1 | Signaling envelope and inbox policy | M2 | in-progress | `signal/s1-envelope` add35bb; review 01a12060 FAIL (pre-auth size bound, seal kind, replay eviction, id case); spec tightened 03fcbf3; fixes b8c4391 (Codex 01a12068): 122 tests pass outside sandbox; wave 2 running. Next on merge: S2 and S3a in parallel (briefs ready) |
| S2 | Signaling service: send, subscribe, store (also: persist replay ids, evict by expiry) | S1 | todo | |
| S3a | Invite/session state machine with compatibility lock (pure logic) | S1 | todo | |
| S3b | Persist the flow and connect it to the signaling service | S2, S3a | todo | |
| S4 | Desktop integration of invites and sessions | S3, P1 | todo | |
| S5 | Private presence | S2 | todo | |
| S6.1–S6.3 | Connectivity candidates and reachability (fixtures) | — | done | merge 829ff67; 17 tests stable over 5 runs |
| S6.4 | Manual LAN join of SkyCraft through an invite | S4, S6.3 | needs-emma | |
| S6.5 | Manual WAN matrix with the game's own link; revisit D4 | S6.4 | needs-emma | |
| S7.1–S7.2 | Private relay marking and NIP-42 AUTH | S2 | todo | |
| S7.3 | Plaintext `ws://` for RFC1918/link-local relays with a per-relay warning (D5 decided) | S7.1–S7.2 | todo | |
| S8.1 | Independent review of S1–S7 (2 waves max) | S1–S7 | todo | |
| S8.2 | Two-PC live acceptance (guide 05) | S8.1, S6.4 | needs-emma | |
| S8.3 | README/report with tested versions | S8.2 | todo | |
| P2 | Refresh desktop screenshots | S4 | todo | |
| P3 | Windows check of title and crash screen | P1 | needs-emma | |

## Decisions

- D4 (Emma, 2026-10-09): no nosblox tunnel helper now; revisit only after S6.5.
- D5 (Emma, 2026-10-09): plaintext `ws://` only for RFC1918/link-local IP-literal
  relays after a per-relay warning; `wss://` everywhere else.

None pending.
