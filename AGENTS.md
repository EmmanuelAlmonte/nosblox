# nosblox Milestone 1 project rules

Follow the parent's AGENTS.md when present. Emma's current instructions and
corrections outrank agent plans and historical evidence. Keep user-facing
responses concise; rigor and verification remain mandatory.

## Name history

nosblox here means the Nostr game launcher started on 2026-10-05 in this repo.
An earlier, unrelated project used the same name: GitHub
`EmmanuelAlmonte/nosblox-legacy` (created 2026-04-02 as `nosblox`; renamed and archived 2026-10-05), formerly checked out at
`C:\Users\emman\QBitNostrW\nosblox`. Never apply that project's memories, paths,
skills, goals or data to this one. If a memory or note mentions nosblox and
predates 2026-10-05, or refers to QBitNostrW, treat it as the old project and
ignore it.

## Product vision (Emma, 2026-10-25)

nosblox aims to be an OASIS-like platform on Nostr: one identity, one friends list
and one way to invite people, across two kinds of games.

- **Existing games:** play the games you own, mod them, and share mods and setups
  with friends. Passthrough mods (SkyCraft), native ports (BO2Rust) and the curated
  hub entries (docs/design/hub-redesign.md) are this half.
- **New games:** create, publish, discover and play new games, including AI-made
  ones. These would be native packages with their own runtime and assets (ADR 0010,
  a sketch; nothing in the schema yet).

Milestones deliver this step by step (docs/design/architecture.md section 6). A limit
under "Scope and specification" belongs to the current work, not to the product. A
later milestone changes it through its own spec and Emma's approval. Emma approved the
vision on 2026-10-25; this wording was folded in from the parked M5 branch on
2026-11-19 (hub-redesign.md D12) and still awaits her read.

## Current state

Read docs/recon-m1.md and docs/implementation-m1.md before continuing. Emma approved
manual SKSE acquisition on 2026-10-05 and corrected the canonical design.
The acquisition contradiction is resolved. Emma's acquisitions of 2026-10-06
established the SKSE 2.3.1 and Address Library v13 pins (manifests/components.json).
Live acceptance passed on 2026-10-07 (docs/report-m1.md, "Live acceptance"):
install, SKSE and SkyCraft load, hidden Minecraft startup, launch through nosblox
and exact uninstall on Emma's Steam Skyrim 1.7.104. SkyCraft is not installed now.

On 2026-10-09 Emma requested production quality, Nostr features and
private-relay/P2P multiplayer. docs/design/multiplayer-m3.md is that work's
specification and phase plan; docs/backlog.md tracks every criterion's status,
evidence and active Codex lanes. Keep the backlog current in each commit.

