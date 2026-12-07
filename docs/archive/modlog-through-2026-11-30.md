# MODLOG archive through 2026-11-30

Entries before the session lifecycle review. See the [current MODLOG](../../MODLOG.md).
Public relay addresses are redacted in these moved entries.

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

## 2026-10-25 - Slice 2 lane A2: lobby host (JF2) and joiner (JF3)

Work Mode: standard. Minimum Win: JA5 and JA7-JA11 fixture acceptance with the
negative controls those rows name, a control for every other new check, required
Cargo checks, local commit on `slice2/join-a-friend`. Stop After: lane A2.
Implemented by a Claude session (no Codex). Focused self-review only; no
independent review claimed. All evidence is fixture-level (a fake BO2Rust program
compiled at test time, loopback TCP, synthetic bytes); nothing was checked against
a real BO2Rust build, a real LAN address or a firewall.

Changed files:

- `crates/nosblox-core/src/ports/secret.rs` (new): `new_join_code` (100 bits of OS
  randomness, Crockford base32), `create_user_only` / `check_user_only` (create-new,
  protected DACL, one full-access entry for the token user), `scan_for_code`
  (canonical, grouped and lower-case forms; bounded; no links), `remove_secrets`.
- `crates/nosblox-core/src/ports/join.rs` (new): `JoinInvite` and `JoinRequest`
  (strict, bounded, redacting `Debug`), LAN address rule, protocol probe parsing,
  `parse_client_line` / `FailureId`, `JoinTracker` / `JoinOutcome`, connected marker.
- `crates/nosblox-core/src/ports/session.rs`: `SessionKind {Play, LobbyHost,
  Joiner}`, `plan_session` (replaces `plan_launch`), `AddressRule` readiness,
  `read_identity`, `Host::run` per kind, `start_joiner`, `port_invite`,
  `remove_ended_secrets`, end-of-session code scan and secret removal, `port_status`
  `host` and `codeScan`.
- `crates/nosblox-core/src/ports/{mod.rs,prepared.rs}`: new modules; the invite file
  is a nosblox session name.
- `crates/nosblox-cli`: `launch --host --lan-address`, `launch --join-stdin` (stdin
  read capped at 4 KiB + 1), `port-invite --json`, status text.
- Tests: `port_join.rs` (new), `port_session.rs`, `port_fixture.rs` (fake probe,
  identity, lobby server, host window, joiner), `port_prepared.rs`, CLI `port_cli.rs`.
- Docs: `ports-m4.md` (four implementation notes), `backlog.md` JF2/JF3.

Deviations and interpretations (each marked "Implementation note (A2,
unreviewed)" in `ports-m4.md`):

- `SessionKind` serializes as `play`, `host`, `join` (the desktop's
  `PortSession.kind`). `port-status` keeps showing the latest session after it ends
  (`running: false`), so a joiner's outcome stays readable.
- `launch --host/--join-stdin --json` print `{package, sessionId, address}`; the
  desktop's `inviteId` is not known to the CLI (lane C1). `--join-stdin` never
  prompts: without `--yes` it is `CONFIRMATION_REQUIRED`.
