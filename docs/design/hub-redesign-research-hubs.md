# Mod hubs, managers and launchers: discovery, install and UX patterns

Research for nosblox. All sources checked 2026-11-16. Web reading only: nothing downloaded,
no sign-in, no API key, no Nexus scraping. Nothing was installed and the repo was not edited.

Source tags:
- **[P]** a primary page I fetched (official docs, README, changelog, terms).
- **[S]** a search-result snippet only. The page itself was not fetched.
- **[C]** a community post, forum thread or third-party guide. Shows what users report, not established fact.

UNRESOLVED means I could not confirm it from a source.

---

## 1. Per-tool findings

### 1.1 Vortex (Nexus Mods)

- **Discovery:** the Nexus website. Mod pages have a "Mod Manager Download" button that hands an `nxm://` link to the registered manager. A Nexus community manager describes a dead "Slow Download" button as the `nxm` protocol not being registered with Windows. [C] https://forums.nexusmods.com/topic/10943243-download-button-not-working
- **Collections:** a collection is metadata only: the mod list, file conflict rules, game settings and load order. It contains no mod files. [S] https://nexusmods.com/news/14568 (preview post; its date is UNRESOLVED and it was pre-release). The curator builds a working setup locally and exports a meta file. [S] https://modding.wiki/en/nexusmods/collections/about
- **One-click install:** Premium users queue the whole collection, described as close to one click. Free users open each mod's page and click per file. Conflict rules apply to both. [S] modding.wiki above; Vortex 1.16.1 notes [S] https://newreleases.io/project/github/Nexus-Mods/Vortex/release/v1.16.1
- **Deployment:** mods live in a staging folder and are deployed into the game by hardlink (the default), symlink or "move" (experimental). Vortex picks the method per game and advises against changing it. Hardlinks need the same NTFS volume. [S] from an unofficial mirror of the Nexus wiki "Deployment Methods" page (the official wiki returned 403). The symlink game list on that mirror looked garbled, so I don't use it.
- **Purge/rollback:** purge removes every link Vortex deployed. Users report that files Vortex did not create (for example tool output) stay in the game folder unless deleted by hand. [S] https://github.com/Nexus-Mods/Vortex/wiki/MODDINGWIKI-Users-FAQ and [C] https://forums.nexusmods.com/topic/13009509-vortex-does-a-atrocious-job-of-deleting-files
- **Load order:** Bethesda games use LOOT-style sorting (see 1.13). Other details are UNRESOLVED (the Vortex docs returned 403).
- **Profiles, updates, first-run game detection:** Vortex has profiles and per-game auto-detection, but the official pages returned 403, so the exact behaviour is UNRESOLVED.
- **Download caps:** free accounts 1.5 MB/s with an ad blocker, 3 MB/s without. Premium is uncapped. [S] Nexus help article https://help.nexusmods.com/article/92-about-trainers (the snippet's URL slug does not match its topic)
- **Strategy:** on 2026-01-14 Nexus stopped work on the cross-platform Nexus Mods App and moved back to Vortex, because building every feature twice meant "competing with ourselves". Lessons about data structure and collections are meant to reach Vortex. [P] https://www.gamingonlinux.com/2026/01/nexus-mods-retire-their-in-development-cross-platform-app-to-focus-back-on-vortex . Planned SteamOS support for Vortex: [S] https://frvr.com/blog/nexus-mods-windows-only-mod-manager-will-support-steamos-in-the-future-for-steam-deck-steam-machine-and-more/
- **What users report:** conflict resolution and load-order editing are hard to understand. Users call the UX obtuse and less transparent than MO2. Defenders say it suits beginners better. [C] https://forums.nexusmods.com/topic/13273527-vortex-is-one-of-the-most-obtuse-pieces-of-software-ive-ever-used ; https://forums.nexusmods.com/topic/7658153-vortex-is-bad-sorry-nexus/page/2 (2018-2023 threads)

