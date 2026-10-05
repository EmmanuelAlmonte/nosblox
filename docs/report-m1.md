# Milestone 1 command and acceptance report

Date: 2026-10-05, America/New_York.
Status: **Partial deliverable; implementation blocked after Step 0 reconnaissance**.
Work Mode: high_risk for deploy/restore; standard elsewhere.
Minimum Win: the task's fixture checks plus approved live install/playtest/restore.
Stop After: Milestone 1 only.

## Decisive result

Skyrim's actual **1.7.104.0** executable agrees with SkyCraft **0.1.2**, SKSE
**2.3.1** and Address Library **v13** compatibility sources. The design specifies
direct SKSE acquisition, but the matching current build is linked through Nexus
and no matching direct binary was found on the checked official archive/GitHub
surfaces. Its executable artifact hash and exact size remain UNRESOLVED.

Per the explicit Step 0 stop condition, no Rust code was written. The proposed
exception is manual SKSE acquisition with independent artifact pinning. It needs
Emma's decision; it has not been silently substituted into the design.

## Commands and reads performed

All local reconnaissance was read-only except the explicitly approved SkyCraft
download/cache write and the requested new repository/documentation creation.

| Command or operation | Result |
|---|---|
| Get-Content on bridgeworks/docs/nosblox-architecture.md | Read canonical sections and entire document |
| Get-Content on guide 02, 06, 08 and 09 | Read domain, legal/publishing and loader/workflow requirements |
| Get-Content/rg on the four requested Bridgeworks leaf references and discovery test file | Read parser/tests, atomic journal, hash verification, ownership/sharing lessons; no tests run or files changed |
| Get-ItemProperty HKCU:\Software\Valve\Steam; Get-Content libraryfolders.vdf and requested app manifests | Found two libraries, Skyrim build hint and the three installed blocked titles |
| Get-Item SkyrimSE.exe; .VersionInfo | File/product 1.7.104.0; 37,910,440 bytes |
| Get-FileHash SkyrimSE.exe -Algorithm SHA256 | 846efccf0c1374d71f892907f46549560f2fcb0a75cb87a3eed438baa0f1402f |
| Get-AppxPackage -Name Microsoft.MinecraftJavaEdition; Get-AppxPackageManifest | Package family/1.0.5.0 registration and helper application found |
| Get-AppxPackage -Name '*Minecraft*'; Get-ChildItem package/Xbox content; MicrosoftGame.Config read; Test-Path APPDATA/.minecraft | Placeholder payload; Java .minecraft content absent; no separate launcher registration found |
| Web reads: official SkyCraft README/release, SKSE site/Nexus/archive/GitHub and Address Library Nexus | Exact current advertised compatibility; direct matching SKSE artifact unresolved |
| Invoke-RestMethod GitHub SkyCraft releases/latest and source trees | v0.1.2 release metadata, size/digest and source paths inspected |
| Explicit approval received for SkyCraft-0.1.2.zip | Covers this artifact only |
| Invoke-WebRequest approved SkyCraft release URL -OutFile outside repo; Get-FileHash | Artifact downloaded; expected SHA-256 matched |
| System.IO.Compression ZIP reads in memory | Five outer members; nested bundle 52 entries; five member hashes measured; stock INI inspected |
| Source reads at SkyCraft v0.1.2 and SKSE v2.3.1 | Verified logs, startup template, external bundle/config/crash state and Explorer launch boundary |
| Get-Content BO2Rust script/client launch contract; private path keys/types/existence inspection | Server/readiness/client JSON shape understood; no execution or private path values saved |
| rustup show; rustup component list --installed; Cargo cache filename inventory | Stable MSVC, clippy, rustfmt already present; no installation/download |
| Test-Path parent goals/index/README, validator and TASKS.md | Missing; skipped rather than recreated |
| git status --short in parent | Failed: not a Git repository; parent metadata left alone |
| git -C bridgeworks status --short | Existing modified/untracked work observed; no modification |
| git init -b main in requested nosblox directory | Independent local repository created; no remote/push |
| Get-Item approved cached ZIP; exact length assertion | PASS: 25,111,237 bytes |
| Test-Path installed SKSE loader and known-folder SKSE log directory | Both absent; no restoration attempted |
| git diff --cached --check and exact staged diff review | PASS: six authored files; clean whitespace; reviewed exact content |
| git check-ignore --no-index on seven generated/private/game/binary path examples | PASS: all seven ignored |
| git remote -v / git remote | No remote configured |

One attempted SKSE source URL named main.cpp returned 404; source-tree inspection
resolved the actual core file skse64.cpp. The ordinary PowerShell Nexus page
request hit a browser challenge. Official metadata remained available through the
web reader; no challenge bypass or authenticated artifact download was attempted.

## Test counts and acceptance

Automated tests executed: **0**. Fixture cases passed: **0**. Live checks executed:
**0**. No game or release executable was launched.

