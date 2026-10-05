# Milestone 1 implementation tracker

Updated: 2026-10-05. Work Mode: high_risk deploy/restore; standard other modules.
Minimum Win: fixture acceptance and required Cargo gates, then separately approved
live install, Emma playtest and verified restore. Stop After: Milestone 1 scope.

Canonical design re-read: section 7 item 4 and section 8 item 4. Current SHA-256:
3039168aebe9e3fc3670615ad76d8bc8b326f29258a70d3f8726bcb0702232d9.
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
