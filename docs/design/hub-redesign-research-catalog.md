# nosblox catalog research: recompilations, decomp ports and crossplay

Date checked for every source below: **2026-11-16** (web reading only; no downloads,
sign-ins or API keys). GitHub facts come from the public REST API
(`api.github.com/repos/<owner>/<repo>` and `/releases/latest`) or the repo page.

## 0. Read this first

**Decisions for Emma (blocking any catalog work):**
1. **Scope.** AGENTS.md says: do not implement "additional stores/titles beyond Black Ops 2
   as a read-only content source", and port execution is limited to ports-m4.md
   (`execution: local-dev` manifests only). Every entry below is a new title and most
   would run a downloaded prebuilt binary. That needs Emma's scope change first.
2. **Gate 1.** Each release download is a separate artifact download (filename, official
   URL, size) needing Emma's go-ahead. Pins come only from measured artifacts; no hash in
   this file is a pin.

**Evidence rules used here:**
- GitHub `license: null` or `NOASSERTION` means the API did not detect a licence. It does
  not mean "unlicensed". Those rows say UNRESOLVED unless a licence file was read.
- "Last release" (date of `/releases/latest`) and "last push" (`pushed_at`) are reported
  separately. Several projects push often but have not cut a release in over a year.
- Hashes and file names quoted from READMEs reached me through a summarising fetch.
  Re-verify from the raw file before using any of them.
- Claims from mirrors, news or forums are marked **(secondary)**.
- Anything not confirmed is **UNRESOLVED**.

## 1. Legal landscape (what is sourced)

| Fact | Source |
|---|---|
| Nintendo (via a law firm) sent DMCA takedowns for the Super Mario 64 PC port executable and gameplay videos in May 2020. No confirmed GitHub takedown of the decomp source was found. | https://www.nintendolife.com/news/2020/05/nintendo_cracks_down_on_the_super_mario_64_pc_port ; https://techpowerup.com/266912/nintendo-takes-legal-action-against-unofficial-super-mario-64-pc-port (secondary) |
| re3 (GTA III / VC reverse engineering) GitHub repo returns **HTTP 451 Unavailable For Legal Reasons** today. | https://github.com/GTAmodding/re3 (fetched 2026-11-16) |
| Take-Two DMCA'd re3/reVC in 2021, sued after counter-notices; later dismissed/settled, terms unknown. Exact date UNRESOLVED. | https://www.pcgamer.com/take-two-dismisses-lawsuit-against-grand-theft-auto-modders ; https://www.gamesradar.com/gta-owner-settles-lawsuit-against-creators-of-vice-city-reverse-engineering-project-before-case-reaches-court (secondary; article bodies not readable) |
| Activision sent a cease-and-desist to X Labs (fan CoD clients). Plutonium announced ownership verification on 2023-05-24. | https://www.ggrecon.com/articles/call-of-duty-modded-clients-are-blocking-pirates-to-avoid-activisions-dmca-hammer (secondary, 2023-05-26) |
| RSDKv5 decomp licence bans commercial use and forbids distributing game assets. | https://raw.githubusercontent.com/RSDKModding/RSDKv5-Decompilation/master/LICENSE.md |
| Every recomp/decomp port read here says its releases contain no game assets and the user must supply their own copy. | per-project rows below |

**Pattern:** "Bring your own ROM/disc" projects that ship no assets have survived (SoH, 2S2H,
Zelda64Recomp, Dusklight, OpenGOAL). PC-game reimplementations from publishers that litigate
(re3) were removed. Nothing here is legal advice; court outcomes for decomp ports are
UNRESOLVED (no ruling found).

**nosblox rule that follows:** never host, mirror, cache-share or download ROMs, ISOs or
extracted assets. Only: detect a file the user points to, hash it locally, compare against
the project's published hash list, run the project's own extractor locally, write output
only to the user's data folder.

## 2. Recompilations and decomp ports

Columns: licence | last release (date) | last push | Win / macOS release assets | what the user supplies | automation a launcher could do.

### 2.1 N64Recomp family

