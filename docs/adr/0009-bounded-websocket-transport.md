# ADR 0009: Bounded WebSocket transport for the Nostr clients

Status: proposed for the size limits (H1, residual risk R1 in
docs/design/multiplayer-m3.md); the connection policy wrapper below is accepted.
Date: 2026-10-09. Research: read-only Codex session 01a120ed (source inspection of
the locked crates; nothing built or run). The size limits become accepted when H1
lands with its tests.

## Already in place: connection policy wrapper (S7.1b)

Both Nostr clients use `PolicyTransport` (crates/nosblox-social/src/transport.rs),
installed with `ClientBuilder::websocket_transport`. It wraps
`DefaultWebsocketTransport`, refuses any relay URL outside the service's current
allowed set before and after connecting, cancels in-flight attempts when the set
narrows, and closes established connections to relays that leave the set. This
keeps private-only mode true at the connection level, whatever the SDK pool's
workers do. To wrap the sink and stream it needs two direct dependencies, both
already in Cargo.lock as transitive dependencies of nostr-sdk (no new package):
`futures =0.3.34` (the `Sink`/`Stream` traits) and `async-wsocket =0.17.0` (the
SDK's message type). The H1 size limits below build on the same wrapper.

## Problem

The social and signaling clients use nostr-sdk 0.45.4's default WebSocket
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
| Signaling | 131,072 B | 131,072 B | 16,384 B |
| Social | 2,097,152 B | 2,097,152 B | 16,384 B |

Signaling: 128 KiB covers a 100 KB kind-1059 event plus the relay envelope.
Social: contact lists may be 1 MiB (social-m2.md), so 2 MiB leaves room for the
envelope and JSON escaping. Existing event, tag and per-sync byte limits stay.

Behaviour kept unchanged: rustls with webpki roots (connector `None`), normal
server-name validation, unauthenticated SOCKS5 proxy support, ping support, and
explicit sink error mapping (nostr-sdk avoids `sink_map_err`).

## Dependencies

Four crates already in Cargo.lock (transitive today) become direct dependencies
of nosblox-social at the locked versions, with `=` pins: async-wsocket 0.17.0
(the SDK's message type), tokio-tungstenite 0.28.0 (`default-features = false`;
`handshake`, `stream`, `rustls-tls-webpki-roots`), tokio-happy-eyeballs 0.1.0
(the default's TCP connect strategy) and tokio-socks 0.5.3 (the default's proxy
path). No new package enters the lock file. The alternative with only two new
direct edges would have to refuse proxies outright; it must never silently
connect directly.

## Limits of this decision

- The frame cap is checked from the frame header before the payload is read, and
  a fragmented message is checked before each fragment is appended. The fragment
  that crosses the limit is itself buffered (at most one frame), so memory per
  connection is bounded by frame plus message limit, not by the message limit.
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
  trips, reconnection and ping still work. Proxy and Windows TLS behaviour are
  checked on Windows before acceptance.
