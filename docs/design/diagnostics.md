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
- Components (`comp`, one per process, set by `nosblox_diag::init`): `desktop` (Tauri
  backend, incl. UI records it forwards), `cli` (each CLI run), `session-host` (the CLI
  process that supervises a port session). nosblox-social and nosblox-core are
  libraries: their records carry the `comp` of the process they run in (social
  records land in `desktop.jsonl`); no process writes `comp` `social`. BO2Rust writes `DIAG` lines to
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

Each entry gives the source (crate or app module), the level(s) in brackets, how it uses
`corr` and `op`, and its key fields. `op`: "caller" means the task-local op of
`nosblox_social::diag::with_op` (set by the desktop's `diag::scoped` for a window
action), "process" means the process default (`NOSBLOX_DIAG_OP` or a fresh `cli-…` in
a CLI run; none in the desktop), "given" means the op passed in by the caller.
Records without a caller op still get the process default. Errors carry `code` (the
stable error code) and `error` (`nosblox_diag::text`). Durations are `ms`.

Field names that are envelope keys (`ts`, `host`, `comp`, `pid`, `seq`, `lvl`, `ev`,
`corr`, `op`) are dropped from `fields` by `nosblox_diag::record`. So a process ID in
the fields is `proc_pid` (`session.process`), and the switch kind of `switch.cmd` and
`switch.result` is `switch`, not `op`.

How to check (run from the repository root; every match is an event name):

```sh
grep -rhoE '"(app|proc|state|relay|identity|friends|presence|signal|signer|invite|details|port|cli|session|switch|firewall|ui)\.[a-z][a-z0-9_.-]*"' crates/*/src apps/desktop/src-tauri/src --include=*.rs | sort -u
grep -noE "record\('ui\.[a-z]+'" apps/desktop/src/diag.ts
```

Then drop the file names it also finds (`state.json`, `session.log`, `identity.json`,
`keeper.ready`, `launcher.server`, …). Not every name reaches `record` as a literal at
its call: `log_follow`, `log_pool`, `flow_event`, `live_record` and the core
`diag::session` helper take it as an argument.

### 4.1 Process and build
- `app.start` [info] (desktop `diag.rs`; CLI `diag.rs` for `cli` and
  `session-host`): `version`, `exe`, `exe_size`, `exe_mtime`, `data_dir`, `diag_dir`,
  `os`, `arch`. Desktop adds `exe_sha256`, `hash_ms`, `debug_build`, `zap_lab`. CLI
  adds `args` (`cmd`, `flags`: names only, `package`), `op_from_env`,
  `op_env_invalid` (when `NOSBLOX_DIAG_OP` was refused); the session host adds
  `exe_sha256`. `op`: process.
- `app.exit` [info; warn on a CLI failure] (desktop, CLI): `code`, `ms`; CLI failure
  adds `error_code`, `error`.
- `app.lifecycle` [info] (desktop; session-lifecycle.md SL1): one record each time the
  player asks the app to end. `trigger` (`close`, `quit`, `stop-and-quit`), `game` (what
  rule 1 answered: `idle`, `running`, `in-flight`, `unknown`) and `step` (what the app
  did: `exit`, `hide`, `minimize`, `ask`). Fixed words only.
- `app.panic` [error] (`nosblox_diag::install_panic_hook`, installed first in `main`
  by the CLI, so also the session host, and by the desktop): one
  record per panic, written and synced to disk before Rust's own hook prints the panic
  to stderr (stderr and the exit status are unchanged). `location` (`file:line:column`
  from the panic info), `thread` (name, when set), `message_source` (`static`,
  `runtime`, `other`), `message_len` (characters, when the payload is text) and
  `message` only for a compile-time message (`panic!("literal")`), control characters
  replaced, at most 200 characters. A message built at run time (`unwrap`/`expect` on
  an `Err`, `assert_eq!`, `panic!("{x}")`) can hold any value, including what section
  6 forbids, so it is logged as its length only. A panic before `init` or with
  diagnostics off writes nothing. `op`: process.
