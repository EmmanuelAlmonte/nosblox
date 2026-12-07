# Phase 1 repository and host audit, 2026-12-04

The Mac audit started at `main` tip `28e2bdf`, with a clean working tree and
144 commits ahead of the local `origin/main` tracking ref. The audit covered
all 18 other local branches. Remote refs were read from the local checkout.

| Branch | Tip | Relative to `main` | Action |
|---|---|---|---|
| `integrate/hx-wave` | `4fbe7d4` | Merged by ancestry | Removed local ref |
| `lane/curator` | `ba77593` | Merged by ancestry | Removed local ref |
| `lane/f3p5` | `f04fdce` | Merged by ancestry | Removed local ref |
| `lane/hublock` | `9fbdf32` | Merged by ancestry | Removed local ref |
| `lane/macport` | `b1c1f5c` | Merged by ancestry | Removed local ref |
| `lane/tv7` | `87c8fe9` | Merged by ancestry | Removed local ref |
| `lx6/mac-invite-cli` | `46790b8` | Merged by ancestry | Removed local ref |
| `lx7/deploy` | `bcc822b` | Merged by ancestry | Removed local ref |
| `lx7/three-players` | `eaac6d7` | Merged by ancestry | Removed local ref |
| `ux/lx3-launch-failures` | `f55e394` | Merged by ancestry | Removed local ref |
| `fix/game-additions-cli` | `4e6110b` | One unique commit with the same stable patch ID as `975eee6` on main | Removed local ref |
| `integrate/tv6-curator` | `f52249a` | Two unique merge commits, `928aed0` and `f52249a`. Parent changes are in main. Its only manual merge resolution combined three tests, all found in main with subsequent cleanup. | Removed local ref |
| `claude/m3-playtest-kit-35dbb8` | `8cd90ec` | One unique patch, an earlier M3 playtest kit | Preserved |
| `docs/m5-vision` | `8e955b7` | One unique patch. HX2 folded in the vision. This draft also proposes later backlog rows and awaits Emma's wording review. | Preserved |
| `wip/hxwave-r7-mutation` | `88b8687` | One unique patch, saved hub mutation work | Preserved |
| `wip/presence-20261129` | `57eb806` | One unique patch, saved presence/social work | Preserved |
| `worktree-agent-affbf8a211e177da2` | `d8c7b7b` | One unique WIP commit, patch-equivalent on main | Preserved |
| `worktree-wf_ddf4842c-c93-1` | `f63f22a` | One unique patch, saved TV6 draft | Preserved |

## Mac worktrees

`git worktree list --porcelain` showed only the Mac checkout on `main`.
`git worktree prune --dry-run --verbose` found no records to prune. The two
named leftovers were branch refs on this Mac. There was no registered path
to pass to `git worktree remove`.

## PC 1 audit

- The primary checkout has an unfinished merge of `0618940` into `368eb4e`
  with 12 unresolved files. Both commits are in Mac `main`. The working
  `setupTexts.ts` differs from the Windows index and its blob matches Mac
  `main` exactly. The conflict files and index were preserved.
- The two named orphaned worktrees were registered on PC 1. Each had a clean
  index, an unused generated `target/` directory and no matching active
  processes. Removed both with `git worktree remove` and verified their
  branches still point to `d8c7b7b` and `f63f22a`.
- The clean Windows test worktree started at `28e2bdf`. Of 25 Windows
  branch refs, 17 were reachable from that commit. `integrate/tv6-curator`
  had three commits outside it. `claude/m3-playtest-kit-35dbb8`,
  `docs/m5-vision`, `fix/game-additions-cli`, `wip/hxwave-r7-mutation`,
  `wip/signin-followup` and both named worktree branches had one each.
  All Windows branch refs were preserved.
- The detached `wt-v2gaps` worktree showed 395 tracked deletions.
  The detached playtest-kit worktree has a unique tip and ignored
  `.claude/` files. Both remain available, along with the older
  `nosblox-lx3` worktree and the clean test worktree.

## Mac host

