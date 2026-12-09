# Private play: presence, invites, session signaling and P2P connectivity (milestone 3)

Owner: coordinator (Claude). Requested by Emma on 2026-10-09 ("production quality,
Nostr features and private-relay/P2P multiplayer"). This document is the
specification and phase plan. It expands the phase caps in AGENTS.md and
`social-m2.md` for these features only; every security, data and real-game
approval gate in AGENTS.md still applies. Implementers follow it exactly;
anything it does not settle is a question for the coordinator.

Status of each criterion lives in `docs/backlog.md`.

## Boundaries (unchanged, restated because every slice is checked against them)

- Four planes stay separate (ADR 0002, architecture §3):
  identity/social (`nosblox-social` top-level modules: follows, profile, relays),
  private signaling (`nosblox-social::signal`, its own state file),
  optional connectivity (`crates/nosblox-connect`, no Nostr keys or relays),
  game data (the game's or port's own protocol).
- Gameplay traffic (ticks, inputs, world state) never goes through Nostr, the
  launcher, the desktop backend or any nosblox process. Signaling carries only
  who/what/where-to-join. A byte-forwarding tunnel helper is **not** in scope
  without a separate Emma decision (see D4).
- Relay traffic and Nostr keys stay in `nosblox-social`. Keys never reach the
  webview. Signing happens only through typed operations; signaling adds typed
  "send presence / invite / response / session / revoke" operations, never a
  generic "sign or wrap arbitrary event".
- No wallets, payments, zaps, public services, permission grants, unrelated
  game ports or catalog work. Deployment/restore and launch gates are untouched;
  joining a session goes through the existing install/launch confirmations.
- Tests use nostr-sdk's in-process `LocalRelay`/`MockRelay` and temporary data
  directories. Live relays are used only for the final manual acceptance.

## Decisions

| ID | Topic | Decision | Why |
|---|---|---|---|
| D1 | Envelope | NIP-59 gift wrap (kind 1059, ephemeral wrap key) around a NIP-44 seal, rumor kind `NOSBLOX_SIGNAL_KIND = 7470` (provisional, app-private; never published unwrapped) with JSON content schema v1 | Existing standard, already compiled in (`nostr` feature `nip59`); hides sender, content and real time from relays |
| D2 | Freshness | Real time is the rumor's `created_at` inside the encryption. The wrap's `created_at` is randomised up to 2 days back by nostr (`nip59.rs:45`, `:381`), so subscriptions look back `2 days + max TTL`. Every wrap's NIP-40 expiration duration is the same `24 h + 2 days` regardless of message type (expiration is anchored to the backdated time, `nip59.rs:384`); the real TTL lives only inside the encryption. Exception (S5.0): presence uses ephemeral kind 21059 wraps, not backdated, with expiration = the presence `expiresAt`; the kind already tells relays it is live traffic, so the uniform expiration would hide nothing | Otherwise relays may drop a fresh message immediately, a stale one may look fresh, or relays could infer the message type from the expiration |
| D3 | Consent | Messages are accepted only from the owner's current follow list (allowlist), and only addressed to the owner (rumor `p` tag). Accepting nothing automatically: invites are shown; join details (`session`) are sent only after the invitee accepts; the host can revoke | Architecture §4.6: "a mutual follow is not consent"; join address only after mutual consent |
| D4 | P2P scope | Connectivity = the game's own networking reached directly: LAN address, or the game's own relay/link (SkyCraft's link, e4mc). nosblox gathers and checks candidates and carries them in the descriptor; it forwards no game bytes. **Decided by Emma 2026-10-09: no nosblox tunnel helper (iroh QUIC or similar) now**; revisit only after the S6.5 WAN success matrix | Keeps "never through the launcher" literally true |
| D5 | Private relays | A relay entry may be marked `private`: used for signaling and NIP-42 AUTH with the owner's key when the relay asks. `wss://` remains required for every other relay. **Decided by Emma 2026-10-09:** plaintext `ws://` is allowed only when the host is an IP literal in RFC1918 (10/8, 172.16/12, 192.168/16) or link-local (169.254/16, fe80::/10), and only after the player confirms a per-relay warning that traffic to it is unencrypted (stored with the relay entry). DNS names, CGNAT 100.64/10, IPv6 ULA and public addresses still require `wss://`. This extends social-m2's relay URL rule for these entries only | Lets a private LAN relay such as Emma's Netstr work without widening anything else |
| D6 | Presence | Private presence only, gift-wrapped to each followed contact, off by default, TTL 10 minutes with refresh every 4 minutes while on; public NIP-38 is out of scope | Privacy default; presence reveals activity |
| D7 | State | Signaling state in `<data_dir>/signal-state.json` (separate from `social-snapshot.json`), atomic temp → fsync → rename like the snapshot, bounded sizes | Plane separation, crash safety |
| D8 | Port lobby join (Emma's milestone of 2026-10-25; `ports-m4.md` "Slice 2", SD6) | A third `Join` kind, `port-lobby`, carries the host's LAN address, the hosted session's join code, the game's protocol number, the port's runtime rev and its prepared-folder digest (rules below). It is sent only in `session`, after the invitee accepted (D3). The desktop builds it from the running port session, never from webview input, and never shows `code` to the webview | The code is the hosted game session's own admission secret: made per session, it admits only to the game this descriptor names and is useless once that session stops. It is "where to join" data, like a game link that carries access, so it is not a token for another service. Game traffic still flows only between the two game processes (D4) |

## Message schema v1 (rumor content)

All messages: `{"v":1,"type":<type>,"id":<32 lowercase hex>,"sentAt":<unix s>,"expiresAt":<unix s>, ...}`.
Every id (`id`, `inviteId`, `sessionId`) is 32 lowercase hex; `packageSha256` is 64 lowercase hex.
Replay protection is per sender: the key is (sender, `id`), plus the wrap event id.
`sentAt` must equal the rumor `created_at`. Content ≤ 8 KiB. Unknown `v`/`type` or
unknown fields are rejected. Maximum TTL (`expiresAt - sentAt`) per type:

| type | fields | max TTL |
|---|---|---|
| `presence` | `state`: `online`/`playing`/`away`/`offline`; `packageId?`, `packageTitle?` (≤ 64 chars) | 10 min |
| `invite` | `inviteId` (32 hex), `packageId`, `packageVersion`, `packageSha256?` (64 hex), `note?` (≤ 140 chars) | 24 h |
| `invite-response` | `inviteId`, `accept` (bool) | 24 h |
| `session` | `inviteId`, `descriptor` (SessionDescriptor v1) | 12 h |
| `revoke` | `inviteId`, `reason?` (≤ 140 chars) | 24 h |

SessionDescriptor v1: `{"sessionId":<32 hex>,"packageId","packageVersion","packageSha256?","gameVersion?","join":<Join>}`
with `Join` one of `{"kind":"game-link","value":<≤ 512 chars, no control chars>}`,
`{"kind":"address","host":<IP literal or DNS name ≤ 253>,"port":1..65535}` or (D8)
`{"kind":"port-lobby","host":<IPv4>,"port":1..65535,"code":<20 chars>,"protocol":1..65535,"rev":<40 hex>,"prepared":<64 hex>}`.
A descriptor never contains a nosblox-forwarded endpoint, keys, tokens for other
services, or gameplay data. The `port-lobby` code is the game session's own join code,
not a token for another service (D8).

`port-lobby` validation (typed rejections, as S1.3):
- Exactly these seven keys: the envelope pre-check lists them for this kind, then serde
  refuses unknown fields.
- `host`: a dotted-quad IPv4 literal in 10/8, 172.16/12 or 192.168/16. Loopback,
  link-local, CGNAT 100.64/10, public addresses, IPv6 and DNS names are refused (WAN is
  out of scope, D4).
- `port` nonzero. `code`: canonical Crockford base32, `^[0-9A-HJKMNP-TV-Z]{20}$` (no
  grouping, upper case; BO2Rust's `t6-join-invite/v1` rule). `protocol`: an integer
  1..65535. `rev`: 40 lowercase hex. `prepared`: 64 lowercase hex.
- `Debug` of `Join`, `SessionDescriptor` and `SignalMessage` redacts `code`, and nothing
  logs it. The desktop shows the webview `{kind, host, port}` only (S4.1: secrets never
  cross IPC) and refuses a `port-lobby` join that comes from the webview.
- Stored in `signal-state.json` like every descriptor and validated on load (S3.5).

Schema compatibility (D8):
- `v` stays 1, and the other message types and join kinds are unchanged; existing state
  files load unchanged.
- A build without D8 rejects a `session` message that holds `port-lobby` as invalid
  (counted, not stored). Its invite stays "accepted" until it expires: fail closed, no
  join. Both identities need a build with D8.
- A build without D8 refuses a `signal-state.json` that already holds a `port-lobby`
  descriptor (`SIGNAL_STATE_CORRUPT`, bytes untouched). After such an invite, going back
  to an older build needs the newer build again or that invite removed.

## Phases and acceptance checks

Fixture checks run in CI-equivalent `cargo test` / `npm test` on this Mac.
"Manual" checks need Emma on Windows machines and are never claimed from fixtures.

### S1 — Signaling envelope and inbox policy (`nosblox-social::signal`, no networking)
- S1.1 Seal/open round trip for every message type between two identities.
- S1.2 A third identity cannot open a wrap; a relay-visible event is kind 1059, signed by
  an ephemeral key ≠ sender, `p`-tagged to the recipient, and its JSON contains no
  plaintext field values.
- S1.3 Rejections (typed, not panics): tampered wrap, wrong rumor kind (ignored),
  oversize content, unknown version/type/field, `sentAt` ≠ rumor `created_at`, expired,
  TTL over the type maximum, more than 5 minutes in the future, recipient `p` tag ≠ self,
  sender not on the allowlist.
- S1.4 Replay: the same (sender, id), and the same wrap id, is accepted once until the
  message expires; the set is bounded, and when it is full of unexpired entries new
  messages are refused rather than old entries forgotten.
- S1.5 Wrap NIP-40 expiration = backdated `created_at` + 24 h + 2 days for every stored (kind 1059) type (D2; presence is the S5.0 exception),
  verified on the built event.
- S1.8 Before any signature check or decryption, refuse wraps whose content exceeds the
  NIP-44 v2 maximum payload (87,472 base64 characters) or whose outer tags are not the
  expected `p` (+ optional `expiration`) shape. The decrypted seal must be kind 13 and
  signed by the rumor's author.
- S1.6 One `LocalRelay` round trip: publish a wrap, fetch it by `#p`, open and accept it.
- S1.7 `cargo test -p nosblox-social`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --check` pass; existing tests unchanged and passing.

### S2 — Signaling service: send, subscribe, store
- S2.1 `SignalService` (or `SocialService` signal methods) sends typed messages to a
  contact's inbox relays (their kind 10050 if known, else their NIP-65 read relays,
  else ours), records accepted/rejected relays, never sends to non-contacts.
- S2.2 Subscribes to kind 1059 `#p`=self since `now − 2 days − 24 h`; accepted messages
  land in `signal-state.json` (atomic write, bounded, restart-safe); rejected ones are
  counted, not stored. Replay ids persist there and are evicted by message expiry, not
  first-in-first-out, so a replayed wrap is refused after a restart or a presence burst.
- S2.2a Transport bounds (from review): the signaling client sets relay limits before the
  SDK buffers anything (kind 1059 events ≤ 100,000 bytes and ≤ 4 tags; relay messages
  ≤ 128 KiB) and each sync has an aggregate byte budget across relays. Each relay is paged
  newest-first with `until` until a page brings no new event ids or the window start is
  reached, so a relay's own result cap (500 on nostr-sdk's LocalRelay) cannot hide an older
  message. There is no stored cursor: every sync rescans the whole window, so an event lost
  to an SDK channel lag is found on the next sync. The report says per relay whether the
  scan was complete; a same-timestamp bucket larger than a page, the byte budget or the
  event cap makes it incomplete (`truncated: true`), never silently complete.
- S2.2b Honest accounting (after review wave 2): a relay has *answered* only when it sent
  EOSE; deliveries without EOSE are partial and, if no relay answered, the sync fails with
  state unchanged. The report never claims a scan was complete: it gives per relay `eose`,
  pages, events, bytes and `stoppedBy` (byte budget, event cap, stalled page — a non-empty
  page that brings no new ids, whatever its size). SDK event limits allow up to 16 tags so
  malformed wraps reach the inbox and are counted as rejections rather than silently
  dropped; byte limits stay as in S2.2a.
- Residual risks accepted on 2026-10-09 (coordinator, reversible; re-checked in S8.1):
  (R1) the SDK's default WebSocket transport assembles messages up to 64 MiB before its
  own limits apply, per relay and transiently — the same exposure as the M2 social client;
  hardening item H1 replaces the transport with one that bounds frames and messages (ADR
  0009; done: 1 MiB per message for signaling, 2 MiB for social). (R4, from H1) A message
  above that limit ends the connection, so one oversized event addressed to the player on a
  relay that stores such events makes that relay unusable for the inbox until the relay
  drops the event (an event without expiration can stay indefinitely); other inbox relays
  still deliver. (R2) Anyone who can
  write to a public inbox relay can flood it so that one relay hides older messages; no
  client can prove a relay delivered everything. Mitigations: several inbox relays, private
  relays (S7), and full-window rescans on every sync.
- S2.3 Two-identity `LocalRelay` test: A invites B, B receives within a bounded time;
  restart B and the invite is still listed once.
- S2.4 Read-only (watch) identities can receive nothing (no key) and send nothing,
  with a clear error.

### S3 — Invite and session flow (state machine)
- S3.1 States: invited → accepted/declined → session-sent → joined/expired/revoked;
  illegal transitions rejected.
- S3.2 The host sends `session` only after a valid `invite-response accept=true` from
  that invitee for that invite; never before; never to others.
- S3.3 Revoke and expiry make an invite unjoinable on the invitee side.
- S3.4 Compatibility lock: a descriptor whose package id/version/sha256 does not match
  the invitee's installed package yields "update/install required", never a launch.
  For `port-lobby` (D8) the desktop and CLI add runtime rev, prepared digest, local
  verify and protocol checks (`ports-m4.md` Slice 2, SD7).
- S3.5 Integration (S3b): the book persists in `signal-state.json` and is validated on
  load like live data (ids, limits, descriptors, package consistency, state/field
  agreement; else `SIGNAL_STATE_CORRUPT`, bytes untouched). Flow messages are sent only by
  the invite operations, to the book entry's counterparty, and state commits only after a
  relay accepted; the public raw `send` carries presence only. A sync applies messages in
  (sentAt, type: invite < response < session < revoke, id) order. A revoke for an invite
  not yet received is kept, bounded and bound to its sender, until the maximum invite
  lifetime has passed, so a later-arriving invite starts out revoked.
- S3.6 Residual risk R3 (accepted): the relay accepts before the local save, so a crash
  or save failure in between leaves the counterparty ahead (for example the host sees the
  guest's accept while the guest still shows Pending). Every such split fails closed:
  no session details reach anyone who has not accepted. S8.1 re-checks.

Amendment (Emma, 2026-11-30, "Yes, build step 3"): `session-lifecycle.md` SL2 makes the
received state `Joined` non-final while its session lives, so one accepted invite can be
joined again and a host's revoke also ends it. No wire change; the stored `joined` state
gains the session's end time (an older build refuses such a file, as for D8).

### S4 — Desktop integration (Tauri commands + UI)
- S4.1 Tauri commands mirror S2/S3 (send invite, respond, revoke, list invites,
  presence on/off, get presence); secrets and keys never cross IPC.
- S4.2 The real app replaces the mock invite dialog and incoming-invite card with
  real data; presence dots appear only for fresh presence, otherwise `unknown`.
- S4.3 Accepting an invite leads to the existing package screen; joining requires the
  existing install/launch confirmations; no new launch path.
- S4.4 UI tests for every state; `npm test`, typecheck, lint, build; Tauri crate
  `cargo test`/clippy/fmt.

### S5 — Presence (private)
- S5.0 Presence travels in ephemeral gift wraps (kind 21059: same seal and rumor, relays do
  not store it) to live subscribers only, never in stored kind 1059 wraps, so the stored
  inbox that every sync rescans holds only invites, responses, sessions and revokes.
- S5.1 Off by default. Presence goes only to friends the player picks ("share my status
  with"), at most 64, chosen from the follow list; nobody is picked by default. Fan-out to a
  whole follow list (often hundreds) would be heavy and would tell everyone followed when the
  player is online. Turning it on sends `presence` to the picked friends and refreshes every
  4 min; turning it off, or unpicking a friend, sends `offline` to them once. Unfollowing a
  friend unpicks them. Received presence is accepted only from followed contacts and is kept
  in memory only (never written to disk).
- S5.2 Received presence older than its `expiresAt` reads as `unknown`. When two statuses from
  one contact carry the same `sentAt`, `offline` wins; otherwise the later `sentAt`, then the
  higher id. Incoming signaling traffic is rate limited per relay connection in the transport
  (the socket is not read faster than the limit), so a flooding relay cannot force unbounded
  signature checks; presence also has its own per-sender and per-second limits.
- S5.3 "Playing" is set from the supervised session state, not from the webview.

### S6 — Connectivity (`crates/nosblox-connect`)
- S6.1 Candidate gathering: the primary LAN address per IP family, found by a UDP routing
  lookup that sends no packets (no public-IP lookup service; other interfaces are not listed),
  and the game-provided link where the package declares one (SkyCraft: the link the
  player pastes or the game shows; never scraped from game memory).
- S6.2 Reachability check from the guest: TCP connect with timeout to an `address`
  candidate, reporting reachable/unreachable without sending game bytes.
- S6.3 Fixture tests with loopback listeners; no external hosts.
- S6.4 Manual: two Windows PCs on one LAN join SkyCraft through an invite (Emma).
- S6.5 Manual WAN matrix using the game's own link (Emma); D4 (no tunnel helper) revisited only if it shows need.

### S7 — Private relays
- S7.1 Relay entries may be marked `private: true`. Private entries are stored locally
  (`StoredSocial.private_relays`, separate from the published list), are always part of
  the relays in use, and are never published in kind 10002. Saving a list publishes kind
  10002 from the non-private entries only (which must then include a read and a write
  relay); a list with no non-private entries publishes nothing and switches the account
  to **private-only mode** (`StoredSocial.private_only`): the relays in use are exactly
  the private relays, no published list, local list, default or discovery relay is
  contacted for reads or publishes, and a kind 10002 fetched later does not change that.
  Saving a list that has non-private entries leaves private-only mode. The privacy
  settings (private relays and private-only mode) live in their own file,
  `relay-privacy.json`, written atomically and loaded strictly: if it is unreadable the
  social service refuses to start (fail closed) instead of falling back to public relays;
  a quarantined or damaged `social-snapshot.json` never changes them. No owner event (kind 0
  profile, kind 3 follow list, kind 10002 relay list) is published to a non-private relay
  while anything it carries forward (content, unknown JSON fields, tags) mentions a private
  relay — compared as text and, for IP literals, as parsed addresses, so other spellings of
  the same IP (expanded or compressed IPv6, mapped forms) are caught. A private relay whose
  host is also the host of a public relay the event is sent to is matched by its full URL
  only, since that host is already public (two relays on one machine, one marked public). The operation fails
  with its own error code `PRIVATE_RELAY_MENTIONED` and a plain explanation; nothing is
  rewritten silently. After any failed save the client's relay pool is restored to the
  previous state. Privacy fields in snapshots written by the unreleased intermediate commit
  7d77f6a are not migrated: that build never shipped. (S7.1a.)
  The signer's relays are an explicit, separate NIP-46 connection (the nostr-connect client's own pool) used only for signing requests; private-only mode does not block them, and social and signaling traffic never goes to signer relays because of this.
- S7.1b Signaling and private relays. A friend's private relays are never published, so
  "shared" means a private relay both people added themselves (for example the LAN relay).
  The signaling service is in private-only mode exactly when every relay it is given is
  private: it then contacts only those relays (no recipient kind 10050/10002 lookup, no
  discovery relay, not even a connection), sends to them and reads its inbox from them;
  a friend receives only through a private relay they also use, and the desktop says so.
  Outside private-only mode, sends go to the recipient's inbox relays (S2 order) plus the
  owner's private write relays, and the inbox is read from all read relays including
  private ones. Switching between the modes takes effect before the next operation.
- S7.2 NIP-42 AUTH answered with the owner's key only for relays the user added, tested
  against an AUTH-requiring `LocalRelay`. Answering AUTH tells that relay who the player
  is, so it is never answered for default or discovery relays, or for a recipient's inbox
  relays contacted for one send; those see only the ephemeral gift-wrap keys. Remote-signer
  identities do not answer AUTH for now (every connection would need a signer approval);
  watch-only identities cannot. A relay that requires AUTH and is not answered reports a
  plain "this relay requires sign-in" failure for that relay only.
- S7.2a Sign-in for signaling and presence (S8.1 follow-up, 2026-11-19; review findings
  A1/B2, A6/B4, B5). An **own relay** is a relay URL that is in the player's own relay
  list at that moment: the published or saved list in use plus the private relays
  (`SocialService::own_relays`). Default and discovery relays are never own. URLs are
  compared after the normal relay URL parsing only (scheme and host case, default port,
  root `/`). Another path, path case, trailing slash after a path, port or host spelling
  (`localhost` for `127.0.0.1`) is another relay and is not own.
  1. Reading. The signaling client answers AUTH only on an own relay, with a local key,
     and only after a request there (inbox read, presence subscription) was refused with
     `auth-required`. The desktop names the own relays to signaling when it starts and
     after every social change (sync, follow, unfollow, profile update, relay save),
     before any other work of that change. A status refresh in flight is stopped before
     the social call starts, so no status send runs under the old list. Accepted gap: the
     signaling service's own presence task can still sign in on a relay that left the
     list in the short time between the social commit and the new list reaching
     signaling; the relay was own until that change.
  2. Sending. A gift wrap for a friend travels on a connection that carries the player's
     AUTH only when the relay is one of the player's private write relays (D5, S7.1b).
     Every other relay gets the wrap without sign-in: the friend's inbox relays, and the
     player's public write relays when they are the fallback. No relay is signed in to
     because a friend uses it.
  3. One URL in both roles. When a relay the wrap goes to is also an own relay (and not a
     private write relay), the wrap goes over a second connection that never answers AUTH,
     even while the first one is signed in for reading. If the relay needs sign-in to
     accept the wrap, it fails alone with `RELAY_AUTH_REQUIRED`. Reason: signing in on the
     sending connection would prove to that relay who sent the wrap to whom, which the
     gift wrap hides (D1; review finding A1). The first default, "sign in because the
     relay already knows the player", was dropped for that reason. The relay can still
     guess from the IP address, like any relay.
  4. Presence. A presence subscription that a relay closes with `auth-required` signs in
     under rule 1, once per connection, and then subscribes again once on that relay. A
     relay that still refuses, or is not own, is reported for that relay only
     (`RELAY_AUTH_REFUSED`, `RELAY_AUTH_REQUIRED`); the other relays keep presence live.
     "Once per connection" counts AUTH written: an attempt that wrote none (the relay
     refused before sending a challenge) does not use it up, so a later refusal on that
     connection may still sign in once.
  5. Role change. A connection opened while its relay was not own never carries AUTH,
     whatever the relay becomes later. When a relay becomes own, its existing connections
     are closed and a new one is opened, so sign-in does not join earlier requests (for
     example discovery lookups) to the player. When a relay stops being own, its signed-in
     connections are closed as before and no AUTH is written for it again.
  6. Not changed: the lookup of a friend's relay lists still runs on the reading
     connection of own read relays and discovery relays. An own relay the app signed in
     to can therefore see which friends' lists are asked for; the follow list is public
     (kind 3).
- S7.2b Clock floor and mention guard (S8.1 follow-ups F3 and P5, coordinator default on
  Emma's 2026-11-19 goal). F3: a sync whose wall clock is more than the allowed skew
  behind the saved signaling floor is refused with `SIGNAL_CLOCK_BEHIND`, naming both
  times, and changes nothing (before, it silently returned nothing). A confirmed reset
  (`reset_clock_floor`, desktop command with `confirmed: true`; no button yet) lowers
  only a floor that is ahead of the clock, refuses while another signaling write runs,
  and keeps the stored replay entries and terminal invite states, so an event already
  accepted is still refused. P5: the guard reads 1- to 3-part all-decimal forms
  (`10.15`, `167772161`) as an address only in host position (after `//` or `@`, or
  before `:port`), so text such as "macOS 10.15" is no longer taken for a private relay.
- S7.3 D5 as decided: `validate_relay_url` keeps its rules; a new entry-level check accepts
  `ws://` exactly for RFC1918/link-local IP literals (no zone ids) when the entry is
  `private: true` and carries `plaintextConfirmed: true`; every boundary address (first/last
  in and just outside each range, DNS names, CGNAT, ULA, public) has a test; the UI shows the
  warning and requires the confirmation before saving such a relay.

### Relay budget (2026-11-30, LX7)
Emma's relay (Netstr) limits REQs to 60 a minute per client IP, so every app behind one home network shares that budget; three apps polling every few seconds exceeded it and showed random "Couldn't reach any relay". One app sends at most about 2 REQs a minute per relay in steady state. Background inbox checks keep one kind-1059 subscription per read relay (`since` = start minus 2 days plus skew, limit 200). It only wakes the full-window scan: on a wake (at most 4 a minute), while a relay is not live (at most every 30 s), and every 5 min ±20%. A CLOSED or OK with `rate-limited:` is RELAY_RATE_LIMITED ("Your relay is busy right now; nosblox will retry."). Background work backs off per relay (10 s doubling, 120 s cap, ±25%) and sends that relay nothing meanwhile; it reports the error only after 3 min without a good scan and with no live subscription. Sync retries at about 2, 5 and 9 s. A send retries the same wrap twice, and once after reconnecting when it got no answer. A relay that answers `restricted:`/`blocked:` is RELAY_RESTRICTED, not unreachable.

### S8 — Production acceptance
- S8.1 Independent review of S1–S7 (auth/key handling is high risk: one Codex and one
  Claude reviewer, finite budget of 2 waves).
- S8.2 Two Windows machines, separate npubs, live relays: invite → accept → descriptor
  → join SkyCraft through the game's own networking (Emma, guide 05).
- S8.3 README/report record exact tested versions and what remains untested.

## Production-quality track (desktop)

- P1 `ui/polish` (crash screens, toast tones, library art, real title) — review and merge.
- P2 Refresh `apps/desktop/docs/screenshots` after S4 lands.
- P3 Real-app Windows check of the window title and crash screen (Emma, with S8.2).


## Internet controller negotiation: isolated routing slice

The launcher-side `signal::InternetRoute` reuses NIP-59 with a separate private inner rumor kind (7471). It is not an ordinary invite or `port-lobby` session descriptor. The regular invite decoder ignores it, so it cannot overwrite legacy TCP join state or persist in the ordinary invite inbox. The envelope is addressed to exactly one recipient. Its strictly typed version-1 fields are `inviteId`, `session`, `slot`, `expiresAt`, `guestSigner`, `role`, and `sealed` (plus `v`). Only the BO2 controller's opaque hex ciphertext may appear in `sealed`; no plaintext SDP, seat key, or ICE credential is a protocol field.

The guest signs the offer and the host signs the answer. The route requires the exact accepted invite and peer pair, package, caller-supplied private seat assignment, matching nonce domain inputs (session, slot, expiry and guest signer), and expiry no more than 900 seconds from assignment. A consumed in-memory route rejects replay until discarded. Controller wiring must keep one route per seat and dispose of it on cancellation, revoke or expiry. The relay APIs check the current follow allowlist and accepted invite before network access. An envelope over the existing 8 KiB serialized message limit is refused rather than truncated.

The opt-in `SignalService::publish_internet_frame` and `fetch_internet_frame` operations require a named, already-configured private relay with both read and write enabled. They reuse existing authorization, timeout and fetch bounds, but bypass discovery, background subscriptions and durable sent/inbox stores. A receive is one bounded recipient-addressed fetch, not a new polling service. An incomplete result without a matching frame reports a retryable relay error. The regular TCP/default path does not call these methods.

The proof exchanged an offer and answer with two generated identities and a real local WebSocket relay; the persistent invitation snapshots stayed byte-identical. It does not establish public relay compatibility, account login on a real device, seat or TURN provisioning, controller launch, or a live BO2 game.

### Next slice: provisioning and private child pipe

Reference: BO2Rust Internet contract at commit `449aafd4333385e55a426dd8a3741585594f0da1` (`docs/designs/nosnet-internet.md`). Treat this as a gated design, not a claim that the launcher starts an internet match.

1. **Provision before launch.** A separate private NIP-59 inner kind (7472) now seals and opens one typed seat grant. The host generates a fresh 32-byte key from the existing OS-backed random source. The guest verifies the exact accepted invite, package, signer, session, seat and expiry against its pending assignment. Each in-memory route issues/consumes a grant once; the ordinary invitation decoder and offer/answer frames do not accept it. The retained key string is zeroized on drop and has no serialization or debug implementation. Local signing/decryption keys are required; NIP-46/watch-only does not qualify. Generated identities now also exercise the grant’s publish and fetch through one named, existing private loopback relay, using the same read/write, current-contact and accepted-invite gates as offer/answer. Only NIP-59 ciphertext reaches the relay. The key is not written to local signal state. An ambiguous publish consumes that issuance attempt: abandon the seat rather than generating another key for it. An initial guest assignment now comes from this authenticated grant only: the guest selects a known, live accepted invite and matching package; the original host supplies the bounded session, seat and deadline. The opt-in named relay and current-contact checks still run before fetching. A bounded volatile claim on both services prevents a second or changed assignment for the same invite while the service lives. After restart the claim does not survive; the launcher must require a fresh invite rather than silently resume an older assignment. The remaining launcher integration must own the pending lifecycle and feed the accepted volatile key only into the private controller pipe. Use an approved short-lived TURN source and the existing private admission-code file; nothing goes in argv, localStorage, records, or preview.
2. **Keep supervision.** The existing core launches with explicit role files for stdio, an allowlisted environment, and Windows job/inherited-handle or Unix process-group ownership. Add anonymous child input/output only to the verified `private-stdio-v1` BO2 authority and invited frontend roles, retaining existing ownership and cancellation. Drain stdout throughout the child lifetime; treat the exact controller markers as private, parse only the bounded expected record, and never send those records through normal log redirection. Unknown game output must not be treated as signaling. Keep normal stderr policy and sanitize error reports.
3. **Drive the existing wire.** Authority: send bootstrap JSON, wait for `INTERNET_CONTROL_READY`, then send the verified guest sealed offer with local seat metadata; read `INTERNET_ANSWER`. Guest: send bootstrap JSON, read `INTERNET_OFFER`, route it through the accepted invitation, and return only the verified answer JSON without the stdout prefix. On cancel, revoke, child exit, timeout, or mismatch, close the owned pipe and dispose of the route/seat; do not fall back silently to LAN. Continue to let BO2 perform its real join-code, build/baseline, and lobby-admission checks.
4. **Measure before claiming compatibility.** BO2 accepts up to 256 KiB of SDP before hex encoding; NosBlox's existing NIP-59 body is capped at 8 KiB serialized. Start with the supported minimal ICE/TURN configuration on the two isolated controllers and measure actual sealed offer and answer size in bytes without logging their content. Refuse oversized payloads before publication; never truncate, widen the general envelope, or weaken authentication. If real frames exceed the cap, require a separate transport decision rather than silently changing the current wire.

The bounded core stdio codec recognizes only the verified BO2 markers and matching seat frames, emits the exact guest answer record, and exposes no raw output or parse details to logs. An opt-in handoff creates anonymous child input/output compatible with the existing supervisor stdio interface and provides a bounded parent reply queue. A Mac fixture launched only a harmless supervised dummy child, consumed READY without exposing ordinary child output, then timed out, closed the pipe, terminated and reaped it. The standalone opt-in authority handoff now accepts only an explicit short-lived trusted ICE configuration and a live-seat callback. The controller JSON is provided only through anonymous stdin, before bounded READY; no key is provisioned here. The existing Mac Job fixture verified startup, revocation, timeout and reaping. The eventual production supervisor must continue polling the lease when idle. The actual port roles do not use this adapter yet. The next verifiable boundary is READY → OFFER → ANSWER → typed guest input across those owned pipes and two generated identities sharing the same synthetic seat. No firewall changes, user identity, actual game, or public listener is needed to verify that boundary. An actual public-internet match is a later gate, after real provisioning and packaged Windows/macOS launch are working.
