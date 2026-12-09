# Three-machine BO2Rust playtest

Run this from the existing Nosblox checkout on Windows PC 1. It uses the
approved BO2Rust `f443a9e8` builds, the signed Nosblox apps on both Macs, and
the three existing identities on the private test relay.

## Acceptance test plan

Run `scripts/check.sh` on the 24 GB Mac and unelevated Windows PC 1 at each
consolidation phase boundary. For final acceptance, run the full check on all
three machines from the same candidate. Then use one live pass for
[A1–A13](design/session-lifecycle.md#2-acceptance-list-definition-of-done-emma-2026-11-30)
and [SD15](design/ports-m4.md). PC 1 hosts the A13 match.
Record the run once and link the evidence from the [backlog](backlog.md).

## Run

Leave Nosblox open and BO2Rust stopped on all three machines. Use each Mac's
existing SSH alias, with its display awake and the desktop unlocked. The
runner holds a temporary display assertion on each Mac through handoff.
Pass PC 1's private IPv4 address on the LAN the Macs use.

```powershell
python scripts/playtest-bo2rust.py --mac-pro nosblox-mac --mac-air mac8gb --lan-address <PC-1-LAN-IP>
```

Add `--preflight` to check the three apps, identities, approved builds and
Windows firewall without opening a game. A full run checks the firewall again
afterward. It refuses to replace a running game.

Add `--mode free-for-all` to play Free-for-All to five kills, the lowest score
limit in the pinned build. The default mode is Domination.

PC 1 hosts a fresh Custom Games lobby and sends both Macs real Nosblox invites.
Each Mac accepts only its designated invite from PC 1, opens its background
loopback lobby through the regular supervisor, and moves its game window to
PC 1's lobby. Join codes stay in the existing invite and admission paths.

Once all three seats are present, the game starts the requested mode on the
prepared map. The native window driver selects Custom 1 on each machine. The success
line requires the host's match roster, a live local actor in an authoritative
snapshot on each machine, and game frames presented after each spawn. The
three windows stay open for normal play. Stop the session through Nosblox
when finished.

## Rebuild the launchers

Build the CLI and opt-in debug desktop from each existing checkout. The
repository Cargo configuration puts both builds in the root `target` folder.

```sh
cargo build --locked --offline -p nosblox-cli
cargo build --locked --offline --manifest-path apps/desktop/src-tauri/Cargo.toml \
  --features tauri/custom-protocol,live-playtest
```

Start Windows from the regular Explorer shortcut. On macOS use the existing
machine wrapper for `start-macos.sh` with building skipped so it signs and opens
the feature build. Keep the normal app identities and data directories. The
feature adds a one-shot file request queue to debug desktops. It uses the
existing SSH accounts and the approved game's built-in frontend driver.

## Failure

The command names the failed machine or stage and closes its request files.
A failed run may leave a supervised session open for inspection. Use the
ordinary Nosblox Stop control before retrying a live run. The session's normal
client diagnostic log records the last frontend screen and any refused action.
