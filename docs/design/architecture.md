# nosblox — architecture and migration proposal

Status: **proposal for review**, 2026-10-05. No code was changed to produce it.

Evidence used: the AI game-modding guides (00, 02–10, 12), the Bridgeworks source and
docs on `implementation/windows-admission-fixes` (including uncommitted work), a fresh
`npm test` run, a read-only Steam scan on this PC, the sibling port projects in
EmmaWorkShop (BO2Rust, ror2l, DIDERust, skate3clone), melty.gg, rustports.com,
github.com/phoenixfire808/rustports and the SkyCraft README.

---

## 0. Summary

1. **Bridgeworks is a hardened prototype of a different product.** Its central
   abstraction is a launcher-hosted simulation. The Node `Coordinator` steps a
   runtime subprocess at 30 Hz, owns the two-player roster, carries a "builder tool"
   between worlds, and relays guest inputs over WebRTC. In nosblox **the game is
   always the runtime**: the original executable for passthrough, the native port
   for Rust ports, and the new game's own runtime for native packages. The launcher
   prepares, verifies, launches, supervises, restores and connects people. The
   **launcher process** never steps a game and never carries game traffic; a native
   game or a hub world runs as its own process, like a port (M5, 2026-10-25).
   Reversing that relationship is the main architectural change.
2. **What survives is the engineering posture and a few leaf modules.** That means
   bounded parsers, fail-closed checks, hash-pinned executables, manifests treated as
   data rather than commands, atomic journaling, consent before addresses are shared,
   and the gift-wrapped invite protocol. Roughly 1,200 lines of logic are reusable.
   The other ~9,000 lines of non-vendor source serve the simulation-host model.
3. **What nosblox lacks entirely is the launcher itself:**
   - a package model with two first-class kinds
   - a transactional install/restore engine
   - game *version* fingerprinting
   - loader/dependency components
   - a process supervisor
   - a launch contract for ports
   - a desktop shell that can hold an identity without a browser extension
   - session descriptors for joining
   - signed publishing and curation
4. **Build first:** `nosblox-core` plus a CLI that installs, launches and
   byte-identically restores **SkyCraft** on the Skyrim SE already installed here.
   The manifest schema covers ports from day one, so the passthrough path cannot
   bend the model.

---

## 1. What the guides define

**Passthrough mod.** Defined in guides 02 and 09. Two games run at once.
- The host draws the world. The other game, or a Rust rebuild of its engine, supplies
  gameplay.
- They exchange state over a local channel such as shared memory.
- The host needs a loader or script extender (SKSE, F4SE, BepInEx, UE4SS, Fabric…).
- Every player needs every game.
- Loaders are pinned to exact game versions. Version mismatch is the number-one
  failure, and downgraders are legitimate.
- Passthrough is Windows-bound.
- Multiplayer is limited and provided by the games themselves. SkyCraft uses
  Minecraft LAN with an e4mc join link.

**Rust rewrite / port.** Defined in guides 03 and 12.
- A standalone engine reads the player's **own** installed content at runtime, or
  from extracted data in an ignored local folder.
- The repository holds code only.
- An extractor or setup step is common. skate3clone has a "setup from owned ISO" step;
  gang-beasts-rust uses Python extractors.
- The port can be cross-platform.
- Ports have explicit "what works / what's missing" status.
- Guide 12 adds that ports can have **several content modes**, each with different
  external-data requirements, plus layered provenance and licensing.

**Hybrids exist.** GTA San AnSkateas is a passthrough plugin that loads a Rust rebuild
of Skate 3's engine. The model must let a passthrough package depend on a
native-runtime component. A port must also be able to declare several content
sources.

**Rules that become product invariants.** From guides 06 and 10:
- No game files in any package.
- Single-player/offline only. Never mod a game in an anti-cheat online mode.
- Never bypass DRM or copy protection. Version downgraders are allowed.
- Credit sources and keep licenses.
- State exact versions and honest status.
- Players supply their own copies.

**Reference products.**
- **Melty:** detect owned games; "installs what it needs and starts the game";
  "Uninstalling puts every file back as it was"; invite links (`melty.gg/j/<code>`);
  creators build with Claude Code/Codex and publish; uploads scanned.
- **RustPorts:** a directory, not a host. It stores text metadata, a GitHub link and an
  optional creator-run server address. It has moderated submissions and no launcher.
- nosblox sits between the two. It has Melty's install/launch/restore/join experience,
  and RustPorts' "metadata and links, not hosted game content" stance.

---

## 2. Bridgeworks today — factual assessment

`npm test` on 2026-10-05: **257 tests, 251 passed, 0 failed, 6 skipped.**

| Area | Status | Evidence / notes |
|---|---|---|
| Steam discovery (`src/install/discovery.mjs`) | **Works on real data** | Today's read-only scan found 35 installs with 0 diagnostics, including Skyrim SE (489830), BO2, Garry's Mod, DIDE, RoR2 and HL2. Minecraft Java is present as a Microsoft Store package. Records Steam `buildid`, not the executable version. Steam-only. |
| Durable store (`src/core/durable-store.mjs`) | **Works** | Atomic temp+fsync+rename journal and checkpoint. Windows directory-fsync limit documented. |
| Hash-pinned local executable launch | **Works** | Rust Workshop and Source frontend launch only an env-configured absolute path whose SHA-256 matches. No peer-supplied args. |
| Compatibility contract (`public/compatibility.mjs`) | **Works, fixture-scoped** | Exact version and hash, fail-closed, bounded. Artifact kinds already include game/mod/plugin/runtime. The *profile* that feeds it is hard-coded (see below). |
| Mod artifact hashing + Ed25519 receipts | **Works offline** | No real assessor and no loader enforcement. |
| Socket.dev client | **Prototype** | Injected responses only, no live account. |
| Coordinator, transitions, recovery | **Works, fixture-only** | Well tested, but it implements the wrong model for nosblox (§3). |
| Block Yard / Rail Park | **Demo** | One shared JS engine, original geometry. |
| Rust Workshop (rust-sandbox) | **Prototype** | Real Bevy/Rapier, but the upstream port was *patched* (`integrations/rust-sandbox/bridgeworks.rs`, 1,058 lines, plus a 831-line viewer) so Node can step it. Upstream license unresolved. 3.1 GB of build output in `artifacts/` (gitignored). |
| Source frontend broker (uncommitted) | **Prototype, closest to nosblox** | Launches the *original* port with owned `GMOD_DIR` assets, which is the right port model. Host-only telemetry through a patched IPC overlay, no multiplayer. 412 lines of hard-won Windows process-ownership handling. |
| Nostr social | **Prototype, never live** | Strong protocol: NIP-59 gift wraps, NIP-44, consent before SDP, expiry, replay, allowlist, relay frame budgets. Synthetic tests only. Docs confirm no real signer or relay was ever exercised. Browser NIP-07 only. Audience, build and world IDs hard-coded (`'bridgeworks/fixture-v1'`, `['block-yard','rail-park']`). |
| WebRTC PeerLink | **Prototype** | Manual or Nostr SDP, no STUN/TURN by default. Carries fixture inputs and snapshots. |
| Loopback server + browser UI | **Prototype shell** | Token, browser-control lease and Tailscale origin exist only because a browser tab is the UI. |
| Community catalog (`data/community-projects.json`) | **Research data** | 65 entries with good evidence fields (`buildVerified`, `adapterVerified`, licence, pinned commit, blockers). All `research-only`. |