- The protocol refusal reads `DIFFERENT_BUILD: protocol host=<n> local=<m>` on
  stderr (the CLI's `CODE: message` form), not `DIFFERENT_BUILD:protocol`.
- The joiner's `stop` writes nosblox's own `shutdown.json` flag (no port reads it)
  and ends the Job without a grace period.
- Crash cleanup treats a session as ended when its state is terminal or its Job is
  empty; a folder without `state.json` may be starting and is skipped.
- A failure `arg` that holds the join code is dropped with a note.
- BO2Rust's `join_error.rs` also emits `ADDR_FORMAT`, `GAME_ENDED` and
  `RULES_REJECTED`; per the spec's closed set they read as `OTHER`. BO2Rust accepts
  Tailscale 100.64/10 invite addresses; nosblox narrows to RFC 1918 and loopback as
  the spec says. Both reported as open questions, not decided here.
- No `windows` feature was added; two winnt.h constants are local.

Checks (Windows, offline, `CARGO_BUILD_JOBS=3`, below-normal priority):

| Command | Result |
|---|---|
| `cargo test --workspace --locked --offline` | Exit 0: 838 passed, 0 failed, 8 ignored (core 315, CLI 56, connect 18, social 449); `port_join` 28, `port_session` 41, `port_prepared` 18, `port_cli` 9 |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | Exit 0 |
| `cargo fmt --all -- --check` | Exit 0 |
| Tauri: `cargo test --locked --offline` | Exit 0: 99 passed, 0 failed, 1 ignored (crate not edited) |
| Tauri: `cargo clippy --all-targets --locked --offline -- -D warnings` | Exit 0 |
| `git diff --check`; new files scanned for trailing whitespace/CR | Passed |

Negative controls actually run (script mutates one check, runs the guarding test
with `--exact`, requires a test failure rather than a build error, restores the
original bytes; SHA-256 of every source rechecked after each control and after the
run). 43 controls, all restored byte-for-byte; 41 failed their test on the first
run and two needed a new test:

| Check broken | Guarding test | Result |
|---|---|---|
| JA5: DACL not protected on create; 4 bits per code symbol | `user_only_files_are_created_new_with_one_protected_entry_for_this_user`; `codes_are_twenty_canonical_crockford_characters_and_distinct` | Failed each time |
| JA5: `check_user_only` ignores the protected flag; ignores the entry count | first `user_only_files_are_created_new_…` | First run NOT caught (the `fs::write` control fails other rules too); `user_only_check_refuses_an_unprotected_or_shared_dacl` added (one-entry unprotected DACL; protected DACL with an Everyone entry); rerun failed each time |
| JA5: scan without read overlap, without the grouped form, skipping secret names at any depth; `remove_secrets` keeps the invite; secret names not fixed | `the_code_scan_finds_every_form_and_skips_only_the_secret_files` (3); `remove_secrets_deletes_exactly_the_three_secret_files`; `secret_files_have_fixed_names_in_the_session_folder` | Failed each time |
| JA7: LAN address not checked; readiness IP not compared; port 0 accepted; lobby never opens; secrets kept at end; no code scan; window close ignored | `the_lobby_host_plan_binds_…`; `lobby_readiness_on_another_ip_or_port_0_is_refused` (2); `the_lobby_host_runs_verify_tokens_probe_server_window_then_invite` (2); `a_host_window_that_prints_the_code_is_found_by_the_scan`; `closing_the_host_window_ends_the_session` | Failed each time |
| JA7: `port-invite` after the server exited; invite naming another server; any host-window marker opens the lobby | `port_invite_refuses_once_the_lobby_server_exited`; `port_invite_refuses_an_invite_file_that_names_another_server`; `a_host_window_marker_for_another_server_does_not_open_the_lobby` | Failed each time |
| Crash cleanup: `stop` leaves ended secrets; a starting folder counts as ended | `the_next_launch_or_stop_deletes_secrets_a_crash_left_behind` (2) | Failed each time |
| JA8: invite address not narrowed, protocol 0, code unchecked, `Debug` shows the code; request unknown keys, bound doubled; no `REV_MISMATCH`, no `PREPARED_MISMATCH`; `start_joiner` accepts another invite | `invites_follow_launcher_join_and_nosblox_narrows_the_address` (4); `join_requests_are_strict_bounded_and_redacted` (2); `joiner_rev_and_digest_must_match_before_anything_starts` (3) | Failed each time |
| JA8: probe output not canonical; probe exit ignored; protocol not compared; identity exit ignored | `protocol_probe_output_is_exactly_one_line`; `a_probe_that_hangs_or_prints_anything_else_fails_the_joiner`; `a_protocol_mismatch_stops_the_joiner_before_the_identity_build`; `an_identity_timeout_failure_or_malformed_file_fails_the_joiner` | Failed each time |
| JA9: arg bound x100; unknown ID keeps its arg; a later failure undoes admission; any marker admits; marker schema unchecked; arg holding the code kept; joiner stop waits the grace; code file kept when the host cannot start | `client_lines_map_to_the_closed_set_…` (2); `the_tracker_keeps_admission_and_the_latest_failure`; `an_exit_with_nothing_is_cancelled`; `connected_markers_read_player_and_server_only`; `a_window_that_prints_the_code_is_found_by_the_scan_and_kept_out_of_state`; `a_marker_admits_and_stop_ends_the_joiner_at_once`; `a_joiner_whose_host_cannot_start_leaves_no_code_file` | Failed each time |
| JA11: CLI stdin read without the +1 byte | `join_stdin_refuses_over_4_kib_non_json_and_bad_invites_before_anything` | Failed |

The negative cases the spec rows name are themselves tests: `fs::write` file
refused (JA5), code-printing client → `codeScan: found` (JA7), wrong code →
`BAD_CODE:19` and host stopped → `HOST_NOT_RUNNING` over loopback (JA10).

Skipped: real BO2Rust contract at `<PIN>` (JF0 repin is the coordinator's), real
LAN bind and firewall, desktop wiring (lane C1), live JA18/JA19, `npm test` (no
`apps/desktop` change); real BO2 access, BO2Rust build, game launch, downloads and
push. `%LOCALAPPDATA%\nosblox` was not written. Seven temp folders left by
deliberately failing negative-control runs were removed; the older `nosblox-*`
temp folders (2026-10-07 to 2026-10-14) predate this run and were left untouched.

## 2026-10-25 - Slice 2 lane C1: desktop backend for join a friend (JF5)

Work Mode: standard. Minimum Win: JA13 and JA15 fixture acceptance with a negative
control for every JA13 check, required Cargo and npm checks, local commit on
`slice2/join-a-friend`. Stop After: lane C1. Implemented by a Claude session (no
Codex). Focused self-review only; no independent review claimed. All evidence is
fixture-level (a stand-in `nosblox` compiled at test time, an in-process loopback
relay, two hubs, a synthetic code); nothing ran against the real CLI, a real BO2Rust
build, a real LAN address, a real relay or the native window.

Changed files (all in `apps/desktop/src-tauri/src`):

- `ports.rs`: commands `port_assets_import`, `port_host`, `port_join`; `port_status`,
  `port_stop` and `port_launch` take the hub and the new `PortRuntime` (tracked
  `inviteId`, last `session.running`). `lan_address` (routed RFC1918 IPv4 only);
  `import_args`, `host_args`, `join_args`, `invite_args`, `catalog_args`;
  `JoinRequest`/`join_request` (stdin payload, redacting `Debug`); `lobby_join`
  (`port-invite` output to `Join::PortLobby`, one fixed refusal); `scrub`/`holds_code`;
  `PortInstall`/`port_install`; projections `status_view`, `host_view`, `join_view`,
  `stop_view`, `import_view`; `Bounds.import` 30 min, `Bounds.launch` 10 min.
- `signal.rs`: `PackageLookup::{port_install, port_lobby}`; `CliPackages` `installed`,
  `package` and `playing` for `bo2rust`, `active_port`; `catalog_package`,
  `repo_title` (no `.git`); `PortCheck`/`port_check`; view redaction `lobby_view`;
  `hosted_descriptor` refuses `port-lobby` and BO2Rust invites; `port_descriptor`;
  `send_port_sessions(_with)` (after hosting and after each `invites_sync`),
  `revoke_port_sessions`, `port_join_request`, `port_join_target`.
- `presence.rs`: `refresh_presence_now` (starts nothing).
- `spawn.rs`, `bridge.rs`: `run_with_input`, `admit_input`, `MAX_STDIN_BYTES` (4 KiB):
  the payload goes through a pipe only the child inherits, written, then closed.
- `main.rs`: three commands and the `PortRuntime` state.
- Tests: `ports_tests.rs` (slice 2 stand-in CLI, 12 tests), `signal_tests.rs` (5),
  `bridge_tests.rs` (1, Windows).
- Docs: `ports-m4.md` (implementation note C1 under P4.6), `backlog.md` JF5.

Deviations and interpretations (each in "Implementation note (C1, unreviewed)" in
`ports-m4.md`):

- One `Bounds.launch` (10 min) serves Play too; import has its own 30-min bound.
- `invite_send_session` refuses every join for a BO2Rust invite.
- The automatic send runs after `port_host` and after each `invites_sync`; it skips an
  invite whose version is not the current manifest version.
- Stop revokes every session-sent BO2Rust invite, also on `SESSION_NOT_RUNNING`.
- Port IPC results keep only the members `types.ts` names; `types.ts` is unchanged.
- `inviteId` tracking is memory-only; `port_join` refuses watch-only identities.
- `CliPackages::package("bo2rust")` reads `catalog bo2rust` through the port bridge.

Checks (Windows, offline, `CARGO_BUILD_JOBS=3`, below-normal priority, run serially):

| Command | Result |
|---|---|
| Tauri: `cargo test --locked` | Exit 0: 117 passed, 0 failed, 1 ignored (99 before; 18 new) |
| Tauri: `cargo clippy --all-targets --locked -- -D warnings` | Exit 0 |
| Tauri: `cargo fmt -- --check` | Exit 0 |
| `cargo test --workspace --locked` | First run exit 101: `nosblox-social` `default_relay_cap_stops_at_2000_deliveries_and_rescans_new_arrivals` saw 1334 of 1996 deliveries (a throughput-bound relay test; no crate changed). Alone: exit 0. Full rerun with `--no-fail-fast`: exit 0, 838 passed, 0 failed, 8 ignored |
| `apps/desktop`: `npm test` | Exit 0: 881 passed in 33 files |
| `npm run typecheck`; `npm run lint`; `npm run build` | Exit 0 each |
| `git diff --check` | Exit 0 |

Negative controls actually run (script mutates one check, runs each guarding test
with `--exact`, requires a test failure rather than a build error, restores the
original bytes; SHA-256 of every source rechecked; every guarding test passed again
afterwards). 14 controls, 23 guarded runs, all failed:

| Check broken | Guarding test | Result |
|---|---|---|
| JA13 scan: `port-lobby` view redaction off | `port_lobby_views_show_only_where_to_join`; `ja13_host_invite_join_admit_and_stop_through_the_backend` | Failed (scan found the code) |
| JA13 scan: `port_host` result, `port_status` result not projected | e2e (2); `port_status_maps_into_the_desktop_types_only` | Failed (scan found the code) |
| `invite_send_session` accepts `port-lobby` | `port_lobby_details_come_only_from_the_backend`; e2e | Failed each time |
| No automatic send after hosting; none after an invite sync | e2e; `ja13_port_join_refuses_a_revoked_invite_before_the_cli` | Failed each time |
| Stand-in CLI hands out an invite while not hosting (shows "none when not hosting" is observed) | e2e | Failed |
| No revoke on Stop | e2e; revoke e2e | Failed each time |
| `port_join` target ignores expiry | `port_join_takes_only_a_current_joinable_bo2rust_lobby` | Failed |
| Port check ignores the prepared digest | `port_compatibility_locks_package_version_rev_and_digest`; revoke e2e | Failed each time |
| Presence title keeps `.git` | `presence_titles_and_port_sessions_come_from_the_cli`; `fixture_import_install_lobby_and_title_through_the_cli`; `ja13_presence_reads_playing_bo2rust_while_a_session_runs` | Failed each time |
| Join errors not scrubbed of the code | `errors_of_the_join_run_never_hold_the_code`; revoke e2e | Failed each time |
| stdin bound doubled | `windows_spawn_writes_a_bounded_stdin_payload_then_closes_it` | Failed |
| LAN pick takes any non-loopback IPv4 | `hosting_binds_only_the_routed_rfc1918_ipv4_candidate`; e2e | Failed each time |

The spec's own negative control is a test step: before the revoke, the same invite
reaches the CLI (`ja13_port_join_refuses_a_revoked_invite_before_the_cli`). A revoked
state holds no descriptor, so no code change can send it to the CLI; expiry has its
own control above.

Skipped: ADR 0008 stdin paragraph (coordinator, Docs lane); real CLI and BO2Rust at
`<PIN>`, real LAN bind, firewall, relay, native window and live JA18/JA19; downloads,
installs and push. `%LOCALAPPDATA%\nosblox` was not written; the tests' temp folders
were removed by their own guards.

## 2026-10-25 - JF0 repin to BO2Rust d60deaa7, live import (JA17) and Play checkpoint (JF1P)

Coordinator (Claude), on `slice2/join-a-friend`, under Emma's 2026-10-25 approval to run
slice 2 testing on her PC (AGENTS.md "Approved so far"). Work Mode: standard.

JF0 repin. `<PIN>` = BO2Rust `d60deaa72f726455a36a8a252240f328b820aef7` (local `main`
merge of launcher-prepare P2 after its gate; not on BO2Rust `origin`). Changed:
`manifests/bo2rust.json` `runtime.rev` and a provenance row (`checked_on` 2026-10-25);
the catalog test; AGENTS.md pin line; the desktop mock rev and its test; ADR 0008
gains the bounded stdin paragraph (SD9). JA1 recheck with `git show` only: a script
compared all seven non-verify roles with `launch_with` in
`crates/t6-prepare/src/recipe.rs` (`{session_dir}` = `{session}`): all equal; the
`verify --out --bo2-root` subcommand exists; client-launch members match `LaunchManifest`
(`deny_unknown_fields`) and the receipt template; schema names found at the pin.
Negative controls: one changed joiner argument → DIFF, exit 1; the old rev 26e88487
(no `t6-prepare`) → exit 1.

C1 acceptance rerun (coordinator, on 6e18c1a before the repin edits): workspace 838
passed, 0 failed, 8 ignored; clippy and fmt clean; npm 881 passed. Tauri: 116 passed,
1 failed: `fixture_scan_and_import_any_explain_wrong_files_through_real_cli` hit
`AlreadyExists` because two parallel fixtures got the same clock value (fixture name
from pid + nanos since 2026-10-06). Fixed with a per-process counter in
`bridge_tests.rs`; rerun 117 passed, 1 ignored; clippy and fmt clean. C1 accepted.

JA17 (live, this PC):
- Build: `nosblox prepare bo2rust --source <BO2Rust checkout> --yes --approve-native`.
  First try refused with `LIBCLANG_MISSING` (no LLVM in Visual Studio Build Tools; the
  only libclang on this PC is in the BO2Rust checkout's ignored `tools/llvm`). With
  `LIBCLANG_PATH` set for that one process to that folder: exit 0 in 92 s. Approved
  outputs: t6-session.exe 11,578,368 bytes `28b807f8…`, t6-client.exe 19,292,160
  `00ac529c…`, t6-prepare.exe 2,677,248 `4d65b9f5…` (full hashes in `runtime.json`).
- `t6-client --protocol-version` prints `T6_PROTOCOL 43`, the launcher-join value.
- `port-assets bo2rust --import %LOCALAPPDATA%\BO2Rust-prepared\p2-seeded --yes`:
  exit 0 in 64.5 s, again in 67.6 s (copy, verify on the copy, swap); digest
  `1167dc4b…`, seeded, dropped `client.skate_board`. The slice 1 `assets/profile.json`
  and `transform.json` it replaced were backed up outside the repository first.

JF1P (live, the real debug desktop window, driven over the WebView2 DevTools port):
BO2Rust page shows all four checks done; Play → confirm → "Running: 1 server and 2
game windows" about 51 s after the click. Session log: `t6-prepare verify` exit 0
(`status complete`, no mismatches); server READY on loopback; both clients
`CLIENT_WEAPON_SOURCE kind=zone_install`, `CLIENT_SOURCE_ADS_ADMITTED`,
`CLIENT_WINDOW_READY`, names Host and Guest, both connected; window titles showed
players 1 and 2 in one match with advancing ticks. Drift check (SD2) runs for every
role on launch and did not refuse. Stop → all four processes exit 0 within 5 s,
"Stopped.", phase finished.
Screenshots: player 1's window shows textured mp_raid with HUD, gun and minimap. Player
2's window captured black every time (PrintWindow; the PC was locked, so screen
capture failed); both processes were responsive with equal CPU, so this is unproven,
not a confirmed render failure.

Checks after the repin edits: workspace `cargo test --workspace --locked --no-fail-fast` 838
passed, 0 failed, 8 ignored; workspace clippy `-D warnings` and fmt clean; Tauri 117 passed,
1 ignored, clippy and fmt clean; npm 881 passed, typecheck and lint clean. The two npm
tests that pin the shown rev failed before their update (they show the pin).

Findings: the BO2 path shows with its `\\?\` prefix on the setup page; "Not yet:
Playing with friends on other PCs comes later" is stale next to Host for friends; the
build needs a libclang that Emma's second PC must also have (JF8).

## 2026-10-25 - JF7 one-PC join, live: the friend joins the host's lobby with no typing

Coordinator (Claude), Emma's 2026-10-25 approval (AGENTS.md "Approved so far"); Emma
away, PC locked. nosblox `slice2/join-a-friend` at 9af8bd3 plus the two fixes below;
BO2Rust `d60deaa7`. Real debug desktops driven over the WebView2 DevTools port; the
game windows driven with posted window messages (the locked screen blocks real input)
and captured with `PrintWindow`.

Setup (ports-m4.md one-PC journey): `dev-relay --bind 10.0.0.197:7777` (READY); two
`nosblox-desktop.exe` with their own `NOSBLOX_DATA_DIR` and WebView2 folders under
`%LOCALAPPDATA%\nosblox-dev`. Each: Create new identity (backup skipped); the three
default public relays removed and `ws://10.0.0.197:7777` added as private with the
plaintext confirmation before anything else, so nothing went to public relays; follow
the other; presence on, shared with the other. BO2Rust page in each: BO2Rust folder,
Build (2 and 2.5 min, concurrent), Approve, Import (same digest `1167dc4b…` in both).
Q2 evidence: three builds of `d60deaa7` on this PC (CLI, host, friend) gave three
different hash sets with identical sizes, so output hashes cannot be a lock (SD7 holds).

Results:
- Step 7 first run FAILED: Host for friends refused with `READINESS_UNSUPPORTED`. The
  real lobby server reports `held: [death_machine, war_machine]` in its ready baseline
  (t6-session main.rs:1093-1101 at d60deaa7), and nosblox refused any `held`. BO2Rust's
  frontend clients set the same kinds themselves (t6-client launch.rs:169-172), and its
  own recipe passes only the five baseline members. Fix: `session::LOBBY_HELD` is
  accepted for a lobby plan only; everything else still refuses. The fixture lobby
  server now reports `held` like the real one; without the fix 7 lobby tests fail
  (negative control); with it `port_session` 42 passed (twice), plus a unit test for
  the rule (lobby only, exact order, no other kinds, game mode still refused).
- Step 7 after the fix: lobby on 10.0.0.197:49152, one host window; B sees A "Playing
  BO2Rust".
- Step 8: A invites, B accepts; A's desktop sent the join details by itself about 85 s
  later (its invite sync cadence); B reads "Ready to join 10.0.0.197:49152". A typed
  nothing.
- Step 9: B Join → window 69 s, connected 87 s; B in CUSTOM GAMES, "1 Player (2 Max)",
  Guest, "Waiting for host". A: ONLINE → CUSTOM GAMES → roster 2 (Guest, Host; B
  non-host). A: START MATCH → both CHOOSE CLASS → both in one TDM match on Raid (same
  tick, HUD, screenshots). One kill each: not tested (needs a player).
- Step 10: B Stop (1 s); A keeps playing; A invites again; B accepts; ready about 90 s
  later; Join → window 63 s → CHOOSE CLASS directly.
- Step 11: A Stop → every process exits 0; A's invites read Revoked; B's open invite
  reads Revoked and its Join button is gone. The `HOST_NOT_RUNNING` path: not tested.
- Step 12: no `*.token` or `join-invite.json` under `nosblox-dev`; both session logs
  `codeScan: clean`; while hosting, the three secret files had one ACE (the user, full
  control). Presence FAILED: A still showed B "Playing BO2Rust" over 2 min after B's game
  ended by itself (the host stopped), until B's desktop next asked for port status (page
  open). Presence refreshes only every 4 min, and a session that ends by itself also
  revoked nothing until the next Stop (C1's open note).
  Fix: the desktop backend now watches a session it started (`ports::watch`, every 5 s,
  gives up after 12 failed looks); `port_status` revokes the sent invites and refreshes
  presence when a session ends. New test `watch_follows_a_session_that_ends_by_itself`
  (two hubs, local relay, stand-in CLI): the invite is revoked and presence returns to
  Online; negative controls (no revoke on end; watcher that never looks) fail. Tauri
  118 passed, 1 ignored; clippy and fmt clean. Live recheck (40ddfa9, two fresh test
  identities, same setup): A hosts and invites, B accepts and holds join details; with no
  BO2Rust page open on either side, A's game window gets WM_CLOSE at 14:24:48. A's session
  log: "The host window closed; nosblox ended the session", `codeScan: clean`. B sees A
  Online by 14:24:58 and B's invite reads Revoked by 14:25:01 (before: over 2 min and
  never). The joiner side uses the same watcher; it was not rechecked live. A's own sent
  list still read "Join details sent" until its next sync.

Other findings (not fixed): the BO2Rust page did not refresh after Join from the Invites
panel (stale "Play / Host for friends" until reopened); saving all-private relays says
"Not saved: no relay accepted it" although the list was saved; accept → join details
takes about 90 s; one `port_session` run failed
`session_verifies_then_starts_server_then_clients_and_stops_in_order` (reads
`.userinfo.txt` after waiting only for `.seen.json`; passed alone and in two full reruns);
no firewall prompt was answered (same-PC traffic needed none; whether a prompt is waiting
on the locked screen is unknown).

Cleanup: relay, UI server and both desktops stopped; `%LOCALAPPDATA%\nosblox-dev` (5.8 GB,
test identities, runtimes, copies) removed after copying the session logs (236 KB) to
the coordinator's scratch folder. Emma's own data folder keeps the approved `d60deaa7`
runtime and the imported seeded folder from JF1P.

## 2026-10-25 - Desktop page fixes from JF7 (JF6)

Coordinator (Claude), at Emma's request ("fix the three desktop page issues here").
Work Mode: standard; desktop UI only (`apps/desktop/src`).

- The BO2Rust page stayed on Play after Join from the Invites panel. Cause: the page
  adopted a running action only when it opened, and Invites only reopens the page.
  Fix: `PortTasks.onStart` and `LauncherApi.onPortTask`; the open page adopts an action
  it did not start. Test (DOM-free hook harness): an open page shows `joining`, then
  the join session.
- Saving only private relays said "Not saved: no relay accepted it". Cause: zero relays
  asked was read as all relays refusing; nosblox-social `set_relays` saves locally and
  publishes nothing in that case. Fix: `PublishResults` takes an `unsent` text, and the
  relays panel passes `privateRelaysSaved` when the saved list is private-only; a
  relay that refused is still an error. Tests for both cases and for the panel wiring.
- The detected BO2 folder showed as `\\?\C:\…`. Fix: `plainPath` for display only
  (drive and UNC verbatim forms; other forms unchanged); the value is not changed.

Negative controls: without the subscription, without `unsent` and without `plainPath`,
each new test fails. npm 886 passed; typecheck, lint and build clean.

Live (real debug desktops, two fresh test identities, relay on 10.0.0.197:7777):
private-only save reads "Saved on this PC. Private relays are never published, so no
relay was asked."; the page reads "Found in C:\Program Files (x86)\Steam\…"; with the
friend's BO2Rust page open, Join from Invites showed "Joining your friend…" after 1.5 s,
then "Joined: … 10.0.0.197:57155" and Stop, then "Joined your friend's lobby", without
reopening the page.

Seen, not fixed: while joining, the page labels the line "Joined:" before admission
("Joined: Joining your friend at …"); a host window still at the main menu ignores the
orderly stop, so nosblox ends its Job after the grace period (exit 1, ended by
nosblox; session `codeScan: clean`); "Not yet: Playing with friends on other PCs comes
later" is still on the page. Cleanup: test desktops, relay and UI server stopped;
`%LOCALAPPDATA%\nosblox-dev` (5.8 GB) removed after copying session logs.

## 2026-10-25 - JF7 follow-ups: Stop closes a main-menu host window; join labels

- A host window left on its main menu ignored Stop. Cause: Stop only writes the server's
  shutdown file; the frontend window on its menu never connected, so it never sees the
  server go, and nosblox ended the Job after the 15 s grace period (exit 1). Fix: `stop`
  and the session host's own end also post `WM_CLOSE` (what the close button sends) to
  every visible top-level window of the session's live processes, after checking each
  PID is still in the session's Job (`IsProcessInJob`; a recorded PID may be reused). A
  joiner whose window was asked to close now gets the grace period too; with no window
  its Job still ends at once.
- Test: the fixture host window gets a `menu-window` mode (a real user32 window with a
  message loop that ignores the server). `stop` ends it with code 0 in under half the
  grace period and no "grace period" note. Negative control: with `close_windows`
  disabled the test fails (exit 1, "grace period expired").
- The BO2Rust page labelled a join "Joined:" before admission. Now "Joining:
  Connecting to your friend at ..." until the host admits it, then "Joined: Joined your
  friend's lobby at ...". The test that asserted the old label now asserts both.
- The page's "Not yet: Playing with friends on other PCs comes later" was stale. It now
  describes Host for friends (invite, Ready to join, Join; no typing; same build and own
  prepared folder) and says what is not yet supported: playing over the internet.

Checks: cargo fmt, clippy `-D warnings`, `cargo test --workspace` 840 passed (8
ignored); Tauri crate fmt, clippy, 118 passed (1 ignored); npm 886 passed (corrected in the
next entry; this line first said 887), typecheck, lint and build clean.

Live (real BO2Rust, CLI, loopback): `launch bo2rust --host` left the real host window on
its main menu (lobby not open after 3 min; screenshot). `nosblox stop bo2rust` returned
in 0.8 s: every exit 0, none ended by nosblox, no notes, `codeScan: clean`, no t6
process left. Not live-tested: a joiner window's close request (the host window shows
the real `t6-client` closes on `WM_CLOSE`).

## 2026-10-25 - JF7 follow-up: join details within seconds of an accept

JF7 measured about 90 s from a friend's Accept to Ready to join. Cause: both sides learn
of the other's message only at the Invites panel's 90 s relay check (the host also only
while that panel is open).

- Host: while a lobby runs, the session watcher (every 5 s) asks the relays for answers
  to the BO2Rust invites still waiting for one and sends join details at once
  (`SocialHub::sync_port_invites`, `SessionFacts.hosting`). Nothing is fetched while no
  BO2Rust invite waits; the watcher ends with the session.
- Friend: the Invites panel checks every 5 s while an accepted, unexpired invite waits
  for join details (`DETAILS_POLL_MS`), else every 90 s (`INVITE_POLL_MS`).
