# Native port execution, with BO2Rust first (milestone 4)

Status: **approved by Emma on 2026-10-17 with the recommended default for every decision
(E1–E7).** P4.0 (pin and provenance) is next; no code yet.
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

### P4.3 Runtime build and approval
- Build into `LOCALAPPDATA/nosblox/runtimes/bo2rust/<rev>/` from an export of the
  pinned commit (E3): no `.git`, no `private/` folder, no retail files.
- Record each output's size and SHA-256. Every new output hash needs the existing
  native-hash approval and the blocklist check before first launch.
- A changed output hash on a later build blocks launch until approved again.
- Acceptance: a fixture "port" crate builds and is approved in tests; build failure and
  hash drift are reported plainly; the first real build is Emma's call (E3, gate 1 if
  crates must be fetched).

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
- CLI: `nosblox plan bo2rust`, `prepare bo2rust` (build plus approval), `launch bo2rust`,
  `status`, `remove bo2rust`. Each shows its exact effects and needs confirmation, like
  the SkyCraft commands.
- Desktop:
  - a port package page showing BO2 content found, runtime built and approved, and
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
  1. Phase A, one PC: build approved, session starts, both clients join, orderly stop,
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

## Changes to existing documents (part of P4.0)

- AGENTS.md: replace "never execute a BO2Rust port from nosblox in this milestone" and
  "Rust ports are manifest validation only" with a pointer to this spec. Add the
  `local-dev` execution value.
- ADR 0001: record that ports with `execution: local-dev` may run under P4.5's
  supervisor.
- `docs/backlog.md`: add P4.0–P4.8.
