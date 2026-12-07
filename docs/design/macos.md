# nosblox on macOS: Windows and Mac play BO2Rust together

Status: built through MP7 on 2026-10-26; state rechecked on 2026-11-19 (section "State
on 2026-11-19" below). Open: the app window on the Mac and the first Windows + Mac game
(MP4, MP7, MP8), which need Emma at the Mac and its Black Ops 2 folder. Plan of
2026-10-26 (coordinator). Emma's request, 2026-10-26: "I want the OASIS
but it's called Nosblox. I want to start with BO2Rust and have players from two
different PCs, windows PC and mac should be able to play with eachother. The first test
should be two different pcs joining lobby not in the middle of a match and play a
game." Then: "Port nosblox to the Mac first, then do the first game through nosblox on
both machines."

This amends AGENTS.md "Windows is the target": the BO2Rust port and the social features
also target macOS on Apple Silicon. SkyCraft (milestone 1) stays Windows-only; nothing
here changes deploy, restore or the SkyCraft supervisor.

## Goal and first test (MP8)

A Windows PC and Emma's MacBook (Apple M5, macOS 26.6, arm64) each run the nosblox
desktop app with their own Nostr identity. The Mac hosts a BO2Rust lobby through
nosblox, invites the PC player, the PC player accepts and joins from the invite with
no typing, both are in the lobby before the match starts, the host starts the match and
they play it. Guide 05 report. Optional second run: the PC hosts, the Mac joins.

Why the Mac hosts first (coordinator, 2026-10-26): the Mac's application firewall is
off, so its lobby server and the dev relay (`dev-relay --bind 10.0.0.32:7777`, private
`ws://` per multiplayer-m3.md D5) accept the PC without a prompt. The PC's network is on
the Windows Public profile and has no rule for the new `t6-session.exe`; a joining PC
only opens outbound connections. A PC-hosted run needs Emma to answer the Windows
firewall prompt (E7), so it is the second run.

## State on 2026-11-19

Checked over SSH by a delegated agent; nothing in the Mac's nosblox data was changed.

- The Mac's checkout `~/dev/nosblox` had gone missing. It was recreated from `main`
  (cab839b). Its cargo cache lacked the 10 crates Emma approved on 2026-11-15; they
  were copied from the PC's cache, SHA-256 checked against `Cargo.lock`, with no
  internet fetch.
- MP3: the real login-keychain round trip passed in a Terminal window of the desktop
  session. Over SSH the same test still fails with status -25308, as expected.
- MP4: the app builds offline and its 127 backend tests pass. Started in the desktop
  session it stayed up and loaded its page, then macOS asked for access to the
  "nosblox identity key", because a rebuilt, unsigned app is a new program to the
  keychain (ADR 0011). Only a person at the Mac can answer that prompt, once per
  rebuild. Nothing in the window was tested.
- Keychain prompts after every rebuild (fixed 2026-11-29, LX6): macOS stores
  "Always Allow" as the app's designated requirement, and an ad-hoc (cargo default)
  signature's requirement is its cdhash, new with every build. Emma had to enter her
  password after each rebuild. Every Mac start path now runs
  `apps/desktop/scripts/sign-macos.sh`, which signs the app with her Apple Development
  identity and the fixed identifier `dev.nosblox.desktop`, so all rebuilds share one
  requirement and one "Always Allow" covers them until that certificate is replaced.
  codesign must run in the desktop session: over SSH the signing key is locked
  (errSecInternalComponent). Agents: never start an unsigned Mac build; build over
  SSH if you like, but start the app through `start-macos.sh` (or the machine's
  start script that calls `sign-macos.sh`) from a Terminal in the desktop session.
- Local Network permission (fixed 2026-11-30, LX10; Emma: "Yes, change it"): macOS asks
  once per app whether it may reach devices on the local network, and blocks the
  traffic until the answer (`No route to host (os error 65)`, at once). It charges a
  process to the app that started it. Run by exec from Terminal, the game's join was
  charged to Terminal. Every Mac start path now starts the signed bundle with
  `open -n … --env …`, so nosblox is its own app; the CLI and the game it starts count
  as nosblox (`dev.nosblox.desktop`), and Info.plist carries
  `NSLocalNetworkUsageDescription`. A host needs no permission for incoming joins; a
  joiner does. Agents: never start the Mac app by exec from a shell or over SSH, and
  never change its bundle identifier: either moves the permission and macOS asks Emma
  again. The Allow click is hers; no agent or script answers that alert.
- MP7: Play needs the Black Ops 2 folder, which is missing on the Mac
  (`~/Games/SteamLibrary`). `port-status` still shows the 5211c776 runtime built and
  approved and the prepared folder complete. Game files are never copied between
  machines by an agent; restoring the folder is Emma's.
- "Why the Mac hosts first" below no longer holds as written: the Mac's application
  firewall is now on, its address is 10.0.0.118, and its saved relay still points at
  `ws://10.0.0.32:7777`. Recheck all three before MP8.
- On macOS the `nosblox-social` suite needs `ulimit -n 4096`: at the default limit of
  256 open files `tests/signal_private.rs` fails with "Too many open files".

## Evidence so far (2026-10-26, this session)

- BO2Rust `main` 4eaea946 compiles on the Mac (whole workspace, 0 errors) and builds
  `t6-session`, `t6-client`, `t6-prepare` in release in 78 s. `T6_PROTOCOL 43`, the same
  as the PC's pinned d60deaa7 runtime; between d60deaa7 and 4eaea946 only a client test
  file changed.
- With three small BO2Rust changes (branch `claude/mac-native` 46a416a0: Metal backend,
  portable recorded-path check, Mac user data folder), the lobby-host roles ran on the
  Mac from a copy of this PC's prepared folder: `t6-prepare verify` complete with no
  mismatches, server `READY` in 21 s, host window `CLIENT_WINDOW_READY adapter=Apple M5`
  with 5,279 of 5,281 surfaces textured. Not run: a join, a match, sound.
- nosblox `main` de49959 on the Mac: `cargo check` fails only on
  `util::ordinary_child_path` (Windows-only, used by the runtime build). Everything that
  matters for ports refuses off Windows with `UnsupportedWindows`.
- MP1 and MP2 (later the same day): the port fixture suites run on the Mac, three clean
  runs in a row, plus `port_unix` (secret mode, lock, output stamps, process groups,
  reused PIDs; each with a negative control) and `port_runtime` with the Mac's own git
  and cargo. MODLOG.md 2026-10-26.
- Emma played a match on the Mac with the `claude/mac-native` build (lobby, countdown,
  match; no sound: audio output is Windows-only so far).
- MP3 and MP4 (commit 9666a74): Keychain identity protector with a real login-keychain
  round trip, and the desktop app built with its tests passing on the Mac. A Mac app
  built for use runs `cargo build --features tauri/custom-protocol` (a plain debug build
  loads the Vite dev server and shows a white page).
- BO2Rust `main` 5211c776 holds mac-native and mac-audio (AudioQueue sound: a windowed Mac
  Play session wrote sound to the device, `audioqueue_result=0`, 0 starvations); MP6
  repins nosblox to it.
- The Mac has no Steam. nosblox finds Black Ops 2 there through a Steam-style library
  folder, `~/Games/SteamLibrary/steamapps/common/Call of Duty Black Ops II` with a
  minimal `appmanifest_202990.acf` (app id, name, install folder, build id; no account
  data), passed as `--steam-root` / `NOSBLOX_STEAM_ROOT` (debug builds). Since
  2026-11-28 (Emma approved "build 1–3" of docs/bo2rust-launcher-review.md, item 3)
  `~/Games/SteamLibrary` is also a default Steam root on macOS, after
  `~/Library/Application Support/Steam`, so a normal build finds it without the debug
  override. The player can also choose the folder in the app: the macOS folder picker
  (`/usr/bin/osascript` "choose folder", fixed script, no download) or a typed path.
- MP6 and MP7 Play: both machines built and approved 5211c776 and imported the same
  prepared folder (digest 1167dc4b…). Play through the CLI on the Mac connected both
  windows and wrote sound; Stop ends the windows with 143 and the server then exits 1
  (connection reset), where Windows reports 0 for all: BO2Rust has no `SIGTERM` handler.

## What is Windows-only today, and its macOS form

| Piece | Windows today | macOS |
|---|---|---|
| Session host (`ports/session.rs` `mod win`) | Named Job Object; suspended create, assign, resume; `WM_CLOSE` to windows; `TerminateJobObject`; job accounting | Same host logic, platform part split out. Each role is a child in its own process group (`process_group(0)`), explicit environment, stdin `/dev/null`, stdout/stderr to the session logs, no other inherited descriptors (Rust opens files close-on-exec). Close request: `SIGTERM` to the groups of unexited clients. End: `SIGKILL` to each such group. Active: a recorded process with no recorded exit still runs a planned executable. The host signals a group only while it has not reaped its leader, so a PID is never reused under it. A window closed this way exits 143 (128 + `SIGTERM`), where Windows reports the window's own code; a connected window that sees its server stop first exits by itself |
| Cross-process stop and status | Open the Job by name | The state file's recorded PIDs, each used only while its process still runs the planned runtime output (`proc_pidpath`), so a reused PID is never signalled |
| Runtime output lock | Outputs opened deny-write/deny-delete for the whole session, then hashed | No mandatory locks on macOS. Hash at session start as now, then before every spawn check that file identity, size and modification time are unchanged (`RUNTIME_CHANGED` otherwise). Weaker than Windows against a same-user process racing the check; recorded as a known difference |
| Secret files (`ports/secret.rs`) | New file, protected DACL with one full-access entry for the user | New file (`create_new`) with mode `0600` in a `0700` session folder; check: regular file, not a link, owner is the effective user, no group or other bits |
| Installation lock (`util::installation_lock`) | Named mutex `Local\nosblox-installation-<hash>` | `File::try_lock` on `<temp>/nosblox-installation-<hash>.lock` (per-user `TMPDIR`), keyed by the lower-cased canonical path. The holder removes the file before it releases the lock; a taker checks after locking that the path still names the file it locked and otherwise starts over (8 tries); a symbolic link at the path is refused (RV5) |
| Child paths (`util::ordinary_child_path`) | Strip the verbatim prefix, refuse UNC/device/long paths | The canonical absolute path as is |
| Game environment (`supervisor::game_environment`) | Allowlist with Windows folders | `HOME`, `USER`, `LOGNAME`, `TMPDIR`, `LANG` when set, and `PATH=/usr/bin:/bin:/usr/sbin:/sbin` |
| Elevation (`supervisor::is_elevated`) | Token elevation | Effective user is root |
| Runtime build (`ports/runtime.rs` `mod platform`) | MSVC environment from `vcvars64.bat`, libclang required | `git` and `cargo` found on `PATH`; no MSVC; libclang not needed (the Mac build above ran without it); linker from Xcode through `/usr/bin` |
| Executable names in the manifest | `release/t6-session.exe` | The manifest keeps the Windows names. When a manifest is loaded (`Package::from_value`), a trailing `.exe` on a build output or role executable becomes the platform's suffix (`std::env::consts::EXE_SUFFIX`: none on macOS). One place; a no-op on Windows, so Windows records and approvals do not change |
| Session host start (`nosblox-cli` `spawn_host`) | `spawn_no_handles`, detached | `Command` with `process_group(0)`, null stdio, the game environment; it outlives the CLI and the desktop. Since 2026-11-30: on macOS a game whose app has exited keeps hosting but cannot join (Local Network; `session-lifecycle.md` section 3), so the app stays open while a game runs (SL1) |
| Nostr secret key at rest (`nosblox-social` `identity.rs`) | DPAPI, current user | Keychain: a random 256-bit wrapping key in the login keychain (generic password, service `nosblox`, account `identity-wrap-v1`); the key file holds XChaCha20-Poly1305 output with associated data `nosblox-identity-v1`. Unsigned rebuilds may make macOS ask once to allow keychain access; Emma answers |
| Desktop app (`apps/desktop/src-tauri`) | WebView2, `ShellExecute` for links | WKWebView; identity store with the Keychain protector; `open` with an admitted URL for links (no shell); elevation refusal for root; the CLI bridge already looks for `nosblox` without `.exe` |

| Regtest Lightning lab (`lab/lightning`) | PowerShell scripts (`up.ps1`, `pay.ps1`, `check.ps1` and others) driving Docker Desktop | `lab/lightning/lab.sh` (2026-11-28): the same steps in bash 3.2, Docker from colima (`DOCKER_CONFIG=~/.docker-nosblox`), lab folder `~/Library/Application Support/nosblox-lab`, provider on `127.0.0.1:8443` because macOS allows a non-root listener below 1024 only on the wildcard address (`zap_lab::LAB_HTTPS_PORT`). `up` and `check --sats 21` pass on the Mac. `run-app` refuses: a lab build of the app would share the real app's keychain item |

Not changed: Nostr relays, signaling, presence, invites, the join flow and every file
format. A Windows host and a Mac joiner exchange the same `t6-join-invite/v1`.

## BO2Rust side (BO2Rust repo, its own plan and gate)

Lane `mac-native` in BO2Rust, `docs/designs/mac-native.md`: the three changes above,
plus Mac sound (an AudioQueue output behind the same interface as `WindowsOutput`;
today the Mac build reports `device audio is Windows-only` and plays nothing), then
review, gate and merge into BO2Rust `main`. nosblox then repins to that `main`
(manifest `runtime.rev`, provenance row, AGENTS.md pin line), and both machines build
that rev. Windows needs a rebuild and a new approval after the repin, as with JF0.

## Dependencies (ADR 0011)

- `libc` (already in both lockfiles through other crates) for `kill`, `geteuid`,
  `proc_pidpath` on macOS. Direct dependency of `nosblox-core`, `cfg(unix)` only.
- `security-framework` for the Keychain (new; macOS only) and `chacha20poly1305`
  (already locked through `nostr`) in `nosblox-social`, `cfg(target_os = "macos")` only.
- No new Windows dependency. Downloads of the new crates happen on the Mac during its
  first build.

## Criteria

| ID | Criterion | Check |
|---|---|---|
| MP0 | This plan; AGENTS.md scope line; ADR 0011 | Review of the diff |
| MP1 | Core: secrets, installation lock, child paths, environment, elevation, runtime build, executable names | Unit and fixture tests on both platforms; negative controls: a `0644` secret is refused, a second lock holder is refused, an output changed between plan and spawn is refused |
| MP2 | Session host on macOS: Play, lobby host, joiner, stop, status | The existing `port_session` and `port_join` fixture suites (fake binaries) pass on the Mac and still on Windows; new tests: stop ends a process group including a grandchild; a recorded PID that now runs another program is not signalled |
| MP3 | Keychain identity protector and the desktop social init | Round trip and tamper tests on the Mac; Windows unchanged |
| MP4 | Desktop app builds and runs on the Mac | Tauri tests on the Mac; the app opens; Build, Approve, Import, Host and Join work in the real window |
| MP5 | BO2Rust `mac-native` merged (Metal, paths, data folder, sound) | BO2Rust gate; a Mac window with sound |
| MP6 | Repin to that BO2Rust `main`; both machines build and approve it | Live build on each machine |
| MP7 | Mac one-machine check: Play and a host window through the Mac app | Logs, markers; Emma looks at the window |
| MP8 | First Windows + Mac game through nosblox (above) | Emma plays; guide 05 report |

Work mode: standard, except MP2 and MP3 are reviewed once by a fresh reviewer before
MP8 (process control and the identity key). Iteration budget: one review, one fix
round. Builds and tests on the Mac run over SSH (`nosblox-mac`, a key used only for
this Mac); nothing is installed on either machine without Emma.

## Open review findings

The MP2/MP3 review (fresh Claude reviewer, 2026-10-26) found nothing that signals the
wrong process. The fix round changed three findings (MODLOG.md 2026-10-26 "MP2/MP3
review fixes"); these three stay open, each with why:

- Only group leaders are watched. A role that forks and whose leader exits first leaves
  the child running and the session counted as ended. No BO2Rust role does this today
  (the manifest passes no `--watchdog`). Fix when one does: reap a leader only after
  `kill(-pgid, 0)` reports the group gone.
- A desktop backstop that kills the CLI (prepare 185 min, import 30 min) leaves git,
  cargo or t6-prepare running in their own groups. The CLI's own limits (build 3 h,
  tools 2 min) end them first unless the CLI itself hangs. Windows is not affected (Job
  Object). Fix: a `SIGTERM` the CLI turns into ending its tool groups.
- The installation lock file lives in the temp folder from `TMPDIR`. The app and SSH
  sessions resolve the same per-user folder today; a caller with another `TMPDIR`
  would lock a different file. A build from before RV5 does not make the after-lock
  check, so a pre-RV5 and an RV5 build working on one installation at once could both
  hold it: replace the app and the CLI together. Deleting the file from outside while
  it is held still lets a second taker in, as before RV5.

## Out of scope

Code signing and notarization, an installer or DMG, Intel Macs, Linux (the `cfg(unix)`
code may build there; untested), SkyCraft on macOS, firewall changes (the macOS and
Windows firewall prompts are Emma's), WAN play.
