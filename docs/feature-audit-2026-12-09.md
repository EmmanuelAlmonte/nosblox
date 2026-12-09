# NosBlox 50-idea source audit

This is a status companion to [the original 50 ideas](backlog.md), not a replacement. **Present** means the behavior has a source path; it does not imply a new live acceptance run. **Partial** means the identified building block does not fully satisfy the idea. **Open** means no matching end-user flow was identified in this pass. The desktop source paths below are relative to `apps/desktop/src` unless otherwise noted.

| Category | Idea | Status and concrete gap or evidence |
| --- | --- | --- |
| Playing Together | Lobby presets | Open: host settings are not saved as reusable presets. |
| Playing Together | Rematch button | Open: no action that reapplies the last match settings. |
| Playing Together | Invite the last group | Open: the invite picker does not reassemble the previous group. |
| Playing Together | Lobby activity | Partial: `components/Invites.tsx` displays current lobby and invite state, not join/leave/return history. |
| Playing Together | Match history | Open: no local, game-reported results list in the launcher. |
| Friends and Invites | Favorite friends | Open: no pin action in `components/SocialFriends.tsx`. |
| Friends and Invites | Presence freshness | Present: `components/PresenceStatus.tsx` displays each friend’s existing published-status timestamp without additional polling. Validated in UI/API and memory fixtures; live timing has not been measured. |
| Friends and Invites | Invite snooze | Open: no mute-until-match-ends action. |
| Friends and Invites | Invite inbox | Present: `components/Invites.tsx` groups received and sent invites and renders current/historical states. |
| Friends and Invites | Quiet hours | Open: no scheduled invite notification policy. |
| Launching and Troubleshooting | Startup timeline | Partial: diagnostics record launch steps; no player-visible elapsed-time sequence. |
| Launching and Troubleshooting | Crash summary | Partial: `components/portFailure.ts` humanizes known port launch failures, not arbitrary previous crashes. |
| Launching and Troubleshooting | Previous build | Partial: the package page can roll back supported installs; no general approved local build selector. |
| Launching and Troubleshooting | Safe launch | Open: no one-launch override for launcher settings. |
| Launching and Troubleshooting | Support export | Partial: traces and diagnostics exist; no end-user preview/redact/share workflow identified. |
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
| Settings and Maintenance | Relay health | Partial: `components/Invites.tsx` and `components/SocialSettings.tsx` report sync/relay issues; no unified recent-health view. |
| Settings and Maintenance | Settings backup | Open: no portable preferences export. |
| Settings and Maintenance | Storage breakdown | Present: `components/StorageBreakdown.tsx` displays read-only totals for managed builds, archives and logs under Profile; runtime UI smoke not yet performed. |
| Settings and Maintenance | Cache cleanup | Open: no unused-download deletion preview. |
| Settings and Maintenance | Portable presets | Open: no exportable lobby/mod preset format and UI. |

## Measured in this change

On the 24 GB Mac, a production Vite build before and after the same scoped change reduced the eager Home JavaScript from 574.61 to 522.11 kB (176.98 to 163.52 kB gzipped). The package, update and check explanation routes now load when selected. This is bundle size, not native cold-start latency. The invite list and first sync no longer wait for optional contact names and catalog titles; a timing delta on public networks has not been measured. This audit does not validate a live four-machine match.