| Acceptance item | Result | Reason |
|---|---|---|
| Fixture install -> uninstall restore verification | NOT RUN | Deploy/restore code not written under Step 0 stop rule |
| Crash at every deploy/restore ledger step -> repair convergence | NOT RUN | Ledger and hooks not implemented |
| Executable drift blocks launch with version-mismatch remedy | NOT RUN | Supervisor not implemented |
| Path escape, unknown operation, UNRESOLVED rejection | NOT RUN | Schema/validator not implemented |
| Online/anti-cheat deployment refusal | NOT RUN | Real installed titles confirmed; policy/engine not implemented |
| Rust Steam VDF cases ported from Bridgeworks | NOT RUN | Reference read; no Rust port written |
| cargo test | NOT RUN | No Cargo workspace yet |
| cargo clippy --all-targets -- -D warnings | NOT RUN | No Cargo workspace yet |
| cargo fmt --check | NOT RUN | No Cargo workspace yet |
| Live SkyCraft install | NOT RUN | Fixture gate and first-write approval not reached |
| Emma confirms SKSE start/plugin load/hidden Minecraft | NOT RUN | No game-launch approval; no playtest |
| Live uninstall/baseline restore verification | NOT RUN | No live deploy or pre-install baseline exists |
| verify --full | NOT RUN | CLI not implemented; no deep baseline recorded |
| BO2Rust port manifest schema validation | NOT RUN | Contract recon complete; schema/manifest not written |

These are unexecuted checks, not passing results or observed failures. The direct
SKSE resolver specification is the observed blocker.

## Pinned values and provenance

All measured values and check dates are listed in [recon-m1.md](recon-m1.md):

- Local Skyrim file/product version, exact byte size and executable SHA-256:
  actual installed file, checked 2026-10-05. Steam build 24914197 is a hint.
- SkyCraft v0.1.2, filename, official release URL, exact size and archive digest:
  official GitHub API plus the approved downloaded bytes, checked 2026-10-05.
- Five installed-member candidate sizes/hashes: actual bytes of that same verified
  release, checked 2026-10-05. No files have been installed.
- SKSE 2.3.1 / Skyrim 1.7.104 relationship: official site and v2.3.1 source tag,
  checked 2026-10-05. Binary URL/exact size/hash: **UNRESOLVED**.
- Address Library v13 coverage: official Nexus file page, checked 2026-10-05.
  Exact artifact filename/size/hash: **UNRESOLVED**.
- Portable Prism 11.1.1 and bundled mod versions: tagged packaging source and
  observed nested release ZIP layout, checked 2026-10-05. No separate dependency
  artifacts were acquired or independently pinned for nosblox.

No installable manifest exists. Future validators must reject all UNRESOLVED
values rather than silently installing whatever a supplied file contains.

## Deliverables and limitations

Created: independent local nosblox repository; whitelist .gitignore; README;
AGENTS; MODLOG; recon report; this command/acceptance report.

Not created: Rust Cargo workspace, Cargo.lock, schema, registry, package/component
manifests, core/CLI modules, four ADRs and implemented tests. Implementation is
stopped because reconnaissance contradicts direct matching SKSE acquisition.
No code was reused, so THIRD_PARTY_NOTICES.md is not yet applicable.

No game files, archives, binaries, account data, raw private evidence or private
BO2 configuration paths were saved in this repository. No remote, push, Nostr
keys, relay contact, game modification, game launch, toolchain installation or
system setting change occurred.

## Open risks and next authorized boundary

1. Emma must resolve direct versus manual SKSE acquisition; independent pinning
   and legitimate acquisition remain required either way.
2. Address Library's current v13 title differs from the older AE filename wording.
   Resolve its actual artifact, then verify its version database for the local
   executable. No automatic Nexus acquisition is authorized.
3. Store Java registration is a placeholder, not ownership/content proof. Emma
   must use her entitled Microsoft account for bundled Prism; that flow is untested.
4. Prism may run under Explorer outside the SKSE Job Object. Supervision must
   disclose and respect this ownership boundary without killing foreign processes.
5. Runtime writes include logs/dumps and user saves in Documents as well as the
   SkyCraft LocalAppData tree. Preserve worlds and account state by default.
6. All high-risk transaction guarantees and live acceptance remain unproven.

If Emma approves a specification adjustment, resume the milestone implementation.
Do not ask for first Skyrim write until all fixture gates pass and Emma has been
told to make an external Skyrim backup. Ask separately before the exact live
loader launch.

## Documentation validation

PASS: exactly six authored files staged; exact staged content reviewed; whitespace
check clean. All seven generated/private/game/binary path examples are ignored.
The private-path/key scan found only the intentionally recorded Windows Documents
known-folder result; no BO2 private path values or keys are present. No remote is
configured. This is documentation validation, not a substitute for any Cargo test.
