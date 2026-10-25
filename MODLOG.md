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

## 2026-10-07 - Ordinary Windows paths at the launch boundary

Work Mode: standard. Minimum Win: ordinary child paths, refusal tests, canonical
fixture request coverage and all requested offline Cargo checks. Stop After:
launch-path conversion only. Independent final review budget: one pass; completed
with no concrete defect found.

- Emma reported SKSE 2.3.1 / Skyrim 1.7.104 / SkyCraft 0.1.2 failing when nosblox
  passed verbatim paths, while her manual ordinary-path launch loaded SkyCraft and
  started Minecraft. This is Emma's live evidence, not an agent-run game test.
- Added a Windows-only, UTF-16-preserving `ordinary_child_path` helper. It removes
  the local drive verbatim prefix, preserves ordinary drive paths and refuses
  UNC/device/other namespaces, paths longer than 259 UTF-16 units (260 including
  NUL), traversal, trailing dots/spaces, reserved device names, repeated separators
  and special characters that would change path meaning. No dependency changes.
- Loader application name, cwd and game environment paths are converted after
  canonical containment/hash checks. The environment allowlist stays unchanged.
  Internal helpers also receive an ordinary application/argv[0] and cwd; keeper
  data/session path arguments are converted explicitly without rewriting flags.
- `report.game_image` was already canonical, and `observe` already canonicalized
  OS-reported images before comparing. Extracted that existing comparison into
  `matches_game_image` and tested ordinary and verbatim spellings against the same
  synthetic image. Canonical report/recovery paths are retained. Deploy, restore,
  ledgers and detection are unchanged.
- Eight helper units and one synthetic canonical-root request unit were added.
  The request test builds ordinary application/cwd/environment paths, verifies
  their canonical identities and does not spawn or create session data. Existing
  synthetic child tests now also assert ordinary cwd and environment values.
- `cargo test --locked --offline`: 193 passed, 0 failed, 6 ignored (baseline 184
  passed, 6 ignored). Breakdown: CLI units 7, CLI fixtures 21, core units 61,
  components 35, detection 19, supervisor 23, trust 27; doc tests 0. The ignored
  tests are three real-artifact checks and three child entrypoints exercised by
  their parent tests. Existing fixture launch/keeper and crash matrices passed.
- Focused `cargo test --locked --offline -p nosblox-core --lib`: 61 passed,
  0 failed, 1 ignored child entrypoint. `cargo clippy --locked --offline
  --all-targets -- -D warnings`, `cargo fmt --check` and `cargo build --locked
  --offline -p nosblox-cli` each passed. One CLI binary built; zero clippy warnings.
- Skipped: real Skyrim/gameplay retest and real-artifact checks. No downloads,
  new crates, real Skyrim writes, real game launch, system/toolchain changes,
  default Steam-root operations, default nosblox-data operations, remote or push.
  Open implementation questions: none; live plugin loading through this changed
  launcher remains untested. Review worktree and its temporary branch were removed.
- The new path fixture removed itself. Automatic approval review rejected removal
  of this worktree's disposable `target/` build output before execution, with
  "blocked by policy". It remains untracked/ignored; no alternate deletion was
  attempted. Parent goals index is absent; its workflow was skipped.

## 2026-10-06/07 - Pins, desktop wiring, easy setup and live acceptance

- Emma acquired SKSE64 2.3.1 (Steam) and Address Library All in One
  (1.7.104.0) v13 from Nexus on 2026-10-06; their pins are recorded in
  manifests/components.json. Fixed the .7z encoded-header case without
  SubStreamsInfo, the Address Library format-5 header and a writability probe
  that wrongly required FILE_DELETE_CHILD on Steam's "Modify" ACL.
- Desktop: Tauri commands run the CLI as a child process (ADR 0008), with a
  plan digest bound to `install --expect-plan`; features without a backend are
  hidden in the Tauri window. Easy setup: Get button, automatic pickup from
  Downloads/Vortex/MO2, files already in the game folder kept in place, and
  wrong-file diagnoses. Files are accepted only by their pinned size and SHA-256.
