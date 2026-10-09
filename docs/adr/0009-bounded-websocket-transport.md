# ADR 0009: Bounded WebSocket transport for the Nostr clients

Status: accepted (H1, residual risk R1 in docs/design/multiplayer-m3.md) for the
native size limits and the connection policy wrapper. Verified on macOS outside the
sandbox on 2026-10-09: loopback tests for header-only frames, unfinished fragments,
exact-limit and limit + 1 messages for both clients (they fail with the limits
removed), the full nosblox-social suite (384 tests) and the R4 relay test. Windows
TLS and SOCKS5 runtime behaviour are checked in Windows acceptance (S8.2), not here.
Date: 2026-10-09. Prior research: read-only Codex session 01a120ed. Implementation:
Codex 01a121c0 (H1 worktree); limits revised by the coordinator (below).

## Already in place: connection policy wrapper (S7.1b)

Both Nostr clients use `PolicyTransport` (crates/nosblox-social/src/transport.rs),
installed with `ClientBuilder::websocket_transport`. It now wraps the bounded
native connector described below (previously `DefaultWebsocketTransport`), and
refuses any relay URL outside the service's current
allowed set before and after connecting, cancels in-flight attempts when the set
narrows, and closes established connections to relays that leave the set. This
keeps private-only mode true at the connection level, whatever the SDK pool's
workers do. To wrap the sink and stream it needs two direct dependencies, both
already in Cargo.lock as transitive dependencies of nostr-sdk (no new package):
`futures =0.3.34` (the `Sink`/`Stream` traits) and `async-wsocket =0.17.0` (the
SDK's message type). The H1 size limits below build on the same wrapper.

## Problem

Before H1, the social and signaling clients used nostr-sdk 0.45.4's default WebSocket
transport. It connects through async-wsocket 0.17.0, which calls
tokio-tungstenite 0.28.0 without a WebSocket configuration, so tungstenite's
defaults apply: 64 MiB per message, 16 MiB per frame. nostr-sdk checks event
size only after a whole text message has been assembled and parsed. A hostile
relay can therefore make the app buffer up to 64 MiB per message before any
nosblox limit runs. Neither `RelayOptions` nor async-wsocket's client connector
exposes these limits.

## Decision

Install our own `WebSocketTransport` on both clients with
`ClientBuilder::websocket_transport`. It opens the TCP connection the same way
the default does, then calls `tokio_tungstenite::client_async_tls_with_config`
with an explicit `WebSocketConfig`:

| Client | max frame | max message | read buffer |
|---|---:|---:|---:|
| Signaling | 1,048,576 B | 1,048,576 B | 16,384 B |
| Social | 2,097,152 B | 2,097,152 B | 16,384 B |

Signaling: 1 MiB. A tungstenite capacity error is fatal for the connection, so a
message above the limit ends that relay's connection on every sync. Anyone can
publish a gift wrap addressed to the player; with the first proposal (128 KiB) one
such event on a permissive relay would have blocked that inbox relay permanently.
1 MiB keeps memory bounded per connection while most relays already refuse events
far smaller than that (common defaults are 64–128 KiB). The SDK still refuses
kind-1059 events above 100 KB individually without ending the scan. Residual risk
R4 (multiplayer-m3.md) records what remains.
Social: contact lists may be 1 MiB (social-m2.md), so 2 MiB leaves room for the
envelope and JSON escaping. Existing event, tag and per-sync byte limits stay.

Writes are bounded as well: `max_write_buffer_size` = message limit + 64 KiB, which
holds the largest outgoing message (a 1 MiB contact list). Review 01a121d9 asked
for this against a relay that floods pings while never reading; on this stack
tokio-tungstenite already stops reading while its write side is blocked (a
loopback test holds about 1,300 pongs either way), so the cap is a second bound.

Behaviour kept unchanged: rustls with webpki roots (connector `None`), normal
server-name validation, unauthenticated SOCKS5 proxy support, ping support, and
explicit sink error mapping (nostr-sdk avoids `sink_map_err`).

`TransportLimits::Signaling` and `TransportLimits::Social` select fixed receive
caps; both service constructors pass their choice explicitly. The connector uses
`tokio-happy-eyeballs` directly without a proxy. With a proxy it passes the
destination host/port to `tokio-socks`, without local destination DNS resolution
or a direct-connect fallback. Both paths use the original relay URL for the TLS
handshake and send the locked SDK's `User-Agent: nostr-sdk/0.45.4`. The TLS future
is boxed, preserving async-wsocket's Windows stack-overflow precaution.

Incoming and outgoing SDK message variants are converted explicitly. The
incoming conversion uses async-wsocket's public close-frame conversion; its
message conversion is private. Unexpected raw `Frame` values return a transport
error, rather than using upstream's `unreachable!()`. Sink readiness, send,
flush and close map errors individually through `nostr_sdk::error::Error::transport`.
The existing policy admission, revocation and incoming token bucket are preserved.

## Dependencies

Three crates already in both Cargo.lock files become direct dependencies
of nosblox-social at the locked versions, with `=` pins:
tokio-tungstenite 0.28.0 (`default-features = false`;
`handshake`, `stream`, `rustls-tls-webpki-roots`), tokio-happy-eyeballs 0.1.0
(the default's TCP connect strategy) and tokio-socks 0.5.3 (the default's proxy
path). async-wsocket 0.17.0 (the SDK's message type) was already a direct
dependency for the wrapper. No feature adjustment was needed: the exact authorized
`handshake`, `stream`, `rustls-tls-webpki-roots` set compiles. Tungstenite is used
through `tokio_tungstenite::tungstenite`, without a separate dependency.

Both root and desktop lock diffs add only `tokio-happy-eyeballs`, `tokio-socks`
and `tokio-tungstenite` to nosblox-social's dependency list. No package, version,
checksum or other edge changed. The root edges were added explicitly; the desktop
edges were resolved by `cargo build --tests --offline`, then built locked.
The alternative with only two new
direct edges would have to refuse proxies outright; it must never silently
connect directly.

## Limits of this decision

- The frame cap is checked from the frame header before the payload is read, and
  a fragmented message is checked before each fragment is appended. The fragment
  that crosses the limit is itself buffered (at most one frame). Protocol payload
  assembly is therefore bounded by frame plus message cap, rather than just the
  message cap. This is not a strict resident-memory ceiling: allocation capacity,
  read buffers, copying a completed message into the SDK's type and SDK queues
  also consume memory.
- Transport limits count raw bytes; a padded or heavily escaped event can be
  refused even if its normalized form would fit. That is acceptable.
- Not covered: browser/WASM WebSockets (not used).

## Required tests

- Header-only frame: the server sends a text-frame header announcing limit + 1
  bytes and no payload; the client fails promptly with a capacity error (the
  default transport would wait for the payload).
- Unfinished fragments: non-final fragments totalling the limit, then one more
  byte; the client fails before any final fragment (text and binary).
- Exact-limit messages pass; limit + 1 fails; normal social and signaling round
  trips and ping still work. Proxy and Windows TLS behaviour must be checked on
  Windows before platform runtime acceptance. (Reconnect after a same-port relay
  restart is nostr-sdk pool behaviour: it failed identically with
  `DefaultWebsocketTransport`, so it is not asserted here.)

## H1 verification (2026-10-09, macOS, outside the sandbox)

- `tests/transport_limits.rs` (32 tests): header-only frames, unfinished text and
  binary fragments, exact-limit and limit + 1 messages for both clients' limits
  over loopback raw servers; user agent, ping/pong and close; SDK round trips
  through `PolicyTransport`. With the size limits removed, the 7 header-only and
  unfinished-fragment tests fail (mutation check).
- `tests/signal_service.rs`: the SDK's 100 KB wrap limit still refuses a 512 KiB
  wrap without ending the scan; `message_above_transport_limit_fails_only_that_relay`
  shows R4: a message above 1 MiB ends that relay's connection while another inbox
  relay still delivers the invite.
- Ping flood with a blocked reader: pongs held stay below the write cap for both
  clients (`*_ping_flood_with_blocked_reader_is_bounded`).
- Full nosblox-social suite: 386 passed; clippy `-D warnings` and fmt clean.
- Lock files: Cargo.lock and apps/desktop/src-tauri/Cargo.lock gain only the edges
  to tokio-tungstenite, tokio-happy-eyeballs and tokio-socks (already locked).
- Not verified here: SOCKS5 proxying and Windows TLS at runtime (S8.2).
