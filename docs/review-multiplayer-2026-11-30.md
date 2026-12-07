# Multiplayer architecture and workflow review (2026-11-30)

Status: **Emma approved the acceptance list (5.4) and option A (5.2) on 2026-11-30 ("Yes,
approve").** Rows 12 and 13 stand as written there. Nothing here is built yet. The other
proposals (5.2 B, C, D and 5.3) go into `docs/design/session-lifecycle.md` for her read.
Requested by Emma on 2026-11-30 ("Comprehensive Architecture Review of NosBlox Multiplayer").
Code read at commit `71ee38a` (`main`, not pushed). No code was changed, built or tested for
this review.

How it was made: the coordinator read the specs, the commits and MODLOG. Three read-only
helper agents mapped the code, the tests and outside practice. Their key claims were checked
against the source (marked **checked**). Evidence levels are stated: *read in code*, *seen
live*, *documented by Apple*, *inferred*, *untested*.

## 0. Read this first

**Left running, not cleaned up.**
- 24 GB Mac (checked with a process list while writing this): an experimental copy of the app
  (pid 11161, started through a test helper, not the normal start script) and a game started
  from it (session host 11469, server 11493, window 11579). The helper
  `~/dev/setup/disclaim-exp` is still there.
- 8 GB Mac (as last seen, not rechecked): the normal app, a game in its own lobby, and a sent
  invite still waiting for Mac 24GB.
- Nothing was restarted because you were using the 24 GB Mac. Default: the coordinator
  restores the normal state on both when you say go.

**The short answer.** The join-and-play core works. The work never ended for five structural
reasons (section 1), not because of many unrelated bugs. Three goal-relevant defects remain
(section 4.4). The plan (section 5) fixes them with a fixed checklist and a stop rule.

## 1. Architecture: what is structurally wrong

### 1.1 How it works today (read in code)

```
nosblox app (Tauri)                      one per Mac; holds identity, invites, UI
  └─ nosblox CLI                         one short run per action (Play, Join, Stop, status)
       └─ session host (__port-host)     detached; lives as long as the game
            ├─ t6-session                the player's own lobby server
            └─ t6-client (BO2Rust.app)   the game window
```

- Every player is a lobby host. Join moves the running window to the friend's server through
  files in `sessions/<id>/control/` (ports-m4.md SD13).
- Invites travel over the Nostr relay. Join details are the host's LAN address, port and
  code, copied into the invite after Accept.
- The app does not hold the game. It learns about it by running `port-status` (the CLI reads
  files) every few seconds.
- By design the session host "outlives the CLI and the desktop" (macos.md line 134).

### 1.2 The five structural causes

**S1. There is no lifecycle model.** Six processes on two machines plus a relay, and the specs
describe the happy path and error codes only. No page lists the events (app quits, host
leaves, guest rejoins, laptop sleeps) with the expected behaviour. So each event was found
live, one at a time. The matrix in 1.3 is that missing page.

**S2. OS process identity was never a design input.** Four separate surprises in two days were
the same class: the OS ties a permission to *which program this is*, and we changed that
without knowing.

| Permission | What the OS keys it on | Found | State |
|---|---|---|---|
| Windows Firewall (incoming) | exact path of the .exe | 11-30, repeated prompts | fixed: one `active/` path |
| macOS Keychain | code signature | 11-29, repeated prompts | fixed: one signing identity |
| macOS Local Network (outgoing only) | the app that started the process chain ("responsible code"), by signature and build UUID; in practice that app must also still be running | 11-30 | half fixed: owner is right, lifetime is not |
| macOS window automation | app bundle | 11-30 | fixed: game runs from `BO2Rust.app` |

Apple documents the first half of the Local Network rule (TN3179, **checked**). The "must still
be running" half is undocumented: we saw it once, and an Apple forum thread reports the same
on macOS 26/27; Apple's engineer called the theory reasonable and confirmed no mechanism
(thread 856661, **checked**).

**S3. An invite is a one-time copy of an address, not a pointer to a lobby.** (**checked**:
`signal/flow.rs:93-99`, `src-tauri/src/signal.rs:1322-1338`, `LobbyInvites.tsx:47-62`.)
- `Joined` is a final state. After leaving or being dropped there is no way back in without
  a new invite. This is why the "Friends' lobbies" row vanished in the last test. It is the
  design, not a merge regression.
- The host has no path to learn that the guest joined. No message type and no roster exist.
- The address is fixed when Play is pressed. An IP change makes every sent invite wrong.
- Stale lobbies needed three separate clean-up rules this weekend.

Steam, Discord and others invite to a lobby ID that the host keeps current and that is
resolved when Join is pressed (section 2.3).

**S4. The same state lives in up to seven places, with no owner.** The window's real lobby,
`control/current.json`, the `port-status` cache (2 s), the page's poll (5 s), the invite book,
the app's in-memory `PortRuntime`, and the front end's task list. Seven fixes on 11-30 were
patches that reconcile two of these (listed in 4.2). The session host is the only process that lives exactly
as long as the game, and it only logs what it sees.

**S5. Defects can only be found live, slowly, on your machines.**
- No CI, no hooks, no single check command. Six Mac test failures sat unnoticed until 11-30.
- The fake game used by tests cannot simulate a host leaving, a roster, a full lobby or a
  dead session host.
- No test covers "the app exits while a game runs". MODLOG listed that as "not tested" on
  11-29 (line 1520) and nobody closed it. It is the defect that stopped us on 11-30.
- Per Apple, anything started from Terminal or SSH is exempt from Local Network privacy
  (TN3179). So no shell-driven test can ever see this class of failure.
- A live round means UI driving on two or three machines. The coordinator's estimate is 10 to
  20 minutes per round; it was not measured.

### 1.3 Lifecycle matrix (the missing page)

"Fixture" means a test with the fake game. "Live" means seen on the real Macs.

| # | Event | Spec | Automated test | Live | Verdict |
|---|---|---|---|---|---|
| 1 | Play opens own lobby | JF2 | fixture | yes | works |
| 2 | Invite, Accept, Join while both games run | SD13, SD14 | fixture + backend | yes, both directions | works |
| 3 | Start a match with a guest | game's own | none | yes | works (live only) |
| 4 | Guest presses Back to my lobby | SD13 | fixture | yes (LX7) | works |
| 5 | Host leaves while guest is joined | one sentence in SD13 | none; fake game cannot do it | yes, guest side | game recovers; guest's page catches up by its 5 s poll; no launcher code reacts; the invite stays "Joined"; host side unchecked |
| 6 | Guest rejoins the same lobby | nothing | core only | **fails** | defect, by design (S3) |
| 7 | Host sees who joined | nothing | none | **fails** | gap (S3) |
| 8 | Players swap who hosts, same run | implied | none | yes | works (live only) |
| 9 | nosblox quits, crashes or is redeployed while a game runs | "outlives the desktop"; nothing on what must still work | none | **fails on macOS** | defect (S1, S2) |
| 10 | Reopen nosblox, find the running game | nothing | partial | partly | works through files; never run as a check |
| 11 | Session host dies while the game runs | nothing | none | never | unknown |
| 12 | Game window crashes or is closed | JF2 | fixture | not checked | works in tests |
| 13 | Join fails: unreachable, wrong build, blocked | failure table | fixture | blocked seen once | works; "lobby full" is text-only |
| 14 | Two joins, or Join during Play | SD13 | fixture + unit | no | works in tests |
| 15 | Relay slow or dropped | m3 relay budget | in-process relay | yes (LX9) | works |
| 16 | Rebuild or redeploy: no new OS prompt | LX8, LX10 | none | yes | works; the repo's `start-macos.sh` was never run end to end |
| 17 | Sleep, wake, Wi-Fi or IP change while hosting | nothing | none | never | unknown |
| 18 | Windows after the 11-30 merge | n/a | not run | not run | not tested (PC 1 excluded) |

### 1.4 Smaller conflicts found

- **Two start scripts.** The tested one is `~/dev/start-nosblox.sh` on each Mac, outside the
  repo. The repo's `start-macos.sh` is untested end to end.
- **Docs contradict code.** The merged presence redesign (368eb4e) has its spec only on branch
  `wip/presence-20261129`. A stale comment still says "Playing BO2Rust" (`ports.rs:2390`).
- **The game contract is unchecked.** nosblox and BO2Rust agree through files and log lines.
  The fake game encodes what nosblox *believes* the game does. `LOCAL_NETWORK_BLOCKED` depends
  on one English log line and a timing rule (`control.rs:310-378`). BO2Rust was repinned four
  times in two days.
- **A comment promises code that does not exist** (`ports.rs:2095`: status "marks its invite
  joined"). If the app dies right after a join, the invite stays "Join".
- **No WAN play.** LAN only, by your decision D4 (2026-10-09). Not a defect for this goal.

## 2. What established projects do

Sources are listed in section 7. Items marked *unverified* could not be sourced.

### 2.1 Game outliving the launcher

| Project | What it does |
|---|---|
| Prism Launcher (Minecraft) | Its exit check needs zero running instances and zero open windows. The effect of its "close after launch" settings was not verified. |
| Lutris | Can hide its window on game start. Quits only when hidden with no game or download running. |
| Heroic | Close hides to the tray when that setting is on. Quit asks first for a lock file or active downloads; whether that covers a running game was not verified. |
| Steam | A game cannot start without the running Steam client. |
| Airshipper (Rust) | Spawns the game detached and keeps reading its output. |
| Apple (forum reply) | Launch-then-exit "isn't really something we encourage on the Mac". |

None of the fetched sources shows a launcher re-attaching to a game after a restart. Staying
alive while a game runs is what Lutris does and what Prism's exit check implies.

### 2.2 macOS Local Network (Apple TN3179, checked)

- Only **outgoing** LAN traffic needs the permission. Listening and accepting does not. This
  matches what we saw: a host is never blocked.
- A helper started by an app is charged to that app.
- Terminal, SSH, root and launchd daemons are exempt. Launchd agents are not.
- If access becomes denied, an open LAN connection is closed. This matches the dropped guest.
- The system may deny the first attempt before the user answers the alert. Apple says to
  retry.
- A separate bundle started through Finder, `open` or `NSWorkspace` is its own responsible
  app (Qt write-up; Apple forum). That it then gets its own Local Network entry is *inferred*.
- The private "disclaim" call exists and Chromium, Firefox and LLDB use it. Whether a
  disclaimed process keeps LAN access is *unverified*; one Apple thread suggests it loses it.

### 2.3 Invites and joining

- **Steam:** the invite carries a lobby ID. A running game gets a "join requested" callback;
  the lobby is looked up at join time and dies when empty.
- **Steam rich presence / Discord:** the host publishes a join secret and keeps it current.
- Common rule: **the join target is an ID the host keeps current, not an address frozen in
  the invite.** Rejoining is just joining the same ID again.

### 2.4 Connections

- Valve GameNetworkingSockets, quinn and renet model explicit states (connecting, connected,
  closed by peer, problem detected locally) and return a **typed end reason**.
- nosblox today reads a text log and guesses. The typed reason should come from the game in
  its status file.
- NAT traversal (iroh, libp2p) is out of scope under D4.

### 2.5 Testing

- Fault tools exist for this: `turmoil` and `madsim` (simulated network and crashes in Rust),
  Toxiproxy (TCP faults), `proptest-state-machine` (random event sequences against a model).
- The cheapest fit here is none of them yet: first make the fake game able to play the events
  in the matrix.

## 3. Workflow: why problems were missed

### 3.1 What exists and is used
- **Static checks:** clippy is set to warn for the workspace (`Cargo.toml:18-19`). The strict
  form (`-D warnings`) is only a command people run by hand. The desktop crate is a separate
  workspace with no lint settings. TypeScript runs in strict mode with ESLint's recommended
  sets. There is no `clippy.toml`, no `rustfmt.toml`, and no dependency audit for nosblox's
  own code (the one that exists scans an upstream port).
- `cargo fmt`, clippy and tests (about 1,427 workspace tests, 177 desktop, 1,544 front end),
  run by hand.
- A diagnostics system with IDs that follow one action across app, CLI, session host and game.
- MODLOG and the backlog, kept up to date.

### 3.2 What exists and is not used well
- **Diagnostics are write-only.** No test or script asserts a flow from them. A detector for
  disagreeing state exists (`state.discrepancy`) and nothing fails on it. `diag-trace.py` has
  PC 1's paths hard-coded.
- **The stop rules in AGENTS.md were not applied.** "Stop After", "Minimum Win" and "a finite
  review iteration budget" exist. No LX row names a budget or a review. LX6 and LX7 have no
  backlog row at all.
- **"Not tested" notes had no owner.** The app-kill test was listed open on 11-29 and again on
  11-30.
- **"Done" was declared on the happy path.** LX10 said "done (tested live)" an hour before the
  restart defect appeared.

### 3.3 What is missing
- Any automatic run of the checks; one command that runs all of them.
- The same tests on both systems. Core has about 115 Windows-only tests and 14 Unix-only.
- A fake game that can play rows 5, 6, 7, 9 and 11 of the matrix.
- A test that goes app backend, real CLI, fake game in one run.
- A scripted two-player run on one Mac (two data folders, loopback), with no clicking.
- A crash hook: a panic in the app, CLI or session host is not recorded.
- A design step that asks "which lifecycle events and OS identity rules does this change
  touch?" before code is written.

## 4. The last 48 hours

Numbers (git): 91 commits from 11-29 00:33 to 11-30 19:16; 159 files, +23,302 / −3,056 lines
(this includes the 8 commits merged from PC 1); 4 BO2Rust repins; 18 commits that touch only
MODLOG or the backlog.

### 4.1 Implemented and verified live
- Join without restarting the game, both directions, both Macs, with matches played.
- One firewall path (PC 1). One signing identity (Macs). Local Network belongs to nosblox,
  one Allow per Mac, kept after a rebuild.
- Relay delivery in seconds. In-game names. Three players in one match (with PC 1).

### 4.2 Root cause or symptom

| Change | Kind | Note |
|---|---|---|
| SD13 lobby switch (e8837d9 and after) | root cause | replaced the 11-29 rule (7cfed25) one day later |
| One firewall path (99b98dd, 0d189c5) | root cause | class S2 |
| Fixed signing identity (d2de163) | root cause | class S2 |
| Start with `open` (3027726) | root cause, incomplete | fixed owner, exposed lifetime (row 9) |
| Relay tag order, wake scan, reconnect | root cause | |
| VPN address bind (562cf2c) | root cause | one case of "address fixed at Play" |
| `LOCAL_NETWORK_BLOCKED` (4d66c3a, 71ee38a) | **label on a symptom** | reads a log tail; no fix behind it |
| Stale lobby rules, "You're in this lobby", status name, My games and tile state, invite read rule, polling (451830d, a047042, ebf98f2, 0754cf6, f3305bb, 22b3ebf, 19ab73e) | **patches** | seven commits around S3 and S4 |
| Diagnostics crate, tiles, toasts, names | side work | asked for, but not the join goal |
| Six Mac test fixes (f0dc6dc to b5c7e61) | debt repayment | class S5 |

### 4.3 Regressions and risks from recent changes
- **Not a regression:** the missing "Friends' lobbies" row. Presence never fed those rows
  (**checked** in the 368eb4e diff and `LobbyInvites.tsx`).
- **Risk:** nothing since the merge was built or tested on Windows.
- **Risk:** main's docs do not describe the merged presence behaviour.
- **Not deployed:** 71ee38a and the five test commits. The Macs run d907fad builds.
- **Not recorded:** MODLOG lacks the restart finding, 71ee38a and the five test commits.

### 4.4 Open issues that matter for the goal

Confirmed defects:
1. **Quitting or reopening nosblox breaks a running game's joins (macOS).** Seen once; matches
   an Apple forum report. Mechanism inferred.
2. **No rejoin after leaving.** Read in code.
3. **Host never sees "Joined".** Read in code.

Not product defects:
- Codex cannot click a hidden game window (test tooling).
- `source_tags_cli` failure and the `mixed_nip17…` flake (unrelated tests).

Unknown, never tested: rows 11 and 17 (session host death; sleep and network change).

Assumption to drop: the "keeper" idea using the private disclaim call. Untested, unsupported
by Apple, and no project in the research uses it for this.

### 4.5 Why testing kept growing
1. The goal ("works like a proper game") had no finite checklist, so it could not be finished.
2. Every live run was exploration, so every run found something.
3. Each finding was fixed at once instead of being logged and ranked.
4. Each fix needed a deploy to two or three machines and a slow UI retest, which explored again.
5. The coordinator's own error: at hour 24 it started an experiment on a new fault instead of
   stopping to report.

## 5. Improvement plan

### 5.1 Rules for the work (apply first, cost nothing)
- **One checklist.** The acceptance list in 5.4 is the goal. Done means every row passes or is
  marked "accepted limit" by Emma.
- **Findings outside the list are logged, not fixed.** They go to the backlog. Emma ranks them.
- **Two fix rounds per row.** A third failure stops the work and goes to Emma.
- **A report at the end of each phase, then stop.**
- **Design check before code.** Each change names the matrix rows and identity-table rows it
  touches. A reviewer who did not write it must try to add a missing row.

### 5.2 Structural changes

**A. The app stays open while a game runs** (fixes row 9; closes most of S2).
- Closing the window hides it. Quit asks: "Stop the game and quit" or "Keep playing".
- On start, the app looks for a running game at once.
- A deploy stops the game first, or waits.
- Why this one: Lutris works this way and Prism's exit check implies it, Apple's engineer
  advises against launch-then-exit on the Mac, the forum poster's fix was to keep the launcher
  alive, it needs no new permission prompt, and the app already delays its exit for presence
  (`main.rs:111`).
- Limit: if the app *crashes*, the game can still host but cannot join until restarted. The
  existing message already says so.

Alternatives, not recommended now:

| Option | Gain | Cost |
|---|---|---|
| B. Start the game as its own app (LaunchServices) | survives an app crash | one more Allow per Mac (your call); session host stops being the parent; inferred, untested |
| C. Background agent owns sessions | survives quit | largest change; installs a login item; agents are not exempt |
| D. Private "disclaim" keeper | none proven | private API; unverified |

**B. A lobby is a lasting thing; an invite is a ticket to it** (fixes rows 6 and 7; closes S3).
- An accepted invite stays usable while that lobby lives. `Joined` is no longer final.
- The host's own game server is the truth about who is inside. The host's screen reads it
  locally. No new Nostr message.
- Needs a spec amendment (multiplayer-m3.md, ports-m4.md) and possibly a small BO2Rust change
  to expose the roster. BO2Rust has its own gate.

**C. One owner for session state** (closes S4).
- The session host writes one small "session view" file: where the window is, the lobby,
  who is inside, the last typed failure.
- The app, the pages and the invite screens read only that. The reconcile patches go away.
- The game reports a typed failure reason, so nosblox stops reading log text.

**D. One lifecycle page in the specs** (closes S1): the matrix in 1.3 and the identity table
in 1.2, kept current. New platform work (Windows return, a third machine) starts there.

### 5.3 Verification changes
- **One check command** for fmt, clippy, all tests and the front end. Run before every commit
  batch.
- **Teach the fake game the matrix:** host leaves after admission, roster, full lobby, session
  host death.
- **A scripted two-player run on one Mac** (two data folders, loopback, no clicks) covering
  rows 1, 2, 4, 5, 6, 8, 10. Target: under five minutes.
- **A crash hook** in app, CLI and session host that writes to diagnostics.
- **Diagnostics as checks:** the scripted run fails if `state.discrepancy` fires.
- **Live checks shrink to what only a real app can show:** rows 3, 9, 16, once per release
  candidate, from the fixed list. Shell-started runs cannot check row 9 (Apple exempts them).
- **Later, your call (cost):** hosted CI on macOS and Windows. Not needed to start.
- One start script: the repo's. The per-Mac copy becomes a thin wrapper.

### 5.4 Acceptance list (proposed definition of done)

| # | Check | Today | Seen on |
|---|---|---|---|
| 1 | Either Mac hosts; the other joins by invite while both games run; no restart | pass | live, both Macs, the build committed as 3027726, and d907fad |
| 2 | Host starts a match; both players alive | pass | live, both Macs, the build committed as 3027726 |
| 3 | Guest goes back to own lobby | pass, recheck once | live in LX7 (11-30 early), an older build |
| 4 | Host leaves; guest lands in own lobby; both screens show it | partial | game and guest page seen live (d907fad); host screen unchecked |
| 5 | Players swap who hosts in the same run | pass | live, both Macs, the build committed as 3027726 |
| 6 | Guest rejoins the same lobby without a new invite | **fail** | live (d907fad) and read in code |
| 7 | Host's screen shows who is in the lobby | **fail** | read in code; open in backlog LX9 |
| 8 | Closing or reopening nosblox never breaks a running game | **fail** | live once, 24 GB Mac (d907fad) |
| 9 | Rebuild and redeploy cause no new OS prompt | pass | live, both Macs, 3027726 to d907fad |
| 10 | A failed join names its real cause | fixture pass only | seen live once with the old wording, which named the wrong cause; the new wording (71ee38a) is not deployed |
| 11 | An invite arrives within seconds while the game runs | pass | live in LX9 and on 11-30 evening |
| 12 | Sleep, wake or network change | never tested | proposed accepted limit: Stop, then Play |
| 13 | Windows PC 1 | not tested since the merge | out of scope until you say |

Six pass (one of them needs a recheck on the current build). Three fail. Two are partial
(rows 4 and 10). Two need a decision (rows 12 and 13).

### 5.5 Order and size

| Phase | Content | Size | Ends with |
|---|---|---|---|
| 0 | You approve the list (5.4) and option A | minutes | your yes |
| 1 | Spec amendments for A, B, C, D; independent review of the spec | docs only | your read |
| 2 | Check command, fake-game events, scripted two-player run | no product change | green run |
| 3 | Build A (row 8) | small | scripted run + one live check |
| 4 | Build B and C (rows 6, 7, 4) | medium; may need a BO2Rust change | scripted run + one live pass of the list |
| 5 | One live run of the whole list on both Macs | fixed list | results table; stop |

Phases 2 to 4 each have the two-round limit. Nothing is pushed unless you ask.

## 6. Decisions that are yours

1. Approve the acceptance list in 5.4 as the definition of done (recommended: yes).
2. Row 8: option A, the app stays open while a game runs (recommended), or B.
3. Row 12: accept "Stop, then Play" as the limit for now (recommended: yes).

## 7. Sources

Apple:
- TN3179, Understanding local network privacy (read in full, 2026-11-30):
  https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy
- Forum, "Local Network Privacy Child Process Behavior" (child loses access after the
  launcher exits; macOS 26/27): https://developer.apple.com/forums/thread/856661
- Forum, responsible process versus responsible code: https://developer.apple.com/forums/thread/731504
- Forum, lldb breaks the responsibility chain: https://developer.apple.com/forums/thread/764523

Responsible process:
- Qt, "The curious case of the responsible process":
  https://www.qt.io/blog/the-curious-case-of-the-responsible-process
- Chromium `launch_mac.cc`: https://chromium.googlesource.com/chromium/src/+/main/base/process/launch_mac.cc
- Firefox `process_util_mac.mm`: https://searchfox.org/mozilla-central/source/ipc/chromium/src/base/process_util_mac.mm

Launchers:
- Prism Launcher `Application.cpp`: https://github.com/PrismLauncher/PrismLauncher/blob/develop/launcher/Application.cpp
- Lutris `application.py`, `game.py`: https://github.com/lutris/lutris
- Heroic `main.ts`, `utils.ts`: https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher
- Airshipper `process.rs`: https://github.com/veloren/airshipper
- Steamworks API overview: https://partner.steamgames.com/doc/api/steam_api

Invites and lobbies:
- Steam matchmaking and lobbies: https://partner.steamgames.com/doc/features/multiplayer/matchmaking
- Steam `ISteamFriends` (rich presence join): https://partner.steamgames.com/doc/api/ISteamFriends
- Discord Game SDK: https://docs.discord.com/developers/developer-tools/game-sdk
- PlayFab lobby ownership: https://learn.microsoft.com/en-us/xbox/playfab/multiplayer/lobby/ownership-changes

Networking:
- GameNetworkingSockets: https://github.com/ValveSoftware/GameNetworkingSockets
- quinn `ConnectionError`: https://docs.rs/quinn/latest/quinn/enum.ConnectionError.html
- renet `DisconnectReason`: https://docs.rs/renet/latest/renet/enum.DisconnectReason.html
- iroh: https://docs.rs/iroh/latest/iroh/

Testing:
- turmoil: https://docs.rs/turmoil/latest/turmoil/
- madsim: https://github.com/madsim-rs/madsim
- Toxiproxy: https://github.com/Shopify/toxiproxy
- proptest state machine: https://proptest-rs.github.io/proptest/proptest/state-machine.html

Not verified (helper could not source or fetch): Steam's behaviour when quit mid-game; Epic
and Battle.net launchers; whether Heroic's quit check covers a running game; what Prism's
"close after launch" and "quit after game stop" settings do; whether a separate game bundle
gets its own Local Network entry; whether the disclaim call keeps LAN access. Of the sources above, the coordinator read TN3179
and thread 856661 directly; the rest were read by the research helper only.
