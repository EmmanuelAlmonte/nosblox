# Milestone 1 reconnaissance

Checked: **2026-10-05, America/New_York**. This is Step 0 evidence, not a working
launcher or a successful live game test.

**Continuation correction:** Emma approved manual SKSE acquisition on 2026-10-05.
The canonical design's section 7 item 4 and section 8 item 4 were corrected and
re-read. The initial acquisition blocker below is historical and resolved;
implementation continues. Current checked architecture SHA-256:
3039168aebe9e3fc3670615ad76d8bc8b326f29258a70d3f8726bcb0702232d9.
See implementation-m1.md and report-m1.md for current state. No Nexus requests
were made by the agent after the manual-acquisition decision.

## Result and specification contradiction

**Historical Step 0 result:** the installed runtime matched compatibility sources.
Implementation initially stopped on direct SKSE acquisition; Emma resolved that
decision through the permanent generic manual path. Artifact pins are still
UNRESOLVED until Emma supplies her legitimate acquisitions.

The canonical design's sections 4.4 and 7 specify direct acquisition of a matching,
hash-pinned SKSE build. For the installed runtime, the
[official SKSE site](https://skse.silverlock.org/) lists **2.3.1 for 1.7.104** but
links to the author's [Nexus file page](https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files).
The checked [official archive](https://skse.silverlock.org/download/archive/)
lists builds through 2.2.6; the author's
[GitHub binary releases](https://github.com/ianpatt/skse64/releases) also stop at
2.2.6. A v2.3.1 source tag exists, but a source tag is not a released executable.
No matching direct artifact URL or authenticated artifact hash was verified.

The Nexus page labels its Steam file compatible with 1.7.104 and displays **930 KB**.
That is rounded website metadata, not a verified byte size. Nexus requires the
user's download/account flow. An ordinary PowerShell page request encountered a
browser challenge; no attempt was made to bypass it. No credentials were read.

**Decision resolved:** manual SKSE acquisition is approved and implemented. Emma's
first legitimate file establishes filename/size/hash/provenance after runtime
sanity checking. Later acquisitions match that pin exactly.
No downgrading or system change is necessary based on the compatibility evidence.

Address Library's present name is also different from the older design wording:
the current file is **Address Library All in One (1.7.104.0) v13**, rather than
"All in one (Anniversary Edition)". The official
[Nexus files page](https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files)
states coverage through 1.7.104.0. Its displayed **6.3 MB** is rounded; the exact
archive name, byte size and SHA-256 remain **UNRESOLVED** until legitimately acquired
and provenance checked. Manual acquisition remains the required permanent behavior.

## Local Skyrim fingerprint

Evidence: Windows FileVersionInfo for the actual executable, Get-FileHash SHA256,
and the local Steam appmanifest_489830.acf. The executable was read, never launched.

| Field | Observed value |
|---|---|
| Steam identity | skyrim-se / 489830 |
| Executable | C:\Program Files (x86)\Steam\steamapps\common\Skyrim Special Edition\SkyrimSE.exe |
| File version | 1.7.104.0 |
| Product version | 1.7.104.0 |
| Numeric version parts | 1 / 7 / 104 / 0 |
| Executable bytes | 37,910,440 |
| SHA-256 | 846efccf0c1374d71f892907f46549560f2fcb0a75cb87a3eed438baa0f1402f |
| Steam build hint | 24914197 |
| Manifest installation size | 16,092,533,099 bytes; not a newly measured whole-tree size |

The [SkyCraft README](https://github.com/chasmlol/SkyCraft/tree/v0.1.2)
and [release notes](https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.2)
identify 1.7.104 as their tested runtime. Current SKSE **2.3.1** and Address Library
**v13** advertise this runtime. These three version statements agree with this PC's
executable. Plugin loading and gameplay on this PC remain **not tested**.

The current SKSE source tag independently declares its version and release
runtime in [skse_version.h](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_common/skse_version.h).
Its [resource file](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_common/skse_version.rc)
encodes numeric file/product version **0.2.3.1** for release **2.3.1**; this
source correction is now enforced by the manual sanity check. The DLL filename
convention is source-backed by [IdentifyEXE](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_loader_common/IdentifyEXE.cpp)
and loader construction. Actual Nexus member names/resources remain to be measured.
Do not use a 1.6.1170/2.2.6 binary for this installation merely because it has a
public direct download.

## Actual SkyCraft release artifact

Release metadata read from the
[GitHub API](https://api.github.com/repos/chasmlol/SkyCraft/releases/latest).
Latest at check time: **v0.1.2**, published **2026-10-01T01:37:22Z**. The notes
describe explosion-performance fixes and a saved destruction setting.

Emma explicitly approved this single download in this chat before acquisition.

| Field | Verified value |
|---|---|
| Asset | SkyCraft-0.1.2.zip |
| Source | https://github.com/chasmlol/SkyCraft/releases/download/v0.1.2/SkyCraft-0.1.2.zip |
| Exact size | 25,111,237 bytes |
| Published and measured SHA-256 | 1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3 |
| Local storage | %LOCALAPPDATA%\nosblox\cache\1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3 |
| Inspection | System.IO.Compression; outer and nested ZIP inspected in memory |

No archive contents were executed or extracted to the Skyrim directory. The
artifact remains outside Git and is retained as the explicitly approved cache item.

There are exactly **five outer ZIP entries**. Their paths are relative to the game
**Data/** directory, not relative to the game root:

| ZIP member (prefix Data/ when deploying) | Uncompressed bytes | Measured SHA-256 |
|---|---:|---|
| SKSE/Plugins/SkyCraft.dll | 4,036,608 | 72b0d231f4632cf2268514eece90e9b7adaa2b59c648fcf14aaf55a6513eefa3 |
| SKSE/Plugins/SkyCraft.ini | 920 | c8a2960c487b6f0ac6767028fff02e23f4c0bbd98444d4f9ab063237f99c32d4 |
| SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip | 23,953,382 | d83b6f3168d7804dd4705b96f606304d6988cab03a995d3f7352f94d95a3159e |
| SKSE/Plugins/SkyCraft/LICENSE.txt | 1,086 | ddd86554d7d479eccf870d1cfeecd9480cfabe8025762776b6d784d185b21dd9 |
| SKSE/Plugins/SkyCraft/THIRD-PARTY-NOTICES.md | 1,412 | c37067d07a37ccd7ab6534cc0de1cf7c7f26d1435cc26aa4851b25cbb1c4e3cd |

Each member hash came from the bytes of the approved, verified release ZIP on
2026-10-05. They are measurements of that artifact, not guesses from filenames.

The nested SkyCraft-Minecraft.zip has **52 entries**, including:

- Prism/prismlauncher.exe and Prism/portable.txt;
- Prism/instances/SkyCraft/instance.cfg and mmc-pack.json;
- Prism/instances/SkyCraft/.minecraft/mods/skycraft-0.1.2.jar;
- Fabric API 0.161.0+26.3 and e4mc 6.2.2 JARs;
- defaults/prismlauncher.cfg and bundle-version.txt.

[The release packaging source](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/tools/package.ps1)
specifies portable **Prism 11.1.1**. Its source pins the upstream Prism archive;
nosblox did not download that separate archive or claim to verify its pin here.
The SkyCraft release digest covers the bundled launcher bytes.

The stock INI was read from the release: bStartWithSkyrim=1, empty sLauncher,
sArguments=--launch SkyCraft, bDiagnostics=0. **No ini-set operation is currently
needed** for the requested bundled-launcher path.

MO2 and Vortex are recommended installation workflows, not a special archive
filesystem requirement. The artifact is an ordinary Data-relative SKSE plugin.
The [launcher source](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/skse/src/Launcher.cpp)
opens Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip from the game working
directory and unpacks it into LOCALAPPDATA/SkyCraft. A direct-copy plan must keep
that working directory and Data-relative placement. Its live success is untested.

## State written outside the game installation

Source reads establish the following declared locations; no runtime was executed
to claim an exhaustive filesystem trace:

| Root | State | Removal behavior |
|---|---|---|
| %LOCALAPPDATA%\SkyCraft | bundled Prism, Minecraft downloads/Java, instance config, account data, worlds, bundle.stamp; temporary bundle.zip during extraction | Preserve by default; explicit opt-in only |
| Windows Documents known folder\My Games\Skyrim Special Edition\SKSE | SkyCraft.log, SKSE logs, SkyCraft_crash.dmp on crash | Declare/collect logs; do not erase unrelated existing state |
| Documents\My Games\Skyrim Special Edition\SKSE\Crashdumps | SKSE crash dumps when its crash handling is enabled | External diagnostic state; sensitive, do not publish |
| Documents\My Games\Skyrim Special Edition | Skyrim's own configuration and saves | User-owned runtime state; deployment restoration is not save rollback |

SkyCraft's launcher preserves Prism account/world data on bundle updates and
replaces bundled mod JARs. [DestructionToggle.java](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/fabric/src/client/java/dev/skycraft/client/DestructionToggle.java)
writes config/skycraft.properties in the instance. SkyCraft_crash.dmp is proven by
[CrashLog.cpp](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/skse/src/CrashLog.cpp),
which writes beside SkyCraft.log. SKSE's optional dump path is explicit in
[Hooks_Debug.cpp](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64/Hooks_Debug.cpp).

No LOCALAPPDATA/SkyCraft or Documents/My Games/Skyrim Special Edition/SKSE
directory existed during reconnaissance. skse64_loader.exe was also absent from
the Skyrim installation. These absences do not authorize restoration or launch.
Skyrim's Documents path resolves here to C:\Users\emman\Documents. Resolve the Windows
known folder at runtime rather than constructing USERPROFILE/Documents blindly.

## Real log names and locations

Current source, rather than the official site's older classic-Skyrim instructions,
establishes these exact SE names:

| Declared file | Evidence |
|---|---|
| Documents\My Games\Skyrim Special Edition\SKSE\skse64.log | [skse64.cpp:60](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64/skse64.cpp#L60) |
| Documents\My Games\Skyrim Special Edition\SKSE\skse64_loader.log | [loader/main.cpp:80](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_loader/main.cpp#L80) |
| Documents\My Games\Skyrim Special Edition\SKSE\skse64_steam_loader.log, if produced | [steam_loader/main.cpp:28](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_steam_loader/main.cpp#L28) |
| Documents\My Games\Skyrim Special Edition\SKSE\SkyCraft.log | [main.cpp:5-17](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/skse/src/main.cpp#L5) |
| %LOCALAPPDATA%\SkyCraft\Prism\instances\SkyCraft\.minecraft\logs\latest.log | [release README diagnostics](https://github.com/chasmlol/SkyCraft/tree/v0.1.2#known-limitations) and Game.cpp diagnostics |

The expected plugin startup evidence is the source's message template
`SkyCraft 0.1.2 loading (runtime ...)`, in
[main.cpp:49](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/skse/src/main.cpp#L49).
It has **not** been observed on this PC. Fresh-session log selection must distinguish
new files from old logs; missing optional logs must be reported, not fabricated.

## Process ownership consequence

Launcher.cpp's OpenFromDesktop calls Explorer's shell to start Prism so MO2 is not
kept locked. Thus, on that path, Prism and Minecraft are **not descendants of the
SKSE loader** and a Job Object assigned to the loader does not automatically own
them. This is an inference from the source's explicit launch mechanism, not a live
process observation. A future supervisor must accurately report its ownership
boundary. Do not claim full companion tracking or kill an Explorer-owned process
because its name matches. CLI exit must not set kill-on-job-close behavior.

## Minecraft Java detection on this PC

Get-AppxPackage returned:

| Field | Value |
|---|---|
| Name | Microsoft.MinecraftJavaEdition |
| Package family | Microsoft.MinecraftJavaEdition_8wekyb3d8bbwe |
| Package full name | Microsoft.MinecraftJavaEdition_1.0.5.0_x64__8wekyb3d8bbwe |
| Registration status | 0 / Ok |
| Manifest application id | Game |
| Manifest executable | GameLaunchHelper.exe |
| Manifest entry point | Windows.FullTrustApplication |

The registered WindowsApps payload and the XboxGames Minecraft Java Content
directory contain **MCPlaceholderStub.exe**. The latter's MicrosoftGame.Config
explicitly declares that stub as its executable. APPDATA/.minecraft is absent.
No independent Microsoft Minecraft Launcher package was found by the package scan.

Reliable detection therefore means Windows package registration plus its exact
family, manifest application metadata and file presence. Report **registered
placeholder**, not "Java runtime installed" or "ownership verified". A separate
launcher check must remain distinct. Version/hash of a Store helper or stub must
not be reported as a Minecraft gameplay version. SkyCraft uses its portable Prism
and requires Emma's legitimately entitled Microsoft account, which was not checked.

## Anti-cheat policy entries

Read-only Steam manifest checks found all three requested blocked titles:

| Registry identity | Steam app | Library | Build hint |
|---|---:|---|---:|
| Rainbow Six Siege | 359550 | primary Steam library | 25603142 |
| Deadlock | 1422450 | secondary Steam library | 25712201 |
| HELLDIVERS 2 | 553850 | primary Steam library | 25480438 |

The future registry must refuse deployment for these online/anti-cheat policy
entries. No executables, anti-cheat components, launchers or processes were touched.

## BO2Rust's actual port contract (validation only)

Read the local private/environment/paths.json keys and value types/existence
without copying private path values. Relevant keys include BO2_ROOT,
MP_RENDER_SCENE, MP_COLLISION_SCENE, MP_COLLISION_SOURCE,
MP_COLLISION_SOURCE_SHA256, MP_PROFILE and MP_TRANSFORM. Several other private
keys refer to tools and evidence; they must not become package requirements.

Read scripts/mp/run-raid-slice.ps1, especially lines 208-220 and 271-317, plus
crates/t6-client/src/launch.rs and crates/t6-session/src/main.rs. The observed shape:

1. Build separate t6-session and t6-client Rust binaries (the actual script also
   includes its t6-combat utility).
2. Start t6-session server with an explicit profile and transform, plus either
   --bo2-root for direct FastFile content or --scene/--render-scene and collision
   source/hash inputs for cached content.
3. Server writes a ready JSON file. The script validates its identities, then
   constructs a t6-mp-client-launch/v1 JSON configuration with the server address,
   render_scene_path/format, coordinate_transform_path, authority_profile_path,
   scene/world/profile SHA-256 values and tick_duration_us.
4. Start each t6-client with --launch pointing to that generated JSON. The script
   adds connection markers and, for selected content formats, asset-ready gates.

The client consumes a launch configuration; it does **not** take an invented
`--game-dir`/`--server` command line. The checked client requires a loopback address
at this stage. A future validation-only port manifest must represent these separate
server/client roles, content modes, generated readiness/configuration files and
source-build shape, with declared root templates. No private paths belong in it.
Do not execute these roles or add multiplayer to Milestone 1. BO2Rust is unfinished;
no claim about complete content/rendering/gameplay parity follows from its contract.

## Bridgeworks reuse evidence and environment

Read-only references:

- src/install/discovery.mjs and test/install-discovery.test.mjs: bounded VDF
  parser, duplicate/reserved-key rejection, UTF-8/NUL/depth/token/size checks,
  local-root restrictions, manifest identity, canonical containment, symlink
  escape checks and bounded directory/library enumeration.
- src/core/durable-store.mjs: exclusive temp file, fsync, rename commit point;
  directory fsync where available; a visible rename cannot be treated as an
  uncommitted operation merely because later durability work fails.
- adapters/rust-sandbox/adapter.mjs: executable hash verification and file-change
  detection before a fixed, shell-free spawn.
- src/core/source-backend.mjs: exclusive launch ownership, root-exit versus
  family-exit distinction, released parent file handles and bounded Windows
  sharing-violation retry while ownership/deadline remain valid.

No code has been ported yet. Bridgeworks has pre-existing uncommitted source and
UI changes; they were preserved. No notices can claim a completed port or verified
license until the actual source reuse is implemented and its licensing established.

Rust's stable MSVC toolchain, clippy and rustfmt are already installed. Cached
serde, serde_json, sha2, clap and windows crates were observed. No toolchain or
dependency was downloaded or installed. Native Windows tar is present. Listing
tools does not establish a passing nosblox build.

Parent goals/GOALS_INDEX.md, goals/README.md, tools/validate_goal_workflow.mjs and
TASKS.md are absent; skipped under the parent rule. Parent Git discovery also
failed. Those resources were not recreated or repaired. nosblox is an independent,
explicitly requested local Git repository.

The canonical architecture was read from Bridgeworks without editing it. Its
observed SHA-256 is 010cf3d96b790f0eca0c9d01d2f2fa122e992bc2e9ede155bd0bdddd4b60a57db.
Emma's explicit touched-file baseline replaces its older whole-tree-hash wording.

## Remaining gates and risks

- The SKSE acquisition decision is resolved; code uses the approved manual path.
- Acquire SKSE and Address Library legitimately; establish artifact pins and exact
  sizes. No values may be invented, and no unresolved manifest may be installable.
- Complete all fixture tests including each deploy/restore fault-injection step
  before asking to write to Skyrim. An external Skyrim folder backup is required
  for that first live approval request.
- Prepare the exact reviewed loader command before the separate launch approval.
  Emma must playtest and report plugin/Minecraft behavior; no visual gameplay
  verification by the agent.
- First Prism use requires Emma's Microsoft sign-in and game/Java downloads. These
  have not been approved or initiated. Account data must remain private.
- Explorer-launched Minecraft is outside the loader Job Object on the default
  desktop-launch path; supervision claims must reflect that boundary.
- Stock runtime saves/configuration and diagnostics are external user state, not
  deploy pre-images. Avoid deleting worlds or treating install restoration as save
  rollback. Live filesystem behavior still requires observation.

See [the command and acceptance report](report-m1.md). No live acceptance item is
complete.

## 2026-10-05 continuation reference check

The canonical architecture changed again. Current SHA-256 is
ae47864fdac9032e3d73c32790bb945bc6767bf720ee74fabff61e368c1b77e0.
Sections 4.10/4.11, 5 ADD, 6 and 8 items 7-8 were re-read; older hashes above
are historical observations. Bridgeworks remains read-only. ADR 0006 records
payment/trust boundaries without implementing those deferred subsystems.

Both official Nexus file-page labels were rechecked on 2026-10-05: SKSE64 Steam
2.3.1 for 1.7.104 and Address Library All in One (1.7.104.0) v13. No archive
was acquired by the agent. Exact manual filenames/bytes/hashes remain UNRESOLVED.
Read-only nosblox games again measured the same Skyrim version/size/SHA-256 and
reported the Minecraft registered placeholder; no real game write or launch.
