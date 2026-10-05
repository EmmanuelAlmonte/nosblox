# Milestone 1 implementation and gated handoff report

Date: 2026-10-05, America/New_York.
Status: **fixture implementation ready; real component pins and live acceptance pending**.
Work Mode: high_risk deploy/restore; standard other modules.
Minimum Win remains incomplete until the approved live install, Emma playtest and verified uninstall.
Stop After: Milestone 1 scope only.

## Attention and next gate

Emma must download and supply both original Nexus archives. See [exact instructions](manual-acquisition.md).
SKSE Steam release 2.3.1 and Address Library All in One (1.7.104.0) v13 are the source-advertised matches.
Exact archive filenames, byte sizes and SHA-256 remain UNRESOLVED.
First legitimate acquisition establishes the committed pins with acquired-by Emma / official page / real date provenance after content/runtime sanity checks.
No agent Nexus download, scraping, account key or challenge bypass was used after that decision.

The four verified, run-owned temporary harness roots remain outside Git.
Automatic approval review rejected cleanup with **"blocked by policy"**, including the coordinator's narrower native PowerShell file/empty-directory attempt.
No detailed reason was supplied; no workaround deletion followed.
Exact retained roots are listed below. This is a real cleanup limitation, not a game-install cleanup failure.

## Implemented

Cargo workspace: nosblox-core catalog, detect, components, cache, deploy, supervisor and common filesystem helpers; nosblox-cli.
Cargo.lock is included in the reviewed local source commit; no remote/push.

- Manifest v1 separates passthrough from port. Unknown operations/fields, escaping paths and UNRESOLVED values fail validation.
- Registry supports measured Skyrim 1.7.104.0 and informational Minecraft Store placeholder detection. Policy refuses the three requested online/anti-cheat titles.
- Both manual components share exact-filename/size/hash/provenance admission and ZIP/.7z runtime sanity checking.
- SkyCraft's five actual members are Data-relative; component file mappings are populated only from actual accepted archives.
- Cache imports verify byte size/hash and preserve corrupt existing entries. Archive readers bound entries, headers, dictionaries and decoded bytes before writing any game path.
- Deploy saves original touched hashes and pre-images, applies verified post-images atomically, journals intent and verifies the result.
- Restore reverses the ledger, verifies original bytes/absence and tree membership, and removes only proven transaction additions.
- Repair replays or rolls back interrupted deploy/restore. Lost backups are reconstructed only from matching original bytes; otherwise replay refuses.
- Canonical-installation mutex plus .nosblox-owner.json coordinate across data roots. That internal game write is displayed in the plan and removed after verified restore.
- Confirmation is bound to the same transaction under lock. Guarded commit verifies journaled staging identity/hash and destination identity/hash on retained handles.
- Launch blocks game/loader drift, assigns a suspended loader to a Job, starts an ephemeral hidden keeper before resume, tracks whole-Job emptiness and collects only declared changed logs.
- BO2Rust's source-build, separate server/client roles, readiness/launch files and multiple content-mode argument variants validate; nothing executes the port.

No UI/Tauri, Nostr, multiplayer, catalog service, publishing, extra store/title execution or virtual filesystem was built.

## Final commands and results

CARGO_NET_OFFLINE=true was process-scoped for the required literal Cargo commands. No persistent system setting changed.

| Command/check | Result |
|---|---|
| cargo test | PASS: 98 passed, 0 failed, 3 ignored child-harness entrypoints |
| cargo clippy --all-targets -- -D warnings | PASS, clean |
| cargo fmt --check | PASS, clean after formatting the final added negative case |
| cargo check --offline --all-targets | PASS |
| cargo check --offline -p nosblox-core --target wasm32-unknown-unknown --lib | PASS, clean on already-installed target; no native runtime claim |
| nosblox validate manifests/bo2rust.json | PASS, kind port, validate-only |
| nosblox validate manifests/skycraft.json | Expected rejection: UNRESOLVED; no installation attempted |
| Installed Python jsonschema Draft202012Validator | Schema valid; BO2Rust passes; unresolved SkyCraft rejected |
| nosblox games | PASS: two Steam roots, zero diagnostics; exact Skyrim fingerprint and all three policy-blocked titles; Java registered-placeholder |
| Compiled read-only Rust archive smoke | PASS: actual approved SkyCraft ZIP decoded in memory; 5/5 member sizes/hashes matched; no game extraction/execution |
| Targeted deploy fault matrix | PASS: 77 install + 52 restore real child-process exits, each followed by repair and verification |
| Actual compiled CLI synthetic launch/keeper/uninstall smoke | PASS: originating CLI killed by its own child handle; game/grandchild survive; writes blocked while active; whole tree completion, root7/game23 exits, isolated latest.log capture and deep restore |
| Seven review counterexample cases/regressions | PASS: backups, touched edits, changed confirmation, cross-data ownership, foreign temp collision, stage substitution and in-place stage edits |
| git diff --check / git diff --cached --check and staged review | PASS: 36 deliberate source/documentation paths, no binary indicators, clean whitespace, no remote |

