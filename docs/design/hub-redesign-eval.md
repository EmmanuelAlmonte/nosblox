# nosblox vs. the "plug-and-play hub" vision: evaluation of the current app

Date: 2026-11-16. Repo nosblox, branch `main`.
Method: I read the source and docs only. I ran nothing: no cargo, npm, app or game. I
saw no running window, so the UI critique comes from source and CSS.
Uncommitted work by another session is marked **[uncommitted]**. It covers
`LabBanner.tsx`, the lab lines in `App.tsx` (`<LabBanner>` at line 98), the `ZapDialog.tsx`/`zap.css`/`zap.ts`/`types.ts`
changes, spec 3.15 (its status block still holds an `@@COUNTS@@` placeholder),
ADR 0013, `lab/`, and the AGENTS.md `zap-lab` rule and gate-5 lab lines.

Line numbers below are real file line numbers in the working tree. `AGENTS.md`,
`App.tsx` and `tauri.ts` have uncommitted edits, so their numbers may move. The quoted
text is the anchor.

---

## 1. What exists today

### 1.1 Two UI modes (important for every UI finding)

- `apps/desktop/src/features.ts:2-6`: `mockMode` is true when the app runs outside Tauri
  (the browser dev server). `features.create`, `features.tips`, `features.social` and
  `features.exampleCatalog` are **mock-only**.
- **Real window (Tauri):** `TauriApi.listCatalog` (`apps/desktop/src/api/tauri.ts:219-222`)
  returns only `skycraft` (mapped in full) and `bo2rust` (`PORT_ID`). The real app
  therefore has **2 packages**, no Create tab, no example catalog, and no sidebar
  "Continue playing / Recently added".
- **Mock window:** example catalog (fixtures in `api/fixtures.ts`, covers for
  Fallout 4, Outer Wilds, HL2, RoR2, GTA SA, Skate 3 etc. in `Cover.tsx` palettes), a
  Create teaser, the payment-settings preview (NWC, caps, routing rules) and a
  dev scenario switcher (Ctrl+Shift+D, `App.tsx:111`).

### 1.2 Screens and navigation map

Shell (`App.tsx:96-112`): a top bar, then a two-column `.layout` (main stage plus a
280px right rail, `styles.css:291-297`). Toasts sit bottom-centre (`styles.css:1232`). Dialogs are modal.

