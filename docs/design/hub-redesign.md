# nosblox hub and UX redesign (draft)

Status: **decided, 2026-11-16; HX1-HX11, HX13-HX16 built (fixture-tested), HX12 needs Emma (gate 1), as of 2026-11-28; docs/backlog.md holds each row's status.** Emma delegated the choice ("you
pick and work"); the coordinator took every recommended default of section 0 (D0-D12),
listed under "Chosen" below. Approval gates are unchanged: each new pin is still a
gate-1 download approval, and nothing here lets an agent cross a gate.
Earlier status: draft proposal, 2026-11-16. Emma asked
on 2026-11-16 for a full rethink: an intuitive, plug-and-play hub for verified mods,
crossplay tools, game recompilations and trustworthy open-source projects, plus a
complete UI/UX redesign. This draft records the evaluation, the research, a hub and
vetting proposal and three visual directions. It changes no rule: every scope change
below waits for Emma's explicit choice, and AGENTS.md stays canonical until she makes it.

Visual directions (Design canvas, 6 screens): https://claude.ai/artifact/LXKESDoAbXvKqPuHKq9jzo
(private to Emma's account). Source copies: `docs/design/hub-redesign-*.dc.html`.

Appendices (full findings, every claim with a source URL and the date checked):

- `hub-redesign-eval.md`: the current app against the vision.
- `hub-redesign-research-hubs.md`: mod managers, hubs and launchers (UX and API terms).
- `hub-redesign-research-vetting.md`: how catalogs vet content; what nosblox can verify.
- `hub-redesign-research-catalog.md`: recompilations, source ports and crossplay candidates.

---

## 0. Decisions for Emma (first)

Asked one at a time, in this order (D1 first). Each has a recommended default.

The entries on the mockups (Zelda64Recomp, OpenTTD, OpenMW and others) are
illustrative, not listed picks. None has been through intake; for example the
Zelda64Recomp hash list is UNRESOLVED, so its "matches the known US copy" text shows the
intended flow only.

| # | Decision | Recommended default | Rule it changes |
|---|---|---|---|
| D1 | Visual direction: A Arcade Shelf, B Open Catalog or C Guided Companion | **A, with C's one-screen setup flow** | none (UI only) |
| D2 | Allow a curated catalog ("nosblox picks") | **Yes: small, curated by Emma, shipped as data in the repo; no catalog server** | AGENTS.md "Do not implement a catalog or publishing service" |
| D0 | What "verified" and "checked for malware" mean in the app | **Named checks with no verdict (section 4): pins, official source, licence, capability report, dated human review. No malware verdict, because no scan can give one (fractureiser and Windows Borderless passed scanning hubs)** | keeps "approvals are consent, never malware-free verdicts" |
| D3 | Allow titles beyond SkyCraft and BO2Rust | **Yes, starting with OpenTTD, OpenRCT2 and OpenMW** | AGENTS.md "additional stores/titles beyond Black Ops 2 as a read-only content source" |
| D3b | Detect games from more stores (GOG, Epic), read-only | **Later (phase 4)** | same "additional stores" rule |
| D4 | Who approves a download | **Emma approves each pin once (gate 1 at pin time); after that the player's own click downloads exactly that pinned file from its official URL** | Gate 1; "Emma downloads files" |
| D5 | Run pinned prebuilt releases of ports, not only `local-dev` builds | **Yes, under the existing supervisor, as a new `execution: pinned-release`.** For third-party projects the upstream's own release is pinned. For BO2Rust someone must build and host binaries, which ports-m4.md puts out of scope, so BO2Rust stays `local-dev` unless Emma also approves hosting | AGENTS.md / ports-m4.md `local-dev` only |
| D6 | "Bring your own game file" (ROM, ISO, owned PC game) | **Yes: hash it on the player's PC against the project's published list; never upload, copy off the PC or share it** | follows D3's rule (owned files of new titles as a content source); no rule covers console ROMs today |
| D6b | Run a project's own asset extractor on the player's PC (e.g. OpenGOAL, Ship of Harkinian first-run) | **Yes, as one new closed install operation `run-pinned-extractor`: only a pinned binary from the same entry, fixed arguments from the manifest, output into the entry's own folder, under the supervisor** | closed install vocabulary; "manifests are data, never shell commands" |
| D7a | Show "Reviewed by <curator>, <date>" before the Nostr records exist | **Yes, for Emma's review records kept in the repo. A record says who looked at which hash and when; it is never a field a package author sets about itself, so it is not a self-declared trust claim. Manifests keep rejecting trust fields** | "reject self-declared trust/safety claims" (needs Emma to confirm this reading) |
| D7 | Signed curator review and revocation records over Nostr | **Later (phase 3). Start with the list bundled in the app** | "no online revocation"; relay traffic in `nosblox-social` only |
| D8 | Use third-party catalog APIs (Modrinth, Thunderstore, CurseForge, Nexus) | **No for now.** CurseForge needs a key and forbids caching and competing; Modrinth terms are unclear; Nexus bans scraping | none (keeps today's rule) |
| D9 | Antivirus or VirusTotal in the product | **No.** Free API is non-commercial and uploads are shared; at most a curator's manual hash lookup, recorded as a dated observation | keeps "no antivirus scan" |
| D10 | Fewer confirmations | **One "Here's what will happen" screen per new hash, replacing the four separate dialogs; no confirmation to launch an unchanged approved hash** | none if per-hash approval stays; check D10 wording against AGENTS.md "explicit before install/launch" |
| D11 | Crossplay scope | **Signaling only: nosblox sends addresses, invite codes or room codes; projects use their own servers. Exclude revival servers for publishers' online games** | none (fits multiplayer-m3) |
| D12 | The parked M5 "vision alignment" branch (`docs/m5-vision`) | **Fold it into the D2-D5 wording rather than merge it as is** | backlog row M5 |

**Chosen (coordinator, 2026-11-16, on Emma's "you pick and work"):** D1 A with C's
setup stepper; D2 yes, curated, data in the repo, no server; D0 named checks, no
verdict; D3 yes, OpenTTD, OpenRCT2, OpenMW first; D3b later; D4 Emma approves each pin
once, then the player's click fetches exactly that pin; D5 yes, `pinned-release` for
upstream releases, BO2Rust stays `local-dev`; D6 yes, local hash only; D6b yes,
`run-pinned-extractor`; D7a yes, as stated; D7 later; D8 no; D9 no; D10 one consent
screen per new hash, and launch of an unchanged approved hash still passes the
per-launch blocklist and drift checks; D11 signaling only; D12 fold M5 into the
wording. Emma can reverse any of these.

Unchanged by this proposal: anti-cheat refusal list, never forwarding game bytes, never
distributing game files or assets, the no-safety-claims rule, the local blocklist,
per-hash consent, exact uninstall, zap-tip boundaries and every approval gate not named
above.

---

## 1. Evaluation: the current app against the vision

Full detail: `hub-redesign-eval.md`. The UI points come from source and CSS, not from
running the app.

**Fits and should be kept**

- The transaction engine: plan, pre-images, ledger, atomic apply, exact restore, repair
  (`crates/nosblox-core` deploy and ledger modules). This is the strongest part and
  rare among mod managers; users dislike Vortex's opaque deploy and purge.
- Admission: closed install vocabulary, traversal and UNRESOLVED rejection, policy
  refusal for anti-cheat titles, payment and trust-claim rejection.
- Version detection by executable hash, the download-folder watcher, capability reports
  (TV1-TV5), the local blocklist, the port supervisor (ports-m4), Nostr identity,
  friends, invites and tips.
- The split between the UI and the engine (`docs/ui/api-boundary.md`).

**Blocks plug-and-play**

- Only two packages exist in the real app, and the game registry and parts of the
  engine are tied to SkyCraft in code (eval 2; `deploy.rs`, `admit.rs`, `ports.ts`).
- The package page body is written by hand per package (`PackageScreen.tsx`).
- SKSE and Address Library are manual Nexus downloads; no official direct source exists
  for the current pins (`recon-m1.md`).
- Up to four consent steps per install (plan dialog, download checkbox, native-hash
  approval, launch confirmation).
- Session recovery needs a terminal; BO2Rust needs Git, Rust, MSVC and LLVM.
- Game detection covers Steam and the Microsoft Store only; a game update blocks launch
  with no guided fix.

**Must change**

- Packages must be data-driven: one generic item page and setup flow rendered from the
  manifest, never one screen per package.
- A catalog model (section 3) with entry kinds beyond passthrough and port.
- One consent screen; plain language; the honesty line shown once, near the checks.
- The visual language and navigation (section 6).

**UI critique (why it reads as unattractive):** internal jargon (Mashups, SKSE, npub,
relays, "Reviewed command"), an install dialog that reads like an audit log, up to six
warning boxes stacked above content, "not a safety result" repeated in at least four
places so every package feels dangerous, a heavy display font on every heading with
small grey body text, about 50 hard-coded colours outside the theme tokens, and a
nearly empty Discover screen.

---

## 2. Research summary

Full detail and sources: the three research appendices.

**Hubs and launchers**

- Patterns worth taking: a preview of pending changes with Apply/Discard (LOOT),
  visible backups and one-click "reset to clean", profiles with share codes,
  modlists that hold instructions not files (Wabbajack), first-run game detection with
  Confirm/Change, all dependencies in one confirm step, an "updates" view that goes
  back through review, progress and playtime on library tiles, Easy vs Custom setup.
- "Bring your own file, we check it" is how Ship of Harkinian already works: pick your
  file, it checks the hash, builds assets on first run, plays.
- Nexus dropped its new Nexus Mods App in January 2026 to focus on Vortex: one app
  surface, not two.
- Pain points to avoid: opaque deploys, click-heavy free tiers, ads and resource use
  (CurseForge/Overwolf).
- API terms: CurseForge needs an approved key, forbids caching and competing products,
  and lets authors block third-party clients. Modrinth's terms say personal,
  non-commercial use and no bots, with a 300 requests/minute limit (fit UNRESOLVED).
  Nexus requires app registration and bans scraping. Thunderstore's terms were not
  found (UNRESOLVED).
- Well-regarded UIs: Heroic, Playnite, the Steam library, the Modrinth app and Gale
  (Tauri, like nosblox).

**Vetting**

- Scanning hubs still shipped malware: fractureiser (2023) came through compromised
  uploader accounts and evaded commercial antivirus; Modrinth's "Windows Borderless"
  (2024) was approved clean, then shipped malicious updates. Lesson: never auto-follow
  updates; every new hash is new consent (nosblox already does this).
- xz-utils (2024): signed provenance and reproducible builds prove where bytes came
  from, not that they are harmless.
- Good catalogs name checks, not verdicts: Flathub "verified" means identity only;
  F-Droid lists anti-features neutrally.
- VirusTotal's free API is non-commercial; uploaded files go to partners.
- Job Objects are not a sandbox; AppContainer for games is unproven (UNRESOLVED).

**Catalog candidates** (ranked; full table in the catalog appendix)

| Rank | Entry | Kind | Game files | Why |
|---|---|---|---|---|
| 1 | OpenTTD | source port | none (free graphics on first run) | GPL-2.0, Win + macOS, invite codes fit Nostr invites |
| 2 | OpenRCT2 | source port | owned RCT2 (Steam) | GPL-3.0, portable zips, published SHA-256, CLI host/join |
| 3 | OpenMW | engine | owned Morrowind | GPL-3.0+, Win + macOS |
| 4 | OpenRA | engine | freeware content (legal basis secondary) | GPL-3.0; last stable 2025-03 |
| 5 | Ship of Harkinian (+ Anchor) | decomp port | own N64 file | very active, publishes ROM hashes; licence UNRESOLVED |
| 6 | Dusklight | decomp port | own Twilight Princess file | CC0 per GitHub, Win + macOS |
| 7 | OpenGOAL | decomp port | own PS2 disc image | ISC |
| 8 | 2 Ship 2 Harkinian | decomp port | own N64 file | CC0 per GitHub |
| 9 | Zelda64Recomp (then Star Fox 64, Mario Kart 64 recomps) | recompilation | own N64 file | GPL-3.0, Win + macOS; last release 2025-08 |
| 10 | devilutionX | source port | shareware or owned Diablo | non-commercial licence |
| 11 | Archipelago | crossplay (multiworld) | per game | MIT; no macOS build |

Excluded: re3/reVC (repo HTTP 451), revival clients for publishers' online games
(e.g. Plutonium, which runs its own anti-cheat), sm64 ports with documented Nintendo
takedowns until licence and risk are resolved. BO2Rust is an engine rebuild using owned
files (like OpenMW); SkyCraft is a mod package for a retail game.

---

## 3. How the hub works

### 3.1 Entry kinds

One manifest schema, extended with a `kind` per entry (schema v2, ADR needed):

- `mod-package`: files deployed into an owned retail game (today's passthrough;
  SkyCraft).
- `source-port` / `engine`: an open-source program that runs the game from owned
  files or free content (OpenTTD, OpenMW, BO2Rust).
- `recompilation` / `decomp-port`: a native program built from a console game, run
  from the player's own file (Zelda64Recomp, Ship of Harkinian).
- `crossplay-addon`: a project's own netplay or multiworld layer (Anchor,
  Archipelago); nosblox signals, the project connects.
- `tool`: a dependency other entries need (SKSE, Address Library).

### 3.2 Catalog source

- **"nosblox picks"**: a curated list in the repository (`registry/catalog/`),
  reviewed by Emma, shipped with the app. Each entry pins exact files (name, bytes,
  SHA-256, official URL, date checked, acquired or reviewed by).
- Later (D7): the same records signed by Emma's npub and published as Nostr events, so
  new picks and revocations reach players without an app update. Players may follow
  extra curators by choice; never a default trust grant.
- No upload, no publishing service, no third-party catalog APIs (D8).

**Built (HX9, 2026-11-19; fixture-tested on Windows).** Layout and rules:
`registry/catalog/README.md`; code: `crates/nosblox-core/src/hub.rs`. `index.json` lists
the entry ids in display order; each `<id>/` holds `entry.json` (the curator record:
lifecycle per release, pins with who and when and their evidence), optional
`reviews.json` and `revocations.json` (D7a records), and `pins/` for manifests of
non-current pins. The current pin's manifest stays `manifests/<id>.json`. Shipped: the
two existing entries, SkyCraft (`mod-package`) and BO2Rust (`engine`), at `listed`,
both manifests still schema v1 (the record carries their display kind, title, summary
and platforms); no review and no revocation record. CLI: `nosblox catalog list|show
[--json]`; install, fetch, prepare and launch refuse an entry that is not listed
(`NOT_LISTED`); bundled revocations join the local blocklist check (`REVOKED_HASH`) and
leave uninstall working. `nosblox catalog` and `nosblox catalog <id>` are unchanged.

### 3.3 Entry lifecycle

`candidate` → `evaluated` → `pinned` → `listed` → (`update-pending` → `pinned`) →
`revoked`. A new upstream release never replaces a listed pin by itself; it creates an
`update-pending` record that goes through evaluation again.

**Built (HX9).** The state is kept per release record, and only the six transitions
above are accepted (candidate to evaluated, evaluated to pinned, pinned to listed,
listed to update-pending, update-pending to pinned, listed to revoked). A newer
upstream release is its own `update-pending` record beside the listed pin, which stays
installable; nosblox does not offer it until it is pinned and listed. Several listed
pins may exist; `current` names the one nosblox offers. `nosblox updates --json` (HX14
data) compares what is installed with that current pin: `up-to-date`,
`update-available` (both versions, the artifacts whose hashes differ, and the existing
commands to run: remove, then plan and install through consent),
`update-pending-review`, `installed-pin-revoked` or `installed-pin-unknown`. It reads
only and asks no upstream. Pinned-release set-ups (`<data>/ports/<id>/release/`) are
covered too, with release steps: an update is `release setup`, `release plan`,
`release approve`; a listed pin unpacked but not approved stays `up-to-date` with a
`release approve` step; a revoked one names `release remove` (fix round R5,
2026-11-28). No desktop Updates view exists yet.

### 3.4 Intake criteria (before evaluation starts)

- Official upstream repository (not a fork or mirror), with a licence file and SPDX
  identifier; a licence that allows redistribution of links and local install.
- A release in the last 12 months, or a stable final release with no open security
  issues.
- Ships no game assets, ROMs or keys; "bring your own file" projects publish the hashes
  they accept.
- Not a revival or bypass for a publisher's online service; not on the anti-cheat
  policy list; no paywall, licence key or unlock fields.
- Windows build; macOS noted where it exists.

---

## 4. Vetting pipeline

### 4.1 What nosblox checks mechanically (facts anyone can reproduce)

1. Pin and hash match against the official source URL; new hash = new consent.
2. Official-source check: the URL is on the project's own release host.
3. Licence and notices present; repository and commit provenance.
4. Capability report (built: imports, network calls, declared runtime downloads).
5. Signature facts, when present: "signed by X" (new work, about 1-3 days).
   Status (HX16 with TV12, 2026-11-19): built in core and `inspect`, fixture-tested on
   Windows only, not yet in the desktop (verification-and-tips.md 2.1.1, ADR 0015).
   Authenticode: Windows says whether it accepted a PE file's embedded signature,
   offline, and names the signer only then; revocation and catalog signatures are not
   checked. Ports: whether the pinned commit carries a signature header, never checked
   against a key (no manifest pins one); tags are not looked up (no tag field). A fact
   changes no level, approval or blocklist result.
6. Build provenance attestation, only where the upstream publishes one (new dependency
   and ADR; about 1-2 weeks; few projects publish them today).
7. Rebuilt-and-matched, only for ports nosblox itself builds.
8. Local blocklist before install, replay and every launch.

### 4.2 What a person reviews (Emma, as the first and only default curator)

Upstream identity; maintainer signals (OpenSSF Scorecard snapshot, repo age, release
cadence, contributors, signed tags); the install and build scripts and the diff since
the last reviewed version; whether the capability report matches the project's purpose;
licence fit. Output: a dated review record per artifact hash. A revocation is a record
with a reason; it blocks install and launch and leaves uninstall working.

Estimated cost (estimate, not sourced): 30 minutes to 2 hours per new version. This
caps the hub at tens of entries, which is the right size for a hand-curated list.

### 4.3 What nosblox never claims

Never "safe", "secure", "malware-free", "virus-free", "clean", "trusted", "certified",
"guaranteed" or "sandboxed". No check, signature, scan or review is presented as proof
that code is harmless. A curator record never overrides the player's per-hash consent
or the local blocklist.

### 4.4 Badge wording (name the check, not the conclusion)

| Badge | Hover text |
|---|---|
| Hash pinned | This file's SHA-256 matches the one recorded from <source> on <date>. |
| Official source | Downloaded from the project's own release page. |
| Build provenance | A signed attestation says <workflow> in <repo> built this at <commit>. It says how it was built, not whether it is harmless. |
| Rebuilt and matched | Rebuilt from <commit> on <date> with identical bytes. |
| Signed by <signer> | Windows accepted this file's embedded signature on this PC, offline; revocation was not checked. It says who signed the file, not what it does. Shown for `signed-valid` only; other results are listed in the checks panel as their fact text (verification-and-tips.md 2.1.1). |
| Commit signature present | The pinned commit carries a signature that nosblox did not check: no key is pinned. |
| Capabilities: network · runs programs · downloads at run time | Neutral disclosure. |
| Reviewed by <curator>, <date> | A person read the scripts and capability report for this exact file. An opinion, not a guarantee. |
| Not reviewed | Default; shown plainly. |
| Revoked: <reason> | Blocks install and launch; uninstall still works. |

The honesty line ("These checks show where a file came from and what it can do. They
are not a promise that it is safe.") appears once, in the checks panel, with a "How
checks work" page. It replaces the four scattered repeats today.

---

## 5. Plug-and-play flows

1. **First run.** Detect games (Steam, Microsoft Store; later GOG and Epic manifests,
   read-only) and show "Found 3 games: Confirm / Change". No terminal, no paths typed.
2. **Discover → item → Set up.** One button. The item page shows what you need (e.g.
   "your own N64 file") and the checks panel.
3. **One consent screen** per new hash (D10): what will download (file name, size,
   official source), what changes on the PC (from the plan), what nosblox checked, the
   capability disclosures. One "Agree and set up" button; "Details" opens the full plan.
4. **Bring your own file.** The player picks a file or nosblox finds it in a known
   location; it is hashed locally against the project's list; the project's own
   extractor runs locally. The file never leaves the PC.
   *Built (HX10, CLI and core only, tested on Windows with synthetic files):* the
   player gives the path; `nosblox user-file check | status | forget` compare size
   first, then a streamed SHA-256, with the entry's `user_files` list; a match writes
   one user-only record under the data root (the only place the path is kept: a session
   plan carries the `{user-file:<id>}` placeholder and the host resolves it right before
   start), and `userfiles::verified_path` re-checks it before use. `release plan`,
   `release status` and Play planning use a check that never hashes or rewrites the
   record. `user-file check` needs a listed entry (merged 2026-11-28, fix round R1-R3). *Not built:* finding the file in
   a known location (no location list exists, and scanning a player's disk needs its
   own decision), the project's own extractor (D6b) and the desktop surface.
5. **Dependencies.** Tools (SKSE, Address Library) appear as steps in the same flow.
   Where Nexus is the only source, the flow opens the official page, the
   download-folder watcher picks the file up and checks it against the pin. This stays
   a guided manual step; nosblox never scrapes Nexus or uses a key.
6. **Play.** One click for an approved, unchanged hash. A game update shows "Skyrim
   updated; SkyCraft needs a matching SKSE" with the fix as a button, not a blocked
   launch with a code.
7. **Updates.** An "Updates" list; each update goes back through review and one consent
   screen.
8. **Uninstall and reset.** "Remove" restores exactly (existing engine) and says what
   it restored. "Reset game to clean" for the whole game.
9. **Repair.** Interrupted transactions are detected at start-up and repaired with one
   prompt in the app; no terminal.
10. **Play together.** A friend row shows who owns the same entry; "Invite" sends the
    entry's address, invite code or room code over the existing private signaling.
    nosblox never carries game traffic.
11. **Toolchains (BO2Rust).** Prefer pinned prebuilt releases (D5); building from
    source stays an advanced path behind gate 4.

**Still behind explicit consent:** each new hash (install and first launch), every
download, every game write, deleting external state (e.g. `LOCALAPPDATA/SkyCraft`),
tips, following an extra curator, and anything that touches a system setting (e.g.
registering a `nosblox://` link handler).

---

## 6. Design direction

### 6.1 Information architecture

- **Home**: jump back in, picks for your games, friends online.
- **My games**: detected games and installed entries, one tile each, with state
  (ready, update to review, needs your file).
- **Discover**: the curated catalog by kind (Mods, Rebuilt classics, Play together,
  Tools), search and filters by check.
- **Play together**: friends, invites, sessions.
- **Profile and settings**: identity, relays, tips, privacy; advanced items (relays,
  npub) under "Advanced".

### 6.2 Three directions (see the canvas)

- **A · Arcade Shelf** (recommended). Game-first and cinematic: dark graphite ground,
  one periwinkle accent, Space Grotesk headings over Inter body, left rail, large cover
  shelves, a hero "Jump back in" card with one Play button, item pages with a banner,
  three numbered setup steps and a "What nosblox checked" panel. Fits a launcher people
  open to play; closest to Steam, Playnite and Heroic, which users rate well.
- **B · Open Catalog.** Search-first and light: white surfaces, teal accent, Inter,
  top tabs, filter column (type, checks passed, works on), list rows with check chips,
  tabbed item page (Overview, Checks, Versions, Changes on your PC). Best for browsing
  many entries; feels like a store, and the catalog will be small at first.
- **C · Guided Companion.** One task at a time and calm: soft blue-grey ground,
  Manrope, large type, "What do you want to do?" with three big choices (Play, Try
  something new, Play with a friend), and a stepper setup with one consent screen.
  Lowest cognitive load; less room for a growing library.

**Recommendation:** A for the shell, navigation and library, with C's setup stepper and
single consent screen for every install. B's filter-by-check idea goes into A's
Discover page once the catalog has more than about 20 entries.

### 6.3 Visual language for A

- Tokens only, no hard-coded colours: ground `#0D0F13`, rail `#12151B`, surface
  `#151920`/`#1A1F2B`, line `#252B38`, text `#E9ECF2`/`#B4BCCB`/`#8E98AA`, accent
  `#8B9BFF`, positive `#9FE3C4`, notice `#F2C879`. A light theme with the same roles.
- Type: Space Grotesk 600-700 for titles only; Inter 400-600 for everything else; body
  15-16 px, never below 13 px.
- One primary button per screen; 44 px minimum targets; covers come from each project's
  own artwork under its licence, or a neutral placeholder; never game publishers' logos.
- Copy: plain words ("Set up", "Your game file", "Changes on your PC"); jargon (SKSE,
  npub, relay) only on Advanced or detail views.

---

## 7. Phases (after D1-D5)

1. **UI shell**: direction A, tokens, IA, generic data-driven item page and setup flow,
   for the two existing entries. No scope change needed.
2. **Catalog v1**: schema v2 with entry kinds, `registry/catalog/`, first three picks
   (OpenTTD, OpenRCT2, OpenMW), bring-your-own-file check, pinned-release execution.
   Needs D2-D6 and gate-1 approval of each pin.
3. **Curator records**: review and revocation records signed by Emma's npub over Nostr
   (D7), Updates view, signature facts.
4. **Later**: build provenance verification where upstreams publish it, more picks,
   crossplay add-ons (Anchor, Archipelago), GOG/Epic detection.

---

## 8. Proposed backlog rows

`docs/backlog.md` was being edited by the coordinator's lab work when this draft was
written, so these rows are listed here for the coordinator to add. Status for all:
`proposed` (not approved). That was the status when this draft was written; the rows
were added to docs/backlog.md, which holds their current status.

| ID | Criterion | Depends on | Status |
|---|---|---|---|
| HX1 | Emma chooses a visual direction (D1) | this draft | proposed |
| HX2 | Emma decides D2-D6 scope changes; AGENTS.md and architecture.md updated to match (fold in M5) | HX1 | proposed |
| HX3 | Design tokens and theme (light and dark) for the chosen direction; no hard-coded colours | HX1 | proposed |
| HX4 | New shell and IA: Home, My games, Discover, Play together, Profile | HX3 | proposed |
| HX5 | Generic data-driven item page and setup stepper with one consent screen, for SkyCraft and BO2Rust | HX4 | proposed |
| HX6 | In-app repair prompt at start-up (no terminal) | HX5 | proposed |
| HX7 | Guided game-update fix ("needs a matching SKSE") instead of a blocked launch | HX5 | proposed |
| HX8 | Manifest schema v2 with entry kinds; ADR | HX2 | proposed |
| HX9 | `registry/catalog/` curated list with lifecycle states and review records | HX8 | proposed |
| HX10 | Bring-your-own-file check: local hash against the project's list; never leaves the PC | HX8, D6 | proposed |
| HX11 | `execution: pinned-release` under the ports supervisor; ports-m4 amendment | HX8, D5 | proposed |
| HX12 | First picks pinned and listed: OpenTTD, OpenRCT2, OpenMW (each pin is a gate-1 approval) | HX9-HX11 | proposed |
| HX13 | Badge set and "How checks work" page per section 4.4 | HX5 | proposed |
| HX14 | Updates view; every update goes through review and consent | HX9 | proposed |
| HX15 | Curator review and revocation records over Nostr (D7) | HX9, D7 | proposed |
| HX16 | Signature facts (Authenticode, signed tags) | HX9 | core and `inspect` built 2026-11-19 (4.1 item 5); desktop not built |

---

## 9. Unresolved

- Modrinth and Thunderstore API terms for a third-party client.
- Licences for Ship of Harkinian, Anchor, sm64coopdx and SpaghettiKart (GitHub shows
  none).
- Published ROM hash lists for Zelda64Recomp and Dusklight.
- Whether an unpackaged game can run in a Windows AppContainer.
- OpenRA content legal basis (secondary source only).
- Whether D10's "no confirmation for an unchanged approved hash" matches Emma's reading
  of "explicit before install/launch".