### 1.2 Mod Organizer 2

- **What it is:** a GPL-3.0 community-maintained manager for "mod collections of arbitrary size". It is Windows-oriented, and usvfs is a component. [P] https://github.com/ModOrganizer2/modorganizer
- **VFS instead of deploy:** MO2 never writes to the game's data folder. A hooked virtual file system merges mod folders into the game's view, but only for programs started through MO2 and only while MO2 runs. Changing the order is instant because nothing is copied. A global "Overwrite" folder catches files that tools generate. [C] https://stepmodifications.org/wiki/Guide:Mod_Organizer ; https://forums.lutris.net/t/mod-organizer-2-how-can-i-browse-windows-files-the-vfs/13146
- **Profiles:** one folder per profile (modlist.txt, loadorder.txt), switched instantly. [C] Step guide above
- **Rollback:** the game folder is never touched, so disabling the profile is the rollback. The Overwrite folder is shared by all profiles and needs manual cleanup. [C]
- **Weaknesses:** tools must be launched through MO2. Many loose files add overhead. Beginners find it harder than Vortex. [C]
- **Relevance:** this is the VFS approach nosblox explicitly excludes. Borrow its *UX* (instant profile switch, visible conflict view, nothing outside the managed folder), not its mechanism.

### 1.3 Thunderstore + r2modman / Gale

- **Discovery:** each community (game) has its own site at thunderstore.io/c/<game>. Packages are named `Author-Name-Version`. [S] Thunderstore package pages
- **API:** `/api/v1/package/` lists all active packages; `/api/v1/package/{uuid}/` returns one. Swagger docs are at `/api/docs/`. The server is AGPL-3.0. [P] https://github.com/thunderstore-io/Thunderstore . Community-scoped index: `/c/<community>/api/v1/package/` [S] https://docs.rs/libthermite/0.2.0/src/thermite/api.rs.html
- **API terms for third-party clients:** UNRESOLVED. The README states no terms, `/terms-of-service/` returned 404, and `/api/docs/` sits behind a login page. Many third-party managers (r2modman, Gale, r2mod_cli, libthermite) use the API openly.
- **One-click:** the site's "Install with Mod Manager" button opens a `ror2mm://` link in r2modman. [S] https://tangled.org/tjh.dev/nixpkgs/commits/cbqn-ffi ; r2mod_cli changelog [S] https://github.com/Foldex/r2mod_cli
- **Dependencies:** installs from the Online tab offer "Download with dependencies". Dependencies can be disabled without removing the mod that needs them. [S] https://risk-of-thunder.github.io/R2Wiki/Playing/Getting-Started ; r2modman release notes [S]
- **Profiles and sharing:** fast profile switching, and a profile can be exported *as a code* that a friend imports ("Import → From code"). [P] https://github.com/ebkr/r2modmanPlus ; [S] R2Wiki above. Whether importing a code pulls in all dependencies is UNRESOLVED.
- **Updates:** a view of outdated mods with update buttons. The manager updates itself and installs the update on exit. [P] r2modmanPlus README
- **Gale:** a Thunderstore manager built with Svelte and Tauri (the same stack family as nosblox). It supports 150+ games and offers profile sync, a config editor, modpack export and a small footprint. It credits r2modman's author for the original manager. [P] https://github.com/Kesomannen/gale

### 1.4 CurseForge app (Overwolf)