- Tests: `watch_sends_join_details_soon_after_a_friend_accepts` (real local relay, two
  hubs, stand-in CLI: the host's watcher alone sends the details and the friend reads
  Ready to join while the lobby runs); `status_view` reports `hosting` only for a running
  host; the panel test counts checks at 5 s with an accepted invite and 90 s otherwise.
  Two older timer tests now use a pending invite or the 5 s check. Negative controls:
  without the watcher's sync the Rust test times out; without the panel effect the
  panel test sees 1 check instead of 4.

Correction: the entry above recorded npm 887; the run at that commit was 886. With this
change: npm 887 passed, typecheck and lint clean; Tauri crate fmt, clippy `-D warnings`,
119 passed (1 ignored). Not live-tested yet: the time from Accept to Ready to join in
the real desktops.

## 2026-10-25 - Second-PC readiness: libclang

A second PC builds BO2Rust from its own checkout and needs libclang. nosblox found it
only through `LIBCLANG_PATH` or Visual Studio's bundled LLVM, and the error did not say
where to get it.

- `resolve_libclang` now also finds the official LLVM installer's folder
  (`%ProgramFiles%\LLVM\bin`), after the environment value and Visual Studio's copy.
- `LIBCLANG_MISSING` says where to get it: the LLVM for Windows installer from
  https://github.com/llvm/llvm-project/releases, the Visual Studio Installer's "C++ Clang
  Compiler for Windows", or `LIBCLANG_PATH`. nosblox still installs nothing; tool
  discovery runs before the build confirmation, so the message comes at once.
- The Build dialog lists the tools the build needs (Git, Rust, Visual Studio C++ build
  tools, libclang) and says nosblox names a missing one.

Tests: the libclang test covers the standalone folder, its order after Visual Studio's
copy and the remedy text (negative control: without the new branch it fails); npm 887
passed. Checks: fmt, clippy `-D warnings`, port_runtime 6 passed, nosblox-cli 56 passed.
Live: on this PC (no Visual Studio LLVM, no `C:\Program Files\LLVM`), `nosblox prepare
bo2rust` with a fresh data folder and no `LIBCLANG_PATH` printed the new remedy.

## 2026-10-25 - S8.1 wave 2: S7.2 review and wave 1 re-check

Three fresh Claude reviewers (Claude-only instruction; no Codex) reviewed S7.2 and
re-checked the wave 1 fixes at 049bb68. Verdicts: PASS WITH FIXES, all three; no path
sent the player's key to a relay the player did not add.

Fixed:
- A refused sign-in now has its own code, `RELAY_AUTH_REFUSED`, and desktop text that
  says nosblox signed in and the relay refused. A sign-in that was never sent stays
  `RELAY_AUTH_REQUIRED`.
- A public relay added in a save is signed in to during that save.
- When every relay failed on sign-in, social sync, social publish, signal send and
  inbox sync report `RELAY_AUTH_REQUIRED` instead of "no relay answered".
- Presence: the 1 s settle starts only when one of the recipient's relays accepts (a
  fast private relay no longer cuts off the friend's inbox relay, N1), and the lookup
  waits up to half the timeout after relays answer with no list (N2).
- The desktop sends the player's own presence even when friends' presence cannot be
  received, and still reports that failure (P2 desktop half).

Tests: new `a_relay_added_in_a_save_is_signed_in_during_that_save`,
`a_fast_private_relay_does_not_cut_off_the_friends_inbox_relay`,
`an_empty_fast_answer_does_not_cut_off_a_slower_list`,
`presence_status_is_sent_when_no_relay_takes_the_subscription`, and sign-in code
assertions in the auth tests. Negative controls: undoing each of the five fixes fails
its test. Runs: nosblox-social all suites passed (auth 7, presence delivery 5), Tauri
crate 120 passed (1 ignored), npm 887 passed, typecheck; fmt and clippy `-D warnings`
for the workspace and the Tauri crate. Open findings: backlog "S8.1 open findings".

## 2026-10-25 - P4.4 and P4.6: remove and plan for bo2rust

The backlog rows P4.4 and P4.6 were open because `plan bo2rust` and removal did not
exist (both printed `UNSUPPORTED_PACKAGE`).

- `nosblox remove bo2rust [--remove-saves] --yes [--json]` lists each folder it deletes
  with file and byte counts and what it keeps, then asks for confirmation. It deletes
  `runtime/` and `assets/`; saves stay unless `--remove-saves`; session logs and native
  approvals always stay. It is refused while a session runs and when a declared folder
  is a link. It moves each folder aside first, so a file in use stops it before anything
  is deleted, and it puts back what it already moved. A folder it moved but could not
  delete is reported (`CLEANUP_FAILED`) and retried by the next removal, as are import
  leftovers.
- `nosblox plan bo2rust [--json]` is read-only: each step's command and the folders it
  writes, which steps are done, the next step, and what `remove` would delete.
- `uninstall bo2rust` now says to use `remove`.

Tests: `crates/nosblox-core/tests/port_remove.rs` (7) and two port_cli tests. Negative
controls: always deleting saves, skipping the running-session check, skipping the
put-back and skipping the link check each fail a named test. Runs: nosblox-core and
nosblox-cli 382 passed, 0 failed, 8 ignored; fmt and clippy `-D warnings`; Tauri crate
check. The old cli test that expected `plan bo2rust` to fail now expects a read-only
success. Live: `plan bo2rust` on this PC's real data folder (next "launch"; removal would
delete 3,073 runtime and 10,370 asset files). `remove` was not run on real data.

## 2026-10-25 - Live: join details 6 s after an accept (was about 90 s)

Coordinator, live on this PC at 710337c, with Emma's slice 2 testing approval. Setup as
JF7, smaller: `dev-relay --bind 10.0.0.197:7777`, two debug desktops with their own data
and WebView2 folders, two new test identities on the private LAN relay only (the three
default public relays removed first), following each other, presence shared. A's data
folder got a copy of the approved d60deaa7 runtime, its three approval records and the
prepared folder (no rebuild); B had no runtime (B's invite therefore reads "Install
required" with the address instead of "Ready to join"; JF7 already covered Join).

- A: Host for friends, lobby open in 63 s (10.0.0.197:49626); Invite; B saw it within 3 s.
- Cycle 1: B Accept at 19:04:07.35; the next look at B's Invites panel, 12 s later,
  already showed "Ace is hosting a lobby, 10.0.0.197:49626". So under 12 s.
- A Stop: all processes ended; B's invite read Revoked. A hosted again (58 s, port 56099).
- Cycle 2, B's Invites panel watched every 250 ms: Accept at 23:08:53.6 UTC, "Waiting for
  Ace to send join details" at 53.9, B's 5 s check at 58.9, details shown at 59.7. So
  6.1 s from Accept to join details (JF7: about 90 s).
- After Stop: no `*.token` or `join-invite.json` in the test folders; both session logs
  `codeScan: clean`.

Not tested here: Join (JF7 covered it). Cleanup: desktops, relay and UI server stopped;
`%LOCALAPPDATA%\nosblox-dev` (3.1 GB) removed after the session logs (300 KB) were copied
to the coordinator's scratch folder; an empty `nosblox-dev$n` folder from the JF7 recheck
was removed too.


## 2026-10-26 - MP1 and MP2: nosblox core and session host on macOS

Coordinator (Claude), docs/design/macos.md MP1 and MP2. Mac: Emma's MacBook (Apple M5,
macOS 26.6, Rust 1.95) over SSH; the PC tree mirrored to `~/dev/nosblox` for each run.

- Core: user-only secret files (mode 0600, `O_NOFOLLOW`, owner and mode checked), the
  installation lock (`flock` on a per-installation temp file), child paths, the game
  environment allowlist, root refusal, the runtime build with `git` and `cargo` (no MSVC
  or libclang) and executable names without `.exe` (mapped once at manifest load).
- Session host: the Windows host logic shared; a Unix part with one process group per
  role, `SIGTERM` as the close request and `SIGKILL` at the end, output stamps checked
  before every start, and cross-process stop and status from the recorded PIDs, used
  only while each still runs a planned executable (`proc_pidpath`).
- Found and fixed: `start` failed a session that came up and ended before its first poll
  (`came_up`); the fixtures' temp folder is canonical on Unix only (Windows' canonical
  form is a `\\?\` path, which Steam roots refuse: 7 `port_cli` failures on the PC).
- Fixture race fixed: a connected stand-in window whose server stopped exited 0 before
  Stop's `SIGTERM` under load (2 failures in one Mac run); on Unix it now waits 3 s for
  the signal, so a window Stop never signalled still fails with exit 0.

Verified:
- Mac: `port_session` 43, `port_join` 26, `port_prepared` 17, `port_remove` 5,
  `port_scan` 7, `port_unix` 5 and `nosblox-cli` `port_cli` 11, three runs in a row with
  no failure; `port_runtime` 5 (its libclang test is Windows-only). `cargo fmt --check`
  clean; clippy `-D warnings` clean on `nosblox-core` (lib and those tests) and
  `nosblox-cli` with `-A clippy::nonminimal_bool` (Rust 1.95 flags two existing
  SkyCraft expressions, `deploy.rs` and `supervisor.rs`, that Rust 1.99 on the PC
  accepts; not changed).
- `port_unix` negative controls, each run on the Mac copy and restored: a signal to the
  PID instead of its group leaves the window's child running (test failed); no
  executable check signals an unrelated program (failed); ignoring group and other mode
  bits accepts 0640 (failed); no lock lets a second holder in (failed); no stamp check
  starts a changed client (failed).
- PC: full workspace 846 passed before the fixes; after them `port_cli` 11, the port
  suites 114 and `port_runtime` 6. `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings` clean.

Not tested: root refusal on the Mac (needs root); SkyCraft, deploy, components and
trust tests on the Mac (Windows-only, out of scope); a real BO2Rust session through
nosblox on the Mac (MP7). Known difference: Stop ends Mac windows with `SIGTERM` (exit
143); BO2Rust has no handler for it yet.

## 2026-10-26 - MP3: Nostr identity key at rest on macOS (Keychain)

Coordinator (Claude), docs/design/macos.md MP3.

- `KeychainProtector` (`nosblox-social` `identity.rs`): XChaCha20-Poly1305 with the
  associated data `nosblox-identity-v1` under a random 256-bit wrapping key, a generic
  password in the login keychain (service `nosblox`, account `identity-wrap-v1`). The
  item is only ever added (`SecItemAdd`), never replaced; a process that loses the race
  to create it uses the existing key; an unlock never creates it. Random bytes from
  `SecRandomCopyBytes`. The keychain access sits behind a small private trait so the
  logic is tested with an in-memory item.
- Desktop: `IdentityStore::macos` and the data folder `~/Library/Application Support/
  nosblox/social` on macOS (`LOCALAPPDATA` on Windows, unchanged).
- Dependencies (ADR 0011): `security-framework` 3.5.1 and `core-foundation` 0.10.1
  (macOS only) and `chacha20poly1305` 0.10.1 (already locked). Both lockfiles resolved
  with `--offline` on the Mac from its existing cargo cache; nothing was downloaded.
  `cargo fmt` also reformatted one existing assertion in `presence_tests.rs`.

Verified: Mac `nosblox-social` lib 131 passed, 1 ignored. Negative controls on the Mac
copy, each restored: a fixed key instead of the item's (round trip failed); keeping
its own key after losing the race (failed); an unlock that creates the item (failed);
decrypting without the associated data (failed). PC: `nosblox-social` 128 passed with
`--offline` (no macOS package fetched).

Not tested: the real login keychain. From SSH, `SecItemAdd` returns -25308 (no user
interaction in that session), so `login_keychain_round_trip` is `#[ignore]` and runs
from a Terminal on the Mac; the Mac app's first identity (MP4) also exercises it.

## 2026-10-26 - MP4: the desktop app builds and its tests pass on the Mac

Coordinator (Claude), docs/design/macos.md MP4.

- Data folder `~/Library/Application Support/nosblox` (ports) as the CLI uses; opening
  official pages and signer approvals with `/usr/bin/open` and the admitted `https://`
  address as its only argument (no shell); running as root is refused (effective user
  0); a `kill_tree` CLI run leads its own process group, killed on timeout. The CLI's
  own limits (build 3 h, tools 120 s, verify 300 s) are shorter than the desktop's, so
  cargo and `t6-prepare`, which the CLI starts in groups of their own, stop first.
- `icons/icon.png` (32x32, converted from `icon.ico` with macOS `sips`): Tauri needs a
  PNG off Windows. Whitelisted in `.gitignore`.
- Tests: SkyCraft bridge tests and their helpers are `#[cfg(windows)]` (SkyCraft is
  Windows-only); the folder and social tests use each platform's paths and variable.

Verified: Mac (offline, nothing downloaded; Tauri 2.12.1, wry 0.57.0 and tao 0.37.1
were already in the Mac's cargo cache; the frontend `dist` came from `npm run build` on
the PC): `cargo build`, Tauri tests 95 passed, 1 ignored, clippy `-D warnings` and fmt
clean. One Windows run had a timing failure in
`presence_offline_and_refresh_reach_second_friend_while_first_relay_stalls` (relay
deadline under full-suite load); it passed 4 of 4 alone and is unrelated to this change.

Not run: the app's window on the Mac. An SSH session has no access to Emma's desktop
session (keychain status -25308, no window server), so Build, Approve, Import, Host and
Join in the real window wait for Emma or a desktop-session run (MP7).

## 2026-10-26 - Mac app: a debug build needs the embedded frontend

Coordinator (Claude), docs/design/macos.md MP4.

- Emma opened the Mac app from a Terminal window and saw only a white page. Cause: a
  plain `cargo build` of a Tauri 2 app is a dev build, which loads `devUrl`
  (`http://127.0.0.1:1420`, the Vite server), and no dev server runs on the Mac.
- Fix (build command, no code change): `cargo build --features tauri/custom-protocol`
  in `apps/desktop/src-tauri`, which embeds `../dist` as a release build does. The app
  was rebuilt that way at 08:00 and restarted from the same Terminal launcher.

Not verified: what the window shows now; the SSH session cannot capture the screen.

## 2026-10-26 - Mac app: stuck on Loading (CSP blocked Tauri's IPC replies)

Coordinator (Claude), docs/design/macos.md MP4.

- After the embedded-frontend rebuild Emma saw the app stay on Loading. Evidence: the
  Rust side was idle (`sample` of the process: no command running) and a logging
  wrapper around the CLI (`NOSBLOX_CLI`, debug builds only) recorded one `catalog` call
  and none of the `games`, `components list` and `status` calls the page makes as soon
  as that reply arrives. The page sent its command but never received the reply.
- Cause: the production CSP had `connect-src 'none'`. Tauri's IPC needs its own origins
  there (`ipc:` on macOS, `http://ipc.localhost` on Windows; Tauri CSP documentation).
  Only the embedded build uses this CSP; Windows dev builds worked through Tauri's
  postMessage fallback, which does not deliver replies under it on macOS.
- Fix: `connect-src ipc: http://ipc.localhost` (dev CSP: the same plus the Vite origin
  and HMR socket). No other origin. ADR 0007 amended; `security.test.mjs` now requires
  exactly those origins.

Verified: Mac, rebuilt with the fix: the wrapper logged `catalog`, `games`,
`components list --json` and `status --json` within the same second (before: `catalog`
only). `npx vitest run tests/security.test.mjs` 19 passed; with the old
`tauri.conf.json` the two CSP tests fail (negative control).
Emma, at the Mac: "The Mac app shows the Library now."

## 2026-10-26 - MP5 done, MP6 repin to BO2Rust 5211c776

Coordinator (Claude), docs/design/macos.md MP5 and MP6.

