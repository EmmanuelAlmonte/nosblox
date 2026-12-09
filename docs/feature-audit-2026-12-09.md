# NosBlox 50-idea source audit

This is a status companion to [the original 50 ideas](backlog.md), not a replacement. **Present** means the behavior has a source path; it does not imply a new live acceptance run. **Partial** means the identified building block does not fully satisfy the idea. **Open** means no matching end-user flow was identified in this pass. The desktop source paths below are relative to `apps/desktop/src` unless otherwise noted.

| Category | Idea | Status and concrete gap or evidence |
| --- | --- | --- |
| Playing Together | Lobby presets | Open: host settings are not saved as reusable presets. |
| Playing Together | Rematch button | Open: no action that reapplies the last match settings. |
| Playing Together | Invite the last group | Open: the invite picker does not reassemble the previous group. |
| Playing Together | Lobby activity | Partial: `components/Invites.tsx` displays current lobby and invite state, not join/leave/return history. |
| Playing Together | Match history | Open: no local, game-reported results list in the launcher. |
| Friends and Invites | Favorite friends | Present: `components/SocialFriends.tsx` can pin mutual friends above the unpinned list. Pins are local to the signed-in profile and device, never published to relays. Tested in the desktop suite; live cross-platform UI acceptance is open. |
| Friends and Invites | Presence freshness | Present: `components/PresenceStatus.tsx` displays each friend’s existing published-status timestamp without additional polling. Validated in UI/API and memory fixtures; live timing has not been measured. |
| Friends and Invites | Invite snooze | Open: no mute-until-match-ends action. |
| Friends and Invites | Invite inbox | Present: `components/Invites.tsx` groups received and sent invites, labels Pending/Accepted explicitly, and shows an expired count in the Earlier history. |
| Friends and Invites | Quiet hours | Open: no scheduled invite notification policy. |
| Launching and Troubleshooting | Startup timeline | Partial: diagnostics record launch steps; no player-visible elapsed-time sequence. |
| Launching and Troubleshooting | Crash summary | Partial (fixture verified): `components/PortSetup.tsx` summarizes confirmed local startup failures (`SERVER_EXITED`, `PROCESS_START`) without raw details and distinguishes an intentional stop. Historical and post-launch crashes still need a trusted, sanitized terminal reason in port status. |
| Launching and Troubleshooting | Previous build | Partial: the package page can roll back supported installs; no general approved local build selector. |
| Launching and Troubleshooting | Safe launch | Open: no one-launch override for launcher settings. |
| Launching and Troubleshooting | Support export | Partial (fixture verified): Profile → Support previews and explicitly copies the last 24 allowlisted launcher UI events from memory. No raw logs, paths, addresses, identifiers, or uploads. Full component/game log preview needs a separate safe per-record export boundary. |
| Game Library | Resume setup | Partial: `components/setup/SetupStepper.tsx` and `screens/PackageScreen.tsx` derive progress from current checks; no consistent checkpoint/resume flow across adapters. |
| Game Library | Favorites shelf | Open: Home shelves are not user-pinned favorites. |
| Game Library | Library filters | Partial: `screens/CatalogScreens.tsx` filters Discover, not the installed library by platform/setup. |
| Game Library | Installation locations | Partial: setup/item views expose supported paths, not a unified game/mod location list. |
| Game Library | Move an installation | Partial: BO2Rust can locate or change the source path, not relink and verify every moved installation. |
| Mods and Updates | Update preview | Partial: `screens/UpdatesScreen.tsx` and setup plans show updates but not a complete file/settings delta. |
| Mods and Updates | Mod profiles | Open: no named mod sets or switcher. |
| Mods and Updates | Conflict preview | Partial: setup checks can refuse unsafe overwrites; no cross-package overlap preview. |
| Mods and Updates | Archive picker | Present: `components/ComponentSetup.tsx` offers file selection by required component. |
| Mods and Updates | Uninstall preview | Partial: confirms uninstall/restore operations, not a complete categorized file list. |
| Approvals and Safety | Approval history | Partial: exact-build evidence exists in `components/CapabilityReports.tsx`; no chronological approval history. |
| Approvals and Safety | Capability details | Present: `components/CapabilityReports.tsx` shows named files, hashes and evidence. |
| Approvals and Safety | Source links | Partial: component/setup paths expose official sources; no uniform official release and license pair per item. |
| Approvals and Safety | Blocklist lookup | Partial: checks expose blocks; no standalone exact-build lookup. |
| Approvals and Safety | Integrity check | Partial: package setup/repair verifies artifacts; no universal installed-files verification action on the game page. |
| Tools for Creators | Manifest editor | Open: Create is not a production field-by-field editor. |
| Tools for Creators | Catalog preview | Partial: live catalog cards and fixture preview exist; no published creator preview flow for an arbitrary manifest. |
| Tools for Creators | Compatibility table | Partial: package requirements exist; no creator-facing supported-game-version matrix. |
| Tools for Creators | Release checklist | Partial: manifest/release validators exist, not a creator checklist UI. |
| Tools for Creators | Tip recipient preview | Partial: player tip UI identifies recipients; no pre-release creator view. |
| Playtesting | Playtest templates | Partial: `docs/playtest-kit.md` and title kits are reusable docs, not a launcher workflow. |
| Playtesting | Machine comparison | Partial: playtest reports record environment facts, not an in-app side-by-side comparison. |
| Playtesting | Join timing report | Partial: `scripts/playtest-bo2rust.py` and diagnostics capture flow facts; no invite-to-lobby comparison across runs in app. |
| Playtesting | Evidence attachments | Partial: playtest docs record evidence links manually; no attachments interface in the launcher. |
| Playtesting | Result export | Partial: reports exist as Markdown docs; no launcher export. |
| Accessibility | Keyboard shortcuts | Present: `App.tsx` and `components/NavRail.tsx` add Alt/Option+1/2/3 for games/Friends/Invites, with focus destinations in `screens/PlayTogetherScreen.tsx`. |
| Accessibility | Text scaling | Present: Profile offers a per-device text scale through `components/TextScaleSettings.tsx`. A Mac WKWebView fixture confirmed the 130% layout controls fit at the checked width; Windows and broad visual acceptance remain open. |
| Accessibility | Screen reader announcements | Partial: `App.tsx` and `components/Invites.tsx` announce individual toasts and invite states; not comprehensive session-change narration. |
| Accessibility | Reduced motion | Present: `styles.css` and component styles honor the system media preference. |
| Accessibility | Controller-friendly navigation | Open: no launcher gamepad navigation mapping. |
| Settings and Maintenance | Relay health | Present (fixture verified): Profile → Online status displays current presence-relay health and retains the last observed failure over recovery during the same visit. The retained summary holds only the count, fixed reasons and observation time; no polling or background history. |
| Settings and Maintenance | Settings backup | Partial (fixture verified): Profile → Appearance backup previews and explicitly copies a versioned theme and text-size backup, strictly validates pasted values, and applies only after review. Account, game and other settings are excluded; live cross-device acceptance remains open. |
| Settings and Maintenance | Storage breakdown | Present: `components/StorageBreakdown.tsx` displays read-only totals for managed builds, archives and logs under Profile; runtime UI smoke not yet performed. |
| Settings and Maintenance | Cache cleanup | Open: no unused-download deletion preview. |
| Settings and Maintenance | Portable presets | Open: no exportable lobby/mod preset format and UI. |