| Project | Licence | Last release | Last push | Win / mac | User supplies | Automatable |
|---|---|---|---|---|---|---|
| N64Recomp (tool) `N64Recomp/N64Recomp` | MIT | n/a (tool) | 2026-11-03 | build tool | n/a | Not a game; nothing for users to run |
| Zelda64Recomp (Majora's Mask) `Zelda64Recomp/Zelda64Recomp` | GPL-3.0 | v1.2.2 (2025-08-27) | 2026-09-25 | Windows zip, macOS zip | US N64 MM ROM only; selected in the app's menu; no separate extraction step; README states no hash method | Download zip; user picks ROM in-app (or launcher verifies hash, hash list UNRESOLVED); mods via in-app installer (Thunderstore manual zips) |
| Starfox64Recomp `sonicdcer/Starfox64Recomp` | GPL-3.0 | 1.0.3 (2025-12-30) | 2026-08-11 | Windows zip, macOS zip | ROM (version UNRESOLVED; README not read) | As Zelda64Recomp |
| MarioKart64Recomp `sonicdcer/MarioKart64Recomp` | GPL-3.0 | v0.9.2 (2026-02-13), pre-1.0 | 2026-11-12 | Windows zip, macOS zip | ROM (version UNRESOLVED) | As Zelda64Recomp |
| Dr. Mario 64 recomp `theboy181/drmario64_recomp_plus` | UNRESOLVED | 1.0.0 (secondary) | UNRESOLVED | UNRESOLVED | US ROM (secondary) | UNRESOLVED |
| Others listed by aggregators (Quest 64, Snowboard Kids 2, Harvest Moon 64, Bomberman 64, Blast Corps) | UNRESOLVED | UNRESOLVED | | | | aggregator self-describes as AI-generated and behind: https://heldgames.com/guides/n64-recompiled-games-list |

Sources: https://api.github.com/repos/N64Recomp/N64Recomp ; https://github.com/N64Recomp/N64Recomp ;
https://api.github.com/repos/Zelda64Recomp/Zelda64Recomp (+ /releases/latest) ; https://github.com/Zelda64Recomp/Zelda64Recomp ;
https://api.github.com/repos/sonicdcer/Starfox64Recomp (+ /releases/latest) ;
https://api.github.com/repos/sonicdcer/MarioKart64Recomp (+ /releases/latest) ;
https://newreleases.io/project/github/theboy181/drmario64_recomp_plus/release/1.0.0 (secondary).

Network: none of these has online play documented. Category: **single-player recompilation**.

### 2.2 Harbour Masters (libultraship) decomp ports

| Project | Licence | Last release | Last push | Win / mac | User supplies | Automatable |
|---|---|---|---|---|---|---|
| Ship of Harkinian (OoT) `HarbourMasters/Shipwright` | **UNRESOLVED** (API null; `LICENSE` at develop branch 404) | 9.3.1 "Dewey Bravo" (2026-10-18) | 2026-11-16 | Win64 zip, Mac zip | Own OoT ROM; supported SHA-1 list in repo `docs/supportedHashes.json`; checker at ship.equipment; app extracts assets into an `.o2r`/`.otr` archive on first run | **High:** verify ROM SHA-1 against the repo's own list, place ROM, let app generate archive, `SHIP_HOME` env var sets data dir (Linux doc) |
| 2 Ship 2 Harkinian (MM) `2ship2harkinian/2ship2harkinian` (redirected from HarbourMasters) | CC0-1.0 per API (licence file not read) | 5.0.1 (2026-08-25) | 2026-11-03 | Win64 zip, Mac zip | Own MM ROM (details UNRESOLVED; README not read) | Likely same as SoH; UNRESOLVED |
| Starship (Star Fox 64) `HarbourMasters/Starship` | CC0-1.0 per API | v2.0.0 (2025-05-25) | 2026-09-15 | Windows zip; **no macOS asset** in latest release | ROM (UNRESOLVED) | Windows only for now |
| SpaghettiKart (MK64) `HarbourMasters/SpaghettiKart` | **UNRESOLVED** (API null; README states none) | 1.0.0 (2026-02-25) | 2026-10-22 | Windows zip, mac arm64 + intel zips | US `.z64` ROM only; README gives a SHA-1 (re-verify from raw README); `Spaghettify.exe` asks for ROM and generates `mk64.o2r` | High: verify SHA-1, byte-order check (.n64 → .z64 conversion is the project's step), run extractor |

Sources: https://api.github.com/repos/HarbourMasters/Shipwright (+ /releases/latest) ; https://github.com/HarbourMasters/Shipwright ;
https://github.com/HarbourMasters/Shipwright/releases ; https://api.github.com/repos/HarbourMasters/2ship2harkinian (+ /releases/latest) ;
https://api.github.com/repos/HarbourMasters/Starship (+ /releases/latest) ; https://api.github.com/repos/HarbourMasters/SpaghettiKart (+ /releases/latest) ;
https://github.com/HarbourMasters/SpaghettiKart.

**Anchor (SoH online co-op):** shipped in SoH 9.2.0 and extended in 9.3.0 (release notes).
Separate repo `garrettjoecox/anchor` (licence UNRESOLVED; last push 2026-11-15): client/server;
the server relays session state (flags, item gives, save state on join) between players;
public server at `anchor.hm64.org:43383`; self-hosting via Go or Docker. Not multiworld; all
players need the same randomizer seed. Source: https://github.com/garrettjoecox/anchor ;
https://api.github.com/repos/garrettjoecox/anchor.

### 2.3 Super Mario 64 family

| Project | Licence | Last release | Last push | Win / mac | User supplies | Notes |
|---|---|---|---|---|---|---|
| sm64ex `sm64pc/sm64ex` | UNRESOLVED | none checked | 2024-12-17 | build only (UNRESOLVED) | ROM, build from source | Stale |
| Render96ex `Render96/Render96ex` | UNRESOLVED | UNRESOLVED | 2026-07-16 | UNRESOLVED | ROM | Fork of sm64-port |
| sm64coopdx `coop-deluxe/sm64coopdx` | **UNRESOLVED** (no licence file seen) | v1.5.1 (2026-06-01) | 2026-11-14 | Windows zip, macOS ARM + Intel zips | Own SM64 ROM; repo ships SHA-1 files for US/JP/EU/SH and `extract_assets.py`. First-run ROM copy to a data folder is described only by a third-party launcher doc **(secondary)** | Lua mods |

sm64coopdx networking **(secondary)**: CLI options `--server <port>`, `--client <ip> <port>`,
`--coopnet <password>` (CoopNet = the project's own lobby/relay service; whether it relays
game traffic is UNRESOLVED). Source: https://mintlify.wiki/retired64/sm64coopdx_launcher/development/game-launch-pipeline (third-party launcher doc).

**Legal:** SM64 is the one family here with a documented Nintendo takedown campaign (2020,
section 1). Highest risk of the Nintendo entries.

Sources: https://api.github.com/repos/sm64pc/sm64ex ; https://api.github.com/repos/Render96/Render96ex ;
https://api.github.com/repos/coop-deluxe/sm64coopdx (+ /releases/latest) ; https://github.com/coop-deluxe/sm64coopdx ;
https://raw.githubusercontent.com/coop-deluxe/sm64coopdx/main/README.md.

### 2.4 Other console decomp / recomp ports

| Project | Licence | Last release | Last push | Win / mac | User supplies | Automatable |
|---|---|---|---|---|---|---|
| Perfect Dark port `perfect-dark-pc-port/perfect_dark` (redirected from fgsfdsfgs) | MIT | rolling `ci-dev-build` tag | 2026-10-27 | Windows x86/x64 CI builds; **no macOS download listed** (macOS is "supported" for building) | ROM in `data/` named `pd.ntsc-final.z64` (US V1.1); README gives MD5 values (re-verify); PAL/JPN need separate executables | High on Windows: verify MD5, copy ROM to the expected name. Netplay is a separate experimental `port-net` build (secondary: early-2025 desyncs) |
| OpenGOAL (Jak 1-3) `open-goal/jak-project` | ISC | jak-project v0.3.9 (2026-10-15); launcher v2.11.2 (2026-10-09) | 2026-11-14 | jak-project: windows zip, macOS arm + intel tar.gz; launcher: msi, dmg | ISO the user makes from their own retail PS2 disc (no demos/early builds) | Medium: ISO is user-made; the project's own tool decompiles/extracts from it. Docs say Intel Macs + Rosetta on Apple Silicon; release now has macOS arm assets (docs vs assets conflict, UNRESOLVED) |
| Dusklight (Twilight Princess; formerly Dusk) `TwilitRealm/dusklight` | CC0-1.0 per API | v2.0.3 (2026-09-30) | 2026-10-26 | win32 x86_64 + arm64 zips, macOS arm64 + x86_64 zips | User's own disc dump (.iso or .rvz, per Dolphin's ripping guide); all commercial discs except Korean Wii; hash check not documented | Medium-high: accept user ISO/RVZ path, compare against published hashes if any (UNRESOLVED) |
| UnleashedRecomp (Sonic Unleashed, X360) `hedge-dev/UnleashedRecomp` | GPL-3.0 | v1.0.3 (2025-04-03) | 2026-11-15 | Windows zip, Flatpak; **no macOS** (not on roadmap) | Xbox 360 dump (US/EU) + title update, DLC optional; own installer runs integrity checks and rejects modified files | Low-medium: dumping needs Xbox hardware; installer does verification itself. Windows only |
| XenonRecomp (tool) `hedge-dev/XenonRecomp` | MIT | n/a | 2025-08-04 | tool | n/a | Not user-facing |
| Sonic Mania decomp `RSDKModding/Sonic-Mania-Decompilation` + RSDKv5 `RSDKModding/RSDKv5-Decompilation` | Custom non-commercial (RSDKv5 LICENSE.md read; Mania licence file not read) | **no prebuilt releases** (build from source) | RSDKv5 2026-11-08 | none | Assets from an owned official release (Steam/Epic etc.) | Low: requires building; licence bans commercial use and needs DLC off by default in shared builds |
| zelda3 (ALttP) `snesrev/zelda3` | MIT per README `LICENSE.txt` (API: NOASSERTION) | **none** ("self-build for now") | 2026-10-02 | none | US ROM `zelda3.sfc`; Python script makes `zelda3_assets.dat` | Low: self-build plus Python |
| Super Metroid `snesrev/sm` | UNRESOLVED | none | 2023-08-21 ("early version") | none | ROM | Stale, low |

Sources: https://api.github.com/repos/fgsfdsfgs/perfect_dark ; https://github.com/fgsfdsfgs/perfect_dark ;
https://www.generationamiga.com/2026/01/03/perfect-dark-fully-decompiled-native-pc-port-with-multiplayer-support/ (secondary) ;
https://api.github.com/repos/open-goal/jak-project (+ /releases/latest) ; https://api.github.com/repos/open-goal/launcher/releases/latest ; https://opengoal.dev/docs/usage/installation/ ;
https://api.github.com/orgs/TwilitRealm/repos ; https://api.github.com/repos/TwilitRealm/dusklight/releases/latest ; https://github.com/TwilitRealm/dusklight ;
https://www.pcgamer.com/games/action/an-unofficial-pc-port-of-the-legend-of-zelda-twilight-princess-just-released/ (secondary) ;
https://api.github.com/repos/hedge-dev/UnleashedRecomp (+ /releases/latest) ; https://github.com/hedge-dev/UnleashedRecomp ; https://api.github.com/repos/hedge-dev/XenonRecomp ;
https://github.com/RSDKModding/RSDKv5-Decompilation ; https://api.github.com/repos/RSDKModding/RSDKv5-Decompilation ; https://github.com/RSDKModding/Sonic-Mania-Decompilation ;
https://api.github.com/repos/snesrev/zelda3 ; https://github.com/snesrev/zelda3 ; https://api.github.com/repos/snesrev/sm.

### 2.5 PC engine reimplementations (user owns a PC game)

These fit nosblox best: assets come from a PC game the user already owns, often found by the
existing Steam discovery.

| Project | Licence | Last release | Last push | Win / mac | User supplies | Network model | Automatable |
|---|---|---|---|---|---|---|---|
| OpenTTD | GPL-2.0 (COPYING.md read; API NOASSERTION) | 15.3 (2026-04-04) | 2026-11-16 | Win x64/x86/ARM64 installer + zip; macOS universal dmg/zip | **Nothing**: free OpenGFX base set downloaded on first run, or original TTD files if owned | Dedicated server `-D`; Public / Invite Only / Local; invite codes start with `+`; public listing via Game Coordinator | **Very high.** Note first-run content download → `runtimeDownloads: true` |
| OpenRCT2 | GPL-3.0 | v0.5.7 (2026-11-01) | 2026-11-15 | Win x64/x86/arm64 installer + portable zip; macOS universal zip; **publishes sha256sums.txt** | Owned RCT2 (Steam/GOG); RCT1 optional | Client-server; `openrct2 host <save> --port 11753`, `--headless`; `openrct2 join <address> --port`; TCP 11753; host forwards port | **Very high**: portable zip, checksums, CLI host/join, Steam detection of RCT2 |
| OpenMW (Morrowind) | GPL-3.0-or-later (GitLab) | openmw-0.51.0 (2026-06-19) | UNRESOLVED (GitLab) | Windows x64 exe installer; macOS arm64 + x86_64 dmg | Owned Morrowind data (Steam/GOG/disc; exact files UNRESOLVED here) | None in OpenMW. TES3MP (GPL-3.0) last push 2024-05-14: stale | High; installer-only on Windows (no zip seen) |
| OpenRA (C&C, RA, Dune 2000) | GPL-3.0 (original game files are not covered by it) | release-20250330 (2025-03-30; playtest-20261026 newer) | 2026-11-08 | Win x64/x86 exe + portable zip; macOS dmg | Content via in-game "Quick Install" from file hosts (described as now-freeware assets, **secondary**), or copy from own disc ("Advanced") | Dedicated server, TCP 1234, port forward; master server/browser UNRESOLVED | High; first-run content download → `runtimeDownloads` |
| devilutionX (Diablo) | **Sustainable Use License, non-commercial** (README; API "Other") | 1.5.5 (2025-10-30) | 2026-11-15 | Win x64/x86 zip; macOS universal/Intel dmg | `DIABDAT.MPQ` from owned CD/GOG; or shareware `spawn.mpq`; Hellfire MPQs optional; files go next to the exe | Built-in ZeroTier mode and TCP/IP (host forwards one TCP port) **(secondary: wiki mirror)** | Very high technically; licence is not OSI-permissive |
| re3 / reVC (GTA III / VC) | n/a | n/a | n/a | n/a | n/a | n/a | **Exclude**: GitHub HTTP 451 |

Sources: https://api.github.com/repos/OpenTTD/OpenTTD (+ /releases/latest) ; https://www.openttd.org/downloads/openttd-releases/latest ;
https://raw.githubusercontent.com/OpenTTD/OpenTTD/master/COPYING.md ; https://raw.githubusercontent.com/OpenTTD/OpenTTD/master/docs/multiplayer.md ;
https://api.github.com/repos/OpenRCT2/OpenRCT2 (+ /releases/latest) ; https://github.com/OpenRCT2/OpenRCT2 ; https://github.com/OpenRCT2/OpenRCT2/wiki/Multiplayer ;
https://openmw.org/downloads/ ; https://gitlab.com/OpenMW/openmw ; https://api.github.com/repos/OpenMW/openmw/releases/latest ; https://api.github.com/repos/TES3MP/TES3MP ;
https://api.github.com/repos/OpenRA/OpenRA (+ /releases/latest) ; https://www.openra.net/download/ ; https://www.openra.net/book/developing/getting-started/run-ra.html ; https://github.com/OpenRA/OpenRA/wiki/Dedicated-Server ;
https://api.github.com/repos/diasurgical/devilutionX (+ /releases/latest) ; https://github.com/diasurgical/devilutionX ;
https://github-wiki-see.page/m/diasurgical/devilutionX/wiki/Multiplayer (secondary mirror).

### 2.6 What a launcher can automate (generic recipe)

1. **Detect** the owned game: Steam VDF discovery for PC games (OpenRCT2/RCT2, OpenMW/Morrowind,
   devilutionX via GOG path, UnleashedRecomp n/a). For ROM/ISO games the user picks the file;
   nosblox never searches for or fetches ROMs.
2. **Verify**: hash the user's file locally and compare with the project's own published list
   (SoH `docs/supportedHashes.json`, SpaghettiKart README SHA-1, PD README MD5, sm64coopdx SHA-1
   files). Unknown hash → refuse with a remedy, as nosblox already does for Skyrim.
3. **Acquire** the release asset (gate 1 per pinned artifact), verify SHA-256 (OpenRCT2 publishes
   sums; others need pins measured from the first approved download).
4. **Extract assets locally** by running the project's own extractor (SoH/2S2H/SpaghettiKart
   generate `.o2r` on first run; OpenGOAL's tool reads the ISO). Output only in the user's data
   dir; never uploaded, shared or cached across users.
5. **Configure**: data-dir env vars (`SHIP_HOME`), CLI flags, mod folders.
6. **Launch** under the ports-m4.md supervisor (needs a new execution model for downloaded
   prebuilt binaries; today only `local-dev` may run).

## 3. Crossplay and multiplayer

nosblox may do signaling only (Nostr presence, invites, session data). It never forwards game
bytes. Buckets:

- **A. Direct host/join**: game listens on a port; nosblox sends the address/port (or invite
  code) in a private invite. Best fit.
- **B. Project's own relay or lobby**: nosblox sends only a room code/password; the project's
  service carries traffic. Fits (nosblox does not relay), but depends on a third-party host.
- **C. Overlay VPN**: user's own optional connectivity (multiplayer-m3.md "optional
  connectivity"); nosblox may detect it or show instructions, never operate it.
- **D. Server-side bridge**: run by a server owner, outside launcher scope.
- **E. Revival clients / emulated online services**: exclude.

| Item | Bucket | Facts (date checked 2026-11-16) | Fit |
|---|---|---|---|
| OpenTTD | A (+B for invite codes via Game Coordinator) | Invite codes `+...`, dedicated `-D` (docs/multiplayer.md) | Excellent: share invite code over Nostr |
| OpenRCT2 | A | `host`/`join` CLI, TCP 11753 | Excellent; host needs open port, or bucket C |
| OpenRA | A | Dedicated server TCP 1234 | Good |
| devilutionX | A + built-in ZeroTier | TCP/IP + ZeroTier mode (secondary) | Good; licence caveat |
| sm64coopdx | A + B (CoopNet) | `--server/--client/--coopnet` (secondary) | Good technically; legal risk |
| SoH Anchor | B | Relay server `anchor.hm64.org:43383`, self-hostable | Fits: nosblox passes room info only |
| Perfect Dark `port-net` | A/B (secondary: servers on servegame.com) | Experimental | Not yet |
| RetroArch netplay | A (+ lobby/relay UNRESOLVED) | TCP server/client; core name, core version and content CRC must match (official doc). Latest release v1.22.2 (2025-11-20). CLI flags UNRESOLVED | Possible later; content CRC match is useful verification. Licence not checked here (UNRESOLVED) |
| Dolphin netplay | A (port 2626 TCP default) + B (traversal server gives host codes; does not host games) | Official guide returned 403; facts **secondary** (forums, mirrors) | Possible later; same game + same Dolphin version needed (secondary) |
| Parsec-style streaming | n/a | Streams video/input through the service | Out of scope: it forwards the game session, and is not a game feature |
| Archipelago | B (archipelago.gg rooms, close after 2 h idle) or A (self-host `ArchipelagoServer.exe`, port 38281, forward port) | MIT (LICENSE read; API NOASSERTION); 0.6.8 (2026-10-04); assets: Windows Setup exe + Linux AppImage/tar.gz, **no macOS asset**; some games need user's base ROM for generation | Good: share room address + slot over Nostr. Pairs with SoH/2S2H randomizers (integration UNRESOLVED) |
| GeyserMC (Bedrock ↔ Java) | D | MIT; last push 2026-11-15; plugin (Paper/Spigot/Velocity/BungeeCord/Fabric/NeoForge), ViaProxy or Standalone (Java 21+); port 19132 TCP+UDP; Floodgate lets Bedrock players join without paid Java account | Out of launcher scope (server owner runs it). nosblox could only share a server address. Not related to SkyCraft's Prism setup |
| Steam ↔ Epic crossplay (EOS) | n/a | EOS SDK 1.15 crossplay is a developer-side SDK (news, 2022). **No open-source mod adding Steam/Epic crossplay to a game was found.** | Nothing to catalog. Steam/EOS emulators are DRM-adjacent → exclude |
| ZeroTier | C | Licence: MPL (core) + source-available `nonfree/` (LICENSE.txt); Windows, macOS, Linux, mobile | OK as user's own optional tool; devilutionX uses it built in |
| Tailscale / Headscale | C | Tailscale client BSD-3-Clause (last push 2026-11-16); Headscale BSD-3-Clause self-hosted control server (last push 2026-11-16) | OK as user's own optional tool; Headscale lets a group self-host. Fits multiplayer-m3 "optional connectivity" |
| Radmin VPN | C | Free, Windows-only per site, proprietary EULA; architecture/relays not stated | Weak: Windows only, closed |
| Revival servers: OpenSpy (GameSpy reimplementation, server-side), Plutonium (BO2/CoD fan client with own anti-cheat (secondary) and ownership checks announced 2023) | E | OpenSpy licence UNRESOLVED; Plutonium sources are secondary | **Exclude.** Plutonium runs its own anti-cheat and replaces the online service of an Activision title that has sent C&Ds to similar clients. nosblox never interacts with anti-cheat. OpenSpy is a server operator's tool, not a launcher package |

Sources: https://docs.libretro.com/development/retroarch/netplay/ ; https://api.github.com/repos/libretro/RetroArch/releases/latest ;
https://forums.dolphin-emu.org/Thread-how-does-the-traversal-server-work-with-dolphin?pid=506108 (secondary) ; https://www.smashladder.com/guides/view/26jo/direct-ip-hosting (secondary) ;
https://api.github.com/repos/ArchipelagoMW/Archipelago (+ /releases/latest) ; https://raw.githubusercontent.com/ArchipelagoMW/Archipelago/main/LICENSE ; https://archipelago.gg/tutorial/Archipelago/setup/en ;
https://api.github.com/repos/GeyserMC/Geyser ; https://geysermc.org/wiki/geyser/ ; https://geysermc.org/wiki/geyser/setup/ ;
https://www.gamedeveloper.com/game-platforms/epic-games-rolls-out-new-cross-play-tools-for-steam-and-the-epic-games-store (secondary) ;
https://raw.githubusercontent.com/zerotier/ZeroTierOne/dev/LICENSE.txt ; https://www.zerotier.com/download/ ;
https://api.github.com/repos/tailscale/tailscale ; https://api.github.com/repos/juanfont/headscale ; https://www.radmin-vpn.com/ ;
https://github.com/openspy/openspy-core ; https://www.ggrecon.com/articles/call-of-duty-modded-clients-are-blocking-pirates-to-avoid-activisions-dmca-hammer (secondary).

## 4. Where BO2Rust and SkyCraft fit

- **BO2Rust**: a native engine reimplementation that reads the user's owned Black Ops 2 files
  as a read-only content source, same category as OpenMW/OpenRA/OpenGOAL (section 2.5), and
  it has its own multiplayer, so bucket A (nosblox signals; the port owns networking). The
  repo's own design already flags rights risk and keeps it a local/private package
  (docs/design/architecture.md section 8 item 3). It is not a revival client (bucket E):
  it does not use Activision's online service or anti-cheat. Avoid any link to Plutonium.
- **SkyCraft**: a passthrough mod package for a retail game (Skyrim SE + SKSE + Address
  Library), installed transactionally with exact restore. Not a port and not crossplay; its
  Minecraft side is a runtime download through bundled Prism (`runtimeDownloads: true`). Its
  catalog category is "mod for owned retail game".

## 5. Ranked shortlist for first catalog entries

Criteria: legality confidence, active maintenance (recent release, not just push), permissive
licence, automatable setup, Windows + macOS release assets. Each still needs Emma's scope
go-ahead and gate 1 per artifact.

| Rank | Entry | Why | Weakness |
|---|---|---|---|
| 1 | **OpenTTD** | GPL-2.0; release 2026-04; Win + mac universal; needs no game files; invite codes fit Nostr invites perfectly | First-run content download (`runtimeDownloads`) |
| 2 | **OpenRCT2** | GPL-3.0; release 2026-11-01; portable zips + sha256sums; owned RCT2 via Steam discovery; CLI host/join | Host needs open port or user VPN |
| 3 | **OpenMW** | GPL-3.0+; release 2026-06; Win + mac arm64/x86_64; owned Morrowind via Steam | Windows installer only; no multiplayer (TES3MP stale) |
| 4 | **OpenRA** | GPL-3.0; Win portable zip + mac dmg; dedicated server | Last stable release 2025-03 (>11 months); content download from file hosts (`runtimeDownloads`) |
| 5 | **Ship of Harkinian** (+ Anchor) | Very active (9.3.1, 2026-10-18); Win + Mac; repo publishes supported ROM SHA-1 list; built-in online via Anchor (bucket B) | Licence UNRESOLVED; Nintendo IP; Anchor relies on project's relay |
| 6 | **Dusklight** | CC0 per API; release 2026-09-30; Win x64/arm64 + mac arm64/x86_64 | User-made disc dump; Nintendo IP; hash list UNRESOLVED |
| 7 | **OpenGOAL** | ISC; releases Oct 2026; portable zips for Win and mac arm/intel | User makes ISO from own PS2 disc; Sony IP |
| 8 | **2 Ship 2 Harkinian** | CC0 per API; release 2026-08-25; Win + Mac | Setup details UNRESOLVED; Nintendo IP |
| 9 | **Zelda64Recomp** (then Starfox64Recomp, MarioKart64Recomp) | GPL-3.0; Win + mac zips; one accepted ROM | Last release 2025-08; MK64 pre-1.0; Nintendo IP |
| 10 | **devilutionX** | Release 2025-10; Win zip + mac dmg; shareware path works without purchase; ZeroTier/TCP built in | Licence is non-commercial (Sustainable Use), not permissive |
| 11 | **Archipelago** (integration, not a game) | MIT; release 2026-10; room address fits Nostr invites | No macOS asset; installer only on Windows |

**Not shortlisted, and why:** SpaghettiKart (licence UNRESOLVED; good otherwise), sm64coopdx
(licence UNRESOLVED and documented Nintendo takedowns), Starship (no macOS asset), Perfect Dark
(no macOS download; netplay experimental), UnleashedRecomp (no macOS; Xbox dump), Sonic Mania /
RSDKv5, zelda3, snesrev/sm (no prebuilt releases; RSDK non-commercial), re3/reVC (HTTP 451),
Plutonium/OpenSpy (revival services, anti-cheat), GeyserMC (server-side), Radmin (Windows-only,
closed), RetroArch/Dolphin (emulators: separate product decision; licences UNRESOLVED here).

## 6. Open items (UNRESOLVED)

- Licences for SoH, SpaghettiKart, sm64coopdx, sm64ex, Render96ex, Anchor, OpenSpy, RetroArch,
  Dolphin, Sonic Mania decomp: read each repo's licence file.
- 2S2H / Starship / Starfox64Recomp / MK64Recomp ROM versions and hash lists.
- Dusklight and Zelda64Recomp published hash lists (if any).
- sm64coopdx official setup and CoopNet transport (only third-party sources seen).
- Dolphin netplay from the official guide (403 today).
- OpenMW required data files and Windows portable build.
- OpenRA content-source legal basis (freeware claim is secondary).
- re3 lawsuit end date.
