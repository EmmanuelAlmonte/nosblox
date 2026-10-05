# Milestone 1 correctness review — final pass 2 of 2

2026-10-05. **Independent snapshot: the last pass required one P1 fix.** All five
pass-1 counterexamples passed focused independent validation. The coordinator
subsequently fixed the last finding as recorded below. Two-pass budget complete.
Only this report was edited. Source fixes remain coordinator-owned.
Everything executed used synthetic temporary bytes; no real-game interaction.

## P1 — Replaced staging file commits foreign bytes

Locations: `crates/nosblox-core/src/deploy.rs:734`;
`crates/nosblox-core/src/util.rs:141`, `:171`.

Repro: replace the staging file before commit.
Observed: `WRITE_VERIFY` after foreign bytes replace original;
uninstall returns `TOUCHED_DRIFT`.
The identity comparison checks two replacement handles, not journaled ownership.
Fix: verify journaled FileId and pinned image hash on commit handle.

## Reproduction evidence

Independent compiled harness staged a 120 MiB synthetic image. While its temporary
file was empty, another owned synthetic file replaced it using
`SetFileInformationByHandle(FileRenameInfoEx)`.
The committed destination contained `foreign staging bytes`; its FileId differed
from `pending_temp.identity`. Post-image verification follows replacement,
leaving restoration blocked. Harness: `stage-handle.rs` / `stage-handle.exe`.

## Earlier findings — verified fixed

- Missing backup: reconstructed; missing original: `PRE_IMAGE_MISSING`.
- Destination edit: `TOUCHED_DRIFT`; bytes preserved.
- Changed CLI transaction: `PLAN_DRIFT`; replacement untouched.
- Separate data directories: overlap and concurrent access refused.
- Terminal temp collision: `OWNERSHIP`; foreign bytes preserved.

## Additional validation

Three focused existing tests passed: matching-original backup reconstruction,
lost-original refusal, and exact round trip. Independent Engine and compiled-CLI
round trips passed deep verification; ownership markers disappeared afterward.
The previously reported 77 install/52 restore child-exit matrix and keeper
integration were not rerun. Manual components and live-game restoration remain
untested.

## Temporary artifacts and cleanup

Evaluator harnesses and fixtures remain beneath these owned temporary roots:

- `nosblox-review-pass1-f784ec9da50b465cbde35dc9a6f3c315`
- `nosblox-review-pass2-47a7cf6065274065b3d9378ac4c3ed6a`

Pass-1 recursive PowerShell cleanup was rejected: **"blocked by policy"**.
No detailed reason supplied. Pass 2 did not retry that rejected action.
Exact absolute paths are provided to the coordinator in chat.

## Reviewed source identity

Source SHA-256 stayed unchanged during this pass:

- `deploy.rs`: `4f86d89ca75055d42dfdc4924a911b7529764989721f28449c0ff7568933027d`
- `util.rs`: `b55c963d603c9e0cff1ff4640d1863beedd8b3d224e661e34439916e96d86980`
- `main.rs`: `49929206bb87ef6e4fcd4353300c49df58a0c65a48d4795516111af11ddc514a`

## Coordinator closeout after the final independent pass

The last staging-substitution finding is fixed: checked_replace receives the
journaled FileIdentity and pinned image SHA-256, then verifies both on the exact
retained commit handle before any destination mutation. It retains that handle
through the rename and fsync. A new targeted regression passes both substitution
while the original stage is empty and in-place byte edits before commit; original
bytes remain unchanged and foreign stage bytes are preserved. This validation is
coordinator-run, not a third independent review. No reported finding remains open.

Actual CLI integration also exposed an acknowledgement/report timing race. When
the keeper has taken over from a dead originating CLI, it now publishes the final
session report before keeper.finished. Focused actual-CLI and all 18 supervisor
tests passed after the fix.

Source checking corrected SKSE's numeric PE resource layout: the official v2.3.1
RC file encodes 0.2.3.1, rather than 2.3.1.0. Sanity checks and synthetic PE cases
now use that source-proven form. Actual Nexus artifacts remain unverified.

The coordinator inspected four exact run-owned temporary roots, confirmed all
descendants stay inside them and found no reparse points. A narrower native
PowerShell file/empty-directory cleanup was also rejected before execution:
"blocked by policy". The roots remain outside Git, including the separate
archive-smoke root. No workaround deletion was attempted after that rejection.
