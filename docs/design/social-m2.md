# Nostr identity and friends — milestone 2, phase 1

Owner: coordinator (Claude), decided 2026-10-08 with Emma. This document is the
specification. Implementers follow it exactly; anything it does not settle is a
question for the coordinator, not a choice for the implementer.

## Goal

A player can create, import, back up or remove a Nostr identity; see and edit
their profile name; choose relays; and see, add and remove friends (their
NIP-02 follow list), with names from friends' profiles. Everything works
against real public relays and is tested against an in-process relay.

Out of scope for phase 1: presence/"now playing" (NIP-38), invites, DMs, zaps,
NIP-05 verification, NIP-46 remote signers, avatars or any remote image, outbox
(gossip) routing, catalog/publishing, CLI commands.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Library | rust-nostr `nostr-sdk =0.45.4`, `nostr =0.45.5` (features nip49, nip59) in Rust; not NDK | Keys stay out of the webview; one stack |
| Location | New crate `crates/nosblox-social` (root workspace member); desktop backend depends on it by path | Testable without Tauri; reusable by the CLI later |
| Key storage | 32-byte secret encrypted with Windows DPAPI (current user), hex blob in `identity.json` | No extra dependency; OS-bound at rest |
| Backup | NIP-49 `ncryptsec`, log_n 16, password ≥ 8 chars, only on explicit request | Standard, portable to other Nostr apps |
| Signing | Inside `nosblox-social` only, through typed operations (follow, unfollow, profile, relays). No generic "sign event" | A compromised webview cannot sign arbitrary events |
| Relays | Defaults `wss://relay.damus.io`, `wss://nos.lol`, `wss://relay.primal.net` (read+write); discovery `wss://purplepag.es` (read, and receives our kinds 0/3/10002) | Common, reliable; purplepag.es indexes profiles and lists |
| Relay URLs | `wss://` only; loopback `ws://` only when `allow_loopback_ws` (tests, debug env) | No plaintext to remote hosts |
| Cache | `social-snapshot.json` (owner's newest kinds 0/3/10002 events + contacts' profiles) | Instant start, offline view; no database dependency |
| UI updates | Request/response only: `getSocial` (cached) then `syncSocial` (network) | No event plumbing in phase 1 |
| Images | None. Initials only; CSP keeps `img-src 'self' data:` | Remote images leak the player's IP |
| Presence | `Friend.presence` gains `'unknown'`; real contacts always use it | We do not know presence in phase 1 |

## Follow-list safety (the critical rule)

A kind-3 event replaces the whole follow list. Publishing from a stale or empty
base silently erases a player's follows in every Nostr app. Therefore:

1. Before any follow/unfollow, fetch the owner's kind 3 from every read, write
   and discovery relay. A relay has **answered** only when it sent EOSE before
   the timeout. nostr-sdk 0.45's `fetch_events(..).timeout(..)` returns `Ok`
   with partial results on timeout, so it must not set its own timeout; the
   outer `tokio::time::timeout` decides, and expiry is a failure. If **no relay
   answers**, fail `FOLLOWS_UNKNOWN` and change nothing.
2. The base is the newest valid kind 3 among fetched and stored events. The
   base may be empty (new account) only when **every** queried relay answered
   and none returned one and nothing is stored; otherwise `FOLLOWS_UNKNOWN`.
   If any fetched owner kind 3 with a valid signature is newer than the chosen
   base but was rejected (for example over the size limit), fail
   `FOLLOWS_UNKNOWN`: never build on an older list than one we have seen.
3. Keep every base tag verbatim and in order (including non-`p` tags) and the
   base `content` verbatim. Follow appends `["p", <hex>]`, or
   `["p", <hex>, "", <petname>]` when a petname is given. Unfollow removes every
   `p` tag for that pubkey. Already following / not following: no publish,
   return the current snapshot with empty accepted/rejected lists.
4. `created_at = max(now, base.created_at + 1)`.
5. Publish to write relays ∪ discovery relays. If none accepts:
   `PUBLISH_FAILED`, stored state unchanged. Otherwise store the new event.

The same base/merge/monotonic rules apply to kind 0 (profile; unknown JSON keys
kept; failures use `RELAY_UNREACHABLE` instead of `FOLLOWS_UNKNOWN`). Kind 10002
replaces every tag by design, so its base only supplies `created_at` and
`content`: fetch it best-effort from old read ∪ new read ∪ discovery relays
and never fail because the old relays are down (the player may be replacing
dead relays); use the newest of fetched and stored.

## Crate contract

Signatures are fixed in `crates/nosblox-social/src/` (`types.rs`, `error.rs`,
`identity.rs`, `relays.rs`, `snapshot.rs`, `service.rs`). Doc comments there
are part of this specification. Errors display as `CODE: message`; messages are
plain English and never contain key material or passwords.

### Files under `data_dir`

- `identity.json`: `{"version":1,"kind":"local"|"read-only","pubkey":"<hex>","protectedSecret":"<hex>"|null}`.
  Load checks: version 1, valid pubkey, local has a blob, the unprotected secret
  is 32 bytes and derives exactly `pubkey`. Any failure → `IDENTITY_CORRUPT`
  (file left in place; the player removes it through the app).
