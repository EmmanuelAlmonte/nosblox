# Review: SD15 in-game invites, launcher side

Independent review (Opus 5.5 subagent, 2026-12-01; did not write the code). Scope:
commits 4c2c2a9, a0b913a, 6bc64da, 8ce9f6d (`a4becc3..8ce9f6d`, MODLOG.md ignored),
against ports-m4.md SD15 and its implementation notes, SD13/SD14, AGENTS.md, and the
shared contract BO2Rust `docs/designs/ingame-invites.md` sections 2 and 4 (window side
read from `crates/t6-client/src/frontend/invites.rs` on `nosblox/invites` @83806e89).

## Verdict: ACCEPT WITH FIXES

The file contract, the secret handling and the answer handling are sound. Two
lifecycle defects can leave a session without in-game invites, or make an in-game
Join start a game. Both must be fixed before the live test.

## Must fix

1. **The bridge can end early and is never restarted while the watcher runs.**
   `crate::ingame::spawn` is called only from `run_watch` (`apps/desktop/src-tauri/src/ports.rs:2470`),
   and `run_watch` runs only for the caller that takes the watcher claim
   (`ports.rs:2425`, `2463`, `2496`). The bridge has exits the watcher does not
   (`apps/desktop/src-tauri/src/ingame.rs:552`, `586-597`). Traced cases:
   - A `port-status` look during Play start-up (PortSetup, LobbyInvites or Invites
     polls; reads are not held during `host()`, `ports.rs:1609-1648`) sees
     `running: true`, because status counts a session with live processes
     (`crates/nosblox-core/src/ports/session.rs:580`). It claims the watcher and
     starts the bridge. The bridge's first pass always calls the CLI
     (`written` is None). `find_target` refuses while the phase is `Starting`
     (`crates/nosblox-core/src/ports/control.rs:449`) with `SESSION_NOT_RUNNING`.
     The bridge ends. When `host()` returns, `spawn_watch` finds the claim taken
     and starts nothing. The session runs with no bridge.
   - Stop sets `running = false` at once (`ports.rs:2281`). The bridge ends within
     about a second. Play then reaches `set_running(true)` while the old watcher still
     sleeps (`WATCH_EVERY` 5 s). The old watcher wakes, sees `running == Some(true)`
     and keeps its claim. The new session gets no bridge.
   - 60 failed calls in a row (`MAX_FAILURES`, for example `Ports::locate` failing
     for a minute), or an app restart over a session that is still `Starting`.

   Evidence: traced by reading, not reproduced. Trace 1 relies on `port-status`
   answering while `launch --host` is still starting. No CLI lock serialises them
   (only output locks, `session.rs:3543`). Trace 2 needs Play to be ready before the
   old watcher's next look; otherwise `keep_watching` frees the claim. Trace 1 is
   the likelier one to test.

   Fix: start the bridge from every look that sees a running lobby host, not only
   from the one that takes the watcher claim. For example, call `ingame::spawn` in
   `watch` on each look, and in `spawn_watch`/`look_and_follow` whatever the claim.
   It is claim-guarded, so a repeat call is cheap. Alternatively, do not end the
   bridge on `SESSION_NOT_RUNNING` while `runtime` still says running. Add a test:
   a look during start-up, then host returns; and Stop, then Play, with the
   watcher still asleep.

2. **An in-game Join can still open a lobby (start a game), against note 10.**
   `join_offer` checks `session_running` (`ingame.rs:457-461`) and then calls
   `join_action` (`ingame.rs:462`). `join` reads `port-status` again and opens this
   PC's own lobby when nothing runs (`ports.rs:2151-2163`, `join-opens-lobby`). If the
   window closes between the two reads, the in-game Join launches a new game and
   lobby the player did not ask for. Note 10 says "A Join never opens a lobby".
   Fix: give `join` (via `join_action`) a flag that refuses with `GAME_ENDED`/`ENDED`
   instead of calling `open_lobby`; the app's button keeps today's behaviour. Then
   the extra `session_running` read can go. (Traced by reading, not reproduced.)

## Should fix (not blocking; coordinator's call)

3. **An offer left out for the window's lobby may not come back.** The CLI drops an
   offer whose `server` equals `current.json`'s (`crates/nosblox-core/src/ports/ingame.rs:197`).
   The bridge resends offers only when its own list changes (`ingame.rs:532`) and
   ignores the report's `connection`. After Back to my lobby, a joinable invite
   that was left out (for example a newer invite from the same host) stays hidden
   until something else changes. Resend when `connection` changes.
4. **Short npub as the in-game name.** `friend_name` falls back to `npub1xxxx...xxxx`
   (`ingame.rs:89-113`). The contract says no Nostr data reaches the window
   (section 2). The SD15 spec forbids only "join code, key or relay data". A
   truncated public key is not secret, but the two texts disagree. Use "A friend",
   or amend the contract.
5. **A stale `invites.json` after the bridge ends for any reason but session end.**
   Nothing is written on exit (`ingame.rs:610`). A `joining` offer then stays in
   the window, which shows "JOINING ..." with no end (its 120 s hold covers only its
   own local state). Write `[]` as a best effort on such exits.
6. **Join answers have no age limit.** `take_answers` acts on any answer it finds
   (`crates/nosblox-core/src/ports/ingame.rs:393`). After an app restart over a running
   session, a press from minutes ago moves the window. Consider ignoring a join
   answer older than the window's 120 s hold (file mtime).
