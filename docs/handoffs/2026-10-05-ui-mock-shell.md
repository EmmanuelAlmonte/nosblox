# Task: nosblox desktop UI shell with mock data

Build the first nosblox desktop app shell. It is a **Tauri 2** window with a web
frontend, and it runs entirely on **mock data** behind a typed API boundary. Later it
will be wired to `nosblox-core`.

This runs **in parallel** with Milestone 1, which is still in progress. Do not touch
Milestone 1's code, files or working tree.

Follow `C:\Users\emman\Documents\EmmaWorkShop\AGENTS.md`. Work mode: **standard**.

## Read first

1. **Visual and interaction reference:**
   `C:\Users\emman\Documents\EmmaWorkShop\bridgeworks\docs\nosblox-ui-prototype.html`.
   Open it in a browser. It is the design source: tokens, type, layout, card anatomy,
   generated covers, copy tone, and the flows for play/install, tipping, invites and
   library. Match its look and wording. Improve structure and states; do not redesign
   the visual identity.
2. **Product rules:** `C:\Users\emman\Documents\EmmaWorkShop\bridgeworks\docs\nosblox-architecture.md`,
   especially:
   - §4.3 (data model);
   - §4.4–4.5 (passthrough and port lifecycles);
   - §4.10 (zaps, payment methods, mid-game tipping, hard requirements, privacy);
   - §4.11 (trust levels and wording).
3. **Real values for SkyCraft and this PC** (read only):
   `C:\Users\emman\Documents\EmmaWorkShop\nosblox\docs\recon-m1.md`.
