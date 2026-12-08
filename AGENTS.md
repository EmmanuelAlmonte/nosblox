# nosblox project rules

Follow the parent's AGENTS.md when present. Emma's current instructions govern.
This project is the Nostr launcher started on 2026-10-05. Ignore history from
`nosblox-legacy` or `QBitNostrW`, which refer to a different project.

## Current work

- Consolidation only (Emma, 2026-12-04). Phase 1 audits and cleans the repo and
  host. Phase 2 finishes SL3 and session ownership, replaces desktop CLI polling
  with core library calls, and splits touched monoliths. Phase 3 expands fixture
  coverage and finishes with one three-machine live pass. Stop at each phase
  boundary with Status, Changed, Verified and Needs Emma. Flag blockers promptly.
- No HX12 titles, new game modes, Nostr or curator features, or Lightning work.
  BO2Rust changes are limited to SL3/SD15 on `nosblox/invites` in the existing
  `BO2Rust-lx7` checkout, following its AGENTS.md and WORKFLOW.md. The primary
  BO2Rust checkout and Bridgeworks (`bridgeworks-final`) are read-only. Read
  BO2Rust private paths and test scripts for contract shape only. Run ports through
  the nosblox supervisor following the port spec.
- Read [M1 recon](docs/recon-m1.md) and [implementation status](docs/implementation-m1.md)
  before continuing. Read sibling ai-game-modding-guides 02, 06, 08 and 09 when
  available. Guide 05 governs Emma's live playtest reports. Report missing guides
  or parent goals/tooling and skip them.
- Read the [multiplayer review](docs/review-multiplayer-2026-11-30.md) and
  [session lifecycle](docs/design/session-lifecycle.md) before multiplayer, start
  script, signing or process changes. The lifecycle spec owns A1–A13, L1–L15 and
  app identity, including the signed `dev.nosblox.desktop` bundle and one Mac
  start script. The app stays open while a game runs. SL5's proposed workflow
  requires separate approval.
- Keep [the backlog](docs/backlog.md) current in each relevant commit. Separate
  fixture-only, live-verified and skipped checks. Never close a UI or multiplayer
  acceptance row on fixture evidence alone.

## Canonical specifications

- [Architecture](docs/design/architecture.md) §§3, 4.2–4.4, 5, 6 and 7 owns
  the execution model, trust boundaries and roadmap. Report contradictions
  before changing the spec. The approved vision covers games players own and,
  later, new games. [ADR 0010](docs/adr/0010-three-package-kinds.md) sketches
  future native packages.
- [Ports](docs/design/ports-m4.md) owns native game execution and SD15.
  Only `local-dev` and listed `pinned-release` entries run, through the
  supervisor. Other port manifests are validation only. Windows is the main
  target. [macOS](docs/design/macos.md) covers BO2Rust and social on Apple
  Silicon. SkyCraft stays Windows-only.
- [Identity and friends](docs/design/social-m2.md), [remote signing](docs/design/social-m2-signer.md)
  and [multiplayer](docs/design/multiplayer-m3.md) govern existing Nostr features.
  DMs, NIP-05 verification and avatars are outside current scope. Separate
  identity, signaling, optional connectivity and game data. The game owns its
  simulation and networking. The launcher never forwards game bytes or runs
  the simulation or game authority.
- [Hub redesign](docs/design/hub-redesign.md) owns the bundled
  `registry/catalog/`, local-only bring-your-own-file hashing and consent for
  each new native hash. No catalog server, publishing or upload service,
  third-party catalog API, new store detection or virtual filesystem.
- [Verification and tips](docs/design/verification-and-tips.md) and ADRs
  0006, 0012, 0013 and 0016 govern trust, Rust zap tips and the regtest lab.
  Approvals record consent only. nosblox holds no wallet, funds or wallet
  secrets. Keep Nostr keys, relay traffic and LNURL HTTPS in `nosblox-social`.
  Keep `zap-lab` off by default and in all distributed and day-to-day builds.
  A lab build reaches only its fixed local host and accepts only regtest
  invoices. Keep lab keys, certificates and data outside Git. No runtime
  override for these rules.

## Git, builds and evidence

- Use this checkout and `main`. Keep one checkout and one build directory per
  project and host. Ask Emma before creating a clone, worktree or backup copy.
  Inspect branches and worktrees before cleanup. Ask before dropping unmerged
  WIP. Use `git worktree remove` for clean registered worktrees. Preserve
  uncommitted work before Git operations and coordinate with active owners.
- Review and stage source-safe files by path. Run `git diff --cached --check`.
  Commit approved changes locally and record the approval. Keep `Cargo.lock`
  tracked, dependencies minimal and any new dependency justified in an ADR.
- Only the coordinator may push reviewed `main` to Emma's private
  `origin` (`EmmanuelAlmonte/nosblox`), with explicit approval. Local
  `1ec9e70` contains public IP addresses in Git history. Keep that history
  local pending Emma's separate cleanup decision.
- Keep the default-deny ignore list narrow. Never commit retail or extracted
  game files, game assets, generated trees, accounts, logs, pre-images,
  private machine paths or configuration. Fixtures use synthetic bytes and
  absolute temporary paths with a data directory override. Clean test and probe
  scratch at task end and report any leftovers.
