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
| Launching and Troubleshooting | Startup timeline | Partial (fixture verified): the package page and its final setup step time the launch request to native bridge start and, separately, the full CLI command. It shows pending, finished or failed states without measuring game loading. Internal game milestones, pinned releases and native-port timelines remain open. |
| Launching and Troubleshooting | Crash summary | Partial (fixture verified): the setup page summarizes confirmed launch failures without raw paths, commands or tokens. It does not capture or infer crashes after launch. |
| Launching and Troubleshooting | Previous build | Partial: the package page can roll back supported installs; no general approved local build selector. |
| Launching and Troubleshooting | Safe launch | Open: no one-launch override for launcher settings. |
| Launching and Troubleshooting | Support export | Partial (fixture verified): Profile previews up to 24 allowlisted launcher activity entries for manual copying. Messages, paths, account details and addresses are omitted; game and system logs and manual redaction are still open. |
| Game Library | Resume setup | Partial: managed package and native port pages offer Resume setup from verified cached components, built outputs or complete imported content. Opens the first unfinished step and reads a fresh plan before consent. No saved consent, transaction bypass or universal adapter support. |
| Game Library | Favorites shelf | Present (fixture verified): Home pins catalog games and mods by stable ID using on-device preferences. Cross-platform desktop click-through is open. |
| Game Library | Library filters | Partial (fixture verified): My games filters installed and ready-to-set-up entries without hiding detected local games. Platform filtering is open. |
| Game Library | Installation locations | Partial: My games shows detected game folders and managed package deployment roots in one read-only section. Store registrations and entries without a known folder are labeled explicitly. Native port runtime and pinned-release folders are not in this list. |
| Game Library | Move an installation | Partial: BO2Rust can locate or change the source path, not relink and verify every moved installation. |
| Mods and Updates | Update preview | Partial: Updates can show recorded previous and candidate artifact hashes for a catalog update. Artifact pins describe package inputs, not installed file or settings changes; the full delta is not available. |
| Mods and Updates | Mod profiles | Open: no named mod sets or switcher. |
| Mods and Updates | Conflict preview | Partial: setup checks can refuse unsafe overwrites; no cross-package overlap preview. |
| Mods and Updates | Archive picker | Present: `components/ComponentSetup.tsx` offers file selection by required component. |
| Mods and Updates | Uninstall preview | Partial: managed package removal shows ledger-recorded file counts to remove, restore and keep. It does not list paths, directories, game-created additions, external data or port/release removals, and does not replace current-file checks. |
| Approvals and Safety | Approval history | Partial (fixture verified): the selected pinned release shows original local approval times for matching artifact hashes and sizes. A chronological cross-release history is open. |
| Approvals and Safety | Capability details | Present: `components/CapabilityReports.tsx` shows named files, hashes and evidence. |
| Approvals and Safety | Source links | Partial: in addition to component source pages, package details can open a GitHub release page explicitly recorded for the selected repository and version. Only the managed package path reports it today; official license pages are not recorded. |
| Approvals and Safety | Blocklist lookup | Partial: Updates shows the reason for an installed catalog revocation and distinguishes an explicitly revoked release from an exact hash matched to installed build records when the report provides one. Personal blocklist reasons and a standalone lookup are not shown. |
| Approvals and Safety | Integrity check | Partial: managed package Details can check the deployment ledger. BO2Rust Details can recheck the exact recorded built runtime outputs by size and SHA-256 without changing approval or files. Active runtime, installed game data and universal package coverage remain open. |
| Tools for Creators | Manifest editor | Open: Create is not a production field-by-field editor. |
| Tools for Creators | Catalog preview | Partial: live catalog cards and fixture preview exist; no published creator preview flow for an arbitrary manifest. |
| Tools for Creators | Compatibility table | Partial: package Details shows declared game-version requirements from managed and native-port manifests, distinguishing no pinned version from a tested compatibility claim. No creator-wide matrix or release validation. |
| Tools for Creators | Release checklist | Partial: manifest/release validators exist, not a creator checklist UI. |
| Tools for Creators | Tip recipient preview | Partial: player tip UI identifies recipients; no pre-release creator view. |
| Playtesting | Playtest templates | Present (fixture verified): Profile → Internet playtest offers a reusable blank Markdown checklist for Windows and the 24 GB Mac, with separate one-device launcher smoke checks. It does not run tests or claim gameplay results. Native Mac runtime is not verified. |
| Playtesting | Machine comparison | Partial: playtest reports record environment facts, not an in-app side-by-side comparison. |
| Playtesting | Join timing report | Partial: Profile compares up to eight successful BO2Rust Internet Join dispatch-to-native-confirmation durations in this launcher window. No saved history, other join paths, or invitation-send-to-lobby comparison. |
| Playtesting | Evidence attachments | Partial: playtest docs record evidence links manually; no attachments interface in the launcher. |
| Playtesting | Result export | Partial: Profile previews a short Markdown report for measured successful BO2Rust Internet joins from the current Windows launcher, for review and manual copy. No upload, raw diagnostics, game results or full playtest export. |
| Accessibility | Keyboard shortcuts | Present: Alt/Option+1/2/3 reach games, Friends and Invites. On a playable package page, Alt/Option+4 focuses its available Play button without starting the game. Native keyboard acceptance is open. |
| Accessibility | Text scaling | Present: Profile offers a per-device text scale through `components/TextScaleSettings.tsx`. A Mac WKWebView fixture confirmed the 130% layout controls fit at the checked width; Windows and broad visual acceptance remain open. |
| Accessibility | Screen reader announcements | Partial: existing toasts and invite states are announced; Friends’ lobbies now also announces an observed transition from waiting to ready once per invite in the open view. Native assistive technology and comprehensive session-change narration are not verified. |
| Accessibility | Reduced motion | Present: `styles.css` and component styles honor the system media preference. |
| Accessibility | Controller-friendly navigation | Open: no launcher gamepad navigation mapping. |
| Settings and Maintenance | Relay health | Present (fixture verified): Profile shows current presence-relay status and retains the most recent observed failure after recovery during the same visit. Cross-platform desktop acceptance is open. |
| Settings and Maintenance | Settings backup | Partial (fixture verified): Profile previews theme and text size for manual export and reviews a pasted versioned backup before applying it. Other settings and live cross-device acceptance are open. |
| Settings and Maintenance | Storage breakdown | Present: `components/StorageBreakdown.tsx` displays read-only totals for managed builds, archives and logs under Profile; runtime UI smoke not yet performed. |
| Settings and Maintenance | Cache cleanup | Open: no unused-download deletion preview. |
| Settings and Maintenance | Portable presets | Open: no exportable lobby/mod preset format and UI. |