- `proc.inventory` [debug] (desktop): `reason` (`timer` every 60 s, `after-action`
  after each `port.action`), `count`, `procs` (`pid`, `name`, `exe`, `started`) for
  every running `t6-*`, `nosblox` and `nosblox-desktop` process.
- `state.discrepancy` [warn] (desktop; one per reason per 60 s): `reason`, and either
  `sources` `["ui","port-status"]` with `ui`, `port_status`, `port_status_age_ms`
  (corr = the session, op = the `ui.state` record's op), or `switch` with
  `session_before`/`session_after` or `pids_before`/`pids_after`/`ended` (corr = the
  invite ID, op = given).

### 4.2 Relay (nosblox-social; `client` = `social`, `signal`, `courier`, `zap`, `signer`)
No `corr`. Records from the SDK logger task (`relay.status` from the monitor,
`relay.closed`, `relay.notice`, `relay.ok`, `relay.eose`, `relay.event`) and from the
wire hooks (`relay.req`, `relay.unsubscribe`, socket `relay.status`, `relay.auth`) run
outside the caller's task: `op` is the process default only.
- `relay.add` / `relay.remove` [debug]: `url`, `client` (`social`, `signal`,
  `courier`). `op`: caller.
- `relay.status`: `url`, `client`, `status`. From the monitor: `connected`,
  `disconnected`, `terminated`, `banned`, `sleeping` [info], other states such as
  `connecting` [debug], and `lagged` with `missed` [debug]. From the socket attempt:
  `socket-open` [debug] or `connect-failed` with `error` [info], each with `ms`. After
  a failed signer request: each signer relay's status [info], `client` `signer`.
- `relay.client` [debug]: `client`, `step` `shutdown` (that client's logger ended).
- `relay.auth`: `url`, `client`, `step` (`challenge`, `sent` [debug]; `failed`,
  `oversized` [warn]; `ok` and others [info]), `error`.
- `relay.req` [debug]: `url`, `client`, `sub`, `filter` (kinds, counts of authors and
  `#p`, `since`, `until`, `limit`; keys shortened).
- `relay.unsubscribe` [debug]: `url`, `client`, `sub` (a CLOSE this process wrote).
- `relay.eose` [debug]: `url`, `client`, `sub`, `events`, `ms`.
- `relay.closed` [warn; info for `auth-required:`]: `url`, `client`, `sub`, `reason`
  (verbatim through `text`, e.g. `rate-limited: …`, `restricted: …`).
- `relay.notice` [info]: `url`, `client`, `text`.
- `relay.ok` [debug when accepted, info when refused]: `url`, `client`, `event` (16
  hex), `kind`, `accepted`, `reason`.
- `relay.event` [trace]: `url`, `client`, `sub`, `event`, `kind`, `author`,
  `created_at`.
- `relay.fetch` [info; warn when no relay answered]: `purpose` (social: `own:<kinds>`
  or `others:<kinds>`; signal: `inbox`), `client`, `relays` (per relay `url`,
  `answered`, `events`, `error`, `ms`), `events`, `truncated`, `ms`; signal adds `gate`
  (`player`, `background`). `op`: caller.
- `relay.publish` [info; debug for a signal presence event; warn when none accepted]:
  `purpose` (social: `profile`, `follows`, `relay-list`, …; signal: `signal`),
  `client` (social only), `event`, `kind`, `accepted_by`, `rejected_by` (`url`,
  `error`), `ms`; signal adds `relays` (per-relay trace) and `settle`. `op`: caller.
- `relay.backoff` [info]: `url`, `code` (always `RELAY_RATE_LIMITED`), `seconds`,
  `strikes`. `op`: caller.

### 4.3 Identity, signer, friends, presence (nosblox-social; `op`: caller)
- `identity.loaded` [info; warn on error]: `key`, `kind` (`local`, `remote-signer`,
  `read-only`), `ok`, or `ok` false with `code` (`NO_IDENTITY`, …).
- `identity.lock.wait` [debug] (desktop, waits of 50 ms or longer):
  `operation`, `wait_ms`, `previous` (the last lock owner in queue order).
  Several owners can contribute to one wait.
- `signer.request` [info; warn on failure] (NIP-46 remote signer): `method`, `ok`,
  `relays`, `ms`; failure adds `code`, `error`, then a `relay.status` per signer relay.
- `friends.sync` [info; warn on error]: `key`, `contacts` (count), `followers`,
  `mutual`, `one_way` (null unless the follow-back check ran, at debug only),
  `follow_back_checked`, `profiles_resolved`, `relays` (`answered`, `failed` with
  `error`), `ms`. A second record [debug]: `contact_keys`. Error: `code`, `error`, `ms`.
- `friends.follow` / `friends.unfollow` [info; warn on error]: `key`, `changed`,
  `published` (relays), `rejected` (`url`, `error`); error: `key`, `code`, `error`.
- `friends.allowlist` [info]: `count`, `added`, `removed` (keys); [debug]: `count`,
  `keys`. Written at signal start and when the allowlist changes.
- `presence.subscribe` [info; warn when no relay could]: `live` (relays), `failed`
  (`url`, `error`); warn: `live` empty and `error`.
- `presence.send` [info; warn on error]: `state`, `to` (count), `msg`, `reached`,
  `relays` (per recipient `to`, `accepted`, `rejected`, `inbox_source`), `ms`; warn:
  `state`, `to`, `sent`, `code`, `error`, `ms`.
- `presence.received` [info when the state changed, else debug]: `key`, `state`,
  `package`, `age_s`, `msg`, `changed`.
- `presence.expired` [info]: `key`, `expires_at`.

### 4.4 Signaling inbox and messages (nosblox-social; `op`: caller)
- `signal.start` [info] (the signal service started): `key`, `identity` (kind),
  `relays` (`url`, `read`, `write`, `private`), `own`, `discovery`, `allowlist`,
  `received`, `sent` (counts).
- `signal.send` [info; debug for presence; warn on error]: one wrap to one recipient.
  `corr` = invite ID. The message's whitelisted fields (`type`, `msg`, `sent_at`,
  `expires_at`, and per type `state`, `package`, `package_version`, `has_note`,
  `accept`, `session`, `join`, `address`, `protocol`, `rev`, `prepared`,
  `has_reason`), `to`, `wrap`, `ms`, `accepted_by`, `rejected_by` (`url`, `error`),
  `inbox_source`; error: `code`, `error`.
- `signal.inbox.lookup` [debug]: `type`, `inbox_source`, `inbox_relays_ms`
  (relay selection before publish). Always recorded for invite traffic and when a
  presence lookup takes 50 ms or longer.
- `signal.operation.wait` [debug] (waits of 50 ms or longer): `operation`,
  `wait_ms`, `previous` (last lock owner in queue order), `purpose` if set.
- `signal.sync.start` [info]: `purpose` (`manual`, `check`, `live-wake`,
  `details-watch`, `before-join`, …), `window_start`, `relays`, `live`, `allowlist`.
  `op_wait_ms` and `prev_op` describe the lock acquisition before the scan timer.
  `op`: the caller's, else a fresh `sync-…` shared by the whole scan.
- `signal.sync.skip` [debug for `not-due`, else info]: a check that did not scan.
  `reason`: `not-due` (no wake, live subscription covers the relays, safety scan not
  due), `offline` (no read relay connected; the check answers `RELAY_UNREACHABLE`),
  `back-off` (every read relay is in rate-limit back-off), `wake-retry` (a failed
  scan for this wake is still pausing, 2 s doubling to 15 s), `wake-limit` (the wake
  scan limit has no room). Also `live`, `wake`, `purpose`, `op_wait_ms`, `prev_op`.
- `signal.sync.quiet` [info]: a background check whose scan was rate-limited and is
  answered from saved state: `code` (`RELAY_RATE_LIMITED`), `live`, `note`.
- `signal.sync.event` [debug]: `corr` = invite ID. `wrap`, `outcome` (`accepted` or the
  rejection code: SIGNAL_SENDER_NOT_ALLOWED, SIGNAL_DUPLICATE, SIGNAL_EXPIRED,
  SIGNAL_FUTURE_MESSAGE, SIGNAL_TTL_TOO_LONG, SIGNAL_RECIPIENT_MISMATCH,
  SIGNAL_REPLAY_CAPACITY, decrypt failure, …), `from` (when the seal opened), the
  message's whitelisted fields, `flow` (`applied`, `noop` or refusal code).
- `signal.sync.done` [info; warn when no relay answered or on error]: `accepted`,
  `rejected` (map), `flow_applied`, `flow_refused` (map), `answered`, `failed`
  (`url`, `error`), `truncated`, `ms`; error: `code`, `error`, `ms`; a dropped scan:
  [warn] `cancelled` true, `ms`.
- `signal.live`: the live gift-wrap subscription. `step`:
  `start` [info] (`sub`, `relays`, `connected`); `subscribe` [debug] /
  `subscribe-failed` [info] (`url`, `sub`, `error`); `open` [info] (EOSE seen);
  `wake` [debug for a new wrap with `wrap`; info with `reason` `reconnected`];
  `closed` [info] (`reason`: the relay's CLOSED text, `disconnected` or `listener
  ended`); `reopen` [info] (after a sign-in: `ok`, `reason`).

### 4.5 Invitations (nosblox-social; `corr` = invite ID; `op`: caller)
Outgoing records (`direction` `out`) are written after the message was accepted and
saved; incoming ones (`direction` `in`) once the flow change is saved.
Successful outgoing records also include `op_wait_ms` and `prev_op`.
- `invite.send` [info; warn on error]: message fields, `to`, `relays` (`accepted`,
  `rejected` count, `inbox_source`); error: `result` (code), `error`.
- `invite.received` [info; warn when the flow or the pre-flow checks refused it]:
  message fields, `from`, `outcome`, `state`, `pending_from_same` (count of other open
  invites from that sender for that package), `superseded` (their IDs). A wrap refused
  before the flow (expired, not allowed, …) is said once per wrap and process.
- `invite.response.received` [warn]: an invite response (accept or decline) refused
  before the flow: message fields, `outcome`, `from`, `direction` `in`. An applied
  response is `invite.accept` / `invite.decline`.
- `invite.accept`, `invite.decline` [info; warn when refused]: both directions; `to` or
  `from`, `age_s` (since the invite's `sent_at` or creation), `outcome` (in).
- `invite.revoke` [info; warn when refused]: both directions; in: `pending` when the
  revoke arrived before its invite.
- `invite.expired` [info]: `direction`, `to`/`from`, `package`, `was` (prior state),
  `age_s` (out), `expires_at`.
- `invite.joined` [info; warn on error]: `from`, `package`, `age_s`; error: `result`,
  `error`.
- `invite.book` [debug, after each change]: `hosted` and `received` counts by state,
  `pending_revocations`.
- `invite.list` [debug] (desktop, 50 ms or longer): `invite_lists_ms` and
  `port_facts` (whether the list looked up local port compatibility).
- `invite.join_offer.timing` [debug] (desktop): `corr` = invite ID, op = given.
  `details_ready_ms` and `to_action_ms` start at entry to the in-game Join handler.
  `pause_ms` counts waits for details, `busy_wait_ms` times acquisition of the Join
  guard, and `post_stage_ms` covers the last invite state check before joining.

### 4.6 Join details (`corr` = invite ID unless noted)
- `details.generate` (host): from the desktop [info] `to`, `address`, `protocol`,
  `rev`, `prepared` (16 hex), `session`, `package_version`, `lock_wait_ms`,
  `prev_holder`, `lobby_ms`, `installed_ms`; [debug] `outcome` `waiting`, `reason`,
  `lobby_ms`, `installed_ms` (null if skipped). From the lobby host's
  session host (core) [info]: `address`, `protocol`, `rev`, `prepared`, `session`,
  `kind`, corr = the session's corr. Never the join code.
- `details.send` (host): from nosblox-social [info; warn on error], as `invite.send`
  plus the session's join fields; and from the desktop [info; warn on error] `to`,
  `ok`, `code`, `ms`.
- `details.received` (guest): from nosblox-social [info; warn when refused] at sync:
  message fields, `from`, `outcome` (`ready` or a refusal code such as REV_MISMATCH,
  PREPARED_MISMATCH, INVITE_EXPIRED), `session_expires_at`; also [warn] once per wrap
  refused before the flow. From the desktop's details watch: [info] `from`, `outcome`
  `ready`, `address`, `protocol`, `rev`, `prepared`, `session`; [warn] `outcome`
  `INVITE_REVOKED`, `INVITE_EXPIRED` or `STATE_CHANGED`.
- `details.watch` [debug] (desktop, no corr): `look`, `waiting`, `changed`, `arrived`
  (invite IDs), `error`, `next_s`.

### 4.7 Ports and sessions (desktop, CLI, session host)
Core records (`session.*`, `switch.*`, `firewall.check`) have no caller op: they get
the process op, which the CLI takes from `NOSBLOX_DIAG_OP` and passes on to its
session host, so a window action's op reaches both. Records written through the core
`diag::session` helper add `session` and `kind` (`play`, `host`, `join`) and use the
session's corr (the invite ID it joins, else the session ID).
- `port.action` [info; warn on error] (desktop): `corr` = invite ID, op = given.
  `action` (`play`, `join-opens-lobby`, `stop`, `test`, `join`, `join-request`,
  `switch-join`, `switch-home`, `switch-leave`, `switch-code-scan`, `accept`,
  `decline`, `invite-send`, `invite-revoke`, `details-check`, `details-sent`,
  `details-received`, `mark-joined`, `remove`, `setup-folder-source`,
  `setup-folder-game`, `setup-approve`, `setup-build`, `setup-import`), `result` (`ok`
  or code), `ms`.
- `port.join` (desktop, Join of an invite): [warn] `step` `target`, `outcome`, `error`
  when the invite is not joinable; then [info; warn if not ready] `step` `check`,
  `outcome` (`ready` or code), `address`, `protocol`, `rev`, `prepared`, `session`,
  `local_rev`, `port_install_ms`. Both steps include `lock_wait_ms`, `prev_holder`,
  `signal_ready_ms`, and `before_join_ms` (including the signaling lock wait).
- `port.status` [debug, on change] (desktop): `corr` = session. `running`, `session`,
  `kind`, `address`, `window` (`own`, `remote`, `menu`), `join`, `rev`, `previous`.
- `port.status.timing` [debug] (desktop, 100 ms or longer): `ms`, `game_dir_ms`,
  `shared_read_ms`, `read_source` (`cached`, `in-flight`, `loaded`), `presence_ms`.
  Fresh reads include `source_ms`, `readiness_ms`, and `status_json_ms`.
- `port.watcher.timing` [debug] (desktop, sent details or 200 ms or longer after
  sleep): `sleep_ms`, `session_facts_ms`, `before_sync_ms` (from the end of sleep),
  `sync_port_invites_ms`. `corr` is the invite ID when details go out.
- `cli.call` [info; warn on error; debug for polled commands and their expected
  `SESSION_NOT_RUNNING`/`LOBBY_AWAY`] (desktop): op = the op passed to the CLI. `cmd`,
  `args` (no secret values), `stdin_bytes`, `exit`, `ok`, `code`, `ms`, `stderr_head`
  (first line, redacted; only the code when stdin carried a payload).
- `cli.stdin` [info] (CLI): a join request read from stdin. `corr` = invite ID.
  `purpose`, `bytes`, `invite`; never the contents.
- `session.plan` [info; warn on refusal] (CLI): `package`, `rev`, `prepared`,
  `address`, `clients`, `protocol`, `ok`, `ms`; refusal: `code`, `error`, `kind`,
  `address`, corr = invite ID or none.
- `session.start` (CLI): `step` `begin` [info] (`package`, `rev`), `up` [info]
  (`server`, `clients`, `ms`) or `failed` [error] (`code`, `error`, `ms`).
- `session.phase` (session host): `phase` (`starting`, `ready`, `finished`, `failed`
  [error]), `server`, `host_pid`; at start `package`, `rev`; at a terminal phase
  `code`, `code_scan`, `exits` (`role`, `instance`, `pid`, `exit`, `terminated`),
  `notes` (count); a Job that cannot be made: [error] `phase` `failed`, `step` `job`.
- `session.step` (session host): `step` (`checks`, `verify`, `probe`, `identity`,
  `ready`, `clients`); `state` `begin` [debug], then `end` [info; error on failure]
  with `ok`, `ms` and on failure `code`, `error`.
- `session.process`: `role`, `step`. `spawned` [info] by the CLI for the
  `session-host` itself; by the session host for each game process with `instance`,
  `proc_pid`, `exe`, `window`; `ready` [info] (server role, `address`); `exited`
  [info; warn for non-zero] with `instance`, `proc_pid`, `exit`, `terminated`.
- `session.lobby` [info] (session host): `open` true, `server`, once the lobby opens.
- `session.join` [info; warn on failure] (session host of a joiner): `state`
  (`joining`, `admitted`, `failed`), `failure`, `server`, `final`.
- `session.error` [error; info for `STOPPED`] (session host): `code`, `error`, each
  time the session's error changes.
- `session.note` [warn] (session host): `note`, each new note (e.g. the Job ended).
- `session.stop`: `step` `requested` [info] (CLI, `grace_ms`), `seen-by-host` [info]
  (session host), `terminate-job` [warn] (`windows_asked`, `active`, or `reason`),
  `done` [info; warn on error] (CLI, corr = session ID: `package`, `ok`, `session`,
  `exits`, `ms`).
- `session.recover`: [info] (CLI, corr = session ID) an ended session's secret files
  removed: `session`, `reason`, `terminal`, `secrets_removed`; [error] (CLI) the host
  exited before the session was up (`reason`, `host_exit`, `secrets_removed`) or was
  gone at stop (`reason`, `code` `SESSION_HOST`).
- `session.invite` [info] (CLI `port-invite`): corr = session ID. `session`, `ok`,
  `address`, `protocol`, `rev`, `prepared`; refusal: `code`, `error`, `package`, `ok`
  false. Never the code.
- `switch.cmd` [info] (CLI): corr = invite ID (join) or session ID. `session`,
  `switch_seq`, `server`, `trace`, and `switch` (`join`, `home`, `leave`).
- `switch.status` [info; warn for `failed`] (CLI, each change while waiting):
  `session`, `switch_seq`, `state`, `server`, `own`, `player`, `error`.
- `switch.current` [info] (CLI after a switch, session host on each change of
  `current.json`): corr = session ID. `session`, `state`, `server`, `player`,
  `last_seq`, `seen_by` (`switch`, `session-host`).
- `switch.result` [info; warn on error] (CLI): corr = invite ID, else session ID.
  `ok`, `own`, `player`, `code_scan`, `trace`, `ms`, `switch` (`join`, `home`,
  `leave`); error: `code`, `error`, `switch`.
- `firewall.check` [info; error] (CLI, Windows only): corr = the session's corr.
  `exe` (stable paths), `ok`/`code`.

Note on `switch.cmd` and `switch.result`: until 2026-11-30 their switch kind was a
field named `op`. That is an envelope key and a CLI run always has a process op, so
the kind never reached the record. It is now `switch`; records written before the
rename have no kind (read it from the desktop's `port.action` `action` with the same
op, or from BO2Rust's `client.control.cmd`).

### 4.8 UI (front end `apps/desktop/src/diag.ts`, forwarded by `diag_ui` into `desktop.jsonl`)
The backend admits only these five events; `op` and `corr` come from the window and
are dropped unless well formed; field keys that are envelope keys or contain a secret
word are dropped.
- `ui.nav` [info]: `from`, `to`.
- `ui.action` [info]: `name` (button), `op`, `corr`, context fields.
- `ui.toast` [info; warn for errors and inline errors]: `text`, `kind`, `code`,
  `place` (inline).
- `ui.state` [debug]: port page phase and the status line shown; with `port_running`,
  `port_window`, `port_session` it is compared with port-status
  (`state.discrepancy`).
- `ui.error` [error]: `message` and context.

### 4.9 Catalogued but not emitted
- `relay.backoff` with `code` `RELAY_RESTRICTED`: only rate limits start a back-off.
- `invite.flow`: the fallback name of `flow_event` for an unknown action; every
  caller passes `send`, `accept`, `decline`, `session` or `revoke`, so it is never
  written.
- No event name listed in this section before 2026-11-30 has disappeared from the
  code.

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
- `op` collision: a BO2Rust record's `op` (`client.control.cmd`) is the control command's kind (`join`, `home`,
  `leave`), not a nosblox operation ID, though it has the envelope key's name.
  Export keeps it as is (it adds only missing `host`, `comp`, `session`, and `corr`
  from `trace`). Readers tell the two apart by `comp`: BO2Rust records have `comp`
  `bo2rust-client`, `bo2rust-server` (or `bo2rust` when the line had none) and no
  `pid`, `seq` or `lvl`, while every nosblox record has all three. The nosblox op of
  a home/leave is the BO2Rust record's `trace`; for a join, `trace` (and so `corr`) is
  the invite ID. `diag export --corr <id>` also matches `op`, so `--corr join` would
  match BO2Rust records; pass an op or invite ID, never a command kind. The BO2Rust
  field list above was not checked against BO2Rust's code for this catalogue (one
  search of the local `..\BO2Rust` checkout found no DIAG emitter); nosblox's export
  and its test fixtures (`crates/nosblox-cli/tests/diag_cli.rs`) match it.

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
- `apps/desktop/scripts/diag-trace.py --since 30m [--corr <id>]` reads the local
  checkout or CLI on `PATH`. Pass `--hosts local,other-host` to include SSH hosts.
  The default SSH checkout is `~/dev/nosblox`. Use `--host-config` for a JSON map
  keyed by SSH alias. Each entry accepts `platform`, `catalog`, `exe` and `data_dir`.
  A Windows entry uses `"platform":"windows"` and its absolute `catalog` path.
  The tool merges by `ts`, prints one line per record
  (`ts host comp ev corr key=value…`) and writes the merged JSONL next to it.
- `nosblox-diag` depends only on `serde_json`; no new package.

### Desktop support preview

Profile → Support can preview and copy the last 24 launcher UI activity
events from the current app run. The preview uses a separate, memory-only
projection: event type, UTC minute, and allowlisted severity and error code.
It excludes free text, paths, addresses, identity or correlation IDs, and
does not read log files or upload anything. Copy sends only the exact preview
to the local clipboard when clicked.

This is not a preview of the CLI's general `diag export` output. Offering
that in the UI would require a separate allowlisted export boundary for each
desktop, component and game record, with fixtures proving that sensitive
fields and messages cannot reach the preview.
