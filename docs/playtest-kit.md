# nosblox playtest kit: BO2Rust on Mac and Windows

## Current one-device launcher acceptance (not yet run)

Use the normal native launcher on Windows PC 1 or the 24 GB Mac, not the browser
mock. Record the candidate commit, app build, platform and pass/fail for each check.
No game installation or launch is needed for this baseline.

**Windows release prerequisites.** The current Tauri build has bundling disabled:
it does not produce a distribution installer or package the catalog. Use a matching
`nosblox-desktop.exe` and adjacent `nosblox.exe` from the same verified candidate build.
The normal launch environment must set `NOSBLOX_CATALOG_DIR` to the verified local
catalog root for that candidate (the directory containing `manifests/`, not
`manifests/` itself). A release with no catalog directory configured reports
`CATALOG_REQUIRED`; record it as a setup blocker, not a launcher or no-game pass.
Start the candidate as a normal Windows user, without elevation or `--safe-launch`.
Record the candidate commit and executable hashes with the result.

1. Open the launcher normally and confirm Home renders even with no games installed.
   Navigate to Discover, My Games and Profile, then return Home. Check that the app
   stays responsive and that an empty or unavailable catalog has a clear status.
2. Open a catalog entry through Details, not Play. Verify its setup status and that
   a missing prerequisite has a clear next step. Where Set up is offered, open it
   without approving or downloading anything. Verify keyboard focus on Back and
   that closing setup returns to its origin when available.
3. In Profile, check that local settings and Support preview open without launching
   a game or sending a report. Close and reopen the launcher normally.

