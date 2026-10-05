# Milestone 1 implementation tracker

Updated: 2026-10-05. Work Mode: high_risk deploy/restore; standard other modules.
Minimum Win: fixture acceptance and required Cargo gates, then separately approved
live install, Emma playtest and verified restore. Stop After: Milestone 1 scope.

Canonical design re-read: section 7 item 4 and section 8 item 4. Current SHA-256:
ae47864fdac9032e3d73c32790bb945bc6767bf720ee74fabff61e368c1b77e0.
The earlier direct SKSE blocker is resolved by Emma's manual-acquisition decision.

## Execution and ownership

Coordinator implements manifest/schema, deploy/restore, common filesystem helpers,
CLI and integration. Independent bounded workers may own detection and
archive/component/supervisor modules without sharing edits. One independent
high-risk evaluation lane reviews the integrated transaction boundary.
Review budget: at most two review passes, with focused defect fixes/checks between.
Fixture validation continues while manual component pins are unresolved.
Parent goals infrastructure is absent and will not be recreated.

## Acceptance state

- Implemented/tested: manifest v1 and validate-only BO2Rust contract, measured HEAD.
- Implemented/tested: registry/policy, 20 Steam/detection cases and version resources.
- Implemented/tested: cache/ZIP/.7z/manual path, 30 synthetic archive/component cases.
- Implemented/tested: restore round trip and real-exit fault injection: 77 install
  and 52 restore points. Six counterexample regressions cover first-review defects.
- Implemented/tested: drift-blocked launch, Job keeper and five declared logs;
  18 supervisor cases plus actual CLI detachment/restore smoke passed final suite.
- Implemented/tested: CLI paths and confirmation; same-transaction restore consent.
- Done final checks: cargo test 98 passed/0 failed/3 child entrypoints ignored;
  clippy all targets denied warnings and fmt check clean. Portable compile clean.
- Both independent passes completed; all six findings fixed. Earlier five were
  independently rechecked; final staging fix has focused coordinator validation.
- Done actual archive smoke: verified SkyCraft bytes and all five member pins.
- Four run-owned temporary harness folders remain outside Git after automatic
  cleanup rejection. Exact paths/reason are in report-m1.md.
- Done: five ADRs, including dependency rationale; 77 dependency license notices.
- Awaiting future gate: Emma supplies both Nexus files when code is ready; first
  legitimate acquisition establishes committed pins. No game write or launch now.
- Awaiting future gates: fixture gates, external Skyrim backup and first-write
  approval; separate exact-command launch approval and Emma playtest; uninstall.

Do not replace untested acceptance with claims based only on code review.

## Continuation: findings and forward compatibility

Requested 2026-10-05. Original five review findings and the later staging finding
are already fixed in source commit 6603f9f. Revalidate them before the next checkpoint.
The stray crates/nosblox-core/existing.ini contains 22 synthetic bytes from the
earlier cwd-relative Windows rename probe. Remove it and reject relative mutation
targets, with a regression. Verify owner marker absence after restore verification.

Work Mode remains high_risk deploy/restore; standard other requested additions.
Minimum Win includes every new fixture criterion below, then all original live
gates. Stop After: these local metadata/control safeguards only; no payment,
Nostr, scanning, vault, UI, online revocation or port execution.

Coordinator owns ledger installation authority, CLI integration, absolute targets,
cleanup and documentation. Disjoint workers may own supervisor recovery/isolation,
schema metadata and local hash approvals/blocklist. New integrated review budget:
at most two passes, including detected-installation authority, edited ledgers,
manifest rejection and restore control. Commit a checkpoint before new additions;
commit the final reviewed continuation after pass 2. No remote or push.

- Pending: automatic reboot proof and confirmed lost-keeper recovery; active
  canonical game-root process still blocks; no process termination for recovery.
- Pending: repair/uninstall re-detect installation and package/game identity before
  writes; edited ledger cannot redirect an operation to another tree.
- Pending: required runtime-download metadata, repository/commit/licence/notices
  provenance, optional format-only tip recipients; prohibited payment/trust fields.
- Pending: local native-hash approvals, new-hash reapproval, local blocklist checked
  at install and every launch; revocation still permits restore.
- Pending: explicit game environment allowlist, no inherited game/keeper handles,
  no game secrets/internal environment, injected elevation refusal and writable
  unelevated deployment; never elevate.
- Pending: ADR 0006 boundaries, keeper/antivirus-heuristic disclosure and exact
  manual-download save locations/CLI instructions.
- Pending: list exact four run-owned Temp paths to Emma before bounded cleanup;
  preserve/report any action automatic approval review still rejects.
- Pending: clean final Cargo gates, new test counts, evidence and local checkpoints.
