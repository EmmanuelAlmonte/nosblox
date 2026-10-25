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
  with friends. Passthrough mods (SkyCraft) and native Rust ports (BO2Rust) are this
  half.
- **New games:** create, publish, discover and play new games, including AI-made
  ones. These are native packages with their own runtime and assets (ADR 0010).

Milestones deliver this step by step (docs/design/architecture.md section 6). A
limit under "Current milestone scope" belongs to the current milestones, not to the
product. A later milestone changes it through its own spec and Emma's approval.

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

Since then: M2 (Nostr identity and friends) and M3 (presence, private invites and
relays) are implemented; M4 slice 1 builds, approves and plays BO2Rust; slice 2
("join a friend") passed its one-PC live journey on 2026-10-25 (JF7). The two-PC
playtest (JF8, S8.2) needs Emma's second PC. M5 aligns the docs with the product
vision; M6-M10 follow (backlog "Roadmap").

## Current milestone scope

These are limits of the current milestones (M1-M4 and slice 2), not of the product
vision above. Each stays in force until a milestone spec that Emma approves
replaces it.

- Milestone 1 only: original-game passthrough deployment, launch and exact
  restoration for SkyCraft on Windows. Native port execution follows
  docs/design/ports-m4.md (Emma approved 2026-10-17): only manifests with
  `execution: local-dev` may run, and only through that spec's supervisor.
  Every other port stays manifest validation only.
- docs/design/architecture.md is the canonical design (moved from Bridgeworks),
  especially sections 3, 4.2-4.4, 5 and 7. Report contradictory evidence; never
  silently change the specification.
- Read the sibling ai-game-modding-guides guides 02, 06, 08 and 09. Guide 05
  governs Emma's live playtest reports.
- Bridgeworks is read-only, including uncommitted work and tags. Do not archive,
  restore, clean, commit, tag or modify it.
- BO2Rust is read-only reference material. Inspect private/environment/paths.json
  and scripts/mp/run-raid-slice.ps1 for shape only. Never copy private paths into
  this repository. BO2Rust is pinned at d60deaa7 (ports-m4.md `<PIN>`, JF0
  repin 2026-10-25; earlier 26e88487, Emma, 2026-10-17); nosblox builds and
  runs it only as ports-m4.md specifies, never from the BO2Rust checkout's own
  scripts, and never writes to that checkout.
- The game, port or native game owns its simulation and networking. The launcher
  process never steps a game, relays gameplay traffic, or owns game authority.
  A native game or a hub world runs as its own supervised process, like a port.
- Keep identity/social, signaling, optional connectivity and game data separate.
  Multiplayer support is limited to docs/design/multiplayer-m3.md (Emma,
  2026-10-09): private presence, invites and session signaling over Nostr, and
  connectivity that reaches the game's own networking. Never forward game bytes.
  In the current milestones, do not implement a catalog or publishing service, port
  execution beyond ports-m4.md, native packages, additional stores/titles beyond
  Black Ops 2 as a read-only content source, or a virtual file system. Friend
  sharing (M7), native packages (M8) and the catalog (M10) arrive through their own
  specs.
- Nostr identity and friends (milestone 2, phase 1) is implemented in
  `crates/nosblox-social` and the desktop app (Emma approved, 2026-10-08).
  docs/design/social-m2.md is its specification. Presence, invites and private
  relays now follow multiplayer-m3.md. The NIP-46 remote signer (phase 2) follows
  docs/design/social-m2-signer.md; DMs, zaps, NIP-05 verification and avatars
  remain outside the current milestones.

## Risk and execution bounds

- Work Mode: high_risk for deploy/restore, because it writes real installations;
  standard for the other milestone work.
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
- Require repository/commit/licence/notices provenance and runtimeDownloads.
  True requires description/sources; SkyCraft's runtime code downloads escape
  install-time checks. tipRecipients are format-only attribution data.
- Reject payment/paywall/unlock/licence-key fields and self-declared trust/safety
  claims recursively. Approvals are consent, never malware-free verdicts.
- Local native-hash approval is explicit before install/launch; new hashes require
  new approval. Check the local blocklist before install/replay and every launch.
  Revocations must leave the uninstall/restore path usable.
- No payment, wallet, vault, NWC, LNURL, antivirus/capability scan or online
  revocation implementation in M1. Preserve ADR 0006 boundaries for future work.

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
