# Native port execution, with BO2Rust first (milestone 4)

Status: **approved by Emma on 2026-10-17 with the recommended default for every decision
(E1–E7).** P4.0 (pin and provenance) is next; no code yet.
Slice 2 ("join a friend", Emma 2026-10-25) is planned below; it waits for the BO2Rust merge.
Owner: coordinator (Claude). Asked for by Emma on 2026-10-17: "add BO2 Rust Port to
the games available for nosblox".

Today BO2Rust is in the catalog only as a validation-only port
(`manifests/bo2rust.json`, `execution: validate-only`), and the CLI refuses to run
ports (ADR 0001). This milestone makes a port playable from nosblox. That means
detect, build, verify, launch and supervise it, then host and join over the M3 invites.
The original game is never written to and never launched.

Status of each criterion lives in `docs/backlog.md`.

## What Emma must decide first

Each decision has a recommended default. **Emma accepted every recommended default on
2026-10-17.** E2's commit is still to be named.

| ID | Question | Recommended default | Why it matters |
|---|---|---|---|
| E1 | **Licence and provenance.** The manifest records BO2Rust's licence as `NOASSERTION` (its NOTICE grants none) and lists the creator as "Emma / MarniBands". Is BO2Rust your project, and is a private, local-only package acceptable? | Private, local-only package on Emma's PCs. No publishing, no redistribution. | AGENTS.md requires provenance. Without a licence, nosblox must not distribute or publish it. |
| E2 | **Which commit to pin.** The pinned rev `9efac0eb` is 2,039 commits behind BO2Rust's HEAD (`b1e8b646`, 2026-10-15). | Emma names a commit that passes BO2Rust's own gate (`scripts/gate.ps1`). nosblox pins exactly that commit. | Flags and file schemas have changed since the pin (`--bind`, `--lobby`, `--join-token-file`, `--identity-only`). |
| E3 | **How the runtime is obtained.** Options: (a) build from a pinned commit of Emma's local BO2Rust checkout; (b) clone from GitHub and build; (c) use a prebuilt, hash-pinned release. | (a): export the pinned commit from the local checkout into a nosblox-owned build folder and run `cargo build --locked --release`. Use `--offline` when the crate cache has everything; otherwise ask (gate 1). | (b) is a download. (c) needs a release process BO2Rust does not have yet. A build runs BO2Rust's build scripts, which is running its code. |
| E4 | **Content mode.** `owned-fastfiles` reads `zone/all/mp_raid.ff` from the BO2 install. `prepared-content` needs scenes prepared beforehand. | `owned-fastfiles` only in M4. | Asset preparation is a separate, larger problem. |
| E5 | **Multiplayer scope.** | Phase A: one PC, server plus two local clients (what `run-raid-slice.ps1 -Play` does). Phase B: two PCs on a LAN, host and join through an M3 invite with a join token. WAN is out of scope. | Matches D4 in M3 (no tunnel helper). |
| E6 | **Client flow.** BO2Rust's clients can open BO2-style menus (ONLINE > CUSTOM GAMES, START MATCH) or join automatically (`-NoFrontend`). | Join automatically in Phase A; the menu flow is a follow-up. | Automatic joining is simpler to supervise and test. |
| E7 | **Firewall.** Hosting on a LAN address makes Windows ask to allow `t6-session.exe` through the firewall. That is a system setting (gate 4). | Emma answers the Windows prompt herself during the Phase B playtest. nosblox never changes firewall rules. | AGENTS.md: no system setting changes by agents. |

## Boundaries

- The **port owns simulation and networking**. nosblox starts and stops processes, writes
  the files the port's launch contract asks for, and reads the port's readiness file. It
  never forwards game bytes, steps simulation or holds authority.
- **The original game is read-only.** Black Ops 2 is a content source only:
  - nosblox never writes to its folder and never launches `t6mp.exe` or any retail binary;
  - nothing is deployed and there is no ledger against the BO2 folder (architecture §4.5).
- **Anti-cheat.** BO2's official multiplayer uses VAC. nosblox only reads files and never
  runs, injects into or touches retail BO2, its anti-cheat or Steam multiplayer.
- **Manifests stay data.** Arguments come from a closed placeholder vocabulary, and
  executables only from the runtime root. Nothing becomes a shell command, and no path
  may point outside the declared roots.
- **Four planes stay separate** (ADR 0002). Invites and tokens travel in M3 signaling.
  Game traffic goes directly between BO2Rust processes.
- Existing gates still apply: downloads, the first real game launch (the port's first
  run counts), installs and system settings.

## Phases and acceptance checks

### P4.0 Spec, pin and provenance
- Emma answers E1–E7. AGENTS.md and ADR 0001 are amended to allow port execution for
  manifests whose `execution` is `local-dev` (new value). Everything else stays
  `validate-only`.
- `manifests/bo2rust.json` is re-pinned to Emma's commit (E2): exact rev, NOTICE
  evidence, `licence_identifier` unchanged unless BO2Rust adds a licence, and
  `checked_on`.
- Acceptance: the validator accepts the new manifest; every other port stays
  validate-only (fixture test).

### P4.1 Black Ops 2 as a content source
- Add a `black-ops-2` registry entry with role `content-source` only. Its Steam app
  id(s) and executable are taken from a read-only scan of Emma's Steam library, never
  guessed. Until then they are `UNRESOLVED`, which fails validation.
- Detection uses the existing bounded Steam VDF scan. Content check: each
  `verify_files` path exists inside the detected root. Record size and SHA-256 of
  `zone/all/mp_raid.ff` (one file, about the map's size; no 15 GB hashing).
- Acceptance: fixture Steam roots with and without the file; traversal and symlink
  escapes refused; the real scan on Emma's PC is read-only (no gate needed).

### P4.2 Port manifest v1 execution fields
- Closed placeholder vocabulary: `{game_dir}`, `{assets_dir}`, `{session_dir}`,
  `{save_dir}`, `{runtime_dir}`, `{collision_source_sha256}`. Any other `{…}` is
  refused.
- Roles: `exe` must be under the `runtime` root and listed in the build `outputs`.
  `count` is bounded (server 1, client 1–4).
- Generated files: the readiness file is produced by a role and read by nosblox, and
  the launch configuration is written by nosblox. Each has a declared schema id
  (`t6-session/ready-v1`, `t6-mp-client-launch/v1`) and a closed field mapping.
  Unknown schemas are refused.
- Acceptance: schema tests for every rule, including unknown placeholders, escaping
  paths, executables outside the runtime, oversize counts and unknown schemas.

### P4.3 Runtime build and verification
- Build into `LOCALAPPDATA/nosblox/ports/bo2rust/runtime/<rev>/` from an export of the
  pinned commit (E3): no `.git`, no `private/` folder, no retail files.
- Run Build or `nosblox prepare bo2rust --source <checkout>` to build the pinned
  commit and record the size and SHA-256 of each output.
- Verify each output against its recorded size and hash and enforce the
  blocklist before activation and every launch. Rebuild drifted files from the
  pinned source. Play or `nosblox launch bo2rust` starts the verified runtime directly.
- Acceptance: a fixture port builds, verifies and launches directly. Report
  build failures, hash drift and blocklisted outputs. Use the existing
  artifact acquisition rules for missing dependencies.
- **Stable launch path** (amended 2026-11-30, Emma: "I should not have to approve firewall access every time you rebuild the game"). Windows Firewall app rules match the executable path only, and every rev used to run from its own `runtime/<rev>` folder, so each repin asked again. Sessions now run each verified output from `ports/<package>/active/<output path>` (Windows: `%LOCALAPPDATA%\nosblox\ports\bo2rust\active\release\t6-session.exe`), never from `runtime/<rev>`. Before a launch nosblox copies each output there through a temp file, checks its size and SHA-256 against the recorded hash and renames it into place; it refuses while a session runs. The session host locks and re-hashes these files before anything starts. `remove` deletes the folder; `port-status` shows it. One Allow for that path covers every later rev; nothing about the rule is widened.
- **One firewall path per port** (amended 2026-11-30, Emma: "Fix this at the application, installation, and deployment level"). The firewall log of 2026-11-28 to 2026-11-30 showed six prompts for `t6-session.exe`, each for a different path: three rev folders (`runtime/<rev>`), the launch folder itself once, a test data folder under `%TEMP%` and a dev data folder that Windows had redirected into another app's sandbox (`%LOCALAPPDATA%\Packages\<app>\LocalCache\Local\…`: a new top-level `%LOCALAPPDATA%` folder created from inside a packaged app's process tree lands there, and the firewall sees the real path). So a lobby other PCs can reach (a non-loopback bind) starts only when its server resolves, through the file system's final path, to `%LOCALAPPDATA%\nosblox\ports\<package>\active\<output>`; anything else is refused with `FIREWALL_PATH` before a process starts (`ports::firewall`, checked by `start` and again by the session host). A plan rooted in `runtime/<rev>` is never started again (`SESSION_RECORD`). Loopback lobbies and solo play bind nothing reachable and run from any data folder, so tests and one-PC profiles host on 127.0.0.1. `t6-prepare` still runs from `runtime/<rev>` and opens no socket. `apps/desktop/scripts/firewall-path-check.ps1` (read-only, unelevated) shows the rules for the launch path and fails if any other nosblox or BO2Rust path got a rule since a given time; `scripts/check.sh` runs it before and after its Windows suite. The [BO2Rust playtest runner](../playtest-bo2rust.md) audits its Windows run too. Use the read-only audit before and after standalone Windows builds, repins, deploys and live tests. nosblox never creates, widens or removes a firewall rule; the player's one Allow stays the only decision.
- **macOS app bundle for the game window** (2026-11-30). macOS treats a process as an app only when its executable sits in an app bundle, and computer-use agents list apps only, so a bare `active/release/t6-client` window could not be seen or clicked. On macOS the launch folder therefore also holds `active/BO2Rust.app/Contents/MacOS/t6-client` (one more verified copy of the same verified output, written like the others) and its `Contents/Info.plist` (`CFBundleIdentifier` `dev.nosblox.port.<package>`, here `dev.nosblox.port.bo2rust`; name `BO2Rust`; package type `APPL`; no `LSUIElement`/`LSBackgroundOnly`). Only the windows (the `client`, `client-lobby-host` and `client-joiner` roles) start from it; `t6-session`, `t6-prepare` and the protocol probe keep their output paths. The path is fixed per package, a sync writes nothing when the bundle already matches, and the session host hashes the bundle's executable and checks its `Info.plist` with the other launch files. Nothing is code-signed; the copy keeps the build's embedded signature. Windows and Linux are unchanged (`ports::active::AppBundle`).