7. **Concurrent writes during a code scan.** `scan_for_codes` fails on a file that
   vanishes mid-scan (`crates/nosblox-core/src/ports/secret.rs:188`, `211`). A bridge
   rename of `invites.json.tmp`, or an answer deletion during `port-switch`'s scan,
   gives "not scanned" and a false `switch-code-scan` line. At session end, a late
   write can leave `control/` behind; `session.recover` removes it later. Treat
   `NotFound` as gone in the scan.
8. **App Join and in-game Join on one invite.** If the app's button holds `Busy`
   when the in-game Join's details arrive, the game shows `BUSY` for 12 s although
   the app joined. The mark outlives the candidate (`ingame.rs:263-278`). Cosmetic.
9. **A Join task is not tied to its session.** `join_offer` checks only that some
   session runs (`ingame.rs:454-461`). The session-change reset clears `dismissed`
   and `hidden` but not `marks` (`ingame.rs:562-565`). After Stop then Play (if
   the Join's `seen_ended` check misses the gap), a Join pressed in the old window
   can move the new one, and the new window shows `joining` for it. Carry the
   session ID into the task and fail with `ENDED` when it changed; clear `marks` on
   a session change.
10. **Nits.** The backlog row LX14 says 3 `sd15_*` tests in ports_tests; there are 4.
   `answer_seq` accepts `answer-0.json` (the window starts at 1; harmless).

## Checked and found correct

- **Contract match.** Schemas `bo2rust-client-invites/v1` and
  `bo2rust-client-invite-answer/v1`, and exactly four entry keys (`error` serialised
  as `null`). The 12 codes match `FailCode` one for one. Limits match: 8 offers,
  4096 bytes, `from` 1-32 printable ASCII, IDs 1-96 of `[A-Za-z0-9._:-]` (= `trace_ok`).
  States are lowercase. Answer `seq` must match the file name, and unknown fields
  are refused.
- **Window facts.** `invites.json` is replaced only by rename and never deleted
  mid-session, and the first pass writes `"invites": []` (note 11). `revision`
  rises across restarts (file, then clock). `joining` is written on the pass right
  after the answer (`again`). Failure shows 12 s against the window's 10 s.
- **Answers.** Reads are bounded and strict. Links and non-regular files are removed
  and never followed; malformed and oversized files are deleted. An answer is acted
  on only once its file is deleted. `.tmp` files are never matched.
- **Windows.** The rename over the target retries on 5/32/33 for 500 ms, and so
  does the deletion. The window reads with std share flags and retries.
- **Secrets.** No code, key or relay data goes into the files, argv
  (`port-ingame bo2rust --json`), the CLI report, diagnostics (`invite.offer` and
  `invite.answer` carry IDs only; the stdin length only in `cli_call`) or
  `port-actions.log`. Names and IDs holding a stored code are dropped twice
  (backend and CLI). `control/` is in the code scan and in `remove_secrets`. The
  diag bundle takes only `logs/*.stderr.log`.
- **Lifecycle.** The bridge runs from the backend whatever the page is, and starts on
  an app restart over a running session (`start_look` → `run_watch`,
  `lifecycle.rs:306`). It ends with the session (`seen_ended`, `SESSION_NOT_RUNNING`).
  It does not spin. The `again` path skips the pause and `MIN_PASS`
  (`ingame.rs:600-602`), but each repeat needs a new answer file or the one session
  change. Other passes pause, the inbox wake is limited (LX9), and no CLI runs
  while nothing is offered. `Busy` is held only around the Join.
- **Gates.** FIREWALL_PATH and firewall code are untouched, and no new executable
  path is added. `control/` is made with the existing user-only helper at host
  start, and `remove_secrets` deletes it with the other secret files. No download
  and no new dependency.

## Commands and results

Run on the working tree at 7870f67 (8ce9f6d plus the BO2Rust repin; that commit
changes only `catalog.rs`, `manifests/bo2rust.json` and `entry.json`). The first run
straddled the repin landing mid-run and is not counted.

- `CARGO_TARGET_DIR=$HOME/dev/nosblox-target cargo test -p nosblox-core -p nosblox-cli --offline --locked --no-fail-fast`:
  **753 passed, 0 failed, 11 ignored.** The straddled first run showed 4
  `RUNTIME_MISSING` failures (`host_death`, `two_player`) that named the new pin.
  They pass on the rerun.
- `cargo clippy -p nosblox-core -p nosblox-cli --all-targets --offline --locked -- -D warnings`: clean.
- `cargo fmt --all --check` (root): clean.
- Desktop, `apps/desktop/src-tauri`, `CARGO_TARGET_DIR=$HOME/dev/nosblox-target-tauri-test cargo test --offline --locked`,
  run alone: **213 passed, 0 failed, 1 ignored.** A first run in parallel with the
  core suite failed 2 presence `hublock_*` tests on their 2 s timeout under load
  (211/213). These tests are not touched by SD15, and they pass alone.
- Desktop `cargo clippy --all-targets --offline --locked -- -D warnings`: clean.
  `cargo fmt --check`: clean.

## Not tested

- The Windows build and every Windows-only path (sharing violations, ACLs).
- Live behaviour with a real BO2Rust window (LX14 says so too).
- The window side: read for the contract only, not run.
