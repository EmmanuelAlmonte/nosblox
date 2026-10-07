# Port-scan handoff — 2026-10-07

Implemented for local review on `security/port-scan`. No remote scan was run.
No upstream checkout, archive acquisition, npm/Cargo install, push, workflow
dispatch, game launch, Skyrim write, secret creation or setting change occurred.
Only read-only GitHub API/source/documentation inspection was used.

Work Mode: high_risk. Minimum Win: pinned scan descriptor, isolated workflow,
offline counterexamples, required Cargo checks and local commit. Stop After:
remote evidence preparation; no behaviour sandbox, distribution or port execution.
Review budget: two bounded self-review passes with separate synthetic evaluation.
Pass one corrected ZIP name normalization and cargo-deny's stderr JSON handling.
Pass two checked scanner output adapters, pinned release members, upload opt-in,
missing evidence and secret isolation. No independent human/agent review is claimed.
Parent goal tooling remains absent and was not reconstructed.

## Changes

- `security/ports/skate-3-rust-engine.json`: exact source/release identity, GPL
  licence, fixed build argv, explicit outputs/exclusions and risk notes.
- `.github/workflows/port-scan.yml`: manual dispatch only; five timeout-bounded
  hosted-runner jobs; three actions pinned to API-verified full commit SHAs.
- `security/deny.toml`: explicit licence allowlist, advisory checks, denied
  yanked dependencies/wildcards/unknown registries/git sources. Duplicate versions
  are reported as warnings. No advisory or crate exceptions, and no automatic
  exemption for upstream `publish=false` packages.
- `security/port_scan.py` and `security/malware_scan.py`: standard-library-only
  trusted orchestration, static findings, staged manifest scanning, build hashes,
  bounded ZIP extraction, Defender, VirusTotal and aggregation.
- Rust integration validation plus Python offline counterexamples; no new Rust
  dependency or Cargo.lock change. `.gitignore` admits only workflow YML and
  authored security JSON/TOML/Python/Markdown; executables, archives, logs and
  Python caches remain denied. README/MODLOG/AGENTS/ADRs were not edited.

## Workflow and interpretation

`source` verifies exact HEAD and unchanged tracked files. It installs
`cargo-audit 0.22.2` and `cargo-deny 0.20.2` with `cargo install --locked`, then
records raw output and counts. The static text report lists network clients,
process spawning, updater/replacement patterns, registry/autorun patterns,
unsafe/FFI occurrences and every checked-in build.rs. It reports file/line
locations and explicitly includes false positives; findings are review evidence.