- BO2Rust `main` 5211c776 = mac-native (adac19b6; gate mac-native-1 PASS) plus mac-audio
  (Core Audio output; independent review ACCEPT WITH FIXES, fixes applied; gate
  mac-audio-4 PASS after mac-audio-1 failed only its ledger step, -2 lost a client test
  process to exception 0x87D and -3 hit a Dom script shadow divergence, both recorded
  as open BO2Rust issues and not caused by the lane, whose Windows code is unchanged).
- Since d60deaa7 the launch contract files (t6-prepare recipe.rs, t6-client launch.rs,
  t6-session main.rs) are unchanged (`git diff` empty); T6_PROTOCOL 43.
- Repin: manifest `runtime.rev` and a provenance row, the catalog test, the AGENTS pin
  line, the desktop example rev and its setup test.

Verified: `cargo test -p nosblox-core --lib catalog` 26 passed;
`npx vitest run tests/port-setup.test.ts` 28 passed. Not yet: the builds and approvals
of 5211c776 on the PC and the Mac (rest of MP6).

## 2026-10-26 - MP6 done; MP7 Play on the Mac

Coordinator (Claude), docs/design/macos.md MP6 and MP7.

- MP6: `prepare bo2rust` built 5211c776 and approved its native outputs on the Mac
  (t6-session 613ae4b8…, t6-client f05b0085…, t6-prepare 3f44387d…) and on a separate
  PC test profile with its own data folder and Nostr identity (t6-session e9b68806…,
  t6-client 9f78d749…, t6-prepare eb0eaee9…). Both imported a prepared folder with
  digest 1167dc4b… (`client.skate_board` dropped), so a join cannot hit
  `PREPARED_MISMATCH`.
- The Mac has no Steam: Black Ops 2 sits in a Steam-style library folder with a minimal
  `appmanifest_202990.acf` (no account data); `games` reports it content-complete with
  `--steam-root`, and the Mac app's launcher sets `NOSBLOX_STEAM_ROOT`.
- MP7 Play through the nosblox CLI on the Mac (`launch bo2rust --yes`): session running
  and both windows' connected markers within 3 s of the launch returning; each window
  logged `CLIENT_AUDIO_READY` and `CLIENT_AUDIO_DEVICE_WRITE`. `stop bo2rust` returned
  `stopped: true`: prepare-verify 0, windows 143 (`SIGTERM`), server 1 (`PASS
  cooperative shutdown requested`, then `FAIL session I/O: Connection reset by peer`).
  On Windows the same Stop ends all with 0 (JF1P). Cause: BO2Rust has no `SIGTERM`
  handler, so a window closes its socket without a goodbye; tracked as BO2Rust
  GAP-MAC-NATIVE-SIGTERM, not changed here.

Not tested yet: the lobby host window started from the Mac app (MP8's first step).

## 2026-10-26 - MP2/MP3 review fixes

Coordinator (Claude), docs/design/macos.md: the one fresh review of MP2 and MP3 (a Claude
reviewer, code only; no Codex) and its one fix round. Nothing signals the wrong process.
Fixed:

- A refused or locked login keychain (a denied prompt, -25293, -25308) read as
  `IDENTITY_CORRUPT`, whose only remedy in Settings is Remove: an identity without a
  backup could be thrown away. Keychain status errors are now `KEYCHAIN_UNAVAILABLE`
  (the page's Retry, identity kept); a blob that does not open, or a missing item, stays
  corrupt. Windows unchanged (no keychain).
- Output stamps on Unix lacked the change time, so a same-size rewrite with the old
  modification time put back passed the check before each start. The stamp now holds
  `ctime`, which a writer cannot set.
- The session folder was created with the umask (usually 0755); it is now 0700 as
  macos.md states. Its secret files were 0600 already.
- The desktop's comment on tool groups claimed the CLI's limits always end them; it now
  says what happens when the desktop kills the CLI (open finding in macos.md).

Open, with reasons, in macos.md "Open review findings": group-leader-only watching (no
BO2Rust role forks today), the desktop backstop orphaning build tools (only when the CLI
hangs; not Windows), and the lock file following `TMPDIR`.

Verified on the Mac (separate worktree of this commit's parent plus the diff): fmt
clean; clippy `-D warnings` on `nosblox-core` (lib, port_unix, port_session, port_join),
`nosblox-social` and `nosblox-cli` clean; `nosblox-social` 132 passed 1 ignored,
`port_unix` 6, `port_session` 43, `port_join` 26, `port_cli` 11; port_unix and
port_session again twice in a row. Negative controls, each failing its new test:
stamp without `ctime`, folder mode 0755, keychain errors mapped to corrupt. Real Play
with the fixed CLI: both windows connected in 3 s, session folder 0700, no
`RUNTIME_CHANGED` (running the real server leaves the planned outputs' change times
alone). Windows: `nosblox-social` 128, `port_session` 43, `port_join` 28, clippy
`-D warnings` on both crates, `social-api.test.ts` 39.

Not tested: a real denied keychain prompt on the Mac (the logic runs against an
in-memory item); the Mac app is still the build from 4f7fde4 and gets these fixes at
its next build.

## 2026-11-15 - Mod verification and zap tips, first slice

Coordinator (Claude), docs/design/verification-and-tips.md. Emma asked for both on
2026-11-14 and chose the Rust libraries for zaps on 2026-11-15 (ADR 0012). Added:

- Analyser (`nosblox-core`, `inspect.rs`, `inspect_pe.rs`, `inspect_jvm.rs`,
  `inspect_archive.rs`): reads the exact bytes of a file and lists what its code can
  do, from PE import tables, Java class constant pools and nested ZIP, JAR and 7z
  archives. Bounded and in memory; nothing is executed or written. Mach-O and ELF are
  recognised and not analysed. A report is never a safety result.
- Report store and lineage (`reports.rs`): reports under `<data>/reports/`, a record
  of which hash was approved in each slot, and a diff of capabilities against the
  version approved before. `install` and `prepare` store reports before the consent
  prompt and append lineage after the approval gate. A store or lineage failure is a
  warning and changes no approval, plan digest, ledger or exit code.
- Evidence: nine local checks per package and a level that is `unverified`, or
  `blocked` for a hash on the local blocklist. No other level can be reached.
- CLI commands: `inspect`, `fetch` (the download step, apart from install) and
  `blocklist add|remove|list`; new JSON members on `plan`, `status`, `port-status` and
  `prepare`. Existing members and error codes are unchanged.
- Zap client in Rust (`nosblox-social`, `zap.rs` and `zap_*.rs`): address policy and
  one bounded HTTPS client, LNURL pay request, NIP-57 zap request (public, anonymous)
  and private tip, invoice checks, receipt watch, local history and the package split.
  nosblox never pays and holds no funds or wallet secret. A provider is contacted only
  after the player has seen its domain and pressed Continue.
- Desktop UI: per-file reports, diff and local records in the plan dialog and in
  BO2Rust checklist step 3; a tip dialog for friends and packages with QR, wallet
  handoff and copy; an "Invoices shown" list in Settings. The window still makes no
  network request.

Dependencies (ADR 0012 has the lines and the lockfile record): the analyser adds none.
The zap client uses TLS and parsing crates that were already locked, plus
`lightning-invoice` and `qrcode` with their dependencies (nine crates, Emma's approval
of 2026-11-15), and the `rustls` 0.23.46 security update she approved the same day. No
npm package changed.

Tested, on Windows, before the review: root workspace 1,097 tests, desktop backend
143, frontend 1,069, with the required clippy, formatting, typecheck, lint and build
checks.

Review corrections, made after that run (one independent review of each area, one fix
round; the spec states each rule in full):

- Analyser: a ZIP with bytes after its end record is reported as an archive that was
  not read, not as a plain unknown file. A PE section layout that a loader may map
  differently is never `full`. A ZIP member is charged the larger of its declared and
  its compressed size. A ZIP64 block beside real 32-bit fields, or a second ZIP64
  block, closes the archive. The `zip` crate parses a directory inside a byte
  allowance. A 7z coder with no input or no output stream is refused. That last rule
  is in the shared 7z guard, so it also changes the install path: `read_archive`
  returns `INVALID_ARCHIVE` there (the fix agent reports that the 7z crate panicked on
  such an archive before).
- Reports and CLI: a lineage key the reader would refuse is left out with one warning.
  `plan --json` takes its blocklist outcome from every hash `install` checks, so it
  can succeed with `level: blocked`.
- Zap client: connect attempts alternate IPv4 and IPv6 inside a 4-second connect
  budget. Of two overlapping opens the later one stays live. A history file that
  cannot be read is never taken for an empty one; a failed history write is the new
  code `ZAP_HISTORY_FAILED` (27 codes); nothing is written to the history after
  shutdown. The tests no longer spell the address of the NIP-57 example.
- Desktop: the tip dialog stops saying that no provider was contacted once Continue is
  pressed, has no Back after the first invoice request, and clears the comment when
  the chosen mode takes none. Backend tests refuse to start the repository's CLI build
  without a fixture Steam root and a data folder; one test had set no Steam root,
  which the review found leaves game detection to this PC's Steam library (a read, no
  write; the scan itself was not observed).

Tested, on Windows, after the corrections (coordinator, one full run): root workspace
1,128 tests (12 ignored), desktop backend 144 (1 ignored; run after the root build, so
with the corrected CLI), frontend 1,073, with clippy, formatting, typecheck, lint and
build. The real-archive check (VA16 a) was run once, read-only, against the cached
`SkyCraft-0.1.2.zip`: `full`, 3,630 members (37 PE, 2,556 class, 52 archives, 0
skipped), as expected. The 7z guard is shared with the install path, so the cached
SKSE 2.3.1 archive was read through it once as well, read-only: 129 members, loader
present. No install ran with the corrected reader.

Coordinator follow-ups after the fix round: the window has a fixed text for
`ZAP_HISTORY_FAILED`; the SkyCraft plan dialog turns consent off, with the fixed
notice, when the plan's evidence says `blocked`; the `not-checked` outcome reads "Not
compared on this PC yet". `ANALYZER` stays 1: no build with this analyser was
committed before the corrections.

Not tested: macOS (not compiled, not run); any real Lightning provider, invoice or
payment (ZT10: Emma only, approval gate 5); a `fetch` that downloads (gate 1);
`inspect` on built BO2Rust outputs (VA16 b: no build of the pinned revision on this
PC); the dialogs in a running window; public and anonymous zaps through the desktop backend. No real
package lists tip recipients, so no real package can be tipped.

## 2026-11-16 - Regtest Lightning lab and the lab build

Emma asked for a real test environment in place of fixtures ("Can't we set up a proper
test environment using Lightning Network testnet accounts, wallets, and nodes?",
"permanently set up the test accounts and necessary Lightning infrastructure"). Spec
3.15 and ADR 0013.

- Why regtest and not the public testnet: a public test network is other people's
  nodes and hosted providers. Regtest is a private chain on this PC: real Bitcoin Core,
  real LND nodes, a real channel, real invoices and payments, coins without value.
- The lab (`lab/lightning`): `bitcoin/bitcoin:32.1` and two `lightninglabs/lnd:v0.21.8-beta`
  containers, pinned by digest, no port published, no internet route; a lab provider
  (`crates/nosblox-social/examples/lab_provider.rs`) on `127.0.0.1:443` with a
  certificate from the lab's own name-constrained CA; an in-memory relay on port 7447;
  two throwaway Nostr keys. Emma approved the two image downloads ("Yes, download").
- The lab build: cargo feature `zap-lab`, off by default. It replaces the production
  LNURL client: regtest invoices only, one name resolved to `127.0.0.1` only, the lab
  CA as the only root. The normal build is unchanged and tests pin that.
- nosblox still never pays: `pay.ps1` tells the lab's second node to pay.
- Also today: the dev server no longer watches `src-tauri` (it crashed with EBUSY while
  the app binary was being linked).

One independent review of the lab work found 12 points; all are corrected or written
down as limits. The main ones: a lab build could be given public relays from its own
window (now refused at the relay transport); the lab rule followed the desktop's own
feature flag (now the social crate's build); a release lab build would have used the
real CLI data folder (now a compile error); the lab app saw the real Steam library
(now an empty folder); one older source-scan test was stale and failed.

Tested, on Windows (coordinator, one full run on the final tree): root workspace 1,152 tests (13 ignored); `nosblox-social` with `--features zap-lab` 589 (1 ignored); desktop backend 155 (1 ignored) and 151 with the feature (1 ignored); frontend 1,088; clippy for both builds, formatting, typecheck, lint and build all clean.

Tested for real, once: `up.ps1` from nothing, then `check.ps1 -Sats 21`: pay request
over TLS 1.3, a real invoice that passed the 3.6 checks, "PAID, 21000 msat, fee 0
msat" from the payer node, and a receipt that passed the 3.7 checks. LND 0.21.8-beta
runs against Bitcoin Core 32.1.

Not tested: the same tip through the lab build's window; macOS (the lab is Windows
only); a third-party provider; a second start after a reboot; `reset.ps1 -Yes` against
the real stack. ZT10 (the first real mainnet tip, Emma only) stays open: the lab does
not check the bundled web roots, a real provider or a phone wallet.

## 2026-11-28 - Playtest apps rebuilt from e907c0e; PC 1 has no Skyrim

Coordinator (Claude), docs/playtest-kit.md, backlog MP4 and S8.2.

- The Mac playtest app was stale: built from 68cee59, before TV6 (approvals digest sent
  by the front end, `--expect-approvals` in the CLI) and HX16. The Mac CLI binary
  `~/dev/nosblox-target/debug/nosblox` was missing. Both rebuilt offline (`--locked
  --offline`; the app with `--features tauri/custom-protocol`, MODLOG 2026-10-26). The
  front end `dist` came from `npm run build` on the PC at e907c0e (vitest 1385 passed,
  typecheck, lint) and was copied; SHA-256 of `index.html`, the JS and the CSS match on
  both machines, and the JS asset name is in the app binary. The Mac cannot build `dist`:
  no `node_modules`, and its npm cache lacks the locked packages (gate 1).
- The PC app was from 2026-11-19 and would have refused the new install confirmation;
  CLI and app rebuilt there from the same code (the app with the front end embedded).
- Mac at e907c0e: workspace 1327 passed, 0 failed, 11 ignored; Tauri 148 passed, 1
  ignored; clippy and fmt clean; the slow VA12 7z test passed alone (140 s). A `cargo
  test -- --list` diff of both machines names the Windows-only cases recorded in the
  TV and ZT rows. `port-status bo2rust` with the new CLI: 5211c776 built and approved,
  prepared folder 1167dc4b…, Black Ops II found.
- PC 1, read-only: `G:\SteamLibrary\steamapps\common\Skyrim Special Edition` holds only
  the files of nosblox's 2026-10-07 install (owner marker, SKSE loader and DLL,
  `Data\Scripts`, `Data\SKSE`); `SkyrimSE.exe` is gone and `G:\SteamLibrary\steamapps`
  has no `.acf` manifest. `nosblox games` finds no Skyrim; `nosblox status` still says
  SkyCraft `deployed` (transaction 34728-1791360254747088700-0) with a drift error.
  This contradicts AGENTS.md ("SkyCraft is not installed now"). The ledger and
  transaction folders are unchanged since 2026-10-07 03:04, so no nosblox command wrote
  there afterwards; the cause of the 2026-11-20 removal is unknown (consistent with a
  Steam uninstall, not confirmed). PC 1 facts for the kit: 10.0.0.197, network "MONT2.4" Private, identity
  kind `local`, the three archives in the cache with pinned SHA-256; the two component
  archives copied to `Downloads\nosblox-pc2-components` and hash-checked.

- Windows tests over SSH are not valid evidence: the PC's SSH session is elevated (High
  Mandatory Level), so the CLI refuses with `ELEVATED_REFUSED` and the desktop with
  `ELEVATED_PROCESS`, by design. A re-run that way failed 7 CLI and 31 Tauri tests; fmt
  and clippy were clean. The refusal codes were seen in the failures read, but not every
  failure message was checked, so not all 38 are shown to be elevation refusals. A later
  `--no-fail-fast` workspace run over SSH failed many `deploy` unit tests and hung in
  `replacement_retry_preserves_intervening_writer_edits` for over 35 minutes; it was
  stopped before the failure messages printed. `runas /trustlevel:0x20000` did not start a
  process from SSH. The last valid Windows run is the unelevated one after the TV6 merge
  (backlog TV6), on the same code.