- **Features:** browse and install mods and modpacks in one click, modded profiles, auto-updates, modpack import/export. [S] https://flathub.org/el/apps/com.overwolf.curseforge
- **What users report:** on Windows the app depended on Overwolf (from a 2020-era review), shows ads (a subscription removes them), uses a lot of RAM/CPU, and modpack verification waits are long. [C] https://alternativeto.net/software/curseforge/about ; Trustpilot pages ; https://redlib.ssps.io/r/feedthebeast/comments/1byw5xx/is_the_curseforge_app_really_that_bad . The current Overwolf dependency is UNRESOLVED.
- **API access:** a key is issued per application after Overwolf reviews it. The review weighs the effect on author earnings, server/CDN load and author consent. [P] https://support.curseforge.com/en/support/solutions/articles/9000208346-about-the-curseforge-api-and-how-to-apply-for-a-key
- **API terms (important for a hub):** [P] https://support.curseforge.com/en/support/solutions/articles/9000207405-curse-forge-3rd-party-api-terms-and-conditions
  - **No saving or caching** of any data obtained through the API.
  - **No product that competes** with CurseForge or the Platform.
  - The key is secret and non-transferable. A separate paid licence may be needed beyond a usage quota. No proxy or VPN concealment.
- **Distribution toggle:** authors can turn third-party distribution off per project (License tab). Off means third-party clients cannot get the project at all. The default for existing projects was on. Third-party downloads do not count toward author rewards. [P] https://support.curseforge.com/support/solutions/articles/9000207877 (modified 2024-10-31)
- **Scraping stance:** Overwolf publicly opposes scraping and unauthorized API use. [S] https://medium.com/overwolf/our-stance-on-scraping-curseforge-19f4559a322a

### 1.5 Modrinth app + platform

- **App:** open source, beta, for Windows, macOS and Linux. Instances, import from other launchers, one-click install/update/uninstall, build and share modpacks, a skin selector. [P] https://modrinth.com/app
- **Redesign:** 0.9.0 (2024-12-24) matched the app to the website: a contextual sidebar, reorganised settings, Quick Instances, reworked discovery, last-played and total playtime on Home, and install-progress feedback in the Library. [P] https://modrinth.com/news/changelog/app/0.9.0 . A later "Play" page replaced Home and Library in 0.18.0 [S] https://newreleases.io/project/github/modrinth/code/release/v0.18.0 (release date UNRESOLVED). Shared instances and install-status filters in 0.23.0 [S] (the snippet's date is UNRESOLVED).
- **API:** reads need no token. Writes and private data need a PAT or OAuth. A **unique identifying User-Agent is required**; generic library agents may be blocked. 300 requests/min per IP. Deprecated versions return 410. [P] https://docs.modrinth.com/api/
- **Terms tension:** the ToS grants API users a limited, revocable licence to use content through their own services. The same ToS bars robots and automatic devices, limits site use to personal, non-commercial use, and bars AI training on content. [P] https://modrinth.com/legal/terms . How the licence and the robot ban fit together is UNRESOLVED; ask Modrinth before building on it.
- **Moderation:** human moderators review every submitted project against the Rules and ToS. The stated target is 24-48 h (72-96 h for modpacks), but waits often run 2-4 weeks. An in-house scanner flags suspicious code, which then needs manual review by a technical moderator. [P] https://support.modrinth.com/en/articles/8793355-modrinth-content-rules . Modrinth said in July 2025 that some reviews took weeks. [S] https://modrinth.com/news/article/creator-updates-july-2025
- **Lesson from the 2024 malware incident:** "Windows Borderless" was approved with a clean first file on 2024-04-30. Malicious *later versions* (a webhook, then credential and token stealers) followed on 2024-05-02 to 05-06. A user report exposed it; about 372 IPs downloaded it. Modrinth announced a malware-hash API for launchers, pattern-detection research and an open-source scanner for users. [P] https://modrinth.com/news/article/windows-borderless-malware-disclosure . **Takeaway: approving the first version says nothing about updates. Every new file needs its own check.** (This matches nosblox's rule that new hashes need new approval.)

### 1.6 Steam Workshop