## Measured in this change

On the 24 GB Mac, a production Vite build before and after the same scoped change reduced the eager Home JavaScript from 574.61 to 522.11 kB (176.98 to 163.52 kB gzipped). The package, update and check explanation routes now load when selected. This is bundle size, not native cold-start latency. The invite list and first sync no longer wait for optional contact names and catalog titles; a timing delta on public networks has not been measured. This audit does not validate a live four-machine match.


## Isolated acceptance evidence (2026-12-09)

- **Mac24 invite/lobby fixtures:** 15 desktop backend tests (JA13, SL2 and SD15), two CLI supervisor tests, and 200 invite UI/API/privacy tests passed. The desktop fixture used two generated in-memory identities, separate temporary data, a real local Nostr relay and fixture game commands. It verified invite, accept, details, admission, leave/rejoin, revocation, and in-game offer/accept/switch or refusal. The CLI separately exercised real loopback TCP admission and window switching with fixture executables. No signed-in profile, actual BO2Rust game, public-internet route, or physical-device match was tested.
- **Mac24 fixture timing:** Five direct, sequential runs of `ports::tests::ja13_host_invite_join_admit_and_stop_through_the_backend` were 2,270, 2,163, 2,110, 2,115 and 2,167 ms wall time; median **2,163 ms**. Each sample includes test-process startup, fixture and game-stand-in setup and teardown, mutual follow, Nostr invite/accept, simulated admission/stop and privacy checks. It excludes compilation and is not a native app cold start or an invite-to-lobby number on the internet.
- **Windows Lightning regtest:** At source `45045796db6a25468dee4ce17f4ba85019bcdad1`, `lab/lightning/check.ps1 -Sats 21 -WaitSeconds 75` passed. The local HTTPS pay request returned the exact invoice amount and description hash; independent payer and recipient LND nodes both reported regtest; 21 test sats moved with zero fee, and the existing local Nostr relay accepted a signed receipt. No real funds, external provider, desktop click-through, or Windows visual proof. Only the test-owned provider was stopped; existing containers were preserved.

- **BO2 internet controller signaling slice:** The social library can wrap and authenticate the controller’s already-sealed offer and answer for an accepted invite using the existing NIP-59 envelope. An in-process fixture verified both directions and rejection cases; the opt-in service also published and fetched both directions over one real private loopback WebSocket relay using two generated identities without changing saved invitation data. The core also verified the bounded stdio codec and ran a harmless Mac dummy child under the existing supervisor over anonymous pipes: READY reached the parent and timeout led to close, termination and reaping. Generated-identity fixtures authenticated a fresh volatile key for one exact accepted invite, passed its encrypted grant through the opted-in private loopback relay, and rejected replays, wrong seats and watch-only identities. The same loopback fixture now learns the initial seat only from the original accepted host’s authenticated grant and rejects a wrong signer, unknown invite, wrong package and reassignment. The one-seat claim is volatile. An opt-in authority handoff verified private trusted-ICE stdin, READY and lease-bound cleanup with a supervised Mac dummy only. Actual BO2 roles, Windows runtime handoff, restart handling, a production TURN credential source, UI/controller coordination, and public-internet BO2 gameplay remain unverified.
