# Diagnostics (Emma, 2026-11-30)

Emma: "Implement comprehensive diagnostic instrumentation now … Use consistent
timestamps and correlation IDs across all three machines so we can trace an
invitation or multiplayer operation from initiation to completion and pinpoint
exactly where it fails. Make diagnostics persistent, configurable, and sufficiently
detailed without exposing private keys, credentials, or sensitive message contents."

This spec is the contract for every component. A new feature in the multiplayer path
adds its events here and in code in the same change.

## 1. Format and storage

- JSON Lines, one record per line, written by the `nosblox-diag` crate
  (`crates/nosblox-diag`). Files: `<diag dir>/<component>.jsonl`, rotated at 32 MB to
  `<component>.1.jsonl` … `.5.jsonl`.
- `<diag dir>` = `NOSBLOX_DIAG_DIR` if set (absolute), else `<data dir>/diagnostics`
  (Windows `%LOCALAPPDATA%\nosblox\diagnostics`, macOS
  `~/Library/Application Support/nosblox/diagnostics`). Tests always point the data
  dir (and so the diag dir) at a temp folder.
- Components: `desktop` (Tauri backend, incl. UI records it forwards), `social`
  (nosblox-social, inside the desktop process), `cli` (each CLI run), `session-host`
  (the CLI process that supervises a port session). BO2Rust writes `DIAG` lines to
  stderr (section 5), which the session already captures in
  `ports/<pkg>/sessions/<id>/logs/*.stderr.log`; `nosblox diag export` merges them.
- Envelope (set by the crate, never by callers):
  `ts` UTC `YYYY-MM-DDTHH:MM:SS.mmmZ`, `host` machine label, `comp`, `pid`, `seq`
  (per process), `lvl`, `ev`, optional `corr`, optional `op`.
- Machine label: `NOSBLOX_DIAG_HOST`, else `<diag dir>/config.json` `"host"`, else the
  OS host name. The three test machines are labelled `PC-1`, `Mac-8GB`, `Mac-24GB`
  through `config.json`.
- Clocks: all machines use network time; records carry wall time only. A trace merge
  sorts by `ts`; `seq` orders records of one process.

## 2. Configuration

- Level threshold: `NOSBLOX_DIAG` (`off`, `error`, `warn`, `info`, `debug`, `trace`),
  else `config.json` `"level"`, else `info`. Changing `config.json` takes effect at the
  next start of that process.
