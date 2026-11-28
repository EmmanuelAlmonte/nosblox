# BO2Rust launcher experience: investigation (2026-11-28)

Requested by Emma, 2026-11-28 ("Investigate NosBlox's BO2Rust Launcher Experience and
Installation Detection"). Items 1-3 of section 6 were then approved ("Yes, build 1–3")
and built the same day: docs/backlog.md row LX1. Items 4-7 still need Emma's decisions.
Sections 1-5 describe the state before LX1.

## Short answer

- The words on the screen are mostly **stale or static text**, not what Play does now.
  Play already hosts **one** lobby server in the background and opens **one** game window.
  The 1 server + 2 windows run exists only as "Test on this PC (2 windows)" in Developer mode.
- On this Mac, setup is **already finished**: BO2Rust 5211c776 is built and approved, and
  the prepared folder is imported and matches the Black Ops II files.
- Detection works **only** because the dev build is started with a debug-only override
  (`NOSBLOX_STEAM_ROOT`). A normal (release) build would not find the files, and the only
  manual fix is a typed path box with a Windows placeholder (`C:\…`). No folder picker exists.
- The building from source is **not** a dev shortcut that can just be hidden. It follows
  from BO2Rust having no licence (ports-m4.md E1): nosblox may not ship BO2Rust binaries,
  so each PC builds its own. Changing that is Emma's decision.

## 1. Why the launcher behaves this way

### Why nosblox builds BO2Rust

- `manifests/bo2rust.json`: `port.runtime.kind = "source"`, `execution = "local-dev"`,
  build = `cargo build --locked --release -p t6-session -p t6-client -p t6-prepare` at rev
  `5211c776`.
- Licence: "Private local-only use on Emma's PCs (ports-m4.md E1); no licence grant, no
  redistribution". `registry/catalog/bo2rust/entry.json`: "A source build: no artifact
  hash is pinned."
- So there is no release binary to download. The pinned-release path (HX11, ports-m4.md
  amendment) exists in nosblox for OpenTTD and similar, but "BO2Rust stays `local-dev`".
- The build happens once per pin, not at each launch. On this Mac it was built
  2026-10-26 into `~/Library/Application Support/nosblox/ports/bo2rust/runtime/5211c776…`.

### Why "1 server and 2 game windows"

- This was slice 1 (ports-m4.md, Emma 2026-10-17): a one-PC proof where a server and two
  clients join each other on loopback.
- Emma changed the page on 2026-10-26 ("players want to play with friends, not watch a
  test"). Now:
  - **Play** = `api.hostPort` (`PortSetup.tsx:381`): BO2Rust's lobby server runs in the
    background on this PC's LAN address, plus one game window. The player starts the
    match from CUSTOM GAMES.
  - "Test on this PC (2 windows)" appears only with Developer mode on (`PortSetup.tsx:150`).
- The server is not optional: BO2Rust's game window needs a `t6-session` server, even
  for a solo match. nosblox starts it behind the scenes.

### Where the stale text comes from

| Text on screen | Source | State |
| --- | --- | --- |
| "Builds BO2Rust on this PC and runs 1 server and 2 game windows…" | `apps/desktop/src/api/tauri.ts:156`, card and item description, hard-coded | Stale since 2026-10-26 |
| "Your own Black Ops II files" / "The BO2Rust source folder" / "nosblox builds the pinned version on this PC" | `apps/desktop/src/components/setup/packageConfig.ts:31-32`, "You'll need" list | Static; the file's own comment says no check reads these lines |
| "Running: 1 server and 2 game windows." | `PortSetup.tsx:75`, `sessionText` for kind `play` | Correct only for the dev test |
| Summary "built on this PC from a pinned commit of your own BO2Rust checkout" | `registry/catalog/bo2rust/entry.json` | Accurate, but developer wording |

The "You'll need" list is shown on every visit, even when everything is done, and it
never shows the folder that was found. The found folder is shown only inside the setup
step "files" ("Found in …"), which is folded into Details once setup is complete.

### What blocks a one-click launch today

For a new player (not this Mac):
1. They need a BO2Rust source checkout plus Rust, Git and build tools (Windows also
   MSVC and libclang). nosblox installs none of them.
2. They must run BO2Rust's `t6-prepare` themselves and import its output folder. nosblox
   never runs prepare (ports-m4.md "Out of scope": no `--seed` or `t6-prepare recipe`).
3. Black Ops II must be in a real Steam library. Otherwise they type the path by hand.
4. A release bundle needs `NOSBLOX_CATALOG_DIR` set or it fails with `CATALOG_REQUIRED`
   (`bridge.rs`; "catalog packaging remains an open question").

For Emma on this Mac: nothing blocks Play in the dev build. Play was not clicked in this
investigation (gate 3 is not needed for reading, and nothing was launched).

## 2. Black Ops II files on this Mac

Verified on disk:

- **Copy A (used by nosblox):** `~/Games/SteamLibrary/steamapps/common/Call of Duty Black Ops II`
  - 4.1 GB: `zone/all` (incl. `common_mp.ff`, `mp_raid.ff`, `base.ipak`), `zone/english`,
    `sound`, `t6mp.exe`.
  - A hand-made `steamapps/appmanifest_202990.acf` (160 bytes, 2026-11-28 02:42) makes it
    look like a Steam library. Steam itself is not installed (`~/Library/Application Support/Steam` is absent).
- **Copy B:** `~/dev/bo2-owned`, 3.5 GB, `zone/` only, read-only folders. Not used by nosblox.

What nosblox searches:

- Default on macOS: only `~/Library/Application Support/Steam` (`detect.rs:571-573`) and the
  libraries its `libraryfolders.vdf` lists. That folder does not exist here.
- The running dev app (`nosblox-target-tauri/debug/nosblox-desktop`, pid 28075) was started
  with `NOSBLOX_STEAM_ROOT=/Users/amme/Games/SteamLibrary`. The bridge turns that into
  `--steam-root` in debug builds only (`bridge.rs` `fixture_override`). macos.md line 84-87
  describes this setup.
- The saved-folder file `~/Library/Application Support/nosblox/desktop/port-folders.json`
  does not exist: no game folder or source folder was ever saved through the UI.

Results:

- tested: `nosblox --steam-root ~/Games/SteamLibrary port-status bo2rust --json` → gameDir
  = Copy A, missing = none; runtime built and approved; prepared imported, complete,
  seeded, `client.skate_board` dropped.
- tested: `port-status bo2rust --game-dir ~/dev/bo2-owned` → also complete, no missing files.
- tested: `port-status bo2rust` with no root (like a release build) → gameDir null,
  both files reported missing. **This is the detection failure a real player would see.**
- not tested: the live app window (no screenshot taken), Windows, Play.

BO2Rust source folder: `~/dev/BO2Rust` exists and contains commit 5211c776 (HEAD is now
346c001f). It is not saved in nosblox's settings and is not needed again: the runtime is
already built. The build step would ask for it only for a new pin.

## 3. Manual "Locate game files"

| Need | Today |
| --- | --- |
| Locate option | Partly: a "Black Ops 2 folder" text box in the files step, shown only when detection fails |
| Native folder picker | Missing. No Tauri dialog plugin in `apps/desktop` |
| Validation | Yes: `port-status --game-dir` checks `zone/all/common_mp.ff` and `zone/all/mp_raid.ff` and lists missing ones; `prepare-verify` checks hashes before each launch |
| Persistence | Yes: `desktop/port-folders.json` (`gameDir`, `source`); a vanished folder is ignored |
| Clear feedback | Partial: lists missing paths; placeholder says `C:\…` on the Mac; no hint where Steam keeps BO2 |

Required for a proper picker: the Tauri dialog plugin (a new dependency: ADR plus Emma's
download approval, gate 1), a "Locate game files" button on the item page, and showing the
chosen or found folder with a "Change" link. The text box can stay as a fallback.

The BO2Rust source folder should not be shown to players. It only makes sense while each
PC must build BO2Rust itself; with a shipped binary the step disappears.

## 4. Current behaviour vs the intended experience

| Step Emma wants | Today |
| --- | --- |
| 1. Open nosblox | Works |
| 2. Select "Black Ops II · Rust port" | Works (card title from `tauri.ts`) |
| 3. Detect game | Works on Windows Steam; on Mac only with the debug override |
| 4. Locate if not found | Typed path only |
| 5. Play | Works once setup is done; setup needs source build + manual t6-prepare import |
| 6. One window | Works (Play = host: background server + 1 window) |
| 7. Multiplayer and lobbies | Lobby via CUSTOM GAMES in the window; same network only |
| 8. Invite Nostr friends | Built (slice 2 Invite/Join); the two-PC playtest JF8 still needs Emma's second PC |

## 5. Classification

**Already right**
- Play hosts behind the scenes and opens one window; the 2-window run is dev-only.
- Invite and Join with no typing (slice 2).
- Saved folders persist; prepared folder is verified before every launch.
- Build and approval happen once per pin, not per launch.

**Development-only, to hide or replace**
- Card description and "You'll need" lines (stale/static text).
- "Running: 1 server and 2 game windows" label for the play kind.
- The source-folder and Build steps, commit hashes and file hashes in the main flow
  (they already fold into Details once done, but show while unfinished).
- Detection via `NOSBLOX_STEAM_ROOT` on the Mac.

**Broken detection**
- macOS searches only `~/Library/Application Support/Steam`. Files copied anywhere else
  are never found by a normal build.

**Missing user-facing features**
- Native folder picker and an always-visible "Game files: <folder> · Change".
- Mac-correct path hint.
- Automatic preparation: today the player runs `t6-prepare` by hand and imports it.
- Release packaging of the catalog (`CATALOG_REQUIRED`).

**BO2Rust limits (not nosblox bugs)**
- No licence → no shipped binaries → each PC builds from source (E1).
- Preparation is BO2Rust's `t6-prepare`; nosblox is not allowed to run its recipe/seed today.
- Multiplayer is LAN only; WAN, relays and tunnels are out of scope (ports-m4.md); two
  players maximum; Raid map content.
- A server process is always required, even for one player.

## 6. Prioritized changes (for Emma's approval)

1. **Fix the wording (small, no gate).** Replace the card description, drop the static
   "You'll need" lines in favour of live status ("Game files found in …"), and relabel the
   play-kind session text. Keep tech facts in Details.
2. **Game folder: show it and let the player change it.** Always show the found folder
   with "Change"; add a native folder picker (needs the dialog plugin: ADR + gate-1
   download approval); fix the Mac placeholder and hint.
3. **Better Mac detection (no gate).** Also search common non-Steam folders, or simply
   rely on #2 and drop the debug-only override from Emma's normal use.
4. **Hide the build step from players.** Needs Emma's decision first: either (a) BO2Rust
   gets a licence or a private-distribution rule that lets nosblox ship pinned builds as a
   `pinned-release` (gate 1 per pin), or (b) keep source builds but make them automatic
   from a pinned git fetch (still needs the toolchain).
5. **Automate preparation.** Needs a spec change: let nosblox run `t6-prepare` itself from
   the player's BO2 files, instead of a manual import.
6. **Release packaging.** Ship the catalog inside the app bundle so a release build runs.
7. **Internet play (later milestone).** WAN connectivity is outside multiplayer-m3.md and
   ports-m4.md today; it needs its own spec.

Items 1–3 can be built inside the current scope. Items 4–7 each need an Emma decision or
a spec change.
