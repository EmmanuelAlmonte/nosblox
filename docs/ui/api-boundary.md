# Desktop API boundary

Work Mode: standard. `LauncherApi` is defined in `apps/desktop/src/api/types.ts`.
All data reads and product actions go through one injected implementation. The
composition root constructs `MockApi` only. `TauriApi` is deliberately unused;
every method throws exactly `not wired yet` and imports no invoke/IPC API.
The Rust host registers **zero commands**. Nothing here wires nosblox-core.

Future names below are proposed shell command names, not existing M1 APIs.
Existing CLI lifecycle concepts are noted where applicable. Core will own real
validation, streaming, admission, secrets and policies; browser state cannot
authorize a real payment or deployment. No mock result is migration-ready evidence.

| LauncherApi method | Future trusted command/subsystem | Mock behavior |
|---|---|---|
| listCatalog() | catalog_list / catalog | Detached fixtures in fixed order; no zap ranking |
| getPackage(id) | package_get / catalog + deploy/status | Release details and current mock state |
| detectGames() | games_detect / detect (`games` CLI concept) | Static recon inventory only |
| planInstall(id) | install_plan / components + deploy (`plan`) | Adds, zero overwrites, external state, first launch, prerequisites, trust approval |
| importManualFile(componentId) | component_import_manual / components | Simulated verification; no picker or file access; real pins unresolved |
| install(id) | install / deploy (`install`), with trusted confirmation token in real transport | AsyncIterable progress through checking, backup, install, verify; rollback fixture |
| launch(id) | session_launch / supervisor (`launch`) | AsyncIterable starting/playing; checks drift, game presence, policy and state |
| uninstall(id, {removeExternalState?}) | uninstall / deploy (`uninstall`), explicit external removal consent | AsyncIterable restoration; running game blocks; external state kept by default |
| listFriends() | friends_list / social + identity | Example presence and fake npubs |
| listInvites() | invites_list / signaling | Example incoming invite |
| sendInvite(friend, id) | invite_send / signaling | Example result; no link or network send |
| respondInvite(id, accept) | invite_respond / signaling | Explicit small UI extension: consume/dismiss incoming invite, return package id on accept |
| resolveTipRecipients(id) | tip_resolve_recipients / package release + zaps | Detached example tip split; binds preparation target and clears stale preparation |
| prepareTip({amount, comment, visibility}) | tip_prepare / zaps + constrained providers + vault | Integer validation, largest-remainder split, factual visibility; prepared data only |
| payTip(method) | tip_confirm_and_pay / wallet-vault or device handoff | Consumes preparation once; rechecks routing/caps; example results only |
| getSettings() | settings_get / local preferences | Memory-only preferences |
| saveSettings(settings) | settings_save / trusted settings + vault for caps | Validates default, caps and stricter rules; example relay domains only |

## Data shape and streams

Package kind is `passthrough | port`, matching architecture §4.3. Display calls
passthrough entries “Mashup”. SkyCraft's real artifact has five Data-relative
entries. The manual SKSE and Address Library prerequisites are not falsely counted
as two exact deployment files: their real archive pins/member counts are unresolved.
Port runtime/assets/saves live under nosblox data, never the original game tree.
BO2's separate server/readiness JSON/client launch configuration and loopback limit
are preserved as read-only contract copy, never an invented client CLI.

Install/launch/uninstall return `AsyncIterable<ProgressStep>`; future Tauri events or
channels will adapt to this shape. Core error codes and cancellation would need a
transport design before wiring. The mock throws errors with a plain remedy. It
rejects overlapping lifecycle calls and invalidates streams on scenario changes.

`ScenarioControl` is separate from `LauncherApi` and injected only for fixture
review. Its setter is available from dev-only controls; product screens never
read fixtures directly. The app stores only transient navigation/form state.
Only MockApi imports catalog/friends/settings fixtures. No filesystem, network,
Nostr, keychain, wallet, launch or shared core process is hidden behind the boundary.

## Payment confirmation

Resolving the package resets stale preparation. Review tip computes a prepared
split. The UI then displays recipient names, truncated obviously fake npubs,
`.example.invalid` provider domains, amount, comment, package target, how it is
paid, and visibility. Only an explicit Confirm example tip calls payTip.
Routing cannot make an external method local or remove Hello. A route change
requires another review. Every NWC mock payment requires a simulated Hello wait,
even with the allowance setting. Preparation is consumed synchronously to reject
double payment calls. Mock caps track spending in memory. Real daily rollover,
trusted confirmations, payment proof and recipient integrity belong to future core.
Full recipient identity verification must be designed before any real payments.

The mock payment split is illustrative, including the SKSE team allocation; it
does not assert real recipients, Lightning addresses or creator signing authority.
Anonymous mode still discloses provider/relay visibility; private mode claims no
public receipt and instructs the user to check their own wallet.
