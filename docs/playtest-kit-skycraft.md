# nosblox playtest kit: SkyCraft on two Windows PCs (parked)

Version of 2026-11-28. Split out of docs/playtest-kit.md the same day (Emma: "Yes, rewrite it").

**Not needed for BO2Rust.** Nothing here blocks the BO2Rust kit (docs/playtest-kit.md). Emma, 2026-11-28: do not reinstall Skyrim or continue SkyCraft testing just to satisfy an outdated requirement. Run this kit only when Emma chooses to.

What is SkyCraft-specific, and so lives here:
- S6.4 and S8.2: the invite carries SkyCraft's own join details (Minecraft through Prism, LAN or e4mc link). multiplayer-m3.md:221 and :329 name SkyCraft, because on 2026-10-09 it was the only game. BO2Rust's invite and join are tested in the BO2Rust kit (MP8, JF8).
- The real Skyrim install and its exact restore (gate 2).
- P3 (window title, crash screens) does not depend on the game. It moved to the BO2Rust kit, Part D.

S8.3 (README tested versions) still waits on S8.2 in backlog.md. Changing S8.2 so BO2Rust can meet it is Emma's decision; it has not been made.

Step numbers B1 to B92 and the "Decide first" numbers are unchanged from the old combined kit, so older notes still match.

| Placeholder | Meaning |
|---|---|
| `<MAC_IP>` | the Mac's LAN address: 10.0.0.118 on 2026-11-28 |
| `<PC1_IP>` | PC 1's LAN address: 10.0.0.197 on 2026-11-28 (`ipconfig`, Ethernet 3) |
| `<RELAY_URL>` | Emma's own relay: `wss://77.112.95.65` (Netstr; it requires NIP-42 sign-in (AUTH); its Let's Encrypt certificate for the IP address is valid to 2026-12-05, so run the playtests before then; since 2026-11-28; the LAN relay `ws://10.0.0.118:7777` was removed from both machines at Emma's request) |
| `<USB_FOLDER>` | `C:\Users\emman\Downloads\nosblox-pc2-components` on PC 1: the SKSE 2.3.1 and Address Library v13 archives under their exact pinned names, SHA-256 checked on 2026-11-28 |

---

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

## Before you start: PC 1 (SkyCraft lines, read earlier on 2026-11-28)

- Done: `main` e907c0e is pushed to `origin` (PC reflog: "update by push", 10:09:46 EST), so PC 2 can clone it.
- Not done: the commits after e907c0e are not on `origin`, including the RV2 and HX16 code. Over SSH neither machine can sign in to GitHub (the PC's credential store needs your desktop session; `gh` has no valid token). PC 2 still gets e907c0e, which is enough for B3, but it then lacks RV2's "Game missing" handling that PC 1 has.
- Done (earlier run): this code passed on PC 1 in an unelevated session after the TV6 merge: root 1437 passed, Tauri 177, vitest 1385, fmt and clippy clean (backlog TV6; the commits since are docs only). That covers the fixture install/uninstall and crash-injection tests gate 2 needs.
- Not valid over SSH: a re-run on 2026-11-28 over SSH failed 7 CLI and 31 Tauri tests. The failures read showed `ELEVATED_REFUSED`/`ELEVATED_PROCESS`, but not every failure message was checked. A later run hung in one `deploy` test and was stopped. Windows SSH sessions run elevated (High Mandatory Level), and nosblox refuses elevated runs by design. fmt and clippy were clean.
- Done: all three archives are in nosblox's cache: SkyCraft 0.1.2 (25,111,237 bytes, 1133ecde…), SKSE 2.3.1 (952,607 bytes, 7bad616e…), Address Library v13 (6,640,552 bytes, be0c7c07…); SHA-256 match `manifests/components.json`.
- Done: both archives copied into `<USB_FOLDER>` under their exact pinned names; SHA-256 checked after the copy.
- PC 1's checkout and builds: see the BO2Rust kit, "Before you start".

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

### P3: window title and crash screens

Moved to the BO2Rust kit (docs/playtest-kit.md, Part D). B50 to B55 are not used here.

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


---

## Report template

```text
Check: S6.4+S8.2      Date:
Machines: PC 1 and PC 2 (Windows version)
nosblox commit on each machine:
Versions: Skyrim SE 1.7.104.0, SKSE 2.3.1, Address Library v13, SkyCraft 0.1.2
Relays: ...
Result: PASS / FAIL / NOT RUN
I did: [step numbers from this kit]
I expected: [the kit's Expect lines]
What happened: [what you saw, exact messages]
Prompts answered: [firewall: what, where, your click]
```

## What to send back

- [ ] PC 2 setup: B1 tool versions, B3 commit, B7 Skyrim values.
- [ ] Both PCs: B11 path, B12 backup done, B21 install line, B24 launch path, B30 errors.
- [ ] Both PCs: B41 relay list; B49 presence and relay lines if run.
- [ ] S6.4 and S8.2: B59 chat line, B60 firewall answer, B65 minutes, B74, B75, B79, B80, B81, B84 if run, B86 log lines.
- [ ] Both PCs: B90 remove line, B92 "Verified restored" line.
- [ ] Every error text, copied exactly, with its step number.

## Known gaps

1. **SkyCraft chat commands and log path are unverified.** `/publish false survival 25565`, `/join`, their messages and the `latest.log` path come only from the old kit.
2. **Steam offline mode and one Minecraft account twice** are untested (README.md:41; old kit).
3. **PC 2 is out of agent reach.** Its setup, downloads and installs are all yours.
4. **PC 1 has no Skyrim** (Decide first 0). Not to be fixed for BO2Rust's sake.