- **Model:** subscribe in the Steam client, which downloads and keeps items updated. Games read subscriptions through ISteamUGC. In the "Curated" model the developer approves items, voting helps, and paid items carry agreements. [P] https://partner.steamgames.com/doc/features/workshop
- **Collections:** UNRESOLVED from primary sources (the partner page doesn't cover them).
- **Third-party download:** not documented by Valve. Community reports say SteamCMD `workshop_download_item` works anonymously for some free items, while others need a logged-in account that owns the app. [C] https://steamdb.com/en/tools/steam-workshop-downloader ; https://steamcommunity.com/discussions/forum/1/5544461758366082860 . This would need sign-in, which is gated for nosblox.
- **UX strength:** zero steps. You subscribe and it just appears and updates. Weakness: no load-order control and no rollback to an earlier item version (UNRESOLVED from primary sources).

### 1.7 Heroic Games Launcher

- Open-source launcher for Epic (Legendary), GOG (gogdl) and Amazon (Nile). Login, install, update, repair, move, import, sideload. Wine/Proton download on Linux, ProtonDB/Deck badges, cloud saves, themes, categories, a download queue. [P] https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher
- 2.17.0 (May 2025) redesigned the game page. Commenters were split (fonts, three tabs). 2.17.1/2.17.2 fixed the responsive layout. [S] https://gamingonlinux.com/2025/05/heroic-launcher-for-epic-gog-amazon-games-on-linux-steamos-v2-17-released
- 2.21.0 (article 2026-04-22) added a fullscreen console mode for launching installed games only: no settings, no installs. [P] https://steamdeckhq.com/news/heroic-launcher-adds-fullscreen-console-mode/ . **Conflict:** Playnite's comparison table says Heroic has no fullscreen mode [P] https://api.playnite.link/docs/manual/gettingStarted/comparisonWithOtherSoftware.html . That table probably predates 2.21; I have not checked its date.
- Users often praise it as simple and elegant. [C] TechPowerUp forum review

### 1.8 Lutris (install scripts)

- Installers are YAML: `files` (URLs; `N/A:` means prompt the user to locate a file they own; `$STEAM:appid:path`), plus ordered `installer` steps: `extract`, `move` (never overwrites), `merge`/`copy`, `execute`, `write_config`/`write_json`, `chmodx`, and `task` (`wineexec`, `winetricks`, `set_regedit`), with `input_menu` and `insert-disc` prompts. Variables include `$GAMEDIR` and `$CACHE`. A `lutris:` URL starts a published installer. [P] https://github.com/lutris/lutris/blob/master/docs/installers.rst
- **The document does not cover checksums or file verification.** Its `execute` step allows arbitrary shell commands. That is the opposite of nosblox's closed vocabulary and hash pins (an anti-pattern for us; the declarative shape is still useful).

### 1.9 Playnite

- Open-source unified library for Steam, Epic, GOG, Battle.net, Ubisoft and more through library plugins. It shows uninstalled games too, and pulls IGDB metadata (covers, descriptions). [P] https://playnite.link/
- Desktop *and* fullscreen controller mode, both free. It is the most themeable (layouts can be fully redesigned) and has the largest plugin/script ecosystem. [P] Playnite comparison page above

### 1.10 Bottles

- Manages Wine prefixes ("bottles") with runners. [P] https://docs.usebottles.com/ (the landing page only)
- Gaming/Software/Custom environments are presets (the Gaming preset includes DXVK, VKD3D, gamemode, esync). There is a community dependency installer, an experimental installers database, and **versioning "states" (snapshots of a bottle you can restore)**, stable since 2021.12.14. Auto-snapshots can fill the disk. [S] https://linuxuprising.com/2021/12/bottles-wine-prefix-manager-released.html ; https://docs.usebottles.com/faq/why-bottles ; GamingOnLinux 2022 comments [C]

### 1.11 Others

- **Limo (Linux):** staging folder plus deployers (later in load order wins). **Files a mod would overwrite are backed up and restored on deactivation.** LOOT deployer, auto-tagging, simple backups, Nexus API update checks and downloads. Shipped as a Flatpak. [P] https://github.com/limo-app/limo
- **Wabbajack:** a `.wabbajack` file holds *instructions* (what to download, from where, how to transform), not assets. Gallery → download → read README → choose install and download paths → wait → README final steps. The install path cannot be the game folder, Program Files or another list's folder. The downloads folder can be shared between lists. [P] https://wiki.wabbajack.org/user_documentation/Installing%20a%20Modlist.html . Automatic Nexus downloads need Premium; otherwise it prompts manual downloads (very slow for big lists). It hashes existing archives to skip re-downloads. [C] https://keizaal.github.io/Keizaal/INSTALLATIONGUIDE.html and other list guides. Jackify is a Linux front end. [S]
- **Ship of Harkinian (a recompilation/port):** ships no copyrighted assets. The user picks their own ROM, checked by SHA-1 against `docs/supportedHashes.json` (or at ship.equipment). On first run it generates an `.o2r`/`.otr` asset archive with a "Processing" notice, then starts. Custom assets go as `.otr` files in `mods/`. The data folder is per-OS with a `SHIP_HOME` override, and the graphics backend can be switched in Settings. [P] https://github.com/HarbourMasters/Shipwright . **This is very close to the nosblox port flow: "bring your own file, verify hash, extract, play".**
- **EmuDeck:** one app installs and configures emulators, ES-DE and Steam ROM Manager (adds games to Steam as shortcuts). A BIOS Checker validates BIOS files, Quick Settings sets bezels, aspect ratios and shaders, Manage Emulators handles update/reset/uninstall, and Quick/Custom Reset rebuilds the setup. [P] https://emudeck.github.io/emudeck-application/windows/emudeck-application-101 . An Easy vs Custom install mode is described by guides [C] https://steamdeckhq.com/tips-and-guides/setting-up-emulation-with-emudeck/ (whether Easy mode defaults to the SD card is disputed).
- **RetroDECK:** a single Flatpak with everything, one folder tree (BIOS, ROMs, saves, states, shaders), a Configurator (BIOS validation, presets, compression), and a **one-click reset** of everything. [P] https://retrodeck.net/

### 1.12 Nexus Mods API policy (for any Nexus integration)

- Personal keys are only for testing or personal use. A public app must be registered (name, description, logo) and gets an SSO slug so users can add keys. Registration is not an endorsement, and users can revoke an app's key. Send the `Application-Name`/`Application-Version` headers. **Prohibited:** mass-fetching to rehost (scraping), storing user keys on your server, acting without the user starting it, personal keys in public apps, impersonation. Nexus may refuse any use at its discretion. [P] https://help.nexusmods.com/article/114-api-acceptable-use-policy
- The exact non-Premium download-link rules through the API (for example nxm key/expiry) are UNRESOLVED (the official docs returned 403).

### 1.13 LOOT (load-order engine used by managers)

- A community-maintained masterlist plus plugin content compute an order that satisfies dependencies. Cycles fail the sort, and missing requirements and incompatibilities are reported. **The result is shown as a pending change with Apply/Discard, and the last 3 orders are backed up.** If the newest masterlist revision is broken, it rolls back to the last good one. LOOT admits it can't place every plugin. [S] https://loot.readthedocs.io/en/latest/app/usage/main.html

---

## 2. Comparison grid (short)

| Tool | Discovery | One-click | Deps / order | Profiles | Updates | Rollback | API for 3rd parties |
|---|---|---|---|---|---|---|---|
| Vortex | Nexus site, collections | nxm://; full only for Premium | rules + LOOT | yes | yes (details UNRESOLVED) | purge (leaves unknown files) | registered app + user key |
| MO2 | Nexus site | nxm:// | drag order, conflict view | yes, instant | manual | game untouched (VFS) | n/a |
| r2modman/Gale | Thunderstore | ror2mm:// | auto deps | yes + share code | outdated list | disable/profile | open API, terms UNRESOLVED |
| CurseForge | in-app catalog | yes | yes | yes | auto | UNRESOLVED | key, no cache, no competitor |
| Modrinth app | in-app = website | yes | yes | instances | one-click | UNRESOLVED | open, UA required, ToS tension |
| Steam Workshop | Steam | subscribe | game-defined | no | automatic | no | none documented |
| Lutris | site installers | lutris: URL | script order | n/a | n/a | none documented | n/a |
| Bottles | built-in | dependency installer | n/a | per-bottle | n/a | **states/snapshots** | n/a |
| Limo | Nexus API | yes | LOOT | UNRESOLVED | update check | **backs up overwritten files** | Nexus |
| Wabbajack | gallery | modlist | baked in | per-list folder | new list version | separate folder | Nexus |
| SoH | GitHub release | n/a | n/a | n/a | manual | n/a | n/a |
| EmuDeck/RetroDECK | n/a | setup wizard | n/a | presets | managed | **one-click reset** | n/a |

---

## 3. Patterns worth adopting (fit with nosblox rules)

Fit key: **OK** fits current rules; **GATE** needs one of Emma's approvals; **CONFLICT** clashes with a standing rule and needs her decision.

1. **Pending-change preview with Apply/Discard** (LOOT). Show every write, overwrite and external state before install, as nosblox's `plan` already does. Make it a calm diff view, not a wall of text. **OK**
2. **Automatic backups of anything overwritten, restored on removal** (Limo, LOOT's 3 backups, Bottles states). nosblox already keeps pre-images. Show "Restore point saved" visibly. **OK**
3. **One-click "Reset to clean"** (RetroDECK, EmuDeck Quick Reset). Map it to uninstall and verify against the baseline. **OK**
4. **Profiles with an instant switch and a shareable code** (r2modman/Gale, MO2). A share code could be a signed Nostr event that lists manifest IDs and hashes, never mod bytes. **OK** (data only; never game bytes)
5. **Curated modlists as instructions, not bundles** (Wabbajack, Nexus collections). The list references pinned artifacts and hashes and never redistributes assets. **OK**; the files still come through approved acquisition.
6. **Bring-your-own-file with hash check and friendly progress** (Ship of Harkinian, Lutris `N/A:`, EmuDeck BIOS Checker). "Pick your file → we check it matches → ready". Fits the manual SKSE/Address Library acquisition. **OK**
7. **Per-version verification, not per-project** (Modrinth incident). A new hash needs a new review. nosblox already requires this; make it visible as a badge per version. **OK**. Wording must say "consent/checked", never "safe".
8. **Auto-detect games on first run, then confirm** (Heroic import, Playnite library plugins, Vortex). Show "We found Skyrim SE 1.6.x at …" with Confirm/Change. **OK** (bounded discovery already exists)
9. **Dependency resolution that tells you what it pulls in** (r2modman "Download with dependencies"; Vortex rules). Show one list ("This will also install SKSE 2.3.1 and Address Library") and one confirm. **OK**
10. **Outdated view with per-item and update-all buttons** (r2modman, Modrinth). Updates go through plan and approval again, because the hash changes. **OK**
11. **Status always visible:** install progress in the library tile, last played, play time (Modrinth 0.9.0, Steam). **OK**
12. **Website-like discovery inside the app** (Modrinth matches its site). The detail page has a hero, a one-line summary, a big Install/Play button, versions and a changelog. **OK** for local/curated manifests. A remote catalog is **CONFLICT** (AGENTS.md excludes a catalog/publishing service).
13. **Protocol handler for one-click from the web** (`nxm://`, `ror2mm://`, `lutris:`). A `nosblox://` link could open a plan screen. **GATE/CONFLICT**: registering a URL handler changes system state (gate 4?). Links must only *open a plan*, never install. Treat link input as untrusted.
14. **Easy vs Custom setup** (EmuDeck). Easy uses safe defaults; Custom exposes paths and options. **OK**
15. **Controller/fullscreen mode later** (Playnite, Heroic 2.21 console mode). Launch-only first, as Heroic did. **OK**, low priority.

## 4. Anti-patterns to avoid

- **Paywalled one-click** (Nexus Premium for collections and Wabbajack auto-downloads): free users click hundreds of times. A nosblox flow should not depend on a paid tier of a third party. Also, nosblox forbids payment/paywall fields.
- **Opaque deployment and purge** (Vortex): users can't see what's in the game folder, and purge leaves files it didn't create. nosblox's baseline inventory and exact restore are the fix. Surface them in the UI.
- **Hidden virtual state** (MO2 VFS only visible to child processes; global Overwrite folder). Excluded by rules anyway.
- **Arbitrary script steps** (Lutris `execute`, no checksums). Keep the closed vocabulary.
- **Heavy background agents, ads and resource use** (CurseForge/Overwolf complaints).
- **Approval treated as safety** (Modrinth approved a clean v1, then malicious updates shipped). Never show "verified safe".
- **Silent long review queues** (Modrinth 2-4 weeks, no queue position). If nosblox ever reviews anything, show status.
- **Two competing apps** (Nexus App vs Vortex: "competing with ourselves"). Keep one desktop surface.
- **Building on API terms you can't meet:** CurseForge forbids caching and competing products; Modrinth's ToS bans robots; Nexus bans scraping and server-stored keys. Any integration needs Emma's approval and a terms check first.
- **Redesigns that add tabs and odd fonts** (Heroic 2.17 game-page feedback). Keep the game page simple.

## 5. Visual design trends (sourced where possible)

- **Contextual left sidebar plus main content:** the Modrinth app sidebar changes per page (0.9.0) [P]. Steam's left game list is long-standing, but the libraryupdate page doesn't describe it (layout claim UNRESOLVED from primary sources).
- **Home = shelves:** Steam library Home has update alerts, Recent with a resume button, friends' activity and custom shelves. Dynamic collections fill from tags and filters. [P] https://store.steampowered.com/libraryupdate . Steam has used a hero image with the logo on game pages since the 2019 redesign. [S] https://pcgamer.com/new-steam-design-2019
- **Game detail page:** hero banner, then playtime/achievements, recent updates, friends, then community content at the bottom. [P] Steam libraryupdate; [S] PC Gamer
- **Consolidating Home and Library into "Play":** Modrinth 0.18.0. [S]
- **Library grid of cover art with metadata from IGDB:** Playnite. [P] Themes go as far as full layout redesigns. [P]
- **Fullscreen/console mode as a second shell:** Playnite (free), LaunchBox BigBox (premium), Heroic 2.21. [P]
- **Dark themes:** common in these apps, but I found no source that states it as a trend. UNRESOLVED (recall only).
- **Top tabs vs left rail:** no sourced comparison found. UNRESOLVED.

**Well-regarded modern launcher UIs (from user and press opinion):** Heroic ("simple, elegant, hit play" [C] TechPowerUp), Playnite (most customizable [C]), Steam library (polish, though some find it cluttered [C] https://maketecheasier.com/best-game-launchers-windows ), Modrinth app (redesigned to match the site [P]), Gale (described as intuitive and responsive, Tauri+Svelte [P]; that is a self-description). GOG Galaxy 2.0 is praised for unifying a library with friends, and criticised as heavier [C] https://tech-insider.org/gog-galaxy-vs-playnite-2026/ .

## 6. Open items (UNRESOLVED)

- Thunderstore API terms for third-party clients.
- Nexus API rules for non-Premium download links and nxm keys.
- Vortex official docs on profiles, updates and game detection (403).
- Steam Workshop collections, and any Valve policy on third-party download.
- Whether importing an r2modman profile code installs dependencies automatically.
- How Modrinth's API licence fits with its ToS robot ban.
- Release dates for Modrinth 0.18.0 and 0.23.0.