**Hard-coded or demo behaviour that must not survive:**
- `WORLD_NAMES` and fixed player IDs `host`/`guest`, with a two-player maximum.
- Builder-tool durability carried across worlds.
- Minecraft and Skyrim "blocked adapters" are literal strings in `Coordinator.snapshot()`.
- The compatibility profile hashes **Bridgeworks' own source files**, not game content.
- The social protocol hard-codes fixture world IDs and build strings.

**Research or documentation only:** the Minecraft/Skyrim profiles, "next integration
gates", development references and the whole catalog.

---

## 3. The decision everything else follows from

```
Bridgeworks:   UI ─► Node Coordinator ──step(inputs)──► runtime worker      (launcher = game authority)
                     ▲  WebRTC: guest inputs / snapshots through host browser

nosblox:       UI ─► nosblox-core ──install / verify / launch / supervise──► GAME or PORT process
                     │                                                        │ owns simulation + netcode
                     └─ Nostr: identity · friends · invites · session descriptors
                                                   └─► join address/ticket ──► game's own networking
```

The rule is about the **launcher process** (M5, 2026-10-25): nosblox's own process
never steps a game and never carries its traffic. A port, a native game or a hub
world is a separate game process (or a sandboxed runtime, research R2) that nosblox
supervises. The rule was written against Bridgeworks' launcher-hosted simulation;
it does not forbid nosblox-distributed games.

Four planes stay separate:

| Plane | Carries | Technology |
|---|---|---|
| Identity / social | who you are, friends, presence, creator identity, package releases | Nostr relays |
| Signaling | private invites, session descriptors (address, ticket, compat lock), consent | NIP-59 gift wraps (existing protocol, generalized) |
| Connectivity (optional, later) | reachability when direct/LAN fails | direct, LAN, Tailscale, the game's own service (e4mc), then a nosblox tunnel helper (e.g. iroh QUIC with relay fallback) |
| Game data | ticks, inputs, world state | **the game's or port's own protocol, never Nostr, never the launcher** |

Consequences:
- The Coordinator, transitions, the input relay and the stepped adapter ABI are removed.
- Ports are **not** modified to suit the launcher. The launcher adapts to how real
  ports already work. Every port in this workspace (ror2l, DIDERust, BO2Rust) takes a
  game directory, and BO2Rust runs its own authoritative server plus client processes.
- Ports *may* opt into a small status/presence contract. It is control-plane only.

---

## 4. Proposed architecture

### 4.1 Shell and runtime

A launcher needs:
- OS keychain access
- `nosblox://` deep links for joins
- process-tree supervision (Windows Job Objects)
- writes into game directories
- downloads and caching
- tray, auto-update and an installer

A loopback Node server with a browser tab provides none of these.

**Recommendation:** a Rust `nosblox-core` library exposed first as a **CLI**, later
wrapped in a **Tauri 2** desktop shell with a web UI. The current visual design can
carry over.

Rationale:
- The reusable Node logic is small.
- The new work is systems work: file transactions, Job Objects, hashing, tunnels.
- rust-nostr supports NIP-44/59/46.
- The Rust-port community and your own ports are in Rust.

Alternative: Electron, keeping Node and nostr-tools verbatim. Viable, but larger and a
poorer fit for the supervisor and tunnel. **This is the main decision to confirm**
(§8).

### 4.2 Subsystems

| Subsystem | Responsibility | Built from |
|---|---|---|
| `catalog` | Game registry and package manifests: load, validate and resolve. Closed operation vocabulary; manifests are data, never shell. | new; reviewed-registry posture from `adapter-registry.mjs` |
| `detect` | Store scanners (Steam, Microsoft Store/Minecraft, GOG, Epic, manual path, disc-extract) and **version fingerprinting** from executable version resources and hashes | port `discovery.mjs`; new fingerprinting |
| `components` | Shared loaders/runtimes (SKSE, Address Library, BepInEx, Fabric/Java, VC++ redist). Per-game-version artifact maps. Acquisition: direct URL+hash, **manual user download+hash**, or delegated to the mod. | new |
| `cache` | Content-addressed artifact store (sha256), verified downloads | new; hashing pattern from `compatibility-profile.mjs` |
| `deploy` | **Transactional install/restore** into game directories: plan → acquire → back up pre-images → apply → verify → ledger. Uninstall restores byte-identical files; crash recovery comes from the journal. | new; journal pattern from `durable-store.mjs` |
| `ports` | Port instances: owned-content verification, asset preparation (port-shipped extractor writing to nosblox-managed data, never a repo), runtime binary (prebuilt or source+rev build), save directories | new; launch verification from the `adapters/*` hash pins |
| `supervisor` | Launch through loader or port, Job Object process tree, log collection (declared log paths), exit/crash status, drift checks before launch (game updated → block with remediation) | generalize `source-backend.mjs` lessons; drop the IPC overlay |
| `port-sdk` (optional crate) | Lets a port read launch context (`game_dir`, `assets_dir`, `save_dir`, session) and emit status/presence over stdout JSON lines or a named pipe. Never steps simulation. | new; JSON-lines lessons from `runtime-client.mjs` |
| `identity` | npub identity; NIP-46 remote signer and/or OS-keychain local key; never in a game process | new; rules from `docs/nostr.md` |
| `social` | Friends (local allowlist plus NIP-02 import), private presence, invites, consent, revocation | generalize `src/social/*` |
| `sessions` | Session descriptors, compat-lock checks, the join flow (missing package → offer install → join) | generalize `compatibility.mjs` |
| `connect` | Transport adapters: direct address, LAN, e4mc-style links, later a tunnel helper | new |
| `trust` | Creator signatures, curator attestations (generalized receipts), revocation, anti-cheat/online-only game flags, provenance and license lint | port `mod-verification.mjs` |
| `ui` | Library, store/catalog, game page, friends/party, sessions | rebuild in Tauri; reuse visual language |

### 4.3 Data model

