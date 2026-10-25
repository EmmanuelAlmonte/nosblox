# ADR 0010: Three package kinds

Status: proposed in M5; Emma reviews the wording before it is accepted. Date: 2026-10-25.

## Context

The product vision (AGENTS.md) has two halves: existing games and new games. The
package model has two kinds, both tied to an owned retail game (ADR 0001, ADR 0003):
passthrough mods and native ports. Nothing describes a new game that needs no
owned game.

## Decision

One package schema with three kinds:

| Kind | Runtime | Content | Example |
|---|---|---|---|
| `passthrough` | the original game executable plus a loader | the owned game, changed by a reversible deploy | SkyCraft |
| `port` | the port's own binaries | the owned game, read-only (prepared assets) | BO2Rust |
| `native` | the game's own runtime (Windows executable, WASM or browser; research R1) | its own assets, sha256-pinned; no owned game | M8's first native game; the hub (V1) |

Shared by all three: creator signing, trust and approval (native-hash approval,
blocklist, revocation), the supervisor and its sessions, presence, invites and join
kinds, and saves under the nosblox data folder.

Kept separate:

- the deploy ledger and exact restore: passthrough only, because only it changes an
  installation;
- asset preparation from owned files: ports only;
- the sandbox for untrusted new games: native, research R2.

The launcher process never steps a game or carries game traffic (architecture
section 3). A native game, like a port, is its own supervised process.

## Consequences

- `native` is a sketch (architecture section 4.3, `NativeSpec`) until M8 specifies
  it. Until then the schema has no `native` kind, so such a manifest fails
  validation and nothing runs it.
- M6 replaces per-title code with a manifest-driven pipeline and one lifecycle per
  kind, so the third kind adds no special cases.
- A native game that runs untrusted code waits for R2's sandbox decision before it
  can run by default.