- Live (Emma ran every real write and launch): install 156 adds / 0 overwrites;
  SKSE start; SkyCraft load line; hidden Minecraft; playtest. The first launch
  through nosblox failed: verbatim `\?\` paths made SKSE fail to load
  SkyCraft.dll (error 2). fix/launch-paths passes ordinary drive paths and
  refuses unsafe ones; the relaunch loaded SkyCraft. Uninstall stopped with
  RESTORE_TREE_MISMATCH because Skyrim itself created `Debug.log` and empty
  `Creations/`, `Mods/`, `Data/ShaderCache/`; after Emma removed them, `repair`
  restored the 46 original files byte-identically. Details: docs/report-m1.md.
- Repository: Emma approved the private remote EmmanuelAlmonte/nosblox.
- Checks on main after the merges: cargo test 220 passed, 8 ignored; clippy and
  fmt clean; src-tauri 29 passed, 1 ignored; npm 383 tests passed. Not tested:
  `verify --full` live, the native window's Get button and drag-drop.
- Open: uninstall should keep and list game-created additions (in progress);
  release bundling of the CLI and catalog for the desktop app.

## 2026-10-07 - Uninstall keeps game-created additions

- Restore no longer stops on files/directories Skyrim creates during play. They
  are recorded in the ledger as unowned additions, kept, listed by uninstall,
  verify and status, and the restore completes. `--remove-game-additions`
  (uninstall, repair) removes only entries created after the install started,
  not links/reparse points, files up to 1 MiB and empty directories, through
  handle-checked deletion with durable ledger steps. Untouched baseline files
  rewritten by the game are preserved; removal of a baseline file still blocks.
- Coordinator review sent one fix round: an added size/mtime check on untouched
  baseline files would have stuck uninstall after normal game writes; removed.
- Checks (coordinator rerun): cargo test 240 passed, 0 failed, 8 ignored
  (415 crash points); clippy and fmt clean; src-tauri 29 passed; npm 383 passed.
  Not tested live.

## 2026-10-25 - Slice 2 lane B: port-lobby and dev relay

Work Mode: standard. Minimum Win: JA12 and JA16 bind-parser refusal fixtures,
requested offline Cargo checks, local commit. Stop After: lane B; no live relay
exchange or game operations. Two focused self-review passes; no independent
review claimed.

Changed files:

- `crates/nosblox-social/src/signal/message.rs`: `Join::PortLobby`, all D8
  validation and redacting `Debug`; parent descriptor/message Debug delegates to it.
- `crates/nosblox-social/src/signal/envelope.rs`: exact seven-key pre-check,
  preserving typed `UnknownField` versus `InvalidMessage` rejections.
- `crates/nosblox-social/src/signal/store.rs`: regression coverage of existing
  validate-before-prune loading, for inbox, sent history and joinable/joined
  invite descriptors. All 42 corruptions return `SIGNAL_STATE_CORRUPT`, preserve
  bytes and create no extra file. Valid descriptors round-trip unchanged.
- `crates/nosblox-social/src/signal/flow.rs`: targeted `large_enum_variant`
  allowance after the larger Join triggered clippy. Keeps the public Transition
  payloads unchanged instead of introducing a breaking Box type.
- `crates/nosblox-social/tests/signal_port_lobby.rs`: eight integration tests
  covering encrypted round-trip, field/boundary/type/missing/unknown/duplicate
  refusals, Debug redaction and unchanged existing join kinds.
- `crates/nosblox-social/examples/dev_relay.rs`: temporary in-memory LAN relay;
  required `--bind`, RFC1918 IPv4 only, nonzero port, one flushed READY URL line.
  Four unit tests cover the parser without opening a listener.
- `crates/nosblox-social/Cargo.toml`: names the example `dev-relay`, enables its
  unit-test harness. `.gitignore`: narrowly allows that authored example.
- `docs/backlog.md`: JF4 records fixture completion and leaves live JA16 open.
  `MODLOG.md`: this evidence record.

Dependency finding resolved: the standalone `nostr-relay-builder` package is not
in this lockfile. The locked `nostr-sdk` already includes Nostr Relay Builder
as `nostr_sdk::local_relay` (the module's own description), enabled by the existing
dev dependency. The example uses that builder. No dependency or lockfile changed.

Checks (Windows, offline; pass/fail counts refer to Rust tests):

| Command | Result |
|---|---|
| `cargo test --locked --offline -p nosblox-social --test signal_port_lobby` | 8 passed, 0 failed |
| `cargo test --locked --offline -p nosblox-social` | 445 passed, 0 failed, 0 ignored; ran before the example target was added |
| `cargo test --locked --offline -p nosblox-social --example dev-relay` | 4 passed, 0 failed |
| `cargo test --locked --offline` | 766 passed, 0 failed, 8 ignored; includes all 449 social/example tests on the final source |
| `cargo clippy --locked --offline --all-targets -- -D warnings` | First run failed on Transition size; targeted allowance added; rerun passed, 0 warnings |
| `cargo fmt --check` | Passed |
| Tauri: `cargo test --locked --offline` | 99 passed, 0 failed, 1 ignored |
| Tauri: `cargo clippy --locked --offline --all-targets -- -D warnings` | Passed, 0 warnings |
| Tauri: `cargo fmt --check` | Passed |
| `cargo run --locked --offline -p nosblox-social --example dev-relay -- --bind 127.0.0.1:7777` | Expected refusal: exit 1, no READY line |
| `git diff --check`; lockfile diffs | Passed; both Cargo.lock files unchanged |

JA12 negative control actually run:

1. Removed only the `Some("port-lobby")` envelope key-list match arm temporarily.
2. Ran `cargo test --locked --offline -p nosblox-social --test signal_port_lobby port_lobby_unknown_key_is_unknown_field -- --exact`.
3. Expected failure: 0 passed, 1 failed; exit 101. Actual `InvalidMessage` versus
   required `UnknownField` at `signal_port_lobby.rs:227`.
4. Restored the original envelope bytes in `finally`; ran the same command.
   Result: 1 passed, 0 failed; exit 0. The mutation is absent from this commit.

Skipped: live JA16 invite exchange on this PC's RFC1918 address (coordinator),
all real game writes/launches, downloads, installations, system settings, UI
checks and remote/push operations. Tauri's ignored real-file probe requires
`NOSBLOX_DESKTOP_PROBE` with real archives and a disposable game copy. No changes
to core, CLI, desktop, presence or either specification. Desktop IPC handling
remains lane C1. Open questions for lane B: none.

The workspace's eight ignored entries comprise five opt-in real-artifact checks
(requiring a local SKSE/Address Library artifact folder) and three child-harness entrypoints
that their parent fixture tests exercise. No ignored real-artifact probe was run.
The run-owned temporary check-log folder was removed; no new fixture/evidence
leftovers were reported by these checks.

## 2026-10-25 - Slice 2 lane A1: prepared folder (JF1) and manifest 0.2.0 (JF0 part)

Work Mode: standard. Minimum Win: JA1-JA4 and JA6 fixture acceptance with
negative controls, required Cargo and npm checks, local commit on
`slice2/join-a-friend`. Stop After: lane A1. Implemented by a Claude session (no
Codex). Focused self-review only; no independent review claimed. All evidence is
fixture-level (a fake `t6-prepare verify`, synthetic bytes); nothing was checked
against a real BO2Rust build or a real prepared folder.

Changed files:

- `crates/nosblox-core/src/catalog.rs`: closed role ids, `{world}` (server roles),
  `{bind}` (`server-lobby-host`), `{slot}` (client session-file tail), role counts,
  five generated-file schemas with closed field mappings, `prepared-root` inputs.
- `crates/nosblox-core/src/ports/prepared.rs` (new): receipt parsing and bounds,
  digest, world splice, `PORT_CONTRACT_DRIFT` check, verify result mapping, and
  `port-assets` import (checked source, census, copy, verify, crash-safe swap,
  `recover`).
- `crates/nosblox-core/src/ports/runtime.rs`: bounded `run_tool` for verify.
- `crates/nosblox-core/src/ports/session.rs`: Play runs from the prepared folder;
  the host runs verify first, rechecks the receipt hash, writes seat userinfo;
  `port_status` reports `prepared` and session `kind`/`address`/`join`.
- `crates/nosblox-cli`: `port-assets <id> --import <folder>`; status text and JSON.
- `manifests/bo2rust.json` 0.2.0 and `schemas/package.schema.json`.
- Tests: `port_prepared.rs` (new), `port_session.rs`, `port_fixture.rs` (fake
  verify), `port_runtime.rs`, `content_source.rs`, CLI `port_cli.rs`, `prepare.rs`.
- Docs: `ports-m4.md` (two notes below), `backlog.md` JF0/JF1.

Deviations and interpretations:

- `prepared.json` bound is 4 MiB, not 1 MiB (coordinator); spec text updated.
- Import verifies the staged copy before the swap, so a failed verify never
  replaces `assets/`; spec JF1 text updated to this order.
- A running Play session reports `kind: "play"` and its server address (as
  `types.ts` expects); `join` is always null in this lane.
- `runtime.rev`, provenance and `checked_on` still name 26e88487, which has no
  `t6-prepare`: a real `prepare` with this manifest fails until the JF0 repin.
- Desktop Tauri crate needed no change (it reads only `runtime.outputs`).

Checks (Windows, offline):

| Command | Result |
|---|---|
| `cargo test --locked --offline` | 794 passed, 0 failed, 8 ignored (core 274, CLI 53, connect 18, social 449) |
| `cargo clippy --locked --offline --all-targets -- -D warnings` | First run failed (2 test-only `type_complexity`); type aliases added; rerun passed |
| `cargo fmt --check` | Passed |
| Tauri: `cargo test --locked --offline` | 99 passed, 0 failed, 1 ignored |
| Tauri: clippy `-D warnings`; `cargo fmt --check` | Passed; passed |
| `apps/desktop`: `npm test` | 881 passed in 33 files |
| `jsonschema` (local Python) on `manifests/*.json` | bo2rust and skycraft: 0 errors; 5 in-memory mutations each refused |
| `git diff --check`; new files scanned for trailing whitespace/CR | Passed |

Negative controls actually run (script mutates one check, runs the guarding test,
restores the original bytes; SHA-256 of each source rechecked after the run):

| Check broken | Guarding test | Result |
|---|---|---|
| JA1: unknown role id, `{…}` inside an argument, `{world}` off server, `{slot}` outside a session tail, `{bind}` off lobby host (5 controls) | `catalog::tests::world_bind_and_slot_are_refused_outside_their_roles` | Failed each time |
| JA1: unknown generated-file schema | `generated_file_schemas_and_mappings_are_closed` | First run NOT caught (a later contract check refused instead); test now asserts the schema message on two files; rerun failed |
| JA2: import skips verify (flipped byte) | `a_flipped_byte_in_the_copy_fails_verify` | Failed |
| JA2: `recover` drops the rollback | `a_crash_leaves_the_old_folder_or_the_new_one_never_a_mix` | Failed |
| JA2: `.git` ancestor; file-count bound; byte bound; failure-wins mapping | `refused_sources_write_nothing`; `sources_over_the_bounds_are_refused` (2); `verify_exit_codes_map_to_codes_and_failure_wins` | Failed each time |
| JA2: junction above the source | `links_and_junctions_in_or_above_the_source_are_refused` | First run NOT caught (no case had a junction strictly above the source); case added; rerun failed |
| JA3: one differing argument; reserved world flags | `identical_recipes_pass_and_one_differing_argument_is_drift`; `world_reserved_flags_tokens_escapes_and_absolute_literals_are_refused` | Failed each time |
| JA4: digest without product hashes | `the_digest_ignores_location_and_changes_with_any_hash` | Failed |
| JA6: host skips verify; receipt-changed check | `a_changed_product_fails_verify_before_the_server_starts`; `a_receipt_changed_after_planning_is_refused_by_the_host` | Failed each time |

Skipped: JA5 secret files (lane A2), live JA17 (needs the `<PIN>` build, Emma's
approval and her seeded folder), lobby host/joiner, `port-invite`, `--join-stdin`,
social and desktop UI changes; real BO2 access, BO2Rust build, game launch,
downloads and push. `%LOCALAPPDATA%\nosblox` was not written. No new temp
leftovers; 41 older `nosblox-*` temp folders (2026-10-07 to 2026-10-14) predate
this run and were left untouched.
