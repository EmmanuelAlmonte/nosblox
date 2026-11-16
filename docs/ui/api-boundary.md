# Desktop API boundary

Work Mode: standard. `LauncherApi` is defined in `apps/desktop/src/api/types.ts`.
All data reads and product actions go through one injected implementation. The
composition root constructs `MockApi` only. `TauriApi` is deliberately unused;
every method throws exactly `not wired yet` and imports no invoke/IPC API.
Superseded 2026-10-06 by [ADR 0008](../adr/0008-desktop-cli-transport.md): the
Tauri window now uses `TauriApi`, which runs the nosblox CLI through host commands;
the browser dev server still uses `MockApi`. The text below is the original mock-phase boundary.
Added 2026-11-15 (docs/design/verification-and-tips.md 2.7, 3.9 and 3.10): the `zap`
row of the table is real in both modes and the `downloadFirst` row in the Tauri
window. They are tested with fixtures on Windows only; no real Lightning provider has
been contacted. `LauncherPackage.tipRecipientCount` replaced `recipients`: names,
npubs and provider domains reach the window only in the `zap.open` result. The
"Payment confirmation" section below describes the mock-only preview.
Added 2026-11-16 (regtest lab build, docs/design/verification-and-tips.md 3.15):
`zap.network()` / `zap_network` returns `{ "network": "mainnet" }` in a normal build
and `{ "network": "regtest" }` in a build with the cargo feature `zap-lab`. It takes
no argument and does no I/O. The window accepts those two names only; any other reply
is an error and is never read as mainnet. On `regtest` the shell shows a fixed banner
and the invoice step shows fixed test-invoice lines in place of the wallet lines,
without "Open in wallet". If the
call fails, the banner is not shown and the tip dialog keeps no session, so it shows
no invoice. New error code `LAB_ENV_REQUIRED` (desktop backend): a lab build was
started without the lab's data folder in `NOSBLOX_DATA_DIR` (absolute, without `..`,
not the default nosblox folder, named `app-data`, and in a folder that holds a file
`ca.der`) or without `NOSBLOX_SOCIAL_RELAYS` holding only `ws://127.0.0.1:<port>`
relays (no `localhost`, no `[::1]`, no path). The rule applies whenever the social
crate's tips are not on mainnet (`build_network_name`), whichever crate's feature was
named, and a lab build is a debug build only: a release build does not compile. Every command
that needs the social configuration answers it, among them `identity_get`,
`social_get`, `zap_open` and `zap_history`; no service starts, so the other tip steps
answer `ZAP_SESSION_EXPIRED` and `zap_network` still answers. The window shows one
fixed text for it (`socialErrors.ts`). Tested with fixtures on Windows only; not
tested on macOS, and not tested in a running window.

Future names below are proposed shell command names, not existing M1 APIs.
Existing CLI lifecycle concepts are noted where applicable. Core will own real
validation, streaming, admission, secrets and policies; browser state cannot
authorize a real payment or deployment. No mock result is migration-ready evidence.

| LauncherApi method | Future trusted command/subsystem | Mock behavior |
|---|---|---|
| getProfile() | profile_get / identity | Example displayName Emma, avatarInitial E and fake npub; detached data; no account access |
| listCatalog() | catalog_list / catalog | Detached fixtures in fixed order; no zap ranking |
| getPackage(id) | package_get / catalog + deploy/status | Release details and current mock state |
| detectGames() | games_detect / detect (`games` CLI concept) | Static recon inventory only |
| planInstall(id) | install_plan / components + deploy (`plan`) | Adds, zero overwrites, external state, first launch, prerequisites, trust approval |
| importManualFile(componentId) | component_import_manual / components | Simulated verification; no picker or file access; real pins unresolved |
| install(id) | install / deploy (`install`), with trusted confirmation token in real transport | AsyncIterable progress through checking, backup, install, verify; rollback fixture |
| launch(id) | session_launch / supervisor (`launch`) | AsyncIterable starting/playing; checks drift, game presence, policy and state |
| uninstall(id, {removeExternalState?}) | uninstall / deploy (`uninstall`), explicit external removal consent | AsyncIterable restoration; running game blocks; external state kept by default |
| listFriends() | friends_list / social + identity | Example presence, fake npubs and current-inventory joinability for package activities |
| listInvites() | invites_list / signaling | Example incoming invite with current-inventory joinability |
| sendInvite(friend, id) | invite_send / signaling | Example result; no link or network send |
| respondInvite(id, accept) | invite_respond / signaling | Explicit small UI extension: consume/dismiss incoming invite, return package id on accept |
| zap.open(target), zap.resolve(sessionId), zap.review(input), zap.prepare(sessionId, recipientIndex), zap.openWallet(zapId), zap.status(zapId), zap.close(sessionId), zap.history() | `zap_open`, `zap_resolve`, `zap_review`, `zap_prepare`, `zap_open_wallet`, `zap_status`, `zap_close`, `zap_history` / `nosblox-social` zap flow. Real tips go through these: a tip paid from the player's own wallet | Example recipients, ranges and shares; "Example code, not a real invoice" |
| zap.network() | `zap_network` / the invoice network fixed when the app is built (`nosblox_social::zap::build_network_name`): `mainnet`, or `regtest` in a `zap-lab` build. Read-only, no arguments, no I/O | Always `mainnet`; not listed among the mock's tip steps |
| downloadFirst(id, confirmation) | `fetch` / CLI `fetch <package> --expect-plan <digest> --approve-download --json`: the download step, so reports can be shown before native consent. Optional: only `TauriApi` implements it | Not implemented in the mock |
| resolveTipRecipients(id) | Mock-only preview (NWC, send to my phone, caps, routing); `TauriApi` keeps its stub. tip_resolve_recipients / package release + zaps | Detached example tip split; binds preparation target and clears stale preparation |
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

The catalog separates short dialog `title` from card/hero `displayTitle`, repository
name `repo` and person/handle `author`. `creator` and `local` are removed;
`isLocal` is the local-build flag. Unknown local authors use `You`. SkyCraft's
repository name is recon-backed; `hl2-rs` and `ror2l` preserve existing fixture
names, while other repositories use existing fixture ids as example slugs, not
verified repository identities. No repository URL is inferred.

`maturity` is `Prototype | Partial campaign | null`. `readiness` is an ownership
line only; `ownedGameIds` and `missingGameIds` expose its structured split.
`games` uses typed `GameId`s; exported `gameLookup` supplies full names and badges
for every requirement, including games absent from the inventory. `featured`
marks SkyCraft; ISO `addedAt` and nullable `lastPlayedAt` are example sort/history
data. They support later Discover layout work without implying measured history.

Pure `primaryAction(pkg)` returns `play`, `setup` with short steps, `get-game`
with id/name, `blocked` with remedy, or `playing`. Play requires installed/recovered
state, verified components, game availability and no block/pending consent.
`trustApprovalPending` models per-release example approval, consumed by a completed
mock install (the existing plan confirmation supplies the gesture). `ready` remains
a legacy prerequisite summary; it must not be used to decide one-click Play.
Blocked covers trust, drift and busy transactions; playing also covers starting,
so a second launch is never offered. This is a mock presentation policy, not
trusted admission. `launch` separately checks the current Settings trust policy.

Friends with a package and every invite receive `joinability: {canJoin, label}`
computed on each read from package requirements and the current scenario inventory.
This describes game availability only, not session readiness, compatibility or
permission. Friends without a package omit it. Presence values are unchanged.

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