On 2026-11-14 Emma requested mod verification and zap tips ("focus on improving
and implementing the Nosblox mods validation/verification and zaps tipping
features"). docs/design/verification-and-tips.md is that work's specification;
docs/backlog.md tracks its rows. On 2026-11-15 she said "Use the NDK" for zaps (the
Nostr Dev Kit, `@nostr-dev-kit/ndk`), asked for a comparison, and then chose the Rust
libraries ("Yes, use Rust"): the zap client is written in Rust in `nosblox-social`
(ADR 0012). The first slice was built on 2026-11-15: capability reports, evidence,
`inspect`, `fetch`, `blocklist` and their desktop surface (TV1-TV5, TV8), and tips
paid from the player's own wallet (ZT1-ZT8, ZT11). It is fixture-tested on Windows
only; the spec's status block says what is built, tested and not tested. No real
provider was contacted and no real tip was paid (ZT10, gate 5). The rows of spec 2.8
and everything spec 3.1 lists under "Not built" still need their own go-ahead.

On 2026-11-16 Emma asked for a real test environment in place of fixtures ("Can't we
set up a proper test environment using Lightning Network testnet accounts, wallets,
and nodes?", "permanently set up the test accounts and necessary Lightning
infrastructure"). Spec 3.15 and ADR 0013 are that work: a private regtest network in
Docker (`lab/lightning`), a lab provider, and a lab build of the app made with the
cargo feature `zap-lab`. Backlog rows ZT12 to ZT14 track it.

On 2026-11-16 Emma also asked for a full hub and UX redesign (verified mods, crossplay
tools, recompilations and trustworthy open-source projects, plug-and-play, a new visual
style), with Opus 5.5 subagents only for that work. docs/design/hub-redesign.md is its
specification. She delegated its decisions ("you pick and work"); the coordinator took
the defaults of its section 0: direction A with C's setup stepper, a small curated
catalog shipped as data in this repo (no catalog server), the first new titles OpenTTD,
OpenRCT2 and OpenMW, `execution: pinned-release` for upstream releases, bring-your-own
game files hashed on the player's PC only, one consent screen per new hash. The lines
under "Scope and specification" and "Manifest and admission" now state these choices;
every approval gate still holds (each new pin is a gate-1 approval). Backlog rows HX1
to HX16 track it.

On 2026-11-19 Emma set the goal "complete all" of: HX2, HX8 to HX11, HX13, HX14, the
later rows HX15 and HX16, the Mac rows MP0, MP3, MP4 and MP7, TV6, TV7, the later rows
TV10 to TV12, S8.3 and the eight open S8.1 findings. That is the go-ahead to build
those rows, including the ones marked "later". It approves no gate: no download, no
real pin, no real payment and no setting change came with it. Where a later row needs
something that does not exist (events that hold a file, a verifier service, other
curators), only its local, fixture-tested part is built and the backlog says what is
missing.

## Scope and specification

- Milestone 1 only: original-game passthrough deployment, launch and exact
  restoration for SkyCraft on Windows. Native port execution follows
  docs/design/ports-m4.md (Emma approved 2026-10-17): only manifests with
  `execution: local-dev`, or `execution: pinned-release` of a listed catalog entry
  (ports-m4.md amendment, HX11, inside Emma's 2026-11-19 goal), may run, and only
  through that spec's supervisor. Every other port stays manifest validation only.
- docs/design/architecture.md is the canonical design (moved from Bridgeworks),
  especially sections 3, 4.2-4.4, 5 and 7. Report contradictory evidence; never
  silently change the specification.
- Read the sibling ai-game-modding-guides guides 02, 06, 08 and 09. Guide 05
  governs Emma's live playtest reports.
- Bridgeworks is read-only, including uncommitted work and tags. Do not archive,
  restore, clean, commit, tag or modify it.
- BO2Rust is read-only reference material. Inspect private/environment/paths.json
  and scripts/mp/run-raid-slice.ps1 for shape only. Never copy private paths into
  this repository. BO2Rust is pinned at 5211c776 (macos.md MP6, 2026-10-26;
  before that d60deaa7, the ports-m4.md `<PIN>` of JF0, and 26e88487, Emma,
  2026-10-17); nosblox builds and runs it only as ports-m4.md specifies, never
  from the BO2Rust checkout's own scripts, and never writes to that checkout.
- The game or port owns its simulation and networking. The launcher process never
  steps a game, relays gameplay traffic, or owns game authority. A port, a pinned
  release or a later native game runs as its own supervised process.
- Keep identity/social, signaling, optional connectivity and game data separate.
  Multiplayer support is limited to docs/design/multiplayer-m3.md (Emma,
  2026-10-09): private presence, invites and session signaling over Nostr, and
  connectivity that reaches the game's own networking. Never forward game bytes.
- The hub follows docs/design/hub-redesign.md (Emma, 2026-11-16; decisions D0 to D12
  taken by the coordinator on her delegation). In scope: a small curated catalog kept
  as data in this repository (`registry/catalog/`) and shipped with the app; titles
  beyond SkyCraft and BO2Rust only as entries of that catalog, each pin a gate-1
  approval; the bring-your-own-file check, which hashes the player's file on their PC
  and never uploads, copies or shares it. Do not implement a catalog server, an upload
  or publishing service, third-party catalog APIs, detection of more stores, port
  execution beyond ports-m4.md and its amendments, or a virtual file system.
- Nostr identity and friends (milestone 2, phase 1) is implemented in
  `crates/nosblox-social` and the desktop app (Emma approved, 2026-10-08).
  docs/design/social-m2.md is its specification. Presence, invites and private
  relays now follow multiplayer-m3.md. The NIP-46 remote signer (phase 2) follows
  docs/design/social-m2-signer.md; DMs, NIP-05 verification and avatars remain
  out of scope. Zap tips follow docs/design/verification-and-tips.md (Emma,
  2026-11-14; in Rust, not the NDK, Emma, 2026-11-15). The first slice is the
  coordinator's default, not Emma's wording: the player pays from their own wallet.

## Risk and execution bounds

- Work Mode: high_risk for deploy/restore, because it writes real installations,
  and for zap tips, because they sign with the player's identity and contact
  third-party hosts (verification-and-tips.md section 5); standard for the other
  milestone work.
- Minimum Win: all fixture acceptance and required Cargo checks, followed by
  approved live install, Emma playtest and verified uninstall.
- Stop After: the specified milestone. Harden only unresolved acceptance needs.
- Use independent implementation/evaluation for high-risk work as applicable.
  Declare a finite review iteration budget when implementation starts.
- Do not invent approval, ownership, scope or completion from silence or history.
- Missing parent goals/ tooling must be skipped and reported, not reconstructed.

## Repository and Rust shape

- The only remote is Emma's private `origin` (EmmanuelAlmonte/nosblox, approved
  2026-10-07). Only the coordinator pushes, and only reviewed `main`. Never push
  elsewhere or make it public without Emma.
- Maintain a default-deny whitelist .gitignore with narrow source allow rules.
- Never commit game files, assets, retail executables, generated game trees,
  extracted content, accounts, logs, pre-images or private machine configuration.
- Generate fixture trees at test time in temporary directories, synthetic bytes
  only. Tests always override the data directory.
- Build a Cargo workspace: nosblox-core library with catalog, detect, components,
  cache, deploy and supervisor modules; nosblox-cli binary. Commit Cargo.lock.
- Keep dependencies minimal: serde, serde_json, sha2, clap and windows for Job
  Objects/version resources. Justify every added dependency in an ADR.
- Windows is the target. Put platform code behind cfg(windows); preserve portable
  compilation where inexpensive. No toolchain/system installation without approval.
  Exception (Emma, 2026-10-26): the BO2Rust port and the social features also target
  macOS on Apple Silicon (docs/design/macos.md, ADR 0011); SkyCraft stays Windows-only.
- Use LOCALAPPDATA/nosblox for content-addressed cache, ledgers, pre-images and
  session logs; expose an environment variable override.

## Checkouts, worktrees and cleanup

- Work on `main` in this checkout (`nosblox`) by default. That applies to the
  coordinator and to delegated agents alike. Stage and commit only your own
  files, by path.
- Worktrees are rare exceptions. Create one only for a concrete concurrency or
  isolation need that cannot reasonably be handled on `main`, for example two
  agents running in parallel whose changes would otherwise interfere.
  Spawning an agent, running several agents, or a task's size, file count,
  language or deploy involvement does not by itself justify a worktree.
- When a worktree is needed: `git -C nosblox worktree add ..\nosblox-<task> -b
  <area>/<task> main`. The coordinator merges it into `main` after review, then
  removes it with `git worktree remove`, never by deleting the folder.
- Only the coordinator pushes, and only reviewed `main` to the private `origin`.
  Agents never push; no other remote without Emma.
- Tests and probes write only inside their own temporary directories and delete
  them when they finish. Report any leftover path you could not remove.
- Do not keep files because they already exist. Build output, caches and scratch
  data are disposable; anything worth keeping is committed with a reason.
- Bridgeworks is frozen at tag `bridgeworks-final` and is reference only.

## Windows Firewall: one path per port (Emma, 2026-11-30)

Windows Firewall keeps a program's inbound permission by its exact path. Every new
path makes Emma click Allow again; never cause that. ports-m4.md P4.3 ("Stable launch
path", "One firewall path per port") is the rule; in short:

- A lobby other PCs can reach runs only from
  `%LOCALAPPDATA%\nosblox\ports\<package>\active\…`. nosblox refuses any other path
  with `FIREWALL_PATH`. Never weaken, bypass or special-case that check, and never
  launch a port executable from `runtime/<rev>`, a cargo `target` folder, a worktree or
  a temp folder with a non-loopback bind.
- Tests, probes and second profiles on one PC (`NOSBLOX_DATA_DIR`) host on
  `127.0.0.1` only. A test never binds a LAN address or `0.0.0.0`.
- Start the desktop app for live tests the way Emma does (Explorer, or the desktop
  `.cmd`), never in a way that creates new top-level `%LOCALAPPDATA%` folders from a
  sandboxed shell: Windows redirects those into another app's `LocalCache`, and that
  is a new path.
- Run `apps/desktop/scripts/firewall-path-check.ps1 -Since <start time>` before and
  after every Windows build, repin, deploy or live test, and report its result. A
  `FAIL` is a bug to fix, not something to ask Emma to approve.
- Never create, widen, disable or delete a firewall rule, and never claim a prompt
  "won't come back" without that script's output since the change.

## Manifest and admission

- One manifest schema v1: kind passthrough or port, preserving the actual distinct
  data models. No fake creator identity or Nostr keys.
- Closed install vocabulary: extract-to, copy, require-file. Include ini-set only
  if SkyCraft actually needs it. The verified stock INI currently needs no change.
- Manifests are data. Never convert fields into shell commands or arbitrary paths
  outside declared roots. Reject traversal, unknown operations and UNRESOLVED.
- Never invent versions, URLs or hashes. Pin from real artifacts or official
  sources; record source URL and date checked. Unknowns remain UNRESOLVED and
  fail validation. Emma's first legitimate manual acquisition establishes the pin:
  record acquired-by Emma, official page, acquisition date, exact filename, measured
  bytes and SHA-256 after archive/runtime sanity checks. Later files match exactly.
  Do not scrape Nexus, use an API key, or bypass challenges; Emma downloads files.
- Registry: Skyrim SE Steam 489830 / SkyrimSE.exe; Minecraft Java Store package
  and launcher detection. Determine Skyrim version from executable version and
  SHA-256; Steam build id is a hint only.
- Refuse deployment for online/anti-cheat policy entries: Rainbow Six Siege
  359550, Deadlock 1422450, HELLDIVERS 2 553850. Never interact with anti-cheat,
  DRM or copy protection.
- Resolve SKSE by exact game version; fail clearly for unsupported versions.
  SKSE and Address Library use one generic permanent manual acquisition path with
  official instructions and pins. Use a maintained crate for guarded .7z reading.
- minecraft-java is an account requirement delegated to bundled Prism, not an
  installation requirement. Its Store placeholder is informational only.
- Deployment networking only for approved artifact acquisition. Relay traffic
  and Nostr keys belong to `nosblox-social` only, never to manifests or deploy.
  LNURL HTTPS requests for zap tips belong to `nosblox-social` only
  (verification-and-tips.md 3.3), never to core, the CLI, manifests, deploy or the
  desktop window.
- The cargo feature `zap-lab` is off by default and stays off in every build that is
  released, given to anyone or used day to day. A lab build accepts regtest invoices
  only and reaches one fixed name on its own PC only (verification-and-tips.md 3.15).
  Never add a run-time switch (environment variable, setting, debug profile) that
  relaxes the zap client of a normal build. The lab's keys, certificates and data live
  outside the repository.
- Require repository/commit/licence/notices provenance and runtimeDownloads.
  True requires description/sources; SkyCraft's runtime code downloads escape
  install-time checks. tipRecipients are attribution data and the recipients of
  a package tip (verification-and-tips.md 3.1); a real key is added only from the
  creator's official source with Emma's approval.
- Reject payment/paywall/unlock/licence-key fields and self-declared trust/safety
  claims recursively. Approvals are consent, never malware-free verdicts.
- Local native-hash approval is explicit before install/launch; new hashes require
  new approval. Check the local blocklist before install/replay and every launch.
  Revocations must leave the uninstall/restore path usable.
- nosblox never pays an invoice and holds no funds or wallet secret: no wallet,
  vault or NWC. No antivirus scan or online revocation. Exception (Emma,
  2026-11-14; scope in verification-and-tips.md): static capability reports, and
  zap tips that the player pays from their own wallet. Preserve ADR 0006
  boundaries.

## Commands and transaction requirements

- games: bounded Steam VDF discovery plus Minecraft Store/launcher discovery.
  Port Bridgeworks parser bounds, containment and its test cases.
- plan/install skycraft: resolve game/components, enumerate every write and
  overwrite and external state, require explicit confirmation, acquire to cache,
  verify hashes, save pre-images, atomically apply, verify and commit ledger.
- Port durable-store's temp -> fsync -> rename pattern; handle Windows sharing
  violations with bounded retry and preserved ownership. Commit visibility matters.
- Record the whole tree's relative paths, sizes and mtimes before first write,
  plus pre-image SHA-256 for every touched path. Do not repeatedly hash ~15 GB.
- Restore must have no added/removed files relative to the baseline listing, and
  touched paths must match pre-image hashes or be absent again. Clean up only
  transaction-owned additions. Provide verify --full as opt-in deep checking.
- launch skycraft: executable drift check before launch; verify the loader hash;
  launch the reviewed command under a Job Object; CLI exit must not kill the game;
  collect declared, source-verified logs into a per-session folder; report exit.
- SkyCraft starts Prism through Explorer when possible. Do not claim that this
  companion process is owned by the loader's Job Object without evidence.
- uninstall skycraft: reverse the ledger, restore exactly and verify. Preserve
  LOCALAPPDATA/SkyCraft unless explicit external-state removal opt-in is given;
  that directory may contain Minecraft worlds and account state.
- repair: resume or roll back interrupted deploy and restore. status: show each
  deployment state. Never leave an interrupted transaction silently half applied.
- Before install/repair/uninstall writes, freshly detect the canonical installation
  of the package's game. A ledger cannot choose discovery roots or redirect writes.
  Require absolute mutation targets; no fixture/probe writes against cwd.
- Stale-session recovery uses recorded reboot proof or complete full-image
  inventory plus explicit user confirmation and fresh inventory. Root processes
  and incomplete inventories block; never kill a process during recovery.
- Game environment is an explicit allowlist; no secrets/internal variables or
  inherited handles. Keeper/helper spawns also inherit no handles. Refuse elevated
  launch/deployment. Report unwritable installations and never elevate.
- Port BO2Rust manifest: actual server/readiness/client launch contract and game,
  content and saves roots, no private paths. Execution only per ports-m4.md.

## Approval gates

Stop and ask Emma before each:

1. Any artifact download: state actual filename, official source URL and size.
2. First write to real Skyrim: fixture tests and fault injection must pass first;
   tell Emma to back up the Skyrim folder externally before asking.
3. Real game launch: prepare the exact command; Emma playtests and reports per
   guide 05. Do not visually validate gameplay yourself.
4. Installing toolchains/system components or changing system settings.
5. Contacting a real Lightning provider, opening a real invoice in a wallet, or
   any real payment: Emma only. Agents and tests never do these.
   The regtest lab (verification-and-tips.md 3.15) is not a real provider and its
   coins have no value: agents may run it and pay its invoices with its own payer
   node. That is the coordinator's reading of Emma's 2026-11-16 request for the lab.
   Anything on a public network (mainnet, testnet, signet), a hosted provider or a
   real wallet stays hers.

Implementation and fixture tests may proceed while a gate is pending.
Approval for one gate does not approve another.

Approved so far: SkyCraft-0.1.2.zip, 25,111,237 bytes, from the GitHub release
URL recorded in docs/recon-m1.md; fetching the maintained .7z crate; manual
acquisition behavior for both components; the separately approved ZIP crate and
required archive dependencies. On 2026-10-06/07 Emma approved and herself ran the
real install, launches and uninstall/repair of SkyCraft on her Steam Skyrim, and
approved the private GitHub repository EmmanuelAlmonte/nosblox (remote `origin`;
the coordinator pushes reviewed `main` there). No SKSE/Address Library agent
download, agent-run real Skyrim write or game launch, account sign-in, toolchain
installation or setting change has been approved; each new one still needs Emma.
On 2026-10-25 Emma approved the coordinator launching BO2Rust through nosblox on her
PC and running all slice 2 testing itself: the Play checkpoint, the one-PC join and
the local native-hash approval of the repinned BO2Rust build those tests need. This
covers gate 3 for slice 2 testing on this PC only. It does not cover downloads,
firewall or other system changes, or the two-PC playtest, which needs her second PC.
On 2026-10-26 Emma approved the coordinator launching BO2Rust through nosblox on her
Mac, approving its native hashes there and opening a Terminal window on the Mac for
the app check, and asked that the Windows + Mac work (docs/design/macos.md) be finished
without further questions. Firewall, security and system settings stay Emma's.
On 2026-11-15 Emma approved downloading `lightning-invoice` 0.34.2 and `qrcode`
0.14.1 with their dependencies from crates.io (9 crates, 792,575 bytes; ADR 0012).
The same day she considered the NDK and chose the Rust libraries instead; no NDK
package was approved or downloaded. She also approved the `rustls` 0.23.46 security
update (1 crate, 386,227 bytes).
On 2026-11-16 Emma approved ("Yes, download") the two Docker images of the regtest
lab, pinned by digest in `lab/lightning/docker-compose.yml` (ADR 0013):
`bitcoin/bitcoin:32.1` (103,488,605 bytes) and `lightninglabs/lnd:v0.21.8-beta`
(62,510,199 bytes), from Docker Hub.
On 2026-11-28 Emma approved setting up the Mac for development ("Me to continue
development on macOS ... Can you set up everything on macOS?", then "npm ci" and
"Yes, install"): `npm ci` in `apps/desktop` (the 213 packages pinned in its
`package-lock.json`, from registry.npmjs.org, about 91 MB installed); Homebrew
`colima` 0.10.3, `docker` 29.10.1, `docker-compose` 5.8.1 and their dependency `lima`
2.3.0 (74.8 MB of bottles); colima's Linux VM image from github.com/abiosoft/colima-core
(about 332 MB); and the lab's two pinned images for arm64 on the Mac (the same index
digests; 99,811,179 and 58,818,036 bytes).
On 2026-11-28 Emma approved the Windows folder picker's crates ("Approve the dialog
plugin download for Windows", then "Yes, download" after the exact list; ADR 0017):
`tauri-plugin-dialog` 2.8.4, `tauri-plugin-fs` 2.7.1, `tauri-plugin` 2.7.1 and `rfd`
0.17.2 from crates.io (4 crates, 243,645 bytes), a Windows-only dependency of the
desktop crate. No other download is approved.

## Required verification and delivery

- Fixture install/uninstall round trip and restore verification.
- Test-only crash injection at every ledger step of deployment and restoration;
  repair converges to deployed or restored without partial application.
- Changed game executable hash blocks launch with a version-mismatch remedy.
- Escaping paths, unknown operations and UNRESOLVED values are rejected.
- Online/anti-cheat policy refuses deployment.
- Bridgeworks Steam VDF parser/discovery cases pass in Rust.
- cargo test; cargo clippy --all-targets -- -D warnings; cargo fmt --check.
- Approved live install; Emma confirms SKSE startup, SkyCraft load line and hidden
  Minecraft startup; uninstall passes pre-install baseline verification.
- Never call an untested item working. Record counts, results and skipped checks.
- Deliver README, AGENTS, MODLOG, execution-model/four-plane/manifest/ledger ADRs,
  recon report and final command/acceptance/pin/risk report. Include third-party
  notices if logic or code is ported or reused. Preserve licenses and credit.
- README states exact tested versions, works/missing, unofficial fan project and
  AI-use notes. Source compatibility is not a tested-version claim.
- Deliberately stage source-safe files, review the exact diff and check whitespace
  before any local commit. Agents never push; only the coordinator pushes
  reviewed `main` to the private `origin`.