- **Top bar** (`components/Header.tsx`): the wordmark, then nav tabs `Discover`,
  `Library` and (mock only) `Create` (line 63). On the right: a relay-count indicator
  ("3 relays"), a profile button with a menu (Settings; in mock also "Tip payments ·
  …" and "Mock scenarios…"), and in mock a "Mock data" badge.
- **Banners under the top bar:** `LabBanner` [uncommitted] and `SignerApprovalBanner`.
- **Discover** (`screens/CatalogScreens.tsx:56-78`): a featured hero (the package with
  `featured`), then "All games" with filter pills `All / Mashups / Native ports / Ready
  to play` showing counts, search, sort, and a card grid.
- **Package page** (`screens/PackageScreen.tsx:259-286`): a "← Discover" back button,
  cover hero, badges (kind, maturity, multiplayer, trust level as a button, Local), and
  an action box (Play / Set up & play / Get game / Blocked, Invite, "ϟ Tip creators",
  progress bar and status line). Below that come stacked notices (error, kept files
  changed, drift, session not verified, interrupted transaction, game missing). Then
  **a body hardcoded per package id**:
  - `skycraft`: "What you need" (game, SKSE, Address Library rows with the manual
    acquisition UI, Minecraft account) and "Before you play" (warnings and the capability
    report) (line 272).
  - `bo2rust`: the `PortSetup` component, a checklist of folder, build, approval,
    prepared folder and play/host/join steps.
  - Other ports or passthroughs get generic two-panel text.
  - "Release details" lists version, licence, archive sha256, Verify files and Uninstall.
- **Dialogs on the package page:** Install plan (the full write list, downloads, native
  approval with capability reports and evidence, plus checkboxes), Launch confirm
  (shows the "Reviewed command"), Repair, Uninstall, and Evidence.
- **Library** (`CatalogScreens.tsx:79-93`): "Installed" rows and "Games on this PC"
  rows (source, version and an ownership/path note, badge Found / Mods off / Account).
- **Settings** (`screens/SettingsScreen.tsx`): Nostr identity, relays and friends-list
  visibility (`SocialSettings`), "Developer mode" (shows the BO2Rust 2-window test), zap
  history. In mock it adds the payment methods, routing rules, NWC, identity, trust
  policy and relays form.
- **Right rail** (`components/Sidebar.tsx:29-37`): friends (add by npub/nprofile,
  presence, Tip), invites (incoming/outgoing, accept, send join details, LAN address
  picker). It is hidden under 1100px wide (docs/ui/states.md).
- **Create** (mock only, `CatalogScreens.tsx:94-103`): "Build a mod with your coding
  agent" with disabled buttons and "Coming later."

### 1.3 Main user flows (as the code implements them)

1. **Install SkyCraft (real window).** Discover hero → "Set up & play" → package page
   auto-plays → `planInstall` → if SKSE/Address Library are missing, the plan says
   "Still needed" and the button becomes "Go to requirements". The player then:
   - presses "Get SKSE", which opens the official Nexus page in the browser
     (`ComponentSetup.tsx:174`);
   - signs in to Nexus and downloads the exact file named on screen;
   - lets nosblox watch the Downloads, Vortex and MO2 folders every 3 s for 15 min
     (line 227), or drags the file in (224), or pastes a path (238-240).
   Then they reopen the plan dialog, read the add/overwrite list, tick "I approve
   downloading exactly these files…", press Download (`fetch`), read the capability
   reports, tick "I approve running these exact native file hashes. Approval is
   consent, not a safety verdict." and press "Confirm install"
   (`PackageScreen.tsx:66, 278-283`).
2. **Launch.** Play → the "Launch SkyCraft?" dialog shows the reviewed command → "Confirm
   launch" (line 277). The CLI checks drift and hashes and runs the game under a Job Object.
3. **Uninstall / repair.** These are dialogs with checkboxes ("Also remove
   AppData\Local\SkyCraft", "Roll back to the original files"). A stale session can be
   fixed only from a terminal: `nosblox recover-sessions <id> --confirm-closed`
   (line 266).
4. **BO2Rust port** (`components/PortSetup.tsx`):
   - choose the Black Ops 2 folder (143);
   - choose a local BO2Rust source checkout (151);
   - build, which "needs Git, Rust, the Visual Studio C++ build tools and LLVM's
     libclang on this PC. nosblox installs none of them" (201);
   - tick to approve the exact output files (159);
   - make a prepared folder with BO2Rust's `t6-prepare` outside nosblox, then import it
     (172);
   - Play, Host or Join. Windows asks about the firewall (209).
5. **Friends / invites.** Paste an npub to follow. Invite friends from the package page.
   The invitee accepts in the rail. The host sends join details: a LAN address
   (RFC1918) or the game's own link. All of it is gift-wrapped Nostr (multiplayer-m3).
6. **Capability reports.** These appear in the install plan dialog and the "What this
   mod's code can do" panel. Each comes with repeated disclaimers ("This is not a safety
   result", `api/reports.ts:70,81,95,105`). The trust badge (Unverified/Blocked) opens
   the Evidence dialog.
7. **Tips.** "ϟ Tip creators" (hidden: both real manifests have no `tipRecipients`) and
   Tip on a friend row → ZapDialog shows the provider domains, then Continue, then
   amount, mode and comment, then the invoice QR, `lightning:` or copy, then a receipt
   check. No funds are held. The lab banner and regtest lines are [uncommitted].

### 1.4 Visual style (from CSS)

- **Theme:** dark only (`color-scheme:dark`, `styles.css:20`). The background is near-black
  violet `#0d0c12`, panels `#16141d`/`#1f1c29`, lines `#2c2838`.
  - Accent violet `#a37bff`, a second accent copper `#e0814a` (ports), and zap yellow
    `#ffd23f`.
  - Status green, orange and red, each with a tinted background.
  - The tokens live on `:root` (`styles.css:19-44`), but about 50 distinct hex literals
    are hard-coded outside the tokens: 71 unique values in all CSS files, minus about 20
    token definitions. Examples are `#bb9eff`, `#15141d` and `#77502a`.
- **Type:** three bundled variable fonts.
  - Unbounded (wide display) for h2 and `.display` titles.
  - Onest 15px/1.55 for body text.
  - JetBrains Mono 12px for code, hashes and paths.
  - Small text is 11-12px (`.hint`, `.eyebrow`, badges).
- **Shape:** 10px radius on all controls, pill badges (999px), panels with 1px borders.
  The logo is a violet square with a copper triangle (`.mark`).
- **Layout:** max width 1920. Main content is a 2-column grid (`.two`), with a fixed 280px
  friends rail and a card grid `auto-fill minmax(220px)`. Breakpoints are 1600, 1200,
  1099 and 899px.
- **Covers:** bundled per-game WebP illustrations (`apps/desktop/public/art/*.webp`, 10
  games; `Cover.tsx:56`). Procedural canvas art from palettes is the fallback when an
  image fails. A mashup card puts two game images side by side. Nothing is
  package-specific: every Skyrim package would share one image.
- **Focus and reduced motion:** visible focus (3px accent outline) and reduced-motion
  handling exist. Accessibility work is solid.
- The prototype `docs/design/ui-prototype.html` (587 lines) is the origin of this
  look. It has the same Discover/Library/Create layout and the SkyCraft hero.

### 1.5 Core capabilities (seen in code unless marked "per doc")

- **Catalog / admission** (`crates/nosblox-core/src/catalog.rs`):
  - `Package::from_value`/`validate` and `Registry::bundled` (registry `include_str!`,
    line 1247).
  - `Registry::admit` (1257-1273) refuses content sources and anti-cheat or no-modding
    policy.
  - The schema (`schemas/package.schema.json`) has `kind` passthrough|port, a closed
    operation vocabulary `extract-to | copy | require-file` (lines 419/455/495),
    `acquisition` direct|manual, `format` zip|7z, and `execution`
    validate-only|local-dev (882).
  - Payment and trust claims are rejected recursively (947).
- **Detect** (`detect.rs`): bounded Steam VDF parsing (`parse_steam_metadata`,
  `discover_steam`). The Microsoft Store query is used for Minecraft only.
  `fingerprint` and `executable_version` give the exe version and hash. There are
  content-source checks for BO2. **The stores are Steam and the MS Store; there is no
  GOG, Epic or emulator detection.**
- **Cache** (`cache.rs`): content-addressed import with an `ArtifactPin` and provenance.
- **Components** (`components.rs`):
  - guarded 7z/zip reading;
  - `establish_manual_pin`, `verify_manual`;
  - SKSE-specific member checks (`skse64_loader.exe`, `skse64_1_7_104.dll`, lines
    1217-1250).
- **Setup** (`setup.rs`): manual-acquisition guide text, presence checks, and the
  download folders it watches (Downloads, Vortex, MO2).
- **Deploy** (`deploy.rs`, 4,594 lines):
  - `State` Planned, Applying, Deployed, Restoring, Restored, Failed;
  - `Plan` with a full tree baseline, `WriteEntry` pre/post hashes, `Ledger`, `PendingTemp`
    (temp, fsync, rename) and `Verification`;
  - repair and rollback, with crash injection per step (per AGENTS.md and tests).
- **Supervisor** (`supervisor.rs`): Job Object launch, log collection, and stale-session
  inspection and recovery with boot evidence.
- **Trust** (`trust.rs`): `TrustStore` with per-hash native approval (`approve`,
  `missing_approvals`) and a local blocklist (`blocklist_add`, `check_artifacts`).
- **Inspect / reports** (`inspect.rs`, `inspect_pe.rs`, `inspect_jvm.rs`,
  `inspect_archive.rs`, `reports.rs`):
  - static capability reports for PE and JVM code inside zip/7z;
  - a report store, lineage and capability diff;
  - evidence and levels.
- **Ports** (`core/src/ports/`: join, prepared, remove, runtime, secret, session; modules
  not opened, so the behaviour is **per doc** ports-m4.md plus the manifest): build from a pinned git rev (`manifests/bo2rust.json:102-115`,
  `runtime.kind: source`, `cargo build --locked --release`), approval, prepared-folder
  import, multi-role supervised sessions.
- **CLI** (`crates/nosblox-cli/src/main.rs:48-244`):
  - packages: `games`, `catalog`, `validate`, `components {list,import,scan}`;
  - deploy: `plan`, `install`, `launch`, `stop`, `uninstall`, `repair`,
    `recover-sessions`, `status`, `verify`, `remove`;
  - ports: `port-invite`, `port-status`, `port-assets`, `prepare`;
  - verification: `inspect`, `fetch`, `blocklist`.
  The desktop runs this CLI as a subprocess (ADR 0008).
- **`fetch`** (`crates/nosblox-cli/src/fetch.rs`, 76 lines): **a direct-download path
  already exists.** It needs `--expect-plan <digest> --approve-download`, skips `manual`
  artifacts (line 53), and a real download has never run (spec status, gate 1).
- **Social** (`crates/nosblox-social`): identity (local key / NIP-46), follows, relays,
  gift-wrapped signaling, presence, and a zap client (LNURL, invoice and receipt checks).

---

## 2. What fits the vision and should be kept

These are the core of "verified, plug-and-play, reversible". Keep them and generalise them.

| Keep | Where | Why it fits |
|---|---|---|
| Transactional deploy/restore with baseline, pre-images, ledger, repair and crash-injection tests | `crates/nosblox-core/src/deploy.rs`, `supervisor.rs` | "Uninstall puts every file back" is the strongest plug-and-play promise. Few mod managers do it exactly. |
| Manifest-as-data, closed op vocabulary, traversal/UNRESOLVED rejection, payment and trust-claim rejection | `catalog.rs`, `schemas/package.schema.json` | A safe base for a curated catalog. Adding a mod = adding a manifest (architecture 4.9). |
| Hash pins plus provenance (repo, commit, licence, notices, checked_on) | `cache.rs`, `manifests/*.json` | "From established, trustworthy open-source repos" needs exactly this metadata. |
| Game fingerprinting (exe version and SHA-256) and the policy registry | `detect.rs`, `registry/games.json` | Gives automatic compatibility checks ("works with your Skyrim 1.7.104"). |
| Anti-cheat refusal (`Registry::admit`) | `catalog.rs:1257` | A trust feature: it protects users from bans. |
| Static capability reports, lineage and diff, evidence levels | `inspect*.rs`, `reports.rs`, `components/CapabilityReports.tsx` | Directly serves "evaluate malware/suspicious behaviour". It is architecture 4.11 layer 3 and layer 8 (diff). |
| Local blocklist, checked at install and every launch | `trust.rs`, CLI `blocklist` | Revocation is the base for curated takedowns (layer 7). |
| Archive guards (7z/zip bounds) | `components.rs`, `inspect_archive.rs` | Needed for any automated ingest of third-party archives. |
| Download-folder watcher, drop, paste | `setup.rs`, `ComponentSetup.tsx` | The best UX possible under the Nexus rule. Keep it as the fallback for manual-only files. |
| Direct fetch with plan digest | `crates/nosblox-cli/src/fetch.rs` | The base of one-click installs for GitHub-hosted artifacts. |
| Port supervisor, pinned source builds, port lobby invites | `core/src/ports/`, `PortSetup.tsx`, multiplayer-m3 D8 | The model for "recompilations / decomp ports". |
| Nostr identity, friends, invites, presence (private by default) | `nosblox-social`, `Friends`/`Invites` | Gives the "crossplay / play together" story a social layer that is already built. |
| Zap tips without custody | `nosblox-social/src/zap*.rs`, `ZapDialog.tsx` | Creator support without paywalls. |
| Accessibility basics (focus, inert dialogs, reduced motion, skip link) and the `LauncherApi` boundary with Mock/Tauri | `apps/desktop/src/api/types.ts`, `styles.css` | Lets a redesign swap the UI without touching the engine. Mock mode allows fast design iteration. |

**Caveat: the engine is SkyCraft-shaped in code.** These spots need generalising
before a multi-title hub is possible:

- `deploy.rs:675`: native artifacts are chosen by `matches!(id, "skycraft" | "skse64")`.
- `deploy.rs:794-800`: `detect_installation_authority` refuses any ledger that is not
  `skycraft` / `skyrim-se` / `SkyrimSE.exe` ("supported SkyCraft contract").
- `apps/desktop/src-tauri/src/admit.rs:11`: `COMPONENT_IDS = ["skse64","address-library"]`;
  line 15 `NEXUS_PAGE` is the Skyrim SE Nexus prefix only.
- `apps/desktop/src/api/tauri.ts:114` (game names map), `:221` (only `skycraft` is mapped)
  and `:235` (`skyrim-se` hardcoded).
- `apps/desktop/src/api/ports.ts:5-6`: `PORT_ID = 'bo2rust'`, `hasPortPage = id === PORT_ID`.
- `PackageScreen.tsx:137,140,272`: SkyCraft-only component setup and body.
- `components.rs:1217-1250`: SKSE archive member rules in code.
- The game registry is compiled in (`catalog.rs:1247` `include_str!`). Deploy
  (`deploy.rs:503, 803, 876`) and the CLI (`main.rs:1303, 1657`) all call
  `Registry::bundled()`, so a new game needs a rebuild. Package manifests can come from
  `--catalog-dir` (`main.rs:352-362`).

---

## 3. What blocks plug-and-play (friction points with evidence)

1. **Manual SKSE / Address Library acquisition.** This is the biggest blocker for
   SkyCraft. The player opens Nexus in a browser, signs in, picks the right file by
   label and downloads it. nosblox then finds it (`ComponentSetup.tsx:174-243`,
   `docs/manual-acquisition.md`). The rule is AGENTS.md:159 ("Do not scrape Nexus, use an
   API key, or bypass challenges; Emma downloads files"). There is no direct
   alternative today. `docs/recon-m1.md:23-29` says the official SKSE site and the
   author's GitHub releases stop at 2.2.6, and 2.3.1 for 1.7.104 is Nexus-only. Address
   Library is Nexus-only too. architecture.md:852-856 allows direct acquisition if an
   official direct build appears.
2. **Consent stacking.** One install can need these steps:
   - the plan dialog;
   - "I approve downloading exactly these files" (`PackageScreen.tsx:66`);
   - a separate Download button;
   - reading the reports;
   - "I approve running these exact native file hashes";
   - Confirm install;
   - then on every Play, a separate "Launch SkyCraft?" dialog with the raw "Reviewed
     command" (277).
   The CLI needs `--confirmed` and `--expect-plan` digests (AGENTS.md:203 "require
   explicit confirmation"). Safe, but the opposite of one-click.
3. **CLI-shaped flows leak into the UI.**
   - "Run `nosblox recover-sessions skycraft --confirm-closed` in a terminal. Recovery is
     not available in this window." (`PackageScreen.tsx:266`).
   - Drift says "Uninstall to restore, then resolve components for the new game version
     before reinstalling" (265). There is no automatic resolve.
   - Raw paths, SHA-256s, byte counts and source URLs appear in dialogs (66, 258).
4. **Port setup assumes a developer.** BO2Rust needs:
   - a local source checkout (`PortSetup.tsx:151`);
   - a build that needs Git, Rust, MSVC and libclang, which nosblox does not install
     (201; gate 4);
   - an out-of-app `t6-prepare` step (172);
   - a firewall prompt (209).
   ports-m4 E3 rejected prebuilt releases "until BO2Rust has a release process", and
   lists "prebuilt release hosting" as out of scope (ports-m4.md:714).
5. **Hardcoded per-package screens.** These are listed in the section 2 caveat. A new
   package gets a generic two-panel page with placeholder text ("Check this release's
   requirements before playing.", `PackageScreen.tsx:273`).
6. **Two-title catalog with no discovery source.**
   - Manifests are files in the repo. `TauriApi.listCatalog` filters to two ids.
   - The CLI has `--catalog-dir`, but the window can't add sources.
   - No remote catalog, no update channel, no search beyond a local filter.
   - In the real window Discover has one hero plus at most one card, under filters with
     counts.
7. **Store and title coverage.** Steam (VDF) and the MS Store (Minecraft only).
   - No GOG, Epic or emulator/ROM handling, which N64Recomp-style projects need: the
     user's own ROM plus an extract step.
   - The registry has one moddable title (Skyrim SE 1.7.104 by exact hash).
8. **Game version brittleness.** Admission is by exact exe hash
   (`registry/games.json`). A Steam update blocks launch ("drift-blocked"). There is no
   downgrader integration and no multi-version pin set per component.
9. **No configuration surface.** Install ops are only `extract-to | copy | require-file`.
   `ini-set` is allowed "only if SkyCraft actually needs it" (AGENTS.md). There are no
   per-mod options, load order or profiles.
10. **No automated evaluation pipeline.** These are not built (spec 2.8):
    - antivirus at install (TV9);
    - online revocation and NIP-56 reports (TV10);
    - curator attestations and reproducible-build evidence (TV11);
    - Authenticode (TV12);
    - dependency scan (architecture layer 4). The level shown
    is almost always "Unverified", which signals "untrusted" to a newcomer.
11. **Multiplayer reach.** LAN only (RFC1918) or the game's own link. No WAN and no
    tunnel (multiplayer-m3 D4). "Crossplay solutions" beyond what a game ships are not
    possible.
12. **Platform.** Windows-first. SkyCraft is Windows-only, and macOS covers the BO2Rust
    port and social features only (AGENTS.md:118-121).

---

## 4. Collisions with AGENTS.md rules / spec scope

Many of these collide with **AGENTS.md scope and milestone order**, not with the design.
`docs/design/architecture.md` already plans:

- a signed catalog with curators (roadmap phase 5, §6);
- trust layers 2 and 4-6 (antivirus, dependency scan, reproducible-build verifier,
  NIP-32 curator attestations, §4.11);
- revocation (layer 7);
- "add a BepInEx/Unity title and ror2l to prove generality".

Backlog row **M5** ("Vision alignment, docs only: AGENTS.md 'Product vision' … a `native`
package kind; ADR 0010 'Three package kinds'", `docs/backlog.md` "Later" table) is
marked approved 2026-10-25, but that approval was relayed by another (ChatGPT browser)
session, and the row is not started. Emma should confirm it directly. The vision mostly pulls phase 5 forward and widens it.

| # | Rule (quote, location) | Collision with the vision | Change Emma would approve |
|---|---|---|---|
| 1 | "Milestone 1 only: original-game passthrough deployment, launch and exact restoration for SkyCraft on Windows." (AGENTS.md:54) and "Stop After: the specified milestone." (:98) | A hub of many mods, games and kinds | A new milestone and spec (e.g. "M6 Hub") that replaces the M1-only scope line and the Stop After line. M5 vision alignment could be its first step. |
| 2 | "Do not implement a catalog or publishing service, port execution beyond ports-m4.md, additional stores/titles beyond Black Ops 2 as a read-only content source, or a virtual file system." (AGENTS.md:78-80) | Discover/download from curated repos, more games, more stores | Allow (a) a curated catalog index (signed, read-only to users at first; publishing later); (b) named additional titles and stores, each with a registry entry; (c) say whether publishing by third parties is in scope. |
| 3 | Gate 1: "Any artifact download: state actual filename, official source URL and size." (AGENTS.md:238) | "No manual setup where automation is possible" means automatic downloads | Split the gate: agents and tests still ask per download, but **the app at run time** may download catalog-pinned artifacts after a single user confirmation per package. Today gate 1 governs agents, and the app's own `fetch` already asks the player. The wording should make that explicit. |
| 4 | "Never invent versions, URLs or hashes … Emma's first legitimate manual acquisition establishes the pin" (AGENTS.md:154-158) | Scale: Emma can't acquire every artifact by hand | Approve an automated pinning pipeline: a curator or CI fetches from the official release page (GitHub releases) and records size and SHA-256. "Never invent" stays; "Emma's acquisition establishes the pin" becomes "a recorded official-source fetch establishes the pin". |
| 5 | "Do not scrape Nexus, use an API key, or bypass challenges; Emma downloads files." (AGENTS.md:159) | Nexus-hosted mods can't be one-click | Options: keep it, limit the catalog to GitHub/official sources (recommended), and keep the watcher flow for Nexus-only files. Or approve an official Nexus API integration with the **user's own** key/SSO (Nexus premium rules apply; needs a dependency ADR). Never scraping. |
| 6 | "Reject … self-declared trust/safety claims recursively. Approvals are consent, never malware-free verdicts." (:187-188); "Nothing is ever called safe, scanned-clean, virus-free or malware-free." (verification-and-tips.md §1 rule 5); architecture 4.11 "never labels anything safe" | "Verified mods" and "evaluated … before appearing" read as a safety promise | Keep the rule (it is honest). Approve a *named evidence level* shown prominently ("Reviewed by X", "Source-matched"), and approve that **only resources meeting a minimum level appear in Discover**. That is curation, not a safety claim. Copy must still avoid "safe". |
| 7 | "No antivirus scan or online revocation." (AGENTS.md:193) and spec 2.8 TV9-TV11 "not built" | Malware evaluation before listing | Approve TV9 (Windows attachment scan at install; Emma runs the EICAR test), TV10 (online revocation), TV11 (curator attestations / verifier service, which is an operational commitment per architecture 4.11 "Operational responsibility"). |
| 8 | "Only manifests with `execution: local-dev` may run, and only through that spec's supervisor. Every other port stays manifest validation only." (AGENTS.md:56-58); ports-m4.md:714 "Other ports, catalog publishing, prebuilt release hosting" out of scope | Recompilations and decomp ports from other repos, installed without a dev toolchain | Approve (a) a new execution value (e.g. `release`) for hash-pinned prebuilt binaries from official releases; (b) ports beyond BO2Rust; (c) a content-extraction step class for ROM/ISO-based recomps (user-supplied files, never shipped). |
| 8b | "Local native-hash approval is explicit before install/launch; new hashes require new approval." (AGENTS.md:189); "require explicit confirmation" (AGENTS.md:203); architecture 4.11 layer 1 "native-code updates never auto-applied" | One-click install and automatic updates. Every new mod or update needs a hash-approval checkbox, and every install needs a plan confirmation | Approve a policy where a curator-attested ("Reviewed") or source-matched release satisfies native approval through the user's trust setting. This is the "Trust policy" already sketched in the mock Settings (`SettingsScreen.tsx`, "Reviewed only"). Also approve a single combined confirm (plan, download and approval in one step), and opt-in auto-update for attested releases. The per-hash rule then stays for Unverified code only. |
| 9 | Gate 4: "Installing toolchains/system components or changing system settings." (AGENTS.md:243) | Source builds need Git/Rust/MSVC/LLVM | Prefer prebuilt releases (row 8) so no toolchain is needed. Otherwise approve app-driven, user-confirmed toolchain setup. Firewall prompts stay the user's (ports-m4 E7). |
| 10 | "Never forward game bytes." (AGENTS.md:77); multiplayer-m3 D4 "no nosblox tunnel helper"; RFC1918-only joins (multiplayer-m3:74-75) | "Crossplay solutions" across networks | If crossplay means listing and installing third-party crossplay *mods* (e.g. a game's own netcode mod), no rule change is needed beyond rows 1-2. If it means nosblox connecting players over WAN, Emma must revisit D4 (tunnel helper, e.g. iroh) after the S6.5 WAN matrix. |
| 11 | "Refuse deployment for online/anti-cheat policy entries" (AGENTS.md:163) | Some popular "crossplay" or multiplayer mods target anti-cheat titles | Keep it. A per-title policy entry is the right place for exceptions, and none is advised. |
| 12 | "Closed install vocabulary: extract-to, copy, require-file. Include ini-set only if SkyCraft actually needs it." (AGENTS.md:150) | "Configure" (options, INI edits, load order) | Approve new reviewed ops (`ini-set`, a JSON/TOML key set, a plugin load-order entry), each with ledger and restore semantics. |
| 13 | "Keep dependencies minimal … Justify every added dependency in an ADR." (AGENTS.md:116) | Catalog sync, HTTP downloads, AV API, a UI component library | Expect several ADRs: an HTTP client in core or a new crate (core is "network-free", spec §1 rule 1), and the Windows AV API feature. The UI library choice (ADR 0007 currently bans new npm packages, per spec §1 rule 9). |
| 14 | "Windows is the target." (AGENTS.md:118) | A "central hub" may be expected cross-platform | Decide the platform scope per package kind. Recomps are often cross-platform; passthrough stays Windows. |
| 15 | Architecture §1 product invariants: "No game files in any package", "Players supply their own copies" | Recomps need the user's ROM/ISO | No change needed. Design a "point to your own ROM / dump" step with hash checks (like BO2 content-source verification). Never ship or download game data. |
| 16 | "Deployment networking only for approved artifact acquisition." (AGENTS.md:171) | A catalog index fetch is networking outside deploy | Approve a catalog-sync network role (read-only index, signed), kept out of deploy, like the social-crate split. |
| 17 | "Do not invent approval, ownership, scope or completion from silence or history." (AGENTS.md:101) | — | Process note: every row above needs Emma's explicit wording, recorded in AGENTS.md "Approved so far" and a spec. |

Related live decisions: the M5 row (approved, docs only), and ports-m4 E1 (BO2Rust is
private and local-only with licence `NOASSERTION`, so it can **never** appear in a public
hub as-is).

---

## 5. UI critique: why it likely feels unattractive and unintuitive

(This comes from source and CSS. I saw no running window. "Real" means the Tauri window;
"mock" means the dev server.)

**Information architecture**

- The nav has 2 tabs in real mode (Discover, Library) and 3 in mock. Settings is hidden
  in the avatar menu. There is no home with "your games", no search across content
  types, and no section for mods vs. ports vs. recomps vs. crossplay.
- The vision's four resource types have no place in the IA. The filters are
  `All / Mashups / Native ports / Ready to play` (`CatalogScreens.tsx:15`), and "Mashups"
  is internal jargon.
- Discover in real mode is one hero plus at most one card under a full filter bar with
  counts. It looks empty and over-engineered at once.
- The package page body changes completely per package (SkyCraft checklist vs.
  BO2Rust `PortSetup` vs. generic text), so nothing is learned across pages.
- The friends rail takes 280px on every screen (`styles.css:293`) and competes with
  content. Under 1100px it disappears entirely.

**Density and hierarchy**

- The package action box stacks 3-4 badges, a title, a meta line, Play, Invite, Tip, a
  progress bar that sits at 0% and a status line ("Uninstall puts every file back.")
  (`PackageScreen.tsx:262`). The progress bar always shows, even when idle.
- Up to 6 stacked notice boxes can appear above the content (264-269).
- The install plan dialog (`RealPlanDetails`, line 66, one ~3,000-character line of
  JSX) has about 10 headings, raw paths, byte counts, source URLs, SHA-256s, capability
  lists and two consent checkboxes. It reads like an audit log, not an installer.
- "Release details" shows "Archive sha256" to every player (258).
- Library rows show `source · version · ownership_evidence · path`
  (`tauri.ts:270` note, `CatalogScreens.tsx:91`), so raw filesystem paths appear in a
  consumer list.

**Jargon and copy**

- Terms players don't know: SKSE, Address Library, passthrough/"Mashup", "Native port",
  npub/nprofile, "relays" (shown in the top bar as "3 relays"), NIP-46, bunker://,
  ncryptsec, "Reviewed command", "pinned commit", "prepared folder", `t6-prepare`,
  "capability", "evidence", "kept in place", "drift".
- The repeated disclaimers sound defensive. "This is not a safety result" appears in at
  least 4 strings (`api/reports.ts:70,81,95,105`), plus "Approval is consent, not a
  safety verdict" and "Approval is your consent, not a safety check"
  (`PortSetup.tsx`). Each is accurate, but together they make every package feel
  dangerous.
- Recovery that says "run … in a terminal. Recovery is not available in this window"
  (266) breaks the promise of an app.
- The BO2Rust build note lists four developer toolchains (`PortSetup.tsx:201`).
- Mixed voice: some copy is friendly ("Back up your Skyrim saves"); some is
  spec-language ("These files already have the verified bytes. nosblox does not write
  them, does not own them and never removes them.").

**Visual language**

- Dark violet-on-near-black, with copper and yellow accents and a wide display font
  (Unbounded) for every h2.
  - Unbounded at 20px on panel headings is heavy and wide, so there is no restful
    hierarchy.
  - Body text is muted grey on near-black (`--muted #aaa5bb`), and hints are 12px
    `#9b97ad`. Long paragraphs are hard to scan.
- Everything is a bordered panel with the same 10px radius. Only modals have a shadow
  (`styles.css:1112`). Little else, such as elevation or spacing rhythm, separates
  primary content from secondary. This is a judgement from the CSS, not seen on screen.
- Covers are per-game illustrations (`public/art/*.webp`), not per-package art. Every
  package for the same game gets the same image, so cards look alike.
- About 50 hard-coded hex colours beside the tokens mean the system is not fully
  tokenised, which makes a re-theme expensive. There is no light theme.
- Status is mostly text plus a ✓/!/⊘ glyph. Badges are 11px pills.
- Buttons: `.btn`, `.btn-play`, `.btn-zap`, `.small-btn`, plus `.btn-danger` and
  `.small-btn-danger` (`styles.css:389-401`). The package Uninstall button uses
  `btn uninstall` (`PackageScreen.tsx:258`), and `.uninstall` (`styles.css:831`) only
  sets position, so it renders as a neutral button even though a danger style exists.

**Consistency**

- Labels for the same action differ: "Set up & play" (hero, package) vs. "Set up"
  (card); "Launch blocked" vs. "Blocked" vs. the full reason (`PackageCard.tsx:14`).
- Some flows are dialogs (install, launch, repair, uninstall, evidence, invite, tip);
  BO2Rust setup is an inline checklist.
- The back button is always "← Discover", even when you came from Library
  (`PackageScreen.tsx:259`, `back={() => navigate('discover')}` in `App.tsx:105`).

**What a redesign should keep**

- The accessibility work: focus, inert dialogs, keyboard menus and reduced motion.
- The honest evidence model. It belongs one click away behind a summary, not in the main
  path.
- The `LauncherApi` boundary, so the redesign can be built on `MockApi` first.