- Audited the active launcher and both obsolete wrapper backups. The active
  wrapper now passes the checkout's single `target/` directory for both
  binaries and calls the canonical `apps/desktop/scripts/start-macos.sh`.
  Shell syntax checks passed. The signed `dev.nosblox.desktop` app passed
  read-only signature verification.
- Moved 26 old build, test and launch logs and two wrapper backups to
  `~/.Trash/nosblox-hygiene-2026-12-04` for recovery. None was open during the
  audit. Removed three empty check directories and an empty WebKit cache tree
  under Mac TMPDIR.
- Looked for `disclaim-exp` under `~/dev` and found no matching path.

## Trackers and rules

- Moved entries before the lifecycle review to the [MODLOG archive](modlog-through-2026-11-30.md)
  and 102 closed or superseded rows to the [backlog archive](backlog-through-2026-12-04.md).
  Kept 24 open criteria, including HX6 session recovery. All previous rows and
  MODLOG sections are accounted for.
- Trimmed the project rules and moved the previous approvals to the
  [dated record](approvals-through-2026-12-04.md). The sibling
  `ai-game-modding-guides` checkout was absent on this Mac.

## Mac verification

The first full gate passed workspace tests, formatting and Clippy. Five desktop
fixtures expected the CLI in `target/debug/` and failed with the build in the
nested Tauri directory. The existing build directory was moved to `target/`.
All five fixtures then passed. Cargo had embedded the old absolute CLI path in
workspace integration tests, so the CLI package artifacts were rebuilt in the
new location before rerunning the gate. The front-end build, lint and 1,580
front-end tests passed independently.

A later run hit `AddrInUse` while the SDK started a loopback relay in
`signal_private.rs`. The test fixture now binds its counting proxy first and
gives the SDK a fresh relay on a bind collision up to 16 attempts. Other errors
still fail immediately. The tests keep the same traffic assertions. All 12
tests in that suite passed on their own before the full rerun.

The full Mac gate passed with `CARGO_TARGET_DIR="$PWD/target" bash scripts/check.sh`
on Rust 1.95.0. Workspace and desktop formatting and Clippy passed. Workspace
fixtures reported 1,459 passed and 12 ignored. Desktop fixtures reported
217 passed and one ignored. Front-end types, lint and all 1,580 tests passed.
The wrapper and launcher scripts passed syntax checks, both binaries were
present in the shared target directory and the installed app signature
verified. This phase's Mac evidence covers builds and automated checks.
The full Mac gate and the installed signature also passed after the Windows
fixture correction at `f937453`.

## Windows verification

Reached PC 1 directly over SSH and used its existing interactive, limited
coordinator task for the actual checks. The runner verified medium integrity
and a non-administrator token. The clean test worktree was fast-forwarded
using only the new local commit objects. Its frontend checks reused the
existing dependencies with the same lockfile through a temporary junction.

The first Windows run passed 1,562 workspace tests, with 15 ignored. Four
desktop fixtures failed when the shared build directory exposed Tauri's
placeholder `msvcrt.lib` to the standalone core seeder. A direct link probe
confirmed the collision. Commit `f937453` excludes the app's build output
from that fixture's library search. All four fixtures then passed.

The full unelevated Windows `scripts/check.sh` passed at `f937453` using Git
Bash, the installed Visual C++ environment and the worktree's root `target/`.
Workspace fixtures reported 1,562 passed and 15 ignored. Desktop fixtures
reported 246 passed and one ignored. Formatting, Clippy, frontend types, lint
and tests passed. The before and after firewall scans passed with two enabled
inbound Allow rules, the stable BO2Rust binary present and zero watched rule
changes. The temporary dependency junction and runner scratch were removed.

Phase 1 stops here. The original Windows checkout still has its 12 merge
conflicts. The clean test worktree is verified at `f937453`. A1–A13 and SD15
remain the Phase 3 live acceptance work.

## History and decisions

`1ec9e70` is reachable from Mac `main` and no Mac remote-tracking branch.
The addresses from that commit are absent from the current and archived
trackers. Redacted four historical public relay references from the moved
MODLOG entries and one from the active backlog. The original Git history was
left intact and no push was made. Any history cleanup and any push require
Emma's separate direction. The six unmerged branches above remain available
for her decision.
