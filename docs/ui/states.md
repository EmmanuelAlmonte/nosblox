# Screens and review states

Dev menu: top-right avatar menu → Mock scenarios… or Ctrl+Shift+D inside the
focused window. Fixtures and screen-state selectors are independent. All social/payment/trust/ownership state
is example data. Settings are memory-only. No real lifecycle or payment occurs.

Product rules are enforced by code and tests, not repeated as UI disclaimers:
tips never gate content; zaps never rank the catalog or add friends; detection
never establishes ownership. The badge/dev switcher explains mock data. On-screen
text describes actions, consequences and needed decisions. Friends-list copy
describes private/public visibility, and public-tip disclosure contains actual
recipient names, total sats, package and comment visibility. See ADR 0006.

## Screens

| Screen | Entry and normal state | Loading / empty / error trigger |
|---|---|---|
| Discover | Discover tab; featured SkyCraft; All/Mashups/Native ports/Ready to play grid | Dev screen state; empty catalog or empty filter; error with Retry |
| Passthrough package | SkyCraft Details/card; Play opens plan or launches installed mock | Dev screen state; empty fixture reports no package; error with Retry |
| Native port package | BO2 Rust card; owned-content/build/host/server/client/save/local details | Same package loading, no-package and error states |
| Library | Library tab; installed entries plus nine static recon games | Dev screen state; fresh scenario includes two installed example ports; empty inventory; Retry |
| Settings | Settings entry or tips chip; enable/default/rules/caps/identity/privacy/trust/relays | Dev screen state; empty catalog review suppresses form; error with Retry; save validation inline |
| Create | Create tab; future package guide/project controls disabled | Dev screen state; empty catalog review; error with Retry |
| Friends rail | Every main screen at width ≥1100; incoming invite and presence | Dev screen state; empty friends/invites; error with Retry; action errors inline |
| Invite dialog | Package Invite; pick one or several friends | Dev screen state; no friends; Retry; sending status; result toast |
| Tip dialog | Tip creators or Ctrl+Shift+T within focused window | Recipients/settings loading; empty recipients; Retry; validation/preparation/payment errors inline |

At width <1100 the rail is hidden. All named package and invitation actions remain
available through the main package page. Native dialogs make background content
inert, wrap Tab/Shift+Tab, restore focus and close with Escape. Focus is visible.
Reduced motion disables decorative animation and transitions.

## Scenario fixtures

| Scenario | SkyCraft state / trigger | Review action |
|---|---|---|
| Fresh install | Fresh; both manual files missing | Play → plan → requirements; Choose file → example verification for both → Play → confirm |
| Manual files still needed | Fresh; primaryAction lists both missing manual files | Choose either file to see simulated verified result; remaining file still required |
| Installed | Completed install; manual components verified | Play → Starting game → Playing; or Uninstall → confirm |
| Playing | Mock active session | Tip creators remains available; Uninstall confirmation returns game-still-running error |
| Game updated | Drift-blocked completed install | Play errors before starting; remedy is uninstall/resolve new components/reinstall |
| Required game missing | Skyrim absent from static fixture inventory | Play disabled; page remedy; API plan/install/launch all reject |
| Install failed | Rolled-back initial state, prerequisites ready; subsequent install fails | Play → confirm → Checking → Backing up → Installing → Rolling back → Rolled back; never launch |
| Game still running | Playing, explicitly named uninstall test | Uninstall → confirm → close game then uninstall error; switch Installed to simulate exit |
| Recovered after reboot | Completed recovered install, no session running | Page recovery message; Play allowed; restoration allowed |

The new shared `primaryAction` mapping for SkyCraft is: fresh/manual-needed →
setup with component/import and install steps; installed/recovered → play;
playing/game-running → playing; drift → blocked with version remedy;
game-missing → get-game naming Skyrim Special Edition; install-failed → setup
with install confirmation. Existing screens retain their flows until the next UI
waves consume this data; this mapping does not claim those controls were redesigned.

In every scenario, the remaining catalog starts from example fixtures: Half-Life 2
and Risk of Rain 2 installed (play), Black Ops II and Dead Island DE fresh (setup),
FalloutCraft/GTA San AnSkateas missing required games (get-game), OWCraft blocked.
Unverified setup adds per-release approval; blocked/busy actions expose a reason;
starting maps to playing. Maturity is separate from the ownership line. SkyCraft is
featured; added/last-played dates are example data for later Discover sorting.

Alex still plays SkyCraft: joinability is You own both in fresh and Needs Skyrim
Special Edition in game-missing. Added friend Casey plays FalloutCraft and has
Needs Fallout 4 in both. Every invite uses the same scenario-aware computation.
The example header profile is Emma / E / npub1example…emma; relay count remains
in Settings. `gameLookup` provides full names for badge tooltips in later UI waves.

Normal loading uses simulated 300 ms per API call. Loading screen state intentionally
does not resolve until changed, allowing steady review without timing a screenshot.
Error review deliberately fails reads. Retry shows the same error until Normal is
selected. Empty uses no catalog/games/friends/invites/recipients; settings remain
stored but their screen form is suppressed for empty review. Scenario changes
invalidate any in-flight install/session stream and clear payment preparation.

## Lifecycle states

`fresh/restored/rolled-back → checking → backing-up → installing → verifying →
installed → starting → playing`. Failure replaces verification with
`rolling-back → rolled-back`. A drift-blocked launch stays blocked. Restoring
is permitted from installed, recovered or drift-blocked; playing/starting reject
uninstall. `restoring → restored`. Unverified example code has a per-version
approval checkbox in its plan; Reviewed-only policy blocks other levels. Blocked
packages never install/launch. Tightening policy never blocks restoration.

Uninstall confirmation keeps external state by default. Removing
`AppData\Local\SkyCraft` is an explicit unchecked opt-in. User saves/logs outside
that root are preserved. Native ports remove the runtime, preserve original
content, and keep saves. Nothing is actually written or deleted.

## Tip and settings states

Tip: recipients load → edit amount/split/comment/method/visibility → Review tip →
confirmation → Confirm tip. An amount must be a whole 1–1,000,000 sats,
with ≥1 sat for each recipient. Largest-remainder rounding sums to the total.
Amount routing may move local payment to a device; it never bypasses confirmation.

QR result: example invoice 1/N → Next/Previous example invoice → Done; codes are
labelled not real; no payment completion is inferred from viewing them. Phone result: sent toast (simulated),
no payment claim. NWC: Waiting for Windows Hello → Paid. Payment proof checked. The badge identifies these as mock results; no actual vault/Hello/proof check. Handoff: example
copy/lightning display, no clipboard mutation or wallet opening. Payment errors
return to editing and require a new preparation/confirmation.

Settings: editable draft → Save mock settings → validation error or memory-only
saved toast. Enable each method and select an enabled default. Add/edit/remove
amount rules (device or Hello only). Caps must be positive and per-zap ≤ per-day.
Allowance is off by default; the mock always keeps Hello required. Example wallet
connect/disconnect and identity pairing show placeholders; no secret input.
Friends visibility defaults private. Relays accept `.example.invalid` names only.