Test counts by Cargo target:

| Target | Passed | Ignored |
|---|---:|---:|
| CLI unit | 2 | 0 |
| CLI integration | 7 | 0 |
| Core unit (includes 1 detection unit) | 22 | 1 |
| Archive/component integration | 30 | 0 |
| Detection integration | 19 | 0 |
| Supervisor integration | 18 | 2 |
| Total | **98** | **3** |

The ignored cases are child entrypoints, explicitly invoked by parent fault/process tests. They are not three unexecuted features.
The 129 crash points and extra archive/runtime smokes are coverage details, not extra Cargo test-count inflation.
All game trees/programs in fixture checks contain authored synthetic data/code only.

## Review and corrections

Two independent high-risk review passes were completed; the declared budget is exhausted.
Pass 1 reproduced five defects. Their fixes were independently rechecked in pass 2.
Pass 2 found staging-file substitution; the coordinator fixed it and ran direct regressions proving the original is never replaced by a substituted/edited stage.
There was no third independent review or automatic loop.
See [review snapshot and coordinator closeout](review-m1.md).

Development checks exposed and corrected:
- Restore mtime needed a Windows write-attributes handle.
- A crash before restore intent becomes durable can legitimately repair to deployed.
- Existing Windows rename APIs conflicted with guarded destination sharing; the final handle-based commit is fixture-tested and uses complete target paths.
- keeper.finished briefly preceded the canonical final report after takeover; final report now publishes first.
- SKSE release 2.3.1's official numeric PE resource is **0.2.3.1**, not the initially assumed 2.3.1.0. Source proof and negative/positive synthetic resources now enforce the correct tuple.
- A standalone archive-smoke link first missed the existing Windows binding import-library path; adding that cached path fixed it without installing anything.

## Acceptance state

| Requirement | Result/evidence |
|---|---|
| Fixture install -> uninstall original tree and touched hashes | PASS, including CLI round trip and deep fixture baseline |
| Crash every recorded install/restore step -> repair | PASS: 77 + 52 real exits; deployed/restored convergence |
| Changed executable blocks launch with version remedy | PASS, library and actual CLI; no process created |
| Escaping path, unknown operation, UNRESOLVED rejection | PASS |
| Flagged online/anti-cheat deployment refusal | PASS, all three requested entries |
| Bridgeworks parser/discovery cases ported | PASS on Windows; junction cases included |
| Required Cargo test/clippy/fmt gates | PASS |
| Port manifest shape/schema | PASS, Rust plus independent JSON Schema; never executed |
| Real SkyCraft install | NOT RUN: actual manual files/pins and first-write approval pending |
| Real SKSE start / plugin load / hidden Minecraft | NOT RUN: separate launch approval and Emma playtest pending |
| Real uninstall/baseline verification | NOT RUN: no live deployment exists |
| CLI cold direct-download branch | IMPLEMENTED, NOT LIVE-RETESTED; approved SkyCraft was already cached |
| Linux native/FIFO runtime | NOT RUN on this Windows host; portable compilation is separate evidence |

## Pinned values and sources

All dates checked: **2026-10-05**, unless a release publication time is explicitly shown.
No missing artifact value was invented.

