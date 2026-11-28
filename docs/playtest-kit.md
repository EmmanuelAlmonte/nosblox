# nosblox playtest kit: Mac app, two-PC SkyCraft, optional BO2Rust play

Version of 2026-11-28. For Emma. These are the checks only you can do.

- Every label in quotes is copied from the app's source code. Words that are not from our code say so: macOS and Windows prompts, in-game menus, Prism, SkyCraft chat.
- The Mac app and CLI are built from `main` at commit **6c1a391** (rebuilt 2026-11-28, 14:36 EST; RV5 merge on top of RV3 932019a and the RV2 and HX16 merges: "Game missing", the HX16 signature lines, no Repair offer while a game is missing; the CLI's installation lock no longer leaves files in the temp folder). Earlier builds today: 0c4c753 at 13:39, 993bb4a at 13:01, e907c0e at 10:43, and before that a stale 68cee59. If the coordinator gives you a newer build number, use that one.
- Guide 05 (ai-game-modding-guides) governs live playtest reports. That folder is not on the PC, so this kit uses the report shape of the old kit (2026-10-17).

Placeholders the coordinator fills in before you start:

| Placeholder | Meaning |
|---|---|
| `<MAC_IP>` | the Mac's LAN address: 10.0.0.118 on 2026-11-28 |
| `<PC1_IP>` | PC 1's LAN address: 10.0.0.197 on 2026-11-28 (`ipconfig`, Ethernet 3) |
| `<RELAY_URL>` | Emma's own relay: `wss://77.112.95.65` (Netstr; it requires NIP-42 sign-in (AUTH); its Let's Encrypt certificate for the IP address is valid to 2026-12-05, so run the playtests before then; since 2026-11-28; the LAN relay `ws://10.0.0.118:7777` was removed from both machines at Emma's request) |
| `<USB_FOLDER>` | `C:\Users\emman\Downloads\nosblox-pc2-components` on PC 1: the SKSE 2.3.1 and Address Library v13 archives under their exact pinned names, SHA-256 checked on 2026-11-28 |

---

## Decide first

Recommended default in [brackets].

0. **PC 1 has no Skyrim right now (checked 11:05 EST on 2026-11-28). Part B cannot start on PC 1 until this is fixed.** `G:\SteamLibrary\steamapps\common\Skyrim Special Edition` holds only nosblox's own files from the 2026-10-07 install (`.nosblox-owner.json`, `skse64_1_7_104.dll`, `skse64_loader.exe`, `Data\Scripts`, `Data\SKSE`); `SkyrimSE.exe` and the rest of the game are gone (folder changed 2026-11-20). `G:\SteamLibrary\steamapps` has no `.acf` manifest for any game, so Steam may not list that library. `nosblox games` finds no Skyrim. nosblox's own record still says SkyCraft is "deployed" there (transaction of 2026-10-07 03:04), although AGENTS.md says SkyCraft is not installed. nosblox's ledger and transaction folders are unchanged since 2026-10-07 03:04, so no nosblox command wrote there afterwards; what removed the game on 2026-11-20 is not known (consistent with a Steam uninstall, not confirmed). [You reinstall Skyrim Special Edition through Steam into the same folder (gate 1, a download). Then the coordinator checks the version before Part B: only 1.7.104.0 is supported, and Steam may give a newer one. If it is not 1.7.104.0, Part B stops on PC 1. Reinstalling under a live deployment record is fixture-tested only (backlog RV1, on the Mac): there, `uninstall` then restored the folder exactly. It was not tried on a real game.]
   - Because nosblox records SkyCraft as installed on PC 1, Part B's PC 1 steps that assume a fresh setup (B18 to B21, "Agree and set up") will not match: the page will show the installed state instead. The coordinator rewrites those steps once the reinstall is done and `status` is read again.
1. **The stray BO2Rust server on the Mac (pid 25090) has stopped** (gone at 13:39 EST on 2026-11-28; no agent here stopped it). It had started at 03:00 from a Codex app task in `~/Documents/Codex/2026-11-28/clone-and-launch-bo2rust-on-my` and was not a nosblox session. Nothing to decide unless it comes back.
2. **Which PC is PC 2?** It needs Windows, Steam and Skyrim Special Edition 1.7.104.0. The two-PC BO2Rust part also needs Black Ops II. [No default. Part B needs it.]
3. **Who sets up PC 2?** No agent can reach PC 2. [You, at PC 2.]
4. **Accounts on two PCs at once.** [Steam offline mode on PC 2. This is untested (README.md:41). Two Minecraft accounts, one per PC.]
5. **PC 1 identity.** Adding PC 2 as a friend publishes your friends list on the public relays. [Keep yours if its badge says "Key on this PC". PC 2 makes a new one. If PC 1 has none, make one there too.]
6. **Relays for Part B.** S8.2 asks for live relays. [The three public relays every new identity gets.]
7. **Firewall prompts (gate 4).** [Allow, only for the network type that machine is on now. Change no firewall setting by hand during this kit.]
   - Mac: the firewall is on. `t6-session` is already allowed. `dev-relay` is no longer needed (the relay is now Emma's own), so a prompt for it can be denied.
   - PC 1: Java (SkyCraft host) and `t6-session` (BO2Rust host). The app says "Allow it on private networks". PC 1's network "MONT2.4" (Ethernet 3) is Private on 2026-11-28, so that matches (macos.md:28 said Public; that is out of date).
8. **Mac keychain prompt.** [Click "Always Allow". Every rebuild of the app asks again (ADR 0011).]
9. **MP4: redo Build, Approve and Import in the Mac window?** The Mac did all three through the command line on 2026-10-26. The page has no button that redoes them (Known gaps 2). [No. Record what the page shows.]
10. **Part C scope.** [Run "Mac and PC 1" (MP8) only if Part A passes. Do "PC 1 and PC 2" (JF8) another day: PC 2 first needs Black Ops II, BO2Rust's source and crates, and libclang.]
11. **Uninstall SkyCraft at the end?** [Yes, on both PCs. Leave "Also remove AppData\Local\SkyCraft" unticked.]

## Gates at a glance

| Gate | Where in this kit |
|---|---|
| 1 Download | PC 2: `git clone`, `cargo fetch`, `npm ci`, any tool installer. PC 2: `SkyCraft-0.1.2.zip` (25,111,237 bytes) from `https://github.com/chasmlol/SkyCraft/releases/download/v0.1.2/SkyCraft-0.1.2.zip`, on "Download first" or "Agree and set up". Prism's first launch (Minecraft, Fabric, Java). Part C on PC 2: LLVM installer, BO2Rust's crates, BO2Rust source if cloned. |
| 2 First write to real Skyrim | "Agree and set up" on each PC. Back up the Skyrim folder first. |
| 3 Game launch | SkyCraft "Play". BO2Rust "Play", "Test on this PC (2 windows)" and "Join". Careful: "Play" on Home's "Jump back in" card also starts the game at once. |
| 4 Installs, system settings | Tool installs on PC 2. Every firewall prompt. |
| 5 Real payments | Not in this kit. Do not click "Tip" or "ϟ Tip creators". |

The Mac keychain prompt is yours only. It is not a numbered gate.

## Before you start: the coordinator does these

You don't need to do any of this. It is listed so you know what is ready.

**Mac** (24 GB RAM, macOS 26.7.2, Rust 1.95.0; now the main development machine)
- Done: `~/dev/nosblox` is at 6c1a391 (RV2 and HX16 merged at 62b9955, RV3 at 932019a, RV4 test fixes, RV5 merged at 6c1a391 with Emma's yes). `origin` has only e907c0e (the PC pushed it at 10:09 EST); the later commits are not pushed.
- Done: the command-line tool is built from 6c1a391 (`~/dev/nosblox-target/debug/nosblox`, 14:36 today). The relay binary in the same folder was not rebuilt; the relay running since 12:35 was left alone.
- Done: the whole Rust workspace passes on the Mac at 932019a (1336 passed, 0 failed, 11 ignored; clippy and fmt clean); Tauri at 0c4c753, three full runs, 149 passed, 1 ignored each.
- Done: `port-status bo2rust` finds Black Ops II at `/Users/amme/Games/SteamLibrary/steamapps/common/Call of Duty Black Ops II`, nothing missing. Runtime 5211c776 is built and approved.
- Done: the saved relay reads `wss://77.112.95.65`, private only, and nothing else (read from `relay-privacy.json` on 2026-11-28, 17:00 EST). PC 1 has the same single relay (coordinator).
- Done: your start script `~/dev/start-nosblox.sh`. The relay script `~/dev/start-relay.sh` is no longer needed.
- Done: the app was rebuilt from 6c1a391 at 14:36 with the current front end (unchanged since 932019a) (adds "Game missing · reinstall it", the "Signature" lines on the BO2Rust page and no Repair offer while a game is missing). This rebuild makes the keychain ask once (A4). See "Mac app build" below for what was checked.
- Nothing to do for the stray BO2Rust server: it has stopped (Decide first 1).
- Nothing to start for the relay: it is Emma's own, not on the Mac. The old LAN relay process (`dev-relay`, pid 32612) still runs on the Mac but is in neither machine's list.
- To do: recheck that the Mac is still at 10.0.0.118.

**PC 1**
- Done: `main` e907c0e is pushed to `origin` (PC reflog: "update by push", 10:09:46 EST), so PC 2 can clone it.
- Not done: the commits after e907c0e are not on `origin`, including the RV2 and HX16 code. Over SSH neither machine can sign in to GitHub (the PC's credential store needs your desktop session; `gh` has no valid token). PC 2 still gets e907c0e, which is enough for B3, but it then lacks RV2's "Game missing" handling that PC 1 has.
- Done: PC 1's checkout is at b20e538 (the coordinator fast-forwarded it and rebuilt both, 16:50 to 16:51 EST); clean tree. App `apps\desktop\src-tauri\target\debug\nosblox-desktop.exe` SHA-256 837b9a61…, embeds `index-KMnkVnRM.js`; CLI `target\debug\nosblox.exe` 91a41b79… (read over SSH, 2026-11-28, about 17:30 EST). Earlier: 932019a at 13:23 (app a0abfdb1…, CLI d401b815…). The commits since 932019a change Windows behaviour only in tests (RV6, RV7); RV5 is unix-only. With SkyCraft still recorded as installed and the game gone, the window should now say "Game missing · reinstall it" instead of "Game updated" (not seen: no agent can run the window).
- Done (earlier run): this code passed on PC 1 in an unelevated session after the TV6 merge: root 1437 passed, Tauri 177, vitest 1385, fmt and clippy clean (backlog TV6; the commits since are docs only). That covers the fixture install/uninstall and crash-injection tests gate 2 needs.
- Not valid over SSH: a re-run on 2026-11-28 over SSH failed 7 CLI and 31 Tauri tests. The failures read showed `ELEVATED_REFUSED`/`ELEVATED_PROCESS`, but not every failure message was checked. A later run hung in one `deploy` test and was stopped. Windows SSH sessions run elevated (High Mandatory Level), and nosblox refuses elevated runs by design. fmt and clippy were clean.
- To do, at the PC's own desktop: start the app with its DevTools port on, for P3. An agent cannot start it over SSH for the same reason (nosblox refuses to run elevated).
- Done: `<PC1_IP>` is 10.0.0.197; the network profile is Private (read-only check).
- Done: your data folder holds a Nostr identity of kind `local`, so its badge should say "Key on this PC" (Decide first 5: keep it).
- Done: all three archives are in nosblox's cache: SkyCraft 0.1.2 (25,111,237 bytes, 1133ecde…), SKSE 2.3.1 (952,607 bytes, 7bad616e…), Address Library v13 (6,640,552 bytes, be0c7c07…); SHA-256 match `manifests/components.json`.
- Done: both archives copied into `<USB_FOLDER>` under their exact pinned names; SHA-256 checked after the copy.
- Part C only (needs an unelevated session at PC 1; an agent's SSH session is elevated and nosblox refuses it): build BO2Rust 5211c776 in your data folder. It still holds the older d60deaa7 build (MODLOG.md:643). The approval click stays yours (C3). Confirm that the imported prepared folder's digest starts `1167dc4b`.

**Mac app build** (checked by the coordinator over SSH, 2026-11-28)
- Built from: `main` 6c1a391, clean tree (RV5 merge; the app crate does not link `nosblox-core`, it runs the CLI, so RV5 reaches the app through the CLI). Earlier today: 0c4c753 at 13:39, 993bb4a at 13:01, e907c0e at 10:43; before that the stale 68cee59.
- Front end: `npm run build` on the PC at 932019a; vitest 1392 passed in 47 files, typecheck and lint clean there. Copied to the Mac; SHA-256 match on both sides: `index.html` f9cfc8b2…, `assets/index-KMnkVnRM.js` 3fec90bc…, `assets/index-DFqR40D8.css` 18c94733….
- App: `cargo build --locked --offline --features tauri/custom-protocol` (embeds the front end), 14:36. The binary names `index-KMnkVnRM.js` and no longer `index-CFBwNaZF.js`; the front-end files' SHA-256 still match the three above. SHA-256 of `~/dev/nosblox-target-tauri/debug/nosblox-desktop`: 0a15261a… (0c4c753 build: d157123d…).
- CLI: `cargo build --locked --offline -p nosblox-cli`, 14:36, same tree; it contains RV5's new lock message. SHA-256 of `~/dev/nosblox-target/debug/nosblox`: f3f56493… (0c4c753 build: bc5aa697…). App and CLI were replaced together, as macos.md asks for RV5; neither was running.
- Checked: Tauri 149 passed, 1 ignored (three runs); `port-status bo2rust --steam-root ~/Games/SteamLibrary` (as the app passes it) with the new CLI finds Black Ops II, nothing missing, 5211c776 built and approved, prepared folder 1167dc4b…; its signature line reads "No source signature fact recorded yet: prepare records it from the checkout."
- Not checked: the window itself and the keychain prompt. An SSH session has no window server. Those are A4 to A7.

**P3 tricks (unverified; the coordinator tries them before you watch)**
- Screen crash, in the DevTools console on Home: `Object.fromEntries = () => { throw new Error('P3 screen crash test'); };` then click "Discover". `discoverCounts` calls `Object.fromEntries` while rendering inside the screen boundary (CatalogScreens.tsx; App.tsx).
- Window crash: `Array.prototype.at = function () { throw new Error('P3 window crash test'); };` then click any rail item. `SignerApprovalProvider` calls `dialogs.at(-1)` while rendering, outside the screen boundary (SignerApprovalBanner.tsx). React or Tauri may also call `.at` and blank the window. If no safe trigger works, the result is "window crash screen not reachable without a test hook".

**Collected by the coordinator, not you:** the commit on the Mac and PC 1, `port-status`, session logs and `codeScan` on the Mac and PC 1, the PC 1 window title from PowerShell, and PC 1's Minecraft log lines.

**PC 2:** nothing. No agent can reach it.

---

## Part A: at the Mac (MP4, MP7)

29 steps. A7 and A11 to A14 are optional.

### Start the app and unlock your identity (MP4)

**A1.** On the Mac, open Terminal (standard macOS app).

**A2.** Run this one command. It starts the app.

```bash
~/dev/start-nosblox.sh
```

- Expect: Terminal shows log lines and stays busy. A window named "nosblox" opens.
- Keep this Terminal window open. Closing it closes the app.
- If Terminal says "no such file" or "permission denied", tell the coordinator.

**A3.** If macOS asks (or already asked, before you sat down) whether "dev-relay" may accept incoming network connections, click "Allow" or "Deny" (standard macOS wording; Decide first 7). nosblox no longer uses that relay, so "Deny" loses nothing.
- Gates: 4 (system setting).
- Record this: whether the prompt appeared, and what you clicked.

**A4.** Find the macOS keychain dialog. It names "nosblox identity key" (that name is from our code; the rest is standard macOS wording).
- Expect: a password box and the buttons "Always Allow", "Deny" and "Allow" (standard macOS wording).

**A5.** Type your Mac login password in the dialog.

**A6.** Click "Always Allow" (Decide first 8).
- Expect: the dialog closes. The nosblox window shows the rail: "Home", "My games", "Discover", "Play together", "Profile".
- If you clicked "Deny" by mistake: "Profile" shows "macOS kept your key locked. Your identity is still saved. Allow nosblox when the keychain asks, then try again." Click "Retry".
- Record this: that the prompt appeared, and which button you clicked.

**A7.** Optional: confirm the checkout's commit. (This checks the source folder, not the app file; the coordinator checks the app build.) Press Cmd+N for a second Terminal window, then run:

```bash
git -C ~/dev/nosblox log -1 --oneline
```

- Then run:

```bash
git -C ~/dev/nosblox merge-base --is-ancestor 6c1a391 HEAD && echo ok
```

- Expect: the first line names 6c1a391 or a later commit, and the second command prints `ok`.
- Record this: the whole first line.

**A8.** In nosblox, click "Profile".
- Expect: the "Nostr identity" panel with the badge "Key on this PC".
- If you see "Create new" and four other choices instead, stop and tell the coordinator. The saved identity was not found.
- Known: the hint under it says "protected by your Windows account". That is wrong on a Mac (Known gaps 5).
- Record this: the badge text.

**A9.** Click "Advanced: your public key (npub)".
- Expect: your npub and a "Copy npub" button.
- Record this: the first 12 characters of the npub.

### Check the relay address (MP4)

**A10.** On "Profile", click "Advanced: relays".
- Expect: a "Relays" panel with "Private only: nosblox contacts only your private relays." One box holds `wss://77.112.95.65` with "Private — don't publish" ticked. "I understand" belongs to unencrypted `ws://` relays, so it should not be needed here.
- If it shows `ws://10.0.0.118:7777` or `ws://10.0.0.32:7777` instead, stop and tell the coordinator. The saved file was already corrected, so this means the app reads another file.
- Record this: the relay addresses shown.

### Optional: today's new window parts

These need the rebuilt app (Before you start). If a label is missing, record "not there"; that is not your fault.

**A11.** On "Profile", find the "Online status" panel. If its "Online status" switch is on, read the line under it.
- Expect: "Friends' status reaches you through 1 of 1 relays."
- If the relay is not running: "1 relay does not carry it". Click it. Expect `wss://77.112.95.65` and "Not connected for friends' status right now.", plus a "Check again" button.
- Do not turn the switch on just for this check.
- Record this: the line you saw, or "switch off".

**A12.** Click "My games", then click "Updates".
- Expect: the heading "Updates" and "An update runs on the game page, with the same review and consent screen as a first setup. This page changes nothing."
- Expect: one row per installed entry, each with a badge such as "Matches the listed version", "Newer version listed" or "Not a listed version". Or, if nothing is installed: "Nothing from the catalog is installed on this PC."
- Record this: each row's name and badge.

**A13.** Click "← My games".

**A14.** Click "Play together". Look at the "Invites" panel.
- Expect: no "Reset signaling clock" button. It shows only after a `SIGNAL_CLOCK_BEHIND` refusal ("Your PC clock is behind the time nosblox last saw, so nothing was sent or synced. …").
- If you do see it: don't click it. Record the text and tell the coordinator. Never change the Mac's clock for this test.
- Record this: "no button", or the exact text.

### The BO2Rust page (MP4)

**A15.** Click "Discover".
- Expect: a "Rebuilt classics" shelf with the tile "Black Ops II · Rust port".

**A16.** Click the "Black Ops II · Rust port" tile.
- Expect: the heading "Black Ops II · Rust port" and a "Play" button you can click. "Play" is on only when the four setup steps are done. The coordinator checked all four today.
- Expect under "What nosblox checked": "You approved this version".
- No consent screen appears: this runtime was approved on 2026-10-26 and its files have not changed.
- If the button says "Set up" instead: click it, note the step it shows, and stop. Tell the coordinator.
- Record this: "Play on" (or the step shown), and every line under "What nosblox checked".

### Two-window test (MP7)

**A17.** Click "Profile".

**A18.** Under "Developer mode", tick "Show test controls".
- Expect: "Off by default. Adds Test on this PC (2 windows) to the BO2Rust page. Only this device."

**A19.** Click "Discover", then the "Black Ops II · Rust port" tile. (The page reads the switch when it opens.)
- Expect: the line "The test starts 1 server and 2 game windows on this PC that join each other. Stop ends all three." and the button "Test on this PC (2 windows)".

**A20.** Click "Test on this PC (2 windows)".
- Gates: 3 (game launch).
- Expect: "Starting…", then "Running: 1 server and 2 game windows." Two game windows open.

**A21.** Look at both game windows. Listen for sound.
- Record this: what each window shows (map, HUD, gun), and whether you hear sound.

**A22.** In the nosblox window, click "Stop".
- Expect: "Stopping…", then "Stopped." Both game windows close.
- Known on the Mac: the windows end with code 143 and the server with code 1 (macos.md:88-91). The coordinator reads the logs.
- Record this: whether "Stopped." appeared, and any red error text, copied exactly.

### Host window (MP4 Host, MP7)

**A23.** Click "Play".
- Gates: 3 (game launch).
- Expect: "Opening lobby…", then "In your lobby · friends can join with an invite." One game window opens.

**A24.** If macOS asks whether "t6-session" may accept incoming connections, click "Allow" or "Deny" (standard macOS wording; Decide first 7). It is already allowed, so this prompt should not appear.
- Gates: 4.
- Record this: whether the prompt appeared, and what you clicked.

**A25.** In the game window, open ONLINE (in-game word, not our code).

**A26.** Open CUSTOM GAMES (in-game word).
- Expect: a lobby with you in it.
- Record this: what the lobby shows, such as the player count.

**A27.** In the nosblox window, click "Stop".
- Expect: "Stopped." The game window closes.
- Record this: whether "Stopped." appeared, and any error text.

**A28.** Leave the app open if you go on to Part C. Otherwise quit it with Cmd+Q in the nosblox window.

**A29.** Tell the coordinator "Part A done". It reads the logs over SSH.

### What to record for Part A

A3 relay firewall prompt. A6 keychain prompt and your click. A7 commit line. A8 badge. A9 first 12 npub characters. A10 relay addresses. A11, A12, A14 if run. A16 "Play on" and "What nosblox checked". A21 both windows and sound. A22 and A27 Stop results. A24 firewall prompt. A26 lobby text.

---

## Part B: two Windows PCs (S8.2 with S6.4 and P3)

92 steps. B47 to B49 and B82 to B84 are optional.

PC 1 is the main PC. Use a normal PowerShell window, never "Run as administrator": nosblox refuses elevated runs.

### Set up PC 2 (at PC 2)

**B1.** Check which tools PC 2 has.

```powershell
git --version; rustc --version; node --version
```

- Expect: three version lines. PC 1 uses Rust 1.99.0 (the minimum is 1.93) and Node v24.22.2.
- Also needed: Visual Studio Build Tools with the C++ workload, and the WebView2 runtime (built into Windows 11).
- If a tool is missing, installing it is yours.
- Gates: 1 and 4, only if you install something.
- Record this: the three lines, and what you installed.

**B2.** Clone the private repo. This signs in to GitHub as you.

```powershell
git clone https://github.com/EmmanuelAlmonte/nosblox.git "$env:USERPROFILE\nosblox"
```

- Gates: 1 (download from your private GitHub repo).

**B3.** Check the commit.

```powershell
git -C "$env:USERPROFILE\nosblox" log -1 --oneline
```

- Then run:

```powershell
git -C "$env:USERPROFILE\nosblox" merge-base --is-ancestor e907c0e HEAD; if ($?) { "ok" }
```

- Expect: the first line names e907c0e or a later commit, and the second command prints `ok`. If not, tell the coordinator before you go on.
- Record this: the line.

**B4.** Download the Rust dependencies. Sizes were not measured.

```powershell
Set-Location "$env:USERPROFILE\nosblox"
cargo fetch --locked
cargo fetch --locked --manifest-path apps\desktop\src-tauri\Cargo.toml
```

- Gates: 1 (download from crates.io).

**B5.** Download the desktop app's npm dependencies.

```powershell
Set-Location "$env:USERPROFILE\nosblox\apps\desktop"
npm ci
```

- Gates: 1 (download from the npm registry).

**B6.** Build the command-line tool.

```powershell
Set-Location "$env:USERPROFILE\nosblox"
cargo build --locked --offline
```

- Expect: `Finished`. If cargo says a package is missing offline, stop: fetching it is gate 1.

**B7.** Check Skyrim (read-only).

```powershell
.\target\debug\nosblox.exe games
```

- Expect: `"game_id": "skyrim-se"`, `"file_version": "1.7.104.0"` and `"supported": true`. Anything else: stop. nosblox refuses other Skyrim builds.
- Record this: those three values.

**B8.** Start the app. Keep this PowerShell window open: it shows the app's log.

```powershell
Set-Location "$env:USERPROFILE\nosblox\apps\desktop"
npm run tauri -- dev
```

- Expect: the first start compiles for many minutes. Then a window titled "nosblox" opens.
- If you see `Downloading` or `Updating crates.io index`, that is gate 1. Ctrl+C stops it.

**B9.** On PC 1, copy `<USB_FOLDER>` to a USB stick.

**B10.** On PC 2, copy the two archives from the stick into your Downloads folder.
- Expect: one `.7z` (SKSE, 952,607 bytes) and one `.zip` (Address Library, 6,640,552 bytes).

### Install SkyCraft (on PC 1, then on PC 2)

Do B11 to B30 on each PC. SkyCraft is not installed on either PC now. Both need it: the host to send an invite, the guest to join.

**B11.** In nosblox, click "My games".
- Expect: under "Games on this PC", the tile "Skyrim Special Edition". Its line ends with the game's folder path.
- Record this: the folder path.

**B12.** Back up that whole folder to another drive.
- Gates: 2 needs this backup first.
- Record this: "backup done" and where.

**B13.** Start Steam and sign in. On PC 2, use Steam offline mode (Decide first 4).
- Without Steam running, Skyrim restarts without SKSE (milestone 1 finding).

**B14.** In nosblox, click "Discover".

**B15.** Click the "SkyCraft" tile under "Mods".
- Expect: the heading "SkyCraft" and the button "Set up".

**B16.** Click "Set up".
- Expect: the steps "Your game", "Get the files", "Review and agree", "Install", "Play". "Your game" has a tick.
- The steps are not buttons: the page shows the first step that is not done and moves on by itself.
- On PC 1, "Get the files" should also have a tick (both files in its cache), so the page opens on "Review and agree".

**B17.** PC 2 only, on "Get the files": wait about 3 seconds.
- Expect: "Watching your Downloads, Vortex and Mod Organizer 2 download folders. nosblox checks every 3 seconds." Then, for each file: "Found in your Downloads folder and checked." The page moves on to "Review and agree".
- If nothing is found: drag each file onto the window ("Already downloaded? Drag the .7z or .zip file onto this window.").

**B18.** On "Review and agree", read the "Download" card under "Here’s exactly what will happen".
- Expect on PC 1: "Nothing to download" (if the ZIP is still in its cache).
- Expect on PC 2: "SkyCraft-0.1.2.zip", "25,111,237 bytes", "From https://github.com/chasmlol/SkyCraft/releases/download/v0.1.2/SkyCraft-0.1.2.zip".

**B19.** PC 2 only, if the "Download first" button shows: click "Download first".
- Gates: 1 (download of `SkyCraft-0.1.2.zip`, 25,111,237 bytes, from the GitHub release above).
- Expect: "Downloading…", then a list of what each file can do under "What this code can do".

**B20.** Read the "Runs on this PC" card and the list under "What this code can do".
- Expect: "N program files need your approval" and each file's list, for example "This file can:" then "use the network". "Agree and set up" stays off until every list shows.
- New since TV6 (e907c0e): a file is approved by its content, not by its name. On the real SkyCraft archive the CLI found three approvals: the outer zip, `SkyCraft.dll` and `SkyCraft-Minecraft.zip` (new; VA33, read-only). So this list may name `SkyCraft-Minecraft.zip` even on PC 1, where SkyCraft was approved before. Not checked: `nosblox plan skycraft` cannot run on PC 1 while its Skyrim is missing (Decide first 0), and nobody has seen this in a window yet.

**B21.** Click "Agree and set up". This one click downloads what is listed (if not done yet), approves the listed program files and writes your Skyrim folder.
- Gates: 2 (first write to real Skyrim). Gate 1 on PC 2 if B19 did not run.
- Expect: "Installing through the nosblox CLI. Changes roll back if any step fails." Then "Installed and verified. Every change is recorded." Then the "Play" step: "Ready to play."
- Record this: the last line you saw.

**B22.** Click "← Back to SkyCraft".

**B23.** Click "Details".

**B24.** Read "What Play starts".
- Expect: the full path of the program Play starts. This is the exact launch command gate 3 asks for.
- Record this: the path.

**B25.** First launch (needed on PC 2 for the Minecraft sign-in; optional on PC 1): click "Play".
- Gates: 3 (game launch). Gate 1: on first launch, bundled Prism may download Minecraft, Fabric and Java.
- Expect: "Launching through the nosblox CLI. This stays active until the game exits." Skyrim starts.

**B26.** Sign in to your Microsoft account in Prism when it asks (Prism's own window). Use a different Minecraft account on each PC (Decide first 4).

**B27.** Wait until SkyCraft has loaded in Skyrim.

**B28.** Quit Skyrim.
- Expect in nosblox: "Session ended. The CLI collected the available logs."

**B29.** Optional check of the install (read-only). On PC 1 the coordinator runs this.

```powershell
.\target\debug\nosblox.exe status
```

- Expect: `skycraft`, version `0.1.2`, `"state": "deployed"`.

**B30.** Note any error text you saw in B11 to B28.
- Record this: each error, copied exactly, with its step number.

### Identity and friends (both PCs)

**B31.** Click "Profile".
- Expect on PC 1: under "Nostr identity", the badge "Key on this PC". If it says "Signer app" or "Watch-only", invites will not work: stop and tell the coordinator.
- Expect on PC 2 (and on PC 1 if it has no identity): five choices, the first "Create new".

**B32.** Only where there is no identity: click "Create new".
- Expect: the dialog "Back up identity".

**B33.** Type a password of at least 8 characters into "Password".

**B34.** Type it again into "Repeat password".

**B35.** Click "Export backup".
- Expect: an "Encrypted backup" box and "Anyone with this backup and its password controls your identity. Store it offline."

**B36.** Click "Copy backup", and paste it somewhere offline. For a throwaway test identity you may skip this.

**B37.** Click "Close".

**B38.** Click "Advanced: your public key (npub)".

**B39.** Click "Copy npub".
- Expect: the button reads "Copied".

**B40.** Paste the npub into a text file on the USB stick, for the other PC.

**B41.** Click "Advanced: relays".
- Expect: `wss://relay.damus.io`, `wss://nos.lol` and `wss://relay.primal.net`, and no line starting "Private only:". PC 1 may list others; if none of these three is there, tell the coordinator.
- Record this: the relay list.

**B42.** Click "Play together".

**B43.** In the "Friends" panel, click "Add friend".

**B44.** Paste the other PC's npub into "Add friend (npub/nprofile)".

**B45.** Type "PC 1" or "PC 2" into "Nickname (optional)".

**B46.** Click "Add".
- Expect: the friend appears in the list, under their profile name or your nickname.
- Do B31 to B46 on both PCs. Invites are accepted only from people you follow.

Optional now, needed in Part C: B47 to B49.

**B47.** Click "Profile", then turn on the "Online status" switch.

**B48.** Under "Share my status with", tick the other PC's name.
- Expect: "1 of 64". Above it: "Friends' status reaches you through N of M relays." If a line says "1 relay does not carry it" (or more), click it and record the reason shown.

**B49.** After both PCs did B48: click "Play together".
- Expect: the friend shows "Online". A miss here does not fail S8.2.
- Record this: what the friend line shows, and the B48 relay line.

### P3: window title and crash screens (PC 1 only)

No gate: nothing is written and nothing launches. The real app has no crash button, so the coordinator triggers each crash through DevTools while you watch.

**B50.** Look at the title bar of the nosblox window.
- Expect: exactly "nosblox". No "Mock data" badge in the rail.
- Record this: the title text.

**B51.** Tell the coordinator "P3 screen crash", and watch the window.
- Expect: "This screen stopped working", "An unexpected error interrupted it. The rest of nosblox still works.", the buttons "Try again" and "Reload window", and a closed "Technical details". The rail still works.
- Record this: the heading, and whether the rail still worked.

**B52.** Click "Technical details".
- Expect: text that contains `P3 screen crash test`.
- Record this: yes or no.

**B53.** Click "Reload window". ("Try again" shows the same screen again while the trick is active. That is expected.)
- Expect: the normal app.

**B54.** Tell the coordinator "P3 window crash", and watch the window.
- Expect: "nosblox ran into a problem", one "Reload window" button and "Technical details".
- Record this: the heading. If nothing changes, or the window goes blank, record exactly that. A blank window is a finding about the trick, not proof of a product bug.

**B55.** Click "Reload window".
- Expect: the normal app.

### Invite and join SkyCraft (S6.4 and S8.2)

PC 1 hosts. PC 2 joins. Both on the same home network. Note the clock time at B63 and B65.

**B56.** PC 1: click "Discover", then the "SkyCraft" tile.

**B57.** PC 1: click "Play".
- Gates: 3. Gate 1 too if this is PC 1's first launch (B25 skipped): Prism may download Minecraft, Fabric and Java.
- Expect: Skyrim starts. nosblox shows "Launching through the nosblox CLI. This stays active until the game exits."

**B58.** PC 1: in Skyrim, load a save.

**B59.** PC 1: open the Minecraft world to LAN from SkyCraft's chat. This command comes from the old kit and is unverified on Minecraft 26.3. If it is refused, type `/publish` alone and note the port it prints.

```text
/publish false survival 25565
```

- Expect: a chat line with the port.
- Record this: the chat line, exactly.

**B60.** PC 1: if Windows asks about Java, choose per Decide first 7. Standard Windows wording: it says it "has blocked some features of this app", with network-type boxes and "Allow access".
- Gates: 4.
- Record this: whether it appeared, which boxes were ticked, and what you clicked.

**B61.** PC 1: switch to nosblox. On the SkyCraft page, click "Invite".
- Expect: the dialog "Invite friends to SkyCraft" and "Choose who to invite."

**B62.** PC 1: tick PC 2's name.

**B63.** PC 1: click "Send invite".
- Expect: "Invite sent to <PC 2's name>."

**B64.** PC 1: click "Done".

**B65.** PC 2: click "Play together". In the "Invites" panel, click "Sync".
- Expect: under "Received": "<PC 1's name> invited you to SkyCraft".
- If you see "Reset signaling clock" instead: don't click it. Record the text and tell the coordinator.
- Record this: the minutes between B63 and this line.

**B66.** PC 2: click "Accept".
- Expect: "Invite from <PC 1's name> accepted." The SkyCraft page opens.

**B67.** PC 1: click "Play together".

**B68.** PC 1: in "Invites", click "Sync".
- Expect: under "Sent": "SkyCraft · <PC 2's name>" and "<PC 2's name> accepted", with a "Send join details" button.

**B69.** PC 1: click "Send join details".
- Expect: the dialog "Send join details to <PC 2's name>".

**B70.** Under "Join using", click "Address". (It opens on "Game link".)

**B71.** Click "Find LAN addresses". "Port" should say 25565; if B59 printed another port, type that first.
- Expect: one or more address buttons, such as `<PC1_IP>`.

**B72.** Click your LAN address.
- Expect: it fills "IP address".

**B73.** Click "Send join details".
- Expect: "Join details sent to <PC 2's name>."

**B74.** PC 2: in "Invites", click "Sync".
- Expect: "SkyCraft · <PC 1's name>", "Ready to join", and the address, such as `<PC1_IP>:25565`.
- Record this: the "Ready to join" line and the address.

**B75.** PC 2: click "Check connection".
- Expect: "Reachable (N ms)". "Connection timed out" usually means the host's firewall; "Connection refused" means the world is not open on that port.
- Record this: the text, exactly.

**B76.** PC 2: click "Open SkyCraft".

**B77.** PC 2: click "Play".
- Gates: 3.

**B78.** PC 2: in Skyrim, load a save.

**B79.** PC 2: in SkyCraft's chat, join with the address from B74 (old-kit command, unverified):

```text
/join <PC1_IP>:25565
```

- Expect (SkyCraft 0.1.2's own messages, unverified): "Joining …", then "Joined <address>. Type /leave to go back to your own world."
- Record this: the chat lines, exactly.

**B80.** Both: check that you see each other in the host's Minecraft world.
- Record this: yes or no, and what you saw.

**B81.** PC 2: in nosblox, "Play together", click "Mark as joined".
- Expect: "Marked SkyCraft as joined." The invite then reads "SkyCraft · <PC 1's name> · Joined".
- Record this: the line.

Optional revoke check: B82 to B84.

**B82.** PC 1: send one more invite (B61 to B64).

**B83.** PC 1: under "Sent", click "Revoke".
- Expect: "Invite to <PC 2's name> revoked."

**B84.** PC 2: in "Invites", click "Sync".
- Expect: "SkyCraft · <PC 1's name> · Revoked".
- Record this: the B83 and B84 lines.

**B85.** Both: quit Skyrim.
- Expect in nosblox: "Session ended. The CLI collected the available logs."

**B86.** PC 2: copy the join lines from Minecraft's log. The coordinator does the same on PC 1. The log path comes from the old kit and is unverified.

```powershell
Select-String -Path "$env:LOCALAPPDATA\SkyCraft\Prism\instances\SkyCraft\.minecraft\logs\latest.log" -Pattern 'SkyCraft: (joining|/join|/leave|disconnected)|Local game hosted'
```

- Record this: the output. It holds IP addresses: keep it private.

### Uninstall and restore check (both PCs)

**B87.** Check that Skyrim is closed.

**B88.** Open the SkyCraft page ("Discover", then "SkyCraft").

**B89.** Click "Remove".
- Expect: the dialog "Remove SkyCraft?" with "Remove puts every file back exactly as it was before nosblox set up SkyCraft. Your saves and logs are kept." and an unticked "Also remove AppData\Local\SkyCraft".

**B90.** Click "Yes, remove". Leave "Also remove AppData\Local\SkyCraft" unticked.
- Expect: "SkyCraft is removed. Every file nosblox changed is back exactly as it was."
- Record this: the line, per PC.

**B91.** Click "Details".

**B92.** Click "Check the files again".
- Expect: "Verified restored: N baseline files, M touched paths." Files Skyrim made during play are kept and do not fail this check (MODLOG.md:166-174).
- Record this: the whole line, per PC.

---

## Part C (optional): BO2Rust across machines (MP8, then JF8 and P4.8)

47 steps: C1 to C30 for MP8 (C28 and C30 optional), C31 to C47 for JF8.

### What must be true first

- MP8 depends on MP7: run "Mac and PC 1" only if Part A passed.
- JF8 depends on JF7. JF7's last open item, "one kill each", is meant to close in JF8 or a one-PC rerun (backlog.md JF7).
- Every machine runs BO2Rust 5211c776, built and approved on that machine, with a prepared folder whose digest starts `1167dc4b`. The coordinator checks PC 1 and the Mac; on PC 2, the page tells you.
- The relay `<RELAY_URL>` is private on every machine in the run. The Mac and PC 1 already list it, and only it (2026-11-28).
- Firewall: `t6-session` is already allowed on the Mac. Windows may ask about `t6-session` on a PC host. Gate 4, yours.
- All machines on the same home network. A Tailscale address (100.64.x.x) is refused by design.
- PC 2 only: BO2Rust's build runs cargo offline, so PC 2's cargo cache must already hold BO2Rust's crates (C34).

### Mac and PC 1 (MP8): the Mac hosts, PC 1 joins

**C1.** PC 1: click "Discover", then the "Black Ops II · Rust port" tile.
- Expect: "Play", or "Set up" if the 5211c776 build still needs your approval.
- If it shows "Play", skip to C4.

**C2.** PC 1: click "Set up".
- Expect: the step "Review and agree" with "Here’s exactly what will happen" and "These files will run on this PC:", each file's size and SHA-256.
- Expect under each file: "This file can:" and a list, for example "use the network". This is new since TV7 (merged today).
- Expect one comparison line per file, either "No earlier approved version of this file to compare with." or "nosblox could not compare this file with the version you approved before." The second one means nosblox's reader changed since the last approval (`analyzer-changed`). Neither is an error.
- Record this: each file's list and comparison line.

**C3.** PC 1: click "Agree and approve". This approves running these exact files on PC 1. It is consent, not a safety check.
- Expect: "Approving…", then "You approved these files."
- Record this: the line.

C4 to C9 check PC 1's relay; it should already be there. If the box from C7 already holds `<RELAY_URL>` with "Private — don't publish" ticked, skip to C10.

**C4.** PC 1: click "Profile".

**C5.** PC 1: click "Advanced: relays".

**C6.** PC 1: click "Add relay".
- Expect: a new empty relay box.

**C7.** PC 1: type `<RELAY_URL>` into the new box.
- Expect: no "This relay is unencrypted" warning, because the address starts with `wss://`. (For a `ws://` address the warning and "I understand" appear.)

**C8.** PC 1: only if "I understand" is shown, tick it.

**C9.** PC 1: click "Save relays".
- Expect: "Saved to N of M relays." The public relays stay.

**C10.** Friends: if the Mac and PC 1 are not in each other's "Friends" list yet, add each other (B38 to B46). Give each npub to the coordinator; it puts it in a text file on the other machine for you to paste. Already there (coordinator, 2026-11-28): PC 1's npub on the Mac in `~/Desktop/nosblox-friend-PC1.txt`, the Mac's npub on PC 1 in `Desktop\nosblox-friend-Mac.txt`.

**C11.** Both machines: share status with each other (B47 and B48).

**C12.** Mac: click "Discover", then the "Black Ops II · Rust port" tile.

**C13.** Mac: click "Play".
- Gates: 3.
- Expect: "In your lobby · friends can join with an invite." One game window.

**C14.** Mac: in the game window, open ONLINE, then CUSTOM GAMES (in-game words).

**C15.** PC 1: click "Play together".
- Expect: the Mac's friend line reads "Playing BO2Rust".
- Record this: the line.

**C16.** Mac: on the BO2Rust page, click "Invite".
- Expect: the dialog "Invite friends to BO2Rust".

**C17.** Mac: tick PC 1's name.

**C18.** Mac: click "Send invite".
- Expect: "Invite sent to <PC 1's name>."

**C19.** PC 1: in "Invites", click "Sync".
- Expect: "<Mac's name> invited you to BO2Rust".

**C20.** PC 1: click "Accept".
- Expect: "Invite from <Mac's name> accepted." The BO2Rust page opens.

**C21.** PC 1: click "Play together" and wait.
- Expect within about 10 seconds (6.1 s in the JF7 follow-up): "BO2Rust · <Mac's name> is hosting a lobby", "Ready to join", and `<MAC_IP>:<port>`.
- The Mac's "Sent" list reads "<PC 1's name> accepted. Join details are sent automatically while you host.", then "Join details sent".
- If it shows "Update required: …" or "Hash mismatch" instead: the builds or prepared folders differ. Stop and record the line.
- Record this: the seconds from C20 to "Ready to join".

**C22.** PC 1: click "Join".
- Expect: the dialog "Join <Mac's name>'s BO2Rust lobby?"

**C23.** PC 1: click "Join" in the dialog.
- Gates: 3.
- Expect: "Joining: Connecting to your friend at <MAC_IP>:<port>… Building the world can take 1–2 minutes." Then "Joined: Joined your friend's lobby at <MAC_IP>:<port>." In JF7 the window came after 69 s and the lobby after 87 s.
- If it fails, the page shows one plain line, for example "Can't reach your friend's PC. Use the same network; the host may need to allow BO2Rust in Windows Firewall." (with a Mac host, it means the macOS firewall).
- Record this: the time to the window, the time to the lobby, and any failure line exactly.

**C24.** Both: look at the lobby.
- Expect (in-game): 2 players; PC 1 is not the host.
- Record this: the roster you see.

**C25.** Mac: start the match from the lobby (in-game START MATCH).
- Expect (in-game): both reach CHOOSE CLASS, then the match.

**C26.** Play until each of you has one kill. Listen on the Mac.
- Record this: a kill each (yes or no), sound on the Mac (yes or no), anything odd.

**C27.** PC 1: click "Stop".
- Expect: "Stopped." The Mac keeps playing.

**C28.** Optional late join: repeat C16 to C23.
- Expect: PC 1 lands straight in CHOOSE CLASS.
- Record this: yes or no, and the time.

**C29.** Mac: click "Stop".
- Expect: "Stopped." on the Mac. On PC 1, the invite reads "BO2Rust · <Mac's name> · Revoked". Within about 10 seconds both friend lines read "Online".
- Record this: the PC 1 invite line and both presence lines.

**C30.** Optional second run: PC 1 hosts, the Mac joins. Repeat C12 to C29 with the machines swapped. Windows may ask about `t6-session` on PC 1.
- Gates: 3, and 4 for the Windows firewall prompt.

### PC 1 and PC 2 (JF8, P4.8): PC 1 hosts, PC 2 joins

Do this only with PC 2 ready for BO2Rust (Decide first 10).

**C31.** PC 2: get libclang. The app's own advice: install LLVM for Windows from https://github.com/llvm/llvm-project/releases, or add "C++ Clang Compiler for Windows" in the Visual Studio Installer. Git, Rust and the Visual Studio C++ tools come from B1.
- Gates: 1 (the LLVM installer download) and 4 (install).
- Record this: what you installed, with its version.

**C32.** PC 2: copy your BO2Rust source folder (at commit 5211c776) from PC 1 by USB. The coordinator names the folder.
- Gates: 1 only if you clone it from a remote instead.

**C33.** PC 2: copy the seeded prepared folder from PC 1 by USB (on PC 1: `%LOCALAPPDATA%\BO2Rust-prepared\p2-seeded`, MODLOG.md:544; the coordinator confirms). Seeded folders go only to your own PCs.

**C34.** PC 2: download BO2Rust's crates.

```powershell
cargo fetch --locked --manifest-path "<BO2Rust folder>\Cargo.toml"
```

- Gates: 1 (download from crates.io).

**C35.** PC 2: click "Discover", then the "Black Ops II · Rust port" tile.

**C36.** PC 2: click "Set up".
- Expect: the steps "Your game files", "Build", "Review and agree", "Add the game data", "Play". The page shows the first step that is not done, and moves on by itself.

**C37.** PC 2, "Your game files": if the folder is not found, type it into "Black Ops 2 folder" and click "Save".
- Expect: "Found in <folder>".

**C38.** PC 2, "Build": type your BO2Rust folder into "BO2Rust folder" and click "Save".
- Expect: "From <folder>" and a "Build" button.

**C39.** PC 2: click "Build". This runs BO2Rust's build code on PC 2 and takes many minutes.
- Expect: "Building… This can take many minutes. You can keep using nosblox." Then "Build finished. Check the files, then approve them."
- If libclang is missing, the page names where to get it (C31).
- If it stops because a crate is missing offline, run C34 again and tell the coordinator.

**C40.** PC 2, "Review and agree": read each file's list and comparison line (as in C2). Expect "No earlier approved version of this file to compare with." on a first approval.

**C41.** PC 2: click "Agree and approve".
- Expect: "You approved these files."

**C42.** PC 2, "Add the game data": type the copied folder into "Prepared folder" and click "Import".
- Expect: "Importing and checking against your Black Ops 2 files… This can take a few minutes." Then "Imported (seeded from your BO2Rust prepared files). It matches your Black Ops 2 files."
- Record this: the line.

**C43.** PC 2: add `<RELAY_URL>` as a private relay (C4 to C9).

**C44.** PC 1 and PC 2: share status with each other (B47 and B48).

**C45.** Run C12 to C29 with PC 1 as the host and PC 2 as the joiner. Windows may ask about `t6-session` on PC 1.
- Gates: 3, and 4 for the Windows firewall prompt.

**C46.** PC 2: click "Stop", then join again from a new invite (C16 to C23), with no typing (ports-m4.md:664-665).
- Record this: yes or no, and the time.

**C47.** PC 2: check that no secret file is left. The coordinator checks PC 1.

```powershell
Get-ChildItem -Recurse "$env:LOCALAPPDATA\nosblox" -Include *.token,join-invite.json
```

- Expect: no output.
- Record this: the output, or "none".

---

## Report template

One per check: MP4, MP7, P3, S6.4 with S8.2, MP8, JF8. Old-kit shape, because guide 05 is not on the PC.

```text
Check: MP4 / MP7 / P3 / S6.4+S8.2 / MP8 / JF8      Date:
Machines: Mac (macOS version), PC 1 and PC 2 (Windows version)
nosblox commit on each machine:
Versions: Skyrim SE 1.7.104.0, SKSE 2.3.1, Address Library v13, SkyCraft 0.1.2, BO2Rust 5211c776
Relays: ...
Result: PASS / FAIL / NOT RUN
I did: [step numbers from this kit]
I expected: [the kit's Expect lines]
What happened: [what you saw, exact messages]
Prompts answered: [keychain, firewall: what, where, your click]
```

The coordinator adds the logs it can read (Mac over SSH, PC 1). Logs hold IP addresses and npubs: keep reports private.

## What to send back

- [ ] Decide first 1: stop the stray server, yes or no.
- [ ] Part A: A3, A6, A7, A8, A9, A10, A16, A21, A22, A24, A26, A27. Optional: A11, A12, A14.
- [ ] PC 2 setup: B1 tool versions, B3 commit, B7 Skyrim values.
- [ ] Both PCs: B11 path, B12 backup done, B21 install line, B24 launch path, B30 errors.
- [ ] Both PCs: B41 relay list; B49 presence and relay lines if run.
- [ ] P3: B50 title, B51 and B52 screen crash, B54 window crash.
- [ ] S6.4 and S8.2: B59 chat line, B60 firewall answer, B65 minutes, B74, B75, B79, B80, B81, B84 if run, B86 log lines.
- [ ] Both PCs: B90 remove line, B92 "Verified restored" line.
- [ ] Part C if run: C2, C3, C15, C21, C23, C24, C26, C28, C29, C31, C40, C42, C46, C47.
- [ ] Every error text, copied exactly, with its step number.

## Known gaps

What this kit cannot cover, and where the source and the specs disagree.

1. **Guide 05 is missing.** The ai-game-modding-guides folder is not on the PC, so reports use the old kit's shape.
2. **MP4 Build, Approve and Import cannot be redone in the Mac window.** The stepper opens only from "Set up", which shows only while a step is undone (PackageScreen.tsx). A ready port's "Details" shows only "Version" and "Licence". ports-m4.md:206-208 says the setup checklist sits in a collapsed "Details" once setup is complete. The page has no remove button for BO2Rust either. Join on the Mac happens only in C30.
3. **No launch confirmation for BO2Rust "Play".** ports-m4.md:507-510 says hosting opens a confirmation listing the exact effects. The code starts hosting at once (PortSetup.tsx). SkyCraft "Play" is one click by design (D10).
4. **Firewall line vs PC 1's network.** The app says "Allow it on private networks so friends can join." (setupTexts.ts, PortSetup.tsx). macos.md:28 says PC 1 is on the Windows Public profile; on 2026-11-28 it is Private ("MONT2.4"), so the line fits PC 1 today. PC 2's profile is not known.
5. **Windows wording on the Mac.** "protected by your Windows account" (SocialSettings.tsx:12); "Windows may ask to allow t6-session…" (setupTexts.ts); the Build hint names the Visual Studio C++ tools and libclang, which macos.md:105 says the Mac does not need; "C:\…" folder placeholders; HOST_UNREACHABLE says "Windows Firewall" (api/ports.ts) even when the host is a Mac.
6. **"Settings" vs "Profile".** The rail page is "Profile" (router.ts), but the app still says "Open Settings" (SocialFriends.tsx), "Add a Nostr identity in Settings to use invites." (Invites.tsx) and "Create or import an identity in Settings first." (socialErrors.ts).
7. **BO2Rust card text is stale.** "Builds BO2Rust on this PC and runs 1 server and 2 game windows…" (api/tauri.ts:154). "Play" now hosts a lobby with one window; two windows are the Developer mode test.
8. **P3 has no in-app trigger.** Both crash screens (ErrorBoundary.tsx) are reachable only through a DevTools trick, and the tricks are unverified.
9. **Relay placement differs between specs.** ports-m4.md:662 puts the JF8 relay on PC 1; macos.md:26 puts the MP8 relay on the Mac. This kit uses one relay on the Mac for both. "Why the Mac hosts first" (macos.md:25-30) no longer holds: the Mac's firewall is on and its address changed (macos.md:51-53).
10. **MP7 scope wording.** macos.md:143 puts "a host window through the Mac app" in MP7; the backlog calls it MP8's first step. The kit does it in A23 to A27.
11. **Mac Stop exit codes.** Mac windows end with 143 and the server with 1 (macos.md:88-91, BO2Rust GAP-MAC-NATIVE-SIGTERM). Whether the page shows an error for that was not read from the code.
12. **The Mac app's front end is built on the PC.** The Mac has Node v24.22.2 (Homebrew) but no `node_modules`, and its npm cache lacks the locked packages, so `npm ci` on the Mac would be a download (gate 1). The PC built `dist` at e907c0e and the coordinator copied it to the Mac with matching SHA-256 ("Mac app build" below). The start script lives at `~/dev/start-nosblox.sh` on the Mac only; it is not in the repo.
13. **The stray BO2Rust server (pid 25090)** has stopped (13:39 EST); it was never tracked by nosblox.
14. **The clock reset cannot be tested on purpose.** It shows only when the PC clock is behind the saved signaling time. Making that happen means changing the system clock (gate 4). This kit only checks that it does not appear.
15. **SkyCraft chat commands and log path are unverified.** `/publish false survival 25565`, `/join`, their messages and the `latest.log` path come only from the old kit.
16. **Steam offline mode and one Minecraft account twice** are untested (README.md:41; old kit).
17. **PC 2 is out of agent reach.** Its setup, downloads and installs are all yours.
18. **BO2Rust 5211c776 for PC 2.** Whether that commit is on BO2Rust's GitHub is not recorded in this repo, so C32 copies it by USB.
19. **S6.5 (WAN matrix) is not in this kit.**
20. **The Windows consent comparison line (C2) was not seen.** The source maps `analyzer-changed` to "nosblox could not compare this file with the version you approved before." and `no-baseline` to "No earlier approved version of this file to compare with." (api/reports.ts). Which one PC 1 shows was not checked. On the Mac today all three files are `no-baseline`, and the CLI reports t6-session "network" and "process-start", t6-client "network", t6-prepare none.
