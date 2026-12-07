# Approval record through 2026-12-04

Prior approvals recorded in AGENTS.md as of the start of the consolidation. Each applies to its original scope. The [current gates](../../AGENTS.md#approval-gates) and Emma’s current instructions govern new work.

Approved so far: SkyCraft-0.1.2.zip, 25,111,237 bytes, from the GitHub release
URL recorded in docs/recon-m1.md; fetching the maintained .7z crate; manual
acquisition behavior for both components; the separately approved ZIP crate and
required archive dependencies. On 2026-10-06/07 Emma approved and herself ran the
real install, launches and uninstall/repair of SkyCraft on her Steam Skyrim, and
approved the private GitHub repository EmmanuelAlmonte/nosblox (remote `origin`;
the coordinator pushes reviewed `main` there). No SKSE/Address Library agent
download, agent-run real Skyrim write or game launch, account sign-in, toolchain
installation or setting change has been approved; each new one still needs Emma.
On 2026-10-25 Emma approved the coordinator launching BO2Rust through nosblox on her
PC and running all slice 2 testing itself: the Play checkpoint, the one-PC join and
the local native-hash approval of the repinned BO2Rust build those tests need. This
covers gate 3 for slice 2 testing on this PC only. It does not cover downloads,
firewall or other system changes, or the two-PC playtest, which needs her second PC.
On 2026-10-26 Emma approved the coordinator launching BO2Rust through nosblox on her
Mac, approving its native hashes there and opening a Terminal window on the Mac for
the app check, and asked that the Windows + Mac work (docs/design/macos.md) be finished
without further questions. Firewall, security and system settings stay Emma's.
On 2026-11-15 Emma approved downloading `lightning-invoice` 0.34.2 and `qrcode`
0.14.1 with their dependencies from crates.io (9 crates, 792,575 bytes; ADR 0012).
The same day she considered the NDK and chose the Rust libraries instead; no NDK
package was approved or downloaded. She also approved the `rustls` 0.23.46 security
update (1 crate, 386,227 bytes).
On 2026-11-16 Emma approved ("Yes, download") the two Docker images of the regtest
lab, pinned by digest in `lab/lightning/docker-compose.yml` (ADR 0013):
`bitcoin/bitcoin:32.1` (103,488,605 bytes) and `lightninglabs/lnd:v0.21.8-beta`
(62,510,199 bytes), from Docker Hub.
On 2026-11-28 Emma approved setting up the Mac for development ("Me to continue
development on macOS ... Can you set up everything on macOS?", then "npm ci" and
"Yes, install"): `npm ci` in `apps/desktop` (the 213 packages pinned in its
`package-lock.json`, from registry.npmjs.org, about 91 MB installed); Homebrew
`colima` 0.10.3, `docker` 29.10.1, `docker-compose` 5.8.1 and their dependency `lima`
2.3.0 (74.8 MB of bottles); colima's Linux VM image from github.com/abiosoft/colima-core
(about 332 MB); and the lab's two pinned images for arm64 on the Mac (the same index
digests; 99,811,179 and 58,818,036 bytes).
On 2026-11-28 Emma approved the Windows folder picker's crates ("Approve the dialog
plugin download for Windows", then "Yes, download" after the exact list; ADR 0017):
`tauri-plugin-dialog` 2.8.4, `tauri-plugin-fs` 2.7.1, `tauri-plugin` 2.7.1 and `rfd`
0.17.2 from crates.io (4 crates, 243,645 bytes), a Windows-only dependency of the
desktop crate. No other download is approved.