- Run `scripts/check.sh` after each consolidation phase on Mac and unelevated
  Windows PC 1. Record results and skips. Preserve platform gates, licensed
  source credit and third-party notices. Keep README tested versions and
  limits accurate. For high-risk deployment/restore or zap work, use
  independent evaluation as applicable and declare a finite review budget.
- Consolidation live acceptance is one pass of A1–A13 and SD15 with the
  24 GB Mac, 8 GB Mac and PC 1, after automated gates pass. Record evidence in
  the lifecycle spec and backlog.

## Windows firewall and Mac signing

- Follow [Ports P4.3](docs/design/ports-m4.md#p43-runtime-build-and-approval).
  A LAN-reachable lobby runs only from
  `%LOCALAPPDATA%\nosblox\ports\<package>\active\…`. Keep
  `FIREWALL_PATH` enforcement. Probes, tests and second profiles bind
  `127.0.0.1` only. Never change firewall rules or start a LAN session from
  a build, runtime revision, worktree or temp folder.
- Before and after each Windows build, repin, deploy or test, run
  `apps/desktop/scripts/firewall-path-check.ps1 -Since <start time>`.
  Report both results and fix failures. Start live desktop tests through
  Explorer or Emma's desktop `.cmd` in the normal account to avoid
  sandboxed LocalAppData redirection.
- Follow the [lifecycle platform table](docs/design/session-lifecycle.md#3-platform-identity-table).
  Use the existing signed Mac app path and identity. Machine wrappers set
  local values and call `apps/desktop/scripts/start-macos.sh`.

## Admission, deployment and restoration

- Follow architecture §§4.2–4.4 and 7, the tracked schemas and port spec.
  Manifests contain data, never commands or paths escaping declared roots.
  The SkyCraft plan uses `extract-to`, `copy` and `require-file`. Reject
  traversal, unknown operations, UNRESOLVED values, paywalls and
  self-declared trust. Require source repository, commit, licence and notices,
  plus runtime download disclosures when applicable. A real tip recipient
  requires Emma's approval and the creator's official source.
- Check local native-hash consent and blocklist at the required install,
  replay and launch boundaries. For a confirmed BO2Rust build from the pinned
  checkout, record consent for the freshly built outputs during that build.
  Keep restoration available after revocation. Deployment only contacts
  approved acquisition sources.
  Refuse policy-blocked online/anti-cheat titles and leave DRM,
  anti-cheat and copy protection alone.
- SkyCraft uses bounded Steam VDF and Minecraft launcher/Store detection.
  Resolve Skyrim and SKSE against actual executable version and SHA-256.
  The Steam build ID is a hint. The Minecraft Store placeholder is
  informational and Prism handles the account. Get SKSE and Address Library
  through the pinned manual path. Emma downloads from Nexus. No scraping,
  API keys or challenge bypass. Record exact bytes, hash, filename, date,
  legitimate source and acquirer after archive/runtime checks.
- Use the platform data directory (Windows `%LOCALAPPDATA%\nosblox`) and
  keep an override. Before real mutation, freshly detect the canonical
  installation. Require absolute targets. A ledger cannot choose the roots.
  Plan every write, require confirmation, hash touched pre-images and capture
  the baseline listing. Write atomically using temp, fsync and rename with
  bounded Windows sharing retries. Repair converges to deployed or restored
  at each test-injected crash point. Uninstall preserves unrelated game
  additions and `%LOCALAPPDATA%\SkyCraft` unless explicitly opted in.
  Verify baseline metadata and pre-image hashes, with deep checking opt-in.
- Check executable and loader drift before launch. Preserve SkyCraft's Job
  Object, CLI exit behavior and declared session logs. Treat Prism started
  by Explorer as outside the Job Object. Use allowlisted game environment
  and no inherited handles or secrets in game or helper spawns. Refuse
  elevated launches/writes. Stale recovery requires reboot proof or fresh
  complete image inventory and explicit confirmation. Root processes and
  incomplete inventories block recovery. Recovery never kills a process.
- SkyCraft acceptance includes a fixture install/restore round trip,
  crash injection, drift, unsafe manifest and blocked-game cases, and the
  bounded VDF suite. Real acceptance requires Emma's SKSE, SkyCraft and
  hidden Minecraft startup confirmation and verified exact uninstall
  (see [M1 report](docs/report-m1.md)).

## Approval gates

Ask Emma before each of these actions. Fixture work may continue while a gate
is pending. An approval covers its stated scope.

1. Artifact downloads. Provide the exact filename, official URL and byte size.
2. First write to a real Skyrim installation. Fixture checks and fault injection
   must pass, and Emma must be told to back up Skyrim externally.
3. Real game launch. Prepare the exact command and follow guide 05 with Emma
   for gameplay verification. The previously approved BO2Rust launch and
   native-hash consent exceptions apply only within their recorded scope.
4. Toolchain/system installs, system settings changes, or account sign-ins.
5. Any real Lightning provider contact, wallet invoice or payment is Emma's.
   Public mainnet, testnet, signet and hosted providers stay outside agent tests.
   The approved private regtest lab can make regtest payments from its own node.

See the [dated approvals](docs/archive/approvals-through-2026-12-04.md) for
prior exact artifact approvals, manual SKSE and Address Library acquisition,
and scoped BO2Rust live and native-hash approvals. Bridgeworks stays frozen.