### P4.4 Assets and saves
- `profile.json` and `transform.json` are written per run by
  `scripts/mp/run-raid-slice.ps1` today. nosblox needs a port-owned way to produce them
  (for example a BO2Rust command that writes them to a given folder).
  **Open:** confirm which BO2Rust command or file produces them at the pinned commit.
- Assets go to `LOCALAPPDATA/nosblox/ports/bo2rust/assets/`, saves to `.../saves/`,
  per-session files to `.../sessions/<id>/`. Never into any repo.
- Acceptance: fixture asset preparation; removal deletes runtime and assets but keeps
  saves unless Emma opts in.

### P4.5 Supervised multi-role sessions
- One Job Object per session. Start the server with its arguments.
- Wait for `server-ready.json`: bounded time and size, strict schema, and an address that
  is loopback in Phase A or the chosen LAN candidate in Phase B.
- Write `client-launch.json` from the readiness fields, then start the clients.
- Stop through the port's own shutdown file and token (`--shutdown`,
  `--shutdown-token`) before ending the Job Object.
- Collect the declared logs into the session folder and report each process's exit.
- The environment is an explicit allowlist with no inherited handles, and nothing runs
  elevated (same rules as SkyCraft).
- Acceptance: fixture processes for the server and clients cover readiness timeout,
  malformed readiness, a server crash, a client crash, an orderly stop and CLI exit
  without killing the session.

### P4.6 CLI and desktop
- CLI: `nosblox plan bo2rust`, `prepare bo2rust` (build and verify), `launch bo2rust`,
  `status`, `remove bo2rust`. Each shows its exact effects and needs confirmation, like
  the SkyCraft commands.
- Desktop:
  - a port package page showing BO2 content found, runtime built and verified, and
    what works / what's missing from the manifest status;
  - Play (Phase A);
  - Host and Join through the existing invites (Phase B).
  - UI work goes to a Claude session.
- Acceptance: CLI tests on fixtures; desktop tests with the mock API.

### P4.7 LAN multiplayer through M3 invites (Phase B)
- Host:
  - choose a LAN candidate (`nosblox-connect`);
  - start the server with `--bind <lan>:<port>`, `--lobby` or the client barrier, and
    `--join-token-file` holding a fresh per-session code;
  - the session descriptor carries the address and the code inside the M3 gift wrap.
- Guest:
  - the compatibility lock compares runtime rev, output hashes and the `mp_raid.ff` hash;
  - nosblox starts the client (and the `--identity-only` local server role, if the
    pinned commit still needs it) with the host address and code.
- The code is written to a session file readable only by the user, never logged and
  never put in arguments.
- Acceptance: fixture two-host test on loopback; Emma's two-PC LAN playtest (guide 05).

### P4.8 Acceptance and report
- All fixture checks, plus `cargo test`, clippy `-D warnings` and fmt on the workspace
  and the desktop crate.
- Emma's live checks:
  1. Phase A, one PC: build verified, session starts, both clients join, orderly stop,
     logs collected.
  2. Phase B, two PCs: invite, accept, join, play, stop.
- The README and report record exact tested commits and versions and what stays untested.

## Slice 1: BO2Rust on one PC (Emma, 2026-10-17)

The first deliverable is a one-PC session: nosblox builds the pinned runtime, starts
the server and two clients on loopback, and stops them cleanly. LAN and invites
(P4.7) come after it. Slice 1 covers the minimum of P4.1, P4.2, P4.3, P4.5 and P4.6.

P4.0 findings that shape it (`%LOCALAPPDATA%\codex-bg\reviews\p40-pin.md`):
- `profile.json` and `transform.json` are hand-kept private files with no BO2Rust
  command that produces them. Emma copies both into
  `LOCALAPPDATA/nosblox/ports/bo2rust/assets/`. nosblox never reads BO2Rust `private/`.
- The server's direct mode needs `--brush-mask 8454161 --triangles true`. The value
  comes from BO2Rust's tracked docs; Emma confirms it at the playtest.
- E6's "join automatically" is BO2Rust's `-NoFrontend` flow: `--wait-clients 2` and
  clients with `--launch`. `-Play` alone now opens BO2's menus.
- `t6-client` at 26e88487 refuses a non-loopback server in `client-launch.json`, so
  P4.7's LAN join must use BO2Rust's frontend join. P4.7 needs a spec update first.
- The build needs MSVC, `LIBCLANG_PATH` and `third_party/` in the export (G8).
- Manifest gaps for later (G1–G7): per-client paths, token files, LAN and identity-only
  flags, preparation products and private shadow inputs. Slice 1 needs only the
  shutdown token (G2).

## Slice 2: join a friend (Emma, 2026-10-25)

Status: **planned 2026-10-25 by the coordinator's planner; no code.** Emma chose the
milestone "Play BO2Rust with a friend from nosblox" on 2026-10-25, a step toward one
identity, presence and several games in one client. Backlog rows JF0–JF8.

The journey this slice delivers:

1. **Host.** BO2Rust page → **Play** (named **Host for friends** until 2026-10-26). nosblox verifies the prepared folder,
   starts BO2Rust's lobby server on this PC's LAN address and one host window. Friends
   who receive the host's presence see "Playing BO2Rust".
2. **Invite.** The host invites a friend from the friends list (M3 invite flow). The
   friend accepts. The host's nosblox sends the join details from the running session.
   The host types nothing.
3. **Join.** The friend's invite reads **Ready to join**. **Join** → nosblox verifies the
   friend's prepared folder and build, starts the joiner, and the window lands in the
   host's lobby, or in CHOOSE CLASS once the match runs. The friend types nothing.
4. **Stop.** Either side stops. Logs stay in the session folder, secret files are gone,
   presence returns to Online.

### Page: Play and Invite (Emma, 2026-10-26)

Emma: players want to play with friends, not watch a test. The BO2Rust page shows only
what a player needs:

- **Play** hosts a lobby on this PC's network address and opens your one window (the
  former Host for friends). **Invite** in the header asks a friend; they Join with no
  typing. One short line says friends must be on the same network.
- The one-PC run (1 server, 2 windows that join each other) is a test. It appears only
  when **Developer mode** is on in Settings (per device, default off), as "Test on this
  PC (2 windows)". The backend and CLI `launch` are unchanged.
- No explainer panel. When setup is complete, the setup checklist and release details
  (version, licence, hashes, paths) sit in one collapsed **Details**. An unfinished step
  shows above Play with its fix, and Play stays disabled.

### Dependencies and pin

- **BO2Rust `<PIN>`** = the BO2Rust `main` commit that holds `launcher-join` (plan
  dcb61d00 plus its "Coordinator amendment") and `launcher-prepare` P1 **and** P2, after
  BO2Rust's own gate. P2 is required: a P1-only folder is `incomplete` (exit 3, no
  textured scene), and nosblox refuses to launch from it.
- Every argument list and schema below is copied from those two plans. JF0 rechecks each
  one against `<PIN>` with `git show` (no checkout, no script). A difference is a blocker
  for the coordinator, never an implementer's choice.
- **A seeded prepared folder exists on Emma's PC**, made by BO2Rust's own P2 commands,
  which Emma runs in her BO2Rust checkout (nosblox does not):

  ```
  pwsh -NoProfile -File scripts/mp/run-raid-slice.ps1 -ExportPreparedSeed <seed.json> -SkipBuild
  target\release\t6-prepare.exe prepare --bo2-root <BO2 folder> --out "$env:LOCALAPPDATA\BO2Rust\prepared\raid" --seed <seed.json>
  ```

- BO2Rust owner decision O4 (2026-10-25): seeded copies go only to Emma's own PCs until
  BO2Rust P7. In this slice "a friend" is a second identity on Emma's PC or Emma's
  second PC.

### Decisions (coordinator, 2026-10-25)