`socket` installs `socket 1.1.146` without npm hooks before exposing any scanner
secret. Its trusted script copies only Cargo TOML/lockfiles and exact Python
requirements into a temporary directory outside either checkout. Upstream
socket.json, ignore rules, executable code, Cargo configuration and npm hooks are
excluded. No reachability or generated-manifest modes run. The script invokes
`socket scan create --report --json`, verifies the structured policy report,
redacts token strings in diagnostic files and fails clearly on missing credentials.
[Socket's scan documentation](https://docs.socket.dev/docs/socket-scan) describes
the policy-based report and token permissions.

`build` compiles just `skate-game`'s `skate3rust` bin with release, locked,
Windows MSVC target and `--no-default-features`. It uses the runner's Rust/MSVC/
CMake, records tool versions and fails if prerequisites are absent. No upstream
release/setup script runs. Arbitrary build.rs/dependency/proc-macro code can run
on that disposable runner; it receives no configured user secrets or persisted
checkout credentials. There are no trusted caches. Only the exe, optional PDB,
GPL licence and source recipe are packaged; every packaged output is hashed.
Compiler intermediates are not packaged or presented as distributed outputs.

`malware` uses a fresh runner and trusted scripts. It recomputes the entire build
inventory, rejects extra outputs, downloads the upstream release comparison ZIP
only after its release-45.json pin is resolved, verifies the published `.sha256`,
and checks every program member against the independently pinned release statement.
Extraction rejects traversal, normalized/truncated names, ADS/device names,
links, case collisions, encryption and expansion beyond 2 GiB/20,000 entries.
Defender updates signatures, then custom-scans the built package, upstream tree
and ZIP with `-DisableRemediation`. Any nonzero scan result blocks the check.
[Microsoft documents these scan options](https://learn.microsoft.com/en-us/defender-endpoint/command-line-arguments-microsoft-defender-antivirus).

VirusTotal API v3 hash lookups cover every built package file, every extracted
upstream ZIP file and the ZIP itself. Identical hashes share a lookup while every
path remains in evidence. Missing hashes and empty analyses are `not run`, never
passes; malicious/suspicious results fail. Default upload is false. Explicit
upload opt-in submits unknown files, uses the large-file upload endpoint when
necessary, waits for completed analysis and rechecks the exact hash. Quota/auth/
network errors or unfinished analysis block required coverage. API keys never
enter asset-download requests or subprocess arguments; API redirects are refused.
[VirusTotal documents hash reports](https://docs.virustotal.com/reference/file-info)
and [upload size/community sharing](https://docs.virustotal.com/reference/files-scan).

`report` runs even after failed/skipped jobs. It checks artifact identity,
required check names, states/counts and GitHub's job results, then emits
`port-scan-report.json` and a readable Markdown table with counts and failure
details. Missing/malformed/wrong-pin evidence blocks the workflow. Records carry
time, workflow revision and run identity. Artifacts expire after seven days;
the upstream comparison executable tree/ZIP is not republished in scan reports.
The build artifact is evidence, not an approved player download.

All checks passing means evidence is ready for human review. It never means
safe or malware-free. No scanner result writes local native approvals, changes
the launch gate or enables ports. A compromised builder can falsify its own
claims; a fresh malware runner independently hashes/scans its output, but this
is not a reproducible-build attestation or a behaviour sandbox.

## Upstream inspection

Read-only `gh api` inspection used revision
`af5640486253bd940d9b21c5029a9f835cd3e087`; the build-45 association was supplied
by Emma from release-45.json. No release asset bytes were downloaded/measured.

- Root Cargo workspace: nine members (`skate-core`, `skate-audio`,
  `skate-audio-fma`, `skate-data`, `skate-game`, `skate-dynamics`, `skate-mods`,
  `skate-net`, `skate-steam-relay`), resolver 3, edition 2024, root Cargo.lock.
  No rust-toolchain file at this pin. Bevy is 0.18.1; Bevy PBR/core-pipeline
  and sdl3-sys are patched to checked-in vendor directories.
  [Pinned workspace](https://github.com/SK8-ENGINE/skate-3-rust-engine/blob/af5640486253bd940d9b21c5029a9f835cd3e087/Cargo.toml).
- `skate-game` defines skate3rust, skate3-multiplayer and skate3-custom-models.
  Its only feature switch is `dev-dynamic`, on by default; disabling defaults
  avoids dynamic Bevy packaging, not updater compilation. Its build.rs calls git,
  rustc and the Windows SDK resource compiler and stamps build time/identity.
  Vendored sdl3-sys also contains build.rs.
  [Game manifest](https://github.com/SK8-ENGINE/skate-3-rust-engine/blob/af5640486253bd940d9b21c5029a9f835cd3e087/crates/skate-game/Cargo.toml).
- The Rust updater checks for `release.json` before copying
  `support/skate3update.exe` to Temp and spawning it. It also handles an update
  journal and auto-opens the updater at startup. Neither release.json nor helper
  is packaged here; the updater remains compiled into the exe. There is no
  feature-based removal. [Updater](https://github.com/SK8-ENGINE/skate-3-rust-engine/blob/af5640486253bd940d9b21c5029a9f835cd3e087/crates/skate-game/src/updater.rs).
- Upstream Build-Release.ps1 uses PyInstaller for setup/update helpers, includes
  tkinter, preserves Python/Tcl licences and builds a separate Steam relay.
  requirements-setup.txt pins PyInstaller 6.19.0, numpy 2.2.6 and Pillow 11.3.0.
  Python urllib downloads updates; update_install.py uses os.replace to replace
  program files; the Tk updater can restart the game with subprocess.Popen.
  [Release builder](https://github.com/SK8-ENGINE/skate-3-rust-engine/blob/af5640486253bd940d9b21c5029a9f835cd3e087/scripts/Build-Release.ps1).
- `skate-net` uses UDP/socket2 0.6; the relay uses steamworks 0.13.1 with raw
  bindings. HTTP update/download code is in Python. No complete risky-API count
  or absence-of-autorun claim follows from this selective API inspection.
  [Network socket](https://github.com/SK8-ENGINE/skate-3-rust-engine/blob/af5640486253bd940d9b21c5029a9f835cd3e087/crates/skate-net/src/socket.rs).
- The experimental release API lists build-45 ZIP, companion checksum and
  release-45.json; ZIP size is 91,542,810 bytes. API-advertised digests were not
  substituted for coordinator-measured bytes. The metadata pin stays UNRESOLVED.
  The pinned publisher verifies metadata['files'] and the embedded release.json;
  our scanner follows that data shape without running/copying upstream code.

The independently built package is intentionally scan-only: Python asset setup,
Steam relay and full upstream release assembly are omitted. It has not been
launched or shown to contain all runtime dependencies/content. Vendored source
changes are not fully covered by dependency-manifest scanning.

## Verification

| Local check | Result |
| --- | --- |
| `cargo test --locked --offline` | 247 passed, 0 failed, 8 ignored; baseline 240 + 7 new descriptor tests |
| `cargo clippy --locked --offline --all-targets -- -D warnings` | Passed, no warnings |
| `cargo fmt --check` | Passed |
| `python -B -m unittest discover -s security -p test_port_scan.py` | 26 passed, 0 failed, 0 skipped |
| Workflow YAML | Parsed using already-installed PyYAML; job/security contracts checked offline |
| `git diff --check` | Passed |
| Default-deny probes | EXE/ZIP/log/cache and non-YML workflow paths remain ignored |
| Upstream scanners/build, Defender and VT service | Not run; prohibited by this task's execution gate |
| Behaviour sandbox and runtime/Skyrim/game tests | Not run; out of scope |

Synthetic tests cover hostile archive paths/links/collisions/budgets, mutable
checksum versus pinned member hashes, inventory tampering/extra helpers,
manifest-only staging, missing secrets, scanner JSON/stderr adapters and token
redaction, unknown/flagged VT analyses, upload opt-in, deduplication, Defender
command/result handling, and aggregate missing/wrong-pin/failed-job outcomes.
Eight existing ignored tests are five manual real-artifact checks plus three
child harness entrypoints. Existing fault matrices passed within the Cargo suite.
No new real artifact test was run. Synthetic Python test folders self-cleaned.
Automatic approval review rejected the checked, task-owned recursive Cargo Temp
cleanup before execution with `blocked by policy`. No alternate deletion was
attempted. The retained build/log root is:

```text
%LOCALAPPDATA%\Temp\nosblox-port-scan-cargo-b64b7bf4-98d3-46d5-b6b4-2548adaf06b1
```

## Secrets and estimated Actions minutes

Names Emma must add:

```text
SOCKET_CLI_API_TOKEN
VIRUSTOTAL_API_KEY
```

Legacy alternative for Socket only: `SOCKET_SECURITY_API_TOKEN` (use either
Socket name, not both). No GitHub PAT or game/account secret is required.
Socket's token needs scan creation/listing and security-policy reading; its
organization policy is part of the evidence and must be reviewed by Emma.

No run was benchmarked. Estimate **100–230 total runner minutes** for a cold
build with 100–300 unique comparison/package hashes and no uploads. Approximate
breakdown: source 20–40, Socket 2–10, Windows build 35–85, malware 10 plus
`16 * unique_hashes / 60`, report 1–3. Parallel source/Socket/build reduce wall
time, not consumed minutes. Windows quota/billing treatment depends on Emma's
GitHub plan. Public VT requests are spaced 16 seconds apart and capped at 450;
uploads/polling consume that same budget. Timeout caps total 310 runner minutes.
Larger trees/limited daily quota fail visibly; no partial scan becomes a pass.
Member/hash count remains unknown because downloading the ZIP was prohibited.

## Follow-up sandbox design (not implemented)

After separately authorized review of exact built hashes, use a disposable
Windows VM or Windows Sandbox. Stage files into guest-owned storage; expose no
host accounts, secrets, writable shares or production game directories. Snapshot
guest files and registry. Start from a reset snapshot for each scenario and
record the exact command, hashes, OS image, time limit and environment.

Capture network/DNS through an isolated virtual switch/proxy and capture guest
file/registry/process activity through ETW/Process Monitor. Exercise startup,
asset setup and updater requests only under the separately approved scenario;
use synthetic/owned inputs and block access to host/private networks. Diff the
baseline after exit, retain process trees, destinations and changed paths, then
discard the guest. Review logs as evidence; no sandbox outcome proves malware-free.
Installing capture tools or enabling Windows Sandbox is a separate approval.

## Open questions and suggested ADR text

Coordinator: measure release-45.json from an authorized acquisition, retain its
provenance, replace UNRESOLVED, review this branch and decide when to authorize
the first remote run. API-advertised hashes do not resolve that measurement gate.

Emma/coordinator: confirm Socket organizational policy/plan, VT capacity and
whether community file uploads are acceptable for each requested run. Strict
cargo-deny may flag missing per-crate licence declarations or transitive
licences; no exemption is assumed or added. A complete distributable build,
reproducibility, runtime DLL/content requirements and behaviour testing remain
unproven. Build timestamps mean this source recipe is not a reproducibility claim.
Fresh executables/recipe hashes will usually be unknown to VirusTotal; with the
default upload=false they remain blocked until exact-hash evidence exists or
Emma explicitly chooses upload for that run.

Suggested ADR addition (existing ADRs unchanged):

> Third-party native ports require remote security evidence tied to the source
> revision and exact artifact hashes before consideration for distribution or
> local execution. Builds and scanners use disposable hosted runners; upstream
> build code receives no configured user secrets, and secret-bearing jobs inspect
> inert manifests/files only. Missing, failed or incomplete checks block review.
> Passing checks support an explicit human decision, never a safe or malware-free
> verdict. Local hash consent/revocation remains separate. M1 port execution stays
> disabled; behaviour sandboxes and runtime-download coverage require later decisions.

## git diff main --stat

```text
 .github/workflows/port-scan.yml         | 230
 .gitignore                            |  11
 crates/nosblox-core/tests/port_scan.rs  | 236
 security/deny.toml                    |  29
 security/malware_scan.py              | 348
 security/port_scan.py                 | 456
 security/ports/skate-3-rust-engine.json | 33
 security/report-port-scan.md          | 252
 security/test_port_scan.py            | 341
 9 files changed, 1936 insertions(+)
```