## Measured in this change

On the 24 GB Mac, a production Vite build before and after the same scoped change reduced the eager Home JavaScript from 574.61 to 522.11 kB (176.98 to 163.52 kB gzipped). The package, update and check explanation routes now load when selected. This is bundle size, not native cold-start latency. The invite list and first sync no longer wait for optional contact names and catalog titles; a timing delta on public networks has not been measured. This audit does not validate a live four-machine match.


## Isolated acceptance evidence (2026-12-09)

- **Mac24 invite/lobby fixtures:** 15 desktop backend tests (JA13, SL2 and SD15), two CLI supervisor tests, and 200 invite UI/API/privacy tests passed. The desktop fixture used two generated in-memory identities, separate temporary data, a real local Nostr relay and fixture game commands. It verified invite, accept, details, admission, leave/rejoin, revocation, and in-game offer/accept/switch or refusal. The CLI separately exercised real loopback TCP admission and window switching with fixture executables. No signed-in profile, actual BO2Rust game, public-internet route, or physical-device match was tested.
- **Mac24 fixture timing:** Five direct, sequential runs of `ports::tests::ja13_host_invite_join_admit_and_stop_through_the_backend` were 2,270, 2,163, 2,110, 2,115 and 2,167 ms wall time; median **2,163 ms**. Each sample includes test-process startup, fixture and game-stand-in setup and teardown, mutual follow, Nostr invite/accept, simulated admission/stop and privacy checks. It excludes compilation and is not a native app cold start or an invite-to-lobby number on the internet.
- **Windows Lightning regtest:** At source `45045796db6a25468dee4ce17f4ba85019bcdad1`, `lab/lightning/check.ps1 -Sats 21 -WaitSeconds 75` passed. The local HTTPS pay request returned the exact invoice amount and description hash; independent payer and recipient LND nodes both reported regtest; 21 test sats moved with zero fee, and the existing local Nostr relay accepted a signed receipt. No real funds, external provider, desktop click-through, or Windows visual proof. Only the test-owned provider was stopped; existing containers were preserved.

- **BO2 internet controller signaling slice:** The social library can wrap and authenticate the controller’s already-sealed offer and answer for an accepted invite using the existing NIP-59 envelope. An in-process fixture verified both directions and rejection cases; the opt-in service also published and fetched both directions over one real private loopback WebSocket relay using two generated identities without changing saved invitation data. The core also verified the bounded stdio codec and ran a harmless Mac dummy child under the existing supervisor over anonymous pipes: READY reached the parent and timeout led to close, termination and reaping. Actual BO2 child launch, Windows runtime handoff, private seat provisioning, UI/controller coordination, and public-internet BO2 gameplay remain unverified.


- **Mac8 combined diagnostics review:** On consolidation base `666bb1a`, the three UI patches (`0a99907`, `b2d962a`, `5b21bc1`) passed **321 tests in 11 targeted suites** together, scoped ESLint, TypeScript and a production Vite build. The fixtures verify a relay recovery without retaining its address in history, confirmed startup failure without raw details and with a separate stop outcome, and copy of exactly the reviewed support snapshot without sensitive fields. No OS crash, real identity, relay probe, log read, upload, or full desktop click-through was tested.