| Item | Value/source |
|---|---|
| Local Skyrim executable | File/product 1.7.104.0; 37,910,440 bytes; SHA-256 846efccf0c1374d71f892907f46549560f2fcb0a75cb87a3eed438baa0f1402f; actual local FileVersionInfo/hash, recon and final nosblox games |
| Steam hint | 489830 / build24914197, read local app manifest; not runtime admission by itself |
| SkyCraft release | v0.1.2, published2026-10-01T01:37:22Z; [official release](https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.2) and [API](https://api.github.com/repos/chasmlol/SkyCraft/releases/latest) |
| SkyCraft archive | SkyCraft-0.1.2.zip, 25,111,237 bytes, SHA-256 1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3; [actual approved asset](https://github.com/chasmlol/SkyCraft/releases/download/v0.1.2/SkyCraft-0.1.2.zip), published digest matched downloaded bytes |
| SkyCraft.dll | 4,036,608 bytes; 72b0d231f4632cf2268514eece90e9b7adaa2b59c648fcf14aaf55a6513eefa3; measured verified archive member |
| SkyCraft.ini | 920 bytes; c8a2960c487b6f0ac6767028fff02e23f4c0bbd98444d4f9ab063237f99c32d4; measured verified archive member |
| SkyCraft-Minecraft.zip | 23,953,382 bytes; d83b6f3168d7804dd4705b96f606304d6988cab03a995d3f7352f94d95a3159e; measured verified archive member |
| Bundled LICENSE.txt | 1,086 bytes; ddd86554d7d479eccf870d1cfeecd9480cfabe8025762776b6d784d185b21dd9; measured verified archive member |
| Bundled THIRD-PARTY-NOTICES.md | 1,412 bytes; c37067d07a37ccd7ab6534cc0de1cf7c7f26d1435cc26aa4851b25cbb1c4e3cd; measured verified archive member |
| SKSE compatibility | Release2.3.1 -> Skyrim1.7.104; [official site](https://skse.silverlock.org/) and [source version header](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_common/skse_version.h) |
| SKSE numeric PE resource | 0.2.3.1 from [official RC](https://github.com/ianpatt/skse64/blob/v2.3.1/skse64_common/skse_version.rc); actual downloaded executable still pending |
| SKSE actual archive pin | Filename / exact bytes / SHA-256 **UNRESOLVED**; [official Nexus page](https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files) |
| Address Library compatibility | v13, All in One (1.7.104.0); [author's Nexus page](https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files); filename/bytes/SHA-256 **UNRESOLVED** |
| Address Library header format | [author's binary writer](https://github.com/meh321/AddressLibraryManager/blob/main/Manager.cs); actual downloaded database pending |
| Bundled Prism/mod versions | Prism11.1.1, Minecraft26.3, Fabric API0.161.0+26.3, e4mc6.2.2; tagged packaging source and observed inner ZIP, [package.ps1](https://github.com/chasmlol/SkyCraft/blob/v0.1.2/tools/package.ps1); no separate dependency artifact claim |
| BO2Rust source | [actual origin](https://github.com/MarniBands/BO2Rust.git), observed HEAD9efac0eb75c7b02ce249cb9d2d39b895bab581a6, workspace0.1.0; launch shape read locally, source build untested |
| Current architecture reference | 3039168aebe9e3fc3670615ad76d8bc8b326f29258a70d3f8726bcb0702232d9; locally re-read sections7/8 after correction; Bridgeworks unchanged by this task |

Four newly fetched approved archive crates, exact bytes/checksums and official download URLs are in [dependency ADR0005](adr/0005-dependencies.md).
Every resolved transitive version/checksum is in Cargo.lock; corresponding source URLs/licenses are in THIRD_PARTY_NOTICES.md (77 graph entries, 41 exact license/notice texts).
This is dependency provenance, not a claim that each target-specific crate is linked on every platform.

## Resource ownership and retained evidence

- Pre-existing: original games, Bridgeworks uncommitted work/tags, BO2Rust/private configuration, toolchains/system settings preserved.
- Product-owned cache: the explicitly approved SkyCraft ZIP retained under LOCALAPPDATA/nosblox/cache by its SHA-256; no game/credential/raw runtime evidence in Git.
- Test-owned runtime: synthetic children/keepers use explicit bounded lifetime/release gates; no ongoing service retained.
- Run-owned temporary files remain solely because automatic cleanup review rejected deletion. No deployment-owned real-game resource exists yet.

Verified retained roots:
- C:/Users/emman/AppData/Local/Temp/nosblox-detect-harness-72c370408b4b484fba77cba311a5d896
- C:/Users/emman/AppData/Local/Temp/nosblox-review-pass1-f784ec9da50b465cbde35dc9a6f3c315
- C:/Users/emman/AppData/Local/Temp/nosblox-review-pass2-47a7cf6065274065b3d9378ac4c3ed6a
- C:/Users/emman/AppData/Local/Temp/nosblox-archive-smoke-b11046f8b191417e8433a5667afcfd99

Each root and every descendant was checked against its exact absolute boundary; no reparse points were found.
Do not delete other Temp folders by prefix or recreate missing workspace infrastructure.
Parent goals index/README, validator and TASKS.md are absent and were skipped; parent Git discovery failed and was not repaired.

## Open risks and next action

1. The actual Nexus archives may expose unsupported archive/layout details despite synthetic tests; pin/bootstrap must fail visibly rather than guess.
2. Live plugin loading, first Prism sign-in/downloads, hidden Minecraft and restoration remain unproven. Emma owns gameplay verification per guide05; agent visual verification is prohibited.
3. Prism/Minecraft start through Explorer and remain outside the loader Job. Short-lived owned descendants may have unavailable exit codes; whole-Job emptiness still controls completion.
4. Loss/corruption or conflicting edits in private deployment data refuse recovery rather than overwrite unowned bytes. Preserve the original data root and game ownership record.
5. Baseline proves paths and touched bytes, with optional full hashes; it does not assert filesystem inode/ACL/alternate-stream identity or rollback of external saves/worlds.
6. The last review finding and subsequent source/keeper corrections have focused coordinator checks; no third independent pass was run beyond the declared budget.
7. Four owned temporary harness folders need manual cleanup because automatic review rejected deletion.

**Next owner/action:** Emma supplies both downloaded file paths and actual acquisition date.
Then measure/sanity-check and locally commit pins, prepare the full plan, ask for the separately backed-up first Skyrim write, then the exact loader launch and Emma playtest, and finally verify live restoration.
No milestone completion claim is made before those live acceptance items pass.