Record actual results separately from fixtures. A one-device pass does not verify
Internet play. That check requires Windows PC 1 and the 24 GB Mac on separate
Internet connections; see [session lifecycle](design/session-lifecycle.md#2-acceptance-list-definition-of-done-emma-2026-11-30).
The November kit below is historical context, not current relay or firewall setup.

Version of 2026-11-28, rewritten the same day so BO2Rust is the main game (Emma: "Yes, rewrite it"). For Emma. These are the checks only you can do.

The goal: launch BO2Rust through nosblox and play a real match between the Mac and PC 1, invited over Nostr.

- **SkyCraft is not part of this kit.** It moved to docs/playtest-kit-skycraft.md, parked. Nothing here needs Skyrim.
- Order: Part A (Mac alone) → Part B (friends, both machines) → Part C (Mac and PC 1 match). Part D (P3 on PC 1) is optional and needs no game. Part E (PC 2) is for another day.
- Every label in quotes is copied from the app's source code. Words that are not from our code say so: macOS and Windows prompts, in-game menus.
- Guide 05 (ai-game-modding-guides) governs live playtest reports. That folder is not on the PC, so this kit uses the report shape of the old kit (2026-10-17).
- Step numbers A1 to A29 and C1 to C47 are unchanged from the old kit. Part B (F1 to F9) is new; Part D (P1 to P6) was B50 to B55.


| Placeholder | Meaning |
|---|---|
| `<MAC_IP>` | the Mac's LAN address: 10.0.0.118 on 2026-11-28 |
| `<PC1_IP>` | PC 1's LAN address: 10.0.0.197 on 2026-11-28 (`ipconfig`, Ethernet 3) |
| `<RELAY_URL>` | Emma's own relay: `wss://77.112.95.65` (Netstr; it requires NIP-42 sign-in (AUTH); its Let's Encrypt certificate for the IP address is valid to 2026-12-05, so run the playtests before then; since 2026-11-28; the LAN relay `ws://10.0.0.118:7777` was removed from both machines at Emma's request) |

---

---

## Decide first

Recommended default in [brackets].

1. **Firewall prompts (gate 4).** [Allow, only for the network type that machine is on now. Change no firewall setting by hand during this kit.]
   - Mac: the firewall is on. `t6-session` is already allowed. A prompt for `dev-relay` can be denied (the relay is now Emma's own).
   - PC 1: `t6-session` (BO2Rust host, C30). The app says "Allow it on private networks". PC 1's network "MONT2.4" (Ethernet 3) is Private on 2026-11-28.
2. **Mac keychain prompt.** [Click "Always Allow". Every rebuild of the app asks again (ADR 0011).]
3. **MP4: redo Build, Approve and Import in the Mac window?** The Mac did all three through the command line on 2026-10-26. The page has no button that redoes them (Known gaps 2). [No. Record what the page shows.]
4. **PC 2 (Part E).** [Another day. PC 2 first needs Black Ops II, BO2Rust's source and crates, and libclang.]
5. **Identities.** [Keep both. The Mac and PC 1 each have a key whose badge should say "Key on this PC". Each machine's npub is already in a text file on the other's desktop.]

## Gates at a glance

| Gate | Where in this kit |
|---|---|
| 1 Download | Part E only: PC 2's tools, BO2Rust's crates, its source if cloned. |
| 3 Game launch | BO2Rust "Play", "Test on this PC (2 windows)" and "Join". Careful: "Play" on Home's "Jump back in" card also starts the game at once. |
| 4 Installs, system settings | Every firewall prompt. Part E tool installs. |
| 5 Real payments | Not in this kit. Do not click "Tip" or "ϟ Tip creators". |

Gate 2 (real Skyrim) is not in this kit. The Mac keychain prompt is yours only. It is not a numbered gate.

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
- Nothing to start for the relay: it is Emma's own, not on the Mac. The old LAN relay process (`dev-relay`, pid 32612) still runs on the Mac but is in neither machine's list.
- To do: recheck that the Mac is still at 10.0.0.118.

**PC 1** (checked by the coordinator in an unelevated session at PC 1, 2026-11-28, 19:20 to 20:00 EST)
- Done: LLVM 23.1.6 installed by Emma (`winget`, official MSI), so `libclang.dll` is in `C:\Program Files\LLVM\bin`.
- Done: BO2Rust 5211c776 built by `nosblox prepare` in 77 s and approved by Emma ("Yes, approve"): t6-session.exe 11,579,392 bytes `c958ab86…`, t6-client.exe 19,293,184 `ced9928d…`, t6-prepare.exe 2,693,632 `da3ce08d…` (MODLOG.md 2026-11-28). So C1 should show "Play", and C2 and C3 are skipped.
- Done: Black Ops II found in Steam (`C:\Program Files (x86)\Steam\steamapps\common\Call of Duty Black Ops II`), nothing missing. Prepared folder imported, digest `1167dc4b…`, the same as the Mac.
- Done: `launch bo2rust --host --lan-address 10.0.0.197` started t6-session and one t6-client; `port-invite` returned a protocol-43 invite; `stop bo2rust` stopped both (client exit 0). Gameplay was not looked at.
- Done: `<PC1_IP>` is 10.0.0.197; the network profile is Private. The relay list holds only `<RELAY_URL>`, private.
- Done: PC 1's identity is of kind `local` ("Key on this PC"). The Mac's npub is in `Desktop\nosblox-friend-Mac.txt`.
- Note: the checkout is at `main` 4a590ac with other work staged but not committed (45 files). The app `apps\desktop\src-tauri\target\debug\nosblox-desktop.exe` (built 18:59, SHA-256 07b87179…) and the CLI `target\debug\nosblox.exe` (18:10, 42dcc09c…) were built from that tree. The coordinator records the exact build before the run.
- Note: an agent's SSH session is elevated and nosblox refuses it. Start the app at PC 1's own desktop.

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

**Collected by the coordinator, not you:** the commit on the Mac and PC 1, `port-status`, session logs and `codeScan` on both, and the PC 1 window title from PowerShell.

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

**A3.** If macOS asks (or already asked, before you sat down) whether "dev-relay" may accept incoming network connections, click "Allow" or "Deny" (standard macOS wording; Decide first 1). nosblox no longer uses that relay, so "Deny" loses nothing.
- Gates: 4 (system setting).
- Record this: whether the prompt appeared, and what you clicked.

**A4.** Find the macOS keychain dialog. It names "nosblox identity key" (that name is from our code; the rest is standard macOS wording).
- Expect: a password box and the buttons "Always Allow", "Deny" and "Allow" (standard macOS wording).

**A5.** Type your Mac login password in the dialog.

**A6.** Click "Always Allow" (Decide first 2).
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

**A24.** If macOS asks whether "t6-session" may accept incoming connections, click "Allow" or "Deny" (standard macOS wording; Decide first 1). It is already allowed, so this prompt should not appear.
- Gates: 4.
- Record this: whether the prompt appeared, and what you clicked.

**A25.** In the game window, open ONLINE (in-game word, not our code).

**A26.** Open CUSTOM GAMES (in-game word).
- Expect: a lobby with you in it.
- Record this: what the lobby shows, such as the player count.

**A27.** In the nosblox window, click "Stop".
- Expect: "Stopped." The game window closes.
- Record this: whether "Stopped." appeared, and any error text.

**A28.** Leave the app open for Part B. Otherwise quit it with Cmd+Q in the nosblox window.

**A29.** Tell the coordinator "Part A done". It reads the logs over SSH.

### What to record for Part A

A3 relay firewall prompt. A6 keychain prompt and your click. A7 commit line. A8 badge. A9 first 12 npub characters. A10 relay addresses. A11, A12, A14 if run. A16 "Play on" and "What nosblox checked". A21 both windows and sound. A22 and A27 Stop results. A24 firewall prompt. A26 lobby text.

---

## Part B: identity and friends (Mac and PC 1)

9 steps. Both machines already have an identity and the other's npub in a desktop file. If F2 shows the friend on both machines, skip to F6.

**F1.** Both machines: click "Profile".
- Expect: under "Nostr identity", the badge "Key on this PC". If it says "Signer app" or "Watch-only", or shows "Create new", stop and tell the coordinator: invites will not work.
- Record this: the badge on each machine.

**F2.** Both machines: click "Play together". Look at the "Friends" panel.
- Expect: the other machine is listed. If it is, skip to F6 on that machine.

**F3.** Click "Add friend".

**F4.** Open the other machine's npub file and copy its line: on the Mac `~/Desktop/nosblox-friend-PC1.txt`, on PC 1 `Desktop\nosblox-friend-Mac.txt`. Paste it into "Add friend (npub/nprofile)".

**F5.** Type "Mac" or "PC 1" into "Nickname (optional)", then click "Add".
- Expect: the friend appears in the list. Invites are accepted only from people you follow, so both machines need the other listed.

**F6.** Both machines: click "Profile", then turn on the "Online status" switch.

**F7.** Under "Share my status with", tick the other machine's name.
- Expect: "1 of 64". Above it: "Friends' status reaches you through N of M relays." If a line says "1 relay does not carry it", click it and record the reason shown.

**F8.** After both machines did F7: click "Play together".
- Expect: the friend shows "Online".
- Record this: what the friend line shows, and the F7 relay line.

**F9.** Leave both apps open for Part C.

---

## Part C: BO2Rust match, Mac and PC 1 (MP8)

30 steps, C28 and C30 optional. MP8 is the first Windows + Mac game through nosblox.

### What must be true first

- Part A passed (MP8 depends on MP7) and Part B is done.
- Both machines run BO2Rust 5211c776, built and approved on that machine, with a prepared folder whose digest starts `1167dc4b`. The coordinator checked both on 2026-11-28.
- The relay `<RELAY_URL>` is private on both machines, and is their only relay (2026-11-28).
- Firewall: `t6-session` is already allowed on the Mac. Windows may ask about `t6-session` when PC 1 hosts (C30). Gate 4, yours.
- Both machines on the same home network. A Tailscale address (100.64.x.x) is refused by design.

### The Mac hosts, PC 1 joins

**C1.** PC 1: click "Discover", then the "Black Ops II · Rust port" tile.
- Expect: "Play" (approved 2026-11-28). "Set up" would mean the build or approval changed: then do C2 and C3 and tell the coordinator.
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

**C10.** Friends: done in Part B (F1 to F5).

**C11.** Status sharing: done in Part B (F6 to F8).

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


---

## Part D (optional): window title and crash screens on PC 1 (P3)

Was B50 to B55. It needs no game: nothing is written and nothing launches. Start the app at PC 1's own desktop with its DevTools port on. The real app has no crash button, so the coordinator triggers each crash through DevTools while you watch (P3 tricks, above).

**P1.** Look at the title bar of the nosblox window.
- Expect: exactly "nosblox". No "Mock data" badge in the rail.
- Record this: the title text.

**P2.** Tell the coordinator "P3 screen crash", and watch the window.
- Expect: "This screen stopped working", "An unexpected error interrupted it. The rest of nosblox still works.", the buttons "Try again" and "Reload window", and a closed "Technical details". The rail still works.
- Record this: the heading, and whether the rail still worked.

**P3.** Click "Technical details".
- Expect: text that contains `P3 screen crash test`.
- Record this: yes or no.

**P4.** Click "Reload window". ("Try again" shows the same screen again while the trick is active. That is expected.)
- Expect: the normal app.

**P5.** Tell the coordinator "P3 window crash", and watch the window.
- Expect: "nosblox ran into a problem", one "Reload window" button and "Technical details".
- Record this: the heading. If nothing changes, or the window goes blank, record exactly that. A blank window is a finding about the trick, not proof of a product bug.

**P6.** Click "Reload window".
- Expect: the normal app.


---

## Part E: PC 1 hosts, PC 2 joins (JF8, P4.8; another day)

JF8 depends on JF7. JF7's last open item, "one kill each", is meant to close here or in a one-PC rerun (backlog.md JF7). PC 2 only: BO2Rust's build runs cargo offline, so PC 2's cargo cache must already hold BO2Rust's crates (C34).

Do this only with PC 2 ready for BO2Rust (Decide first 4).

**C31.** PC 2: get libclang. The app's own advice: install LLVM for Windows from https://github.com/llvm/llvm-project/releases, or add "C++ Clang Compiler for Windows" in the Visual Studio Installer. PC 2 also needs Git, Rust 1.93 or later and the Visual Studio C++ tools (gates 1 and 4).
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

**C44.** PC 1 and PC 2: friends and status sharing as in Part B (F3 to F8).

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

One per check: MP4, MP7, MP8, P3, JF8. Old-kit shape, because guide 05 is not on the PC.

```text
Check: MP4 / MP7 / MP8 / P3 / JF8      Date:
Machines: Mac (macOS version), PC 1 (Windows version), PC 2 if used
nosblox commit on each machine:
Versions: BO2Rust 5211c776, prepared folder 1167dc4b
Relays: ...
Result: PASS / FAIL / NOT RUN
I did: [step numbers from this kit]
I expected: [the kit's Expect lines]
What happened: [what you saw, exact messages]
Prompts answered: [keychain, firewall: what, where, your click]
```

The coordinator adds the logs it can read (Mac over SSH, PC 1). Logs hold IP addresses and npubs: keep reports private.

## What to send back

- [ ] Part A: A3, A6, A7, A8, A9, A10, A16, A21, A22, A24, A26, A27. Optional: A11, A12, A14.
- [ ] Part B: F1 badges, F8 presence and relay lines.
- [ ] Part C: C15, C21, C23, C24, C26, C28, C29. If run: C30.
- [ ] Part D if run: P1 title, P2 and P3 screen crash, P5 window crash.
- [ ] Part E if run: C31, C40, C42, C46, C47.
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
13. **The clock reset cannot be tested on purpose.** It shows only when the PC clock is behind the saved signaling time. Making that happen means changing the system clock (gate 4). This kit only checks that it does not appear.
14. **PC 2 is out of agent reach.** Its setup, downloads and installs are all yours.
15. **BO2Rust 5211c776 for PC 2.** Whether that commit is on BO2Rust's GitHub is not recorded in this repo, so C32 copies it by USB.
16. **S6.5 (WAN matrix) is not in this kit.**
17. **The Windows consent comparison line (C2) was not seen.** The source maps `analyzer-changed` to "nosblox could not compare this file with the version you approved before." and `no-baseline` to "No earlier approved version of this file to compare with." (api/reports.ts). Which one PC 1 shows was not checked. On the Mac today all three files are `no-baseline`, and the CLI reports t6-session "network" and "process-start", t6-client "network", t6-prepare none.
18. **PC 1 checkout not clean.** Other work is staged but not committed on PC 1 (Before you start). The app there was built from that tree, not from a commit.