4. **Melty** (https://melty.gg) is a **UX reference only**: the one-click Play flow, the
   Discover grid, the "A + B" game icons, invite links, plain copy. Do not download or
   run the Melty launcher. Do not copy its name, logo, artwork, screenshots or code.

## Where to work (avoid colliding with Milestone 1)

- Create a separate git worktree from the nosblox repo:
  `git -C C:\Users\emman\Documents\EmmaWorkShop\nosblox worktree add ..\nosblox-ui -b ui/mock-shell`.
  Work only in `C:\Users\emman\Documents\EmmaWorkShop\nosblox-ui`.
- Put everything under `apps/desktop/`: the frontend plus `apps/desktop/src-tauri/`.
- Give `src-tauri/Cargo.toml` its **own `[workspace]` table**, so the root Cargo
  workspace, `Cargo.lock` and `crates/` are not modified.
- Edit `.gitignore` only to allow `apps/desktop/` source paths. Keep the whitelist
  style; never allow `node_modules`, `dist` or `target`.
- Commit locally on `ui/mock-shell` at sensible checkpoints. No remote, no push. Never
  touch the `main` working tree or its uncommitted Milestone 1 work.

## Stack (decided for this task)

- **Tauri 2**, **Vite**, **TypeScript** (strict) and **React**.
- Use the Tauri CLI as a local dev dependency (`@tauri-apps/cli`). Nothing installs
  globally.
- **No Tauri plugins** in this task: no fs, shell, http, global-shortcut, notification
  or updater.
- Tauri capabilities: the minimum needed to show the window. A strict CSP. No remote
  URLs at runtime.
- **Bundle fonts locally:** Unbounded, Onest and JetBrains Mono, all under the SIL Open
  Font License. Include their licence files and list them in
  `THIRD_PARTY_NOTICES.md`. No runtime Google Fonts requests.
- Keep the dependency set small. Justify each package in ADR 0007.

## Architecture inside the app

1. **A `LauncherApi` TypeScript interface** shaped after future `nosblox-core` commands.
   Every UI read and action goes through it. Methods:
   - `listCatalog()`;
   - `getPackage(id)`;
   - `detectGames()`;
   - `planInstall(id)`, which returns adds, overwrites and external state;
   - `importManualFile(componentId)`;
   - `install(id)`, which streams progress steps;
   - `launch(id)`, which streams session state;
   - `uninstall(id)`;
   - `listFriends()` and `listInvites()`;
   - `sendInvite(friend, id)`;
   - `resolveTipRecipients(id)`;
   - `prepareTip({ amount, comment, visibility })`;
   - `payTip(method)`;
   - `getSettings()` and `saveSettings()`.
2. **`MockApi` implements it** with fixtures and simulated latency and progress. A
   `TauriApi` stub file exists, with every method throwing "not wired yet". Document the
   mapping from each method to the future core command in
   `docs/ui/api-boundary.md`.
3. **Mock mode must be impossible to miss.** Show a persistent "Mock data" badge in the
   top bar.
4. **Mock mode performs no real actions.** No filesystem access outside the app, no game
   detection, no launching, no network, no Nostr, no LNURL, no wallets, no keychain.
   The Tauri Rust side exposes at most an `app_info` command.
5. **A dev-only scenario switcher** (hidden behind a keyboard shortcut or a dev menu)
   swaps fixture states so every state can be reviewed:
   - fresh install;
   - manual files still needed;
   - installed;
   - playing;
   - game updated after install, so launch is blocked by a version mismatch;
   - required game missing;
   - install failed and was rolled back;
   - game still running, so uninstall is blocked;
   - recovered after a reboot.

## Screens and flows

Each screen must have its loading, empty and error states.

1. **Top bar:**
   - nosblox wordmark;
   - Discover, Library and Create;
   - a tips-mode chip;
   - a relay status chip;
   - a profile chip showing a truncated npub;
   - a Settings entry;
   - the Mock data badge.
2. **Discover:**
   - a featured package (SkyCraft);
   - filters: All, Mashups, Native ports, Ready to play;
   - a card grid.

   Each card has a generated cover, a title, a kind badge, the creator, and a
   readiness line ("You own both", "Needs Outer Wilds"). Mashup covers fuse the two
   game palettes along an accent seam. Native ports get a copper hatch. **Use
   procedural covers only: never game screenshots, logos or box art.**
3. **Package page.** One component with variants:
   - **Passthrough (SkyCraft):**
     - Play, Invite and Tip creators;
     - an install-progress line;
     - "What you need", including the manual Nexus file steps with Choose file and a
       verification result;
     - "Before you play";
     - "What this mod's code can do", including the runtime-download note;
     - version, licence and sha256 metadata.
   - **Native port (BO2 Rust):**
     - owned-content check;
     - port build status;
     - host and join roles (server and client);
     - save location;
     - "Only on this PC" (a local package).
4. **Install and play flow:**
   1. The plan modal: what will be added, that nothing is overwritten, external state,
      first-launch notes, and "Uninstall puts every file back".
   2. Confirm.
   3. Progress: Checking, Backing up, Installing N files, Verifying, Starting game.
   4. Playing.

   Also show:
   - a failure path that ends rolled back, with a clear message;
   - a drift-blocked launch, with the remedy;
   - uninstall, with its own confirm and an opt-in for keeping or removing
     `AppData\Local\SkyCraft`.
5. **Library:**
   - Installed packages.
   - Games on this PC. Use the real list from recon as **static fixtures**:
     - Skyrim SE 1.7.104.0;
     - Minecraft as a Store placeholder ("account");
     - BO2, HL2, RoR2 and Dead Island DE.
   - Anti-cheat titles (Rainbow Six Siege, Deadlock, HELLDIVERS 2) shown as "Mods off".
   - Include the note "Detection is not proof of ownership".
6. **Friends rail:**
   - an incoming invite card (Accept / Not now);
   - friends with presence (playing, online, offline) and Join;
   - the note that game traffic uses the game's own networking.

   Collapse the rail below about 1100px window width.
7. **Invite modal:** pick friends and send. Mock only.
8. **Tip flow** (an in-app modal for now; a separate window comes later):
   - recipients from the package's tip split, with live per-recipient amounts;
   - amount chips plus a custom amount, validated;
   - an optional comment;
   - **pay with**: phone QR, send to my phone, tip sub-wallet (NWC), or
     `lightning:`/copy;
   - **visibility**: public zap, anonymous, private tip;
   - a confirmation summary showing recipient names, truncated npubs, the provider
     domain, the total, how it is paid, and factual visibility text;
   - results:
     - QR: a sequence of example invoices, one per recipient, labelled "Example code,
       not a real invoice";
     - send to phone: a toast;
     - NWC: a "Waiting for Windows Hello" state, then "Paid. Payment proof checked".
9. **Settings:**
   - **Payment methods:** enable or disable each method, set a default, and add
     amount-based routing rules (for example "over 5,000 sats goes to my phone").
     Rules may only make a payment stricter.
   - **Tip wallet (NWC):** connection status, sub-wallet recommended, local per-zap
     and per-day caps, optional small allowance (off by default), disconnect.
   - **Identity:** remote signer (NIP-46) or a key held in the vault.
   - **Friends list visibility:** private (the default) or published.
   - **Trust policy:** Unverified native code needs approval for each version (the
     default), or "Reviewed only".
   - **Relays.**

   All of these are mock settings stored in memory or browser-local storage. **No real
   secrets.** Never show a field that asks for a real NWC string or nsec. Use
   placeholder flows instead.
10. **Create:** a placeholder screen, as in the prototype.

## Rules the UI must follow (from the architecture)

- **Tips only.** No prices, paywalls or locked content anywhere.
- **Zap totals** are never used for ordering or ranking.
- **Zaps never imply friendship.** Disclosure text states only who publicly tipped
  whom.
- **Every payment** goes through an explicit confirmation showing the recipients and the
  amount.
- **No path pre-fills and sends a payment** without that confirmation.
- **Trust labels** read as evidence (Blocked, Unverified, Scanned, Source-matched,
  Reviewed). Never "safe", "virus-free" or "malware-free".
- **Detection** is never presented as ownership.
- **Copy:**
  - sentence case;
  - short and plain;
  - no "just", "simply" or "successfully";
  - errors say what happened and what to do.
- **Accessibility:**
  - full keyboard navigation;
  - visible focus;
  - dialogs trap focus and close on Escape;
  - `prefers-reduced-motion` respected;
  - contrast AA on the dark theme.
- **Window:** minimum 1024 × 640, and layout verified at 1280 × 800 and 1920 × 1080.

## Mock data

- **Real values from recon:**
  - SkyCraft 0.1.2 by chasmlol, MIT;
  - archive sha256 `1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3`;
  - 5 Data-relative files;
  - bundled Prism 11.1.1;
  - `%LOCALAPPDATA%\SkyCraft`;
  - Microsoft sign-in on first launch;
  - Skyrim 1.7.104.0;
  - SKSE 2.3.1 and Address Library v13 as manual Nexus files;
  - the detected games and the anti-cheat titles.
- **Example data:** every other catalog entry (FalloutCraft, OWCraft, hl2-rs, ror2l,
  DIDE Rust, GTA San AnSkateas, BO2 Rust), the friends, the invites, the trust labels,
  the payment results and the QR codes. Label all of it as example data in the
  fixtures file.
- **Never invent a real hash, URL or npub.** Use obviously fake npubs, such as
  `npub1example…`.

## Approval gates: stop and ask Emma

1. **Before the first `npm install` / Cargo fetch.** Show:
   - the exact npm packages and versions;
   - the Tauri crate set (the lockfile summary);
   - the approximate download size.
   Emma approves the set once. Any later additions need approval.
2. **Installing any toolchain or system component.** Check first that WebView2 and the
   MSVC tools are present; only report anything missing. No global npm installs.
3. **Opening the app window with `tauri dev` or a built binary for the first time.**
   Ask first, then Emma reviews the window.

## Acceptance

- `npm run build`, `npm run typecheck`, `npm run lint` and `npm test` (Vitest) pass.
  Tests cover:
  - the MockApi contract;
  - the install, launch and uninstall state machines, including failure, rollback,
    drift and game-still-running states;
  - tip amount and split math with rounding (the parts sum to the total);
  - payment routing rules that can only make a payment stricter;
  - visibility text.
- `cargo check` and `cargo clippy -- -D warnings` pass in `apps/desktop/src-tauri`.
- After approval, `tauri dev` opens the window, and every screen and scenario is
  reachable with the keyboard.
- Screenshots of each main screen and scenario at 1280 × 800 are saved under
  `apps/desktop/docs/screenshots/` (generated with local tools only, no downloads),
  or are listed as not captured, with the reason.
- No network requests at runtime. Verify with the CSP, and note how it was checked.

## Stop after

Mock shell only. Do not build any of these: real `nosblox-core` wiring, game detection,
file writes, launching, Nostr, LNURL or NWC, keychain access, global hotkeys, a
separate tip window, auto-update, installers or code signing.

## Deliverables

- `apps/desktop/` (frontend and `src-tauri`).
- `apps/desktop/README.md`: how to run, the mock-mode warning, and the scenario
  switcher.
- `docs/ui/api-boundary.md`.
- `docs/ui/states.md`: every screen and state with its trigger.
- `docs/adr/0007-desktop-shell.md`: Tauri 2, React and TypeScript, the mock API
  boundary, dependencies and the CSP.
- `THIRD_PARTY_NOTICES.md` updated for the fonts and any packages.
- A final report covering:
  - commands run, with results;
  - test counts;
  - each acceptance item as passed, failed or not run;
  - open questions for Emma about layout or flows.

Never describe an untested item as working.
