# Session lifecycle: what must hold while a game runs

Status (2026-12-04): **steps 1–4 built. Step 4 has fixture evidence.**
- Approved by Emma on 2026-11-30 ("Yes, approve"): the acceptance list (section 2) as the
  definition of done for BO2Rust multiplayer between the two Macs, and SL1 (nosblox stays open
  while a game runs).
- Approved by Emma on 2026-11-30 ("Yes, build step 3", answering "approve the rejoin design
  (SL2 and SL4) and build step 3?"): SL2 and SL4, and building step 3 of section 13.
- Emma approved SL3 and host-owned session state in the 2026-12-04 consolidation request.
  SL5 (section 9) still requires separate approval.
- Steps 1 and 2 of section 13 were approved on 2026-11-30. MODLOG records their evidence.
  The consolidated three-machine live pass is pending.
- Reviewed once by an independent reader on 2026-11-30 (2 blockers and 11 other findings, all
  in SL1's mechanics and in missing detail); this text is the one fix round. Not reviewed
  again.
- Background and evidence: `docs/review-multiplayer-2026-11-30.md`.

This page is the single home of three things that had no home before: the acceptance list,
the lifecycle table and the platform identity table. Other specs point here; they do not
copy these tables.

Scope: BO2Rust on a LAN through nosblox, macOS first. Windows rows are marked. WAN play stays
out of scope (multiplayer-m3.md D4). Nothing here changes an approval gate.

## 1. Words

- **App**: the nosblox desktop window and its backend (one process).
- **Session host**: the detached nosblox process that starts and watches the game
  (`__port-host`). It lives as long as the game.
- **Game**: the player's own lobby server (`t6-session`) and the game window (`t6-client`).
- **Lobby**: one running lobby server, named by its session ID. It ends when its session ends.
- **Invite book**: the app's stored invites (`signal-state.json`).
- **Status**: what `nosblox port-status` prints. It is built from the session's files.

## 2. Acceptance list (definition of done; Emma, 2026-11-30)

This table records earlier live evidence and the evidence for the current build separately.

| # | Check | Evidence | Final check |
|---|---|---|---|
| A1 | Either Mac hosts; the other joins by invite while both games run; no restart | pass | recheck in the final live run |
| A2 | Host starts a match; both players alive | pass | recheck in the final live run |
| A3 | Guest goes back to own lobby | game state passes; the game window was seen still drawing the old lobby three times (may be a covered window not redrawing; not determined) | look at an uncovered game window in the final live run |
| A4 | Host leaves; guest lands in own lobby; both screens show it | Guest side passed live once (24 GB Mac, 2026-12-01 04:46Z, within 7 s). Host roster has SL3 fixture coverage. | Verify both screens in the final live run. |
| A5 | Players swap who hosts in the same run | pass | recheck in the final live run |
| A6 | Guest rejoins the same lobby without a new invite | passed live once (24 GB Mac guest, 8 GB host, 2026-12-01 04:44Z, build c49cda0) | recheck in the final live run |
| A7 | Host's screen shows who is in the lobby | Earlier live build failed. The SL3 roster and page fixtures pass. | Check the roster as guests join and leave in the final live run. |
| A8 | Closing or reopening nosblox never breaks a running game | passed live on both Macs as guest, with a hidden host sending join details (2026-12-01 02:20Z to 02:56Z, build 1a5e1b2), and a real click on the Dock's Quit on the 8 GB Mac (08:12Z, build c49cda0). Logout, shutdown and the 24 GB Mac's Dock path still need live evidence | recheck in the final live run; see the note below |
| A9 | Rebuild and redeploy cause no new OS prompt | pass | recheck in the final live run |
| A10 | A failed join names its real cause | SL3 typed status and failure text passed fixtures. | Check the named cause in the final live run. |
| A11 | An invite arrives within seconds while the game runs | pass | recheck in the final live run |
| A12 | Sleep, wake or network change | never tested | accepted limit: Stop, then Play |
| A13 | Windows PC 1 hosts a Free-for-All match with both Macs | Passed live on `f443a9e8` on 2026-12-09. Emma confirmed the five-kill score limit and match end. All three clients returned to the shared lobby. | [Match evidence](../../MODLOG.md#hud-pin-verification-on-2026-12-09). |

Note on A8 (coordinator's reading, question 4 in section 12). SL1 makes the close button and
the Quit command safe: neither can end the app silently while a game runs. It cannot catch a
crash, a force quit or `kill`. Since 2026-12-01 the Dock's own Quit, logout, restart and
shutdown are caught too (section 5): with a game running they are refused once and the
dialog shows. After one of those, on macOS the reopened app shows the game and can stop it,
and the game keeps hosting, but it cannot join until Stop then Play (L10). A8 passes when the
catchable ways are safe and L10 behaves as written.

Run A1–A13 and SD15 in one consolidated pass with both Macs and PC 1 on the same
candidate. Apply A12's existing recovery limit. Record the time, build and machine
for each live result in MODLOG.

Emma first selected PC 1 and the 24 GB Mac for Phase 3. She later brought the
8 GB Mac back for the three-machine pass. All three machines completed
the A13 Free-for-All check on December 8.

The rebuilt `2ee5c55` candidate passed the full fixture gate on both hosts
and uses the approved BO2Rust `b135b2fa` runtime. All three launchers opened
the corrected build. The 24 GB Mac started the game and verified that Quit
followed by Keep playing preserves it. The multiplayer checks and the rest of
A8 are open. See the [live startup evidence](../../MODLOG.md#three-machine-scope-restored).

On 2026-12-07 both Macs joined PC 1 through invites and received the result
of its ten-minute Raid Free-for-All. PC 1 and the Air fired and reloaded.
The Pro did not spawn during that run. This
run verified A3 and A6 on the Air, PC 1's join and leave roster (A7), both
Macs' return after PC 1 stopped (A4), and the Air's in-game Join (SD15).
Both Macs' running game windows received the rerun invite in under one
second (A11). The same day, PC 1 and the Air swapped host roles without
restarting either game (A5). PC 1 received a named cancellation when the
Air stopped hosting before Join confirmation (A10). The rematch reached its
time limit with all three connected. The Air's aimed weapon state reached
PC 1 during play. Mac-to-Mac joining remains open.
See the [live results](../../MODLOG.md#2026-12-07---windows-hosted-three-machine-bo2rust-live-test).

The [automated handoff](../../MODLOG.md#automated-three-machine-handoff)
later verified both Mac invitations, the shared PC 1 roster, and all three
authoritative spawns in Raid Domination. The native driver left the game
windows open for the players. The [separate Raid Domination rematch](../../MODLOG.md#raid-domination-rematch-review)
verified active gameplay and the return of all three clients at the round
limit. The final team result remains unverified. The December 8 Raid
Free-for-All passed A13 separately.

## 3. Platform identity table

A permission belongs to a program identity. A change to how a program is built, signed, placed
or started must be checked against this table **before** it is made.

| Permission | The OS keys it on | Rule that keeps it stable | Spec |
|---|---|---|---|
| Windows Firewall, incoming | the exact path of the .exe | a reachable lobby runs only from `ports/<package>/active/` | ports-m4.md P4.3 |
| macOS Keychain item | the code signature | every build is signed with the one identity and identifier `dev.nosblox.desktop` | macos.md |
| macOS Local Network, outgoing only | the app that started the process chain, by signature and build UUID; that app must still be running | the app is started as its own app (`open`), stays open while a game runs (SL1), and only one copy of it runs per data folder (the start script ends older copies first) | macos.md LX10, this page |
| macOS window automation (test tooling) | the app bundle | the game window runs from `active/BO2Rust.app` | ports-m4.md |

Facts behind the Local Network row:
- Documented by Apple (TN3179): only outgoing LAN traffic needs the permission; a helper is
  charged to the app that started it; the choice is recorded by code signature and main
  executable UUID; a denied state closes open LAN connections; programs started from Terminal
  or over SSH are exempt.
- Not documented: the app must still be running. Seen once here (2026-11-30, 24 GB Mac) and
  reported by another developer for macOS 26 and 27 (Apple forum thread 856661).
- Consequence for tests: a game started from a shell or over SSH can never show a Local
  Network failure. Only the real app, started the normal way, can check A8.

## 4. Lifecycle table (required behaviour)

Each row names the event, what must happen, who makes it happen, and how it is checked.
"Fixture" is a test with the fake game. "Backend" is a test of the app's backend with the
stand-in CLI and an in-process relay. "Live" is the final live run.

| # | Event | Required behaviour | Owner | Check |
|---|---|---|---|---|
| L1 | Play | own lobby opens; status says running, lobby open | session host | fixture; live A1 |
| L2 | Join while a game runs | the window moves; nothing restarts; own lobby keeps running | CLI switch + game | fixture; live A1 |
| L3 | Back to my lobby | the window returns; waiting join details go out | CLI switch; app | fixture; backend; live A3 |
| L4 | Friend's lobby ends while joined | the game returns the window home; the app notices within one watch tick and refreshes every screen; the invite ends when the host's revoke arrives or it expires | game; app watcher (SL4) | fixture (new) for the files; backend (new) for the watcher; live A4 |
| L5 | Guest left or was dropped; lobby still lives | Join works again from the same invite | invite book (SL2); game admits again | backend (new); live A6 |
| L6 | Someone joins or leaves my lobby | the BO2Rust page lists who is inside within one watch tick | game writes roster; session host publishes it (SL3) | fixture passed; live A7 pending |
| L7 | Players swap hosts | B goes home (L3), then A joins B (L2); no restart | as L2, L3 | fixture (new); live A5 |
| L8 | Player closes the window or chooses Quit while a game runs, or while Play or Join is in flight | SL1: close hides, Quit asks; the app never exits silently | app | backend + UI test (new); live A8 |
| L9 | App starts and a game is already running | the app finds it at once, shows it, can Stop it and send waiting join details. Switching lobbies works on Windows; on macOS only if the app never exited while that game ran (otherwise L10) | app (SL1) | backend (new); live A8 |
| L10 | App crashes, is force-quit or killed, while a game runs | the game keeps hosting. On macOS it cannot join until Stop then Play, and a window that was in a friend's lobby is dropped; the join failure says so (`LOCAL_NETWORK_BLOCKED`). Accepted limit | none | fixture (exists) for the message; not live |
| L11 | Session host dies while the game runs | Status flags the lost host and refuses new join details. Stop ends the remaining game and clears its secrets. | core session ownership; CLI and desktop | active loopback CLI fixture, Windows and Unix |
| L12 | Game window crashes or is closed; or the own lobby server dies, with the window at home or away | the session ends; secrets are deleted; sent invites are revoked (SL2 rule 7) | session host; app | fixture (exists for the window and for the server at home; new for the server while away); backend |
| L13 | Join fails | a typed code and a text that names the cause; nothing else changes | game status file; CLI | fixture; live A10 |
| L14 | Two joins, or Join during Play | only the newest runs; the rest answer `SWITCH_SUPERSEDED` or `PORT_BUSY` | CLI; app | fixture + unit (exist) |
| L15 | Relay slow or dropped | invites and join details arrive when the relay returns; nothing is lost | social | in-process relay tests (exist) |
| L16 | Rebuild or redeploy | no new OS prompt; a running game is stopped first, and the script says so; older copies of the app are ended | start script (SL1) | live A9 |
| L17 | Sleep, wake, network or IP change | not handled. Accepted limit: Stop, then Play | none | none |
| L18 | A host's window leaves its own lobby while guests are inside (the host joins someone else; or two players join each other at once) | **not specified.** Today the lobby server keeps running and sent invites stay valid (`session.rs`), so a guest can sit in, or rejoin, a lobby whose host is away. What the game shows is unknown | open | observed once in the final live run and logged; the scripted swap (L7) avoids it |
| L19 | The app is hidden (Keep playing) while hosting | join details still go out within seconds when a friend accepts. The timers that do this run in the backend, not in the page | app | live, as part of A8 |

### Phase 3 fixture gate

`scripts/check.sh` runs the following checks in the ordinary workspace, desktop
and front-end suites. The port fixtures use temporary profiles and loopback.
The full gate passed on both the 24 GB Mac and unelevated PC 1 at `6ede324`.
See the [gate results](../../MODLOG.md#2026-12-05---phase-3-lifecycle-fixtures-and-two-machine-acceptance).

| Rows | Fixture evidence |
|---|---|
| L1–L3, L5, L7 | `two_player` runs two profiles through Play, Join, Back to my lobby, repeat Join with the same details, and a host swap. It checks that the game processes keep their PIDs. The SL2 desktop test checks that the original invite stays usable. |
| L4, L12 | `two_player` stops the friend's lobby while joined and checks return home. It also ends the local server while away. Desktop revoke fixtures check the window-close case and retry delivery after relay refusal. |
| L6 | `port_control` checks the host's roster view and rejection of malformed rosters. The desktop checks session-change events and the page checks the named seats and local player marker. |
| L8–L10 | Desktop SL1 fixtures cover guard, Quit and startup observation. The real CLI fixture proves the game outlives the launching CLI. The typed refusal fixture checks the macOS recovery message. The OS identity and permission behavior still needs live evidence. |
| L11 | `host_death` ends only the supervisor. Status flags the orphan while the remaining game can still be stopped. Invite and Switch are refused. Stop clears the game and its secret files. |
| L13–L14 | `port_control` checks full lobby, typed macOS denial, timing boundary, stale stderr, and the newest switch winning. Desktop fixtures check an operation blocked by Play or another Join. |
| L15 | The local relay fixtures check recovery of an incoming invite and delivery of waiting join details once after writes recover. |
| SD15 | `port_ingame` races publishers and answer consumers against a fake window. It checks whole-file publication, the window's temporary answer, single delivery and cleanup. Desktop fixtures cover BUSY, supersession, dismissal and joining in the existing session. |

Known and logged, not rows: the page and the backend use different clocks for expiry, so a
Join can show for a moment and then be refused with the "expired" text.

A new lifecycle event found later is added here first, then triaged (section 9).

## 5. SL1: nosblox stays open while a game runs (approved)

Approved wording (review 5.2 A): "Closing the window hides it. Quit asks: Stop the game and
quit, or Keep playing. On start, the app looks for a running game at once. A deploy stops the
game first."

Why: on macOS a game keeps its Local Network access only while the app that started it runs
(section 3). On every platform the app is also what sends join details to friends who accept
(ports-m4.md SD10), so a closed app is a host nobody new can join.

Rules:
1. **A game runs** means: status reports a running session for any port, **or** a Play or
   Join is in flight in this app (the state behind `PORT_BUSY`). The app asks the CLI once,
   fresh, bounded to 2 s. If that read fails, the app treats it as "a game may be running".
2. **Close button while a game runs** (red button, Alt+F4): the window is not destroyed. On
   macOS it hides and the app stays in the Dock; clicking the Dock icon shows it again. On
   Windows it minimizes. No dialog. The first time, a short note says "nosblox stays open
   while your game runs."
3. **Quit while a game runs** (the app menu's Quit, Cmd+Q): the app shows its window and one
   dialog.
   - Title: "Your game is still running"
   - Text: "If nosblox closes, friends can't join you and your game can't join them."
   - **Keep playing** (default): the dialog closes; nothing else changes.
   - **Stop the game and quit**: the app runs Stop and waits for it (same bound as the Stop
     button). If Stop succeeds, or reports that nothing runs, the app exits the usual way
     (presence goes offline first). If Stop fails, the app stays open and shows the error.
4. **No game running**: close and Quit exit as today.
5. **The app starts**: it looks for a running session at once, before any page asks. If one
   runs, it starts the session watcher and sends waiting join details. A watcher that gave up
   after repeated failures starts again at the next look. The first-look revoke rule stays
   (SL2 rule 7 adds a retry).
6. **Start scripts.** The first step of `apps/desktop/scripts/start-macos.sh`, before it
   builds or replaces anything: if a session runs, stop it with `nosblox stop <package>` and
   print that it did; then end older copies of the app. Today each Mac has its own
   `~/dev/start-nosblox.sh` with its own logic; step 2 of section 13 turns that file into a
   call of the repo script, so there is one start path.
7. **No tray icon, no background agent, no new dependency.** The dialog and the note are drawn
   by the web front end, like the Join dialog.
8. **What SL1 cannot catch** (L10): a crash, a force quit, `kill` (also the start script's
   own signal, which is why rule 6 stops the game first), logout and restart. The session host
   stays detached, so the game survives a crash of the app.

How it has to be built (read in the pinned Tauri 2.12.1 sources by the reviewer; the
coordinator confirmed the first point):
- The window library handles `applicationWillTerminate` only. There is no veto, so the
  standard Quit item, Cmd+Q bound to it, and the Dock's Quit never reach the app's
  `ExitRequested` hook (`main.rs:111`). That hook fires only after the last window is gone.
- So rule 2 is done in the window's close request (prevent it, then hide or minimize), rule 3
  by replacing the standard Quit item with the app's own item on Cmd+Q, and the Dock click by
  the reopen event.
- **The Dock's own Quit** is caught since 2026-12-01 (`src-tauri/src/terminate.rs`): the app
  adds the missing veto to its delegate at start. With no game known it lets the quit
  through at once; with a game it cancels and asks, exactly as rule 3. Logout, restart and
  shutdown arrive the same way. If the veto cannot be installed the app behaves as before
  and logs it.

Not chosen, and why (review 5.2): starting the game as its own app (one more Allow click per
Mac; untested), a background agent (largest change), the private "disclaim" call (unproven).

Tests: backend tests for rules 1 to 5 with the stand-in CLI, including Play in flight and a
failing Stop; a UI test for the dialog and the note; the start script's stop step run once on
a Mac. Live A8, on both Macs:
1. Start a game and join a friend. Press the close button; the window hides; the join holds.
2. Show the app again from the Dock. Cmd+Q; choose Keep playing; the join holds.
3. With the app hidden while hosting, the friend accepts a new invite; join details arrive
   within seconds (L19).
4. Back to my lobby, then join again.
5. Quit, choose Stop the game and quit; the game ends and the app exits.

## 6. SL2: an accepted invite stays usable while its lobby lives (approved 2026-11-30)

Problem: a received invite goes Pending → Accepted → Joinable → **Joined**, and Joined is
final (`signal/flow.rs:93-99`). After leaving there is no way back in, and a host's revoke is
refused for a Joined invite (`flow.rs:768-770`), so its lobby can never be marked as ended.

Rules:
1. `Joined` keeps the join details and their end time (`sessionExpiresAt`). It is **live**
   while now is before that time, and **ended** after it. A stored `Joined` from an older
   build has no end time; it reads as ended.

   | | Live Joined | Ended Joined |
   |---|---|---|
   | Final (nothing changes it) | no | yes |
   | Its slot can be reused | no | yes |
   | Join allowed | yes, under rule 2 | no |
   | Host's revoke | accepted: becomes Revoked | refused, as today |
   | Invite expiry | becomes Expired, as for Joinable | stays Joined |
   | Label | "Joined", with Join when the window is elsewhere | "Joined" (history) |

2. Join is allowed from `Joinable` **or** live `Joined`, under the same checks as today: not
   expired, same build, and not replaced by a newer invite from that host. The backend's
   "replaced" check covers Joinable only today (`src-tauri/src/signal.rs`); it is extended to
   Joined. Marking joined again changes nothing.
3. "Friends' lobbies" lists accepted, joinable **and live joined** invites. A row reads
   "You're in this lobby" when status says the window is there (as today), and otherwise
   offers **Join**. The invite list shows Join on the same condition.
4. Nothing on the wire changes: no new message, no new field. An older build on the other
   side keeps working.
5. **Stored format.** `Joined` gains one field in `signal-state.json`. A newer build reads the
   old form (rule 1). An older build refuses a file that holds the new form
   (`SIGNAL_STATE_CORRUPT`, bytes untouched), exactly as multiplayer-m3.md D8 describes for
   `port-lobby`: going back to an older build needs the newer build again or that invite
   removed. Both Macs are updated together.
6. The invite book never answers "where is my window". Only status does (SL4).
7. **How long a dead lobby can still show Join.** A lobby that ends by Stop, by a closed
   window or by a crash is revoked by its host's app. Today that revoke is tried once, at a
   change or at the first look, and is lost if the relay is down. New: while the app holds
   sent join details for a lobby that no longer runs, it retries the revoke at each look until
   a relay accepts it. Worst case, when the host's app never comes back: the guest sees Join
   until the session's end time, at most 12 hours; pressing it answers `HOST_UNREACHABLE`
   ("the lobby may have closed") and changes nothing.

Depends on the game admitting the same join code again after a guest left (section 11). Only
the fake game is known to do so.

Tests: `signal_flow` unit tests for rules 1 and 2 (every cell of the table, and the old stored
form); a backend test that joins, goes home and joins again from one invite, and one for the
revoke retry; UI tests for rule 3.

## 7. SL3: the game tells nosblox who is in the lobby and why a join failed

The host's nosblox can show who joined (A7), and a failed join can report a typed cause (A10).
The launcher reads both contracts from BO2Rust source pin `b135b2fa` on `nosblox/invites`.
The source passed independent review and the new offline Mac fixtures. Seven other BO2Rust
failures reproduced at the original pin, including the Mac DX12 tests and an existing
countdown fixture. The BO2Rust review records the baseline and full test counts.

**Lobby state file.** The lobby server writes `<session>/lobby-state.json`, atomically
(temp file, then rename), at start and at every change:

```json
{"schema":"t6-lobby-state/v1","phase":"lobby","max":8,"host":1,
 "players":[{"seat":1,"name":"Mac 24GB"},{"seat":2,"name":"Mac 8GB"}]}
```

- At most 4 KiB. `phase` is `lobby` or `match`. `host` is a seat or null (for example while
  the owner's window is in a friend's lobby). The server finds the folder from its `--ready`
  path, as the window finds `control/` from `--connected`; no launch argument changes.
- nosblox reads it with the same bounds and strictness as the other session files. A missing,
  too large or malformed file reads as "unknown", never as an empty lobby.
- **Names are text from other players.** nosblox applies its own name rule to each
  (`session::player_name`, ports-m4.md SD12) before anything is shown; a name that does not
  pass makes the whole file "unknown". A name is never treated as proof of who a player is.
- Status includes `lobby` (phase, max, host seat, players) for a running lobby host. The
  desktop's status allowlist (`src-tauri/src/ports/view.rs`) and `api/types.ts` expose it.
- The BO2Rust page shows "In your lobby: Mac 24GB (you), Mac 8GB · 2 of 8". "(you)" is the
  seat that status reports for this PC's own window (`connection.player`), not a name match.
- Sent invites keep their own state ("Join details sent"). No Nostr message is added.
- The session-end code scan already covers every file in the session folder, so it covers
  this one.

**Typed failure detail.** The window's `status-<seq>.json` gains two optional fields for a
failed connect: `os_error` (number) and `ms` (how long the attempt took), in the snake case
its sibling fields use.
- nosblox's reader refuses unknown fields today, and a refused status file would make a failed
  join wait the full 90 s. So nosblox learns to read both fields **in or before** the commit
  that repins BO2Rust, never after.
- `LOCAL_NETWORK_BLOCKED` becomes: macOS, a failed join, `os_error` 65, `ms` under 1000.
- `control.rs` uses the typed fields from the command's status. The previous log-tail
  reader has been removed. Older runtimes without details still report their closed error code.

Tests: the fake game writes the file and the fields; parsing tests for bad files and bad
names; a UI test for the lobby line.

## 8. SL4: one owner for each fact (approved 2026-11-30)

| Fact | The only owner | Everyone else |
|---|---|---|
| Is a game running; where is its window | `__port-host` publishes `session-view.json`. The core applies process-liveness checks on each read. | CLI status and desktop read through `nosblox-core`; the desktop watcher checks every 2 s. |
| Who is in my lobby | `__port-host` publishes the admitted server roster in the same view (SL3). | BO2Rust page reads `session.lobby`. |
| May I join this friend's lobby | the invite book (SL2) | reads it |
| Is an action in flight | the app's task list | nothing stores it |

Rules:
1. No component stores another owner's answer beyond its cache time. In particular the invite
   book's `Joined` is history, not location (SL2 rule 6).
2. The app's session watcher is the one place that turns a status change into events. When
   `running`, `connection` or `lobby` changes it emits one change event; pages refresh on that
   event instead of each running its own timer. (L4, L6.)
3. A `state.discrepancy` diagnostics record fails the backend test it appears in. That
   detector lives in the desktop backend only, so this rule cannot apply to CLI-level tests.
4. Each rule that exists twice today (for example "replaced by a newer invite", in
   `src-tauri/src/signal.rs` and `inviteTimes.ts`) gets one shared test table that both sides
   must pass. Moving the rule to one side is allowed, not required.

## 9. SL5: how the work is run (proposed)

1. **The acceptance list is the goal.** Work stops when section 2 says done.
2. **A finding outside the list is logged, not fixed.** It goes to `docs/backlog.md` with its
   evidence. Emma ranks it. Exception: a finding that makes a listed row fail belongs to
   that row.
3. **Two fix rounds per row.** A third failure stops the work and goes to Emma with the
   evidence.
4. **Design check before code.** Every change names the rows of sections 3 and 4 it touches.
   A reviewer who did not write it tries to name a missing row. One review, one fix round.
5. **A report at the end of each phase, then stop.**
6. **Live runs follow the list.** A live run checks named rows in order and records each as
   pass or fail. It is not exploration.
7. **"Done" needs the row's own check** on the build that is deployed, written in MODLOG.

## 10. SL6: verification (proposed)

1. **One check command**, `scripts/check.sh` (a `.ps1` twin when Windows returns): `cargo fmt
   --check`, clippy with `-D warnings`, and the tests, for both workspaces, with `--offline`;
   then the front end's type check, lint and tests through `npx --no-install`. It prints one
   line per step and fails on the first failure. It is run before each batch of commits.
2. **The fake game learns the lifecycle table.** New behaviours in
   `crates/nosblox-core/tests/port_fixture.rs`, each added in the step that needs it: the
   friend's lobby ends after admission and the window returns home (L4); the lobby server dies
   while the window is away (L12); the lobby state file (L6); a full lobby and the typed
   failure fields (L13). New test: the session host is killed while the game runs (L11).
3. **A two-player run with no clicks, at CLI level.** One integration test drives two data
   folders on `127.0.0.1` through the real CLI and the fake game, the way
   `tests/port_cli.rs` already does for one join: both Play; B joins A; B goes home; B joins
   A again; B goes home; A joins B; A's lobby is stopped last. The test builds each join
   request from `port-invite`'s output (the two formats differ). It covers the CLI and
   session-host half of L1, L2, L3, L5 and L7. Target: under five minutes, part of
   `cargo test`.
4. **The app's half is covered by backend tests** with the stand-in CLI and the in-process
   relay: the invite book in L5, the watcher in L4 and L6, L8, L9, the revoke in L12, and the
   `state.discrepancy` rule. No automated test spans the app, the real CLI and a game in one
   run in the fixture suite. The [three-machine playtest](../playtest-bo2rust.md)
   drives the actual launchers, private-relay invitations, game clients, and
   authoritative spawns up to the handoff for a human to play.
5. **A crash hook.** The app, the CLI and the session host record a panic in diagnostics
   before they die. This is product code, but changes nothing a player sees.
6. **Contract samples**, with each BO2Rust repin (first in step 4): small sample files written
   by the real binaries at that rev (status, current, lobby state, DIAG lines), and a test
   that parses them. The fake game must produce files the same test accepts. These are
   protocol samples, not game content.
7. **The live run** covers A1–A13 and SD15 on a single candidate across both Macs and PC 1,
   plus the one L18 observation. Record the results in MODLOG and in section 2.

Not in this plan: hosted CI (a cost; Emma's call), simulated-network tools, a two-instance
run with the real game on one Mac.

## 11. What needs BO2Rust

BO2Rust is a separate repository with its own plan and gate (macos.md). nosblox never writes
to it.

| Need | For | Without it |
|---|---|---|
| `lobby-state.json` (`t6-lobby-state/v1`) | A7, A4 (host side), L6 | the host's page cannot show who is inside |
| `os_error`, `ms` in `status-<seq>.json` | A10, L13 | the log-tail reader stays; A10 rests on it |
| The lobby server admits the same join code again after that guest left | A6, L5 | Needs no change: seen live on the pinned build (2026-12-01 02:24:10Z, the 8 GB game rejoined the 24 GB lobby with the same join details and was admitted as player 3) |

One BO2Rust change and one repin carry these. A repin needs the usual native-hash approval on
each Mac.

## 12. Questions for Emma

1. **SL3 and one repin.** Approved in the 2026-12-04 consolidation request. Native-hash and
   live test approvals still apply.
2. **SL1 wording.** The dialog text and the note in section 5. Recommended: as written.
3. **SL5 work rules.** Recommended: adopt as written; they then go into AGENTS.md.
4. **What A8 covers** (the note under section 2). Recommended: the close button, Quit and the
   Dock's Quit must be safe (all three are built); a crash, a force quit and `kill` are the
   accepted limit "Stop, then Play".
5. **L18, a host who leaves a lobby with guests inside.** Recommended: observe it once in the
   final run and decide then; it is not in the acceptance list.

## 13. Build order (after Emma's read)

| Step | Content | Rows | Ends with |
|---|---|---|---|
| 1 | SL6 items 1, 3 and 5, and the L11 test that pins today's behaviour. Nothing a player sees changes | L1 to L3, L7, L11 | green check command |
| 2 | SL1, with its tests; one start script | A8, L8, L9, L16, L19 | green check command + the live A8 steps |
| 3 | SL2 and SL4, with their fixture and backend tests | A6, A4 (guest side), L4, L5, L12 | green check command |
| 4 | SL3: nosblox reads the new fields and file; then the BO2Rust change and repin; contract samples | A7, A10, A4 (host side), L6, L13 | green check command |
| 5 | One live run of A1–A13 and SD15 across both Macs and PC 1 after the fixture gates pass | all | result table; stop |

A test for a row is added in the step that builds the row, so the check command is green at
the end of every step.

Files expected to change:
- SL1: `apps/desktop/src-tauri/src/{main.rs,ports.rs}` (close request, own Quit item, reopen
  event, start-up look), a new front-end dialog, `apps/desktop/scripts/start-macos.sh`, and
  each Mac's `~/dev/start-nosblox.sh` (outside the repo).
- SL2: `crates/nosblox-social/src/signal/{flow.rs,store.rs}`,
  `apps/desktop/src-tauri/src/{signal.rs,ports.rs}`,
  `apps/desktop/src/components/{LobbyInvites.tsx,Invites.tsx,inviteTimes.ts}`.
- SL3: `crates/nosblox-core/src/ports/{session.rs,control.rs}`,
  `apps/desktop/src-tauri/src/ports.rs` (`status_view`), `apps/desktop/src/api/types.ts`,
  `manifests/bo2rust.json` (pin), the BO2Rust page.
- SL4: core `ports/session/view.rs`, desktop `ports/watcher.rs` and the port and invite pages.
- SL6: `scripts/check.sh`, `crates/nosblox-core/tests/port_fixture.rs`, a new CLI integration
  test, the three `main` entry points.

Work mode: standard, except SL1 rule 6 and anything that touches signing or start scripts,
which is checked against section 3 by a second reader. Iteration budget: section 9 rule 3.

## 14. Local match observations for history and invite snooze (unimplemented)

BO2Rust source reviews `d776ad5`, `715f2a1` and `b9fef744` provide bounded in-process
phase and terminal Free-for-All/Team Deathmatch outcomes. They do not expose those facts
to nosblox. The existing `t6-client/connected-v1` marker confirms admission only; it
does not bind PID, launch nonce, exact plan or lease. The reserved Internet pipes have
other duties and are not a common observation channel for host and guest.

Add a separate owner-only local status channel, scoped to the exact supervised child.
Give only the supervised child the publishing endpoint and nosblox the read endpoint;
same-user access alone does not establish the publisher. The supervisor binds the channel to
the child handle/PID, a fresh launch nonce, the approved plan and the active lease. Accept
only bounded, ordered observations for that binding and connection generation. On
reconnect, child exit or loss of lease, clear the current phase and invalidate old
observations. Expose typed phase and confirmed outcome only, not raw IDs, paths or
transport data. Do not infer match results from a process exit, parse logs or game
protocol traffic, or change the active game session.

History can retain a confirmed terminal outcome once per match; unknown or unsupported
outcomes create no entry. Snooze applies only to incoming invite alerts during a known
current match and ends on verified match end, return to lobby, or loss of current
observation. The inbox and invite delivery are unchanged.

Fixture gate before any live run:

| Case | Expected |
|---|---|
| Replay or wrong child, launch, plan, lease or connection | Ignore stale, duplicate and out-of-order data; do not restore a cleared state. |
| Host and guest, match to lobby and rematch | Each observes its own local phase; one supported terminal result per match, and no stale snooze on return. |
| Reconnect, exit, lease loss or denied access | Clear current phase and snooze; keep already confirmed history, but do not synthesize a result. |
| Permission scope | Unrelated processes cannot publish or read the channel; the launcher cannot publish, and its UI receives no raw binding data. |