Not run: either app's window and the Mac keychain prompt (SSH sessions have no window
server); the push of the docs commits (no GitHub sign-in over SSH on either machine).

## 2026-11-28 - RV2 and HX16 desktop merged

- RV2 (a deployment whose game vanished) merged into `main` (896284e). The `verify`
  command lists the game folder once and fails with `GAME_FILES_MISSING`; launch and
  `Engine::verify` refuse only a missing game executable (`GAME_MISSING`), before the
  session and drift checks, so a removed game is no longer called an update; a gone game
  folder gives `GAME_FOLDER_MISSING` (NotFound only) and `status` still lists that
  package instead of failing for all of them; the window shows "Game missing · reinstall
  it" with the remedy and offers no update guide or Remove. Two independent reviews;
  the remaining low findings are in backlog RV2. Fixture-tested only; not run on Windows.
- HX16 desktop surface merged (62b9955): `port-status --json` carries `sourceSignature`
  and `sourceSignatureLines`; the backend passes at most two printable ASCII lines of at
  most 300 bytes; the port page shows them as "Signature" details of the build fact. One
  independent review; fixes applied.
- Checks on merged `main` (62b9955), Mac: root workspace 1333 passed, 11 ignored; Tauri
  149 passed, 1 ignored; clippy and fmt clean. PC 1 (over SSH; these tests do not run
  nosblox elevated): vitest 1391 passed in 47 files, `tsc` and eslint clean, and
  `npm run build` made `assets/index-CFBwNaZF.js` (SHA-256 58195909…), copied to the Mac
  with matching hashes.

## 2026-11-28 - RV3 and RV4: the next reliability gaps after RV2

- RV3 (932019a): the second RV2 review's open findings. `verify` and `repair` with no
  package id survive a gone game folder and report every failing package; a deployment
  whose game is missing is not offered for invites; an interrupted install whose game is
  missing offers no Repair that would fail (page, start-up banner, Updates link);
  `verify` names a listing failure (`GAME_FILES_UNLISTED`). A case-insensitive file match
  was tried and reverted after an independent review: uninstall compares names exactly,
  so `verify` must too. Mac: workspace 1336 passed, 11 ignored; PC 1: vitest 1392
  passed, `tsc` and eslint clean. Negative controls for the listing code, the case rule
  and the banner each fail their test.
- RV4 (0c4c753): two full Tauri runs failed in different presence tests with
  "Address already in use"; the test relays found a port by closing a probe socket, so a
  parallel test could take it. The desktop test relays now retry with a fresh port;
  three full Tauri runs then passed (149 each). Of the root-crate sites, only one test in
  `nosblox-social` `src/signal/service.rs` started a relay on a probed port; it now
  retries the same way. The others want a closed port on purpose and are unchanged.
  `nosblox-social` tests passed in three full runs after the fix.
- Mac and PC 1 apps and CLIs rebuilt from these commits (playtest kit, "Mac app build").
  The stray BO2Rust server (pid 25090) had stopped by 13:39; no agent here stopped it.

## 2026-11-28 - The Mac set up for development

Emma asked to continue development on macOS and approved the installs (AGENTS.md,
approvals list).
- Front end: `npm ci` in `apps/desktop` (npm 11.21.1, 213 packages, 91 MB). npm 11 did
  not run the install scripts of `esbuild` and `fsevents` (not in an allow list); none
  was needed. On the working tree of that moment (RV3 then uncommitted): `tsc` clean,
  eslint clean, vitest 47 files and 1392 tests passed, `vite build` to a scratch folder
  passed. `dist/` was not touched. The Mac no longer needs the PC for front-end checks.
- Docker: Homebrew colima 0.10.3, docker 29.10.1, docker-compose 5.8.1 (lima 2.3.0).
  The old `~/.docker/config.json` (left by an uninstalled Docker Desktop; its
  `credsStore: desktop` no longer works) was not changed: nosblox's Docker use takes
  `DOCKER_CONFIG=~/.docker-nosblox`, which only adds the compose plugin folder. colima
  runs with vz, 2 CPUs, 4 GB, 40 GB disk (server 29.5.2, Ubuntu 24.04, aarch64). The
  lab's two images pulled by their pinned digests (arm64 layers 99,811,179 and
  58,818,036 bytes; the amd64 layer sums match the approved sizes exactly).
- Not done: the lab scripts are PowerShell only, so the lab does not run on the Mac
  yet (macos.md). GitHub sign-in on the Mac is still broken (`gh` cannot log in), so
  the Mac cannot push or pull `origin`; that sign-in is Emma's.

## 2026-11-28 - RV5: installation lock files no longer pile up on the Mac

- Found 11,855 empty `nosblox-installation-<hash>.lock` files in the Mac's temp folder,
  all from that day's test runs: the unix installation lock never removed its file.
- Lane `deploy/rv5-lock-files`: the holder removes the file before releasing; a taker
  re-checks the file after locking and starts over if it was removed; a link at the
  lock path is refused. Windows unchanged. Four tests and four negative controls.
- Full Mac run passed (workspace 1339, Tauri 149); passing runs leave nothing in the
  temp folder. One independent review: nothing blocking. Merged into `main` with Emma's
  yes ("Yes, merge RV5", 2026-11-28). The old files were removed lock-first; none was
  held.

## 2026-11-28 - The Lightning lab runs on the Mac

Emma: "Yes, port them" (the lab scripts).
- `lab/lightning/lab.sh`: the PowerShell scripts' steps and refusals in bash 3.2
  (`setup`, `up`, `status`, `pay`, `check`, `down`, `reset`). `run-app` refuses on
  macOS: a lab build of the app would share the real app's login-keychain item.
- Port: macOS refused `127.0.0.1:443` to the provider ("Permission denied (os error
  13)"); it allows a non-root listener below 1024 only on the wildcard address, which
  the lab must not use. `zap_lab::LAB_HTTPS_PORT` is now 443 on Windows and 8443
  elsewhere; the lab client dials it (`ZapClient.port`; every other client 443) and the
  provider listens on it. URL, Host header and TLS name are unchanged. Spec 3.15 says so.