```text
Game                       canonical identity, registry data
  id                       "skyrim-se"
  storeIds                 {steam: 489830, msstore?, gog?}
  versions[]               {version: "1.6.1170", exe: "SkyrimSE.exe", fileVersion, sha256[]}
  engine, platforms
  policy                   {onlineAntiCheat: bool, offlineModdingAllowed: bool, notes}

Installation               a detected local copy; machine-local only
  gameId, source (steam|msstore|gog|epic|manual|disc-extract), path
  version                  from exe fingerprint; the store build id is only a hint
  ownershipEvidence        store-manifest | user-attested   (never "proof")
  baseline                 tree hash recorded before nosblox first touches it
  state                    clean | nosblox-managed | modified-unknown

Package                    signed by creator npub; one schema, three kinds (ADR 0010)
  id, version, kind: "passthrough" | "port" | "native"
  creator (npub), repo, license, notices, provenance[], status {works[], missing[]}
  requires.games[]         {gameId, versions[], role: host|companion|content-source}
  requires.components[]    {componentId, versionRange}      (e.g. skse64 for the resolved game version)
  artifacts[]              {id, url|blossom|manual, sha256, size, platform}
  multiplayer?             MultiplayerSpec
  passthrough?             PassthroughSpec
  port?                    PortSpec
  native?                  NativeSpec               (sketch; specified in M8)

PassthroughSpec
  operations[]             closed set: extract-to(gameRel|profileRel), copy, ini-set, require-file
  launch                   {via: component|exe, exe: "skse64_loader.exe", args[], workingDir}
  externalState[]          paths the mod writes outside the game dir (e.g. %LOCALAPPDATA%\SkyCraft) with removal policy
  logs[]                   declared log locations

PortSpec
  contentModes[]           {id, requires: [{gameId, versions, verifyFiles[]}] | "none"}
  assetPrep?               {tool: artifactId, args template, outputs → nosblox data dir}
  runtime                  {prebuilt: artifact per platform} | {source: git+rev, build recipe}
  launch                   args/env template: {game_dir} {assets_dir} {save_dir} {session_file}
  saves                    {dir template, portable?: bool}
  contract                 none | port-sdk-v1          (ports that know nothing about nosblox still work)

NativeSpec                 a new game: its own runtime and assets, no owned game
  runtime                  {prebuilt: artifact per platform} | {source: git+rev, build recipe} | {wasm: artifact}   (research R1)
  assets[]                 its own artifacts, sha256-pinned
  launch, saves, contract  as PortSpec; no content source
  sandbox                  decided by research R2 before untrusted native code runs by default

Component                  loader/runtime, a package-like record
  id, perGameVersion map → artifact, acquisition: direct | manual | delegated

Deployment                 an applied package on an Installation
  ledger[]                 {path, op, preImageSha256 | absent, postSha256}
  status                   planned | applying | deployed | restoring | restored | failed

MultiplayerSpec
  model                    game-native-lan | game-native-link | port-server | port-p2p | none
  hostLaunch?              args to start a listen/dedicated server
  joinLaunch?              args template taking {address} {token}
  verifiesNostr            bool   (can the game/port check a nosblox session token?)

SessionDescriptor          travels only inside NIP-59 wraps (or public, by choice)
  sessionId, host npub, packageId, compatLock (package version + resolved component + game version hashes)
  transport                {type, address | link | ticket}, token?, capacity, expiresAt, visibility
```

`compatLock` is Bridgeworks' compatibility contract pointed at the right thing. It
hashes the resolved package, component and game-version set, not launcher source
files. Today it hashes Bridgeworks' own JS files.

### 4.4 Passthrough lifecycle

```
detect games → fingerprint exe versions → resolve package against versions
→ resolve components for that game version (e.g. the SKSE build for 1.6.x)
→ policy gate (anti-cheat online game? unsupported version? → refuse with reason)
→ plan (show every file it will write + external state) → user confirms
→ acquire (cache, sha256; manual items: user picks downloaded file, verified by hash)
→ snapshot pre-images → apply → verify → ledger=deployed
→ launch via loader under a Job Object → collect logs → exit status
→ before each launch: drift check (game updated? files changed?) → block or repair
→ uninstall: reverse ledger → verify against baseline → offer to remove externalState
```

### 4.5 Port lifecycle

```
detect content-source games (or a user-supplied extracted dump) → verify required files
→ acquire runtime (prebuilt artifact, or build from pinned source after explicit approval)
→ asset prep (port's own extractor → nosblox data dir; never into a repo or package)
→ launch with {game_dir, assets_dir, save_dir, session_file}
→ supervise; optional port-sdk status channel (phase, map, presence)
→ update = new runtime artifact; saves stay in a versioned save dir; rollback is possible
→ the original install is never written to
```

Ports never get a deploy ledger against the game directory, because they must not write
there. This is a structural difference from passthrough, not a flag.

### 4.6 Nostr's role

| Need | Mechanism |
|---|---|
| Account | npub; no nosblox account server. Sign-in through NIP-46 (bunker/mobile signer) or a launcher-generated key in the OS keychain, exportable. NIP-07 is unusable outside a browser. |
| Relays | NIP-65 relay lists so friends can find each other's inbox relays. Bridgeworks requires manually shared relays. |
| Friends | Local allowlist (existing) plus optional NIP-02 import; a mutual follow is not consent. |
| Presence | Private: gift-wrapped to friends (existing pattern). Public "playing X": opt-in NIP-38. |
| Invites / party | Existing NIP-59 invite, accept, confirm and revoke flow, carrying a `SessionDescriptor` instead of fixture world IDs. |
| Session discovery | Friends-only through wraps; optional public lobbies as expiring (NIP-40) addressable events. |
| Signaling | Join address, link or ticket in the wrap, only after mutual consent (existing rule). |
| Creator identity | Packages are signed events from the creator's npub. Prototype with NIP-78 app data, then a dedicated kind once stable. |
| Discovery / curation | NIP-51 lists from curators the user trusts (a default nosblox curator), NIP-56 reports, NIP-89 handler so `nosblox://` links resolve. |
| Artifacts | GitHub releases or Blossom (NIP-B7, sha256-addressed, which fits hash pinning). Metadata on Nostr, never game content. |

What Nostr can and cannot enforce:
- **Game-native multiplayer** (SkyCraft over Minecraft LAN or e4mc): Nostr controls
  *who learns the address*. It cannot control who connects.
- **nosblox-aware ports** (`verifiesNostr: true`): the host server checks a session
  token bound to the invited npubs. This is a stronger tier. The existing peer-proof
  code is the basis for it.

### 4.7 Multiplayer per model

| | SkyCraft (passthrough) | BO2Rust (port) |
|---|---|---|
| Who hosts | host's Minecraft integrated server (Open to LAN) | port's authoritative server process |
| What nosblox does | launch; read or receive the LAN/e4mc address; send it in an invite | start the server with a session config; send address+token; guest launches the client with `{address}{token}` |
| Data plane | Minecraft protocol | BO2Rust's own protocol |
| Access control | address secrecy only | token verified by the server |

### 4.8 Trust and safety

- Packages execute native code: loaders, DLL plugins, ports, extractors. Gate them with:
  - a creator signature
  - a hash pin
  - an optional curator attestation (generalized `mod-verification` receipts)
  - **explicit local approval on first run of each new hash** (the Bridgeworks
    reviewed-executable posture)
- The game registry `policy` refuses deployment into online anti-cheat titles. Several
  are installed here: Rainbow Six Siege, Deadlock, HELLDIVERS 2.
