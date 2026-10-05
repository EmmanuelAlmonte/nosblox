# Milestone 1 implementation tracker

Updated: 2026-10-05. Work Mode: high_risk deploy/restore; standard other modules.
Minimum Win: fixture acceptance and required Cargo gates, then separately approved
live install, Emma playtest and verified restore. Stop After: Milestone 1 scope.

Canonical design re-read: sections 4.10/4.11, 5 ADD, 6 and 8 items 7-8. Current SHA-256:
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

- Implemented/tested: manifest v1 and validate-only BO2Rust contract, retained measured source pin.
- Implemented/tested: registry/policy, 20 Steam/detection cases and version resources.
- Implemented/tested: cache/ZIP/.7z/manual path, 30 synthetic archive/component cases.
- Implemented/tested: restore round trip and real-exit fault injection: 77 install
  and 52 restore points. Six counterexample regressions cover first-review defects.
- Implemented/tested: drift-blocked launch, Job keeper and five declared logs;
  23 supervisor cases, 5 recovery units and actual CLI detachment/restore smoke passed.
- Implemented/tested: CLI paths and confirmation; same-transaction restore consent.
- Done final checks: cargo test 152 passed/0 failed/3 child entrypoints ignored;
  clippy all targets denied warnings and fmt check clean. Portable compile clean.
- Both original independent passes completed; all six findings fixed. Earlier five were
  independently rechecked; final staging fix has focused coordinator validation.
- Done actual archive smoke: verified SkyCraft bytes and all five member pins.
- Five run-owned temporary harness/review folders remain outside Git after automatic
  cleanup rejection. Exact paths/reason are in report-m1.md.
- Done: six ADRs, including dependency rationale and payment/trust boundaries; 77 dependency license notices.
- Awaiting future gate: Emma supplies both Nexus files when code is ready; first
  legitimate acquisition establishes committed pins. No game write or launch now.
- Awaiting future gates: fixture gates, external Skyrim backup and first-write
  approval; separate exact-command launch approval and Emma playtest; uninstall.

Do not replace untested acceptance with claims based only on code review.

## Continuation: findings and forward compatibility

Requested 2026-10-05. Original five review findings and the later staging finding
are already fixed in source commit 6603f9f. Checkpoint 7905c40 follows passing
revalidation and records the absolute-target/marker regressions. The stray held
22 synthetic bytes from an earlier relative Windows rename probe; removed.
Public mutation targets now require absolute paths; post-restore marker absence
and verification both pass.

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

- Done/tested: automatic reboot proof and confirmed lost-keeper recovery; active
  canonical game-root process still blocks; no process termination for recovery.
  Inaccessible/protected inventories remain blocked even with confirmation.
- Done/tested: repair/uninstall re-detect installation and package/game identity before
  writes; edited ledger cannot redirect an operation to another tree.
- Done/tested: required runtime-download metadata, repository/commit/licence/notices
  provenance, optional format-only tip recipients; prohibited payment/trust fields.
- Done/tested: local native-hash approvals, new-hash reapproval, local blocklist checked
  at install and every launch; revocation still permits restore.
- Done/tested: explicit game environment allowlist, no inherited game/keeper handles,
  no game secrets/internal environment, injected elevation refusal and writable
  unelevated deployment; never elevate.
- Done: ADR 0006 boundaries, keeper/antivirus-heuristic disclosure and exact
  manual-download save locations/CLI instructions.
- Listed exact four owned Temp paths; bounded cleanup again rejected before
  execution, "blocked by policy". No workaround deletion. Roots retained.
- Done: continuation independent pass 2 clean; both original probes now refuse.
  Final Cargo gates clean: 152 passed; readonly-target and both review regressions included.
  Final local checkpoint is the commit containing this closeout; original pass-1
  continuation checkpoint is 7905c40. No remote/push.

Continuation pass 1 found two P1 defects: changed write/baseline intent could
redirect restore inside the detected tree, and confirmation could outlive the
revocation check. Durable original intent plus owner Plan digest, structural
pre-image membership checks and post-confirmation/pre-resume gates now fix both.
Focused regressions and final full suite pass. Independent pass 2 rechecked both
probes and 70 current tests plus 77/52 crash injections, with no remaining defect
in scope. Budget complete; no third pass. The evaluator's exact owned Temp root
was listed to Emma; bounded cleanup was rejected before execution. All five
remaining roots are in report-m1.md.
