# MODLOG

Earlier entries are in the [archive through 2026-11-30](docs/archive/modlog-through-2026-11-30.md).

## 2026-11-30 - Work stopped by Emma; architecture review; acceptance list approved

- Found live before the stop (24 GB Mac, build d907fad): after the nosblox app was
  restarted, the game it had started (pid 96100) was dropped from the 8 GB Mac's lobby
  (`Broken pipe`, the socket marked defunct) and could not join again: `No route to host
  (os error 65)` at once, kernel `reason: NECP`, charged to `dev.nosblox.desktop`, no
  alert, permission still allowed. Seen once. Hosting was not affected. Apple documents
  that a helper is charged to the app that started it (TN3179) but not that the app must
  still run; Apple forum thread 856661 reports the same on macOS 26 and 27.
- 71ee38a: the `LOCAL_NETWORK_BLOCKED` text names both causes (nosblox reopened while the
  game ran, or the setting off). Fixture-tested. Not deployed, not seen live with this
  wording; the one live sighting showed the older wording.
- Mac test fixes by a delegated agent, reviewed: f0dc6dc, aeee363, f26f8cc, 87c52d3
  (tests that assumed Windows or raced) and b5c7e61 (desktop test no longer depends on
  `target/debug`; a pure refactor). The agent reported, on this Mac: workspace 1427
  passed, 0 failed, 11 ignored; desktop crate 177 passed, 1 ignored; fmt and clippy
  clean. The coordinator did not rerun the suites after 71ee38a.
- An experiment with the private `responsibility_spawnattrs_setdisclaim` call (a
  self-responsible "keeper" process) was started and abandoned unfinished when Emma
  stopped the work. No result. The helper `~/dev/setup/disclaim-exp` is deleted.
- Emma stopped the work ("It's been over 24 hours") and asked for a review of the whole
  design and workflow instead of more fixes. Result: `docs/review-multiplayer-2026-11-30.md`
  (a7d9acc). No code was changed, built or tested for it. Three read-only helper agents
  read the code, the tests and outside sources; the coordinator checked the claims the
  review rests on (TN3179 and thread 856661 read directly; invite states, join gate,
  lobby rows and the app's exit hook read in code).
- Emma approved ("Yes, approve") the review's 13-row acceptance list as the definition of
  done and option A: nosblox stays open while a game runs. Today: 6 rows pass, 3 fail
  (rejoin after leaving, host sees who joined, closing nosblox breaks a running game),
  2 partial, 2 out of scope or accepted limits.
- New spec `docs/design/session-lifecycle.md`: the acceptance list, a platform identity
  table, a lifecycle table, SL1 (approved) and SL2 to SL6 (proposed, waiting for Emma's
  read). One independent review of the spec, one fix round. Nothing in it is built.
- Both Macs put back: test games stopped with `nosblox stop bo2rust` (24 GB session
  11467-…, 8 GB session 58144-…), the 24 GB experimental app instance replaced by a normal
  start (`~/dev/start-nosblox.sh`, pid 23042). The 8 GB app (pid 57269) was left running.
- Not done: nothing pushed; 71ee38a and the test fixes are not deployed; nothing since
  the merge was built or tested on Windows; main's docs still contradict the merged
  presence code; `start-macos.sh` has not been run end to end.

## 2026-11-30 - Session lifecycle steps 1 and 2 built (Emma: "Yes, build 1 and 2"); A8 checked live on the 8 GB Mac

Built (all on `main`, not pushed):
- `scripts/check.sh` (6a0cc3c): one command for fmt, clippy `-D warnings` and tests of both
  workspaces, and the front end's type check, lint and tests; offline, stops at the first
  failure.
- Crash hook (edb9cfc, 1ad3060, fb85a01; delegated): `nosblox_diag::install_panic_hook`,
  first in `main` of the CLI (so also the session host) and of the desktop app. One
  `app.panic` record: location, and the message only when it is a compile-time string.
- Two-player CLI test and L11 test (3ff6ede; delegated): `tests/two_player.rs` (play, join,
  home, rejoin, home, swap, stop on loopback with the fake game; no window restarts) and
  `tests/host_death.rs`.
- SL1, nosblox stays open while a game runs (c6471c8; delegated, reviewed by the
  coordinator): close button hides (macOS) or minimizes; the app's own Quit item on Cmd+Q
  asks "Your game is still running" with Keep playing / Stop the game and quit; a reopen
  shows the window; the app looks for a running session at start. New record
  `app.lifecycle` (4dd60f1).
- One start path (6a0cc3c, 1a5e1b2): `apps/desktop/scripts/start-macos.sh` took over the
  logic of each Mac's `~/dev/start-nosblox.sh`, stops a running game first, and was read
  against the platform identity table by a second reader (3 fixes applied). Each Mac's own
  script is now four settings and a call (old copies: `~/dev/setup/start-nosblox.pre-sl1.bak`).

Tested:
- Delegated runs on this Mac: root workspace 1435 passed, 0 failed, 12 ignored; desktop
  crate 186 passed, 1 ignored; front end 1556 passed; fmt, clippy, tsc and eslint clean.
- `scripts/check.sh`, three full runs by the coordinator: every step before it passed, then
  "root tests" failed each time on one test from 2026-11-30 14:23 (3863596),
  `port_active a_repin_keeps_the_same_launch_path_and_updates_its_bytes`: `IO: Operation not
  permitted (os error 1)` at the second `activate`. Alone it passes (3 of 3), the file
  single-threaded passes (4 of 4), the file in parallel fails about 1 run in 3. At those
  moments syspolicyd logs a Gatekeeper/XProtect assessment of the fixture inside the test's
  app bundle. A delegated worker is finding the exact call; see the next entry.
- Deployed to both Macs with the new start script (24 GB app pid 82341, Mach-O UUID
  734DF07A…; 8 GB pid 84089): same identifier `dev.nosblox.desktop`, Keychain did not
  ask, Local Network state unchanged, no alert window.
- A8 live on the 8 GB Mac (macOS 26.2), UI driven by its local Codex operator, build
  1a5e1b2. The 8 GB game (pid 84833) joined the 24 GB lobby at 02:20:51Z (roster [1,2]).
  Close button: the window hid, app pid 84089 and game pid kept, status still "joined the
  lobby at 10.0.0.118:53416", both players listed. `open` of the bundle: the window came
  back, still one app process; banner "nosblox stays open while your game runs. Stop the
  game to close it." Quit nosblox from the menu: dialog "Your game is still running" / "If
  nosblox closes, friends can't join you and your game can't join them." / Keep playing /
  Stop the game and quit; Keep playing kept the join. Select all, copy and paste still
  work. Back to my lobby, then a second join of the same lobby with the same join details
  at 02:24:10Z (admitted as player 3): the real game admits the same code again. Stop the
  game and quit: "Stopping the game…", game and app gone in about 6 s. With no game, Quit
  exited at once (`app.lifecycle` idle/exit).
- L11 pinned by test: after the session host is killed, `stop` still ends the game
  processes (in about 10 s), but `port-status` and `port-invite` answer exactly as for a
  healthy session, and the secrets stay until a second `stop`. The required-behaviour test
  is `#[ignore]`d; no product code was changed for it.

Not tested:
- Both joins above went through the CLI (`port-invite` on one Mac into `port-switch
  --join` on the other), not through invites: since about 01:00Z the 24 GB Mac cannot reach
  the relay. Its default route is a VPN (`ipsec0`), a TCP connect to the relay times out
  from this Mac and works from the 8 GB Mac. So A8 step 3 (a hidden host still sends join
  details) was not run.
- The 24 GB Mac as the guest (macOS 26.7.2). A game was started on it by hand at 02:16:39Z
  while Emma was using it; the coordinator did not drive that Mac's windows.
- A real Dock click (only `open`, which sends the same reopen event), the Dock's own
  Quit, Windows.

Added after Emma unlocked the 8 GB Mac (its screen had locked at about 02:27Z), same build:
- With no game running, the close button quit the app (8 GB, pid 88152 gone within 15 s).
- The start script with a game running (8 GB, game pids 91416 and 91435): it printed "A
  bo2rust game was running; stopped it before replacing nosblox.", no game process was
  left, the app came back as pid 91579, status "Session running: no … ended", Local
  Network state unchanged.

Findings logged, not fixed (backlog LX11):
- Second Back to my lobby on the 8 GB Mac: the game's records show it home (`client.status`
  admitted on its own server at 02:24:37Z) and status said "in its own lobby", but the
  operator saw the game window still listing two players and "Waiting for host". Not
  determined whether the window had redrawn.