- `info`: every state change and decision of the multiplayer path (one line per
  invite, message, sync summary, session step, UI action). `debug`: per-event detail
  (each fetched wrap's outcome, each relay REQ/EOSE/CLOSED/OK, process inventory).
  `trace`: wire-level detail (each relay message received, timings of every look).
- The development machines run at `debug`.

## 3. Correlation

| Thing | Field | Value |
|---|---|---|
| Invitation and everything caused by it (accept, details, join, switch, lobby admission) | `corr` | the invite ID (32 hex), known to host and guest |
| A signaling message | `msg` | its message ID; `wrap` = gift-wrap event ID (first 16 hex) |
| A port session | `session` | the session ID; `corr` when no invite is involved |
| A lobby switch | `switch_seq` | the control command's seq; `trace` = the invite ID or op sent in the command |
| A local operation | `op` | `nosblox_diag::new_id("ui")`, `("cli")`, `("sync")`, … |
| A relay subscription | `sub` | the REQ subscription ID |
| A person | `key` | `nosblox_diag::key(pubkey)` (first 16 hex chars; public data) plus `name` when known |

The UI makes an `op` for each user action and passes it to the backend command (the
multiplayer commands take an optional `diagOp`); the backend logs with that `op` and
passes `NOSBLOX_DIAG_OP` to the CLI it starts, which logs it as `op`.

## 4. Event catalogue (nosblox)

Every event below exists; fields listed are the minimum. Errors carry `code` (the
stable error code) and `error` (`nosblox_diag::text`). Durations are `ms`.

### 4.1 Process and build
- `app.start` (desktop, cli, session-host): `version`, `exe`, `exe_size`, `exe_mtime`,
  `exe_sha256` (desktop and session-host only), `data_dir`, `diag_dir`, `os`, `args`
  (CLI: subcommand and flags only, values of secret flags dropped).
- `app.exit`: `code`, `ms`.
- `proc.inventory` (desktop, debug, every 60 s and after each port action): every
  running `t6-*`, `nosblox` and `nosblox-desktop` process with pid, exe path, start
  time.
- `state.discrepancy` (warn): two sources disagree, e.g. the window says a session runs
  and `port-status` says none, a game pid changed while a switch was expected to keep
  it, the UI shows an invite the backend book lacks.

### 4.2 Relay (nosblox-social, every nostr client: social, signal, courier, signer)
- `relay.add` / `relay.remove`: `url`, `client` (`social`, `signal`, `courier`, …).
- `relay.status`: `url`, `client`, `status` (connecting, connected, disconnected,
  terminated, banned, sleeping).
- `relay.auth`: `url`, `client`, `step` (challenge, sent, ok, failed), `error`.
- `relay.req` (debug): `url`, `client`, `sub`, `filter` (kinds, counts of authors and
  `#p`, `since`, `until`, `limit`; keys shortened).
- `relay.eose` (debug): `url`, `sub`, `events`, `ms`.
- `relay.closed`: `url`, `sub`, `reason` (verbatim, e.g. `rate-limited: …`,
  `auth-required: …`, `restricted: …`).
- `relay.notice`: `url`, `text`.
- `relay.ok`: `url`, `event` (16 hex), `kind`, `accepted`, `reason`.
- `relay.event` (trace): `url`, `sub`, `event`, `kind`, `author`, `created_at`.
- `relay.fetch`: `purpose`, per relay `{url, answered, events, ms, error}`, `truncated`.
- `relay.publish`: `purpose`, `event`, `kind`, `accepted_by`, `rejected_by` with
  reasons, `ms`.
- `relay.backoff`: `url`, `code` (RELAY_RATE_LIMITED, RELAY_RESTRICTED), `seconds`,
  `strikes`.

### 4.3 Identity, friends, presence
- `identity.loaded`: `key`, `kind` (local, remote-signer, read-only), `ok`/`code`.
- `friends.sync`: `contacts` (count), `followers` (count), `mutual` (keys), `one_way`
  (keys we follow who do not follow back), `profiles_resolved`, `relays`
  (answered/failed), `ms`.
- `friends.follow` / `friends.unfollow`: `key`, `published` (relays).
- `friends.allowlist`: `count`, `keys` (debug), `changed` (+/- keys).
- `presence.send`: `state`, `to` (count), `relays`. `presence.received`: `key`,
  `state`, `age_s`. `presence.expired`: `key`.

### 4.4 Signaling inbox and messages
- `signal.send`: `type`, `msg`, `wrap`, `to` (key, name), `corr` (invite ID),
  `sent_at`, `expires_at` (RFC 3339), `relays` accepted/rejected with reasons,
  `inbox_source`.
- `signal.sync.start`: `op`, `purpose` (manual, check, live-wake, details-watch,
  before-join), `window_start`, `relays`.
- `signal.sync.event` (debug): `wrap`, `outcome` (`accepted` or the rejection code:
  SIGNAL_SENDER_NOT_ALLOWED, SIGNAL_DUPLICATE, SIGNAL_EXPIRED, SIGNAL_FUTURE_MESSAGE,
  SIGNAL_TTL_TOO_LONG, SIGNAL_RECIPIENT_MISMATCH, SIGNAL_REPLAY_CAPACITY, decrypt
  failure, …), `from` (key, name when the seal opened), `type`, `msg`, `corr`,
  `sent_at`, `expires_at`. Flow outcome: `flow` (`applied`, `noop` or refusal code).
- `signal.sync.done`: `op`, `accepted`, `rejected` (map), `flow_applied`,
  `flow_refused` (map), `answered`, `failed` (with errors), `truncated`, `ms`.
- `signal.live`: `url`, `step` (open, wake, closed, reopen), `sub`, `reason`.

### 4.5 Invitations
- `invite.send`: `corr` (invite ID), `to`, `package`, `sent_at`, `expires_at`, `relays`.
- `invite.received`: `corr`, `from`, `package`, `sent_at`, `expires_at`,
  `pending_from_same` (count of other pending invites from that sender for that
  package), `superseded` (IDs this one replaces).
- `invite.accept`, `invite.decline`, `invite.revoke` (both sides), `invite.expired`,
  `invite.joined`: `corr`, `from`/`to`, `age_s` (since `sent_at`), `op`.
- `invite.book` (debug, after each change): counts by state and direction.

### 4.6 Join details
- `details.generate` (host): `corr`, `to`, `address`, `protocol`, `rev`, `prepared`
  (16 hex), `session`. Never the join code.
- `details.send`: as `signal.send` plus `corr`.
- `details.received` (guest): `corr`, `from`, `address`, `rev`, `outcome` (ready, or a
  refusal code such as REV_MISMATCH, PREPARED_MISMATCH, INVITE_EXPIRED).
- `details.watch`: `look`, `waiting` (invite IDs), `error`, `next_s`.

### 4.7 Ports and sessions (desktop, CLI, session host)
- `port.action` (desktop): `action` (play, stop, test, join, switch-home,
  switch-leave, setup steps), `corr`, `op`, `result` (ok or code), `ms`.
- `cli.call` (desktop): `cmd` (subcommand), `args` (no secret values; stdin payloads
  as their byte count only), `exit`, `code`, `ms`, `stderr_head` (first line,
  `text`), `op`.
- `port.status` (desktop, debug, on change): session running/kind/address, window
  state (`own`, `remote`, `menu`), lobby open, active rev; `state.discrepancy` when the
  UI's last state and this differ.
- `session.plan`, `session.start`, `session.phase` (`phase`, `session`), `session.stop`.
- `session.process`: `role`, `pid`, `exe`, `step` (spawned, ready, exited), `exit`.
- `switch.cmd`: `session`, `switch_seq`, `op` (join, home, leave), `server`, `corr`.
- `switch.status`: `session`, `switch_seq`, `state`, `server`, `player`, `error`.
- `switch.current`: `session`, `state`, `server`, `player`, `last_seq`.
- `firewall.check` (Windows): `exe`, `stable`, `ok`/`code`.

### 4.8 UI (front end, forwarded by the `diag_ui` command into `desktop.jsonl`)
- `ui.nav`: `from`, `to`. `ui.action`: `name` (button), `op`, `context` (page,
  invite ID). `ui.toast`: `code`, `text`, `kind`. `ui.state` (debug, on change):
  port page phase and the status line shown. `ui.error`: uncaught errors.

## 5. BO2Rust (`DIAG` stderr lines)

BO2Rust prints `DIAG <json>` lines to stderr with `ts` (UTC ms), `comp`
(`bo2rust-client` or `bo2rust-server`), `ev`, `session` (the session folder name, from
`--connected`/`--ready` paths) and fields. `nosblox diag export` reads them from the
session logs and gives them `host` and `corr` (from `trace`).
- Client: `client.start`, `client.control.cmd` (`seq`, `op`, `server`, `trace`),
  `client.connect` (`server`, `step` start/ok/fail, `reason`, `ms`),
  `client.status` (`seq`, `state`, `error`), `client.current` (`state`, `server`,
  `player`), `client.disconnect` (`server`, `reason`), `client.return_home`
  (`reason`), `client.stall` (`ms`, `phase`), `client.match` (`step` start/end,
  `reason`), `client.exit` (`code`, `reason`).
- Server: `server.listen` (`addr`, `exe`), `server.conn` (`conn`, `peer`, `step`
  open/close, `reason`), `server.admit` (`conn`, `player`, `host_claim`),
  `server.reject` (`conn`, `code`), `server.lobby` (`phase`, `roster`, `host`, `mode`),
  `server.match` (`step` start/end, `reason`, `roster`), `server.exit` (`code`).
- The control command (`bo2rust-client-control/v1`) gains an optional `"trace"`
  string (at most 96 characters, `[A-Za-z0-9._:-]`); the client echoes it in its DIAG
  lines. nosblox sends the invite ID for a join and the op for home/leave.

## 6. Privacy (never logged)

Private keys, nsec/ncryptsec, NIP-46 secrets and bunker URIs with secrets, Keychain
items, passwords, join codes (`join-*.token`, invite `code`), lobby-host tokens,
shutdown tokens, Lightning invoices' payment secrets and preimages, wallet URIs,
decrypted message bodies (notes) and profile text beyond the display name. Public
keys are shortened (`nosblox_diag::key`). Relay reasons and error texts pass through
`nosblox_diag::text`. Each lane's tests assert that a known secret value never
appears in the files after a full fixture flow.

## 7. Tools

- `nosblox diag export [--since <RFC 3339 | 30m | 2h>] [--corr <id>] [--grep <ev
  prefix>]`: merged, time-sorted JSONL of this machine's component files and the
  BO2Rust DIAG lines of its port sessions.
- `apps/desktop/scripts/diag-trace.py --since 30m [--corr <id>]`: runs `diag export`
  on PC 1 and over SSH on both Macs, merges by `ts`, prints one line per record
  (`ts host comp ev corr key=value…`) and writes the merged JSONL next to it.
- `nosblox-diag` depends only on `serde_json`; no new package.