- Publishing lint applies guides 06 and 10:
  - no game files (check against the game's known-file hashes where available)
  - license and THIRD-PARTY notices
  - exact versions
  - works/missing lists
  - AI-use note

### 4.9 Catalog scale

- Adding a mod means a manifest only.
- Adding a game means a registry entry (store IDs, exe fingerprints, policy) plus any
  missing component.
- Code is needed only for new **store scanners** or new **operation types**. Both sets
  are small and closed.
- This replaces Bridgeworks' "one reviewed adapter in code per world" pattern, which
  does not scale.

### 4.10 Hub: curated catalog, entry kinds and pinned releases (2026-11-16)

Emma asked on 2026-11-16 for a plug-and-play hub and delegated its decisions;
docs/design/hub-redesign.md section 0 lists each choice (D0 to D12) and is the
specification. This section records what those choices change in this document.

- **Entry kinds.** Manifest schema v2 (ADR 0014) adds an entry kind to the one schema:
  `mod-package`, `source-port`, `engine`, `recompilation`, `decomp-port`,
  `crossplay-addon` and `tool`. The data models of section 4.3 stay as they are; an
  entry kind says what the entry is to the player and maps onto one of them (ADR 0014
  has the table). Schema v1 manifests keep loading unchanged. The `native` kind of
  ADR 0010 is still a sketch outside the schema.
- **Curated catalog, no service.** "nosblox picks" is a small list kept as data in this
  repository (`registry/catalog/`) and shipped with the app. Each entry pins exact
  files (name, bytes, SHA-256, official URL, date checked, who acquired or reviewed
  them) and moves through `candidate`, `evaluated`, `pinned`, `listed`,
  `update-pending` and `revoked`. A new upstream release never replaces a listed pin by
  itself. There is no catalog server, no upload, no publishing service and no
  third-party catalog API. This replaces "catalog" as a later phase for the curated
  list only; a public catalog stays M10.
- **Review records are not manifest fields.** A dated record says who looked at which
  hash. It lives beside the catalog entry, never inside a manifest, so a package still
  cannot make a claim about itself (section 5 and ADR 0006 are unchanged).
- **Pinned releases.** `execution: pinned-release` runs an upstream's own pinned
  release under the ports supervisor (docs/design/ports-m4.md, amendment HX11).
  BO2Rust stays `local-dev`: nobody hosts its binaries.
- **Bring your own file.** A player's own file is hashed on their PC against the list
  the project publishes. It is never uploaded, copied off the PC or shared.
- **Checks, not verdicts.** The app names each check it ran and never calls a package
  safe (hub-redesign.md 4.3 and 4.4). Approval stays per hash and stays consent.
- **Unchanged.** The anti-cheat refusal list, never forwarding game bytes, never
  distributing game files, the local blocklist, exact uninstall, the zap boundaries
  and every approval gate. Each new pin is still a gate-1 approval by Emma.

### 4.10 Zaps (NIP-57 tips for creators and other users)

Zaps are voluntary appreciation. nosblox's responsibility is deliberately narrow:
- sign a zap request with the user's identity;
- fetch an invoice from the recipient's provider and verify it;
- show the user exactly what they are paying;
- validate receipts it displays.

nosblox **never holds funds** and runs no payment server.

#### Payment methods: user-selectable and combinable

Every zap goes through the same trusted core on the PC:
1. resolve the recipient;
2. sign the zap request;
3. fetch the invoice and verify it.

Only the last step, **who signs** and **who pays the verified invoice**, varies. Users can
enable any combination of methods, choose one per payment, and set routing rules. No
method is mandatory, and none is removed in favour of another.

**Who pays**

| Method | How it works | Spend authority on the PC | Experience | Notes |
|---|---|---|---|---|
| **Phone or other device, by QR** | The tip panel shows the verified invoice as a QR code; any Lightning wallet on any device pays it | **None** | One scan. Works mid-game without leaving the game. | Needs no setup and is always available |
| **Send to my device** | nosblox sends the verified invoice (with the zap request) to the user's own device, encrypted (NIP-44 / NIP-59 to the user's npub or a paired device key). The user opens and pays it there. | **None** | Tap a notification instead of scanning | Which phone apps show and pay such an invoice must be verified. A future nosblox companion app is the dependable version. |
| **`lightning:` handoff / copy** | Opens a desktop wallet registered on the PC, or copies the invoice | None in nosblox (the desktop wallet has its own) | One click | Only the validated bolt11 string is passed |
| **NWC sub-wallet (child wallet)** | The wallet vault pays from a dedicated isolated sub-wallet (for example an Alby Hub sub-wallet, or another NWC wallet offering child wallets or budgets) | Capped at that sub-wallet's balance or budget | Fastest: a Hello gesture, or the optional small allowance | Connection rules and vault protections below |
| **NWC main-wallet connection** | As above, but with a budget-limited connection to a main wallet | Capped by the connection budget | Same | Allowed. Setup recommends a sub-wallet instead. |

**Who signs the zap request** (independent of who pays)

| Method | Key location |
|---|---|
| **NIP-46 remote signer** on the phone or another device (for example a bunker app) | **Off the PC.** The user approves the signature on that device. |
| Local key in the wallet vault | On the PC, protected by the vault (§4.10, wallet vault) |
| Throwaway key (anonymous zap) | Generated for that one zap |

**Combining them.** The most protective setup is **phone-only**: a NIP-46 signer on the
phone plus phone payment. The PC then holds neither the Nostr key nor spending power; it
only coordinates. Users who prefer speed can use an NWC sub-wallet. Many people will mix
the two.

**Routing rules** (user-set, optional), for example:
- tips up to a set amount go through the NWC sub-wallet;
- anything larger goes to my phone automatically;
- mid-game tips always use QR, or always use NWC.

The rules can only make a payment *stricter* (route it to a device, or require Hello).
They never skip the confirmation details.

**What each method protects, honestly**
- **External-device methods** keep spending power off the PC entirely, so a hostile mod
  cannot spend.