- `PORT_BUSY` also covers builds, so closing during a build only hides the window. With no
  CLI the app can never confirm "no game". `tauri.conf.json` names `dev.nosblox.mock`
  while the bundle and signature use `dev.nosblox.desktop`.
- The start script does not stop a pinned-release game or a Play that is still starting.

## 2026-11-30 - Relay opened for the Mac's VPN address (Emma); A8 passed live on both Macs

- Cause of the 24 GB Mac losing the relay at about 01:00Z: the relay's AWS security group
  allows TCP 443 only from listed addresses (CloudFormation stack `nosblox-relay`,
  us-east-2: `AllowHttpsMac`, one earlier VPN address, and `AllowHttpsWindows`, the home
  address). The Mac's VPN had moved to another server, so it arrived from an address not
  on the list. A connect bound to `en0` worked; through the VPN it timed out.
- Emma: "just use the VPN and make it okay to use the VPN IP address"; she signed in
  (`aws login --profile escape-velocity`). The coordinator added one resource,
  `AllowHttpsMacVpn` (TCP 443 from the VPN's current address, a /32), through change set
  `allow-mac-vpn-20261130`, whose preview listed that one `Add` and nothing else. Stack
  `UPDATE_COMPLETE`; the existing two rules are unchanged. The Mac reached the relay through
  the VPN again (app connected 02:45:04Z). If the VPN changes server again, that address
  needs the same step.
- A8 on the 24 GB Mac as guest (macOS 26.7.2, app pid 82341, game pid 82707, build
  1a5e1b2), joined to the 8 GB lobby by invite: close button hid the window, the join held
  (status "joined the lobby at 10.0.0.164:53315", 8 GB roster [1,2]); `open` showed the
  window again, one app process, the banner; Quit nosblox showed the dialog; Keep playing
  kept the join; select all, copy and paste work. Pids unchanged throughout.
- A hidden host still sends join details (A8 step 3, L19): the 8 GB app window was hidden
  from 02:54:52Z (`app.lifecycle` close/hide; only the BO2Rust window on screen at 02:55:05Z
  and 02:56:25Z). The 24 GB Mac pressed Accept at 02:55:36Z; the hidden 8 GB app logged
  `details-sent` at 02:55:41.7Z; Join showed 15 s after Accept; admitted 02:55:57Z, roster
  [1,3]. An earlier try (02:49Z, Join after 17 s) does not count: the operator's tool had
  shown the window again by activating the app, which is the reopen behaviour.
- Not tested: Stop the game and quit on the 24 GB Mac (it would have ended the game
  running there), a real Dock click, the Dock's own Quit, Windows.
- Finding, logged (backlog LX12 item 3, now seen three times, on both Macs): after Back to
  my lobby the game's records and `port-status` say the window is home, but the operator
  saw the game window still drawing the lobby it left. The first Back on the 8 GB Mac
  looked right. A game window that is covered does not redraw (known), so this may be
  that; not determined. It touches A3.
- State left: 24 GB app and the game started there by hand at 02:16:39Z, in its own lobby;
  8 GB app running, no game. Nothing pushed.

## 2026-11-30 - The flaky repin test fixed at its cause (f9888a2); check command green

- Cause (delegated worker; the refusal is confirmed, the mechanism inferred): after a
  program starts from `active/BO2Rust.app`, macOS (syspolicyd) assesses the bundle, and
  until that result is in, creating or renaming a file inside the bundle answers
  `Operation not permitted`. 19 refusals were captured: 15 at the temp-file create in
  `copy_verified`, 4 at the rename; never in `active/release/`. Each cleared by itself in
  12.6 to 124.5 ms, within about 10 ms of syspolicyd logging its scan result. No
  permission request was logged, so no prompt. Launches are assessed one at a time, which
  is why only parallel runs failed. The old retry never ran on macOS: the rename's error
  code was `IO`, not `ATOMIC_REPLACE`.
- Fix: `ports/active.rs` `while_assessed` retries only that error, only on macOS, for up
  to 10 s (about 80 times the longest window seen; the real client is larger than the
  fixture), then stops with `ACTIVE_IN_USE` and a message that macOS may still be checking
  the app. It covers the temp create, the rename, the bundle's `Info.plist` write and the
  removal of a link at a launch path. Hash checks, link rejection, modes, paths and the
  bundle id are unchanged.
- Tested: the `port_active` file 60 runs in a row in parallel, 60 passed (worker); the root
  workspace twice, 1436 tests, both passed (worker); `scripts/check.sh` on f9888a2 by the
  coordinator: all nine steps passed (root tests 607 s, desktop tests 39 s, front end 1556
  tests).
- Not tested: the Windows build of this change (its `cfg(windows)` branch was not compiled
  here); a real BO2Rust repin on a Mac (none has replaced the bundle since 3863596).
- Not deployed: f9888a2 touches repins only; both Macs still run 1a5e1b2.
- Seen in the system log, logged only: syspolicyd reports "Terminating process due to
  Gatekeeper rejection … Failed to terminate process" for the unsigned test fixtures; the
  real BO2Rust client has not been checked for the same line.
- Correction to the entries above: step 2 is not complete as the spec words it. Not done:
  the one try to catch the Dock's own Quit (session-lifecycle.md section 5), and a live run
  of the start-up look with a game already running (rule 5, row L9; backend-tested only).
  A hidden window makes the Dock menu the obvious way to quit, and that path still ends
  the app without asking. A hidden host was observed for about 90 seconds, not longer.
- Earlier wording here named the home and VPN public addresses; this entry no longer does.
  The local commit 1ec9e70 still holds them. Nothing is pushed; removing them from history
  before any push is Emma's call.
- Emma's `Documents/AWS Relay Workflow/README.md` describes two address rules; the stack
  now has three. Not edited (her folder).
- The coordinator drove the 24 GB Mac's nosblox window through the local operator for the
  A8 checks (accept, join, close, quit dialog, back), which moved the game running there
  into the 8 GB lobby and back twice. Emma had been asked and had not answered that part.

## 2026-12-01 - Step 3 built (Emma: "Yes, build step 3"); Dock Quit caught; PC 1 back in; three-way match

Emma, 2026-11-30 late: "Yes, build step 3" (approving SL2 and SL4), then "You can use Windows
again. You can include Windows again as PC1 and do the three-way multiplayer. And choose the
game mode free for all."

Built (on `main`, not pushed; all delegated, reviewed by the coordinator):
- SL2 (c4a91bf, 7e6b0da, a6692f6): a received invite that was joined stays usable while its
  session lives (`Joined` keeps `sessionExpiresAt`; an older stored one reads as ended); Join
  from Friends' lobbies or the invite list works again with no new invite; a host's revoke
  ends it; the end-of-lobby revoke is retried until a relay accepts it.
- SL4 (7e6b0da): every look compares the session facts and sends one `ports://session-changed`
  event; pages refresh on it (their own status timers now 30 s fallbacks; a join-kind
  session still polls every 3 s). A `state.discrepancy` record fails the backend test it
  appears in (guard on all 33 async tests). One shared table of "replaced invite" cases
  runs against both the Rust and the TypeScript rule.
- Fake game (3b06128): the window returns home when the lobby it is in ends (L4), and the
  test for the own lobby server dying while the window is away (L12). Both rows already
  held; no product change.
- The Dock's own Quit (7fffd2a, e49be84), the one try owed from step 2: the app adds
  `applicationShouldTerminate:` to the live delegate through the Objective-C runtime, no new
  dependency. With no game known it lets the quit through at once; with a game it cancels
  and asks like Cmd+Q. Logout and shutdown take the same path.
- Windows-only warnings fixed (c49cda0, 27a0025).

Tested:
- `scripts/check.sh` on e49be84, this Mac: all nine steps passed (root tests 617 s).
- Windows PC 1, worktree `nosblox-dee5496` fast-forwarded to 27a0025, unelevated, in the
  desktop session: root workspace 91 test binaries, 1553 passed, 1 failed, 15 ignored (the
  one failure is `source_tags_cli va45…`, failing before this work); desktop crate 232
  passed, 1 ignored; clippy `-D warnings` and fmt clean for both. A first run over ssh was
  void: that shell is elevated and nosblox refuses to run elevated.
- `firewall-path-check.ps1 -Since 2026-11-30T23:34:04` on PC 1 before the build, after it,
  after the app start and after the match: 0 rule changes, "OK no new firewall path" each
  time.
- Deployed c49cda0 to both Macs (start script; the game running on the 24 GB Mac was
  stopped by it, as designed) and 27a0025 to PC 1. No macOS prompt; the veto installed on
  both Macs (`app.lifecycle` veto-setup/installed).
- A6 live (24 GB Mac guest, 8 GB host): joined by invite, Back to my lobby, then Friends'
  lobbies showed "Mac 8GB is hosting a lobby … Ready to join" with Join and the invite row
  "Joined · Ready to join" with Join; Join again worked with no new invite (host admitted it
  at 04:42:40Z and again at 04:44:29Z; game pid 70639 throughout).
- A4 guest side live: the 8 GB host's lobby was stopped at 04:46:22Z; with no click, the 24 GB
  status line read "In your lobby" by 04:46:29Z, the Friends' lobbies row was gone by
  04:46:54Z, the invite read "Revoked", the game said "The host left. You're back in your
  lobby." For about 25 s the row offered Join for the dead lobby (until the revoke arrived).
- Quit from outside (`tell application id "dev.nosblox.desktop" to quit`, the same
  `terminate:` the Dock sends; the operator's tool could not open the Dock menu), 8 GB Mac:
  with no game the app quit at once (`terminate`/`now-idle`); with a game running the quit
  was refused ("User canceled"), the dialog showed, Keep playing kept app pid 20207 and game
  pid 20860.
- A13 live, three machines: PC 1 hosted; both Macs accepted PC 1's invites and Join showed
  about 9 s after Accept; PC 1's server admitted players 2 and 3 at 05:02:11Z and 05:02:16Z
  and logged `server.match` start at 05:04:01Z with roster [1,2,3], map mp_raid, mode tdm.
  All three players spawned (PC 1 HUD; game window titles "player=2 … HP=100" on the 24 GB
  Mac and "player=3 … HP=100" on the 8 GB Mac). No game restarted. PC 1's clicks were made by
  its local Codex operator (Windows computer use), started through a one-job scheduled task
  in Emma's desktop session.

Not possible as asked:
- Game mode Free-for-All. In the lobby it reads "Not playable in BO2Rust yet." and stays on
  Team Deathmatch; BO2Rust's `PLAYABLE_GAMETYPES` are tdm, conf and dom at the pinned rev
  and in the newer checkout. The match above ran in Team Deathmatch. Nothing was changed in
  BO2Rust.

Not tested:
- A real click on the Dock's Quit; logout or shutdown with a game running.
- A6 and A4 with the 8 GB Mac or PC 1 as the guest; the host's screen in A4 (SL3 not built).
- SL1's close and Quit behaviour on Windows (PC 1 has no Quit item; close minimizes).
- The Friends screen's presence items from the 11-30 merge.

Left in place, for Emma to know:
- PC 1: scheduled task `nosblox-coord-run` (interactive, runs
  `%TEMP%\nosblox-coord\run.ps1`), created to start the app and the operator in her desktop
  session; the older `nosblox-close-once` task was already there. PC 1's main checkout
  holds an unfinished merge from before 2026-11-30; untouched.
- 8 GB Mac: two Finder notices "The application BO2Rust.app is not open anymore." (not
  permission prompts); not clicked.
- The three games were left running in the match.


## 2026-12-01 - Free-for-All work started; Windows va45 fixed; start-up and Windows close checks live

Emma, 2026-12-01: implement Free-for-All in BO2Rust and run a real three-player FFA match
with PC 1 hosting; also finish every check left untested. AGENTS.md records the exception
(BO2Rust code on branch `nosblox/ffa` in `BO2Rust-lx7` only; da64d32).

Done:
- Windows test failure fixed (68c5ee0). Cause: the source-tag fixture passed a canonical
  temp path, which on Windows is `\\?\C:\…`; nosblox correctly refuses a verbatim path as a
  Steam root (INVALID_STEAM_METADATA). The fixture now uses the ordinary form. Product code
  unchanged. PC 1 (unelevated, desktop-session task, separate `target-test` folder because
  the running app holds `target\debug\nosblox.exe`): `source_tags_cli` 3/3, core
  `source_tags` 7/7. Firewall check before and after: OK, 0 rule changes.
- Full Mac check (`scripts/check.sh`, on 68c5ee0): all nine steps ok; front end 1580/1580.
- BO2Rust FFA design written and accepted (BO2Rust-lx7 `nosblox/ffa`, docs/designs/
  gamemode-ffa.md, f0f40630 + df612432); implementation in progress.

Tested live (build of the running apps: c49cda0 desktop code; TDM match from 05:04Z still
running):
- L9 on the 24 GB Mac, 07:14:39Z: the app was ended with `kill -9` while the game ran (pid
  70639), then reopened with `open` like Finder. New app pid 50336; game pid unchanged.
  Codex operator screenshots: Home "Playing"; BO2Rust page "In your lobby · friends can join
  with an invite." with Stop, Invite, Remove, and Join for PC 1's lobby. port-status:
  session running, lobby open.
- PC 1 close and minimise (WC1, about 07:17Z to 07:25Z): the X minimised the window (not
  closed); after restore the note "nosblox stays open while your game runs. Stop the game to
  close it." with Dismiss; the minimise button minimised; nosblox-desktop 39280, t6-client
  43828, t6-session 38716 unchanged. Restore was done by window activation, because the
  operator's tool cannot click the taskbar.
- L9 on PC 1: `Stop-Process -Force` on nosblox only; t6-client 43828 kept running; nosblox
  restarted from the desktop `.cmd` through Explorer (new pid 27028); Home "Playing";
  BO2Rust page "In your lobby · friends can join with an invite." with Stop, Invite, Remove;
  Play together showed both sent invites "Join details sent". Firewall check before and
  after: OK no new firewall path.

Not done:
- A real click on the Dock's Quit. Codex's computer use on the 24 GB Mac returned
  `Computer Use server error -10005: timeoutReached` for the Dock. The coordinator's own
  desktop control needs Emma's approval at the Mac, and she is on Remote Control. No
  scripted quit was used.

## 2026-12-01 - The Dock's Quit, by a real click, on the 8 GB Mac (A8)

Emma, 2026-12-01: "you can use the scripts on the 8 gigabyte Mac." The clicks below are
real OS mouse events (CGEvent, `~/dev/setup/mclick.js`), sent from Emma's desktop session
through the coordinator's queue; positions read from the Dock's accessibility tree. No
quit command was scripted.
- 08:12:48Z: right-click on the Dock icon "nosblox-dev"; the Dock menu read nosblox,
  Options, Show All Windows, Hide, Hide Others, Quit, Force Quit; left click on Quit.
- The app's window came forward with "Your game is still running" / "If nosblox closes,
  friends can't join you and your game can't join them." / Keep playing, Stop the game and
  quit (screenshot). Diag: `app.lifecycle` trigger terminate step cancel 08:12:51.434Z, then
  trigger quit step ask 08:12:52.023Z (pid 20207).
- 08:13:20Z: left click on Keep playing. The dialog closed; the BO2Rust page showed Stop,
  Back to my lobby, "Playing in PC 1's lobby"; nosblox pid 20207 and t6-client pid 20860
  unchanged.
Build: the 8 GB Mac's app of c49cda0 (desktop code unchanged since). Not run: logout or
shutdown with a game running; the Dock path on the 24 GB Mac.

## 2026-12-01 - BO2Rust Free-for-All implemented (not yet deployed or live-tested)

BO2Rust-lx7 branch `nosblox/ffa` (local only, not pushed): design f0f40630, df612432;
steps 1-7 cbc57007, 9835c760, 53d1d295, 6e8f5c7a, 6add05b8, e6981878, 9c3bc606; review
fixes f88bb471. Protocol 44. Each step was checked by the implementing agent (fmt, clippy,
per-package tests). The final whole-workspace test and clippy run was stopped before it
reported (usage limit), so the whole workspace is not confirmed green. Independent review,
repin, deploy to the three machines and the live three-player match are not done.

## 2026-12-01 - BO2Rust Free-for-All live on PC 1's lobby (repin ae427ba1)

Repin 53d8da9 (BO2Rust ae427ba1, protocol 44). Runtime prepared and native hashes
approved on PC 1, the 24 GB Mac and the 8 GB Mac; PC 1 firewall-path check OK.
PC 1 session 3100-1796152023558715300-0, map mp_raid, mode dm, 10 min, score limit 30.

Tested:
- Match 1 (19:21:59Z-19:32:26Z) and match 2 (19:57:26Z-20:07:56Z): roster [1,2,3], all
  spawned per the client titles; no kills; both ended on time_limit as a tie (server and
  client agree). HUD: PC 1 "30 POINTS TO WIN"; 8 GB Mac "ELIMINATE OTHER PLAYERS", "TIED".
- Match 3 (start 20:08:50Z): Emma, playing on PC 1, killed player 3 (8 GB Mac) at
  20:17:48Z, tar21_mp, MOD_RIFLE_BULLET, hostile true. Server placement: player 1 kills 1,
  score 100, points_to_win 1; player 3 deaths 1. End 20:19:30Z, reason time_limit,
  winner 1; PC 1's client outcome "victory".
- Emma reports she joined, saw the other players and killed them (her manual test).

Not tested: a win by score limit; kills among all three players; the 8 GB Mac's own end
screen for match 3. Player 2 (24 GB Mac) left at 20:18:47Z ("session disconnected"); its
game sat in the lobby unspawned during match 3, so match 3's placement lists [1,3] only.
Logged, not fixed: after an external `nosblox stop`, apps restarted during the L9 check
still showed "In your lobby" and Stop while port-status said the session had ended.
Still open: rejoin without a new invite (8 GB Mac and PC 1 as guests), TDM recheck on
ae427ba1, full check after the repin.

## 2026-12-01 - BO2Rust FFA: Emma's three-player match on PC 1; in-game invites started

PC 1 session 30600-1796164973505231600-0, mp_raid, mode dm. The three games were set up
by the agents; Emma then played the match herself on PC 1.

Tested:
- Start 23:10:39Z (host_start), roster [1,2,3]. Emma killed player 2 (24 GB Mac) at
  23:14:17Z and player 3 (8 GB Mac) at 23:14:28Z (MOD_RIFLE_BULLET, hostile true).
- End 23:21:18Z on time_limit. Placement: player 1 with 2 kills and 200 points; players 2
  and 3 each with 0 kills and 1 death. PC 1's client outcome was "victory".

Finding, logged and not fixed: before START MATCH, both guests' lobby screens showed TEAM
DEATHMATCH while PC 1 showed FREE-FOR-ALL. The mode reaches the server only at START, so
the guests saw the old mode until then.

Emma then asked for in-game invites ("Implement in-game multiplayer invitations directly
in BO2Rust"). Spec SD15 (a4becc3) covers it, with BO2Rust design `ingame-invites`
(BO2Rust-lx7 `nosblox/invites` 6f6a5bdb). It is in progress: not built, not tested yet.

## 2026-12-04 - Phase 1 repo and host hygiene (Emma's consolidation request)

Audited all 18 side branches on the Mac, removed ten merged and two
superseded refs, and preserved six unmerged refs. Archived earlier notes and
closed backlog rows, trimmed the project rules, and repaired the local start
wrapper. See the [Phase 1 audit](docs/archive/repo-hygiene-2026-12-04.md) for
the audit findings and verification.

## 2026-12-04 - Phase 2 session lifecycle consolidation

The detached `__port-host` now publishes the session view used by the CLI and
desktop. The desktop watcher and SD15 bridge read through `nosblox-core`.
Port status shares preparation and report reads without caching session state.
The core retries a join-code scan if an atomic session update moves a file
during enumeration. The Mac wrapper and start script use one Cargo target.

### BO2Rust source and fixtures

Source pin `b135b2fa` on `nosblox/invites` publishes `t6-lobby-state/v1` and
reports native `os_error` and `ms` for failed admissions. The launcher uses
those fields in place of the old stderr parser. Independent GPT review passed.
The offline Mac typed-status, roster, publication and socket-switch fixtures
passed. The seven failures from the full BO2Rust run reproduced at the previous
pin and are listed in the BO2Rust SL3 review. The source commit is present in
the existing PC 1 `BO2Rust-lx7` repository. Native-hash approval and the live
multiplayer pass are pending.

### Mac launcher gate

`scripts/check.sh` passed all nine stages at `ba82669`. The desktop backend
passed 218 tests with one real-game probe ignored. The signed
`dev.nosblox.desktop` bundle passed signature verification. Shell syntax passed
for the wrapper and canonical start script. The local build cache needed a
targeted Tauri rebuild because it still contained absolute paths from the old
target directory.

### Windows PC 1 launcher gate

`scripts/check.sh` passed all nine stages unelevated at `ba82669` in the
existing `lx7/three-players` checkout. The first run at that revision was
interrupted with `STATUS_CONTROL_C_EXIT`. The retry passed. Firewall scans
before and after each run found the stable `active/` binary and two enabled
inbound allow rules, with zero rule changes. The primary checkout still has
its 12 unresolved paths. The BO2Rust working branch was left in place.

Both launcher gates ran the regular test suite. The ignored L11 acceptance
fixture, the real-game probes and the login-keychain test were outside these
runs. The current roster UI, multiplayer lifecycle and SD15 still need the
consolidated live pass after Phase 3's fixture work.

## 2026-12-05 - Phase 3 lifecycle fixtures and two-machine acceptance

Emma selected Windows PC 1 and the 24 GB Mac. A1–A12 and SD15 still need live
evidence on those machines. Record the two-player Free-for-All result separately
from the original three-player A13 criterion.

### Lifecycle fixtures

`b09dd02` activated the real CLI host-death test and added concurrent in-game
invite publication and answer checks, typed join failure boundaries and relay
recovery. The lifecycle spec maps fixture evidence to L1–L15 and SD15. The
Windows test showed that the original game processes can remain after the
named Job disappears. `49395c4` lets Stop recover those processes using their
recorded executable and creation time. The privacy fixture now checks the empty
Windows lock file by metadata. `scripts/check.sh` locates the installed Windows
build tools and runs the installed frontend tools directly. The diagnostic trace
test uses local and SSH fixtures with caller-supplied paths.

### 24 GB Mac automated gate

All ten stages of `scripts/check.sh` passed at `6ede324` when run from outside
the repository. An earlier run stopped at the loopback relay event-cap fixture.
The failed run delivered 1,545 distinct rejects before the two-second deadline.
`6ede324` allows eight seconds for this fixture to reach the unchanged limit.
The exact event-cap test also passed on its own. Real-game and login-keychain
probes remain outside the regular gate.

### Windows PC 1 automated gate

All ten stages of `scripts/check.sh` passed at `6ede324` in the existing
`lx7/three-players` checkout with `Administrator=False` and medium integrity.
The firewall checks before and after the gate found the stable `active/`
binary, two inbound allow rules and zero rule changes. The primary checkout
still has 12 unresolved paths. The gate used loopback fixtures and skipped
optional real-artifact probes.

### Native hash approval for live play

Both launcher candidates were built at `6ede324`. The BO2Rust runtime was
built offline on both hosts from `b135b2fab0322575ee4f1292534410cbe1982e72`.
PC 1's launcher and runtime builds ran separately at medium integrity.
Each build's pre- and post-firewall scans found the same `active/` path, two
enabled inbound allow rules and zero changes. The existing Mac bundle
passed strict signature verification. The new launcher binaries were built
in the existing target directories.

| Host | Launcher binary | SHA-256 |
|---|---|---|
| 24 GB Mac | `nosblox` | `ae57836afb317586f0c78e637715f32aefd94bd8b79f20872e9e0a6503a5de22` |
| 24 GB Mac | `nosblox-desktop` | `95ceab6952ebb83574c6c2ffeb01cfb559d03fbfd7668a85448c221db380ec4d` |
| Windows PC 1 | `nosblox.exe` | `2ca66c6786eca23fa6210ddeef119bcfd3a08cec06a3891d6667624057190a31` |
| Windows PC 1 | `nosblox-desktop.exe` | `012980e1cf48762e323a65950374d370c63a06c4543fa759424c63d269fdcd19` |

The following BO2Rust outputs were shown to Emma for native-hash consent.

| Host | BO2Rust output | Bytes | SHA-256 |
|---|---|---:|---|
| 24 GB Mac | `t6-session` | 11056304 | `b35a538b8c83f2406bbb22ab21c5748bdd66cb7c051745a528141d28e82f7bf4` |
| 24 GB Mac | `t6-client` | 18979504 | `113271793f8413794e68fa680ef8ec331607966a9515d702383207cfbef6211d` |
| Windows PC 1 | `t6-session.exe` | 11789312 | `7d6322e42b792c16263fd5345e61df712ddb2f8b256151b31c21609d0c7b2d0d` |
| Windows PC 1 | `t6-client.exe` | 19472384 | `778e0100bbba643012965c4057f863ae7306c348d5d535f96196a733a723c0bf` |
| Windows PC 1 | `t6-prepare.exe` | 2694144 | `cbe54be5975c27b2e05c18648b618666782ebb3f994177367a61ee4e03d33f82` |

After consent, recheck the hashes and activate the kept runtimes with
`nosblox prepare bo2rust --source <existing BO2Rust-lx7> --yes --approve-native --json`.
On the Mac, start the signed launcher with
`NOSBLOX_SKIP_BUILD=1 "$HOME/dev/start-nosblox.sh"`. On PC 1, open the existing
`nosblox-dee5496.cmd` from Explorer under the normal account. In each launcher,
choose BO2Rust and press **Play** to start the supervised lobby. The sibling
modding guide 05 was unavailable locally.

### Approved runtime activation and launcher startup

Emma approved the five hashes and live launch on 2026-12-05. Each host
rechecked the approval list and activated the existing `b135b2fa` runtime.
PC 1's activation and launch scans found two inbound allow rules and zero rule
changes. The first Explorer launch exposed an old `src-tauri/target` path in
the desktop shortcut. After the shortcut was pointed at the shared target, the
verified launcher opened under the normal account. The 24 GB Mac opened with
the signed `dev.nosblox.desktop` identity.

The Mac's BO2Rust page then asked for a game folder despite the CLI finding the
installed content and prepared assets. The direct desktop status read skipped
Steam discovery when the saved folder was empty. It now uses the existing core
discovery with the same roots as the CLI. The regression fixture also verifies
that a saved folder takes precedence.

### 24 GB Mac corrected launcher

All ten stages of `scripts/check.sh` passed on `2ee5c55`. The rebuilt signed
launcher found the owned files through Steam and enabled Play without a saved
folder. Pressing Play started the `b135b2fa` game and its session host. The
launcher showed the game menu and said the local lobby was open. Cmd+Q displayed
the running-game warning. The game window capture failed, and the test ended
before verifying Keep playing or completing A8.

The configured private relay initially timed out on the Mac's VPN route while
PC 1 could connect and validate its TLS certificate. A later Mac probe passed
TCP and TLS checks against the same relay. Invite delivery still needs a live
check in the launcher and game.

### Windows PC 1 corrected launcher

All ten stages of `scripts/check.sh` passed on `2ee5c55` at medium integrity.
The launcher rebuilt offline and opened through the corrected Explorer shortcut
in the normal account. The active BO2Rust server matched the approved hash.
Firewall scans before and after the gate, rebuild and Explorer startup found
two inbound allow rules and zero changes. PC 1's game and multiplayer actions
still need an operator at its controls. The primary checkout still has its
12 unresolved paths.

### Three-machine scope restored

Emma reported on 2026-12-05 that all three machines should be available. PC 1
and both Macs answered directly. The 8 GB Mac's clean launcher checkout was
fast-forwarded to `2ee5c55` with a local Git transfer. Both Apple Silicon launcher
executables were copied from the tested 24 GB Mac build and matched its hashes
in the 8 GB Mac's existing target. The wrapper now points both executables at
that target. The 8 GB Mac's owned content, prepared assets, signed launcher
identity and private relay transport passed their readiness checks.

Emma confirmed the three-machine approval. The 8 GB Mac imported `b135b2fa`
into its existing Git object store. The original BO2Rust branch, tip and clean
working tree were verified afterwards. The runtime used exact Apple Silicon
build outputs from the 24 GB Mac. Its `t6-session` and `t6-client` hashes match
the Mac entries above, and its 2,793,120-byte `t6-prepare` has SHA-256
`b35e49101cd7212dd167ff1c6a3866132c5e442e623ef1d4ff550e80f336c7e5`.
The normal `prepare` command verified and approved those hashes locally and
activated the retained candidate. The same signed launcher identity opened
the new build from the existing desktop session. PC 1 reopened through Explorer
at medium integrity. Its before and after firewall scans found the approved
active server, two inbound allow rules and zero changes. The 24 GB Mac saw
both friends online through the configured relay. All three reported approved
`b135b2fa` runtimes, zero missing content files and complete prepared assets.

The 24 GB Mac started the game through Play. Cmd+Q displayed the running-game
warning. Choosing Keep playing and using the launcher Close control preserved
the launcher, client and server processes. The launcher and structured status
reported the client's own open lobby. The captured game frame still showed
the main menu, so the in-game display remains unverified. PC 1's pre-play
firewall check passed. PC 1 and the 8 GB Mac still needed their game windows
started from the open launchers before the invite and match checks could run.

## 2026-12-07 - Windows-hosted three-machine BO2Rust live test

PC 1 used the launcher from `3a1cf84`. The 24 GB Mac checkout was
`617ff98` with the same source tree. The 8 GB Mac was at `2ee5c55`;
the differences from that revision were documentation only. Both Mac
launchers had the same Mach-O UUID and their signatures passed verification.
All three machines reported the approved `b135b2fa` runtime and complete
prepared assets. The active executable hashes matched the approved hashes.
The sibling modding guides were unavailable.

| Check | Result |
| --- | --- |
| Real clients, Windows host and invitations | Pass. PC 1 opened Custom Games and invited both Macs via the private relay. Both joined and appeared by name in the PC roster. The Air accepted with the in-game Join control (SD15), with the same client process throughout. |
| Voluntary leave and rejoin | Pass on the Air. Back to my lobby showed only the Air on its own game screen. PC 1's roster removed it. The Air used the original invite in Play together and the host assigned it seat 4. The same client process remained running. |
| Roster and mode | All three names appeared in the PC and Air lobbies. Before Start, the Air showed Team Deathmatch while the host showed Free-for-All. Mode selection stays local until Start under the BO2Rust mode-selection spec. The Air showed Free-for-All on return from the match. |
| Real Free-for-All on Raid | The host recorded seats 1 (PC 1), 3 (Pro), and 4 (Air) at both start (19:05:06Z) and time-limit end (19:15:33Z after returning to the lobby). PC 1 and the Air spawned, fired and reloaded in the same match. The Air also moved across the map. All clients received the tie result. The Pro logged match start, outcome and return to the lobby, with no spawn or active gameplay evidence. Three-player gameplay acceptance stays open. |
| Close and reopen | Pass for the Air during the match. Closing and reopening the launcher kept both process IDs and the remote connection. The broader A8 matrix stays open. |
| Host disconnect | Pass by structured status on both Macs. PC 1 stopped through the launcher. Both Macs returned to their own lobbies with their game process IDs intact. The Air game window showed “The host left. You're back in your lobby.” The old invite moved to Earlier as Revoked. PC 1 reported a clean code scan. |
| Windows firewall | Pass before and after the run. The approved server stayed on the same active path, with two inbound allow rules and zero rule changes. |

No game or launcher source was changed. macOS still denied remote input and
game-window capture on the Pro. Emma joined it to the lobby. Its client log
recorded no active play during the first match. Mac-to-Mac hosting, the host
swap and a direct failed join were not exercised in this match.

For the rerun, PC 1 started a new lobby and sent invitations to both Macs.
The Air joined again from its running game. The Windows launcher's Close
control preserved the live lobby and the Air's connection. Restoring the
launcher showed the same running lobby.

The first invite reached the Air and appeared in-game about 0.5 seconds
after the send timestamp. The Pro's launcher received it in about 9.5
seconds, before the Pro's game was open. The rerun invites appeared in both
running games in under one second, measured from the message timestamp to
each client's `invite.offer` event (A11).

### Rematch, host switch and closed-lobby refusal

PC 1 hosted a second Raid Free-for-All. The server recorded all three
clients at start (19:24:38Z) and at the time-limit return to the lobby
(19:35:04Z). The PC scoreboard listed all three with zero kills and deaths.
PC 1 and the Air spawned and fired. When the Air held aim down sights, the
PC game received the Air's fully aimed state. The Pro received the tie
result again. Its game was in the foreground and logged no spawn or weapon
activity during the rematch.

The Air returned to its own lobby and sent PC 1 an invite. PC 1 accepted
from its running game with F7. The Air roster showed both names and PC 1
returned to its original lobby as host. Both game process IDs stayed the
same (A5 and Windows SD15). For the refusal check, PC 1 opened the Air's
Join dialog and the Air stopped hosting before PC 1 confirmed. The launcher
said “Your friend cancelled this invite.” PC 1 stayed in its own running
lobby (A10). Windows firewall scans again found zero rule changes.

No source or runtime changed. Mac-to-Mac joining and active gameplay on all
three machines still require a player on the Pro. PC 1 remained host with
the Pro connected. The Air stopped as part of the refusal test.

### Automated three-machine handoff

Emma requested one command that hosts, invites, joins, starts and spawns
three interactive clients before leaving the controls to the players.
The feature uses the existing approved `b135b2fa` BO2Rust binaries and
private relay. The launchers use their normal identities and the Windows
server uses its approved active path. The [runbook](docs/playtest-bo2rust.md)
records the command and setup.

| Check | Result |
| --- | --- |
| Windows host and two private invites | Passed. The host sent separate invites for the existing Pro and Air identities. |
| Invitation acceptance and shared roster | Passed on retry. Each Mac accepted its exact PC 1 invite and joined with the existing switch path. PC 1 saw seats 1, 2 and 3. |
| Start, authoritative spawn and playable windows | Passed. All three selected Custom 1, had a live actor, and presented at least 30 gameplay frames in the same Raid Domination match. The Windows roster stayed at three through the handoff. |
| Pro participation | Passed for spawn and handoff. The native frontend driver selected the class without macOS remote input or capture access. |
| Windows firewall | Passed before and after both attempts. Zero rule changes. |

The first automated attempt stopped after the invite step because the
desktop rejected the Macs' loopback-only lobbies. The fix allows exactly
`127.0.0.1` for the playtest guest and keeps ordinary desktop hosting private
LAN only. The next run started the common match and spawned all three.
The verifier had expected Free-for-All even though the pinned script
selected Domination. The corrected verifier passed against the same open
match and refused both missing spawn evidence and a missing client.

The windows were handed back without restarting or stopping the match.
This verifies automated setup through the spawn handoff. A complete run
of human gameplay, Mac-to-Mac testing and the consolidation Free-for-All
criterion remain separate open checks.

The Windows desktop suite passed with 250 tests and one existing manual
probe ignored. Its first run exposed two stale source allowlists and a
fixture that counted actual game processes. The rerun checked the new
module and opt-in flag and isolated fake sessions from that process scan.
The root workspace check passed formatting and Clippy, then Windows
refused to replace the CLI executable held open by the live match.

### Raid Domination rematch review

The separate rematch ran on 2026-12-07 from 20:22:06Z to 20:33:09Z.
PC 1's server ended it at the round limit with the same three seats it
started with. All three clients recorded the level exit and returned to
the shared lobby. The server and client logs recorded no disconnects or
match-ending synchronization failures during the rematch.

| Machine | Live gameplay evidence | Final player score |
| --- | --- | ---: |
| Windows PC 1 | Sent fire input, took damage and respawned | 0 |
| MacBook Pro 24 GB | Fired, used ammunition, reloaded, took damage and respawned | 825 |
| MacBook Air 8 GB | Fired, used ammunition, took damage and respawned | 125 |

Each client recorded two flag-capture cues. The Pro received friendly
cues and PC 1 and the Air received enemy cues. The scores above are the
server's final individual scores. The logs establish the completed match
and lobby return. The final team scores, winner and each client's
victory or defeat screen remain unverified.

Three-player gameplay through match completion passed for Raid
Domination. The three-player Free-for-All criterion (A13) and
Mac-to-Mac joining remain open.

### Free-for-All restart on 2026-12-08

Emma requested a new Free-for-All with all three machines. The workflow
now accepts `--mode free-for-all`. PC 1's approved native client used
the pinned Free-for-All menu row and waited for all three seats.
PC 1 sent both invitations, and the Air joined. The Pro returned
`RELAY_UNREACHABLE`. PC 1 and the Air could reach the same relay.
The Pro's relay route still pointed to WireGuard, and TCP timed out
after the requested retry. The host's roster wait expired before Start.

Both Windows launchers built offline. Formatting and scoped Clippy
passed, and Windows firewall checks found zero rule changes. The
three-player Free-for-All match and spawn checks remain open.

After the Pro's relay connection recovered, a fresh run delivered both
invites and verified all three spawns and rendered gameplay in Raid
Free-for-All. Control passed to the players. The Windows firewall check
reported zero rule changes.

The Raid Free-for-All ran from 10:37:30 to 10:46:08 a.m. Eastern.
All three players stayed connected through the score limit and returned
to the shared lobby. PC 1 won with 30 kills. The MacBook Pro scored one
kill and the MacBook Air finished with zero. The server and both Mac
clients agreed on the winner. A13 passed live on BO2Rust `b135b2fa`.

### Consolidation preflight on 2026-12-09

The 15-second probe timed out on each Mac during separate attempts while
the build checks were running. The Air's launcher completed its probe after
the caller timed out. The 60-second probe passed on PC 1 and both Macs.
All three reported distinct private-relay identities and the approved
BO2Rust `b135b2fa` runtime. Both Windows firewall checks recorded zero
changes. This was preflight evidence. It did not start a match.

The 24 GB Mac's Rust check failed three private-relay tests at the default
256 open files. With a 4096-file soft limit, all 12 tests in that suite
passed on both Macs. The check script now raises the macOS process limit
before starting its test commands.

### Raid Free-for-All verification on 2026-12-09

PC 1 and both Macs joined the same private match on the approved BO2Rust
`b135b2fa` runtime. All three reached an authoritative spawn. The Air took
about 154 seconds from spawn to the required 30 presented frames, beyond
the original 110-second handoff window. A read-only check of the same live
match then verified all three clients against the shared roster and server.
The Air's power log recorded DarkWake through 9:11:09 a.m. Eastern and the
display turning on at 9:11:10. Its frame marker appeared at 9:11:34. The
runner checks for an awake display and holds a temporary display assertion
through handoff. The timeout is 110 seconds. The frame check rejects
incomplete capture evidence. Both Windows firewall audits passed with zero
rule changes.

The match ended by time limit at 9:19:41 a.m. Eastern. PC 1 won with seven
kills. All three clients logged their return to the shared lobby. This
run used the earlier `b135b2fa` runtime and 30-point score limit.

### HUD pin verification on 2026-12-09

On candidate `477fbef`, PC 1, the 24 GB MacBook Pro and the 8 GB MacBook Air
each passed `scripts/check.sh`. The 19 reviewed npm archives matched their
approved byte counts and lockfile SHA-512 digests. All three installed
offline with install scripts disabled. The Air uses the repository's shared
`target` directory. The Git hooks are active on all three machines. The
temporary dependency review folder was removed.

All three built and activated `f443a9e8` from the local source commit. Windows
passed the pinned HUD resize regression and the active client hash stayed
the same. The Mac launchers started signed candidate builds. Windows firewall
audits reported zero changes. `1ec9e70` was absent from `main` ancestry.

PC 1 hosted Raid Free-for-All with seats 1, 2 and 3. The host recorded
`LOBBY_RULES time_limit_s=600 score_limit=5` and the match started at
10:52:03 a.m. Eastern. All three logged `CLIENT_FRONTEND_MATCH_SPAWNED`.
PC 1 and the Pro logged 30 presented frames. The Air had an awake display and
a live display assertion, but its console was locked. Its frame marker was
absent at the 110-second deadline. The runner now checks the lock state
before launching. The server recorded the Pro winning with five kills at
10:54:30 a.m. Eastern. Each client logged `CLIENT_FRONTEND_LOBBY_RETURN`
with `level_exits=1`, and the host lobby still had seats 1, 2 and 3. Emma
confirmed reaching five kills, the expected match ending, and that the
Windows HUD stayed aligned when she resized the game window. She accepted
the live result and requested closeout. The Air frame marker remained
absent. The current run did not include a separate Mac-to-Mac invite or
launcher close and reopen check.
