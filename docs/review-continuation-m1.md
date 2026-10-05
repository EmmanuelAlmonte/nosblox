# Milestone 1 continuation: independent evaluation

Date: 2026-10-05. Work Mode: high_risk deploy/restore, standard remaining work.
Declared continuation budget: two passes, requested after the outside findings.
This record covers new integrated authority, metadata/admission and supervision
work. The original six findings and their two passes remain in review-m1.md.

## Pass 1

Independent evaluator reproduced two P1 defects using authored synthetic bytes
and compiled owned programs entirely under its own Temp root:

1. An edited ledger redirected an added-file write entry to an untouched file
   inside the detected game root. Original ownership omitted the Plan digest.
   Uninstall-confirmed and rollback deleted the file before late tree verification
   failed. Fresh root discovery and transaction-id confirmation alone were
   insufficient to establish touched-file authority.
2. A local loader revocation added while launch waited for YES was missed: the
   gate ran before confirmation, and the owned loader executed afterward.

The evaluator independently ran 90 tests with no failures, including the original
five counterexamples, stage-substitution regression, new detection/permission
checks and supervisor/trust cases. That does not claim independent execution of
the coordinator's entire suite. No real game, network, service, source edit,
staging or commit occurred in evaluation.

## Coordinator corrections and focused evidence

- Durable original Plan intent.json precedes the first ledger commit. Existing
  transaction authority compares that record before repair/uninstall writes.
  Owner bytes include its SHA-256. Baseline/pre-image membership, mtime and optional
  deep original hashes must agree before restoration.
- One regression checks redirected writes, a coherently changed baseline,
  injected cleanup and pre-image changes. Each operation refuses before game
  mutation. Coordinated edits to ledger and intent still conflict with the claimed
  owner and preserve the untouched file. Original restored intent completes deep
  uninstall verification.
- CLI consent/revocation is rechecked after confirmation and after keeper readiness
  before ResumeThread. An actual CLI child receives a revocation while at Type YES
  and refuses without creating a session. A callback fixture revokes while the
  assigned root is suspended; only that root is disposed, active count becomes
  zero and the owned loader never executes. Restore afterward verifies.
- Both targeted regressions and all-target Clippy passed. Final Cargo suite:
  152 passed, 0 failed; three child entrypoints ignored at top level and exercised
  by passing parent tests. Fault matrix: 77 install plus 52 restore crashes.

## Final independent pass 2 of 2

No remaining defect found within the requested reviewed scope. Both original
probes were rebuilt independently and now refuse before mutation/execution:
the entire synthetic game tree and exact ledger bytes remain unchanged when
uninstall-confirmed or rollback sees redirected writes. A revocation inserted
at the real CLI confirmation prompt yields REVOKED_HASH, no loader marker and no
session creation.

A separate real CLI probe inserted revocation while the root was assigned and
suspended, before keeper readiness. Refusal occurred after keeper.ready appeared;
only the just-created suspended root was disposed. No loader marker appeared,
activity was false, and uninstall/full verification succeeded while revoked.

Independent current tests: core 41, CLI integration 10, detection 19; **70 passed,
0 failed**. The one ignored core entrypoint was exercised by the passing
**77 install + 52 restore** real-exit matrix. Earlier trust/environment/handle/
recovery surfaces retain independent pass-1 evidence and current coordinator
full-suite evidence. Review budget is complete; no third pass occurred.

Reviewed source SHA-256:

- deploy.rs: dca4051358befed064882b42977ee235744038f9943a123cac200bc7e2effeae
- main.rs: 8d78d00f075cf80179c510c1b6f1ff6a4696feb6e8ceca367e288a4661863df9
- CLI tests: 3c89f2349367339e54606e0cee30b657c52ef56ee016ec53130fecb3de3ffdc5
- supervisor.rs: fa2ac29a2db3004412ae3ece4ce39a499d9253f6e0db5855ac27c7eab5dc8348
- trust.rs: 704bc43a062f17a82998929200fca9c4017e2c665ef9ef26e3a56966a6c2d749
- util.rs: de70819883a9e8c00e9a6beeea17ab1d5f0b796dfbc78e51087d4cb218eef426

Live install, gameplay and restoration remain untested and separately gated.

## Evidence ownership

Raw test products, logs and synthetic trees are not committed. The retained
evaluator root is:
C:/Users/emman/AppData/Local/Temp/nosblox-continuation-review1-7f876331e35942d6a02ace52c8a2469c.
Both passes used this same root. After recording results, the coordinator listed
the exact absolute path to Emma before attempting bounded cleanup. Its outcome
is recorded in report-m1.md. Prior four cleanup roots are listed there.
No running game or ongoing service is retained.