| ID | Decision | Why |
|---|---|---|
| SD1 | The runnable content mode becomes `prepared-root` (a folder made by `t6-prepare`). `owned-fastfiles` and the old `prepared-content` leave the manifest at the repin. This amends E4 and follows Emma's BO2Rust decisions O1 and O4 of 2026-10-25. | The direct-fastfile shape failed at join (backlog P4.5, 2026-10-20). BO2Rust now prepares the inputs. |
| SD2 | Role argument templates live in nosblox's manifest. Only the world arguments come from the folder's receipt (`prepared.json` `launch.world`), because they name seed files. Before each launch nosblox also expands the receipt's own `launch.roles` with the same values; any difference refuses with `PORT_CONTRACT_DRIFT`. nosblox never runs `t6-prepare recipe`. | Reviewed, pinned data lives in this repo. The receipt is a cross-check, not an authority. |
| SD3 | nosblox imports a prepared folder by copy and never passes `--seed`. | The seed names files in BO2Rust's `private/`, which nosblox never reads. One path serves both PCs and both data folders. |
| SD4 | nosblox never reruns `t6-prepare prepare` on an imported folder. It runs `verify` before every launch. | A rerun rewrites non-seeded products with this PC's tool hash (`raid.match_start_restrictions` embeds it, launcher-prepare §6.1). Byte copies keep identities equal (launcher-prepare D6). |
| SD5 | Hosting binds this PC's private IPv4 (RFC1918) from `nosblox_connect::lan_candidates`, port 0. A same-PC joiner dials that address too (launcher-join D5). Loopback hosting is for the CLI and fixtures only and never enters a descriptor. | One path for one PC and two PCs. WAN and 100.64/10 stay out (M3 D4). |
| SD6 | New M3 `Join` kind `port-lobby` (multiplayer-m3.md D8) with host, port, code, protocol, rev and prepared digest. | Smallest descriptor change; closed fields. |
| SD7 | Compatibility lock, in order: package id and version (M3 S3.4); runtime rev, exact; prepared digest, exact; local `verify` exit 0; protocol preflight (`t6-client --protocol-version` equals the invite's). The host server's own Hello baseline check stays the final gate (`DIFFERENT_BUILD`). Output hashes are shown, not locked (question Q2). | Two builds of one rev are not expected to be byte-identical: BO2Rust pins no toolchain, and the target folder differs per data folder. Unverified; JF7 records whether they match. |
| SD8 | The join code, lobby host token and invite exist only in user-only files created new in the session folder, inside the M3 gift wrap, in `signal-state.json` and in memory. Never in arguments, logs, plan or state files, the webview, or CLI stdout (one exception: `port-invite`, read only by the desktop backend). The shutdown token stays in `t6-session`'s arguments as in slice 1, because BO2Rust has no file form; a follow-up asks BO2Rust for `--shutdown-token-file`. | launcher-join "Secrets". The one exception is carried over and named. |
| SD9 | The friend's invite reaches the CLI on stdin (`launch --join-stdin`, ≤ 4 KiB). The desktop never writes a secret file. ADR 0008 gains a paragraph for this bounded stdin payload. | No secret at rest outside the session folder; nosblox-core is the only writer of secret files. |
| SD10 | The host's nosblox sends the `session` message by itself when an accepted BO2Rust invite meets a running lobby-host session, and revokes its sent BO2Rust invites when hosting stops. | Journey step 2 without typing. Consent is unchanged: details go only after accept (M3 D3). |
| SD11 | The one-PC proof uses two real debug desktop processes with separate `NOSBLOX_DATA_DIR` folders and identities, one real relay on the PC's RFC1918 address, and two real BO2Rust sessions. Nothing is scripted or mocked. | A scripted identity would need a new social CLI, which is new surface built only for a proof. |
| SD12 | **Each player's in-game name is their nosblox name** (amended 2026-11-30, coordinator, on Emma's request for "a proper game"): the desktop passes the profile's display name (else its name) as `launch --player-name=<name>`; the CLI keeps printable ASCII without `\`, `"` and `^`, collapses whitespace, trims and cuts to 24 characters (`session::player_name`, a subset of BO2Rust `clean_name`), and writes it to this PC's window (Play: seat `a`). With no usable name the seat name stays (`Host`, `Guest`); a plan's names must be clean, so older plans stay valid. Superseded rule: every window was `Host` or `Guest`. | A three-player lobby showed Host, Host, Host (LX7, 2026-11-30). A player with no profile name still shows as `Host`. |
| SD13 | **Join moves the running game; nobody restarts** (amended 2026-11-30, Emma: "players are being required to close and relaunch their game to join another player's lobby. That should not be necessary … Accepting an invitation and joining another player's lobby should transition the existing game instance into that multiplayer session"). Every desktop game is a lobby host whose own lobby server runs all session. Join runs `port-switch --join` (request on stdin, SD9): the running window moves through `<session>/control/` (`bo2rust-client-control/v1`, BO2Rust 7cbe7024; the client derives the folder from its `--connected` path, so no launch argument or receipt changes); nothing stops and sent invites stay valid. With no game running, Join opens the player's own lobby first, then switches. While the window is in a friend's lobby, `port-invite` refuses `LOBBY_AWAY` and join details wait; Back to my lobby (`--home`) resumes them; a friend's lobby that ends sends the window back to its own lobby. Join runs SD7 against the running session. The friend's code lives only in a create-new user-only `control/join-<seq>.token`, scanned for and deleted once its status is final or the wait expires; `control/` is deleted with the secrets and covered by the code scan. Test sessions refuse with `SWITCH_UNSUPPORTED`. `port-actions.log` adds `join-opens-lobby`, `switch-join|home|leave` and `switch-code-scan`. Superseded rule (2026-11-29): a Join first stopped this PC's own session and started a joiner window. | The 2026-11-29 rule made every join close and relaunch the game. The BO2Rust follow-up it named (client-first launch, in-game hosting) is this amendment's client side. |
| SD14 | **Join details and Join reach the player where they are** (LX5, Emma, 2026-11-29: "clicked Join … nothing happened"). After Accept the backend looks for the invite's join details every 5 s (every 30 s after 2 minutes) until they arrive, the invite ends or it expires, on any page, and tells the window (`invites://changed`); the host's sends tell it too. The BO2Rust page, which Accept opens, lists the friends' lobbies: waiting, then Join with the SD13 dialog. While a confirmed join runs the page reads "Joining your friend…", never the closing lobby's "In your lobby". New invites are checked every 15 s. `port-actions.log` adds `details-sent`, `details-received` and `details-check` (first failure of a run). | The one-PC run of 2026-11-29: details reached the friend 93 s after Accept (the window's 90 s check), Join existed only in Play together, the page kept reading "In your lobby" for 15 s after Join, and a fresh invite waited for the 90 s check. |
| SD15 | **Invites show in the game, and Join works there** (Emma, 2026-12-01: "Implement in-game multiplayer invitations directly in BO2Rust. When a player receives an invite, it must appear within the actual game screen with a Join option. Players must be able to accept invitations and join another lobby while the game is already running, without closing or restarting BO2Rust."). The contract is in BO2Rust `docs/designs/ingame-invites.md` (branch `nosblox/invites`). There are two new files in `<session>/control/`. `invites.json` (`bo2rust-client-invites/v1`) is written by nosblox: up to 8 offers, each with an invite ID, a display name (printable ASCII, 32 characters at most, otherwise "A friend"), a state of offered, joining or failed, and a closed error code. `answer-<seq>.json` (`bo2rust-client-invite-answer/v1`) is written by the window: join or dismiss, by invite ID. While a session whose window can switch is running, nosblox's own backend does two things. It checks the inbox at least every 5 s, and at once when the live inbox wakes; it does not rely on the page being open. It mirrors the current BO2Rust invites into `invites.json` within 1 s of a change: pending, accepted-and-waiting and joinable ones, not expired, revoked or superseded, and not the lobby the window is in. It reads answers within 1 s. A join runs Accept (if still pending), waits up to 60 s for the join details, and then runs SD13's Join with `confirmed = true`: the press in the game is the player's confirmation. A dismiss only hides that invite in the game for this session; the invite stays in Play together. No join code, key or relay data is written to these files. Both files are covered by the code scan and deleted with `control/`. `port-actions.log` adds `ingame-answer`, and diagnostics add `invite.offer` and `invite.answer`. | Until 2026-12-01 a player saw invites and pressed Join only in the nosblox app. The move itself needed no restart (SD13). |

**SD15 implementation notes (2026-12-01, implementation agent; for the coordinator's
review).** Where the contract left a choice, or the code needed one:

1. Transport: the desktop never links nosblox-core (ADR 0008). Its backend runs the new
   CLI command `nosblox port-ingame bo2rust --json`, with `nosblox-port-ingame/v1` on
   stdin: the offers, or `null` to read answers only. The CLI writes `invites.json`,
   takes and deletes the answer files, and returns the answers by invite ID only.
2. `control/` is created, user-only and empty, when a lobby host starts, not first by a
   switch, so offers can be written before any switch. Cleanup, the secret deletion and
   the code scan cover it either way (coordinator approved, 2026-12-01; core test
   `port_ingame`, never-switched case).
3. `revision` is the larger of the previous one plus 1 and the Unix time in ms, so it
   keeps rising after an app restart. An unchanged list is not written again.
4. Names follow the Invites page (display name, name, petname). With none of these, or
   when the name looks like a key (`npub1`, `nsec1`, a long hex run, also shortened),
   holds a stored join code, or looks like one (20 or more Crockford characters once `-`
   is removed), it is "A friend": no npub reaches the window (contract section 2;
   review 2026-12-01). The backend checks and the CLI checks again. An offer whose ID
   holds a code is dropped.
5. After `failed` (the contract leaves it open): the code shows for 12 s. Then
   `UPDATE_REQUIRED`, `BASELINE_MISMATCH`, `JOIN_CODE_REJECTED`, `EXPIRED`, `REVOKED` and
   `ENDED` hide the invite in the game for the session; any other code offers it again.
   An answer for an invite that is not offered (or not `offered`) does nothing and is
   logged as `NOT_OFFERED`; that code never goes into `invites.json`.
6. A joined invite is not offered again, even while its lobby still runs. The Invites
   page still offers it.
7. The lobby the window is in is left out by the CLI, from the window's own
   `current.json` (same server), because the backend cannot see that file. When the
   report's `connection` changes (the window moved, or went back home), the backend
   writes the offers again, so the one left out comes back.
8. The backend runs `port-ingame` only while something is offered, a Join runs, or the
   list changed. With nothing offered, no CLI runs and answers are not read; a late
   answer is read at the next offer and logged as `NOT_OFFERED`. The bridge ends with
   the session (the watcher's look), on `SESSION_NOT_RUNNING` (also while a lobby is
   still starting) or `SWITCH_UNSUPPORTED`, when the session has no `control/` (a game
   started before SD15), or after 60 failed calls in a row; in that last case it first
   replaces the offers with an empty list (best effort). Every look that sees a running
   lobby host (a page's, the app's at start, the watcher's every 5 s) and the app's own
   Play and Join start a bridge if none runs (`claim_ingame`), so an early end is
   followed by a new bridge at the next look (review 2026-12-01, must-fix 1).
   Answer files older than this app run's first bridge (`answersSince`) are deleted
   unread: a press from before an app restart is never acted on.
9. The 1 Hz `port-ingame` runs log `app.start` and a successful `app.exit` at debug
   level, and the desktop counts it as a polled command, so diagnostics are not flooded;
   `invite.offer` is written only when the file is written.
10. `Busy` is held only around the Join step, not during the wait for join details; a
    busy app fails the Join with `BUSY`, except while the app's own Join of the same
    invite runs: the in-game Join waits for it, and a joined invite is its success. An
    in-game Join carries the ID of the session it was pressed in; `join` refuses with
    `GAME_ENDED` (`ENDED` in the game) when that session no longer runs or another one
    does, instead of opening a lobby as the app's button does (review 2026-12-01,
    must-fix 2). A bridge that outlives its session (Stop, then Play within a tick) sees
    the new session ID, writes the offers again into the new `control/`, and drops the
    old window's marks; a Join task of the old session changes nothing in the new one.
11. Window-side facts (BO2Rust agent, 2026-12-01): the window forgets its revision when
    `invites.json` is missing. During a session `invites.json` is therefore only ever
    replaced by rename, never deleted; no offers is written as `"invites": []` (the
    first pass writes it). Only the session-end cleanup deletes it. The window shows its
    own `joining` for up to 120 s after a press, so the backend writes `joining` on the
    pass right after it reads the answer.
12. Not changed (review 2026-12-01, item 7): the code scan still reports "not scanned"
    for a file that vanishes while it scans (for example `invites.json.tmp` renamed by
    the bridge, or an answer deleted). A vanished file cannot be proven not to have held
    a code, so the scan keeps failing closed; the cost is an occasional false
    `switch-code-scan` line, and a `control/` left by a late write is removed by
    `session.recover`.

**Why the join code may travel in a descriptor** (M3 forbids "tokens for other services"):
the code is the hosted game session's own admission secret. nosblox makes it per session;
it admits only to the game the descriptor names, and it dies when that session stops. It
is "where to join" data, like a game link that carries access. It travels only in the
gift-wrapped `session` message after the invitee accepted, and gameplay still flows only
between the two BO2Rust processes (ADR 0002 planes unchanged).

**Superseded by this slice:** P4.4's "Open" item (answered by `t6-prepare`); P4.7's lock
(output hashes and `mp_raid.ff` hash) and its guest steps (replaced by SD7 and JF3); slice
1's finding that `t6-client` refuses a non-loopback server (fixed by launcher-join); slice
1's `profile.json`/`transform.json` asset step and `check_assets`.

Lifecycle beyond these decisions (2026-11-30): what must hold when the app closes, a
lobby ends, a guest rejoins or a host needs to see who is inside is specified in
`session-lifecycle.md`. Its SL1 (the app stays open while a game runs), SL2 (an accepted
invite stays usable while its lobby lives) and SL4 (one owner for each fact) are approved
and amend SD13 and SD14 here. SL3 (lobby state file, typed join failure) is a proposal.

### JF0 Repin and manifest

`manifests/bo2rust.json`:
- `version` 0.2.0; a provenance row for `<PIN>` (NOTICE evidence, `checked_on`);
  `runtime.rev` = `<PIN>`; build args add `-p t6-prepare`; outputs add
  `release/t6-prepare.exe`.
- One content mode `prepared-root`: requires `black-ops-2` as content source;
  `verify_files` unchanged; inputs `{assets}/t6-prepared-root.json` and
  `{assets}/prepared.json`.
- Roles. Role ids are a closed set; `exe` only from runtime outputs.

| Role | exe | Arguments |
|---|---|---|
| `prepare-verify` | t6-prepare | `verify --out {assets_dir} --bo2-root {game_dir}` |
| `protocol-probe` | t6-client | `--protocol-version` |
| `server` (Play) | t6-session | `server {world} --wait-clients 2 --ready {session_dir}/server-ready.json --shutdown {session_dir}/shutdown.json --shutdown-token {shutdown_token}` |
| `client` (Play, count 2) | t6-client | `--launch {session_dir}/client-launch.json --userinfo-file {session_dir}/client-{slot}-userinfo.json --connected {session_dir}/client-{slot}-connected.json` |
| `server-lobby-host` | t6-session | `server {world} --wait-clients 0 --lobby tdm --lobby-host-token-file {session_dir}/lobby-host.token --join-token-file {session_dir}/join-code.token --bind {bind} --ready {session_dir}/server-ready.json --shutdown {session_dir}/shutdown.json --shutdown-token {shutdown_token}` |
| `client-lobby-host` | t6-client | `--launch {session_dir}/client-launch.json --userinfo-file {session_dir}/client-a-userinfo.json --connected {session_dir}/client-a-connected.json --frontend --join-code-file {session_dir}/join-code.token --lobby-host-token-file {session_dir}/lobby-host.token` |
| `server-identity-only` | t6-session | `server {world} --identity-only true --ready {session_dir}/identity.json` |
| `client-joiner` | t6-client | `--launch {session_dir}/client-launch.json --userinfo-file {session_dir}/client-a-userinfo.json --frontend --join-only --join-code-file {session_dir}/join-code.token --join-on-start --connected {session_dir}/client-join-connected.json` |

- New placeholders in the closed vocabulary: `{world}` (a whole argument, server roles
  only, spliced from the receipt), `{bind}` (a whole argument, `server-lobby-host` only,
  `<lan ip>:0`), `{slot}` (only inside a `{session_dir}/` tail of the `client` role, `a`
  or `b`). `collision_source_sha256` leaves with `prepared-content`.
- Generated-file schemas (closed set):
  - `t6-session/ready-v1`: world schema `t6-session/world-v4`, `world_kind`
    `owned_fastfile_clipmap`, no `map` member (launcher-prepare §5 item 7).
  - `t6-mp-client-launch/v1`: the members of launcher-prepare §5 item 5. Static members
    come from the receipt's `launch.client_launch`; baseline members from readiness or
    identity; nosblox sets `server` itself. Path members (`render_scene_path`,
    `coordinate_transform_path`, `authority_profile_path`, `weapon_source.cache_root`)
    must lie under the assets folder; `prepared_assets` must equal
    `{"root": <assets folder>, "bo2_root": <BO2 folder>}`. Any other member is refused.
  - New `t6-prepared-assets/v1` (`prepared.json`, ≤ 4 MiB; coordinator change 2026-10-25
    from 1 MiB to BO2Rust's own bound): nosblox reads `status`,
    `seeded`, `products[].files`, `install.refs`, `dropped`, `launch.world`,
    `launch.roles` and `launch.client_launch`.
  - New `t6-session/identity-v1` (`identity.json`, ≤ 64 KiB): `baseline` and `world`,
    same world checks as readiness.
  - New `t6-userinfo/v1` (written by nosblox, ≤ 1 KiB): `{"schema","name"}`.
  - New `t6-client/connected-v1` (≤ 64 KiB): nosblox reads `player` and `server`.
- Secret files (closed formats): `join-code.token` (20 Crockford base32 characters,
  `^[0-9A-HJKMNP-TV-Z]{20}$`), `lobby-host.token` (32 lowercase hex).
- The coordinator updates AGENTS.md's pin line with JF0.

### JF1 Prepared folder (P4.4)

- `nosblox port-assets bo2rust --import <folder> [--game-dir <BO2>] --yes --json`:
  - refuses a source folder with a `.git` ancestor (this keeps BO2Rust's `private/` out),
    a source inside the BO2 folder or the nosblox data folder, links or junctions, more
    than 50,000 files or 4 GiB, a missing marker, or a receipt whose `status` is not
    `complete`;
  - copies into `<data>/ports/bo2rust/.import-<id>/` and runs `prepare-verify` on that
    copy. Exit 0 is required; otherwise the copy is removed, the mismatch paths are
    reported and `assets/` is untouched;
  - only then swaps the verified copy with `assets/` (old folder to `.trash-<id>`,
    deleted afterwards). A crash leaves the old folder or the new one, never a mix;
    leftovers go at the next import. (JF1 implementation: verify runs before the swap,
    so a failed import never replaces a working folder.)
- **Verify before every launch** (Play, host and join): the session host's first step,
  under the session's Job, bounded to 300 s; `t6-prepare-verify/v1` stdout ≤ 64 KiB.
  Exit 1 → `PREPARED_VERIFY_FAILED` (paths only); exit 3 → `PREPARED_INCOMPLETE`.
- **Prepared digest** = SHA-256 over the sorted lines `p\t<path>\t<size>\t<sha256>` for
  every product file and `i\t<path>\t<size>\t<sha256>` for every install ref in the
  receipt. It ignores the folder's location and the preparing PC, so byte copies match.
- **World splice** `{world}`: receipt tokens `{prepared}` → assets folder, `{game}` → BO2
  folder, `{session}` → session folder; any other `{…}` is refused. Each path value stays
  under its root (existing `Roots::join` rules); no other absolute path; at most 256
  elements of at most 4 KiB; flags match `--[a-z0-9-]{1,64}`. Flags that a manifest role
  sets itself (`--bind`, `--max-players`, `--ready`, `--shutdown`, `--shutdown-token`, `--lobby`,
  `--lobby-host-token-file`, `--join-token-file`, `--identity-only`, `--wait-clients`; `--max-players` since LX7, 2026-11-30)
  are refused (`PORT_CONTRACT`).
- **Play** (slice 1's one-PC barrier) moves to `prepared-root` with the same shape: one
  server, two clients, loopback.
- `port-status` reports `prepared {imported, complete, seeded, digest, dropped}` from the
  receipt only: read-only, no hashing. `remove bo2rust` (P4.6) deletes `assets/` with the
  runtime; saves stay.

### JF2 Lobby host session (P4.5)

`nosblox launch bo2rust --host --lan-address <ipv4> --yes [--game-dir <BO2>] --json`.
`--lan-address` must be RFC1918 or loopback (loopback for the CLI and fixtures only).
Session host steps, all under one Job:

1. `prepare-verify` (JF1).
2. Create new, user-only: `lobby-host.token` (32 hex), `join-code.token` (20 Crockford
   characters, 100 bits from the OS generator) and `client-a-userinfo.json`
   (`{"schema":"t6-userinfo/v1","name":"Host"}`).
3. `protocol-probe`: stdout exactly `T6_PROTOCOL <n>` with 1 ≤ n ≤ 65535, exit 0, within
   10 s.
4. `server-lobby-host` with `{bind}` = `<ip>:0`. Readiness: the address IP equals `<ip>`,
   the port is nonzero, the world is as in JF0.
5. `client-launch.json` from the receipt template, the readiness baseline and `server` =
   the ready address.
6. `client-lobby-host`. Its `client-a-connected.json` → state "lobby open".
7. `join-invite.json` (`t6-join-invite/v1`: exactly `schema`, `address`, `code`,
   `protocol`), new and user-only.

- `nosblox port-invite bo2rust --json` prints
  `{"schema":"nosblox-port-invite/v1","sessionId","rev","prepared","invite":{…}}` only
  while that session's server runs. It is the only command that prints the code.
- When the host window closes, the session ends: nosblox writes the shutdown file, waits
  the grace period, then ends the Job.
- Implementation note (A2; coordinator accepted 2026-10-25): `launch --host --json` prints
  `{"package","sessionId","address"}` (the desktop's `PortHostResult`). `port-invite`
  without `--json` is refused (`UNSUPPORTED_OPTION`); without a running lobby server it is
  `SESSION_NOT_RUNNING`. The host window's `client-a-userinfo.json` is created user-only
  with the two token files (step 2). A bad probe (exit ≠ 0, timeout or other output) is
  `PROTOCOL_PROBE_FAILED`; a bad `--lan-address` is `LAN_ADDRESS`. After the window closes
  nosblox's own shutdown request does not count as a `stop` (`stop_requested` stays false).

### JF3 Joiner session (P4.5)

`nosblox launch bo2rust --join-stdin --yes [--game-dir <BO2>] --json`, with stdin
≤ 4 KiB: `{"schema":"nosblox-port-join/v1","rev","prepared","invite":{t6-join-invite/v1}}`.

Before any process starts (CLI):
- the invite follows launcher-join exactly (four keys, canonical code, port ≥ 1), and
  nosblox narrows the address to RFC1918 or loopback IPv4 → else `INVITE_INVALID`;
- `rev` equals the local runtime record → else `REV_MISMATCH`;
- `prepared` equals the local digest → else `PREPARED_MISMATCH`;
- the CLI writes `join-code.token` (new, user-only) into the new session folder before
  the session host starts; the plan holds only its path.

Session host steps:
1. `prepare-verify`.
2. `protocol-probe` must equal `invite.protocol`, else
   `DIFFERENT_BUILD:protocol host=<n> local=<m>`, before the identity build.
3. `server-identity-only`, bounded to 180 s, exit 0, `identity.json` as in JF0 (about
   40–90 s, launcher-join "World baseline").
4. `client-a-userinfo.json` (`Guest`); `client-launch.json` from the identity baseline,
   with `server` = the invite address.
5. `client-joiner`. The outcome goes into `state.json` `join`:
   - a connected marker whose `server` equals the invite address → `admitted` (later
     failures do not undo it);
   - a stdout line `CLIENT_JOIN FAILED <ID>[:<arg>]` → `failed <ID>`; the latest wins,
     and the window stays on J1, so it may still be admitted;
   - exit without any marker → final `failed <last ID>`, or `CANCELLED` if none.
   - IDs are a closed set: `HOST_NOT_RUNNING`, `HOST_UNREACHABLE`, `BAD_CODE`,
     `LOCKED_OUT`, `DIFFERENT_BUILD`, `FULL`, `HOST_LEFT`, `OTHER`. An unknown ID reads
     as `OTHER`. `arg` keeps at most 128 printable ASCII characters, else it is dropped.
   - nosblox reads the client's stdout log only to parse these lines.

Implementation note (A2; coordinator accepted 2026-10-25):
- `launch --join-stdin --json` prints `{"package","sessionId","address"}`, `address` being
  the invite's. The desktop's `PortJoinResult.inviteId` is not known to the CLI; the
  backend (lane C1) adds it. With `--join-stdin` the CLI never prompts (stdin is the
  request): without `--yes` it refuses (`CONFIRMATION_REQUIRED`).
- `rev` must be 40 and `prepared` 64 lowercase hex (multiplayer-m3.md D8), else
  `INVITE_INVALID`. No refusal message quotes the payload.
- The protocol refusal is error code `DIFFERENT_BUILD` with message
  `protocol host=<n> local=<m>`, so CLI stderr reads `DIFFERENT_BUILD: protocol host=<n>
  local=<m>` (the CLI's `CODE: message` form); `api/ports.ts` reads both forms the same.
- Identity failures: `IDENTITY_TIMEOUT`, `IDENTITY_FAILED` (exit ≠ 0) and
  `IDENTITY_MALFORMED`; its world checks keep the readiness codes (`READINESS_WORLD`, …).
- An unknown ID also loses its argument. An argument that holds the join code (any form)
  is dropped, so the code never reaches `state.json`. A stdout line over 16 KiB is skipped.
- `state.json` `join` is null until the window starts, then `joining`, `admitted` or
  `failed`. BO2Rust (ec84e085 `join_error.rs`) also prints `ADDR_FORMAT`, `GAME_ENDED`
  and `RULES_REJECTED`; by this rule they read as `OTHER`.

### Stop and cleanup (host and joiner)

- `nosblox stop bo2rust`: host → shutdown file and token, grace period, Job end (slice 1).
  Joiner → Job end; `t6-client` has no stop file, so its window closes with exit 1,
  reported as "stopped by nosblox".
- At every end (Stop, window closed, crash, Job end) the session host first scans every
  file in the session folder except the three secret files for the code (canonical,
  grouped and lower-case forms) and records `codeScan: clean` or `found: <file names>`,
  never the code. Then it deletes `join-code.token`, `lobby-host.token` and
  `join-invite.json`. The next `launch` or `stop` deletes these files in any ended session
  a crash left behind.
- User-only files: `ports::secret::create_user_only` uses `CreateFileW` with `CREATE_NEW`
  and a protected DACL holding one full-access entry for the current user's SID. The
  `windows` features already enabled (`Win32_Security`, `Win32_Storage_FileSystem`) are
  expected to cover it; any added feature gets an ADR 0005 line. Off Windows it returns
  `UnsupportedWindows`.
- Implementation note (A2; coordinator accepted 2026-10-25): no `windows` feature was added; the two winnt.h
  constants of the unenabled `Win32_System_SystemServices` feature are local. The joiner's
  `stop` writes nosblox's own stop flag `shutdown.json` (no port reads it), then ends the
  Job without a grace period. For the crash cleanup a session has ended when its state is
  terminal or its Job is empty; a folder without `state.json` may be starting and is
  skipped. The code scan reports a file whose name holds the code without that name,
  follows no link, and is bounded (100,000 entries, depth 16).
- Logs stay in `sessions/<id>/logs/`, with each process's exit as in slice 1.

### P4.6 Desktop

Backend commands (`apps/desktop/src-tauri/src/ports.rs`; the IPC contract both lanes
build against):

| Command | Effect |
|---|---|
| `port_assets_import(package, path, confirmed)` | CLI `port-assets --import`. |
| `port_host(package, confirmed)` | Picks the RFC1918 IPv4 candidate (`nosblox_connect::lan_candidates`; none → `NO_LAN_ADDRESS`), runs CLI `launch --host --lan-address`, sends sessions to accepted BO2Rust invites (SD10), refreshes presence. |
| `port_join(inviteId, confirmed)` | Only a joinable `port-lobby` invite whose port compatibility is ready. Builds the stdin payload from the stored descriptor, runs CLI `launch --join-stdin`, refreshes presence. |
| `port_stop(package)` | As today; then revokes the host's session-sent BO2Rust invites and refreshes presence. |
| `port_status(package)` | As today; a change of `session.running` refreshes presence; `session.join.state = admitted` marks the invite joined (`invite_mark_joined`). |

Backend rules:
- `invite_send_session` refuses `port-lobby` from the webview. Only the backend builds
  it, from `port-invite` output.
- Every IPC body that carries a `Join` shows `port-lobby` as `{kind, host, port}` only.
- `CliPackages::installed("bo2rust")`: runtime built and verified and prepared folder
  complete (from `port-status`) → `InstalledPackage {bo2rust, manifest version, None}`
  plus `rev` and digest for the port check. Rev differs → `UpdateRequired` with short
  revs; digest differs → `HashMismatch`.
- `CliPackages::active_package` also reports `bo2rust` while `port-status` shows a
  running session of any kind (S5.3). The presence title is the manifest repo name
  without `.git` ("BO2Rust", not today's "BO2Rust.git").
- `bridge.rs`/`spawn.rs`: an optional stdin payload (≤ 4 KiB, written, then closed) for
  `launch --join-stdin`. `port-invite` output is parsed in the backend and never returned
  to the webview or copied into an error string.
- `Bounds.launch` grows from 5 to 10 minutes for host and join (verify ≤ 300 s plus
  identity ≤ 180 s).

Implementation note (C1, unreviewed):
- One `Bounds.launch` serves every `launch`, so Play also gets 10 minutes (it runs the
  same verify first). `port_assets_import` has its own 30-minute bound that ends every
  process it started.
- `invite_send_session` refuses every join for a BO2Rust invite, not only `port-lobby`
  (address and game-link joins for BO2Rust are out of scope).
- The automatic send (SD10) runs after `port_host` and after each `invites_sync`, where
  an accept arrives. It calls `port-invite` only while an accepted BO2Rust invite waits,
  and skips an invite whose version is not the current manifest version.
- `port_stop` revokes every session-sent BO2Rust invite, whatever session kind stopped,
  and also when the CLI answers `SESSION_NOT_RUNNING` (the window had closed). A host
  window that closes by itself revokes nothing until the next Stop.
- Every port IPC result keeps only the members `types.ts` names: `session.host` and
  `session.codeScan` stay in the CLI; `session.join` must be one of the three
  `PortJoinState` shapes, else null. `types.ts` is unchanged.
- The tracked `inviteId` lives in memory: after a desktop restart, an admission no
  longer marks its invite joined.
- `port_join` refuses with `REV_MISMATCH`, `PREPARED_MISMATCH` or `INSTALL_REQUIRED`
  before any launch, and refuses watch-only identities. An error of the join run that
  holds the code becomes `<CODE>: Joining failed. The session log has the details`.
- A presence refresh starts nothing: it sends only while sharing is on and signaling
  runs. Play (`port_launch`) refreshes it too.
- `CliPackages::package("bo2rust")` reads `catalog bo2rust` through the port bridge,
  because SkyCraft's `package_get` admits only `skycraft`.

UI (a Claude session, `apps/desktop/src`):
- BO2Rust page (`PortSetup.tsx`): the step "Prepared folder imported and verified"
  replaces "assets". Superseded on the page by Emma, 2026-10-26 (see "Page: Play and
  Invite" below): the button **Play** is the lobby host described here, and the one-PC,
  two-window run is a developer-mode test. **Host for friends** opens a
  confirmation listing the exact effects: LAN address, Windows may ask to allow
  t6-session, one window, two seats. While hosting: "Hosting on <address>, lobby open",
  and **Stop**.
- Invites (`Invites.tsx`): a received `port-lobby` invite shows its compatibility and
  **Join** (confirmation: verify, version check, world build of about 1–2 minutes, one
  window). Hosted BO2Rust invites read "Join details are sent automatically"; there is no
  join-details dialog for BO2Rust.
- Plain text per failure ID (`api/ports.ts`, real and mock):

| ID | Text |
|---|---|
| `INVITE_INVALID` | This invite's join details are damaged. Ask your friend for a new invite. |
| `REV_MISMATCH` | Your friend runs BO2Rust <host rev>; you have <local rev>. Use the same BO2Rust version. |
| `PREPARED_MISMATCH` | Your prepared BO2Rust folder differs from your friend's. Import the same folder. |
| `PREPARED_VERIFY_FAILED` | Your prepared folder doesn't match your Black Ops 2 files. Import it again or check the Black Ops 2 folder. |
| `PREPARED_INCOMPLETE` | Your prepared folder is incomplete. Import a complete one. |
| `DIFFERENT_BUILD:protocol` | Your BO2Rust uses a different network version than your friend's. Use the same version. |
| `DIFFERENT_BUILD` | Your game files differ from the host's (<field>). |
| `HOST_NOT_RUNNING` | Your friend's game isn't running any more. |
| `HOST_UNREACHABLE` | Can't reach your friend's PC. Use the same network; the host may need to allow BO2Rust in Windows Firewall. |
| `LOCAL_NETWORK_BLOCKED` | macOS blocked your game from reaching your friend's lobby. If you reopened nosblox while the game was running, press Stop, then Play, and join again. Otherwise open System Settings > Privacy & Security > Local Network and turn on nosblox. (nosblox's own ID, macOS only, 2026-11-30: a moving window (SD13) reports this error as `INTERNAL`; nosblox reads the window's log for `CLIENT_JOIN detail: … (os error 65)` written during that join, with no connect attempt of a second or more. Nothing else from the log is used.) |
| `BAD_CODE` | Your friend's game refused this invite. It may be out of date; ask for a new one. |
| `LOCKED_OUT` | Too many failed joins from this PC. Your friend must host again. |
| `FULL` | The lobby is full (2 players). |
| `HOST_LEFT` | Your friend closed the game while you were joining. |
| `CANCELLED` | The game window closed before joining. |
| `OTHER` | Joining failed. The session log has the details. |
| `NO_LAN_ADDRESS` | This PC has no home-network address, so friends can't reach it. |

### P4.7 Descriptor, lock and presence

- Descriptor: M3 `Join` kind `port-lobby` (multiplayer-m3.md D8), `packageId` `bo2rust`,
  `packageVersion` = manifest version, no `packageSha256`.
- Lock (SD7): checked when the invite list is shown (rev and digest from `port-status`)
  and again by the CLI at launch (rev, digest, verify, protocol).
- Presence: "Playing BO2Rust" while any session kind runs, read from the CLI's session
  state (S5.3). After Stop it returns to Online at once. After a window close it returns
  within 10 s while the BO2Rust page is open, otherwise at the next 4-minute refresh.

### Files and symbols

| Crate | File | Symbols |
|---|---|---|
| core | `src/catalog.rs` | `PATH_PLACEHOLDERS`/`VALUE_PLACEHOLDERS` + `world`, `bind`, `slot`; new `PORT_ROLE_IDS`; schema consts `PREPARED_SCHEMA`, `IDENTITY_SCHEMA`, `USERINFO_SCHEMA`, `CONNECTED_SCHEMA`; `templates`; launch-field checks |
| core | `src/ports/prepared.rs` (new) | `import`, `Receipt` (reads only the listed members), `prepared_digest`, `expand_world`, `check_drift` |
| core | `src/ports/secret.rs` (new) | `create_user_only`, `new_join_code`, `scan_for_code`, `remove_secrets` |
| core | `src/ports/join.rs` (new) | `JoinInvite` (`t6-join-invite/v1`; `Debug` redacts), `JoinRequest` (`nosblox-port-join/v1`), `parse_client_line`, `FailureId`, `JoinOutcome` |
| core | `src/ports/session.rs` | `SessionKind {Play, LobbyHost, Joiner}`; `plan_launch` → `plan_session`; `SessionPlan.kind`; `check_readiness` (bind address, world-v4); `read_identity`; `Host::run` per kind; `stop` cleanup; `port_status` (`prepared`, `session.kind`, `host`, `join`, `codeScan`); `check_assets` removed. Implementation note (A2; coordinator accepted 2026-10-25): `SessionKind` serializes as `play`, `host`, `join` (the desktop's `PortSession.kind`); `session` gains `host: {lobbyOpen}` and `codeScan` (`clean` or `found: <files>`), and once a session ended it still shows that session (`running: false` with its id, kind, address, join and codeScan), so a joiner's final outcome stays readable; `start_joiner` writes the code file; `port_invite`, `remove_ended_secrets` and `read_connected` are new |
| core | `src/ports/runtime.rs` | `platform::run_captured` made `pub(crate)` for verify and the probe |
| CLI | `src/main.rs`, `src/ports.rs` | `Launch {host, lan_address, join_stdin}`, `PortAssets`, `PortInvite`; stdin read ≤ 4 KiB |
| social | `src/signal/message.rs`, `envelope.rs`, `store.rs` | `Join::PortLobby`, `Join::validate`, redacting `Debug` (multiplayer-m3.md D8) |
| social | `examples/dev_relay.rs` (new) | dev relay for the one-PC proof |
| desktop | `src-tauri/src/ports.rs`, `signal.rs`, `presence.rs`, `bridge.rs`, `spawn.rs`, `main.rs` | commands above; `CliPackages::{installed, active_package}`; `hosted_descriptor` refuses `port-lobby`; `send_port_sessions`, `revoke_port_sessions`; view redaction; stdin payload |
| UI | `src/components/PortSetup.tsx`, `Invites.tsx`; `src/api/types.ts`, `ports.ts`, `tauri.ts`, `mock.ts`, `mockInvites.ts` | Host, Import, Join, failure texts |

Tests: `crates/nosblox-core/tests/port_fixture.rs` (the fake program also acts as
`t6-prepare verify`, `--protocol-version`, lobby server, identity-only and joiner client),
`port_session.rs`, new `port_prepared.rs` and `port_join.rs`;
`crates/nosblox-cli/tests/port_cli.rs`; new `crates/nosblox-social/tests/signal_port_lobby.rs`;
Tauri `*_tests.rs`; `apps/desktop/tests`.

### Lanes

| Lane | Who | Files | Size | Starts |
|---|---|---|---|---|
| B: descriptor + dev relay | Codex | `crates/nosblox-social` (signal, example, tests) | S, ≈ 500 lines | now (no BO2Rust dependency) |
| A1: manifest + prepared folder + Play | Codex | `catalog.rs`, `ports/prepared.rs`, `ports/runtime.rs`, `ports/session.rs` (assets → prepared, Play), CLI `port-assets` and status, manifest, core/CLI tests | M, ≈ 1,400 | after BO2Rust launcher-join and P1 merge; final rev at JF0 |
| A2: lobby host + joiner | Codex | `ports/secret.rs`, `ports/join.rs`, `ports/session.rs`, CLI `launch`/`port-invite`, tests | L, ≈ 2,000 | after A1 (both edit `session.rs`) |
| C2: UI | Claude session | `apps/desktop/src/**` | M, ≈ 800 | after B, against the mock API |
| C1: desktop backend | Codex | `apps/desktop/src-tauri/src/**` | M, ≈ 1,000 | after A2 and B |
| Docs | coordinator | AGENTS.md pin, ADR 0008 stdin paragraph, backlog | — | with JF0 and C1 |

Waves: B ∥ A1; then A2 ∥ C2; then C1. No two parallel lanes share a file. Total ≈ 5,700
lines including tests.

### Out of scope

- WAN, Tailscale or 100.64/10, tunnels, relays carrying game bytes, discovery.
- Sharing a seeded folder with anyone but Emma's own PCs (BO2Rust O4); zone-native
  folders (BO2Rust P3–P8).
- nosblox running BO2Rust scripts, `--seed` or `t6-prepare recipe`, or reading BO2Rust
  `private/`.
- More than two players; picking the mode from nosblox (the host picks in the lobby);
  the typed J1 join; game-link or address joins for BO2Rust; reachability probes of a
  BO2Rust host (a bare TCP connect could count toward its per-IP lockout).
- In-game nosblox names (V2), avatars, hub (V1); the identity cache
  (GAP-LAUNCHER-JOIN-IDENTITY-CACHE); an output-hash lock (Q2); firewall changes (E7).
- Two identities on one PC in release builds (`NOSBLOX_DATA_DIR` is debug-only by design).

### Acceptance

"Fixture" = `cargo test`/`npm test` with fake binaries and temp folders. "Live" = the
coordinator on Emma's PC, no game window. "Emma" = a game launch (gate 3) or a playtest.

| ID | Check | Kind |
|---|---|---|
| JA1 | Manifest: new roles, placeholders and schemas accepted; an unknown role id, `{world}` inside an argument, `{slot}` outside a session tail, `{bind}` on another role or an unknown schema is refused; the repinned manifest validates. | fixture |
| JA2 | Import: a fake folder copies and verifies. Refused with nothing written to `assets/`: a `.git` ancestor, a junction, a source in the BO2 folder, a missing marker, an incomplete receipt, over the bounds. Fake verify exit 1 → copy removed, paths reported. A crash between copy and swap (test hook) leaves the old folder intact. Negative control: one flipped byte in the copy makes the fake verify fail. | fixture |
| JA3 | World splice and drift: reserved flags, unknown tokens, escaping paths and absolute literals refused; a receipt `launch.roles` that differs from the manifest in one argument → `PORT_CONTRACT_DRIFT`; an identical one passes. | fixture |
| JA4 | Prepared digest: equal for a copy at another path; different when one product hash or one install ref changes. | fixture |
| JA5 | Secret files: create-new refuses an existing file; the DACL is protected with one entry for the current user (Windows). Negative control: a file made with `fs::write` fails the same check. Codes are 20 canonical Crockford characters; 1,000 draws are distinct. | fixture |
| JA6 | Play from the prepared folder: server, two clients, loopback, orderly stop (slice 1 tests ported). | fixture |
| JA7 | Lobby host with fake binaries: verify → tokens → probe → server with `--bind <ip>:0` → readiness check (wrong IP and port 0 refused) → launch file → host client → invite; `port-invite` JSON. The code is absent from plan, state, logs, launch file, `describe()` and `launch` stdout. Stop removes all three secret files; `codeScan: clean`. Negative control: a fake client that prints the code → `codeScan: found`. | fixture |
| JA8 | Joiner refusals before any process: public, link-local and IPv6 addresses, hostnames, port 0, lower-case, grouped or short codes, an extra key, over 4 KiB → `INVITE_INVALID`; wrong rev → `REV_MISMATCH`; wrong digest → `PREPARED_MISMATCH`. Fake verify exit 1 → `PREPARED_VERIFY_FAILED` before the probe. Probe mismatch → `DIFFERENT_BUILD:protocol` before the identity role. Identity timeout or malformed file → failure. | fixture |
| JA9 | Joiner outcomes: marker → `admitted`; `BAD_CODE:19` then exit with no marker → `failed BAD_CODE:19`; a failure then a marker → `admitted`; exit with nothing → `CANCELLED`; unknown ID → `OTHER`; hostile `arg` (control characters, 10 KiB) dropped; `join-code.token` gone at the end. | fixture |
| JA10 | Two sessions over real loopback sockets from two temp data folders: the fake client presents the code file's code; the fake server checks it against its `--join-token-file` → joiner admitted. Negative controls: wrong code → `BAD_CODE:19`; host stopped first → `HOST_NOT_RUNNING`. Proves nosblox's plumbing, not BO2Rust's behaviour. | fixture |
| JA11 | CLI: `--join-stdin` refuses over 4 KiB and non-JSON; `port-invite` refuses without a running lobby-host session; JSON shapes match goldens. | fixture |
| JA12 | Social: `port-lobby` round trip; every field refusal of multiplayer-m3.md D8; a bad stored descriptor → `SIGNAL_STATE_CORRUPT`; `Debug` output holds no code; existing kinds unchanged. Negative control: dropping the envelope key list for `port-lobby` makes the unknown-key test fail. | fixture |
| JA13 | Desktop backend: no IPC body (`invites_get`, `invites_sync`, `port_*`) contains the code (scan); `invite_send_session` refuses `port-lobby`; accepted invite plus running host → exactly one session sent, none when not hosting; Stop → revoke; `port_join` on a revoked or expired invite is refused before any CLI call (negative control: the same invite before the revoke reaches the CLI); compat mapping; presence `bo2rust` with title "BO2Rust"; the stdin payload never appears in errors. | fixture |
| JA14 | UI: every state (no folder, importing, verify failed, hosting, ready, update needed, folder differs, joining, admitted, each failure text) in mock mode; `npm test`, typecheck, lint, build. | fixture |
| JA15 | Workspace and Tauri `cargo test`, clippy `-D warnings`, fmt, with counts. | fixture |
| JA16 | The dev relay refuses loopback and public binds; on this PC's RFC1918 address two identities exchange an invite through it. | live |
| JA17 | The `<PIN>` build of three outputs pass runtime verification (P4.3); `port-assets --import` of Emma's seeded folder → verify exit 0, cold and warm times recorded; the drift check passes on the real receipt; `t6-client --protocol-version` prints the plan's protocol. | live |
| JA18 | One-PC journey below. | Emma |
| JA19 | Two-PC playtest below (guide 05). | Emma |

### One-PC journey (JF7; Emma; gate 3, exact commands for approval)

Before: JF0–JF6 done; Emma's seeded folder at `%LOCALAPPDATA%\BO2Rust\prepared\raid`.

1. Relay: Emma's private LAN relay, or
   `cargo run -p nosblox-social --example dev-relay -- --bind <this PC's private IPv4>:7777`.
   D5 allows `ws://` only for RFC1918 or link-local literals, so a loopback relay cannot
   be used. Windows may ask to allow it; Emma answers (E7).
2. Frontend: `npm run dev` in `apps\desktop`. Steps 3 and 4 also run in `apps\desktop`.
3. Identity A (host):
   `$env:NOSBLOX_DATA_DIR="$env:LOCALAPPDATA\nosblox-dev\host"; .\src-tauri\target\debug\nosblox-desktop.exe`
4. Identity B (friend), another terminal:
   `$env:NOSBLOX_DATA_DIR="$env:LOCALAPPDATA\nosblox-dev\friend"; $env:WEBVIEW2_USER_DATA_FOLDER="$env:LOCALAPPDATA\nosblox-dev\friend-webview"; .\src-tauri\target\debug\nosblox-desktop.exe`
5. In each: create an identity; follow the other; add `ws://<IPv4>:7777` as a private
   relay with the plaintext confirmation; private-only mode; presence on, the other
   picked.
6. In each: BO2Rust page → choose folders, Build, Import the prepared folder.
   Record whether the two runtimes' output hashes match (evidence for Q2).
7. A: **Host for friends** → one window → ONLINE → CUSTOM GAMES. B sees A "Playing
   BO2Rust".
8. A invites B; B accepts; A types nothing; B's invite reads "Ready to join".
9. B: **Join** → window on Connecting → A's lobby as non-host, roster 2. A: START → both
   in CHOOSE CLASS; one kill each.
10. Late join: B stops; A keeps playing and invites again; B joins → CHOOSE CLASS.
11. Negative control: A stops → B's open invite reads cancelled (revoke), or B's join
    shows the `HOST_NOT_RUNNING` text.
12. End: both stop. Presence Online on both; `port-status` shows `codeScan: clean`;
    `Get-ChildItem -Recurse "$env:LOCALAPPDATA\nosblox-dev" -Include *.token,join-invite.json`
    returns nothing; logs are in each `sessions\<id>\logs`.

Report (guide 05): nosblox commit, BO2Rust `<PIN>`, times from Join to window and to
lobby, everything that failed.

### Two-PC playtest (JF8; Emma; guide 05)

- PC 2: nosblox at the same commit; its own BO2Rust checkout at `<PIN>` (build source);
  its own BO2 install; the seeded folder copied from PC 1 by a private route (USB or LAN
  share; Emma's PCs only, O4). Each PC runs the debug desktop as in steps 2–3, without
  a second identity.
- The relay runs on PC 1's private IPv4 and is added as private on both PCs.
- PC 1 hosts. Windows asks to allow `t6-session.exe` (and the dev relay); Emma answers (E7).
- Steps 5–12 above across the two PCs, plus: PC 2 leaves and rejoins through J1 **Join**
  with no typing (launcher-join A9 step 4).
- Pass: PC 2 lands in PC 1's lobby without typing, both play, both stop cleanly, no
  secret file is left, presence is Online.

### Slice 2 risks

- Coordinator rulings on lane A2 questions (2026-10-25): BO2Rust also emits `ADDR_FORMAT`,
  `GAME_ENDED` and `RULES_REJECTED`; slice 2 keeps the closed failure set and shows them as
  `OTHER` (no new UI text yet). Tailscale 100.64/10 stays refused: WAN and Tailscale are out of
  scope. The desktop backend (lane C1) supplies `inviteId` and maps `host` and `codeScan` itself.
- The BO2Rust plans may change before merge; JF0 rechecks every argument and schema.
- If one PC must re-prepare its folder, its digest changes → `PREPARED_MISMATCH` (fails
  closed; SD4).
- Cold `verify` over about 1.85 GiB plus about 4 GiB of install refs is unmeasured;
  bounded at 300 s.
- On one PC both identities share one IP, so the host's per-IP lockout (20 failures) is
  shared (launcher-join L8). Two WebView2 processes are kept apart by
  `WEBVIEW2_USER_DATA_FOLDER`; that both windows open is unverified.
- Disk: each data folder holds its own runtime build and a 1.85 GiB prepared folder.
- A nosblox build without D8 refuses a `signal-state.json` that holds a `port-lobby`
  descriptor (multiplayer-m3.md D8 compatibility).
- The shutdown token stays in arguments (SD8).
- Firewall and LAN routing on real networks remain untested until JF8 (E7, M3 S6.4).

### Open questions for Emma (each changes what is built)

- **Q1 In-game names.** Answered 2026-11-30 (SD12 amendment): your nosblox profile name
  for BO2Rust; `Host` and `Guest` only as the fallback.
- **Q2 Lock on output hashes.** Default: no; shown only (SD7). Yes would refuse every
  join between separately built runtimes unless their builds are byte-identical.

## Risks

- **BO2Rust moves fast** (about 2,000 commits since the last pin). Every repin can change
  flags or schemas. Mitigation: exact pin, strict schema ids, fixture tests per schema.
- **The build runs third-party code** (build scripts, proc macros). Mitigation: the
  pinned commit is Emma's own, and the build runs as the user, never elevated. This is
  not a sandbox.
- **Licence:** without one, nosblox must not publish or share this package (E1).
- **Content identity:** `mp_raid.ff` differs between BO2 versions or regions. A hash
  mismatch blocks joining instead of guessing.
- **Firewall and LAN routing** on real networks are untested (E7; M3 S6.4 is still
  pending).

## Out of scope

- Launching retail BO2, writing to its folder, Steam multiplayer, VAC.
- WAN play, tunnels, relays carrying game traffic.
- `prepared-content` mode, asset extraction pipelines.
- Other ports, catalog publishing, prebuilt release hosting.
- The port-sdk status contract, sandboxing (AppContainer), capability reports,
  antivirus scanning (roadmap phase 2 items, which Emma can add).

## Amendment: pinned releases (HX11, 2026-11-19)

Status: **built on lane HX11, merged 2026-11-28 after a coordinator review of the
combined branch and fix round R1-R7; fixture-tested on Windows only.** The fix round
put `release setup|approve|play` under the catalog's listed-only gate (fail closed
without the catalog folder), made `release plan`, `release status` and Play planning
read-only for player files, kept the player's path out of the session plan (the host
resolves `{user-file:<id>}` right before start; the plan carries `user_files`), and
passes `--catalog-dir` to the session hosts. Source:
hub-redesign.md D4, D5 and flows 2, 3, 6 and 11 (coordinator's choice on Emma's "you pick
and work", 2026-11-16) and ADR 0014's `release` block. BO2Rust stays `local-dev` and is
unchanged. Code: `crates/nosblox-core/src/ports/release.rs`, CLI `nosblox release …`
(`crates/nosblox-cli/src/release.rs`).

**Review budget:** two independent reviewers, one fix round.

### What runs

Only a v2 port-model entry whose `release.execution` is `pinned-release`, and only its
`release.run` target for the current platform. Its program owns simulation, saves and
networking; nosblox starts and stops it and never forwards its traffic.

### Admission (before anything else)

- Every `requires.games` entry must be a registry game, else `UNKNOWN_GAME`. A game with
  `online_anti_cheat: true` is refused in any role (`POLICY_REFUSED`), before anything is
  read, cached, unpacked or started.
- The same gap existed for `local-dev` ports: no code asked the registry. `plan_session`
  now refuses a policy-listed game, top-level or in a content mode, unless it is a
  registered read-only content source used in that role (Black Ops 2 for BO2Rust, P4.1).
  An unknown game id is not refused there, as before. `prepare` (the BO2Rust build) does
  not call it yet.

### Obtaining

Only through the existing content-addressed cache (`<data>/cache/<sha256>`, exact size
and SHA-256 at import and again before unpacking):

- a local file with the pinned bytes: `--file <path>` or a file of the pinned size in the
  top level of the Downloads folder (`manual`, and any `direct` pin the player already
  has). Files of another size are never opened;
- a `direct` pin not yet cached: the existing HTTPS fetch of `install`/`fetch`, only with
  `--approve-download`. No new network code and no new host rule were added.

Limits of that path: a pin above the cache bound (512 MiB) is refused at plan
(`RELEASE_TOO_LARGE`); the fetch's 60 s time limit applies to `direct` downloads.

### Folder layout

```
<data>/ports/<package>/
  release/
    <artifact sha256>/        unpacked files only; the program's working directory
    <artifact sha256>.json    record (nosblox-release-unpacked/v1), written last
    .unpack-<id>/ .discard-<id>/   leftovers, never trusted, deleted by the next setup
  release-session.json        pointer to the latest session
  sessions/<id>/              plan.json, state.json, session.log, logs/program.*.log
```

Unpacking uses the existing guarded zip and 7z readers (no traversal, absolute, drive or
backslash paths, reserved device names, link or reparse entries, encrypted entries;
at most 16,384 entries, 512 MiB in total and 128 MiB per file; duplicate, case-colliding
and file/folder-prefix names refused). Files are written new into a temp sibling, every
parent checked to stay inside it, then the folder is renamed into place and the record is
written. A folder without a valid record is never trusted; a crash at any point leaves
something the next `setup` discards (tested with an injected failure after the second
file, after the rename and after the record). The record lists every file's relative
path, size, SHA-256, format, approval reasons and stamp (size, modification time, volume
and file id).

### Approval set

A file needs the player's per-hash approval when any reason applies: `run-target` (always
the exe), `native-code` (PE, ELF, Mach-O or class by content), `container` (zip or 7z by
content, or a `.zip`, `.jar` or `.7z` name), `native-name` (`.exe`, `.dll`, `.sys`, `.ocx`,
`.asi`, `.so`, `.dylib`, `.bundle`, `.node`, `.efi`, `.drv`), `script-name` (ADR 0014's
script suffixes) or `partial-analysis` (an analysed format whose report is not full). An
empty file needs none (it has no code); once it gains content the drift rule refuses it.
Capability reports are stored for these files at setup. Approvals use the existing trust
store (name `<artifact id>/<path>`, size, SHA-256, the artifact's official URL); a new
hash needs a new approval; approval is consent, not a safety claim.

One consent per new hash set: `release plan --json` carries what will be obtained (name,
bytes, SHA-256, official source, acquisition), where it unpacks, the run target and
arguments, the player files, the manifest's runtime-download disclosure, every file to
approve with its reasons and capabilities, the files a fresh unpack would delete
(`setupReplaces`), and a `digest` over the pins, the run target, the runtime-download
disclosure and the approval set. The set is known once every pinned file is cached
(`approvalsKnown`; `plan` then reads the cached archives in memory, `status` never does);
`release approve --expect-plan <digest>` approves exactly that set and refuses any other
digest (`PLAN_CHANGED`). The desktop therefore needs two consents when a file must be
downloaded first (download, then hashes), one when every file is already cached.

### Blocklist and drift

The blocklist is checked for every pinned archive hash at plan and setup, for every member
hash before anything is written, and for every archive and recorded file hash at approval,
at Play planning and again in the session host. Removal never needs it.

Before every launch (CLI) and again in the session host after the approved files are
held open against writes: every approved file must be present, a regular file, and have
its recorded stamp, or when the stamp changed, its recorded size and SHA-256. Any other
recorded file whose stamp changed, and any file the record does not list (the program may
write data into its folder), must not be native, runnable or a container by name or by its
first 64 KiB; a file that cannot be read is refused. Links and reparse points anywhere in
the folder are refused. Each refusal is `RELEASE_CHANGED` with the remedy "run `nosblox
release setup <id> --yes`", which unpacks the pinned file again; unchanged hashes keep
their approval. Unpacking fresh deletes what the program wrote inside that folder (its
own settings or portable saves): the plan lists those files as `setupReplaces`, the CLI
names them before its confirmation, and the setup report lists them as `replaced`.

### Launch

- The run target is re-validated at launch: a relative path inside the unpacked folder,
  a regular recorded file whose record says `run-target`, canonically inside the folder.
- Arguments are an argument vector, never a shell line. The only placeholder is the whole
  argument `{user-file:<id>}` for an id the manifest's `user_files` declares (validator;
  every other brace form stays refused). At launch it becomes the absolute path that
  `userfiles::verified_path` (HX10) returns, resolved by the session host right before
  start; launch fails closed with
  `USER_FILE_MISSING` when there is none, or when the path is not an absolute regular
  file. The player's file is never copied or changed.
- The session host (`release __host`) is spawned without inherited handles and with the
  game environment allowlist. It refuses when elevated (`ELEVATED_LAUNCH`), holds the
  approved files open against writes, checks the blocklist and approvals again, then starts
  the exe in a named Job Object (no kill-on-close) with the working directory set to the
  unpacked folder, the environment allowlist, only its three standard handles and
  `logs/program.stdout.log` / `.stderr.log`. The CLI's exit does not end the program.
- `release stop`: a close request to the program's visible windows (only processes in the
  session's Job), the grace period (15 s; none when there is no window), then the Job is
  ended. A reused PID of another program is never touched.

### Removal

`release remove --yes` deletes `<data>/ports/<package>/release/` only (unpacked folders,
records, leftovers, and any file the program wrote inside them, listed in the plan as
`unrecorded`), refused while a session runs. The cache entry, approvals, reports, session
logs, the player's own file and everything the program wrote elsewhere (saves, settings)
stay.

### Refused

A source build or passthrough entry (`NOT_A_PINNED_RELEASE`); a policy-listed or unknown
game; a pin over the cache bound; an archive that the guarded readers refuse; a run target
missing from the archive or not the platform's native program by content
(`RELEASE_CONTRACT`); bytes that differ from the pin (`CACHE_CORRUPT`); an unapproved or
revoked hash; drift; elevation; an undeclared or unverified player file; a second session
while one runs; setup or removal while a session runs.

### Not built

- macOS: plan, setup, approval and removal are platform-neutral code, but Play is refused
  (`UNSUPPORTED_PLATFORM`). The unix session code is not compiled on this Windows PC, the
  archive readers keep no exec bits, and the unix supervisor has no cross-process Job.
- Multiplayer and invites for pinned releases; `run-pinned-extractor` (D6b); the desktop
  surface. (Updates, HX14, and the catalog gate, HX9, now cover pinned releases.)
- A real upstream release has not been set up or run (each pin is a gate-1 approval, and a
  first real run is gate 3).

## Changes to existing documents (part of P4.0)

- AGENTS.md: replace "never execute a BO2Rust port from nosblox in this milestone" and
  "Rust ports are manifest validation only" with a pointer to this spec. Add the
  `local-dev` execution value.
- ADR 0001: record that ports with `execution: local-dev` may run under P4.5's
  supervisor.
- `docs/backlog.md`: add P4.0–P4.8.