- Tested on the Mac: `lab.sh up` from nothing in about 11 s after the first build;
  `lab.sh check --sats 21` PASSED (pay request, regtest invoice, "PAID, 21000 msat, fee 0
  msat", receipt); refusals of a mainnet invoice and a non-invoice; `reset` dry run.
  `nosblox-social` 622 passed (lab build) and 620 passed (normal build), clippy clean
  in both, fmt clean; desktop backend `cargo check --features zap-lab` clean.
- Not tested: the Windows lab after the port change (Windows keeps 443, by `cfg`); the
  lab window on the Mac (refused).
- Independent review (a subagent, read-only): no rule broken; a normal build still dials
  443 only. Its `lab.sh` findings were fixed: `reset --yes` and `down` now stop when
  compose fails (before, `reset` deleted the certificates while the volumes stayed);
  `bash lab.sh ...` works (the script calls itself by its own path, not `$0`); `check`
  ends the whole cargo tree on failure or Ctrl-C; `pay` needs lncli's exit 0 and reads
  its stdout only, as `pay.ps1`; `reset` matches folder entries by exact name and sees
  every dot name; `--sats` and `--wait` refuse anything but a number in range, as
  `check.ps1`; setup's key-wipe cleanup no longer embeds the path in a trap string.
  Added to `zl2`: the normal constructors dial the fixed 443 and only the gated lab
  constructor takes `LAB_HTTPS_PORT`. After the fixes: `bash lab.sh check --sats 21`
  PASSED again ("PAID, 21000 msat, fee 0 msat", "receipt ok"); the refusals probed by
  hand; `zap_net` 23 passed (normal) and 27 passed (lab build); clippy and fmt clean.
  Not tested: `reset --yes` against the real stack; `check` interrupted mid-run (the
  tree kill was probed on its own).

## 2026-11-28 - RV6: an elevated Windows test run no longer hangs

- `replacement_retry_preserves_intervening_writer_edits` (Windows only) waited forever
  when the install stopped before its hook fired, as it does in an elevated SSH session.
  The test now releases its writer thread and fails at once with the real error.
- PC 1 over SSH: hung past 90 s before the fix; failed in 0.05 s with `ELEVATED_REFUSED`
  after it. A full `nosblox-core` run then finished: 118 of 131 failure reports name an
  elevation refusal; 13 do not and are not explained yet (they passed unelevated after
  TV6). No unelevated run today.

## 2026-11-28 - RV7: every elevated-run failure names its cause

- Ten Windows tests stopped on a check that hid the real error when the session is
  elevated; they now print it, and two supervisor hosts keep their output in a log.
- PC 1 over SSH: the whole `nosblox-core` run finished (534 passed, 131 failure
  reports). 130 name an elevation refusal. The last is a rights test that sees the SSH
  token's enabled Backup and Restore privileges through backup-semantics folder opens.
  Test-only change. Still no unelevated Windows run today.

## 2026-11-28 - Step 2: both machines on Emma's own relay; PC 1 code synced

Emma approved Step 2 with the coordinator's defaults ("yes"): D2 both machines use only
her relay, D3 home network only, D4 stay on BO2Rust 5211c776, D5 lobby settings stay in
the game. Earlier the same day she named the relay and asked to drop the LAN dev relay.
- Relay: `wss://[redacted]`, Emma's Netstr v2.0.1 on AWS. NIP-11 lists NIPs 42 and
  59; reading and publishing need NIP-42 sign-in (a REQ got `AUTH`, then `CLOSED
  auth-required`). Its Let's Encrypt certificate is for the IP address and valid from
  2026-11-28 to 2026-12-05, so it must renew by itself.
- `relay-privacy.json` written by hand (the app was not running on either machine), with a
  backup beside each: Mac private-only with this relay only (the `ws://10.0.0.118:7777`
  entry removed); PC 1 new file, private-only with this relay only. Both files load
  through `RelayPrivacyStore::load` (a scratch program outside the repo, deleted after).
  The PC 1 file's owner was set back to the user (written from the elevated SSH session).
- Friends: each machine's npub is in a text file on the other machine's Desktop. The two
  real identities do not follow each other yet; that needs the apps (Emma).
- PC 1: checkout fast-forwarded f10fb35 to b20e538 from a git bundle (no GitHub); CLI and
  app rebuilt `--locked --offline` (CLI 91a41b79…, app 837b9a61…, front end
  `index-KMnkVnRM.js` unchanged). The Mac app and CLI stay at their 6c1a391 build: the
  code since then changes no behaviour these apps use, and a rebuild would cost another
  Keychain prompt.

Not tested: an invite or presence through the relay, sign-in by the real identities, and
whether the relay passes ephemeral (kind 21059) presence.

## 2026-11-28 - HX12 candidates prepared; one unapproved fetch

- `docs/design/hx12-pin-candidates.md` lists each first pick's official files for
  Windows x64 and macOS. OpenTTD and OpenRCT2 fit (`.zip`); OpenMW does not (`.exe`
  installer, `.dmg`). Nothing pinned; `registry/catalog/` unchanged.
- Mistake: a 1-byte range request for OpenTTD's macOS zip got the whole file (HTTP 200).
  About 15.5 MB was read and discarded, unhashed. That was outside gate 1. Agents here
  now make no requests to artifact URLs before Emma's yes.

## 2026-11-28 - RV8: failing desktop tests no longer leave temp folders

- Eight desktop test folders were removed only when the test passed. A guard now
  removes each one when the test fails too. A deliberate failure left 0 folders with the
  guard and 2 without it. Tauri 149 passed after the change.

## 2026-11-28 - PC 1: BO2Rust 5211c776 built, approved and launched

Emma's request: set up BO2Rust on PC 1 through nosblox. Unelevated local session.
- libclang: none on PC 1 (`LIBCLANG_MISSING`). Emma installed LLVM 23.1.6 herself
  (`winget install --id LLVM.LLVM --version 23.1.6 -e`, the official 610 MB MSI).
- Build: `nosblox prepare bo2rust --source <BO2Rust checkout> --yes`, exit after 77 s,
  `LIBCLANG_PATH` found at `C:\Program Files\LLVM\bin`. Approved by Emma ("Yes, approve"),
  then `--approve-native` (no rebuild): t6-session.exe 11,579,392 bytes `c958ab86…`,
  t6-client.exe 19,293,184 `ced9928d…`, t6-prepare.exe 2,693,632 `da3ce08d…`.
- Black Ops II: found in Steam (`C:\Program Files (x86)\Steam\...\Call of Duty Black Ops II`),
  missing none. Prepared folder already imported, digest `1167dc4b…`, matching the Mac.
- Launch (gate 3, Emma 2026-10-25 for this PC): `launch bo2rust --host --lan-address
  10.0.0.197 --yes` started t6-session and t6-client; `port-invite` returned a protocol-43
  invite; `stop bo2rust` stopped both (client exit 0). Gameplay not looked at (Emma's).
- Mac: 5211c776 built and approved, digest `1167dc4b…`, no missing files (over SSH).
- Not tested: a Nostr invite between machines (playtest kit Part C, C12-C27, Emma's).

## 2026-11-28 - Playtest kit rewritten BO2Rust-first; SkyCraft kit parked

Emma asked why SkyCraft blocked BO2Rust testing, then "Yes, rewrite it".
- Finding: Skyrim blocked only old Part B (S8.2, S6.4: SkyCraft's own join; P3 bundled in).
  BO2Rust's MP8 depended only on Part A (MP7). The coupling was the kit's layout: BO2Rust
  labelled "optional", and its friend steps borrowed from the SkyCraft part.
- docs/playtest-kit.md: Part A (Mac, MP4/MP7), Part B (friends F1-F9, new), Part C (MP8),
  Part D (P3, was B50-B55, no game), Part E (JF8, PC 2). A and C step numbers kept.
  PC 1 state updated (5211c776 built and approved, launch checked).
- docs/playtest-kit-skycraft.md: old Part B verbatim, marked parked and not needed for BO2Rust.
- Not changed: S8.2 still names SkyCraft (multiplayer-m3.md:329), so S8.3 still waits on it;
  amending that is Emma's decision. backlog.md not edited: it holds other work staged but not
  committed on PC 1, which a commit by path would have swept in.

## 2026-11-28 - Mac invites refused with INSTALL_REQUIRED: fixed in the working tree

Emma's first Mac ↔ PC 1 test showed "npub17vnm…nu48: Install or update this game on
this PC to the invited version first." npub17vnm… is PC 1.
- Cause: `cli_available()` in `apps/desktop/src-tauri/src/signal.rs` was
  `cfg!(windows) && …` (since slice 2, 3eb7c89, 2026-10-25). Off Windows every
  installed/port lookup for invites returned "not installed", so a Mac can neither send
  a BO2Rust invite nor check one. The Mac's CLI itself reports 5211c776 built, approved,
  imported, complete (`port-status`, 21:40 EST).
- Fix: `cfg!(any(windows, target_os = "macos"))`. Applied to the Mac's tree and PC 1's
  tree, not committed: both trees hold another lane's uncommitted edits to `signal.rs`.
  Mac app rebuilt (3 s, offline) and restarted from `~/dev/start-nosblox.sh`; signing
  over SSH failed (`errSecInternalComponent`), so the binary is ad-hoc and the keychain
  will ask again.
- Not tested: no unit test added; the window flow is Emma's live test.

## 2026-11-28 - BO2Rust page: failed launch names the check and offers its fix

Emma: "Prism → clearer launch failures ... I'd start with BO2Rust's launch errors."
Built by a Claude subagent (8d83a1d, 353583d); Prism's ordered launch steps taken as an
idea only (GPL-3; no code or text copied).
- `components/portFailure.ts` maps CLI and join codes to one of six checks (game files,
  runtime built, runtime approved, game data, network, game start) and at most one fix step
  (Locate game files, Build again, Review approval, Re-import game data). Unknown codes keep
  the old notice. The primary button reads "Checking…" until the first port-status.
- Coordinator re-ran on PC 1: typecheck and lint clean; vitest 48 files, 1453 passed.
  Mapping read and accepted. Not tested: a running window (neither app was rebuilt).
- Not done: backlog row (backlog.md holds the other lane's staged edits); the Legendary-
  style My Games / Verify files idea (later).

## 2026-11-28 - Launch-failure UI merged with the Mac's readiness fix; both apps rebuilt

- The Mac had f7d394a ("Fix and speed up BO2Rust readiness checks", another session at
  Emma's request): its own "Checking…" state plus Retry, a shared read cache, and
  opt-level for `sha2`/`nosblox-core` in dev builds. It conflicted with 8d83a1d.
- Resolved in worktree `../nosblox-lx3`, branch `ux/lx3-launch-failures` from mac/main:
  kept f7d394a's loading/Retry logic, added the failure diagnosis on top (a4276af,
  f55e394). One test of ours expected "Set up" after a failed status read; it now expects
  f7d394a's "Retry". typecheck and lint clean; vitest 48 files, 1464 passed.
- Mac: `main` fast-forwarded to f55e394 (its uncommitted lane work and the `signal.rs`
  invite fix stay in its working tree). App and CLI rebuilt offline; app restarted.
- PC 1: app and CLI built from the worktree branch (PC 1 `main` still holds another lane's
  staged work, so it was not merged). The slowness Emma saw was the old debug CLI:
  `port-status bo2rust` now 0.94 s on PC 1 (was 4.4 s) and 0.37 s on the Mac.
- Not tested: either window after the rebuild.

## 2026-11-29 - LX5: invite to join, live on one PC with two real instances

Emma, 2026-11-29: "I clicked Join in NosBlox's Play Together menu, but nothing happened
in BO2Rust", then "get it running locally first and confirm the invite join feature
works on two real separate nosblox instances and two bo2 instances but just running on
this machine". Coordinator (Claude), PC 1 only; the Mac was not touched. Gate 3 for
BO2Rust on this PC: Emma's 2026-10-25 approval. nosblox `ux/lx3-launch-failures` at
3fd12e6, BO2Rust 5211c776.

Setup: two `nosblox-desktop.exe` (debug) with their own `NOSBLOX_DATA_DIR` and WebView2
folders under `%LOCALAPPDATA%\nosblox-dev` (`pc-host`, a new identity; `pc-player`, the
test identity of 2026-10-26), each with its own approvals, runtime, assets and sessions
(the BO2Rust data of `pc-player` copied to `pc-host`). Relay: `dev-relay --bind
10.0.0.197:7777` (nostr-sdk LocalRelay, in memory), the same one for both. Emma's own
relay refuses the second test key (`RELAY_AUTH_REFUSED`; its allowlist holds her two
real keys), so the run on it waits for her. Driven through the real windows over the
WebView2 DevTools ports; the game windows by posted window messages and `PrintWindow`.

Root causes, from a rehearsal on the build before the fix (7cfed25):
- After Accept the window opens the BO2Rust page, and only the rail's 90 s check
  fetched the join details: they reached the friend 93 s after Accept, although the
  host's watcher sent them within seconds. Join existed only in Play together.
- After a confirmed Join the page still read "In your lobby · friends can join" for
  about 15 s while SD13 closed the own lobby, then "Connecting to your friend at an
  unknown address": it looked as if nothing happened. The join itself worked (admitted
  in about 100 s, both in one match).
- A fresh invite reached the friend only at the next 90 s check (found on the run of
  the fixed build; a manual Sync showed it at once).

Fixes (86cd13c, 3fd12e6): the backend looks every 5 s (every 30 s after 2 min) for the
details of accepted invites on any page, and emits `invites://changed`; the host's sends
emit it too. The BO2Rust page lists friends' lobbies: "Waiting for <name>'s lobby
details…", then Join with the SD13 dialog. The page reads "Joining your friend…" while
a join runs. Invites are checked every 15 s. `port-actions.log` gains `details-sent`,
`details-received` and `details-check` lines. `port_status` starts the session watcher
for an app restarted over a running lobby.

Live run on the final build (both pressed Play first, then A invited B):
- Play: both lobbies open in 48 s (two BO2 windows).
- Invite: on B's book 13 s after Send, with no Sync; the rail read "1 invite waiting".
- Accept on B (Play together) opened the BO2Rust page; Join showed there 6 s later
  (`details-sent` on A, `details-received` on B, 4 s apart).
- Join: the dialog said B's own lobby closes first; `join error=SESSION_RUNNING`,
  `stop ok`, `join-closes-own-session ok`, `join ok`. Page: "Joining your friend…"
  47 s, "Connecting… 10.0.0.197:64936" 16 s, "Joined" 63 s after Join.
- A's CUSTOM GAMES: "2 Players (2 Max)", Guest and Host; B: "Waiting for host". A:
  START MATCH, both CHOOSE CLASS, both in one TDM match on Raid (clocks 9:56 and 9:55).
- An earlier run of the same build (with the 90 s invite check) passed the same way.
- Run 4, Emma's own click: B never pressed Play; A invited before hosting. The invite
  reached B in 6 s; after Accept B's page read "Waiting for Player A's lobby details…"
  until A pressed Play; B's invite was joinable 4 s after A's lobby opened. B pressed
  Join in Play together: the BO2Rust page opened reading "Joining your friend…" at once
  (Play greyed out), "Joined" after 69 s; roster 2; both in one match.
- Host server logs (runs 2 to 4): `LOBBY_STATE` roster `[1,2]`, phase lobby, countdown
  3 to 0, then `match`.
Not tested: Emma's relay with two identities, a kill between players (needs a player),
the Mac, the watcher started by `port_status` after an app restart, and the 30 s pace
after 2 minutes. Not fixed: the host still skips without a word an accepted invite
whose BO2Rust version differs from its own (`send_port_sessions_with`). Checks: npm 1475 passed, typecheck and lint clean; Tauri 182 passed, 1 ignored,
clippy `-D warnings` and fmt clean. Evidence (screenshots, action logs, status lines) is
in the coordinator's scratchpad, not in the repository.

Same day, on Emma's own relay (she added test player B's key to its allowlist, "Key
added"): host = PC 1's real identity (default data folder), joiner = test player B
(`pc-player`), both `wss://[redacted]` only; B followed PC 1. Both pressed Play (both
lobbies open in 110 s); PC 1 invited B; the invite was on B's book 13 s after Send with no
Sync; B accepted in Play together; Join showed on B's BO2Rust page 11 s later; B pressed
Join (the dialog said B's own lobby closes first); "Joined" 85 s later. PC 1's CUSTOM
GAMES read "2 Players (2 Max)"; START MATCH put both in one TDM match on Raid; PC 1's
server log: roster `[1,2]`, countdown, `match`. Found: PC 1 sent the details from its
15 s window check, which wrote no `details-sent` line; that path now logs too (built and
tested by fixtures: Tauri 182 passed after one timing-flaky presence test passed on rerun;
not yet in the running app).

## 2026-11-29/30 - LX6: Windows PC and 8 GB Mac play BO2Rust together through nosblox, both directions

Emma's goal (2026-11-29): the whole invite-to-gameplay workflow between PC 1 and the
8 GB Mac (`mac8gb`, 10.0.0.164, which replaces the 24 GB Mac for P2P tests), run by the
coordinator without her steps, fixing what fails. Both machines ran this branch
(`lx6/mac-invite-cli`, on dee5496); PC 1 from the worktree `..\nosblox-dee5496`
(its `main` checkout holds someone's staged work), the Mac from `~/dev/nosblox`.
Windows UI driven through UI Automation, the Mac UI through Accessibility from a
Terminal-run queue; game input by SendInput and CGEvent.

Fixes (each rebuilt, deployed to both machines and retested):
- Mac invites never reached the CLI: `signal.rs` `cli_available()` was Windows-only,
  so a Mac showed every friend's BO2Rust lobby as "Install required" and never sent
  join details while hosting. Now Windows and macOS.
- Keychain prompt after every Mac rebuild: "Always Allow" is stored as the app's
  designated requirement, which for cargo's ad-hoc signature is the cdhash, new each
  build. `apps/desktop/scripts/sign-macos.sh` signs with the Apple Development
  identity and the fixed identifier `dev.nosblox.desktop`; start paths call it.
  codesign fails over SSH (errSecInternalComponent: the signing key is locked), so
  signing happens at launch in the desktop session. Proof: an unsigned rebuild was
  signed at launch and opened with no prompt (macos.md).
- Invites, join details and revokes vanished at random although the relay answered
  OK. Emma's relay (Netstr v2.0.1, `MarniBands/netstr`) stores tags as rows and
  returned 18 of 27 gift wraps with `p` and `expiration` swapped; the id then no
  longer matches and nostr-sdk drops the event before nosblox sees it (raw REQ: 27
  events, 18 with bad ids; nosblox saw 9). `tag_order.rs` in the signaling transport
  tries the other orders of a short tag list (at most 4 tags) and keeps one whose
  computed id equals the event id; nostr-sdk still verifies the signature. After the
  fix the same sync receives all 28 events, including the two lost invites. The relay
  bug itself is unfixed (tags need an order column or `OrderBy(Id)` in
  `MatchingExtensions.cs`); its CI deploy targets another host and fails since
  2026-09-18, and the AWS host is out of agent reach.

Results:
- PC 1 hosts, Mac joins: invite received on the Mac in 13 s; after the CLI fix "Ready
  to join 10.0.0.197:52882", "Joined" 30 s after Join; lobby "2 Players (Host, Guest)";
  START MATCH; server `LOBBY_STATE` phase `match`, roster [1,2]; both spawned
  (PC `player=1 HP=100 ALIVE`, Mac `player=2 HP=100`); the Mac player killed PC 1's
  player (Mac `K/D=1/0`, PC `K/D=0/1`, respawn) - Emma confirmed "it's working".
- Mac hosts, PC 1 joins: invite on PC 1, Accept, "Ready to join" after 9 s, "Joined"
  at 10.0.0.164:58188 after 59 s; Mac lobby 2 players; START MATCH; Mac server phase
  `match`, roster [1,2]; both spawned and ALIVE, each window shows the other's state
  (`remote_ADS`); the Mac player fired 6 rounds (30 -> 24) and PC 1's client logged
  6 new `CLIENT_AUDIO_CUE actor=2` gunshots. No kill in this direction (spawns far
  apart; a 200 s turn-and-fire search found no line of sight).
- Checks: `cargo test -p nosblox-social` all pass (tag_order 5/5 new), clippy
  `-D warnings` and fmt clean for the crate. Full workspace, Tauri and vitest suites
  were not rerun on this branch.

Not done: merge into `main` (PC 1's `main` has staged work, the Mac's has uncommitted
presence work), push, the relay fix, a kill in the Mac-hosted direction.

## 2026-11-30 - LX7: three players (PC 1, 8 GB Mac, 24 GB Mac) in one BO2Rust match through nosblox

Emma's request (2026-11-30): "make it so all three players from windows, and two macs
to join a session". Branch `lx7/three-players` (on LX6's 46790b8).

Cause: a lobby server took its seat limit from the prepared Raid profile,
`max_players: 2` (BO2Rust `crates/t6-prepare/data/mp_raid/profile-base.json`), so a
third joiner could not be seated. The manifest cannot pass a flag for it: the launch
arguments are part of the prepared folder's receipt, and a new argument fails
`PORT_CONTRACT_DRIFT` against every existing prepared folder.

Fix:
- BO2Rust a0388aae (5211c776 + one commit, branch `nosblox/max-players`, local only,
  not on origin): a `t6-session --lobby` server seats up to 8 players (the authority
  limit) and `--max-players N` (1..=8) overrides. Launch arguments and prepared bytes
  unchanged, so prepared folder 1167dc4b stays valid on all three machines.
- nosblox 118a616: pin `runtime.rev` and the catalog entry to a0388aae with a
  provenance entry; `--max-players` reserved from receipt worlds.

Deploy: BO2Rust commit carried by git bundle into shared clones
(`..\BO2Rust-lx7` on PC 1, `~/dev/BO2Rust-lx7` on the 24 GB Mac; the 8 GB Mac's own
clone); `nosblox prepare bo2rust --yes --approve-native` on each (PC 1 with
`LIBCLANG_PATH=C:\Program Files\LLVM\bin`, 78 s); each reports runtime a0388aae built
and approved, prepared folder 1167dc4b complete. Both Macs fast-forwarded to 118a616
and rebuilt; the 24 GB Mac's start script now signs like the 8 GB Mac's (no keychain
prompt seen).

Results (live):
- PC 1 hosted, invited both Macs; both accepted and joined ("admitted").
- First joins failed HOST_UNREACHABLE: Windows had made inbound Block rules for the new
  runtime path's t6-session.exe (rules are per program path). Emma switched them to
  Allow (firewall is hers); joins then passed.
- PC 1 lobby: "3 Players" (Guest, Host, Guest); START MATCH; server `LOBBY_STATE`
  phase `match`, roster [1,2,3].
- All three spawned: PC 1 `player=2 HP=100 ALIVE remote_ADS=[1:0,3:0]`, 8 GB Mac
  `player=1 HP=100 ALIVE remote_ADS=[2:0]`, 24 GB Mac `player=3 HP=100` in-game
  (screenshot). PC 1's client logged a gunshot cue from a Mac player.
- Reverse direction on the same build (Emma: "Yes, end it" for the PC-hosted match):
  the 8 GB Mac hosted and invited PC 1 and the 24 GB Mac; PC 1 accepted, details in
  6 s, joined ("admitted"); Mac lobby "2 Players" (Guest, Host); START MATCH; Mac
  server phase `match`, roster [1,2]; both spawned: PC 1 `player=1 HP=100 ALIVE
  remote_ADS=[2:0]`, Mac `player=2 HP=100` in-game (screenshot). The 24 GB Mac was
  invited but not joined (Emma was at it).
- In the three-player match PC 1's client logged 31 gunshot cues from the Mac players.
- Checks: `cargo test -p nosblox-core -p nosblox-cli` pass except
  `va45_prepare_records_tags_and_inspect_displays_json_and_human_facts`
  (INVALID_STEAM_METADATA; fails identically without this change); clippy
  `-D warnings` and fmt clean; BO2Rust `cargo check -p t6-session` and its
  `server_lobby` tests (4) pass.

Open: the client lobby header still reads "(2 Max)" (BO2Rust t6-client
`ROSTER_CAPACITY = 2`, text only; all rows draw); each BO2Rust repin makes Windows
ask for a new firewall rule (runtime folder is per rev); the 24 GB Mac showed
"Couldn't reach any relay" toasts during the session (PC 1 once too) although invites
and join details arrived; it also lacks PC 1's profile name. No kill in either LX7 match (players spawn far apart; not attempted).
Not pushed.

## 2026-11-30 - LX7 (part 2): join a friend's lobby without restarting the game; stable firewall path; relay budget

Emma (2026-11-30): "players are being required to close and relaunch their game to join
another player's lobby. That should not be necessary." Then: fix the firewall prompt on every
rebuild permanently, and the piling-up error toasts.

Root causes:
- Restart to join: BO2Rust's window got its server once at launch (client-launch.json) and
  had no runtime channel; nosblox therefore stopped the session and launched a joiner (SD13 of
  2026-11-29). Fixed on both sides: BO2Rust 6daa291f/7cbe7024 (`bo2rust-client-control/v1`: a
  running `--frontend` client obeys `<session>/control/`, derived from its `--connected` path,
  so launch arguments and prepared folder 1167dc4b are unchanged; each target gets its own
  join code; the host token goes only to its own server; a remote lobby that ends sends the
  player home instead of exiting) and nosblox e8837d9/a66f18e/1fbc523/bcc822b (`port-switch
  --join|--home|--leave`; Join moves the running game; Back to my lobby; SD13 amended).
- Host crash when a guest left mid-match: PC 1's lobby server hit "authority cannot keep up
  with fixed tick" after one 370 ms batch (CPU starvation while agents built on PC 1) and
  exited, ending the host's game. BO2Rust b0096086/a99fe320: lobby servers resync after an
  isolated overrun and still fail on sustained stalls.
- Firewall prompt per build: Windows Firewall app rules match the path, and each rev ran from
  `runtime/<rev>`. nosblox 99b98dd/e880f1f: sessions run hash-verified copies from
  `ports/bo2rust/active/` (P4.3 amended); one Allow covers every later rev.
- Random "Couldn't reach any relay" on every machine: Netstr rate-limits REQs to 60/min per
  client IP (FilterMessageHandlerBase.cs), shared by all apps behind the home NAT; each app
  polled every 5-15 s (about 8-56 REQ/min). nosblox 64e14c8..f570cd0: one live kind-1059
  subscription wakes scans (about 2 REQ/min per app), RELAY_RATE_LIMITED with back-off and
  retries; f013323/6cd4e12: RELAY_RESTRICTED, toasts dedupe/auto-dismiss/cap 3. The 24 GB
  Mac's extra failures were its VPN (relay unreachable through it; Emma turned it off).

Live results (all three on nosblox f570cd0 + BO2Rust a99fe320, launched from `active/`):
- Tested, PC 1 + 8 GB Mac on 7cbe7024: PC 1's running game joined the Mac's lobby by CLI
  (7 switches home/join/leave, same pid 17804, each about 1 s) and by the app (Join, same pid
  21228, "Playing in Mac 8GB's lobby"); match; match end returned both to the lobby; second
  match, both alive; Back to my lobby (switch-home, same pid). Reverse: the Mac's running game
  (pid 39389) joined PC 1's lobby, match, both alive, Back to my lobby mid-match.
- Failed then fixed: PC 1's server exit after that mid-match leave (above).
- Tested, final build: all three launched their own game first (PC 1 3100, 8 GB 69559,
  24 GB 97476). The 8 GB Mac invited both; the 24 GB Mac's running game joined (details in
  6 s), then PC 1's; lobby "3 Players (8 Max)"; START MATCH; roster [1,2,3]; the 8 GB host
  (player 3) and the 24 GB Mac (player 1) spawned HP=100. PC 1 sat at CHOOSE CLASS behind the
  one-time Windows Firewall prompt for the new `active` path (Emma's click).
- Checks (agents, re-run in part by the coordinator): BO2Rust t6-session 389 pass, t6-client
  control 16/16, runtime_switch 1/1; nosblox core+cli+social 1470 pass (1 known va45 failure),
  Tauri 183 pass, vitest 1495 pass, tsc, clippy, fmt clean.

Open: player names all read "Host" in a friend's lobby (each window's userinfo is the lobby
host's); an old invite's lobby lingers as "Update required"; the 24 GB Mac's app sometimes
stops exposing accessibility (automation only); BO2Rust commits are local (not on origin);
nothing pushed.

## 2026-11-30 - One firewall path per port (Emma: stop the repeated firewall prompts)

- Cause, from the firewall's own log (2026-11-28 to 2026-11-30): six prompts for
  `t6-session.exe`, each for a different path, none repeated. Three rev folders
  (`runtime/5211c776`, `a0388aae`, `7cbe7024`), one test data folder under `%TEMP%\nosblox-setup-…` and one dev
  folder redirected into `Packages\Claude_…\LocalCache\Local\nosblox-dev\pc-host`
  (a new top-level `%LOCALAPPDATA%` folder created from a sandboxed tool shell; the
  shell reports no package identity, but `canonicalize` shows the real path).
  The launch folder `active/` had one prompt (05:03 Block, Emma's Allow 10:35).
- Fix (0d189c5): a reachable lobby starts only when its server resolves to
  `%LOCALAPPDATA%\nosblox\ports\<package>\active\…`, else `FIREWALL_PATH` before any
  process starts (start and session host); plans rooted in `runtime/<rev>` never
  start again; `apps/desktop/scripts/firewall-path-check.ps1`; AGENTS.md rule;
  ports-m4.md P4.3 "One firewall path per port". Tests: port_firewall 6/6,
  port_active 9/9.
- Demonstration on PC 1, baseline 10:48:59, rules TCP {6E955C9B…} and UDP
  {E10E8759…} (Emma's Allow of 10:35):
  - Cycle 1, new build: BO2Rust aa954d3c (a99fe320 + a reachable bind logs its exe
    path; branch nosblox/runtime-switch, local only), pinned in the working tree only,
    `prepare --approve-native` built and approved it, launch file SHA-256
    e1491989… -> c7b5656c…, Play in the app, server logged
    `LISTEN 10.0.0.197:0 from \?\C:\Users\emman\AppData\Local\Nosblox\ports\bo2rust\active\release\t6-session.exe`;
    both Macs opened TCP 10.0.0.197:61191.
  - Cycle 2, redeploy: pin back to a99fe320 (committed pin, unchanged), Play synced
    c7b5656c… -> e1491989…; process image the same path; both Macs opened TCP
    10.0.0.197:61878.
  - After each cycle `firewall-path-check.ps1 -Since 10:48:59`: 0 rule changes for
    any nosblox/BO2Rust program, same two rule IDs, exit 0. No prompt window.
- Not covered: a live refusal (only the fixture test runs `FIREWALL_PATH`), a first
  run on a PC that never allowed the path (Windows asks once there), the Macs
  (their firewall follows the signed app, docs/design/macos.md). Stale rules for old
  paths stay; removing them needs elevation and is Emma's.

## 2026-11-30 - macOS game bundle: the BO2Rust window runs from an app bundle

- macOS only: the launch folder also holds `active/BO2Rust.app/Contents/MacOS/t6-client`
  (a verified copy of the approved client output: temp, size and SHA-256 check, rename)
  and `Contents/Info.plist` (`dev.nosblox.port.bo2rust`, APPL, no LSUIElement), so
  computer-use agents can list and click the game window. The client, lobby host and
  joiner windows start from it; server, prepare and probe keep their paths. A matching
  bundle is not rewritten; the session host hashes the bundle executable and checks the
  plist. Windows and Linux unchanged. `ports::active::AppBundle`, ports-m4.md P4.3.
- Tested on Windows: nosblox-core 693 passed, 0 failed, 15 ignored (new: 2 unit tests,
  port_active bundle sync/idempotence/replace test, no-bundle test); workspace 1525
  passed, 1 failed (known `source_tags_cli` va45 `INVALID_STEAM_METADATA`); clippy and
  fmt clean; firewall-path-check since 13:48:37: 0 rule changes, OK.
- Not tested: any macOS build or run (no darwin target on this PC; the cfg(unix) lock
  code and the macOS-only test were not compiled), and whether computer-use lists the app.

## 2026-11-30 - LX9 live: relay fix and game bundle deployed, three-machine run by Codex

- Deployed c1fafdc (relay wake/reconnect a2b9778, 8b9df86; macOS game bundle 3863596,
  c1fafdc) to all three: PC 1 desktop 46776877…, Mac apps rebuilt and restarted from
  `nosblox-dev.app` (bundle copied from the current build). Macs: `port_active` 11/11,
  nosblox-core clippy clean on 24 GB; nosblox-social 1 flaky failure under full-suite
  load (`signal_private::mixed_nip65_and_fallback_keep_all_nine_private_write_relays`,
  passes alone twice).
- macOS bundle tested live: after Stop/Play both Macs run
  `active/BO2Rust.app/Contents/MacOS/t6-client` (24 GB pid 91444, 8 GB pid 88821) and
  Codex computer use lists and screenshots "BO2Rust" (`dev.nosblox.port.bo2rust`).
- Relay fix tested live: lobby details after Accept took 3 s on PC 1 and 5.8 s on the
  24 GB Mac (diagnostics corr c896dd45…; before the fix 66 s).
- Run (all Mac clicks by Codex, PC 1 by UI Automation): 8 GB hosted, invited both;
  PC 1 and 24 GB accepted and joined without restarting their games (PC 21792, 24 GB
  91444); roster [1,2,3]; 8 GB started the match (`server.match` 19:43:59Z); all three
  alive (8 GB p1, 24 GB p2, PC p3).
- Earlier the same day, before the deploy: 8 GB hosted a match with all three alive after
  a host switch, and 24 GB hosted (`server.match` 19:10:45Z), all alive, no restarts.
- Open: every seat named "Host" in the game lobby; 24 GB shows PC 1 as npub and PC 1
  shows the 24 GB Mac as "mac"; stale "Update required … wanted 7cbe7024/a99fe320"
  lobby entries; the desktop calls `port-status` several times a second.

## 2026-11-30 - Lobbies and Polling: stale friends' lobbies, port-status several times a second

- Stale lobbies, root cause: the list kept every accepted or joinable BO2Rust invite until
  its join details expired (up to 12 h). A host whose lobby ended without Stop (app
  restart, crash) never revoked them: its first look found nothing running and counted
  that as no change (`running_changed`). Each stale joinable invite also cost a port
  check, so it read "Update required: installed e6daf321, wanted 7cbe7024".
- Fix: a BO2Rust invite is replaced once the same host sent a newer one (later expiry,
  any state). The rule is in `superseded_port_invites` (signal.rs) and
  `supersededLobbies` (inviteTimes.ts). Replaced lobbies get no port check, Join refuses
  them, Friends' lobbies drops them, and Play together moves them to Earlier as "Replaced
  by a newer invite". Expired ones also drop at render. The host now revokes leftover
  sent join details on its first look with no session running and before a new Play.
  The panel re-reads every 5 s only while an invite waits for details, else every 30 s.
- port-status, root cause: every caller spawned its own CLI: the page poll (10 s, plus a
  re-read on any other screen's cache change), the session watcher (5 s), each invite
  list read with a joinable lobby (port-status + catalog), presence and the join path.
  Calls overlapped and repeated within a second.
- Fix: `ports_share.rs` shares one call in flight per command and reuses a result for
  2 s (`port-status`) or 60 s (`catalog bo2rust`). The watcher reuses one as old as its
  5 s period. Every port mutation and folder change clears it; errors are never kept.
  The page reads one at a time (requests during a read make one more read), polls quietly
  (no "Checking…") every 3 s joining, 5 s running, 30 s idle, and re-reads on other
  screens' changes only when the data generation moved (an action).
- Tested on Windows: desktop crate 201 passed, 0 failed, 1 ignored (new: 4 shared-read
  tests, 2 supersession tests, 1 leftover-revoke test on a local relay); clippy and fmt
  clean. vitest 1520 passed (new: 3 lobby, 3 polling); typecheck and lint clean;
  `apps/desktop/dist` rebuilt. Changed tests: the friends' lobbies list test now uses two
  hosts (one host's older lobby is replaced); `za10a` lists `ports_share.rs`.
- Not tested: live on the three machines (stale entries gone, port-status rate in
  diagnostics, Play/Join/Stop responsiveness). Host presence is not used to close a
  lobby: received invites carry no time for their details, so a fresh status could not
  be ordered against them.
- Evidence (mac8gb diagnostics, read-only): the 24 GB Mac's 04:06 invite got join details
  at 09:09Z (rev 7cbe7024) and its revoke only at 19:39:15Z, at that host's next Stop:
  the lobby was gone for 10.5 h meanwhile.
- Follow-up: a port change clears only its own CLI's shared reads (a fixture test now
  checks that status x3, install and playing make one `port-status` and one `catalog`
  call, and that Stop forces a new one); no idle poll while a build, import or removal
  runs. Desktop crate 202 passed, 1 ignored; vitest 1521 passed; clippy, fmt,
  typecheck, lint clean; dist rebuilt.
- Gate slip: at 15:14 a check command ran plain `npx tsc`, `npx eslint` and `npx vitest`
  in this worktree, which had no `node_modules` then. npx fetched vitest 5.1.2 (30
  packages, about 43 MB), the unrelated `tsc` 2.0.4 package (24 KB) and eslint 10.16.0
  (64 packages, about 15 MB) from registry.npmjs.org into `%LOCALAPPDATA%\npm-cache\_npx`
  (folders 69c381f8ad94b576, 1d6e82a4126006c4, 515228b7c8d004a2, kept for the
  coordinator). None ran a check. Checks then ran with `npx --no-install` through a
  temporary junction to the main checkout's `node_modules`, removed afterwards.
- Notes: a reused read writes no `cli.call` line (diagnostics.md owner). The Join refusal
  for a replaced lobby shows the generic SIGNAL_FLOW text; the page offers no Join for it.

## 2026-11-30 - Names: in-game names and friends' names

- Bug 1, every seat "Host": each desktop game is a lobby host and SD12 wrote `Host` into
  every window's `t6-userinfo/v1`. Now the desktop passes the player's own profile name
  (display name, else name) as one `launch --player-name=<name>` argument (Play and lobby
  host; Join opens the player's own lobby first, and `port-switch` keeps the window's
  name). The CLI cleans it (`session::player_name`: printable ASCII without `\`, `"`, `^`,
  whitespace collapsed, trimmed, at most 24 characters; a subset of BO2Rust `clean_name`
  at e6daf321) into seat a. No usable name keeps `Host`/`Guest`. `load_plan` now accepts
  any clean name, so older plans stay valid. ports-m4.md SD12 amended, Q1 answered,
  backlog V2.
- Bug 2, friends' names differ per machine: a data problem. None of the three identities
  has a kind 0 profile: `metadataEvent` is null and `profiles` empty in all three
  `social-snapshot.json`; the kind 0 REQ to `wss://[redacted]` ends with 0 events
  (PC 1 sub 9d198eb6…, `profiles_resolved: 0` on all three). So each machine shows a
  friend by the nickname its own player typed when following (PC 1: "mac"; 8 GB:
  "Mac 24GB", "PC 1"; 24 GB: no nickname for PC 1, so its npub). The display order
  (profile display name, name, nickname, npub) was already the same everywhere. Fix: the
  Friends page asks a player with no profile name for one and saves it as the display
  name through the existing profile update; nothing is published without that click.
- Tested on Windows (PC 1): nosblox-core 696 passed, 0 failed, 15 ignored (3 new name
  tests; negative control: the old `SEAT_NAMES` check fails the plan test); nosblox-cli
  146 passed, 1 failed (known `source_tags_cli` va45); desktop backend 201 passed,
  1 ignored; vitest 1514 passed (3 new), tsc and eslint clean; clippy clean for the
  workspace and the desktop crate; fmt clean for the files changed here.
- Not tested: a live lobby with three named players, the name prompt in the real
  window, and whether the private relay accepts kind 0 (no kind 0 publish appears in
  any machine's diagnostics). Each player must save a name once (Emma's step).
- Gate slip: the first vitest attempt ran `npx vitest` in this worktree, which has no
  `node_modules`; npx fetched vitest 5.1.2 from registry.npmjs.org (30 packages, 43 MB
  into `%LOCALAPPDATA%\npm-cache\_npx`). It failed at config load and ran nothing. The
  `_npx` folder was deleted; the tarballs stay in npm's `_cacache`. Tests then ran with
  `npx --no-install` against the main checkout's `node_modules` (same lockfile) through a
  temporary junction, removed afterwards.
- Follow-up: the name form reuses `.social-add` spacing (vitest 1521 passed after it).
  Deploy note: rebuild the CLI with the app; an older CLI refuses `--player-name`. The
  name is read when the lobby opens, so after saving one the player stops and plays again.

## 2026-11-30 - Tile and Diagnostics: BO2Rust tile state, switch kind in diagnostics

- Tile (f3305bb): BO2Rust's tile on Home, Discover and My games said "Needs setup" while
  it ran (its catalog card is always `fresh`). It now reads the shared, cached
  `port-status` (no new command, no timer): Playing, Ready to play or Needs setup;
  "Checking…" until the read arrives, "Open to check" if it fails. Diagnostics: the
  switch kind of `switch.cmd`/`switch.result` is now `switch` (`op` lost to the envelope).
  Tested on Windows (PC 1): nosblox-core 696 passed, 0 failed, 15 ignored (diag_privacy
  asserts `switch` on both events, error path included), nosblox-cli diag_cli 2 passed, clippy and fmt clean;
  vitest 1538 passed (17 new), tsc and eslint clean. Not tested: the live app; `dist`
  not rebuilt. Open: in My games a playing BO2Rust still sits under "Ready to set up"
  (`isInstalled` reads the card's state), and the hero still uses the card's policy.

## 2026-11-30 - Invites, Status and My games: UI state after the three-machine test

- Evidence: read-only diagnostics of both Macs (UTC). 19:41:47 the 24 GB Mac accepted
  Mac 8GB's invite c896… (sent 05:07 AM EST); details for 10.0.0.164:61692 at 19:41:53.
  19:42:15 Mac 8GB sent a new invite 99e9… to it (and to PC 1) while the same lobby ran;
  19:42:33 the 24 GB Mac joined through c896… and its window went `remote`.
- Invites (a047042): a live BO2Rust invite from the host whose lobby this PC's window is
  in reads "You're in this lobby" (Play together) or "You're in <name>'s lobby" (BO2Rust
  page), with no Accept, Not now or Join. Join details for a different lobby of that host
  keep Join. Play together reads the cached port-status only when such an invite exists.
  Older pending invites from the same host were already Replaced, newest first (test added).
- Status (ebf98f2): root cause of "Playing in a friend's lobby" at 20:48:14 was the
  remembered checklist, saved without the host name; the following fresh read named Mac
  8GB. The memo now keeps the name, and a lookup that finds nobody keeps it for the same
  session and server.
- My games (0754cf6): a set-up or running BO2Rust is under Installed, and Home's hero is
  a running BO2Rust with Playing (or Play when every step is done), from the port value
  the tiles already read. No new CLI call or timer.
- Not done: bug 2, the host's Sent list showing "Joined" for a friend in its lobby. The
  host has no record of who joined: `port-status` has no roster (core `SessionPresence`),
  the session log and `cli.jsonl` of Mac 8GB show nothing at 19:42:32–34, and the
  joiner's `invite_mark_joined` is local only. It needs new data from BO2Rust/core or a
  new signal message. Nothing was built in its place.
- Contradiction to 451830d's rule ("a newer invite means the older lobby is gone"):
  c896… and 99e9… were for the same running lobby. Under that rule c896… is refused
  for Join while 99e9… is pending, though its details still work. Reported, not changed.
- Tested on Windows (PC 1): vitest 1551 passed (13 new), tsc and eslint clean, `dist`
  rebuilt offline; desktop crate cargo test 202 passed, 1 ignored, clippy and fmt clean
  (no Rust change). Firewall check since 16:05:24: 0 rule changes, no new path.
  Not tested: the real window on the Macs. No download: vitest, tsc, eslint and the
  build ran with `--no-install`/`--offline` through a temporary node_modules junction,
  removed afterwards.

## 2026-11-30 - LX9 follow-up deployed: names, lobbies, polling, tile, invite state

- Deployed 22b3ebf to all three (PC 1 CLI + app; both Macs CLI + app + dist, apps restarted
  from `nosblox-dev.app`; games kept running). Coordinator checks: core 696/696, workspace
  1529 passed + known va45, desktop 202, vitest 1551, clippy/fmt/tsc clean.
- Tested live: PC 1 `port-status` calls 12/min on the BO2Rust page (was 2-4/s); stale
  "Update required" lobbies gone on both Macs; PC 1 tile reads "Playing".
- Run (Macs by Codex): PC 1 hosted ("Back to my lobby", game pid 21792 kept), invited
  both; 24 GB accepted, Join button 7 s later, joined (pid 91444 kept), its list showed no
  Accept on PC 1's invites; PC 1 started the match (`server.match` 21:34:04Z, roster
  [5,6]); 24 GB picked a class and spawned. The 8 GB Mac was locked (screen lock, battery
  28%): not joined.
- Not tested: in-game names (no player has a profile name yet: saving one publishes a
  profile, Emma's call); host-side "Joined" on sent invites (host has no roster of who
  joined; open).

## 2026-11-30 - Profile names saved (Emma: "Yes, save names"); in-game names live

- Emma approved saving the profile names. PC 1 saved "PC 1" (kind 0 accepted by
  wss://[redacted], 21:39:52Z); Codex saved "Mac 24GB" on the 24 GB Mac (accepted, none
  rejected). The 8 GB Mac's "Mac 8GB" is pending: its screen is locked.
- Friends now match: the 24 GB Mac shows PC 1 (was npub17vnm…nu48); PC 1 shows Mac 24GB
  (was its nickname "mac").
- Games restarted once to take the name (Stop/Play): PC 1 userinfo `{"name":"PC 1"}`,
  24 GB `{"name":"Mac 24GB"}` (pid 91444 -> 26087, from BO2Rust.app). Firewall check
  since 16:30 local: 0 rule changes, "OK no new firewall path".
- Live: 24 GB accepted PC 1's invite, Join 2 s later, joined without restart (pid 26087
  kept); PC 1's game lobby lists "PC 1" and "Mac 24GB" (was "Host", "Host").

## 2026-11-30 - Three named players in one match (PC 1 host)

- 8 GB Mac (Codex): saved "Mac 8GB" (kind 0 accepted, none rejected), restarted its game
  once for the name (pid 88821 -> 24780, userinfo `{"name":"Mac 8GB"}`).
- Its join to PC 1 failed twice with `No route to host (os error 65)` while plain TCP from
  ssh worked. Cause: macOS Local Network privacy. The screen showed "Allow 'Terminal' to
  find devices on local networks?" because the app is started from Terminal, so macOS
  charges the game's access to Terminal. Emma clicked Allow; the next join worked (pid
  24780 kept). (An earlier note here called the first failure transient; it was not.)
- PC 1's game lobby listed PC 1, Mac 24GB, Mac 8GB; PC 1 started the match
  (`server.match` 22:21:31Z, roster [1,2,3]); PC 1 player 1, 24 GB player 2, 8 GB player 3
  all alive.
- 24 GB Mac: the game got `client.match` start but its hidden window kept showing the
  lobby (macOS does not redraw a hidden window), and Codex got `noWindowsAvailable`; the
  coordinator raised the window with the game-window script Emma allowed and picked the
  class.
- Open: start nosblox on macOS so it holds its own Local Network permission (not
  Terminal's); name the Local Network cause in the join failure text; Codex cannot reach
  a BO2Rust window that is hidden on another Space; host-side "Joined" state.

## 2026-11-30 - macOS: nosblox starts as its own app; Local Network belongs to nosblox (Emma: "Yes, change it")

- Coordinator now on the 24 GB Mac; PC 1 is out of the tests until Emma includes it
  again. ssh to the 8 GB Mac works with the existing key (host `amme8gb` in
  `~/.ssh/config`); no new key was made. The handoff's "both games are in PC 1's match"
  was stale: no game ran on either Mac.
- Change (`apps/desktop/scripts/start-macos.sh`, and each Mac's `~/dev/start-nosblox.sh`):
  the signed bundle is started with `open -n <bundle> --env NOSBLOX_CLI=… --env
  NOSBLOX_CATALOG_DIR=… [--env NOSBLOX_STEAM_ROOT=…] --env PATH=…`, not by exec, after
  the older copy has quit. Info.plist carries `NSLocalNetworkUsageDescription` (added to
  an existing bundle before signing). Output goes to `~/Library/Logs/nosblox-dev.log`.
  Why: run by exec from Terminal, macOS charged the game's LAN traffic to Terminal.
- Deployed on both Macs with the unchanged 4b0c887 binaries (no rebuild). Checked on
  each: parent pid 1, `__CFBundleIdentifier=dev.nosblox.desktop` (was
  `com.apple.Terminal`), the three NOSBLOX_ variables and PATH present, cwd `/`,
  Info.plist entries 9 -> 10, the same designated requirement, bundle equals the build,
  `identity.loaded` after start (the Keychain did not ask).
- Before Allow, with fresh games started from the relaunched apps: the 8 GB Mac's join to
  the 24 GB lobby failed at 22:55:12Z with `No route to host (os error 65)`; the system
  log has `tcp drop outgoing … t6-client … reason: NECP` and `LocalNetwork: found bundle
  id dev.nosblox.desktop`, and an alert window was on screen. The same on the 24 GB Mac at
  22:59:55Z. So macOS charges the game to nosblox: not Terminal, and not `BO2Rust.app`.
- Emma clicked Allow once on each Mac (`dev.nosblox.desktop`: preference set, not denied,
  in `com.apple.networkextension.plist`). She asked how many more clicks: none are pending.
- After Allow, no game restart anywhere (24 GB pid 43515, 8 GB pid 36983 throughout):
  - 24 GB joined the 8 GB lobby at 23:04:00Z (8 GB server roster [1,2]). The 8 GB Mac
    had not answered yet: a host needs no permission for incoming joins.
  - 8 GB started the match at 23:29:37Z (roster [1,2]); both alive.
  - 24 GB "Back to my lobby"; 8 GB joined the 24 GB lobby at 23:31:37Z (roster [2,3]),
    the join that failed before Allow.
  - 24 GB started the match at 23:32:46Z (roster [2,3]); both alive.
- Not tested: that the permission survives a rebuilt app (to check on the next rebuild);
  `start-macos.sh` end to end (the per-Mac script ran; the repo script passed `bash -n`
  and the plist step on a scratch copy); a start from Finder.
- Seen on the way: `lobby open: no` after Play is normal until the game enters CUSTOM
  GAMES. The 8 GB game window, behind the nosblox window, showed a stale lobby (one
  player, the old error); it was raised with the game-window script, without a click. The
  game's lobby keeps the old `session I/O: No route to host` line after later joins work
  (BO2Rust side; not changed). Codex's computer use cannot read the macOS alert.
- Trace from this Mac: `diag-trace.py --hosts local,amme8gb` (the default list is PC 1's).
- Open: name the Local Network cause in the join failure text (macOS, error 65 within a
  few ms to an address on the same subnet); host-side "Joined"; hidden game window.

## 2026-11-30 - origin/main merged (d9ed8dd); join failure names Local Network (4d66c3a); permission survives a rebuild

- Merge d9ed8dd (delegated agent, reviewed by the coordinator): origin/main's 8 commits
  from PC 1 into the lx7 line, 12 conflicts. lx7 behaviour kept where both sides changed
  the same thing. It brings 368eb4e's presence redesign (mutual-follow friends, one
  "Appear offline" switch, Online/Offline only; "Playing BO2Rust" presence removed). Its
  spec exists only on `wip/presence-20261129`, so main's docs contradict that code; not
  resolved here. Dropped with it: test `ja13_presence_reads_playing…`, part of
  `presence_titles…`, and the `playing()` assertions in `ports_tests.rs`. vitest lost the 8
  tests 368eb4e itself cut.
- Checks on this Mac after the merge and the commits below: workspace clippy clean (fixed
  the clippy 1.95 `collapsible_match` lint in `signal/live.rs`, same behaviour), fmt
  clean, vitest 1544, tsc and eslint clean, desktop crate clippy and fmt clean. Failing,
  and failing the same way on 4b0c887 before today: 5 workspace tests that assume
  Windows (`port_firewall` 2, `port_session` 2, `diag_cli` 1) and the desktop crate's
  `signal_compat…` (it sees a stale repo-local `target/debug/nosblox`). A delegated agent
  is fixing these six. The Windows counts in older entries (1529, 202, 1551) were not
  reproduced on this Mac.
- 4d66c3a: a join that macOS blocks returns `LOCAL_NETWORK_BLOCKED` with the setting's
  name, not `INTERNAL` ("The game window could not switch lobbies"). The window logs
  `CLIENT_JOIN detail: … (os error 65)` and a connect record of 1 ms; core reads only what
  the window log gained during that join. Fixture test `a_join_macos_blocked_names_local_
  network_and_nothing_else_does` (9/9 in `port_control`). Not tested live: both Macs are
  allowed now, and turning that off is Emma's.
- d907fad: both start scripts find the running app by its own path from the start of the
  command line. `pkill -f` with a bare path stopped the coordinator's own shell once.
- Rebuilt from d907fad and deployed to both Macs (CLI, dist, app; the 8 GB Mac got the
  commits as a git bundle and the dist by rsync, and built over ssh). New app binaries
  (24 GB Mach-O UUID B1F5C170… -> 91741C19…), same signature requirement, Keychain did
  not ask, no macOS alert.
- Permission after the rebuild, with fresh games started under the rebuilt apps (24 GB
  pid 96100, 8 GB pid 58273): the 8 GB Mac joined the 24 GB lobby at 23:59:41Z (roster
  [1,2]); the 8 GB Mac went back to its own lobby and invited; the 24 GB Mac joined the
  8 GB lobby at 00:03:04Z. No `reason: NECP` drop and no `LocalNetwork` request in either
  system log, no alert window, pids kept. Local Network stays allowed for
  `dev.nosblox.desktop` across a rebuild.
- The merged build ran these flows without a visible fault: Play, Stop, invite dialog
  (lists Mac 24GB / Mac 8GB and PC 1), Accept, Join, Back to my lobby. Not looked at: the
  Friends screen's new "Appear offline", "Add back" and "Following", the 60-second status
  refresh, the friends sync every third refresh.