- `social-snapshot.json`: `StoredSocial` (see `snapshot.rs`).

### `SocialService::sync`

1. Read set = effective read relays ∪ discovery relays.
2. Per relay, concurrently: fetch `authors=[owner], kinds=[0,3,10002]` with the
   configured timeout. Record each relay as answered or failed (error text).
3. No relay answered → `RELAY_UNREACHABLE`, state unchanged.
4. Offer every event (`StoredSocial::offer`). If the effective relay set
   changed, update the client's relays (discovery relays always kept).
5. Fetch kind 0 for all contacts, authors chunked by `PROFILE_FETCH_CHUNK`,
   from the read set; offer each. Failures here do not fail the sync. Drop cached
   profiles of pubkeys no longer followed.
6. `synced_at = now`, save, return the report.

### `set_relays`

Validate with `validate_relay_list`. Local identity: publish kind 10002 (`r`
tags: both → `["r",url]`, read only → `["r",url,"read"]`, write only →
`["r",url,"write"]`) to old write ∪ new write ∪ discovery relays; ≥ 1 accept or
`PUBLISH_FAILED`; then store it and set `local_relays`. Read-only identity: set
`local_relays` only, no publish. Both: reconcile the client's relays.

### `update_profile`

Local only (`IDENTITY_READ_ONLY`). Validate: name and displayName ≤ 64 chars,
about ≤ 500, no control characters except `\n` in about → `PROFILE_INVALID`.
Base = newest kind 0 (fetched now from the read set, or stored). Keys: `name`,
`display_name` (setting it also removes legacy `displayName`), `about`; `""`
removes the key. Publish as in the follow rules.

## Desktop backend (Tauri)

Module `apps/desktop/src-tauri/src/social.rs`. Data dir `%LOCALAPPDATA%\nosblox\social`;
debug builds honour `NOSBLOX_DATA_DIR` as `<dir>\social` (same rule as the CLI
bridge). Debug-only test hooks: `NOSBLOX_SOCIAL_ALLOW_LOOPBACK=1` sets
`allow_loopback_ws`; `NOSBLOX_SOCIAL_RELAYS` (comma-separated URLs) replaces the
default and discovery relays. Release builds ignore both.

| Command | Args (JS camelCase) | Returns |
|---|---|---|
| `identity_get` | — | `IdentitySummary \| null` |
| `identity_create` | — | `IdentitySummary` |
| `identity_import` | `secret` | `IdentitySummary` |
| `identity_import_encrypted` | `ncryptsec`, `password` | `IdentitySummary` |
| `identity_watch` | `publicKey` | `IdentitySummary` |
| `identity_export_backup` | `password` | `string` |
| `identity_remove` | `confirmed` | `null` (refuses unless `confirmed`) |
| `social_get` | — | `SocialSnapshot \| null` |
| `social_sync` | — | `SyncReport` |
| `social_follow` | `target`, `petname?` | `PublishReport` |
| `social_unfollow` | `pubkey` | `PublishReport` |
| `social_profile_update` | `edit` | `PublishReport` |
| `social_relays_set` | `relays` | `PublishReport` |

The service starts lazily on the first command that needs it when an identity
exists, and after create/import/watch. Remove shuts it down first. Errors are
the `SocialError` display string.

## Desktop UI

`features.identity` and `features.friends` are on in both modes. The existing
mock-only social features (invites, presence, tips) keep `features.social`.

- Settings → **Nostr identity**: no identity → Create new / Import key (nsec or
  hex, password-type field) / Restore backup (ncryptsec + password) / Watch an
  npub. With identity → npub with copy, kind label, Back up (password twice →
  ncryptsec shown once with copy and a warning), Remove (confirm dialog that
  says a key without a backup is lost forever).
- Settings → **Profile** (local only): name, display name, about.
- Settings → **Relays**: list with read/write toggles, add, remove, save; show
  per-relay accepted/rejected results.
- Sidebar → **Friends**: contacts named displayName → name → petname → short
  npub; nip05 shown as unverified text; add by npub; unfollow with confirm;
  Sync button and last-synced time; no presence dot for `'unknown'`.
- Header: identity name and initial from the snapshot; relay indicator says
  "N relays", never "Connected".
- Secrets: never kept in React state after submit, never logged, never in URLs.

## Tasks

| ID | Owner | Scope | Depends on |
|---|---|---|---|
| T0 | Coordinator | Crate skeleton, pins, contracts, this doc | — |
| T1 | Codex | `identity.rs` | T0 |
| T2 | Codex | `relays.rs`, `snapshot.rs`, `service.rs`, `tests/service.rs` | T0 |
| T4 | Codex | `apps/desktop/src/**`, `apps/desktop/tests/**` | T0 |
| T3 | Codex | `apps/desktop/src-tauri/src/social*.rs`, `main.rs` | T1, T2 |
| T5 | Coordinator | Merge, end-to-end check against a local relay, report | T3, T4 |

T1, T2 and T4 run in parallel; their files do not overlap.