- They do not stop a compromised PC from **displaying an attacker's invoice for the same
  amount**. Phone wallets show the amount, but usually not who is being paid (a zap
  invoice's description is only a hash).
- Partial mitigation today: nosblox watches for a zap receipt matching *its* zap request,
  and warns if none appears after payment.
- Full mitigation needs the second device to verify the recipient itself. "Send to my
  device" carries the zap request, so a nosblox-aware phone app could check the
  description hash and show the recipient independently of the PC, the way a hardware
  wallet screen does. That is future work.
- **NWC methods** depend on the vault protections and the spending cap.

**What nosblox can confirm, by method**
- **NWC:** that the payment succeeded (`sha256(preimage)` equals the payment hash).
- **External methods:** only that the recipient's provider published a receipt.
- **Private tips:** nothing. The user checks their own wallet.

**Splits.**
- NWC pays each recipient's invoice under one confirmation that lists every recipient
  and amount.
- External methods present a split as sequential, independent invoices: QR codes one
  after another, or a single "send to my device" bundle.
- No method claims "split complete" unless each payment was confirmed.

**NWC connection rules**
- **Encryption in transit:** NIP-44 (`nip44_v2`) only. A wallet whose info event lacks
  an `encryption` tag, or offers only `nip04`, is refused, because NIP-04 is deprecated.
  The relay sees timing and sizes only.
- **Methods:** only `pay_invoice` is used. `get_info` is called at setup to check the
  network and the granted methods. If the connection grants more (`get_balance`,
  `list_transactions`, `make_invoice`, keysend and so on), nosblox warns and recommends a
  narrower connection. It never calls those methods.
- **Setup offers a dedicated isolated sub-wallet first**, with a small balance, or a
  connection with a low budget and an expiry. Alby Hub supports isolated sub-wallets,
  per-connection budgets and renewal periods. nosblox cannot verify isolation from the
  client side, and says so.
- **Local caps** (a per-zap and a per-day maximum, user-set) are enforced by the
  **vault**, not the UI. They apply on top of the wallet's own limits.
- Mainnet only, unless the user explicitly enables a test mode.
- **Disconnect** zeroes and deletes the secret locally. It also shows the connection's
  pubkey so the user can revoke it in their wallet, since only the wallet can revoke
  server-side.

#### Wallet vault: protecting the NWC secret

The NWC secret is spending authority up to the wallet's cap. nosblox holds the
connection secret, never funds.

**Threats addressed**
- exposure on disk, in backups, cloud sync, logs or crash dumps;
- other Windows users;
- relay observers;
- **mods, ports and package code running as the same Windows user.**

**The key fact the design is built around.** Encrypting with DPAPI or Windows Credential
Manager alone does **not** stop mods. Any process running as the same user can decrypt
that user's DPAPI blobs and read their generic credentials. Mods are native code
running as that user. Protection from mods therefore needs layers beyond OS encryption:

1. **Separate vault process.** `nosblox-vault` is a small executable that holds the only
   in-memory copy of the secret. The UI, the game supervisor and every game never load
   it. Games are never launched by the vault. The supervisor launches them with no
   inherited handles and a scrubbed environment.
2. **Hardened process.** The vault sets a process DACL that denies the user memory
   read/write, thread creation, handle duplication and debugging. An OWNER RIGHTS entry
   removes the owner's implicit permission-change rights. This is the technique KeePass
   uses. A non-elevated same-user process cannot then read the vault's memory.
3. **Encrypted at rest with user presence.** The stored secret is wrapped by a
   TPM-backed **Windows Hello** key, layered over DPAPI. Unwrapping requires a Hello
   gesture. If Hello is unavailable, use a user passphrase through Argon2id. There is
   **no DPAPI-only mode**.
4. **One Hello gesture per payment, everywhere.** The vault decrypts the secret only for
   the payment being approved, then zeroes the plaintext. There is no general unlock
   window, and the rule is **the same whether or not a game is running**. Game state is
   not a security boundary: mod code can persist after the game exits, and games
   started outside nosblox are invisible to it.
   - **One pending request at a time.** If a second `pay` request arrives while one is
     awaiting Hello, the vault cancels both and alerts the user. This prevents a
     same-user process from slipping its request in behind a legitimate prompt.
   - **Optional small allowance, off by default.** After one Hello gesture, the user may
     allow payments up to a small total (user-set, for example 1,000 sats) within a few
     minutes without another gesture. Each payment is still confirmed in the vault's
     own window. The exposure is bounded by that allowance. It behaves the same in or
     out of a game, and expires or is revoked from the vault UI.
5. **Narrow interface.** The vault exposes only:
   - `pay(invoice, expectedAmount, recipient, target)`;
   - `status`;
   - `connect` and `disconnect`.

   It **re-verifies** the invoice itself: amount, description hash, expiry and network.
   It shows its own Windows Hello consent prompt, which names the amount and recipient.
   There is **no operation that returns the secret**.

   A mod that connects to the vault's pipe can at most trigger a prompt the user did
   not start, and it cannot complete that prompt. Requests are rate-limited. The pipe
   is restricted to the user, and the connecting binary is checked to be the installed
   nosblox UI. That check is an extra hurdle, not the security boundary.
6. **Never elevated.** nosblox and games never run as administrator. The supervisor
   refuses to launch a game elevated.
7. **Tamper-resistant install.** NWC requires a per-machine install in Program Files, so
   same-user code cannot replace the vault binary or plant DLLs beside it. Per-user
   installs offer only the invoice path.
8. **Spending cap as the backstop.** If every other layer fails, the isolated sub-wallet
   or connection budget bounds the loss.

**Honest residual risk.** Malware running elevated, or a fully compromised Windows
account, can still attack. It could abuse an allowance the user enabled (bounded by
that allowance), manipulate the UI, or
capture a Hello PIN with a keylogger (face and fingerprint resist that). What nosblox
claims:

> Mods cannot obtain the NWC secret through nosblox. They cannot read it from disk
> without a Windows Hello gesture, or from the vault without elevation. The wallet
> budget bounds the worst case.

**The same vault holds a local Nostr key** if the user chooses one over a NIP-46 remote
signer. Zap requests are signed there too.

**Verify during implementation**
- Windows Hello API behaviour for key-gated unwrapping plus a custom consent message.
  This may need KeyCredentialManager and UserConsentVerifier together.
- That the process DACL hardening holds on Windows 11 against non-elevated same-user
  access.
- Per-machine installer support in the chosen Tauri/NSIS configuration.
- `zeroize` coverage of every secret buffer.

#### Tipping mid-game

Players can tip the creators of what they are playing (mod author, port author, upstream
projects) or people in their session, without leaving the game.

- **Opened only by the user.** Three ways: a nosblox global hotkey (configurable, so it
  does not clash with game bindings), the tray icon, or the nosblox window. No game,
  mod, port or `port-sdk` call can open it.
- **Shown in a separate nosblox window, not an injected overlay.** The tip panel is a
  top-most nosblox window. It is not code injected into the game's renderer the way
  Steam and Discord overlays work. Injected code would run inside the untrusted process,
  where mods could read or forge its input, and it would fight mod loaders' own hooks.
  - The panel sits over **borderless-windowed** games.
  - Exclusive fullscreen games switch away to show it, so nosblox recommends borderless
    for tipping.
  - Focus returns to the game afterwards.
  - nosblox does not pause the game.
- **Recipients come from nosblox's own records, not from the game.** The supervisor
  knows which package and version it launched. Recipients are read from that package's
  signed manifest or release event (`creator`, `zap` split tags) and, for friends, from
  the session descriptor. A mod cannot redirect tips or add recipients.
- **Payment** uses whichever method the user chose or routed to:
  - a QR code in the panel, scanned by the phone without leaving the game;
  - "send to my device";
  - the NWC vault, with a Windows Hello gesture or the optional small allowance for
    gesture-free repeat tips.
  - The vault's confirmation window **rejects synthetic input**. It checks each input's
    source (`GetCurrentInputMessageSource`, rejecting `IMO_INJECTED`), so a same-user
    process cannot click "confirm" with `SendInput`. Verify this during implementation.
  - A mod that triggers the hotkey can at most open the panel. It cannot choose
    recipients or complete a payment.
- LNURL requests start only when the panel opens, as with all zaps.

#### Hard requirements and how they are enforced

| Requirement | Design enforcement | Honest residual limit |
|---|---|---|
| **Secrets stay in the trusted layer.** No game, mod, port or package code receives the wallet connection, NWC secret or Nostr key. | No API, IPC, environment variable, launch argument or `port-sdk` method exposes them. Secrets live only in the hardened `nosblox-vault` process and are stored Hello/passphrase-wrapped, never DPAPI-only. Games inherit no handles or secret-bearing environment. See "Wallet vault" above. | Elevated malware or a fully compromised account can still attack. The **spending cap is the backstop**. A NIP-46 remote signer keeps the Nostr key off the PC entirely (§8, decision 2). |
| **No automatic or in-game payments.** | No payment API exists anywhere a game or package can reach. `port-sdk` has no payment method by design. Every payment starts in nosblox's own UI and ends with an explicit confirmation step. `nosblox://` deep links may open a creator or package page, never a pre-filled payment dialog. Session-end "GG zap" prompts are not modal and are off by default. | A user can still be socially engineered into confirming. The confirmation screen is the defence. |
| **Recipient and amount always shown before paying.** | The confirmation shows: recipient name, full npub, Lightning address, **provider domain**, amount in sats, comment, target (profile or package release), mode (public, anonymous or private), and for NWC the remaining local cap. NWC payments are then confirmed again in the vault's own Windows Hello prompt. | — |
| **Profile Lightning data is untrusted.** | See the request policy below. | — |
| **Tips only.** | The package schema has no price, paywall or unlock fields. Install, launch and updates never check payment state. No zap-gated features, early access or badges that gate anything. | — |
| **No ranking by zap totals.** | Totals are optional social information, labelled "publicly reported zaps". They are never an input to catalog ranking, search order, trust, curation or attestations. | — |
| **No inferred relationships.** | A receipt is described only as what it is: *this identity publicly zapped that identity or item*. Zap activity never creates, suggests or labels friendships. It never changes the friends list, presence, invite permissions or recommendations. There are no "people you zapped" suggestions. | — |

#### Privacy

- **Friend-list visibility is a user setting:**
  - **private** (local allowlist, gift-wrapped signaling) is the default;
  - **published** (NIP-02 follows or a NIP-51 list) is optional.
  Zaps are independent of this setting in both directions.
- **Per-zap mode, chosen in the confirmation dialog:**
  - **Public zap:** the standard NIP-57 flow.
  - **Anonymous zap:** the zap request is signed by a throwaway key. The provider and
    relays still see amount and target.
  - **Private tip:** a plain LNURL-pay invoice with no zap request and no public receipt.
- **Disclosure text is factual:** "This zap is public: anyone can see that `<your npub>`
  sent `<amount>` to `<recipient>`, for `<target>`, along with your comment." It makes
  no claim about friendship.
- **LNURL requests reveal the user's IP address to the recipient's provider.** They run
  only after the user opens the zap dialog: never on profile view, and no prefetching.
  Browsing therefore contacts no providers.
- **Zap history stays local.** No telemetry, and no fiat price feed by default, since
  that would add network calls.

#### Request policy for Lightning providers

- Accepted inputs:
  - `lud16` (`name@domain`, LUD-16 username charset);
  - `lud06` or `zap`-tag LNURLs (bech32-decoded).
  All other forms are rejected.
- The host must be a public DNS name: no IP literals, `localhost`, `.local`/`.internal`,
  or non-default ports.
- Use HTTPS only. Resolve DNS, reject private, loopback, link-local, CGNAT, multicast and
  reserved addresses, and **connect to the validated address**, which prevents DNS
  rebinding.
- Never follow redirects. Use a short timeout (around 5 s) and a small response cap
  (around 64 KiB).
- Validate the pay-request strictly:
  - `tag: payRequest`;
  - the `callback` passes the same network policy (do not require it to be on the same
    host as the endpoint, since some providers use a separate callback domain; verify
    this during implementation);
  - min/max sendable, bounded metadata, `allowsNostr`, and a valid hex `nostrPubkey`.
  Without `allowsNostr` and `nostrPubkey`, only a private tip is offered.
- nosblox alone builds the callback query: `amount`, `nostr` and `lnurl`. The amount
  must be within min/max, and the comment within `commentAllowed`.
- **Verify the invoice before display or payment:**
  - an amount is present and equals the request (amountless invoices are rejected);
  - the description hash equals `sha256` of the exact zap-request JSON sent;
  - the network prefix is expected;
  - it has not expired;
  - the signature is valid.
- `lightning:` handoff launches only `lightning:` plus the **validated bolt11** string.
  Never launch a URL or URI taken from profile data.
- Display receipts (kind 9735) only after NIP-57 Appendix F validation, and label them as
  reported by the recipient's provider.

#### Targets and phasing

| Target | Recipient resolution | Phase |
|---|---|---|
| Creator or user profile | profile `lud16` (`p` only) | 3, NWC vault and invoice path |
| Package release | `zap` tags on the signed package event (NIP-57 Appendix G splits for mod author, port author and upstream projects; only recipients with zap-capable addresses), otherwise the creator's profile | 5 |
| Port-milestone funding | NIP-75 zap goals | later, optional |

Testing uses regtest, signet or testnet Lightning and test NWC wallets. Payments with
real money are never automated in development.

**Not committed:** NIP-61 nutzaps through a Cashu wallet (NIP-60). That means trusting a
mint and holding ecash in the launcher, which conflicts with the "never hold funds"
principle. It would need its own decision.

### 4.11 Package trust and malware defence

**No scanner or reviewer can prove that code is malware-free.** That is especially true
of new native code, which most AI-built mods and ports are. Antivirus catches *known*
malware. nosblox's trust layer is therefore defence in depth:
- stop tampered or known-bad code before it runs;
- tell the user what each package's code is able to do;
- bind binaries to reviewable source wherever possible;
- let trusted reviewers attest to exact releases;
- withdraw bad releases quickly.

It never labels anything "safe", "virus-free" or "malware-free".

#### Layers

| # | Layer | What it establishes | Runs where |
|---|---|---|---|
| 1 | **Integrity and provenance.** Creator-signed release; sha256 pin for every artifact; declared source repo, commit and licence; refuse mismatched bytes; first-run approval for each new hash; native-code updates never auto-applied | The bytes are exactly what the creator signed. It says nothing about intent. | Client (Milestone 1 already has pins and approval) |
| 2 | **Local antivirus scan at install.** Every artifact, and every file inside its archives (extracted into a quarantine staging folder), is scanned by the user's registered antivirus before deployment. Use Windows' attachment-scanning API (`IAttachmentExecute`, which also applies Mark-of-the-Web), with Defender by default. A detection means the file is blocked and never deployed. | No *known* malware by that engine's signatures | Client |
| 3 | **Capability report** (static analysis of each executable component), detailed below | What the code *can* do. Signals, not verdicts. | Client, and the verifier service |
| 4 | **Dependency and advisory scan.** Socket (Bridgeworks client reused) for supported manifests, RustSec / `cargo-audit` for ports, OSV for Java dependencies | No known-vulnerable or known-malicious dependencies | Client or verifier |
| 5 | **Reproducible-build verification.** An independent builder rebuilds the pinned commit with a pinned toolchain and attests that the binary hash matches. | **The binary contains nothing beyond what the published source shows.** This is the strongest practical anti-malware property. Realistic for Rust ports (locked dependencies, pinned toolchain, path remapping); harder for MSVC C++ plugins (`/Brepro`). "Not reproducible" is shown, never hidden. | Verifier service |
| 6 | **Curator attestations.** Curators are npubs the user chooses to trust: a default nosblox curator list, user-editable. They publish signed **NIP-32 label events** (kind 1985, a `nosblox.trust` namespace) covering one exact release and its artifact hashes, with each check's result (pass, fail, not-run), report hashes, reviewer, date and expiry. This moves the Bridgeworks assessment-receipt model onto Nostr. | A named reviewer vouches for this exact release. A signature authenticates the reviewer, not the correctness of the review. | Curators |
| 7 | **Reports and revocation.** Users report malware with **NIP-56** (`malware`, with the blob's `x` hash). Curators and creators publish revocations. nosblox checks blocklists and revocations before install and **before every launch** (when online). A revoked or detected hash is blocked, the user is alerted, and the Milestone 1 ledger offers to uninstall and restore. Reports from untrusted users go to curators as signals, never automatic blocks, so a package cannot be brigaded offline. | Fast withdrawal of bad releases | Client and curators |
| 8 | **Defence against compromised updates and accounts.** A new release never inherits the previous release's verification. Native-code updates wait for the same checks, with an optional cooling-off period. nosblox shows a **capability diff** between versions, for example "this update adds process-injection APIs". | Limits damage from a stolen creator key or a malicious update | Client and verifier |
| 9 | **Runtime containment** (limited) | See below | Client |

#### Capability report: what static analysis looks for

The report is shown in plain language: "This mod's code can: access the network, start
other programs, read Windows credential stores…".

- **Native PE (DLL/EXE).** Imported APIs, grouped:
  - networking;
  - process creation and injection (`CreateRemoteThread`, `WriteProcessMemory`);
  - credential and crypto stores (`CredRead`, `CryptUnprotectData`), which matter
    directly to the wallet vault;
  - persistence (Run keys, scheduled tasks, services).
  Also: packing or obfuscation (section entropy, known packers) and code-signing status.
- **JVM jars** (Fabric/Forge). `Runtime.exec` / `ProcessBuilder`, remote class loading
  (`URLClassLoader`), networking, native libraries, heavy reflection or obfuscation.
  Minecraft mod repositories have already been used to spread jar malware, so this is
  not hypothetical.
- **.NET assemblies** (BepInEx/MelonLoader). `Process.Start`, HTTP clients,
  `Assembly.Load(byte[])`, P/Invoke.
- **Runtime downloads.** The manifest must declare whether the package downloads code at
  runtime. SkyCraft's bundled Prism, for example, downloads Minecraft, Fabric and Java on
  first run. Code fetched that way **escapes install-time checks**, and the UI says so.
  Undeclared network or download capability is flagged.

These are signals for users and reviewers, not verdicts. SkyCraft legitimately needs
networking. A credential-store import in a texture mod is a red flag.

#### Runtime containment: what is and isn't possible

- **Passthrough mods run inside the game process.** They cannot be sandboxed without
  breaking the game. Protection for them happens before execution: layers 1–8.
- **Ports are separate executables.** Running them under AppContainer or a restricted
  token is future research. GPU, audio and file access under those restrictions is
  unverified.
- **What applies to everything today:**
  - games are never run elevated;
  - games get a scrubbed environment and no inherited handles;
  - processes are tracked in a Job Object;
  - the wallet vault (§4.10) is designed on the assumption that mods may be hostile.

#### Trust levels shown to users

| Level | Meaning | Default policy |
|---|---|---|
| **Blocked** | Antivirus detection, revoked, on a blocklist, or hash mismatch | Never installs or launches |
| **Unverified** | Creator-signed, integrity intact, nothing more | Native code needs explicit approval for each new hash, after the capability report is shown |
| **Scanned** | Local antivirus clean, and capability and dependency checks ran | Allowed, with the capability report available |
| **Source-matched** | An independent reproducible build matches the binary | Allowed |
| **Reviewed** | A trusted curator attested to this exact release | Allowed |

Users can tighten the policy, for example "Reviewed only". A level is a statement of
evidence, never a safety guarantee. The wording "malware-free" never appears.

#### Operational responsibility

Layers 1–4 and 7 run in the client and need no service. Layers 5 and 6 need a
**verifier service** (CI that rebuilds, scans and publishes attestations from a nosblox
npub) and **human curators**. That is an ongoing commitment of people and compute, and a
product decision. The verifier processes only public creator artifacts and never hosts
game files.

---

## 5. KEEP / CHANGE / REMOVE / ADD

### KEEP (port as-is or nearly)
- Engineering posture: bounded parsers, fail closed, explicit errors, no
  peer/catalog-supplied commands, honest status wording.
- `discovery.mjs` VDF parser and containment rules, ported to `detect`.
- `durable-store.mjs` atomic-journal design, reused as the deploy ledger.
- Hash-pinned executable verification before spawn, from `adapters/*/adapter.mjs`.
- Social protocol core: gift-wrap validation, seal/rumor author checks, expiry and
  skew, replay and tombstones, consent-before-addresses, relay frame budgets
  (`src/social/protocol.mjs`, `client.mjs`, `bounded-websocket.mjs`) and its 258-line
  test suite as the regression bar.
- Signed receipt verification (`mod-verification.mjs`), as the base for curator
  attestations (§4.11). Its model carries over: exact artifact, check results
  (pass/fail/unsupported/not-run), unverified vs blocked, revocation, expiry, and "no
  malware-free guarantee". The Socket transport (`socket-client.mjs`) is kept for the
  dependency-scan layer.
- Catalog evidence fields and the 65 research entries, as seed listings (non-installable).

### CHANGE (useful idea, needs redesign)
- **Compatibility profile:** from hashing launcher source files to a `compatLock` over
  package, component and game version.
- **Adapter registry:** from code-registered worlds to signed data manifests with a
  closed operation vocabulary.
- **Source frontend broker:** generalize into `supervisor` with Job Objects, log
  capture and drift checks. Drop the patched-upstream IPC requirement. Keep its Windows
  ownership lessons.
- **Social:** remove fixture audience, build and world IDs. Payload becomes
  `SessionDescriptor`. Signer moves from NIP-07 to NIP-46 plus keychain. Storage moves
  from browser localStorage into core. Add NIP-65.
- **Peer proofs:** from WebRTC channel binding to session tokens verified by
  nosblox-aware port servers.
- **Steam discovery:** add exe-version fingerprinting and more stores (Minecraft is a
  Microsoft Store package here).
- **UI:** the Games/Ports and Party/Worlds tabs become Library, Game page, Friends/Party
  and Catalog in a desktop shell.

### REMOVE (archive under a `bridgeworks-final` tag; do not port)
- `Coordinator` simulation hosting, epochs, world transitions, readiness barrier,
  builder tool and durability ledger, fixed `host`/`guest` two-player model.
- Fixture engine and worlds (`src/runtime/*`, `adapters/block-yard`, `adapters/rail-park`).
- Stepped runtime ABI and `runtime-client.mjs` as a gameplay channel.
- Rust Workshop stepped integration (`integrations/rust-sandbox/*`), native view and
  the 3.1 GB `artifacts/` builds.
- WebRTC input/snapshot relay through the host browser, and manual SDP pairing as a
  product flow.
- Loopback HTTP token, browser-control lease and Tailscale origin plumbing.
- Hard-coded Minecraft/Skyrim "blocked adapter" strings.

### ADD (missing capabilities)
- Package manifest v1 (passthrough and port) and the game registry.
- Executable version fingerprinting.
- Component/loader resolution per game version, including manual-download items.
- Transactional deploy/restore engine with baseline, ledger, drift detection and repair.
- Process supervisor (Job Objects, logs, crash/exit capture).
- Port instance management: content verification, asset prep, runtime build or fetch,
  saves, updates.
- Desktop shell (Tauri), `nosblox://` deep links, keychain identity, NIP-46.
- Session descriptors, the join-with-auto-install flow, and per-model multiplayer hooks.
- Connectivity helper (later, if measurements require it).
- Package publishing as signed events, curator lists, reports, Blossom/GitHub artifacts.
- Creator dev loop: `nosblox dev link <folder>`, launch with logs, and a
  package spec written so coding agents can follow it (Melty-style creator flow).
- Zaps (§4.10): a `zaps` subsystem (constrained LNURL resolution, zap request signing,
  invoice verification, receipt validation, splits) and `nosblox-vault`, a separate
  hardened process holding the NWC secret (NIP-44 only, `pay_invoice` only,
  Hello/passphrase-wrapped, locked by default, capped). Combinable payment methods:
  QR to any device, "send to my device", `lightning:`/copy, NWC sub-wallet or budget
  connection. Signing methods: NIP-46 remote signer, vault key, throwaway key.
  User-set amount routing rules. No custody of funds. A mid-game tip panel opened by a
  user hotkey, as a separate nosblox window, never an injected overlay. Later, a
  nosblox phone companion that verifies the recipient on the second screen.
- Package trust (§4.11):
  - a local antivirus scan at install (`IAttachmentExecute`);
  - capability reports for PE, JVM and .NET code, plus runtime-download declarations;
  - dependency and advisory scans;
  - revocation and blocklist checks before install and launch;
  - NIP-56 malware reports;
  - NIP-32 curator attestations;
  - a reproducible-build verifier service;
  - capability diffs on updates;
  - trust levels and user policy.

---

## 6. Roadmap

Revised 2026-10-25 (M5) and 2026-11-19 (hub redesign, HX2). The original phase table
(phases 0-5, 2026-10-05) is in git history; its trust, zap and catalog items moved into
the rows below. docs/backlog.md tracks every row's status and evidence.

| Milestone | Goal | Exit criterion |
|---|---|---|
| **M1** (done 2026-10-07) | nosblox-core and CLI: SkyCraft install, launch and exact restore | Live acceptance on Emma's Skyrim |
| **M2-M3** (implemented) | Nostr identity, friends, presence, private invites and relays | Two-PC live acceptance (S8.2, needs Emma) |
| **M4** (slices 1-2, Mac play) | BO2Rust built, approved and played from nosblox on Windows and macOS; join a friend | One-PC journey passed (JF7); two-PC and Windows + Mac playtests (JF8, MP8, need Emma) |
| **M5** Vision alignment | Docs state both halves of the vision; the launcher-process rule; ADR 0010 | Folded into AGENTS.md and this document on 2026-11-19 (hub-redesign.md D12); Emma reviews the vision wording |
| **Verification and tips** (2026-11-14) | Capability reports, evidence levels, local blocklist commands; zap tips paid from the player's own wallet | docs/design/verification-and-tips.md section 6; a real tip is Emma's (ZT10) |
| **Hub redesign** (2026-11-16) | New shell and item page, schema v2 with entry kinds, the curated catalog, bring-your-own-file check, pinned releases, Updates view | docs/design/hub-redesign.md; first picks need Emma's pin approvals (HX12) |
| **M6** Generic package pipeline | One manifest-driven library, package page and lifecycle per kind instead of per-title code | Largely delivered by the hub redesign (HX4, HX5, HX8); SkyCraft and BO2Rust keep passing their live tests |
| **M7** Share with friends | Signed package events and artifacts by hash, sent to friends over invites; install through the existing trust gates | A friend installs a package shared from your PC |
| **M8** First native game | One small multiplayer native game, or the hub world (V1), as `kind: native` | Invites and presence work for it unchanged |
| **M9** Creation path | Creator workflow: template, local dev loop, publish lint, AI-use note | A new game goes from template to a friend's PC |
| **M10** Public catalog and curation | Curator lists and attestations beyond the bundled list | A third-party creator publishes a package that installs through curation |
| Ongoing | port-sdk (names, avatars and status inside games); WAN connectivity when measured | Each by its own spec |

---

## 7. Milestone 1 — specification

**Goal.** Prove the passthrough execution model end to end on real hardware with zero
Nostr, multiplayer or UI. This is the subsystem that does not exist at all and that
touches the user's real installations.

**Risk class:** high for the deploy engine, because it writes into real game
directories. Automated fixture-tree tests must pass before the first real Skyrim write.
Keep an external backup of the Skyrim directory for the first live run.

**Scope**
1. `package.schema.json` v1 with both kinds. A SkyCraft manifest that executes, and a
   BO2Rust port manifest that only validates.
2. Game registry entries: `skyrim-se` (exe fingerprints for the installed build),
   `minecraft-java` (Microsoft Store and launcher detection).
3. `nosblox games`: Steam plus Microsoft Store detection and **exe file-version
   fingerprint**. The Steam build id is only a hint.
4. Components:
   - `skse64`: build matched to the detected version. **Manual** acquisition: the
     official site publishes the current Steam AE build (2.3.1 for 1.7.104) only via
     Nexus (checked 2026-10-05). Builds that are directly downloadable from the
     official site may use direct acquisition; a direct build for a *different* game
     version must never be substituted.
   - `address-library`: **manual** acquisition. The user selects the downloaded Nexus
     file and nosblox verifies its hash.
   - Both use one generic `manual` acquisition path: the official source page,
     user instructions, an exact filename/size/sha256 pin, and provenance (who
     acquired it, from where, when). Expect `.7z` archives as well as `.zip`.
5. `nosblox install skycraft`: plan display → confirm → cache → pre-images → apply →
   verify → ledger.
6. `nosblox launch skycraft`: `skse64_loader.exe` under a Job Object; collect SKSE and
   SkyCraft logs into a session folder; report exit.
7. `nosblox uninstall skycraft`: restore and verify against baseline; list
   `%LOCALAPPDATA%\SkyCraft` as external state with opt-in removal.
8. `nosblox repair`: resume or roll back an interrupted deploy from the ledger.

**Acceptance**
- Fixture game trees: an install → uninstall round trip leaves an identical tree hash.
  Killing the process at every ledger step recovers to deployed or restored.
- A changed game exe hash blocks launch with a version-mismatch explanation.
- On this PC, Skyrim launches through SKSE, SkyCraft's plugin loads (log line) and
  hidden Minecraft starts. This is a manual playtest by you, per guide 05.
- Uninstall leaves the Skyrim directory tree-hash equal to the pre-install baseline.

**Stop after:** no UI, Nostr, multiplayer, catalog service, second store beyond the
Microsoft Store detection, or port execution.

**Unknowns to resolve first** (read-only)
- Exact Skyrim SE version of Steam build 24914197. SkyCraft supports 1.6.x/1.7.x,
  not 1.5.97.
- The SkyCraft release zip layout (it bundles portable Prism).
- Whether SkyCraft's runtime writes anywhere besides `%LOCALAPPDATA%\SkyCraft`.

---

## 8. Decisions and risks to review

1. **Shell and language:** Rust core + CLI → Tauri (recommended), or Electron + Node.
2. **Identity custody:** NIP-46 only, or also a launcher-held key in the OS keychain.
   This relaxes the current "never hold a key" rule for product usability.
3. **First port:** BO2Rust is the most capable (real multiplayer, owned assets, your
   project), but publishing a BO2 reimplementation carries rights risk. Keep it as a
   **local/private package** until reviewed. The rust-sandbox Source frontend is the
   fallback, but its upstream license is unresolved.
4. **Manual dependencies:** Nexus-hosted items (Address Library, and the current
   Steam AE build of SKSE64) cannot be fetched without the user's account. The
   manual-with-hash path is permanent product behaviour, not a stopgap. A later
   optional Nexus API integration using the user's own key is a separate decision.
5. **Restore semantics:** copy-and-ledger deployment, as recommended for v1, versus a
   virtual file system such as MO2's USVFS. Copy is simpler and verifiable; the VFS
   avoids touching the directory but is far more complex.
6. **Game updates:** Steam auto-updates break loaders. Drift detection blocks launch,
   but deeper handling is open: pinning, downgrader components, or Steam's
   "update only on launch" setting.
7. **Wallet model for zaps (decided 2026-10-05):** several payment methods, all
   optional and combinable, chosen per payment or by user routing rules:
   - QR to a phone or any other device;
   - "send to my device";
   - `lightning:`/copy;
   - NWC through the hardened `nosblox-vault`, from a sub-wallet (offered first) or a
     budget-limited connection.

   Signing can also move off the PC through NIP-46. No method is mandatory, and the
   phone-only combination keeps both the key and spending power off the PC. NWC keeps
   its rules: NIP-44 only, `pay_invoice` only, Hello/passphrase-wrapped, vault-enforced
   caps, Hello for every payment. nosblox holds no funds. A built-in or Cashu wallet is
   rejected for now. Still open: whether zap totals are
   shown at all (if shown, they are social information only, never ranking or trust),
   and whether friend lists default to private (proposed) or published.
8. **Who runs verification (§4.11):** the client-side trust layers need no service.
   Reproducible-build verification and curator review need a nosblox-run verifier
   service plus human curators: an ongoing people-and-compute commitment. Decide
   whether nosblox operates the default curator, partners with community reviewers, or
   both. Also set the default policy for **Unverified** native code: explicit approval
   for each hash (proposed), or block by default.
