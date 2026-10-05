# MODLOG

## 2026-10-05 - Step 0 reconnaissance

Work Mode: high_risk for future deploy/restore; standard for other milestone work.
Minimum Win: specified fixture tests and approved live install/launch/restore.
Stop After: Milestone 1; no out-of-scope subsystems.

- Read the canonical architecture, domain guides and requested Bridgeworks leaf
  references. Bridgeworks and BO2Rust were inspected read-only.
- Read Skyrim executable version resources and SHA-256; confirmed Steam build hint.
- Inspected Store package registration, manifest and placeholder payload; no
  Minecraft account or ownership assertion was made.
- Read official current SkyCraft/SKSE/Address Library compatibility metadata.
- With Emma's explicit approval, acquired SkyCraft-0.1.2.zip outside this repo,
  matched its size/hash and inspected both ZIP directories and stock INI.
- Verified log names and additional crash-dump locations against current source.
- Inspected BO2Rust server/readiness/client contract without running it or
  recording private configuration values in this repo.
- Initialized this local repository with a whitelist .gitignore and documentation.
- Stopped before code: the specified direct SKSE build download cannot currently
  be resolved from the checked official distribution surfaces. Manual SKSE
  acquisition is a proposed change requiring Emma's decision.

Validation: artifact size and SHA-256, in-memory ZIP inspection, source reads,
registry/Store metadata inspection and documentation/whitespace review only.
Automated tests: 0. Live game checks: 0. See docs/report-m1.md.

## 2026-10-05 - Fixture implementation and gated handoff

- Emma approved the generic manual SKSE/Address Library acquisition path and
  corrected the canonical design. Initial pins remain explicitly UNRESOLVED.
- Implemented the Cargo workspace, manifest/schema/registry, bounded detection,
  cache/ZIP/.7z/manual sanity checks, transaction ledger/restore/repair, supervisor
  with ephemeral keeper and all requested CLI commands. BO2Rust validates only.
- Preserved Data-relative SkyCraft member hashes and delegated Minecraft account
  entitlement to Prism. No Store installation requirement was added.
- Two independent transaction reviews reproduced six concrete defects; all are
  fixed. Earlier five were independently rechecked; the final staging fix has
  coordinator-run substitution/in-place-edit regressions. No third review loop.
- Added canonical-installation ownership, current-transaction confirmation,
  missing-backup revalidation and protected source/destination commit handles.
- Actual CLI synthetic detachment smoke preserves the game/grandchild, blocks
  mutation while active, captures isolated companion logs and restores exactly.
- Fixed final keeper acknowledgement ordering and the source-proven SKSE numeric
  PE version layout 0.2.3.1; Windows synthetic-resource checks pass.
- Final cargo test: 98 passed, 0 failed, 3 ignored child-harness entrypoints that
  are explicitly exercised by parent tests. Fault coverage: 77 install + 52
  restore real process exits. Final clippy and formatting checks pass.
- Read-only CLI games found the exact Skyrim fingerprint, all three flagged
  titles and the registered Java placeholder, with zero discovery diagnostics.
- A compiled read-only Rust smoke decoded all five actual approved SkyCraft ZIP
  members and matched their recorded sizes/hashes. No extraction into Skyrim.
- Four exact run-owned temporary harness roots remain outside Git: automatic
  approval review rejected both prior recursive and coordinator's verified leaf/
  empty-directory cleanup with "blocked by policy". Details in the final report.

No Nexus acquisition by the agent, real Skyrim write/launch, gameplay verification,
real uninstall, system setting change, new toolchain, remote or push occurred.

## 2026-10-05 - Continuation findings and local admission boundaries

- Checkpoint 7905c40 records the revalidated original replay/confirmation/ownership
  fixes, absolute mutation-target regression and marker-free restore verification.
  The stray existing.ini held 22 synthetic bytes from the old relative rename
  probe; it is removed. No generated game tree or private data is committed.
- Fresh Steam detection binds install/repair/uninstall to the canonical package
  installation. Edited ledgers and disappeared installation metadata refuse writes.
- Added startup-event reboot proof and confirmed full-image recovery with fresh
  inventory; active/root processes and inaccessible inventory still block. No
  recovery terminates a process.
- Added source/commit/licence/notices provenance, format-only tip recipients and
  required runtime-download declaration. SkyCraft explicitly declares Prism's
  downloads; recursive payment and self-trust claims are refused.
- Added per-hash native approval and local revocation at install/replay/launch;
  changed hashes require approval and revoked deployments remain restorable.
- Explicit game environment, no inherited game/keeper/helper handles, injected
  elevation refusal and unelevated deployment checks. Existing Windows features
  enable boot/process evidence without fetching dependencies.
- Added ADR 0006, keeper disclosure, recovery limits and exact manual-save/import
  instructions. No payment, vault, scanning, online revocation or port execution.
- Current integrated tests: 152 passed, 0 failed, 3 exercised child entrypoints
  ignored; 77 install + 52 restore crash points. Clippy/fmt and portable checks pass.
  Independent continuation pass 2 is clean: both P1 probes now refuse safely;
  70 independent tests and 77/52 crash points passed. Final checkpoint is the
  commit containing this entry, after the earlier 7905c40 checkpoint. No push.
- Exact Temp cleanup retry was rejected before execution, "blocked by policy";
  four earlier owned roots remain. The final review's exact fifth Temp root was
  listed to Emma before bounded cleanup, which was also rejected before execution.
  All five remain; no workaround deletion was attempted.
