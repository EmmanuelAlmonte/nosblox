# ADR 0004: Durable deployment and exact restore

Status: fixture implementation; live gate pending. Date: 2026-10-05.
Work Mode: high_risk. Independent evaluation budget: two passes maximum.

The plan lists every write, overwrite, created directory and external state. It
records a whole-tree relative path/size/mtime listing and each touched pre-image
hash before any game write. A full pre-install hash baseline is explicit opt-in.
Cache/post-images are durable before the first ledger commit. All overwritten
pre-images become durable before applying starts.

A ledger records planned/applying/deployed/restoring/restored state, direction,
sequence, baseline, original bytes' hashes, post-image hashes and exact temporary
ownership. Use exclusive temporary files, fsync and atomic rename. Windows uses
MoveFileExW write-through for managed metadata. Game-image commits use guarded
SetFileInformationByHandle(FileRenameInfoEx), absolute same-directory targets,
source fsync and destination identity/hash checks on every bounded retry.
The original handle denies ordinary writers throughout that commit. No unchecked
replacement retry overwrites an edit made while a sharing violation was pending.
On Unix, fsync the parent directory after replacement. A committed rename is
visible; recovery compares current hashes rather than assuming failed calls
left no writes.

Write intent is durable before each mutation. Known temporary names allow
repair of an interrupted write. Replaying a deployed image is idempotent. Restore
reverses the ledger, recreates original bytes and mtime/readonly state, removes
only declared transaction additions, then verifies tree membership and touched
pre-image hashes. Unowned byte changes or nonempty added directories are preserved
and reported. This baseline does not assert preservation of inode identity or
all filesystem ACL/alternate-stream metadata.

The operation lock prevents concurrent writers within a data root. A canonical
installation mutex and a retained .nosblox-owner.json record coordinate across
different data roots. The marker is an explicitly displayed internal game write;
its original absence is recorded in the baseline. It is removed only after
verified restoration. Staging ownership uses journaled in-flight state and actual
file identity; a terminal plan's temporary filename does not authorize deletion.
Before replay writes, missing backups may be rebuilt only from matching original
bytes. Confirmation is bound to the transaction id rechecked under the lock.

The original immutable Plan is saved as transaction intent.json before the first
ledger commit. Repair/uninstall compare it before mutation, and the claimed game
owner also binds the Plan SHA-256. Baseline/pre-image membership and metadata must
agree. Edited write, baseline or cleanup entries cannot erase untouched files and
then rely on late verification to notice. These local records are not signatures
or protection against code that controls every same-user file; conflicting or
missing intent/ownership fails closed.

Active Windows session checks are a separate safety boundary. A named Job vanished when its last
user-mode handle closed while descendants still ran in fixtures. Thus name absence
from a Running/Prepared record is SESSION_UNVERIFIED, never proof of safety.
A temporary hidden per-session keeper opens the Job before loader resume, retains
its lifetime, observes whole-Job completion and takes over log/report writing only
after the original supervisor exits. No permanent service or system setting is
installed. CLI exit never sets kill-on-job-close or kills a game by name.

The hidden CLI command is __session-keeper. One ephemeral keeper per session exits
when the whole Job is empty. It never kills anything. Hidden self-spawning can
trigger antivirus heuristics; this is disclosed, not handled by changing system
settings or disabling antivirus.

Lost Job records are fail-closed unless evidence proves closure. A later
Kernel-General startup event (event 12, UTC StartTime and full XML digest) proves
a reboot after session start and records automatic recovery. Same-boot loss
requires a complete full-image process inventory under the canonical game root,
followed by explicit user confirmation and a fresh inventory. Root processes
block recovery and are named. Inaccessible/protected processes make inventory
incomplete, so confirmation cannot bypass it; a reboot may be required.
Recovery never terminates a process. Inspection alone never updates a record.

Before install, repair or uninstall writes, fresh Steam discovery must identify
the canonical root as Skyrim app 489830 and the ledger as skycraft/skyrim-se with
SkyrimSE.exe. Ledger data cannot choose discovery roots. Paths and mutation
targets must be absolute; tests reject cwd-relative writes. The owner marker is
excluded only while restoring, removed after verified restore, and the final
marker-free tree is verified again by fixtures.

Fault hooks exist only in the test harness path; abrupt child-process exits exercise
each recorded install and restore step. A crash before the first restore-intent
commit may correctly remain deployed. Repair must converge to deployed or restored;
no claim is based on which side of an uncommitted intent the caller hoped to reach.

verify --full requires a recorded --full-baseline. Without it, return an explicit
unavailable error rather than pretend current whole-tree hashing proves the old
tree unchanged. LocalAppData/SkyCraft is external account/world state and is
preserved by default; deletion requires a separate explicit opt-in and confirmation.
