//! Byte-exact copy-and-ledger deployment. No archive writes directly into a game.
use crate::{Error, Result, catalog::Registry, util};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, FileTimes, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The closed set with an implemented managed passthrough adapter. A catalog
/// listing alone cannot select this path. This is not installation or launch
/// authorization; callers still apply consent, receipts, and integrity checks.
pub fn require_managed_passthrough_package(id: &str) -> Result<()> {
    if id != "skycraft" {
        return Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            "Milestone 1 executes only skycraft; ports validate only",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Planned,
    Applying,
    Deployed,
    Restoring,
    Restored,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeEntry {
    pub path: String,
    pub directory: bool,
    pub size: u64,
    pub modified_ns: u128,
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reparse_point: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteEntry {
    pub path: String,
    pub size: u64,
    pub post_sha256: String,
    pub pre_sha256: Option<String>,
    pub pre_modified_ns: Option<u128>,
    pub pre_readonly: bool,
    pub temp_path: String,
}
/// A file a component needs that was already in the game folder, with the exact
/// pinned bytes, before the transaction: verified present and never owned. No
/// write, backup, rollback, uninstall or repair touches it; launch and verify
/// still check its hash.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PresentEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub component: String,
}
/// Planning input for a [`PresentEntry`]: the game-relative path, the pinned
/// member hash it must already have and the component that needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentRequirement {
    pub path: String,
    pub sha256: String,
    pub component: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema_version: u32,
    pub transaction_id: String,
    pub package_id: String,
    pub package_version: String,
    pub game_id: String,
    pub game_root: PathBuf,
    pub game_executable: String,
    pub game_sha256: String,
    pub baseline: Vec<TreeEntry>,
    pub writes: Vec<WriteEntry>,
    pub created_directories: Vec<String>,
    pub external_state: Vec<String>,
    pub full_baseline: bool,
    #[serde(default)]
    pub source_artifacts: Vec<crate::catalog::Artifact>,
    #[serde(default)]
    pub native_sources: BTreeMap<String, String>,
    /// Verified-present-not-owned files. Omitted when empty, so plans and ledgers
    /// written before this field serialize, digest and claim ownership unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_present: Vec<PresentEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction_started_ns: Option<u128>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AdditionKind {
    File,
    #[serde(rename = "dir")]
    Directory,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameAddition {
    pub path: String,
    pub kind: AdditionKind,
    pub size: u64,
    pub modified_ns: u128,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ns: Option<u128>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<util::FileIdentity>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reparse_point: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_reason: Option<String>,
    /// A durable safety refusal must survive repair; do not repin and erase a
    /// replacement/edit on a subsequent attempt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removal_refused: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdditionRemoval {
    pub entry: GameAddition,
    pub sha256: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub schema_version: u32,
    pub state: State,
    pub direction: String,
    pub sequence: u64,
    pub last_step: String,
    pub plan: Plan,
    pub owner_identity: Option<util::FileIdentity>,
    pub owner_ready: bool,
    pub owner_release_started: bool,
    pub owner_creation_started: bool,
    pub pending_temp: Option<PendingTemp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unowned_additions: Vec<GameAddition>,
    /// Owned containers cannot be removed while they contain preserved unowned data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retained_owned_directories: Vec<GameAddition>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_additions_recorded: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_game_additions: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_game_addition_removal: Option<AdditionRemoval>,
}
impl Ledger {
    pub fn game_additions_message(&self) -> Option<&'static str> {
        (!self.unowned_additions.is_empty() || !self.retained_owned_directories.is_empty())
            .then_some(GAME_ADDITIONS_MESSAGE)
    }
}
pub const GAME_ADDITIONS_MESSAGE: &str =
    "Skyrim created these while you played; nosblox kept them.";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingTemp {
    pub index: usize,
    pub pre: bool,
    pub identity: Option<util::FileIdentity>,
}
pub const OWNER_MARKER: &str = ".nosblox-owner.json";
#[derive(Clone, Debug, Serialize)]
pub struct Verification {
    pub state: State,
    pub baseline_files: usize,
    pub touched_paths: usize,
    pub full: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unowned_additions: Vec<GameAddition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retained_owned_directories: Vec<GameAddition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_additions_message: Option<String>,
}

fn modified_ns(metadata: &fs::Metadata) -> Result<u128> {
    Ok(metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(|e| Error::new("TIMESTAMP", e.to_string()))?
        .as_nanos())
}
pub fn snapshot(root: &Path, full: bool) -> Result<Vec<TreeEntry>> {
    snapshot_inner(root, full, false)
}
fn restore_snapshot(root: &Path) -> Result<Vec<TreeEntry>> {
    snapshot_inner(root, false, true)
}
fn snapshot_inner(root: &Path, full: bool, preserve_links: bool) -> Result<Vec<TreeEntry>> {
    util::reject_link(root)?;
    let mut pending = vec![(root.to_path_buf(), String::new())];
    let mut entries = Vec::new();
    while let Some((directory, relative)) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| {
                Error::new(
                    "PATH_ESCAPE",
                    "Non-UTF8 game path cannot be recorded safely",
                )
            })?;
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            util::validate_rel(&path)?;
            let metadata = fs::symlink_metadata(entry.path())?;
            let reparse_point = is_reparse(&metadata);
            if !preserve_links {
                util::reject_link(&entry.path())?;
            }
            if !reparse_point && !metadata.is_file() && !metadata.is_dir() {
                return Err(Error::new("UNSAFE_FILE", "Special file in game tree"));
            }
            let directory = is_directory(&metadata);
            entries.push(TreeEntry {
                path: path.clone(),
                directory,
                size: if directory { 0 } else { metadata.len() },
                modified_ns: modified_ns(&metadata)?,
                sha256: if full && !directory && !reparse_point {
                    Some(util::sha256_file(&entry.path())?)
                } else {
                    None
                },
                reparse_point,
            });
            if entries.len() > 200_000 {
                return Err(Error::new("TREE_LIMIT", "Game tree exceeds 200000 entries"));
            }
            if directory && !reparse_point {
                pending.push((entry.path(), path));
            }
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut folded = BTreeSet::new();
    if entries
        .iter()
        .any(|e| !folded.insert(e.path.to_ascii_lowercase()))
    {
        return Err(Error::new("PATH_ESCAPE", "Case-colliding game entries"));
    }
    Ok(entries)
}
fn file_hash(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(info) => {
            if !info.is_file() {
                return Err(Error::new(
                    "UNSAFE_FILE",
                    "Expected regular file, not directory",
                ));
            }
            util::reject_link(path)?;
            Ok(Some(util::sha256_file(path)?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn is_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}
fn is_directory(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x10 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_dir()
    }
}
fn created_ns(metadata: &fs::Metadata) -> Option<u128> {
    metadata
        .created()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|time| time.as_nanos())
}
// Resolve every parent without following a link. The final entry may itself be a
// reparse point: inventory records that entry only and never follows its target.
fn addition_path(root: &Path, relative: &str) -> Result<PathBuf> {
    util::validate_rel(relative)?;
    if let Some((parent, name)) = relative.rsplit_once('/') {
        Ok(util::safe_join(root, parent)?.join(name))
    } else {
        util::reject_link(root)?;
        Ok(root.join(relative))
    }
}
fn addition_handle(path: &Path, delete: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // BACKUP_SEMANTICS | OPEN_REPARSE_POINT; deny writers and replacements.
        options
            .access_mode(0x8000_0000 | if delete { 0x0001_0000 } else { 0 })
            .share_mode(1)
            .custom_flags(0x0200_0000 | 0x0020_0000);
    }
    #[cfg(not(windows))]
    let _ = delete;
    Ok(options.open(path)?)
}
fn game_addition(root: &Path, relative: &str) -> Result<GameAddition> {
    let path = addition_path(root, relative)?;
    let metadata = fs::symlink_metadata(&path)?;
    let directory = is_directory(&metadata);
    let reparse_point = is_reparse(&metadata);
    let identity = if reparse_point {
        None
    } else {
        addition_handle(&path, false)
            .and_then(|file| util::file_identity(&file))
            .ok()
    };
    Ok(GameAddition {
        path: relative.into(),
        kind: if directory {
            AdditionKind::Directory
        } else {
            AdditionKind::File
        },
        size: if directory { 0 } else { metadata.len() },
        modified_ns: modified_ns(&metadata)?,
        created_ns: created_ns(&metadata),
        identity,
        reparse_point,
        kept_reason: None,
        removal_refused: false,
    })
}
fn addition_matches(addition: &GameAddition, entry: &TreeEntry) -> bool {
    addition.kind
        == if entry.directory {
            AdditionKind::Directory
        } else {
            AdditionKind::File
        }
        && addition.reparse_point == entry.reparse_point
        && addition.size == entry.size
        && (entry.directory || addition.modified_ns == entry.modified_ns)
}
fn removal_ineligible(entry: &GameAddition, start: Option<u128>) -> Option<String> {
    if entry.removal_refused {
        return Some("A previous safe removal check refused this entry".into());
    }
    if entry.reparse_point {
        return Some("Reparse point, junction or symlink; never removed".into());
    }
    let Some(start) = start else {
        return Some("Install transaction start is unavailable in this older ledger".into());
    };
    let Some(created) = entry.created_ns else {
        return Some("Creation time is unavailable".into());
    };
    if created < start || entry.modified_ns < start {
        return Some("Creation time or mtime predates the install transaction".into());
    }
    if entry.kind == AdditionKind::File && entry.size > 1024 * 1024 {
        return Some("File exceeds 1 MiB".into());
    }
    if entry.identity.is_none() {
        return Some("File identity is unavailable".into());
    }
    None
}
fn same_addition_handle(entry: &GameAddition, file: &File) -> Result<bool> {
    let metadata = file.metadata()?;
    Ok(!is_reparse(&metadata)
        && entry.identity.as_ref() == Some(&util::file_identity(file)?)
        && created_ns(&metadata) == entry.created_ns
        && is_directory(&metadata) == (entry.kind == AdditionKind::Directory)
        && (entry.kind == AdditionKind::Directory
            || (metadata.is_file()
                && metadata.len() == entry.size
                && modified_ns(&metadata)? == entry.modified_ns)))
}
fn addition_hash(file: &mut File) -> Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err(Error::new(
            "ADDITION_CHANGED",
            "Game addition grew beyond 1 MiB",
        ));
    }
    Ok(util::sha256(&bytes))
}
fn guarded_remove_addition(root: &Path, pending: &AdditionRemoval) -> Result<Option<String>> {
    let path = addition_path(root, &pending.entry.path)?;
    let mut file = match addition_handle(&path, true) {
        Ok(file) => file,
        Err(error) => return Ok(Some(format!("Cannot open for safe removal: {error}"))),
    };
    if !same_addition_handle(&pending.entry, &file)?
        || (pending.entry.kind == AdditionKind::File
            && Some(addition_hash(&mut file)?) != pending.sha256)
    {
        return Ok(Some("Entry changed after removal intent; kept".into()));
    }
    // A parent which acquired a new child must stay. remove_dir/disposition also
    // refuses nonempty directories if one appears after this check.
    if pending.entry.kind == AdditionKind::Directory && fs::read_dir(&path)?.next().is_some() {
        return Ok(Some("Directory contains kept items".into()));
    }
    util::safe_join(root, &pending.entry.path)?;
    #[cfg(windows)]
    let result = {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::{BOOLEAN, HANDLE},
            Storage::FileSystem::{
                FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
            },
        };
        let info = FILE_DISPOSITION_INFO {
            DeleteFile: BOOLEAN(1),
        };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&info as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|error| error.to_string())
    };
    #[cfg(not(windows))]
    let result = if pending.entry.kind == AdditionKind::Directory {
        fs::remove_dir(&path)
    } else {
        fs::remove_file(&path)
    }
    .map_err(|error| error.to_string());
    drop(file);
    Ok(result
        .err()
        .map(|error| format!("Removal refused; kept: {error}")))
}
pub struct PlanRequest<'a> {
    pub package_id: &'a str,
    pub package_version: &'a str,
    pub game_id: &'a str,
    pub root: &'a Path,
    pub game_executable: &'a str,
    pub external_state: Vec<String>,
    pub full_baseline: bool,
}
pub fn plan(request: PlanRequest<'_>, changes: &[Change]) -> Result<Plan> {
    plan_with_present(request, changes, &[])
}
/// Plans `changes` and records `present` files as verified present and not owned.
/// Each one must already exist as a regular file with exactly its pinned hash and
/// must not also be written by this plan.
pub fn plan_with_present(
    request: PlanRequest<'_>,
    changes: &[Change],
    present: &[PresentRequirement],
) -> Result<Plan> {
    let PlanRequest {
        package_id,
        package_version,
        game_id,
        root,
        game_executable,
        external_state,
        full_baseline,
    } = request;
    if !root.is_absolute() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Installation root must be absolute; cwd is never a game root",
        ));
    }
    Registry::bundled()?.admit(game_id)?;
    util::validate_rel(package_id)?;
    if package_id.contains('/') || changes.is_empty() || changes.len() > 16384 {
        return Err(Error::new(
            "INVALID_PLAN",
            "Invalid package identity or write count",
        ));
    }
    let root = root.canonicalize()?;
    util::reject_link(&root)?;
    if root.join(OWNER_MARKER).exists() {
        return Err(Error::new(
            "INSTALLATION_MANAGED",
            "This installation already has a nosblox owner; restore using its original data directory first",
        ));
    }
    let game_path = util::safe_join(&root, game_executable)?;
    let game_sha256 = util::sha256_file(&game_path)?;
    let transaction_started_ns = Some(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| Error::new("TIMESTAMP", e.to_string()))?
            .as_nanos(),
    );
    let baseline = snapshot(&root, full_baseline)?;
    let baseline_paths: BTreeMap<_, _> = baseline.iter().map(|e| (e.path.as_str(), e)).collect();
    let transaction_id = util::unique_id();
    let mut writes = Vec::new();
    let mut folded = BTreeSet::new();
    let mut directories = BTreeSet::new();
    for (index, change) in changes.iter().enumerate() {
        util::validate_rel(&change.path)?;
        if change.path.eq_ignore_ascii_case(game_executable)
            || change.path.eq_ignore_ascii_case(OWNER_MARKER)
            || !folded.insert(change.path.to_ascii_lowercase())
            || change.bytes.len() > 128 * 1024 * 1024
        {
            return Err(Error::new(
                "INVALID_PLAN",
                "Duplicate/oversized write or attempted game executable replacement",
            ));
        }
        let path = util::safe_join(&root, &change.path)?;
        let original = file_hash(&path)?;
        let info = if original.is_some() {
            Some(fs::metadata(&path)?)
        } else {
            None
        };
        let parent = change
            .path
            .rsplit_once('/')
            .map(|(parent, _)| parent)
            .unwrap_or("");
        let mut prefix = String::new();
        for part in parent.split('/').filter(|s| !s.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(entry) = baseline_paths.get(prefix.as_str()) {
                if !entry.directory {
                    return Err(Error::new("INVALID_PLAN", "A destination parent is a file"));
                }
            } else {
                directories.insert(prefix.clone());
            }
        }
        let temporary = format!(".nosblox-{transaction_id}-{index}.tmp");
        let temp_path = if parent.is_empty() {
            temporary
        } else {
            format!("{parent}/{temporary}")
        };
        if fs::symlink_metadata(root.join(&temp_path)).is_ok() {
            return Err(Error::new(
                "OWNERSHIP",
                "Transaction temporary already exists",
            ));
        }
        writes.push(WriteEntry {
            path: change.path.clone(),
            size: change.bytes.len() as u64,
            post_sha256: util::sha256(&change.bytes),
            pre_sha256: original,
            pre_modified_ns: info.as_ref().map(modified_ns).transpose()?,
            pre_readonly: info.as_ref().is_some_and(|m| m.permissions().readonly()),
            temp_path,
        });
    }
    let mut created_directories: Vec<_> = directories.into_iter().collect();
    created_directories.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then(a.cmp(b))
    });
    let folded_baseline: BTreeMap<_, _> = baseline
        .iter()
        .map(|e| (e.path.to_ascii_lowercase(), e))
        .collect();
    let mut verified_present = Vec::new();
    for requirement in present {
        util::validate_rel(&requirement.path)?;
        util::validate_rel(&requirement.component)?;
        if requirement.path.eq_ignore_ascii_case(game_executable)
            || requirement.path.eq_ignore_ascii_case(OWNER_MARKER)
            || requirement.component.contains('/')
            || !util::valid_hash(&requirement.sha256)
            || !folded.insert(requirement.path.to_ascii_lowercase())
        {
            return Err(Error::new(
                "INVALID_PLAN",
                "A kept-in-place file is invalid, duplicated or also written by this plan",
            ));
        }
        let entry = folded_baseline
            .get(&requirement.path.to_ascii_lowercase())
            .filter(|entry| !entry.directory)
            .ok_or_else(|| {
                Error::new(
                    "PLAN_DRIFT",
                    format!(
                        "{} disappeared while planning; plan again",
                        requirement.path
                    ),
                )
            })?;
        let path = util::safe_join(&root, &requirement.path)?;
        let size = fs::symlink_metadata(&path)?.len();
        if file_hash(&path)?.as_deref() != Some(requirement.sha256.as_str())
            || size != entry.size
            || entry
                .sha256
                .as_ref()
                .is_some_and(|hash| *hash != requirement.sha256)
        {
            return Err(Error::new(
                "PLAN_DRIFT",
                format!("{} changed while planning; plan again", requirement.path),
            ));
        }
        verified_present.push(PresentEntry {
            path: requirement.path.clone(),
            size,
            sha256: requirement.sha256.clone(),
            component: requirement.component.clone(),
        });
    }
    Ok(Plan {
        schema_version: 1,
        transaction_id,
        package_id: package_id.to_owned(),
        package_version: package_version.to_owned(),
        game_id: game_id.to_owned(),
        game_root: root,
        game_executable: game_executable.to_owned(),
        game_sha256,
        baseline,
        writes,
        created_directories,
        external_state,
        full_baseline,
        source_artifacts: vec![],
        native_sources: BTreeMap::new(),
        verified_present,
        transaction_started_ns,
    })
}
/// One planned file, written or kept in place.
pub struct PlanFile<'a> {
    pub path: &'a str,
    pub size: u64,
    pub sha256: &'a str,
    pub write: Option<usize>,
}
pub fn plan_files(plan: &Plan) -> impl Iterator<Item = PlanFile<'_>> {
    plan.writes
        .iter()
        .enumerate()
        .map(|(index, w)| PlanFile {
            path: &w.path,
            size: w.size,
            sha256: &w.post_sha256,
            write: Some(index),
        })
        .chain(plan.verified_present.iter().map(|p| PlanFile {
            path: &p.path,
            size: p.size,
            sha256: &p.sha256,
            write: None,
        }))
}
pub fn pinned_empty(file: &PlanFile<'_>) -> bool {
    file.size == 0 && file.sha256 == util::sha256(&[])
}
pub fn file_artifact(plan: &Plan, file: &PlanFile<'_>) -> crate::trust::NativeArtifact {
    crate::trust::NativeArtifact {
        name: file.path.into(),
        size: file.size,
        sha256: file.sha256.into(),
        source: plan
            .native_sources
            .get(file.path)
            .cloned()
            .unwrap_or_else(|| crate::trust::LOCAL_FIXTURE_SOURCE.into()),
    }
}
/// Pre-TV6 floor for launch, status and Deployed repair.
/// Fresh install and interrupted forward repair use `approval::set` instead.
pub fn native_artifacts(plan: &Plan) -> Result<Vec<crate::trust::NativeArtifact>> {
    let mut artifacts = Vec::new();
    for input in &plan.source_artifacts {
        if matches!(input.id.as_str(), "skycraft" | "skse64") {
            artifacts.push(crate::trust::NativeArtifact {
                name: input.filename.clone(),
                size: input.size.resolved()?,
                sha256: input.sha256.clone(),
                source: input.source_url.clone(),
            });
        }
    }
    // Kept-in-place native files run exactly like deployed ones (the loader is
    // launched), so they need the same explicit local hash approval.
    let files = plan
        .writes
        .iter()
        .map(|w| (&w.path, w.size, &w.post_sha256))
        .chain(
            plan.verified_present
                .iter()
                .map(|p| (&p.path, p.size, &p.sha256)),
        );
    for (path, size, sha256) in files {
        if crate::approval::legacy_native_name(path) {
            artifacts.push(crate::trust::NativeArtifact {
                name: path.clone(),
                size,
                sha256: sha256.clone(),
                source: plan
                    .native_sources
                    .get(path)
                    .cloned()
                    .unwrap_or_else(|| crate::trust::LOCAL_FIXTURE_SOURCE.into()),
            });
        }
    }
    Ok(artifacts)
}
/// Plain remedy for a kept-in-place file that no longer has its verified bytes.
pub fn present_drift_message(entry: &PresentEntry) -> String {
    format!(
        "{} was already in your game folder before this install, so nosblox never installed, changed or owned it. It no longer matches the verified {} file. Put the verified file back, or uninstall and install again so nosblox can set it up.",
        entry.path, entry.component
    )
}

pub struct Engine {
    pub data_dir: PathBuf,
    steam_roots: Vec<PathBuf>,
}
pub struct OperationGuard {
    _file: File,
}
impl Engine {
    pub fn new(data_dir: &Path) -> Result<Self> {
        Self::with_steam_roots(data_dir, crate::detect::default_steam_roots())
    }
    pub fn with_steam_roots(data_dir: &Path, steam_roots: Vec<PathBuf>) -> Result<Self> {
        if !data_dir.is_absolute() {
            return Err(Error::new("DATA_DIR", "Use an absolute data directory"));
        }
        fs::create_dir_all(data_dir)?;
        util::reject_link(data_dir)?;
        Ok(Self {
            data_dir: data_dir.canonicalize()?,
            steam_roots,
        })
    }
    pub fn steam_roots(&self) -> &[PathBuf] {
        &self.steam_roots
    }
    pub fn check_execution_approval(&self, plan: &Plan) -> Result<()> {
        self.check_blocklist(plan)?;
        let store = crate::trust::TrustStore::new(&self.data_dir)?;
        store.check_artifacts(&native_artifacts(plan)?)
    }
    /// Content gate: held post-images for install; durable post-images for replay.
    /// No stored report and no fallback to the deployed copy of a written file.
    fn content_gate(
        &self,
        plan: &Plan,
        held: Option<&[Change]>,
        memo: &mut crate::approval::Memo,
    ) -> Result<()> {
        self.check_blocklist(plan)?;
        for file in plan_files(plan) {
            let bytes = if let Some(index) = file.write {
                match held {
                    Some(changes) => changes
                        .get(index)
                        .filter(|c| c.path == file.path)
                        .map(|c| c.bytes.clone()),
                    None => match crate::reports::read_pinned(
                        &self.data_dir,
                        &format!("transactions/{}/post-{index}", plan.transaction_id),
                        file.sha256,
                        crate::components::MAX_FILE_BYTES,
                    ) {
                        crate::reports::PinnedRead::Bytes(bytes) => Some(bytes),
                        _ => None,
                    },
                }
            } else {
                match crate::reports::read_pinned(
                    &plan.game_root,
                    file.path,
                    file.sha256,
                    crate::components::MAX_FILE_BYTES,
                ) {
                    crate::reports::PinnedRead::Bytes(bytes) => Some(bytes),
                    _ => None,
                }
            };
            if let Some(bytes) = bytes {
                if bytes.len() as u64 != file.size || util::sha256(&bytes) != file.sha256 {
                    return Err(Error::new(
                        "INVALID_PLAN",
                        "Changed post-image differs from displayed plan",
                    ));
                }
                memo.analyze(&bytes, &crate::inspect::Limits::default());
            }
        }
        crate::approval::require(&self.data_dir, plan, memo)
    }
    pub fn check_blocklist(&self, plan: &Plan) -> Result<()> {
        let store = crate::trust::TrustStore::new(&self.data_dir)?;
        let hashes: Vec<_> = plan
            .source_artifacts
            .iter()
            .map(|a| a.sha256.clone())
            .chain(plan.writes.iter().map(|w| w.post_sha256.clone()))
            .chain(plan.verified_present.iter().map(|p| p.sha256.clone()))
            .chain(std::iter::once(plan.game_sha256.clone()))
            .collect();
        store.check_hashes(&hashes)
    }
    pub fn require_installation_authority(&self, ledger: &Ledger) -> Result<()> {
        self.detect_installation_authority(ledger)?;
        self.check_plan_intent(ledger)
    }
    fn check_plan_intent(&self, ledger: &Ledger) -> Result<()> {
        util::validate_rel(&ledger.plan.transaction_id)?;
        if ledger.plan.transaction_id.contains('/') {
            return Err(Error::new("JOURNAL_CORRUPT", "Invalid transaction id"));
        }
        let path = util::safe_join(
            &self.data_dir,
            &format!("transactions/{}/intent.json", ledger.plan.transaction_id),
        )?;
        let original: Plan = util::read_json(&path).map_err(|e| {
            Error::new(
                "JOURNAL_AUTHORITY",
                format!(
                    "Original transaction intent unavailable: {e}; preserve the game and backups"
                ),
            )
        })?;
        if util::sha256(&serde_json::to_vec(&original)?)
            != util::sha256(&serde_json::to_vec(&ledger.plan)?)
        {
            return Err(Error::new(
                "JOURNAL_AUTHORITY",
                "Ledger plan differs from the original transaction intent; no mutation allowed",
            ));
        }
        Ok(())
    }
    fn detect_installation_authority(&self, ledger: &Ledger) -> Result<()> {
        if ledger.plan.package_id != "skycraft"
            || ledger.plan.game_id != "skyrim-se"
            || ledger.plan.game_executable != "SkyrimSE.exe"
        {
            return Err(Error::new(
                "INSTALLATION_AUTHORITY",
                "Ledger package/game/executable does not match the supported SkyCraft contract; no game writes allowed",
            ));
        }
        let game = Registry::bundled()?;
        let expected = game
            .game(&ledger.plan.game_id)?
            .steam_app_id
            .ok_or_else(|| {
                Error::new(
                    "INSTALLATION_AUTHORITY",
                    "Game has no supported detection source",
                )
            })?
            .to_string();
        let detected = crate::detect::discover_steam(&self.steam_roots)?;
        let canonical = ledger.plan.game_root.canonicalize()?;
        if detected.installations.iter().any(|copy| {
            copy.app_id == expected
                && copy
                    .install_path
                    .canonicalize()
                    .is_ok_and(|path| path == canonical)
        }) {
            return Ok(());
        }
        let message = "Ledger game root is not a currently detected installation of this package's game; no game or ledger mutation allowed";
        if !executable_absent(ledger) {
            return Err(Error::new("INSTALLATION_AUTHORITY", message));
        }
        Err(Error::new(
            "INSTALLATION_AUTHORITY",
            format!(
                "{message}. {} is missing from the game folder. {GAME_MISSING_REMEDY}",
                ledger.plan.game_executable
            ),
        ))
    }
    pub fn lock(&self) -> Result<OperationGuard> {
        let path = self.data_dir.join("operation.lock");
        if path.exists() {
            util::reject_link(&path)?;
        }
        Self::lock_file(&path, true)
    }
    fn lock_file(path: &Path, create: bool) -> Result<OperationGuard> {
        let file = OpenOptions::new()
            .create(create)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        file.try_lock().map_err(|e| {
            Error::new(
                "BUSY",
                format!("Another nosblox operation owns this data directory: {e}"),
            )
        })?;
        Ok(OperationGuard { _file: file })
    }
    fn ledger_path(&self, id: &str) -> Result<PathBuf> {
        util::validate_rel(id)?;
        if id.contains('/') {
            return Err(Error::new("INVALID_PLAN", "Invalid deployment id"));
        }
        Ok(self.data_dir.join("ledgers").join(format!("{id}.json")))
    }
    fn transaction_dir(&self, ledger: &Ledger) -> Result<PathBuf> {
        util::validate_rel(&ledger.plan.transaction_id)?;
        if ledger.plan.transaction_id.contains('/') {
            return Err(Error::new("JOURNAL_CORRUPT", "Invalid transaction id"));
        }
        let root = self.data_dir.join("transactions");
        fs::create_dir_all(&root)?;
        util::safe_join(&root, &ledger.plan.transaction_id)
    }
    fn validate_ledger(&self, ledger: &Ledger) -> Result<()> {
        self.validate_ledger_inner(ledger, true)
    }
    fn validate_ledger_inner(&self, ledger: &Ledger, check_game_paths: bool) -> Result<()> {
        if ledger.schema_version != 1
            || ledger.plan.schema_version != 1
            || !matches!(ledger.direction.as_str(), "deploy" | "restore")
            || ledger.plan.writes.is_empty()
        {
            return Err(Error::new(
                "JOURNAL_CORRUPT",
                "Invalid ledger identity/state",
            ));
        }
        Registry::bundled()?.admit(&ledger.plan.game_id)?;
        if ledger
            .pending_temp
            .as_ref()
            .is_some_and(|p| p.index >= ledger.plan.writes.len())
        {
            return Err(Error::new(
                "JOURNAL_CORRUPT",
                "Staging ownership references an unknown write",
            ));
        }
        if ledger.owner_ready && ledger.owner_identity.is_none() {
            return Err(Error::new(
                "JOURNAL_CORRUPT",
                "Ready installation owner lacks file identity",
            ));
        }
        if check_game_paths {
            let canonical_root = ledger.plan.game_root.canonicalize().map_err(|error| {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Error::from(error);
                }
                // RV2: say what is gone and what helps. A restored package is already
                // removed, so it gets no "remove the package" step.
                let remedy = match ledger.state {
                    State::Restored => GAME_FOLDER_RESTORED_REMEDY,
                    _ => GAME_FOLDER_REMEDY,
                };
                Error::new(
                    "GAME_FOLDER_MISSING",
                    format!(
                        "The game folder recorded for {} is not there: {}. {remedy}",
                        ledger.plan.package_id,
                        ledger.plan.game_root.display()
                    ),
                )
            })?;
            if canonical_root != ledger.plan.game_root
                || self.data_dir.starts_with(&ledger.plan.game_root)
                || ledger.plan.game_root.starts_with(&self.data_dir)
            {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Managed data and game roots must be separate canonical trees",
                ));
            }
            util::reject_link(&ledger.plan.game_root)?;
        }
        util::validate_rel(&ledger.plan.game_executable)?;
        if !util::valid_hash(&ledger.plan.game_sha256) {
            return Err(Error::new("JOURNAL_CORRUPT", "Invalid game fingerprint"));
        }
        let mut files = BTreeSet::new();
        let mut baseline = BTreeMap::new();
        for entry in &ledger.plan.baseline {
            if baseline
                .insert(entry.path.to_ascii_lowercase(), entry)
                .is_some()
                || entry.path.eq_ignore_ascii_case(OWNER_MARKER)
            {
                return Err(Error::new(
                    "JOURNAL_CORRUPT",
                    "Duplicate or internal baseline path",
                ));
            }
        }
        for (index, entry) in ledger.plan.writes.iter().enumerate() {
            util::validate_rel(&entry.path)?;
            util::validate_rel(&entry.temp_path)?;
            let parent = entry
                .path
                .rsplit_once('/')
                .map(|(p, _)| format!("{p}/"))
                .unwrap_or_default();
            if entry.temp_path
                != format!(
                    "{parent}.nosblox-{}-{index}.tmp",
                    ledger.plan.transaction_id
                )
                || !files.insert(entry.path.to_ascii_lowercase())
                || !util::valid_hash(&entry.post_sha256)
                || entry
                    .pre_sha256
                    .as_ref()
                    .is_some_and(|s| !util::valid_hash(s))
                || entry
                    .path
                    .eq_ignore_ascii_case(&ledger.plan.game_executable)
            {
                return Err(Error::new(
                    "JOURNAL_CORRUPT",
                    "Invalid write entry or temporary ownership",
                ));
            }
            if check_game_paths {
                util::safe_join(&ledger.plan.game_root, &entry.path)?;
            }
            let before = baseline.get(&entry.path.to_ascii_lowercase());
            if before.is_some_and(|b| b.directory)
                || before.is_some() != entry.pre_sha256.is_some()
                || before.map(|b| b.modified_ns) != entry.pre_modified_ns
                || before
                    .and_then(|b| b.sha256.as_ref())
                    .is_some_and(|hash| Some(hash) != entry.pre_sha256.as_ref())
                || entry.path.eq_ignore_ascii_case(OWNER_MARKER)
            {
                return Err(Error::new(
                    "JOURNAL_CORRUPT",
                    "Write pre-image does not match original baseline membership/metadata",
                ));
            }
        }
        // Kept-in-place files existed before the transaction as regular files with
        // their recorded size, are never written and are never cleanup targets. They
        // are only resolved (link-checked) when read, so a later change by the
        // player never makes the ledger unloadable for restore.
        for entry in &ledger.plan.verified_present {
            util::validate_rel(&entry.path)?;
            util::validate_rel(&entry.component)?;
            let before = baseline.get(&entry.path.to_ascii_lowercase());
            if !files.insert(entry.path.to_ascii_lowercase())
                || entry.component.contains('/')
                || !util::valid_hash(&entry.sha256)
                || entry
                    .path
                    .eq_ignore_ascii_case(&ledger.plan.game_executable)
                || entry.path.eq_ignore_ascii_case(OWNER_MARKER)
                || before.is_none_or(|b| {
                    b.directory
                        || b.size != entry.size
                        || b.sha256.as_ref().is_some_and(|hash| *hash != entry.sha256)
                })
            {
                return Err(Error::new(
                    "JOURNAL_CORRUPT",
                    "Kept-in-place entry does not match the original baseline or overlaps a write",
                ));
            }
        }
        for entry in &ledger.plan.baseline {
            util::validate_rel(&entry.path)?;
            if entry.sha256.as_ref().is_some_and(|s| !util::valid_hash(s)) {
                return Err(Error::new("JOURNAL_CORRUPT", "Invalid deep baseline hash"));
            }
        }
        for directory in &ledger.plan.created_directories {
            util::validate_rel(directory)?;
            if ledger
                .plan
                .baseline
                .iter()
                .any(|b| b.path.eq_ignore_ascii_case(directory))
            {
                return Err(Error::new(
                    "JOURNAL_CORRUPT",
                    "Cleanup directory existed in baseline",
                ));
            }
        }
        let mut additions = BTreeSet::new();
        for (entries, owned_container) in [
            (&ledger.unowned_additions, false),
            (&ledger.retained_owned_directories, true),
        ] {
            for entry in entries {
                util::validate_rel(&entry.path)?;
                let key = entry.path.to_ascii_lowercase();
                let owned_directory = ledger
                    .plan
                    .created_directories
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&entry.path));
                if !additions.insert(key.clone())
                    || baseline.contains_key(&key)
                    || entry.path.eq_ignore_ascii_case(OWNER_MARKER)
                    || ledger.plan.writes.iter().any(|w| {
                        w.path.eq_ignore_ascii_case(&entry.path)
                            || w.temp_path.eq_ignore_ascii_case(&entry.path)
                    })
                    || owned_directory != owned_container
                    || (owned_container
                        && (entry.kind != AdditionKind::Directory || entry.reparse_point))
                    || (entry.kind == AdditionKind::Directory && entry.size != 0)
                {
                    return Err(Error::new(
                        "JOURNAL_CORRUPT",
                        "Game addition overlaps baseline/ownership or has invalid kind",
                    ));
                }
            }
        }
        if additions.len() > 200_000
            || ledger
                .pending_game_addition_removal
                .as_ref()
                .is_some_and(|pending| {
                    !ledger.remove_game_additions
                        || !ledger
                            .unowned_additions
                            .iter()
                            .any(|entry| entry.path == pending.entry.path)
                        || removal_ineligible(&pending.entry, ledger.plan.transaction_started_ns)
                            .is_some()
                        || (pending.entry.kind == AdditionKind::File
                            && pending
                                .sha256
                                .as_ref()
                                .is_none_or(|hash| !util::valid_hash(hash)))
                })
        {
            return Err(Error::new(
                "JOURNAL_CORRUPT",
                "Invalid game-addition removal intent",
            ));
        }
        Ok(())
    }
    pub fn load(&self, id: &str) -> Result<Ledger> {
        let ledger: Ledger = util::read_json(&self.ledger_path(id)?)?;
        self.validate_ledger(&ledger)?;
        if ledger.plan.package_id != id {
            return Err(Error::new("JOURNAL_CORRUPT", "Deployment id mismatch"));
        }
        Ok(ledger)
    }
    /// `status` for display (RV2): a ledger whose game folder is not there at all is
    /// reported as [`StatusEntry::FolderMissing`] with its unvalidated ledger, instead
    /// of failing the whole listing. Every other load error still fails. The ledger in
    /// that entry is for display only: every mutation loads and validates it again.
    pub fn status_entries(&self) -> Result<Vec<StatusEntry>> {
        let mut result = Vec::new();
        for id in self.ledger_ids()? {
            match self.load(&id) {
                Ok(ledger) => result.push(StatusEntry::Ready(ledger)),
                Err(error) if error.code == "GAME_FOLDER_MISSING" => {
                    let ledger: Ledger = util::read_json(&self.ledger_path(&id)?)?;
                    if ledger.plan.package_id != id {
                        return Err(Error::new("JOURNAL_CORRUPT", "Deployment id mismatch"));
                    }
                    result.push(StatusEntry::FolderMissing { ledger, error });
                }
                Err(error) => return Err(error),
            }
        }
        result.sort_by(|a, b| a.ledger().plan.package_id.cmp(&b.ledger().plan.package_id));
        Ok(result)
    }
    fn ledger_ids(&self) -> Result<Vec<String>> {
        let root = self.data_dir.join("ledgers");
        if !root.exists() {
            return Ok(Vec::new());
        }
        util::reject_link(&root)?;
        let mut ids = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if entry.path().extension().is_some_and(|e| e == "json") {
                ids.push(
                    entry
                        .path()
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .ok_or_else(|| Error::new("JOURNAL_CORRUPT", "Invalid ledger filename"))?
                        .to_owned(),
                );
            }
        }
        Ok(ids)
    }
    pub fn status(&self) -> Result<Vec<Ledger>> {
        let root = self.data_dir.join("ledgers");
        if !root.exists() {
            return Ok(Vec::new());
        }
        util::reject_link(&root)?;
        let mut result = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if entry.path().extension().is_some_and(|e| e == "json") {
                let id = entry
                    .path()
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| Error::new("JOURNAL_CORRUPT", "Invalid ledger filename"))?
                    .to_owned();
                result.push(self.load(&id)?);
            }
        }
        result.sort_by(|a, b| a.plan.package_id.cmp(&b.plan.package_id));
        Ok(result)
    }
    fn save(
        &self,
        ledger: &mut Ledger,
        step: &str,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        ledger.sequence += 1;
        ledger.last_step = step.to_owned();
        hook(&format!("journal.{step}.before"))?;
        util::atomic_write(
            &self.ledger_path(&ledger.plan.package_id)?,
            &serde_json::to_vec_pretty(ledger)?,
        )?;
        hook(&format!("journal.{step}.after"))
    }
    pub fn install(&self, plan: Plan, changes: &[Change]) -> Result<Ledger> {
        self.install_with_memo(plan, changes, &mut crate::approval::Memo::default())
    }
    pub fn install_with_memo(
        &self,
        plan: Plan,
        changes: &[Change],
        memo: &mut crate::approval::Memo,
    ) -> Result<Ledger> {
        self.install_inner_memo(plan, changes, &mut |_| Ok(()), memo)
    }
    #[cfg(all(test, windows))]
    fn install_inner(
        &self,
        plan: Plan,
        changes: &[Change],
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<Ledger> {
        self.install_inner_memo(plan, changes, hook, &mut crate::approval::Memo::default())
    }
    fn install_inner_memo(
        &self,
        mut plan: Plan,
        changes: &[Change],
        hook: &mut dyn FnMut(&str) -> Result<()>,
        memo: &mut crate::approval::Memo,
    ) -> Result<Ledger> {
        let _lock = self.lock()?;
        #[cfg(windows)]
        if crate::supervisor::is_elevated()? {
            return Err(Error::new(
                "ELEVATED_REFUSED",
                "Run nosblox unelevated. Deployment never requests administrator rights.",
            ));
        }
        let _installation = util::installation_lock(&plan.game_root)?;
        if self.ledger_path(&plan.package_id)?.exists() {
            let existing = self.load(&plan.package_id)?;
            if existing.state != State::Restored {
                return Err(Error::new(
                    "ALREADY_MANAGED",
                    "Uninstall or repair existing deployment first",
                ));
            }
        }
        // Bind cleanup age to the accepted install transaction, not preview or
        // planning time. Legacy plans without a start remain conservative.
        if plan.transaction_started_ns.is_some() {
            plan.transaction_started_ns = Some(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|error| Error::new("TIMESTAMP", error.to_string()))?
                    .as_nanos(),
            );
        }
        let mut ledger = Ledger {
            schema_version: 1,
            state: State::Planned,
            direction: "deploy".into(),
            sequence: 1,
            last_step: "planned".into(),
            plan,
            owner_identity: None,
            owner_ready: false,
            owner_release_started: false,
            owner_creation_started: false,
            pending_temp: None,
            unowned_additions: Vec::new(),
            retained_owned_directories: Vec::new(),
            game_additions_recorded: false,
            remove_game_additions: false,
            pending_game_addition_removal: None,
        };
        self.validate_ledger(&ledger)?;
        self.detect_installation_authority(&ledger)?;
        self.check_blocklist(&ledger.plan)?;
        self.require_inactive(&ledger.plan.game_root)?;
        if changes.len() != ledger.plan.writes.len() {
            return Err(Error::new(
                "INVALID_PLAN",
                "Changed file set differs from displayed plan",
            ));
        }
        let current = snapshot(&ledger.plan.game_root, false)?;
        if !same_members(&ledger.plan.baseline, &current) {
            return Err(Error::new(
                "PLAN_DRIFT",
                "Game tree changed after planning; plan again",
            ));
        }
        if util::sha256_file(&util::safe_join(
            &ledger.plan.game_root,
            &ledger.plan.game_executable,
        )?)? != ledger.plan.game_sha256
        {
            return Err(Error::new(
                "VERSION_MISMATCH",
                "Game executable changed after planning; resolve the current runtime and components again",
            ));
        }
        // Kept-in-place files must still hold their verified bytes.
        for entry in &ledger.plan.verified_present {
            if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?.as_deref()
                != Some(entry.sha256.as_str())
            {
                return Err(Error::new(
                    "PLAN_DRIFT",
                    format!(
                        "{} changed after planning; it was going to be kept as it is. Plan again",
                        entry.path
                    ),
                ));
            }
        }
        self.content_gate(&ledger.plan, Some(changes), memo)?;
        // Refuse before any ledger or transaction exists, so a refusal leaves nothing
        // to roll back and no rollback can write to the game folder.
        self.require_writable_plan(&ledger.plan)?;
        let transaction = self.transaction_dir(&ledger)?;
        fs::create_dir(&transaction)?;
        for (index, (change, entry)) in changes.iter().zip(&ledger.plan.writes).enumerate() {
            if change.path != entry.path
                || util::sha256(&change.bytes) != entry.post_sha256
                || change.bytes.len() as u64 != entry.size
            {
                return Err(Error::new(
                    "INVALID_PLAN",
                    "Changed post-image differs from displayed plan",
                ));
            }
            if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?
                != entry.pre_sha256
            {
                return Err(Error::new(
                    "PLAN_DRIFT",
                    "A touched path changed after planning",
                ));
            }
            util::atomic_write(&transaction.join(format!("post-{index}")), &change.bytes)?;
        }
        // All post-images are durable before the first ledger commit. No game writes yet.
        util::atomic_write(
            &transaction.join("intent.json"),
            &serde_json::to_vec_pretty(&ledger.plan)?,
        )?;
        util::atomic_write(
            &self.ledger_path(&ledger.plan.package_id)?,
            &serde_json::to_vec_pretty(&ledger)?,
        )?;
        hook("journal.planned.after")?;
        self.apply_memo(&mut ledger, hook, memo)?;
        Ok(ledger)
    }
    fn prepare(&self, ledger: &mut Ledger, hook: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
        let transaction = self.transaction_dir(ledger)?;
        for index in 0..ledger.plan.writes.len() {
            let entry = ledger.plan.writes[index].clone();
            let post = transaction.join(format!("post-{index}"));
            if util::sha256_file(&post)? != entry.post_sha256 {
                return Err(Error::new(
                    "POST_IMAGE_CORRUPT",
                    "Durable post-image hash mismatch",
                ));
            }
            if let Some(pre_hash) = &entry.pre_sha256 {
                let backup = transaction.join(format!("pre-{index}"));
                if backup.exists() {
                    if util::sha256_file(&backup)? != *pre_hash {
                        return Err(Error::new("PRE_IMAGE_CORRUPT", "Backup hash mismatch"));
                    }
                } else {
                    let source = util::safe_join(&ledger.plan.game_root, &entry.path)?;
                    if file_hash(&source)?.as_ref() != Some(pre_hash) {
                        return Err(Error::new(
                            "PRE_IMAGE_MISSING",
                            "Original file changed before its backup became durable",
                        ));
                    }
                    let bytes = fs::read(&source)?;
                    if util::sha256(&bytes) != *pre_hash {
                        return Err(Error::new("FILE_CHANGED", "Pre-image changed during read"));
                    }
                    self.save(ledger, &format!("backup-{index}-intent"), hook)?;
                    hook("backup.before")?;
                    util::atomic_write(&backup, &bytes)?;
                    hook("backup.after")?;
                    self.save(ledger, &format!("backup-{index}-saved"), hook)?;
                }
            }
        }
        Ok(())
    }
    fn apply(&self, ledger: &mut Ledger, hook: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
        self.apply_memo(ledger, hook, &mut crate::approval::Memo::default())
    }
    fn apply_memo(
        &self,
        ledger: &mut Ledger,
        hook: &mut dyn FnMut(&str) -> Result<()>,
        memo: &mut crate::approval::Memo,
    ) -> Result<()> {
        self.check_plan_intent(ledger)?;
        #[cfg(windows)]
        if crate::supervisor::is_elevated()? {
            return Err(Error::new(
                "ELEVATED_REFUSED",
                "Resume deployment only from an unelevated nosblox process; never elevate.",
            ));
        }
        if ledger.state == State::Deployed {
            self.check_execution_approval(&ledger.plan)?;
            self.check_owner(ledger)?;
            self.prepare(ledger, hook)?;
            return Ok(());
        }
        self.content_gate(&ledger.plan, None, memo).map_err(|error| {
            if error.code == "APPROVAL_REQUIRED" {
                Error::new(error.code, format!("{}. A deployment does not continue while an approval is missing; `nosblox repair {} --rollback` restores the original files and needs no approval", error.message, ledger.plan.package_id))
            } else { error }
        })?;
        if util::sha256_file(&util::safe_join(
            &ledger.plan.game_root,
            &ledger.plan.game_executable,
        )?)? != ledger.plan.game_sha256
        {
            return Err(Error::new(
                "VERSION_MISMATCH",
                "Game executable differs from deployment fingerprint; restore then plan for the installed version",
            ));
        }
        // Replay must never overwrite originals after their backup disappeared.
        self.prepare(ledger, hook)?;
        // Checked again for resumed deploys and for permission changes since
        // install_inner checked them.
        self.require_writable_plan(&ledger.plan)?;
        self.claim_owner(ledger, hook)?;
        ledger.state = State::Applying;
        ledger.direction = "deploy".into();
        self.save(ledger, "applying", hook)?;
        for directory in ledger.plan.created_directories.clone() {
            let path = util::safe_join(&ledger.plan.game_root, &directory)?;
            if !path.exists() {
                self.save(ledger, &format!("mkdir-{directory}-intent"), hook)?;
                hook("mkdir.before")?;
                fs::create_dir(&path)?;
                hook("mkdir.after")?;
                self.save(ledger, &format!("mkdir-{directory}-done"), hook)?;
            } else if !path.is_dir() {
                return Err(Error::new("PATH_ESCAPE", "Planned directory became a file"));
            }
        }
        for index in 0..ledger.plan.writes.len() {
            let entry = ledger.plan.writes[index].clone();
            let destination = util::safe_join(&ledger.plan.game_root, &entry.path)?;
            let current = file_hash(&destination)?;
            if current.as_ref() == Some(&entry.post_sha256) {
                self.remove_temp(ledger, index, hook)?;
                continue;
            }
            if current != entry.pre_sha256 {
                return Err(Error::new(
                    "TOUCHED_DRIFT",
                    format!(
                        "{} changed outside this transaction; preserve it and resolve the conflict",
                        entry.path
                    ),
                ));
            }
            self.write_image(ledger, index, false, hook)?;
        }
        for entry in &ledger.plan.writes {
            if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?.as_ref()
                != Some(&entry.post_sha256)
            {
                return Err(Error::new("DEPLOY_VERIFY", "Post-image mismatch"));
            }
        }
        hook("deploy.verified")?;
        ledger.state = State::Deployed;
        self.save(ledger, "deployed", hook)
    }
    fn write_image(
        &self,
        ledger: &mut Ledger,
        index: usize,
        pre: bool,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let entry = ledger.plan.writes[index].clone();
        let transaction = self.transaction_dir(ledger)?;
        let image = transaction.join(format!("{}-{index}", if pre { "pre" } else { "post" }));
        let expected = if pre {
            entry
                .pre_sha256
                .as_ref()
                .ok_or_else(|| Error::new("PRE_IMAGE_MISSING", "Absent path has no pre-image"))?
        } else {
            &entry.post_sha256
        };
        let bytes = fs::read(&image)?;
        if util::sha256(&bytes) != *expected {
            return Err(Error::new("IMAGE_CORRUPT", "Durable image hash mismatch"));
        }
        let destination = util::safe_join(&ledger.plan.game_root, &entry.path)?;
        let temporary = util::safe_join(&ledger.plan.game_root, &entry.temp_path)?;
        self.remove_temp(ledger, index, hook)?;
        ledger.pending_temp = Some(PendingTemp {
            index,
            pre,
            identity: None,
        });
        self.save(ledger, &format!("write-{index}-intent"), hook)?;
        hook("temp.create.before")?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        ledger.pending_temp.as_mut().unwrap().identity = Some(util::file_identity(&file)?);
        self.save(ledger, &format!("temp-{index}-created"), hook)?;
        hook("temp.create.after")?;
        file.write_all(&bytes)?;
        hook("temp.written")?;
        file.sync_all()?;
        drop(file);
        hook("temp.synced")?;
        self.save(ledger, &format!("write-{index}-ready"), hook)?;
        hook("replace.before")?;
        let expected_current = if pre {
            Some(entry.post_sha256.as_str())
        } else {
            entry.pre_sha256.as_deref()
        };
        let source_identity = ledger
            .pending_temp
            .as_ref()
            .and_then(|p| p.identity.as_ref())
            .ok_or_else(|| {
                Error::new(
                    "OWNERSHIP",
                    "Staging file has no committed ownership identity",
                )
            })?;
        util::checked_replace(
            &temporary,
            &destination,
            expected_current,
            source_identity,
            expected,
        )?;
        hook("replace.after")?;
        #[cfg(not(windows))]
        File::open(
            destination
                .parent()
                .ok_or_else(|| Error::new("PATH_ESCAPE", "Missing destination parent"))?,
        )?
        .sync_all()?;
        if pre {
            self.restore_metadata(&destination, &entry, hook)?;
        }
        if file_hash(&destination)?.as_ref() != Some(expected) {
            return Err(Error::new(
                "WRITE_VERIFY",
                "Atomic replacement hash mismatch",
            ));
        }
        hook("write.verified")?;
        ledger.pending_temp = None;
        self.save(ledger, &format!("write-{index}-done"), hook)
    }
    fn restore_metadata(
        &self,
        path: &Path,
        entry: &WriteEntry,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        if let Some(ns) = entry.pre_modified_ns {
            // An original that was never replaced already carries its recorded
            // metadata. Opening it for FILE_WRITE_ATTRIBUTES would then be a needless
            // game write that a restrictive file ACL can refuse.
            let current = fs::symlink_metadata(path)?;
            if modified_ns(&current)? == ns
                && current.permissions().readonly() == entry.pre_readonly
            {
                return Ok(());
            }
            let secs = u64::try_from(ns / 1_000_000_000)
                .map_err(|_| Error::new("TIMESTAMP", "Invalid pre-image timestamp"))?;
            let time = UNIX_EPOCH + Duration::new(secs, (ns % 1_000_000_000) as u32);
            hook("metadata.before")?;
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.access_mode(0x100);
            }
            options
                .open(path)?
                .set_times(FileTimes::new().set_modified(time))?;
            if entry.pre_readonly {
                let mut permissions = fs::metadata(path)?.permissions();
                permissions.set_readonly(true);
                fs::set_permissions(path, permissions)?;
            }
            hook("metadata.after")?;
        }
        Ok(())
    }
    fn remove_temp(
        &self,
        ledger: &mut Ledger,
        index: usize,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let temporary =
            util::safe_join(&ledger.plan.game_root, &ledger.plan.writes[index].temp_path)?;
        if temporary.exists() {
            util::reject_link(&temporary)?;
            let pending = ledger
                .pending_temp
                .as_ref()
                .filter(|p| p.index == index)
                .ok_or_else(|| {
                    Error::new(
                        "OWNERSHIP",
                        "Unexplained temporary-file collision; preserving foreign bytes",
                    )
                })?;
            let file = File::open(&temporary)?;
            if let Some(identity) = &pending.identity {
                if util::file_identity(&file)? != *identity {
                    return Err(Error::new(
                        "OWNERSHIP",
                        "Staging file was replaced; preserving foreign bytes",
                    ));
                }
            } else {
                // An intent is durable before exclusive creation. During that narrow
                // creation window only an exact prefix of the pinned image can recover.
                let image = self.transaction_dir(ledger)?.join(format!(
                    "{}-{index}",
                    if pending.pre { "pre" } else { "post" }
                ));
                let expected = fs::read(image)?;
                let actual = fs::read(&temporary)?;
                if !expected.starts_with(&actual) {
                    return Err(Error::new(
                        "OWNERSHIP",
                        "Creating-stage bytes do not match the recorded image; preserving collision",
                    ));
                }
            }
            drop(file);
            hook("temp.cleanup.before")?;
            fs::remove_file(temporary)?;
            hook("temp.cleanup.after")?;
        }
        if ledger
            .pending_temp
            .as_ref()
            .is_some_and(|p| p.index == index)
        {
            ledger.pending_temp = None;
            self.save(ledger, &format!("temp-{index}-cleared"), hook)?;
        }
        Ok(())
    }
    pub fn uninstall(&self, id: &str) -> Result<Ledger> {
        self.uninstall_inner(id, &mut |_| Ok(()))
    }
    fn uninstall_inner(
        &self,
        id: &str,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<Ledger> {
        self.uninstall_additions_inner(id, false, hook)
    }
    pub fn uninstall_with_game_additions(&self, id: &str, remove: bool) -> Result<Ledger> {
        self.uninstall_additions_inner(id, remove, &mut |_| Ok(()))
    }
    fn uninstall_additions_inner(
        &self,
        id: &str,
        remove: bool,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<Ledger> {
        let _lock = self.lock()?;
        let mut ledger = self.load(id)?;
        self.require_installation_authority(&ledger)?;
        let _installation = util::installation_lock(&ledger.plan.game_root)?;
        self.require_inactive(&ledger.plan.game_root)?;
        self.restore(&mut ledger, remove, hook)?;
        Ok(ledger)
    }
    fn restore(
        &self,
        ledger: &mut Ledger,
        remove: bool,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        if ledger.state == State::Restored {
            return Ok(());
        }
        let was_planned = ledger.state == State::Planned;
        // A planned deployment that never started creating its ownership marker has
        // not written to the game folder: its backups live in the data directory.
        // Verify that read-only and finish, instead of creating and deleting a marker
        // in a folder that may have just refused writes.
        let marker_absent =
            match fs::symlink_metadata(util::safe_join(&ledger.plan.game_root, OWNER_MARKER)?) {
                Ok(_) => false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                Err(error) => return Err(error.into()),
            };
        if was_planned
            && marker_absent
            && !ledger.owner_creation_started
            && !ledger.owner_ready
            && !ledger.owner_release_started
            && ledger.owner_identity.is_none()
            && ledger.pending_temp.is_none()
        {
            self.verify_restored(ledger, false)?;
            hook("restore.verified")?;
            ledger.direction = "restore".into();
            ledger.state = State::Restored;
            return self.save(ledger, "restored", hook);
        }
        if !ledger.owner_release_started || ledger.plan.game_root.join(OWNER_MARKER).exists() {
            self.claim_owner(ledger, hook)?;
        }
        ledger.direction = "restore".into();
        ledger.state = State::Restoring;
        ledger.remove_game_additions |= remove;
        self.save(ledger, "restoring", hook)?;
        for index in (0..ledger.plan.writes.len()).rev() {
            let entry = ledger.plan.writes[index].clone();
            let path = util::safe_join(&ledger.plan.game_root, &entry.path)?;
            self.remove_temp(ledger, index, hook)?;
            let current = file_hash(&path)?;
            if current == entry.pre_sha256 {
                if current.is_some() {
                    self.restore_metadata(&path, &entry, hook)?;
                }
                continue;
            }
            if current.as_ref() != Some(&entry.post_sha256) {
                return Err(Error::new(
                    "TOUCHED_DRIFT",
                    format!(
                        "{} changed outside the deployment; refusing to erase those bytes",
                        entry.path
                    ),
                ));
            }
            if entry.pre_sha256.is_some() {
                if was_planned {
                    return Err(Error::new(
                        "JOURNAL_CORRUPT",
                        "Planned deployment unexpectedly contains applied writes",
                    ));
                }
                self.write_image(ledger, index, true, hook)?;
            } else {
                self.save(ledger, &format!("remove-{index}-intent"), hook)?;
                hook("remove.before")?;
                fs::remove_file(path)?;
                hook("remove.after")?;
                self.save(ledger, &format!("remove-{index}-done"), hook)?;
            }
        }
        self.record_game_additions(ledger, hook)?;
        if ledger.remove_game_additions {
            self.remove_recorded_game_additions(ledger, hook)?;
        }
        ledger.retained_owned_directories.clear();
        for directory in ledger.plan.created_directories.clone().into_iter().rev() {
            let path = util::safe_join(&ledger.plan.game_root, &directory)?;
            if path.exists() {
                if fs::read_dir(&path)?.next().is_some() {
                    let mut entry = game_addition(&ledger.plan.game_root, &directory)?;
                    entry.kept_reason = Some("Directory contains kept game additions".into());
                    ledger.retained_owned_directories.push(entry);
                    continue;
                }
                self.save(ledger, &format!("rmdir-{directory}-intent"), hook)?;
                hook("rmdir.before")?;
                fs::remove_dir(path).map_err(|e| {
                    Error::new(
                        "EXTERNAL_TREE_DRIFT",
                        format!("Preserving nonempty/unremovable directory {directory}: {e}"),
                    )
                })?;
                hook("rmdir.after")?;
                self.save(ledger, &format!("rmdir-{directory}-done"), hook)?;
            }
        }
        ledger
            .retained_owned_directories
            .sort_by(|a, b| a.path.cmp(&b.path));
        self.save(ledger, "game-additions-finalized", hook)?;
        self.verify_restored(ledger, false)?;
        hook("restore.verified")?;
        self.release_owner(ledger, hook)?;
        ledger.state = State::Restored;
        self.save(ledger, "restored", hook)
    }
    fn record_game_additions(
        &self,
        ledger: &mut Ledger,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let current = restore_snapshot(&ledger.plan.game_root)?;
        let baseline: BTreeSet<_> = ledger
            .plan
            .baseline
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        let baseline_current: Vec<_> = current
            .iter()
            .filter(|e| baseline.contains(e.path.as_str()))
            .cloned()
            .collect();
        if !same_members(&ledger.plan.baseline, &baseline_current)
            || baseline_current.iter().any(|entry| entry.reparse_point)
        {
            return Err(Error::new(
                "RESTORE_TREE_MISMATCH",
                "Baseline files/directories were removed, changed kind or became reparse points; preserving unowned changes",
            ));
        }
        if ledger.game_additions_recorded {
            return Ok(());
        }
        for entry in current {
            if baseline.contains(entry.path.as_str())
                || entry.path == OWNER_MARKER
                || ledger.plan.created_directories.contains(&entry.path)
                || ledger
                    .plan
                    .writes
                    .iter()
                    .any(|write| write.path == entry.path || write.temp_path == entry.path)
            {
                continue;
            }
            let mut addition = game_addition(&ledger.plan.game_root, &entry.path)?;
            addition.kept_reason = if ledger.remove_game_additions {
                removal_ineligible(&addition, ledger.plan.transaction_started_ns)
            } else {
                Some("Removal was not requested".into())
            };
            ledger.unowned_additions.push(addition);
        }
        ledger.game_additions_recorded = true;
        self.save(ledger, "game-additions-recorded", hook)
    }
    fn remove_recorded_game_additions(
        &self,
        ledger: &mut Ledger,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        // Reverse lexical order puts every child before its parent. No recursive deletion.
        let mut entries: Vec<_> = ledger.unowned_additions.clone().into_iter().rev().collect();
        // Resume the durable intent first. Other eligible-but-kept directories
        // can precede it in the inventory; they do not own that pending intent.
        if let Some(pending) = &ledger.pending_game_addition_removal {
            let index = entries
                .iter()
                .position(|entry| entry.path == pending.entry.path)
                .ok_or_else(|| {
                    Error::new(
                        "JOURNAL_CORRUPT",
                        "Pending game addition is absent from inventory",
                    )
                })?;
            let entry = entries.remove(index);
            entries.insert(0, entry);
        }
        for entry in entries {
            if entry.removal_refused {
                continue;
            }
            let reason = removal_ineligible(&entry, ledger.plan.transaction_started_ns);
            if let Some(reason) = reason {
                ledger
                    .unowned_additions
                    .iter_mut()
                    .find(|e| e.path == entry.path)
                    .unwrap()
                    .kept_reason = Some(reason);
                continue;
            }
            let path = addition_path(&ledger.plan.game_root, &entry.path)?;
            let exists = match fs::symlink_metadata(&path) {
                Ok(_) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            if exists {
                if ledger.pending_game_addition_removal.is_none() {
                    let mut file = match addition_handle(&path, true) {
                        Ok(file) => file,
                        Err(error) => {
                            ledger
                                .unowned_additions
                                .iter_mut()
                                .find(|e| e.path == entry.path)
                                .unwrap()
                                .kept_reason =
                                Some(format!("Cannot open for safe removal: {error}"));
                            continue;
                        }
                    };
                    if !same_addition_handle(&entry, &file)? {
                        ledger
                            .unowned_additions
                            .iter_mut()
                            .find(|e| e.path == entry.path)
                            .unwrap()
                            .kept_reason =
                            Some("Entry changed since restore inventory; kept".into());
                        continue;
                    }
                    if entry.kind == AdditionKind::Directory
                        && fs::read_dir(&path)?.next().is_some()
                    {
                        ledger
                            .unowned_additions
                            .iter_mut()
                            .find(|e| e.path == entry.path)
                            .unwrap()
                            .kept_reason = Some("Directory contains kept items".into());
                        continue;
                    }
                    let sha256 = if entry.kind == AdditionKind::File {
                        Some(addition_hash(&mut file)?)
                    } else {
                        None
                    };
                    ledger.pending_game_addition_removal = Some(AdditionRemoval {
                        entry: entry.clone(),
                        sha256,
                    });
                    self.save(
                        ledger,
                        &format!("game-addition-{}-intent", entry.path),
                        hook,
                    )?;
                    drop(file);
                }
                let pending = ledger.pending_game_addition_removal.as_ref().unwrap();
                if pending.entry.path != entry.path {
                    return Err(Error::new(
                        "JOURNAL_CORRUPT",
                        "Game-addition removal order differs from intent",
                    ));
                }
                hook("game-addition.remove.before")?;
                if let Some(reason) = guarded_remove_addition(&ledger.plan.game_root, pending)? {
                    let kept = ledger
                        .unowned_additions
                        .iter_mut()
                        .find(|e| e.path == entry.path)
                        .unwrap();
                    kept.kept_reason = Some(reason);
                    kept.removal_refused = true;
                    ledger.pending_game_addition_removal = None;
                    self.save(ledger, &format!("game-addition-{}-kept", entry.path), hook)?;
                    continue;
                }
                hook("game-addition.remove.after")?;
            }
            ledger.unowned_additions.retain(|e| e.path != entry.path);
            ledger.pending_game_addition_removal = None;
            self.save(ledger, &format!("game-addition-{}-done", entry.path), hook)?;
        }
        Ok(())
    }
    /// Retire a missing installation's active ledger without claiming restoration.
    /// This intentionally uses no game-root locks, which would write there.
    #[cfg(windows)]
    pub fn archive_missing_skycraft(
        &self,
        catalog: &Path,
        transaction_id: &str,
        replacement: &Path,
    ) -> Result<AbandonedDeployment> {
        // Bind to a real, validated local catalog, not a supplied ledger or pin.
        ordinary_existing_ancestors(catalog)?;
        util::safe_join(catalog, "registry/catalog")?;
        crate::hub::require_listed_strict(catalog, "skycraft")?;
        let mut roots = self.steam_roots.clone();
        for root in crate::detect::default_steam_roots() {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        self.archive_missing_skycraft_inner(&roots, transaction_id, replacement, |exe| {
            let fingerprint = crate::detect::fingerprint(exe)?;
            Ok(Registry::bundled()?
                .game("skyrim-se")?
                .versions
                .iter()
                .any(|v| {
                    Some(v.file_version.as_str()) == fingerprint.file_version.as_deref()
                        && v.sha256.contains(&fingerprint.sha256)
                }))
        })
    }

    #[cfg(windows)]
    fn archive_missing_skycraft_inner(
        &self,
        steam_roots: &[PathBuf],
        transaction_id: &str,
        replacement: &Path,
        supports: impl FnOnce(&Path) -> Result<bool>,
    ) -> Result<AbandonedDeployment> {
        util::validate_rel(transaction_id)?;
        if transaction_id.contains('/') {
            return Err(Error::new(
                "JOURNAL_AUTHORITY",
                "Expected one exact transaction ID",
            ));
        }
        ordinary_existing_ancestors(replacement)?;
        let replacement = replacement.canonicalize()?;
        ordinary_existing_ancestors(&self.data_dir)?;
        require_separate_trees(&self.data_dir, &replacement)?;

        let lock_path = util::safe_join(&self.data_dir, "operation.lock")?;
        // An established deployment already has this file. Never create anything
        // during recovery, even if a caller passed a surprising data directory.
        let _lock = Self::lock_file(&lock_path, false)?;
        let active = util::safe_join(&self.data_dir, "ledgers/skycraft.json")?;
        let archive = util::safe_join(
            &self.data_dir,
            &format!("transactions/{transaction_id}/abandoned-not-restored.json"),
        )?;
        let archived = archive.try_exists()?;
        let ledger: Ledger = util::read_json(if archived { &archive } else { &active })?;
        self.validate_ledger_inner(&ledger, false)?;
        if ledger.plan.transaction_id != transaction_id
            || ledger.plan.package_id != "skycraft"
            || ledger.plan.game_id != "skyrim-se"
            || ledger.plan.game_executable != "SkyrimSE.exe"
            || ledger.state == State::Restored
        {
            return Err(Error::new(
                "JOURNAL_AUTHORITY",
                "No matching unrestored SkyCraft transaction",
            ));
        }
        self.check_plan_intent(&ledger)?;

        let old = &ledger.plan.game_root;
        require_separate_trees(&self.data_dir, old)?;
        require_separate_trees(&replacement, old)?;
        if archived {
            // A new transaction may already be active. Never touch it on retry.
            if active.try_exists()? {
                let current: Ledger = util::read_json(&active)?;
                if current
                    .plan
                    .transaction_id
                    .eq_ignore_ascii_case(transaction_id)
                {
                    return Err(Error::new(
                        "JOURNAL_AUTHORITY",
                        "Same transaction is both active and archived; preserve both records",
                    ));
                }
            }
        } else {
            let apps = old
                .parent()
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("common"))
                })
                .and_then(Path::parent)
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
                })
                .ok_or_else(|| {
                    Error::new(
                        "INSTALLATION_AUTHORITY",
                        "Original root is not under a Steam library",
                    )
                })?;
            let old_manifest = apps.join("appmanifest_489830.acf");
            self.require_irrecoverable_skycraft(&ledger, &old_manifest)?;

            let detected = crate::detect::discover_steam(steam_roots)?;
            if !detected.diagnostics.is_empty()
                || !detected
                    .installations
                    .iter()
                    .any(|copy| copy.app_id == "489830" && copy.install_path == replacement)
                || detected
                    .installations
                    .iter()
                    .any(|copy| copy.app_id == "489830" && copy.install_path == *old)
            {
                return Err(Error::new(
                    "INSTALLATION_AUTHORITY",
                    "Steam discovery was incomplete or did not register the replacement Skyrim root",
                ));
            }
            let exe = util::safe_join(&replacement, "SkyrimSE.exe")?;
            if !supports(&exe)? {
                return Err(Error::new(
                    "UNSUPPORTED_RUNTIME",
                    "Replacement Skyrim is not an admitted version and executable hash",
                ));
            }
            require_missing(&util::safe_join(&replacement, OWNER_MARKER)?)?;

            // Recheck immediately before the sole mutation. The destination must
            // not exist. Same-volume, no-clobber rename is the commit point.
            self.require_irrecoverable_skycraft(&ledger, &old_manifest)?;
            move_to_archive(&active, &archive)?;
        }
        Ok(AbandonedDeployment {
            transaction_id: ledger.plan.transaction_id,
            original_root: ledger.plan.game_root,
            status: "abandoned-not-restored",
            ledger_path: archive,
        })
    }

    /// A directory stub left after Steam removed every original file is not
    /// a second installation. Retire metadata only when that fact is proven.
    #[cfg(windows)]
    fn require_irrecoverable_skycraft(&self, ledger: &Ledger, manifest: &Path) -> Result<()> {
        let old = &ledger.plan.game_root;
        ordinary_existing_ancestors(old)?;
        ordinary_existing_ancestors(manifest)?;
        require_missing(manifest)?;
        match fs::symlink_metadata(old) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(metadata) if metadata.is_dir() && old.canonicalize()? == *old => {}
            Ok(_) => {
                return Err(Error::new(
                    "INSTALLATION_AUTHORITY",
                    "Original location is not the exact canonical Skyrim directory",
                ));
            }
        }
        let exe = &ledger.plan.game_executable;
        require_missing(&util::safe_join(old, exe)?)?;
        let installed_files = ledger.plan.baseline.iter().filter(|entry| !entry.directory);
        if !installed_files.clone().any(|entry| entry.path == *exe) {
            return Err(Error::new(
                "JOURNAL_AUTHORITY",
                "Original baseline did not record the game executable",
            ));
        }
        for file in installed_files {
            require_missing(&util::safe_join(old, &file.path)?)?;
        }
        // If the original directory still exists, don't abandon another
        // transaction's marker or an unknown replacement for our marker.
        self.check_owner(ledger)?;
        if crate::supervisor::inspect_stale_sessions(&self.data_dir, old)?
            .iter()
            .any(|inspection| {
                !matches!(
                    inspection.state,
                    crate::supervisor::RecoveryState::Finished
                        | crate::supervisor::RecoveryState::RebootProven
                )
            })
        {
            return Err(Error::new(
                "SESSION_UNVERIFIED",
                "Original Skyrim session is not verified closed",
            ));
        }
        Ok(())
    }

    pub fn repair(&self, id: &str, rollback: bool) -> Result<Ledger> {
        self.repair_with_game_additions(id, rollback, false)
    }
    pub fn repair_with_game_additions(
        &self,
        id: &str,
        rollback: bool,
        remove: bool,
    ) -> Result<Ledger> {
        let _lock = self.lock()?;
        let mut ledger = self.load(id)?;
        self.require_installation_authority(&ledger)?;
        let _installation = util::installation_lock(&ledger.plan.game_root)?;
        self.require_inactive(&ledger.plan.game_root)?;
        if rollback || ledger.direction == "restore" {
            self.restore(&mut ledger, remove, &mut |_| Ok(()))?;
        } else {
            if remove {
                return Err(Error::new(
                    "RESTORE_REQUIRED",
                    "--remove-game-additions requires a restore; use repair --rollback for an interrupted deployment",
                ));
            }
            self.apply(&mut ledger, &mut |_| Ok(()))?;
        }
        Ok(ledger)
    }
    fn require_inactive(&self, root: &Path) -> Result<()> {
        #[cfg(windows)]
        if crate::supervisor::is_game_active(&self.data_dir, root)? {
            return Err(Error::new(
                "GAME_ACTIVE",
                "A verified nosblox session is active; close the game before changing its files",
            ));
        }
        #[cfg(not(windows))]
        let _ = root;
        Ok(())
    }
    /// Refuses before the first game write unless the current unelevated token holds
    /// every right this transaction uses in the game tree. Audit of deploy, restore
    /// and repair:
    /// - staging files, the ownership marker and new files are created in their
    ///   parent folder: FILE_ADD_FILE there. Planned folders: FILE_ADD_SUBDIRECTORY
    ///   on their parent.
    /// - each file nosblox creates is written, flushed, reopened for reading and
    ///   hashing, renamed (a rename source needs DELETE), has its timestamps set on
    ///   restore and is finally deleted: FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE.
    /// - each folder nosblox creates is removed on restore: DELETE.
    /// - an existing file is replaced by a rename with REPLACE_IF_EXISTS, which
    ///   deletes the replaced file, and a rollback may rewrite its timestamps:
    ///   DELETE | FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES and no read-only attribute.
    ///
    /// DELETE comes from the object's own ACL (Modify includes it) or from
    /// FILE_DELETE_CHILD on its parent. FILE_DELETE_CHILD itself is never required,
    /// so a Steam library's inherited "Modify" passes. Existing objects are opened
    /// with exactly these rights; objects not created yet are checked against the
    /// descriptor they would inherit, so a rollback can always remove them.
    ///
    /// install_inner calls this before it creates a ledger or transaction, so a
    /// refusal there leaves nothing to roll back. apply calls it again before the
    /// ownership marker for resumed deploys.
    fn require_writable_plan(&self, plan: &Plan) -> Result<()> {
        #[cfg(windows)]
        {
            use util::access::{
                DELETE, Descriptor, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD,
                FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES,
                SYNCHRONIZE, Token, describe, open_with, persistent_acls,
            };
            const NEW_FILE: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE;
            const NEW_DIRECTORY: u32 = DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
            const REPLACED_FILE: u32 = DELETE | FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES;
            struct Checked {
                descriptor: Option<Descriptor>,
                delete_child: bool,
            }
            let refuse = |what: String| {
                Error::new(
                    "INSTALLATION_NOT_WRITABLE",
                    format!(
                        "{what}. Stopped before any further write to the game folder. Inspect its permissions and ownership. Never elevate nosblox."
                    ),
                )
            };
            let lacking = |granted: u32, needed: u32, parent_delete_child: bool| {
                let mut missing = needed & !granted;
                if parent_delete_child {
                    missing &= !DELETE;
                }
                missing
            };
            let token = Token::current()?;
            let keeps_acls = persistent_acls(&open_with(
                &plan.game_root,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                true,
            )?)?;
            // An open with exactly `rights` lets the file system decide, and a missing
            // right fails that open with access denied. NTFS checks access before
            // sharing, so a sharing violation (another program's handle without
            // delete/write sharing) means the rights were granted, and the commit
            // retries sharing violations. The descriptor read after a sharing
            // violation is only a cross-check: it can refuse if AccessCheck disagrees
            // with the file system, but a missing right never reaches it on NTFS.
            let holds = |path: &Path, rights: u32, directory: bool, parent_delete_child: bool| {
                let error = match open_with(path, rights, directory) {
                    Ok(_) => return Ok(()),
                    Err(error) => error,
                };
                if !matches!(error.raw_os_error(), Some(32 | 33)) {
                    return Err(refuse(format!(
                        "{} does not grant {} to the current unelevated token: {error}",
                        path.display(),
                        describe(rights, directory)
                    )));
                }
                if !keeps_acls {
                    return Ok(());
                }
                let granted = Descriptor::of(path)
                    .and_then(|descriptor| descriptor.granted(&token))
                    .map_err(|error| {
                        refuse(format!(
                            "Cannot read the permissions of {}: {}",
                            path.display(),
                            error.message
                        ))
                    })?;
                match lacking(granted, rights, parent_delete_child) {
                    0 => Ok(()),
                    missing => Err(refuse(format!(
                        "{} does not grant {} to the current unelevated token",
                        path.display(),
                        describe(missing, directory)
                    ))),
                }
            };
            let parent_of = |path: &str| {
                path.rsplit_once('/')
                    .map_or_else(String::new, |(parent, _)| parent.to_owned())
            };
            // Relative folder ("" is the root) -> rights needed on that folder itself.
            let mut needs = BTreeMap::<String, u32>::new();
            needs.insert(String::new(), FILE_ADD_FILE);
            for directory in &plan.created_directories {
                *needs.entry(parent_of(directory)).or_default() |= FILE_ADD_SUBDIRECTORY;
                *needs.entry(directory.clone()).or_default() |= NEW_DIRECTORY;
            }
            for entry in &plan.writes {
                *needs.entry(parent_of(&entry.path)).or_default() |= FILE_ADD_FILE;
                let path = util::safe_join(&plan.game_root, &entry.path)?;
                let metadata = match fs::symlink_metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                if metadata.permissions().readonly() {
                    return Err(Error::new(
                        "INSTALLATION_NOT_WRITABLE",
                        format!(
                            "{} is read-only; stop and inspect ownership. Never elevate nosblox.",
                            entry.path
                        ),
                    ));
                }
                let parent_delete_child = path
                    .parent()
                    .is_some_and(|parent| open_with(parent, FILE_DELETE_CHILD, true).is_ok());
                holds(&path, REPLACED_FILE, false, parent_delete_child)?;
            }
            // Parents sort before their children, so each parent is checked first.
            let mut checked = BTreeMap::<String, Checked>::new();
            for (relative, rights) in &needs {
                let path = if relative.is_empty() {
                    plan.game_root.clone()
                } else {
                    util::safe_join(&plan.game_root, relative)?
                };
                let exists = match fs::symlink_metadata(&path) {
                    Ok(metadata) => {
                        util::reject_link(&path)?;
                        if !metadata.is_dir() {
                            return Err(Error::new(
                                "PATH_ESCAPE",
                                "Planned directory became a file",
                            ));
                        }
                        true
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                    Err(error) => return Err(error.into()),
                };
                let state = if exists {
                    let parent_delete_child = checked
                        .get(&parent_of(relative))
                        .is_some_and(|parent| parent.delete_child);
                    holds(&path, *rights, true, parent_delete_child)?;
                    let descriptor = if keeps_acls {
                        Some(Descriptor::of(&path).map_err(|error| {
                            refuse(format!(
                                "Cannot read the permissions of {} to confirm that new files there stay removable: {}",
                                path.display(),
                                error.message
                            ))
                        })?)
                    } else {
                        None
                    };
                    Checked {
                        descriptor,
                        delete_child: open_with(&path, FILE_DELETE_CHILD, true).is_ok(),
                    }
                } else {
                    if !plan.created_directories.contains(relative) {
                        return Err(Error::new(
                            "PLAN_DRIFT",
                            format!("{relative} disappeared after planning; plan again"),
                        ));
                    }
                    let parent = checked.get(&parent_of(relative)).ok_or_else(|| {
                        Error::new("JOURNAL_CORRUPT", "Planned folder has no checked parent")
                    })?;
                    match &parent.descriptor {
                        Some(inheritable) => {
                            let descriptor = inheritable.inherited(true, &token)?;
                            let granted = descriptor.granted(&token)?;
                            let missing = lacking(granted, *rights, parent.delete_child);
                            if missing != 0 {
                                return Err(refuse(format!(
                                    "The new folder {} would not grant {} to the current unelevated token, so a rollback could not complete",
                                    path.display(),
                                    describe(missing, true)
                                )));
                            }
                            Checked {
                                descriptor: Some(descriptor),
                                delete_child: granted & FILE_DELETE_CHILD != 0,
                            }
                        }
                        None => Checked {
                            descriptor: None,
                            delete_child: true,
                        },
                    }
                };
                if rights & FILE_ADD_FILE != 0
                    && let Some(inheritable) = &state.descriptor
                {
                    let granted = inheritable.inherited(false, &token)?.granted(&token)?;
                    let missing = lacking(granted, NEW_FILE, state.delete_child);
                    if missing != 0 {
                        return Err(refuse(format!(
                            "New files in {} would not grant {} to the current unelevated token, so a rollback could not complete",
                            path.display(),
                            describe(missing, false)
                        )));
                    }
                }
                checked.insert(relative.clone(), state);
            }
        }
        #[cfg(not(windows))]
        let _ = plan;
        Ok(())
    }
    fn owner_bytes(&self, ledger: &Ledger) -> Result<Vec<u8>> {
        let plan_sha256 = util::sha256(&serde_json::to_vec(&ledger.plan)?);
        Ok(serde_json::to_vec(
            &serde_json::json!({"schema_version":1,"transaction_id":ledger.plan.transaction_id,"package_id":ledger.plan.package_id,"game_root":ledger.plan.game_root,"data_dir":self.data_dir,"plan_sha256":plan_sha256}),
        )?)
    }
    fn check_owner(&self, ledger: &Ledger) -> Result<()> {
        let path = util::safe_join(&ledger.plan.game_root, OWNER_MARKER)?;
        let file = File::open(&path).map_err(|e| {
            Error::new(
                "INSTALLATION_MANAGED",
                format!("Installation ownership is unavailable: {e}"),
            )
        })?;
        if ledger.owner_identity.as_ref() != Some(&util::file_identity(&file)?)
            || util::sha256_file(&path)? != util::sha256(&self.owner_bytes(ledger)?)
        {
            return Err(Error::new(
                "INSTALLATION_MANAGED",
                "Installation belongs to another transaction/data directory, or its ownership record changed; preserve it",
            ));
        }
        Ok(())
    }
    fn claim_owner(
        &self,
        ledger: &mut Ledger,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let path = util::safe_join(&ledger.plan.game_root, OWNER_MARKER)?;
        let expected = self.owner_bytes(ledger)?;
        if ledger.owner_ready {
            return self.check_owner(ledger);
        }
        if path.exists() {
            let file = File::open(&path)?;
            let identity = util::file_identity(&file)?;
            if ledger.owner_identity.is_none() && !ledger.owner_creation_started {
                return Err(Error::new(
                    "INSTALLATION_MANAGED",
                    "Unclaimed ownership-marker collision; preserving it",
                ));
            }
            if ledger
                .owner_identity
                .as_ref()
                .is_some_and(|owned| owned != &identity)
            {
                return Err(Error::new(
                    "INSTALLATION_MANAGED",
                    "Installation owner was replaced",
                ));
            }
            let existing = fs::read(&path)?;
            if !expected.starts_with(&existing) {
                return Err(Error::new(
                    "INSTALLATION_MANAGED",
                    "Another transaction owns this game installation",
                ));
            }
            ledger.owner_identity = Some(identity);
        } else {
            ledger.owner_creation_started = true;
            self.save(ledger, "owner-create-intent", hook)?;
            let file = OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&path).map_err(|error|if error.kind()==std::io::ErrorKind::PermissionDenied{Error::new("INSTALLATION_NOT_WRITABLE",format!("Game directory cannot be written unelevated: {error}. Stop here; never run nosblox as administrator."))}else{error.into()})?;
            ledger.owner_identity = Some(util::file_identity(&file)?);
            self.save(ledger, "owner-created", hook)?;
        }
        self.save(ledger, "owner-write-intent", hook)?;
        let mut file = OpenOptions::new().write(true).open(&path)?;
        if Some(util::file_identity(&file)?) != ledger.owner_identity {
            return Err(Error::new("OWNERSHIP", "Owner record identity changed"));
        }
        file.set_len(0)?;
        file.write_all(&expected)?;
        file.sync_all()?;
        drop(file);
        ledger.owner_ready = true;
        self.save(ledger, "owner-ready", hook)
    }
    fn release_owner(
        &self,
        ledger: &mut Ledger,
        hook: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let path = util::safe_join(&ledger.plan.game_root, OWNER_MARKER)?;
        if path.exists() {
            self.check_owner(ledger)?;
            ledger.owner_release_started = true;
            self.save(ledger, "owner-release-intent", hook)?;
            hook("owner.remove.before")?;
            fs::remove_file(&path)?;
            hook("owner.remove.after")?;
        } else if !ledger.owner_release_started {
            return Err(Error::new(
                "OWNERSHIP",
                "Installation owner disappeared before verified restore",
            ));
        }
        ledger.owner_identity = None;
        ledger.owner_ready = false;
        self.save(ledger, "owner-released", hook)
    }
    pub fn uninstall_confirmed(&self, id: &str, transaction_id: &str) -> Result<Ledger> {
        self.uninstall_confirmed_with_game_additions(id, transaction_id, false)
    }
    pub fn uninstall_confirmed_with_game_additions(
        &self,
        id: &str,
        transaction_id: &str,
        remove: bool,
    ) -> Result<Ledger> {
        let _lock = self.lock()?;
        let mut ledger = self.load(id)?;
        self.require_installation_authority(&ledger)?;
        if ledger.plan.transaction_id != transaction_id {
            return Err(Error::new(
                "PLAN_DRIFT",
                "Deployment changed during confirmation; display and confirm the new transaction",
            ));
        }
        let _installation = util::installation_lock(&ledger.plan.game_root)?;
        self.require_inactive(&ledger.plan.game_root)?;
        self.restore(&mut ledger, remove, &mut |_| Ok(()))?;
        Ok(ledger)
    }
    /// The `verify` command (RV2): the checks of [`Engine::verify`] after one listing
    /// of the game folder, so a deployed package whose game files went missing fails
    /// even the quick check. Launch does not run the listing: a stray file the player
    /// deleted must not block Play.
    pub fn verify_command(&self, id: &str, full: bool) -> Result<Verification> {
        let ledger = self.load(id)?;
        if ledger.state == State::Deployed {
            let missing = missing_game_files(&ledger)?;
            if !missing.is_empty() {
                return Err(game_files_missing(&ledger, &missing));
            }
        }
        self.verify(id, full)
    }
    pub fn verify(&self, id: &str, full: bool) -> Result<Verification> {
        let ledger = self.load(id)?;
        match ledger.state {
            State::Restored => self.verify_restored(&ledger, full),
            State::Deployed => {
                // RV2: a game executable that is not there at all means the game was
                // uninstalled or moved, not updated. The CLI's launch asks first too.
                refuse_missing_game(&ledger)?;
                for entry in &ledger.plan.writes {
                    if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?.as_ref()
                        != Some(&entry.post_sha256)
                    {
                        return Err(Error::new(
                            "DEPLOY_DRIFT",
                            format!("{} differs from deployed image", entry.path),
                        ));
                    }
                }
                for entry in &ledger.plan.verified_present {
                    if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?.as_deref()
                        != Some(entry.sha256.as_str())
                    {
                        return Err(Error::new("PRESENT_DRIFT", present_drift_message(entry)));
                    }
                }
                if full {
                    self.verify_deep(&ledger, true)?;
                }
                Ok(Verification {
                    state: ledger.state.clone(),
                    baseline_files: ledger.plan.baseline.iter().filter(|e| !e.directory).count(),
                    touched_paths: ledger.plan.writes.len(),
                    full,
                    unowned_additions: ledger.unowned_additions.clone(),
                    retained_owned_directories: ledger.retained_owned_directories.clone(),
                    game_additions_message: ledger.game_additions_message().map(str::to_owned),
                })
            }
            _ => Err(Error::new(
                "NEEDS_REPAIR",
                "Deployment is interrupted; run nosblox repair",
            )),
        }
    }
    fn verify_restored(&self, ledger: &Ledger, full: bool) -> Result<Verification> {
        let mut current = restore_snapshot(&ledger.plan.game_root)?;
        if current.iter().any(|e| e.path == OWNER_MARKER) {
            self.check_owner(ledger)?;
            current.retain(|e| e.path != OWNER_MARKER);
        }
        let allowed: BTreeMap<_, _> = ledger
            .unowned_additions
            .iter()
            .chain(&ledger.retained_owned_directories)
            .map(|e| (e.path.as_str(), e))
            .collect();
        current.retain(|entry| {
            !allowed
                .get(entry.path.as_str())
                .is_some_and(|addition| addition_matches(addition, entry))
        });
        if !same_members(&ledger.plan.baseline, &current)
            || current.iter().any(|entry| entry.reparse_point)
        {
            return Err(Error::new(
                "RESTORE_TREE_MISMATCH",
                "Files/directories were added or removed relative to baseline; preserving unowned changes",
            ));
        }
        for entry in &ledger.plan.writes {
            if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?
                != entry.pre_sha256
            {
                return Err(Error::new(
                    "RESTORE_HASH_MISMATCH",
                    format!("{} differs from its original pre-image", entry.path),
                ));
            }
        }
        if full {
            self.verify_deep(ledger, false)?;
        }
        Ok(Verification {
            state: State::Restored,
            baseline_files: ledger.plan.baseline.iter().filter(|e| !e.directory).count(),
            touched_paths: ledger.plan.writes.len(),
            full,
            unowned_additions: ledger.unowned_additions.clone(),
            retained_owned_directories: ledger.retained_owned_directories.clone(),
            game_additions_message: ledger.game_additions_message().map(str::to_owned),
        })
    }
    fn verify_deep(&self, ledger: &Ledger, deployed: bool) -> Result<()> {
        if !ledger.plan.full_baseline {
            return Err(Error::new(
                "FULL_BASELINE_UNAVAILABLE",
                "Deep comparison needs an opt-in pre-install full baseline; plan/install with --full-baseline before first write",
            ));
        }
        for entry in ledger.plan.baseline.iter().filter(|e| !e.directory) {
            if deployed && ledger.plan.writes.iter().any(|w| w.path == entry.path) {
                continue;
            }
            let expected = entry
                .sha256
                .as_ref()
                .ok_or_else(|| Error::new("JOURNAL_CORRUPT", "Full baseline lacks a hash"))?;
            if file_hash(&util::safe_join(&ledger.plan.game_root, &entry.path)?)?.as_ref()
                != Some(expected)
            {
                return Err(Error::new(
                    "FULL_HASH_MISMATCH",
                    format!("{} differs from full baseline", entry.path),
                ));
            }
        }
        Ok(())
    }
}
#[cfg(windows)]
#[derive(Debug, Serialize)]
pub struct AbandonedDeployment {
    pub transaction_id: String,
    pub original_root: PathBuf,
    pub status: &'static str,
    pub ledger_path: PathBuf,
}

#[cfg(windows)]
fn ordinary_existing_ancestors(path: &Path) -> Result<()> {
    // Refuses UNC/device, ambiguous and relative paths. Validate even the
    // existing ancestors of missing paths (including dangling reparse points).
    let path = util::ordinary_child_path(path)?;
    let components: Vec<_> = path.ancestors().filter(|p| p.parent().is_some()).collect();
    for component in components.into_iter().rev() {
        match fs::symlink_metadata(component) {
            Ok(_) => util::reject_link(component)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn require_separate_trees(a: &Path, b: &Path) -> Result<()> {
    let normalize = |path: &Path| -> Result<PathBuf> {
        Ok(util::ordinary_child_path(path)?
            .to_string_lossy()
            .to_lowercase()
            .into())
    };
    let (a, b) = (normalize(a)?, normalize(b)?);
    if a.starts_with(&b) || b.starts_with(&a) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Data, original and replacement roots must be separate trees",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn require_missing(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(_) => Err(Error::new(
            "INSTALLATION_AUTHORITY",
            format!(
                "Expected this path to be absent: {}; no deployment was archived",
                path.display()
            ),
        )),
    }
}

#[cfg(windows)]
fn move_to_archive(source: &Path, destination: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW},
        core::PCWSTR,
    };
    let from: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // Both paths were bounded beneath the same canonical data directory and are
    // under the data lock. Do not allow Windows to copy across volumes or replace.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|error| Error::new("ARCHIVE_MOVE", error.to_string()))
}

/// Files recorded in the pre-install baseline that are no longer files in the game
/// folder (RV2). One listing of the folder, metadata only: nothing is read or hashed.
/// Paths nosblox wrote are left out; the write-hash check reports those as drift.
pub fn missing_game_files(ledger: &Ledger) -> Result<Vec<String>> {
    // RV3: a listing failure (an odd file added after install, an unreadable folder)
    // says what it is instead of a bare walk error; nothing was changed. Names are
    // compared exactly, as uninstall compares them, so a passing check still means the
    // folder can be restored.
    let listed = restore_snapshot(&ledger.plan.game_root).map_err(|error| {
        Error::new(
            "GAME_FILES_UNLISTED",
            format!(
                "The game folder could not be listed to check its files ({error}). nosblox changed nothing; uninstall lists the folder the same way."
            ),
        )
    })?;
    let present: BTreeSet<String> = listed
        .into_iter()
        .filter(|entry| !entry.directory && !entry.reparse_point)
        .map(|entry| entry.path)
        .collect();
    let written: BTreeSet<&str> = ledger.plan.writes.iter().map(|w| w.path.as_str()).collect();
    Ok(ledger
        .plan
        .baseline
        .iter()
        .filter(|e| !e.directory && !written.contains(e.path.as_str()))
        .filter(|e| !present.contains(&e.path))
        .map(|e| e.path.clone())
        .collect())
}

/// RV2: `GAME_MISSING` with the remedy when the game executable is certainly not
/// there, so a launch or a check does not call a removed game an update.
pub fn refuse_missing_game(ledger: &Ledger) -> Result<()> {
    if executable_absent(ledger) {
        return Err(Error::new(
            "GAME_MISSING",
            format!(
                "{} is missing from the game folder. {GAME_MISSING_REMEDY}",
                ledger.plan.game_executable
            ),
        ));
    }
    Ok(())
}

/// True only when the game executable is certainly not there: any other error (no
/// permission, a drive not ready) is not reported as a missing game.
fn executable_absent(ledger: &Ledger) -> bool {
    util::safe_join(&ledger.plan.game_root, &ledger.plan.game_executable).is_ok_and(|path| {
        fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// One deployment as `status` lists it (RV2).
pub enum StatusEntry {
    Ready(Ledger),
    /// The recorded game folder is not there; `error` is the `GAME_FOLDER_MISSING`
    /// refusal every mutation gives.
    FolderMissing {
        ledger: Ledger,
        error: Error,
    },
}
impl StatusEntry {
    pub fn ledger(&self) -> &Ledger {
        match self {
            Self::Ready(ledger) | Self::FolderMissing { ledger, .. } => ledger,
        }
    }
}

/// The remedy for a game that vanished from under a deployment (RV2).
pub const GAME_MISSING_REMEDY: &str = "The game may have been uninstalled or moved; nosblox changed nothing. Reinstall the game in the same folder through its store, then remove the package in nosblox to restore the folder exactly.";
const GAME_FOLDER_REMEDY: &str = "nosblox changed nothing. If the folder is on a drive that is not connected, connect it. If the game was uninstalled, reinstall it in the same folder through its store, then remove the package in nosblox to restore the folder exactly.";
const GAME_FOLDER_RESTORED_REMEDY: &str = "The package was already removed; nosblox changed nothing. If the folder is on a drive that is not connected, connect it.";

fn game_files_missing(ledger: &Ledger, missing: &[String]) -> Error {
    let total = ledger.plan.baseline.iter().filter(|e| !e.directory).count();
    let first: Vec<&str> = missing.iter().take(3).map(String::as_str).collect();
    Error::new(
        "GAME_FILES_MISSING",
        format!(
            "{} of {total} game files recorded before install are missing (first: {}). nosblox changed nothing and cannot restore them. If you removed them yourself this is expected; if the game was uninstalled, reinstall it in the same folder through its store, then remove the package in nosblox.",
            missing.len(),
            first.join(", ")
        ),
    )
}

fn same_members(a: &[TreeEntry], b: &[TreeEntry]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let by_path = |entries: &[TreeEntry]| {
        entries
            .iter()
            .map(|entry| (entry.path.clone(), entry.directory))
            .collect::<BTreeMap<_, _>>()
    };
    let expected = by_path(a);
    let current = by_path(b);
    expected.len() == a.len() && current.len() == b.len() && expected == current
}

// SkyCraft passthrough deployment and restoration are Windows-only (macos.md).
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    struct Fixture {
        root: PathBuf,
        game: PathBuf,
        data: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("nosblox-fixture-{}", util::unique_id()));
            fs::create_dir(&root).unwrap();
            let steam = root.join("steam");
            let game = steam.join("steamapps/common/FixtureSkyrim");
            let data = root.join("data");
            fs::create_dir_all(&game).unwrap();
            fs::write(steam.join("steamapps/appmanifest_489830.acf"),b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" \"buildid\" \"1\" }").unwrap();
            fs::create_dir(&data).unwrap();
            fs::create_dir(game.join("Data")).unwrap();
            fs::write(game.join("SkyrimSE.exe"), b"synthetic game fingerprint").unwrap();
            fs::write(game.join("Data/existing.ini"), b"original bytes\r\n").unwrap();
            fs::write(game.join("untouched.bin"), b"synthetic untouched content").unwrap();
            Self { root, game, data }
        }
        fn changes() -> Vec<Change> {
            vec![
                Change {
                    path: "Data/existing.ini".into(),
                    bytes: b"synthetic mod settings".to_vec(),
                },
                Change {
                    path: "Data/SKSE/Plugins/Test.dll".into(),
                    bytes: b"synthetic plugin, not a PE".to_vec(),
                },
                Change {
                    path: "skse64_loader.exe".into(),
                    bytes: b"synthetic loader, never executed".to_vec(),
                },
            ]
        }
        fn plan(&self, full: bool) -> Plan {
            let planned = plan(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &self.game,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec!["external worlds: preserve".into()],
                    full_baseline: full,
                },
                &Self::changes(),
            )
            .unwrap();
            let store = crate::trust::TrustStore::new(&self.data).unwrap();
            let collected = crate::reports::collect_plan(
                &self.data,
                &planned,
                Some(&Self::changes()),
                &crate::reports::Options::default(),
            );
            for required in crate::approval::set(&planned, &collected.memo).unwrap() {
                store.approve(&required.artifact, true).unwrap();
            }
            planned
        }
        fn engine(&self) -> Engine {
            Engine::with_steam_roots(&self.data, vec![self.root.join("steam")]).unwrap()
        }
        /// Files the player installed before nosblox: a native runtime DLL and a
        /// script, both with the bytes the component pins.
        const KEPT: [(&str, &[u8]); 2] = [
            (
                "skse64_1_7_104.dll",
                b"synthetic runtime dll already installed by the player",
            ),
            (
                "Data/Scripts/kept.pex",
                b"synthetic script already installed by the player",
            ),
        ];
        fn add_kept(&self) {
            fs::create_dir_all(self.game.join("Data/Scripts")).unwrap();
            for (path, bytes) in Self::KEPT {
                fs::write(self.game.join(path), bytes).unwrap();
            }
        }
        fn kept_requirements() -> Vec<PresentRequirement> {
            Self::KEPT
                .iter()
                .map(|(path, bytes)| PresentRequirement {
                    path: (*path).into(),
                    sha256: util::sha256(bytes),
                    component: "skse64".into(),
                })
                .collect()
        }
        /// Plan with the kept files recorded as verified present (not owned).
        fn plan_kept(&self, full: bool) -> Plan {
            let planned = plan_with_present(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &self.game,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec!["external worlds: preserve".into()],
                    full_baseline: full,
                },
                &Self::changes(),
                &Self::kept_requirements(),
            )
            .unwrap();
            let store = crate::trust::TrustStore::new(&self.data).unwrap();
            let collected = crate::reports::collect_plan(
                &self.data,
                &planned,
                Some(&Self::changes()),
                &crate::reports::Options::default(),
            );
            for required in crate::approval::set(&planned, &collected.memo).unwrap() {
                store.approve(&required.artifact, true).unwrap();
            }
            planned
        }
        /// Kept files are byte-identical with their original timestamps.
        fn assert_kept(&self, times: &[std::time::SystemTime]) {
            for ((path, bytes), time) in Self::KEPT.iter().zip(times) {
                let file = self.game.join(path);
                assert_eq!(fs::read(&file).unwrap(), *bytes, "{path}");
                assert_eq!(
                    fs::metadata(&file).unwrap().modified().unwrap(),
                    *time,
                    "{path}"
                );
            }
        }
        fn kept_times(&self) -> Vec<std::time::SystemTime> {
            Self::KEPT
                .iter()
                .map(|(path, _)| {
                    fs::metadata(self.game.join(path))
                        .unwrap()
                        .modified()
                        .unwrap()
                })
                .collect()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    #[test]
    fn roundtrip_restores_tree_and_exact_preimages() {
        let f = Fixture::new();
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let original_mtime = fs::metadata(f.game.join("Data/existing.ini"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(
            engine
                .install(f.plan(true), &Fixture::changes())
                .unwrap()
                .state,
            State::Deployed
        );
        engine.verify("skycraft", true).unwrap();
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert!(!f.game.join(OWNER_MARKER).exists());
        engine.verify("skycraft", true).unwrap();
        let after = snapshot(&f.game, true).unwrap();
        assert!(same_members(&before, &after));
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a.sha256, b.sha256);
        }
        assert_eq!(
            fs::metadata(f.game.join("Data/existing.ini"))
                .unwrap()
                .modified()
                .unwrap(),
            original_mtime
        );
    }
    fn play_additions(f: &Fixture) {
        for path in ["Creations", "Mods", "Data/ShaderCache"] {
            fs::create_dir(f.game.join(path)).unwrap();
        }
        fs::write(f.game.join("Debug.log"), b"Launcher Started").unwrap();
    }
    #[test]
    fn game_additions_are_preserved_recorded_and_verified() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(true), &Fixture::changes()).unwrap();
        play_additions(&f);
        let ledger = engine.uninstall("skycraft").unwrap();
        assert_eq!(ledger.state, State::Restored);
        assert_eq!(ledger.unowned_additions.len(), 4);
        assert_eq!(
            ledger.game_additions_message(),
            Some(GAME_ADDITIONS_MESSAGE)
        );
        assert!(!f.game.join(OWNER_MARKER).exists());
        assert_eq!(
            fs::read(f.game.join("Debug.log")).unwrap(),
            b"Launcher Started"
        );
        assert_eq!(engine.status().unwrap()[0].unowned_additions.len(), 4);
        assert_eq!(
            engine
                .verify("skycraft", true)
                .unwrap()
                .unowned_additions
                .len(),
            4
        );
        fs::remove_file(f.game.join("Debug.log")).unwrap();
        fs::remove_dir(f.game.join("Creations")).unwrap();
        engine.verify("skycraft", false).unwrap();
        fs::write(f.game.join("unrecorded.log"), b"later addition").unwrap();
        assert_eq!(
            engine.verify("skycraft", false).unwrap_err().code,
            "RESTORE_TREE_MISMATCH"
        );
        engine.uninstall("skycraft").unwrap(); // completed calls never expand allowances
        assert_eq!(
            engine.verify("skycraft", false).unwrap_err().code,
            "RESTORE_TREE_MISMATCH"
        );
    }
    #[test]
    fn game_addition_removal_restores_exact_baseline() {
        let f = Fixture::new();
        let engine = f.engine();
        let before = snapshot(&f.game, true).unwrap();
        engine.install(f.plan(true), &Fixture::changes()).unwrap();
        play_additions(&f);
        fs::create_dir(f.game.join("Mods/nested")).unwrap();
        fs::write(f.game.join("Mods/nested/play.log"), b"synthetic").unwrap();
        let ledger = engine
            .uninstall_with_game_additions("skycraft", true)
            .unwrap();
        assert_eq!(ledger.state, State::Restored);
        assert!(ledger.unowned_additions.is_empty());
        assert!(ledger.pending_game_addition_removal.is_none());
        assert!(
            engine
                .verify("skycraft", true)
                .unwrap()
                .game_additions_message
                .is_none()
        );
        assert!(same_members(&before, &snapshot(&f.game, true).unwrap()));
        assert!(!f.game.join(OWNER_MARKER).exists());
    }
    #[test]
    fn ineligible_game_additions_and_their_containers_are_kept() {
        let f = Fixture::new();
        let engine = f.engine();
        let older = f.root.join("older.log");
        fs::write(&older, b"old").unwrap();
        let older_dir = f.root.join("older-dir");
        fs::create_dir(&older_dir).unwrap();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        fs::rename(older, f.game.join("older.log")).unwrap();
        File::options()
            .write(true)
            .open(f.game.join("older.log"))
            .unwrap()
            .set_times(FileTimes::new().set_modified(SystemTime::now()))
            .unwrap();
        fs::rename(older_dir, f.game.join("older-dir")).unwrap();
        fs::write(f.game.join("older-dir/child.log"), b"eligible child").unwrap();
        fs::create_dir(f.game.join("Mods")).unwrap();
        fs::write(f.game.join("Mods/large.bin"), vec![0; 1024 * 1024 + 1]).unwrap();
        fs::write(f.game.join("old-mtime.log"), b"new file, old mtime").unwrap();
        File::options()
            .write(true)
            .open(f.game.join("old-mtime.log"))
            .unwrap()
            .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(60)))
            .unwrap();
        let ledger = engine
            .uninstall_with_game_additions("skycraft", true)
            .unwrap();
        for (path, reason) in [
            ("older.log", "predates"),
            ("older-dir", "predates"),
            ("old-mtime.log", "predates"),
            ("Mods/large.bin", "1 MiB"),
            ("Mods", "contains kept"),
        ] {
            let entry = ledger
                .unowned_additions
                .iter()
                .find(|e| e.path == path)
                .unwrap();
            assert!(
                entry.kept_reason.as_ref().unwrap().contains(reason),
                "{path}: {:?}",
                entry.kept_reason
            );
            assert!(f.game.join(path).exists());
        }
        assert!(!f.game.join("older-dir/child.log").exists());
        engine.verify("skycraft", false).unwrap();
    }
    #[test]
    fn cleanup_age_begins_at_install_not_at_plan() {
        let f = Fixture::new();
        let engine = f.engine();
        let plan = f.plan(false);
        let old = f.root.join("before-install.log");
        fs::write(&old, b"created after preview").unwrap();
        let ledger = engine.install(plan.clone(), &Fixture::changes()).unwrap();
        assert!(ledger.plan.transaction_started_ns >= plan.transaction_started_ns);
        fs::rename(old, f.game.join("before-install.log")).unwrap();
        let ledger = engine
            .uninstall_with_game_additions("skycraft", true)
            .unwrap();
        assert!(
            ledger.unowned_additions[0]
                .kept_reason
                .as_ref()
                .unwrap()
                .contains("predates")
        );
        assert!(f.game.join("before-install.log").exists());
    }
    #[test]
    fn pending_removal_resumes_before_earlier_kept_container() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        fs::create_dir(f.game.join("zdir")).unwrap();
        fs::write(f.game.join("zdir/large.bin"), vec![0; 1024 * 1024 + 1]).unwrap();
        fs::write(f.game.join("a.log"), b"eligible").unwrap();
        let error = engine
            .uninstall_additions_inner("skycraft", true, &mut |label| {
                if label == "journal.game-addition-a.log-intent.after" {
                    Err(Error::new("TEST_CRASH", "after durable removal intent"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert_eq!(error.code, "TEST_CRASH");
        assert_eq!(
            engine
                .load("skycraft")
                .unwrap()
                .pending_game_addition_removal
                .unwrap()
                .entry
                .path,
            "a.log"
        );
        let restored = engine.repair("skycraft", false).unwrap();
        assert_eq!(restored.state, State::Restored);
        assert_eq!(restored.unowned_additions.len(), 2);
        assert!(!f.game.join("a.log").exists());
        engine.verify("skycraft", false).unwrap();
    }
    #[test]
    fn restored_baseline_directory_replaced_by_link_fails() {
        let f = Fixture::new();
        let engine = f.engine();
        fs::create_dir(f.game.join("baseline-empty")).unwrap();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        engine.uninstall("skycraft").unwrap();
        let outside = f.root.join("outside-dir");
        fs::create_dir(&outside).unwrap();
        let path = f.game.join("baseline-empty");
        fs::remove_dir(&path).unwrap();
        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_dir(&outside, &path);
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(&outside, &path);
        #[cfg(not(any(windows, unix)))]
        let result = Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "No symlink support",
        ));
        if let Err(error) = result {
            eprintln!("SKIPPED baseline reparse fixture: unelevated symlink unavailable: {error}");
            return;
        }
        assert_eq!(
            engine.verify("skycraft", false).unwrap_err().code,
            "RESTORE_TREE_MISMATCH"
        );
    }
    #[test]
    fn kept_additions_preserve_owned_container_directories() {
        for remove in [false, true] {
            let f = Fixture::new();
            let engine = f.engine();
            engine.install(f.plan(false), &Fixture::changes()).unwrap();
            let path = f.game.join("Data/SKSE/Plugins/player.bin");
            fs::write(&path, vec![1; 1024 * 1024 + 1]).unwrap();
            let ledger = engine
                .uninstall_with_game_additions("skycraft", remove)
                .unwrap();
            assert_eq!(ledger.state, State::Restored);
            assert_eq!(ledger.unowned_additions.len(), 1);
            assert_eq!(ledger.retained_owned_directories.len(), 2);
            assert!(path.exists());
            assert!(!f.game.join(OWNER_MARKER).exists());
            assert!(!f.game.join("Data/SKSE/Plugins/Test.dll").exists());
            engine.verify("skycraft", false).unwrap();
            fs::remove_file(&path).unwrap();
            engine.verify("skycraft", false).unwrap();
        }
    }
    #[test]
    fn untouched_baseline_removals_still_block_restore() {
        for remove_game_additions in [false, true] {
            let f = Fixture::new();
            let engine = f.engine();
            engine.install(f.plan(false), &Fixture::changes()).unwrap();
            play_additions(&f);
            let path = f.game.join("untouched.bin");
            fs::remove_file(&path).unwrap();
            assert_eq!(
                engine
                    .uninstall_with_game_additions("skycraft", remove_game_additions)
                    .unwrap_err()
                    .code,
                "RESTORE_TREE_MISMATCH"
            );
            assert_eq!(engine.load("skycraft").unwrap().state, State::Restoring);
            assert!(f.game.join(OWNER_MARKER).exists());
            assert!(f.game.join("Debug.log").exists());
        }
    }
    #[test]
    fn untouched_baseline_rewrites_preserve_game_edits_and_complete_restore() {
        for remove_game_additions in [false, true] {
            let f = Fixture::new();
            let engine = f.engine();
            let mut planned = f.plan(true);
            // Membership is matched by path, independent of ledger listing order.
            planned.baseline.reverse();
            let original_time = fs::metadata(f.game.join("untouched.bin"))
                .unwrap()
                .modified()
                .unwrap();
            engine.install(planned, &Fixture::changes()).unwrap();
            let path = f.game.join("untouched.bin");
            fs::write(
                &path,
                b"synthetic game rewrite with different bytes and size",
            )
            .unwrap();
            let play_time = original_time + Duration::from_secs(60);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(FileTimes::new().set_modified(play_time))
                .unwrap();
            play_additions(&f);
            let ledger = engine
                .uninstall_with_game_additions("skycraft", remove_game_additions)
                .unwrap();
            assert_eq!(ledger.state, State::Restored);
            assert_eq!(
                fs::read(&path).unwrap(),
                b"synthetic game rewrite with different bytes and size"
            );
            assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), play_time);
            assert_eq!(
                ledger.unowned_additions.len(),
                if remove_game_additions { 0 } else { 4 }
            );
            if !remove_game_additions {
                assert!(
                    ledger
                        .unowned_additions
                        .iter()
                        .any(|entry| entry.path == "Debug.log")
                );
                assert_eq!(
                    ledger.game_additions_message(),
                    Some(GAME_ADDITIONS_MESSAGE)
                );
                assert_eq!(
                    fs::read(f.game.join("Debug.log")).unwrap(),
                    b"Launcher Started"
                );
            }
            assert!(!f.game.join(OWNER_MARKER).exists());
            let verification = engine.verify("skycraft", false).unwrap();
            assert_eq!(verification.state, State::Restored);
            assert_eq!(
                verification.unowned_additions.len(),
                ledger.unowned_additions.len()
            );
            // Opt-in full verification still reports unowned byte drift.
            assert_eq!(
                engine.verify("skycraft", true).unwrap_err().code,
                "FULL_HASH_MISMATCH"
            );
            fs::write(
                f.game.join("Data/existing.ini"),
                b"changed touched pre-image",
            )
            .unwrap();
            assert_eq!(
                engine.verify("skycraft", false).unwrap_err().code,
                "RESTORE_HASH_MISMATCH"
            );
        }
    }
    #[test]
    fn recorded_addition_changes_and_post_restore_baseline_removals_fail() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        play_additions(&f);
        engine.uninstall("skycraft").unwrap();
        fs::write(f.game.join("Debug.log"), b"changed game addition").unwrap();
        assert_eq!(
            engine.verify("skycraft", false).unwrap_err().code,
            "RESTORE_TREE_MISMATCH"
        );
        fs::remove_file(f.game.join("Debug.log")).unwrap();
        fs::write(f.game.join("untouched.bin"), b"baseline changed later").unwrap();
        engine.verify("skycraft", false).unwrap();
        fs::remove_file(f.game.join("untouched.bin")).unwrap();
        assert_eq!(
            engine.verify("skycraft", false).unwrap_err().code,
            "RESTORE_TREE_MISMATCH"
        );
    }
    #[test]
    fn removal_rechecks_identity_and_bytes_after_durable_intent() {
        for replace in [false, true] {
            let f = Fixture::new();
            let engine = f.engine();
            engine.install(f.plan(false), &Fixture::changes()).unwrap();
            let path = f.game.join("Debug.log");
            fs::write(&path, b"before").unwrap();
            let original_time = fs::metadata(&path).unwrap().modified().unwrap();
            let mut changed = false;
            let result = engine.uninstall_additions_inner("skycraft", true, &mut |label| {
                if !changed && label == "game-addition.remove.before" {
                    changed = true;
                    if replace {
                        fs::rename(&path, f.root.join("old-addition")).unwrap();
                    }
                    fs::write(&path, b"edited").unwrap();
                    File::options()
                        .write(true)
                        .open(&path)
                        .unwrap()
                        .set_times(FileTimes::new().set_modified(original_time))
                        .unwrap();
                }
                Ok(())
            });
            assert!(changed);
            assert_eq!(fs::read(&path).unwrap(), b"edited");
            let ledger = engine.load("skycraft").unwrap();
            assert!(
                ledger.unowned_additions[0]
                    .kept_reason
                    .as_ref()
                    .unwrap()
                    .contains("changed")
            );
            // The durable refusal preserves a metadata-identical edit. Recorded
            // additions retain their size/mtime contract for verification.
            if !replace {
                assert_eq!(result.unwrap().state, State::Restored);
            }
        }
    }
    #[test]
    fn old_ledgers_load_restore_and_keep_additions_without_start_proof() {
        for additions in [false, true] {
            let f = Fixture::new();
            let engine = f.engine();
            let mut plan = f.plan(false);
            plan.transaction_started_ns = None;
            engine.install(plan, &Fixture::changes()).unwrap();
            let path = engine.ledger_path("skycraft").unwrap();
            let text = fs::read_to_string(&path).unwrap();
            for field in [
                "transaction_started_ns",
                "unowned_additions",
                "retained_owned_directories",
                "game_additions_recorded",
                "remove_game_additions",
                "pending_game_addition_removal",
            ] {
                assert!(!text.contains(field), "{field}");
            }
            engine.load("skycraft").unwrap();
            if additions {
                play_additions(&f);
            }
            let ledger = engine
                .uninstall_with_game_additions("skycraft", true)
                .unwrap();
            assert_eq!(ledger.state, State::Restored);
            assert_eq!(
                ledger.unowned_additions.len(),
                if additions { 4 } else { 0 }
            );
            assert!(
                ledger.unowned_additions.iter().all(|e| e
                    .kept_reason
                    .as_ref()
                    .unwrap()
                    .contains("older ledger"))
            );
            engine.verify("skycraft", false).unwrap();
        }
    }
    #[test]
    fn reparse_game_addition_is_kept_without_following_target() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        let outside = f.root.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious.bin"), b"never delete target").unwrap();
        let link = f.game.join("game-link");
        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_dir(&outside, &link);
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(&outside, &link);
        #[cfg(not(any(windows, unix)))]
        let result = Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "No symlink support",
        ));
        if let Err(error) = result {
            eprintln!("SKIPPED reparse fixture: unelevated symlink unavailable: {error}");
            return;
        }
        let ledger = engine
            .uninstall_with_game_additions("skycraft", true)
            .unwrap();
        assert_eq!(ledger.unowned_additions.len(), 1);
        assert!(
            ledger.unowned_additions[0]
                .kept_reason
                .as_ref()
                .unwrap()
                .contains("Reparse")
        );
        assert!(fs::symlink_metadata(&link).is_ok());
        assert_eq!(
            fs::read(outside.join("precious.bin")).unwrap(),
            b"never delete target"
        );
        engine.verify("skycraft", false).unwrap();
    }
    #[test]
    fn kept_in_place_files_are_never_written_owned_or_removed() {
        let f = Fixture::new();
        f.add_kept();
        let times = f.kept_times();
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let planned = f.plan_kept(true);
        assert_eq!(planned.verified_present.len(), 2);
        assert!(
            planned
                .writes
                .iter()
                .all(|w| !Fixture::KEPT.iter().any(|(p, _)| w.path == *p))
        );
        // The kept native DLL still needs explicit local hash approval.
        assert!(
            native_artifacts(&planned)
                .unwrap()
                .iter()
                .any(|a| a.name == "skse64_1_7_104.dll")
        );
        let ledger = engine.install(planned, &Fixture::changes()).unwrap();
        assert_eq!(ledger.state, State::Deployed);
        f.assert_kept(&times);
        engine.verify("skycraft", true).unwrap();
        let recorded = fs::read_to_string(f.data.join("ledgers/skycraft.json")).unwrap();
        assert!(recorded.contains("verified_present"));
        // A later change by the player blocks verification (and so launch) with a remedy.
        fs::write(f.game.join("skse64_1_7_104.dll"), b"player replaced it").unwrap();
        let error = engine.verify("skycraft", false).unwrap_err();
        assert_eq!(error.code, "PRESENT_DRIFT");
        assert!(error.message.contains("never installed, changed or owned"));
        // Changed kept-in-place files remain player-owned: uninstall preserves
        // their bytes and timestamps and completes its touched-path restoration.
        let changed_time = fs::metadata(f.game.join("skse64_1_7_104.dll"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert_eq!(
            fs::read(f.game.join("skse64_1_7_104.dll")).unwrap(),
            b"player replaced it"
        );
        assert_eq!(
            fs::metadata(f.game.join("skse64_1_7_104.dll"))
                .unwrap()
                .modified()
                .unwrap(),
            changed_time
        );
        engine.verify("skycraft", false).unwrap();
        let after = snapshot(&f.game, false).unwrap();
        assert!(same_members(&before, &after));
        assert_eq!(
            fs::read(f.game.join("Data/Scripts/kept.pex")).unwrap(),
            Fixture::KEPT[1].1
        );
        assert!(!f.game.join(OWNER_MARKER).exists());
    }
    #[test]
    fn kept_in_place_rollback_and_repair_leave_kept_files_alone() {
        let f = Fixture::new();
        f.add_kept();
        let times = f.kept_times();
        let engine = f.engine();
        let ledger = engine
            .install(f.plan_kept(false), &Fixture::changes())
            .unwrap();
        f.assert_kept(&times);
        // Forward repair of a deployed ledger and an explicit rollback.
        engine.repair("skycraft", false).unwrap();
        f.assert_kept(&times);
        engine.repair("skycraft", true).unwrap();
        f.assert_kept(&times);
        assert_eq!(
            engine.verify("skycraft", false).unwrap().state,
            State::Restored
        );
        // An interrupted applying ledger rolls back without touching kept files.
        let again = engine
            .install(f.plan_kept(false), &Fixture::changes())
            .unwrap();
        let mut interrupted = again.clone();
        interrupted.state = State::Applying;
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec_pretty(&interrupted).unwrap(),
        )
        .unwrap();
        engine.repair("skycraft", true).unwrap();
        f.assert_kept(&times);
        assert_eq!(ledger.plan.verified_present, again.plan.verified_present);
    }
    #[test]
    fn kept_in_place_requirements_must_hold_exactly() {
        let f = Fixture::new();
        f.add_kept();
        fn request(root: &Path) -> PlanRequest<'_> {
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: false,
            }
        }
        let plan_with = |requirements: &[PresentRequirement]| {
            plan_with_present(request(&f.game), &Fixture::changes(), requirements)
        };
        let mut wrong = Fixture::kept_requirements();
        wrong[0].sha256 = util::sha256(b"other bytes");
        assert_eq!(plan_with(&wrong).unwrap_err().code, "PLAN_DRIFT");
        let mut overlap = Fixture::kept_requirements();
        overlap[0].path = "Data/existing.ini".into();
        overlap[0].sha256 = util::sha256_file(&f.game.join("Data/existing.ini")).unwrap();
        assert_eq!(plan_with(&overlap).unwrap_err().code, "INVALID_PLAN");
        let mut duplicate = Fixture::kept_requirements();
        duplicate[1] = duplicate[0].clone();
        duplicate[1].path = duplicate[1].path.to_uppercase();
        assert_eq!(plan_with(&duplicate).unwrap_err().code, "INVALID_PLAN");
        let mut absent = Fixture::kept_requirements();
        absent[1].path = "Data/Scripts/absent.pex".into();
        assert_eq!(plan_with(&absent).unwrap_err().code, "PLAN_DRIFT");
        for path in ["SkyrimSE.exe", OWNER_MARKER, "../escape.dll", "Data"] {
            let mut bad = Fixture::kept_requirements();
            bad[0].path = path.into();
            assert!(plan_with(&bad).is_err(), "{path}");
        }
        // A kept file that changes between planning and install stops before any write.
        let engine = f.engine();
        let planned = f.plan_kept(false);
        fs::write(f.game.join("Data/Scripts/kept.pex"), b"changed meanwhile").unwrap();
        assert_eq!(
            engine
                .install(planned, &Fixture::changes())
                .unwrap_err()
                .code,
            "PLAN_DRIFT"
        );
        assert!(engine.load("skycraft").is_err());
        assert!(
            fs::read_dir(f.data.join("transactions"))
                .map(|entries| entries.count() == 0)
                .unwrap_or(true)
        );
        assert!(!f.game.join(OWNER_MARKER).exists());
        assert_eq!(
            fs::read(f.game.join("Data/existing.ini")).unwrap(),
            b"original bytes\r\n"
        );
    }
    #[test]
    fn edited_kept_in_place_entries_are_refused() {
        let f = Fixture::new();
        f.add_kept();
        let engine = f.engine();
        let original = engine
            .install(f.plan_kept(false), &Fixture::changes())
            .unwrap();
        let victim = f.game.join("untouched.bin");
        let victim_bytes = fs::read(&victim).unwrap();
        for mode in 0..4 {
            let mut edited = original.clone();
            match mode {
                // An entry that was not in the original baseline.
                0 => edited.plan.verified_present[0].path = "Data/new.dll".into(),
                // A size that disagrees with the baseline.
                1 => edited.plan.verified_present[0].size += 1,
                // A kept entry overlapping a write.
                2 => edited.plan.verified_present[0].path = edited.plan.writes[0].path.clone(),
                _ => edited.plan.verified_present[0].sha256 = "zz".repeat(32),
            }
            util::atomic_write(
                &engine.ledger_path("skycraft").unwrap(),
                &serde_json::to_vec(&edited).unwrap(),
            )
            .unwrap();
            for rollback in [false, true] {
                assert_eq!(
                    engine.repair("skycraft", rollback).unwrap_err().code,
                    "JOURNAL_CORRUPT",
                    "mode {mode}"
                );
            }
            assert_eq!(fs::read(&victim).unwrap(), victim_bytes);
        }
        // Dropping the kept entries changes the plan; the original intent refuses it.
        let mut dropped = original.clone();
        dropped.plan.verified_present.clear();
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&dropped).unwrap(),
        )
        .unwrap();
        assert_eq!(
            engine.uninstall("skycraft").unwrap_err().code,
            "JOURNAL_AUTHORITY"
        );
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&original).unwrap(),
        )
        .unwrap();
        engine.uninstall("skycraft").unwrap();
        for (path, bytes) in Fixture::KEPT {
            assert_eq!(fs::read(f.game.join(path)).unwrap(), bytes);
        }
    }
    #[test]
    fn plans_without_kept_entries_serialize_exactly_as_before() {
        let f = Fixture::new();
        let planned = f.plan(false);
        let value = serde_json::to_value(&planned).unwrap();
        assert!(value.get("verified_present").is_none());
        // Ledgers and intents written before the field existed load and restore.
        let engine = f.engine();
        let ledger = engine.install(planned, &Fixture::changes()).unwrap();
        let text = fs::read_to_string(engine.ledger_path("skycraft").unwrap()).unwrap();
        assert!(!text.contains("verified_present"));
        let intent = engine.transaction_dir(&ledger).unwrap().join("intent.json");
        assert!(
            !fs::read_to_string(intent)
                .unwrap()
                .contains("verified_present")
        );
        assert!(
            engine
                .load("skycraft")
                .unwrap()
                .plan
                .verified_present
                .is_empty()
        );
        engine.uninstall("skycraft").unwrap();
    }
    #[test]
    fn online_policy_refuses_all_flagged_titles() {
        let f = Fixture::new();
        for id in ["rainbow-six-siege", "deadlock", "helldivers-2"] {
            assert_eq!(
                plan(
                    PlanRequest {
                        package_id: "skycraft",
                        package_version: "fixture",
                        game_id: id,
                        root: &f.game,
                        game_executable: "SkyrimSE.exe",
                        external_state: vec![],
                        full_baseline: false
                    },
                    &Fixture::changes()
                )
                .unwrap_err()
                .code,
                "POLICY_REFUSED"
            );
        }
    }
    #[test]
    fn baseline_deep_check_is_opt_in_and_detects_untouched_drift() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(true), &Fixture::changes()).unwrap();
        let path = f.game.join("untouched.bin");
        let info = fs::metadata(&path).unwrap();
        fs::write(&path, vec![7; info.len() as usize]).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(info.modified().unwrap()))
            .unwrap();
        engine.uninstall("skycraft").unwrap();
        assert_eq!(
            engine.verify("skycraft", true).unwrap_err().code,
            "FULL_HASH_MISMATCH"
        );
    }
    #[test]
    fn no_deep_claim_without_full_baseline() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        assert_eq!(
            engine.verify("skycraft", true).unwrap_err().code,
            "FULL_BASELINE_UNAVAILABLE"
        );
    }
    #[test]
    fn install_blocks_stale_plan_and_overlapping_data_root() {
        let f = Fixture::new();
        let engine = f.engine();
        let p = f.plan(false);
        fs::write(f.game.join("Data/existing.ini"), b"changed after plan").unwrap();
        assert_eq!(
            engine.install(p, &Fixture::changes()).unwrap_err().code,
            "PLAN_DRIFT"
        );
        let nested =
            Engine::with_steam_roots(&f.game.join("managed"), vec![f.root.join("steam")]).unwrap();
        assert_eq!(
            nested
                .install(f.plan(false), &Fixture::changes())
                .unwrap_err()
                .code,
            "PATH_ESCAPE"
        );
    }
    #[test]
    fn unowned_postdeploy_changes_are_preserved() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        fs::write(
            f.game.join("Data/SKSE/Plugins/Test.dll"),
            b"foreign replacement",
        )
        .unwrap();
        assert_eq!(
            engine.uninstall("skycraft").unwrap_err().code,
            "TOUCHED_DRIFT"
        );
        assert_eq!(
            fs::read(f.game.join("Data/SKSE/Plugins/Test.dll")).unwrap(),
            b"foreign replacement"
        );
    }
    #[test]
    fn lock_is_exclusive() {
        let f = Fixture::new();
        let engine = f.engine();
        let lock = engine.lock().unwrap();
        assert!(engine.lock().is_err());
        drop(lock);
        assert!(engine.lock().is_ok());
    }
    #[test]
    fn relative_write_targets_are_rejected_without_cwd_files() {
        let missing = Path::new("nosblox-relative-test-must-not-exist.ini");
        assert_eq!(
            util::atomic_write(missing, b"synthetic").unwrap_err().code,
            "PATH_ESCAPE"
        );
        assert_eq!(
            util::atomic_replace(missing, missing).unwrap_err().code,
            "PATH_ESCAPE"
        );
        assert_eq!(
            util::checked_replace(
                missing,
                missing,
                None,
                &util::FileIdentity {
                    volume: 0,
                    index: 0
                },
                &util::sha256(b"synthetic")
            )
            .unwrap_err()
            .code,
            "PATH_ESCAPE"
        );
        assert!(!missing.exists());
        let f = Fixture::new();
        let mut request = PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: Path::new("relative-game"),
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: false,
        };
        assert_eq!(
            plan(request, &Fixture::changes()).unwrap_err().code,
            "PATH_ESCAPE"
        );
        request = PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: false,
        };
        assert!(plan(request, &Fixture::changes()).is_ok());
    }
    #[test]
    fn archive_missing_skycraft_moves_only_the_exact_ledger_and_is_replayable() {
        let old = Fixture::new();
        let new = Fixture::new();
        let engine = old.engine();
        let ledger = engine.install(old.plan(true), &Fixture::changes()).unwrap();
        let id = &ledger.plan.transaction_id;
        let active = engine.ledger_path("skycraft").unwrap();
        let bytes = fs::read(&active).unwrap();
        let transaction = engine.transaction_dir(&ledger).unwrap();
        let saved_name = old.root.join("removed-copy");
        let old_manifest = old.root.join("steam/steamapps/appmanifest_489830.acf");
        let marker = fs::read(old.game.join(OWNER_MARKER)).unwrap();
        let new_snapshot = snapshot(&new.game, true).unwrap();
        let roots = [old.root.join("steam"), new.root.join("steam")];
        let archive = |id: &str, target: &Path, supported: bool| {
            engine.archive_missing_skycraft_inner(&roots, id, target, |exe| {
                assert_eq!(exe, new.game.canonicalize()?.join("SkyrimSE.exe"));
                Ok(supported)
            })
        };

        // Neither a distinct target nor missing game files authorize detaching
        // a root when the directory or its original Steam manifest still exists.
        assert_eq!(
            archive(id, &new.game, true).unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        fs::rename(&old.game, &saved_name).unwrap();
        assert_eq!(
            archive(id, &new.game, true).unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        fs::remove_file(old_manifest).unwrap();

        assert!(
            engine
                .archive_missing_skycraft(&old.root, id, &new.game)
                .is_err()
        );
        assert_eq!(
            archive("wrong-id", &new.game, true).unwrap_err().code,
            "JOURNAL_AUTHORITY"
        );
        assert_eq!(
            archive(id, &saved_name, true).unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        assert_eq!(
            archive(id, &new.game, false).unwrap_err().code,
            "UNSUPPORTED_RUNTIME"
        );
        let guard = engine.lock().unwrap();
        assert_eq!(archive(id, &new.game, true).unwrap_err().code, "BUSY");
        drop(guard);
        let intent = transaction.join("intent.json");
        let intent_bytes = fs::read(&intent).unwrap();
        let backup_bytes = fs::read(transaction.join("pre-0")).unwrap();
        let post_bytes = fs::read(transaction.join("post-0")).unwrap();
        let mut tampered = ledger.plan.clone();
        tampered.game_root = new.game.canonicalize().unwrap();
        fs::write(&intent, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert_eq!(
            archive(id, &new.game, true).unwrap_err().code,
            "JOURNAL_AUTHORITY"
        );
        assert_eq!(fs::read(&active).unwrap(), bytes);
        fs::write(&intent, &intent_bytes).unwrap();

        let archived = archive(id, &new.game, true).unwrap();
        assert_eq!(archived.status, "abandoned-not-restored");
        assert_eq!(archived.original_root, ledger.plan.game_root);
        assert!(!active.exists());
        assert!(engine.status_entries().unwrap().is_empty());
        assert_eq!(fs::read(&archived.ledger_path).unwrap(), bytes);
        assert_eq!(fs::read(&intent).unwrap(), intent_bytes);
        assert_eq!(fs::read(transaction.join("pre-0")).unwrap(), backup_bytes);
        assert_eq!(fs::read(transaction.join("post-0")).unwrap(), post_bytes);
        assert_eq!(fs::read(saved_name.join(OWNER_MARKER)).unwrap(), marker);
        assert!(!old.game.exists());
        assert_eq!(
            serde_json::to_vec(&snapshot(&new.game, true).unwrap()).unwrap(),
            serde_json::to_vec(&new_snapshot).unwrap(),
        );
        assert_eq!(
            archive(id, &new.game, true).unwrap().ledger_path,
            archived.ledger_path
        );
        fs::write(&intent, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert_eq!(
            archive(id, &new.game, true).unwrap_err().code,
            "JOURNAL_AUTHORITY"
        );
        assert_eq!(fs::read(archived.ledger_path).unwrap(), bytes);
    }
    #[test]
    fn archive_requires_total_old_baseline_loss_and_preserves_the_stranded_root() {
        let old = Fixture::new();
        let new = Fixture::new();
        let engine = old.engine();
        let ledger = engine.install(old.plan(true), &Fixture::changes()).unwrap();
        let old_manifest = old.root.join("steam/steamapps/appmanifest_489830.acf");
        fs::remove_file(old_manifest).unwrap();
        let roots = [old.root.join("steam"), new.root.join("steam")];
        let archive = || {
            engine.archive_missing_skycraft_inner(
                &roots,
                &ledger.plan.transaction_id,
                &new.game,
                |_| Ok(true),
            )
        };

        // A live executable or a single surviving baseline file holds the ledger.
        assert_eq!(archive().unwrap_err().code, "INSTALLATION_AUTHORITY");
        fs::remove_file(old.game.join("SkyrimSE.exe")).unwrap();
        assert_eq!(archive().unwrap_err().code, "INSTALLATION_AUTHORITY");
        for entry in ledger
            .plan
            .baseline
            .iter()
            .filter(|e| !e.directory && e.path != "SkyrimSE.exe")
        {
            fs::remove_file(old.game.join(&entry.path)).unwrap();
        }
        let marker_path = old.game.join(OWNER_MARKER);
        let marker = fs::read(&marker_path).unwrap();
        fs::write(&marker_path, b"unrelated marker").unwrap();
        assert_eq!(archive().unwrap_err().code, "INSTALLATION_MANAGED");
        fs::write(&marker_path, &marker).unwrap();
        let before = snapshot(&old.game, true).unwrap();

        assert_eq!(archive().unwrap().status, "abandoned-not-restored");
        assert_eq!(
            serde_json::to_vec(&snapshot(&old.game, true).unwrap()).unwrap(),
            serde_json::to_vec(&before).unwrap(),
        );
        assert_eq!(fs::read(marker_path).unwrap(), marker);
    }
    #[test]
    fn edited_ledger_root_and_package_are_refused_before_writes() {
        let f = Fixture::new();
        let engine = f.engine();
        let original = engine.install(f.plan(false), &Fixture::changes()).unwrap();
        let victim = f.root.join("victim");
        fs::create_dir(&victim).unwrap();
        fs::write(victim.join("SkyrimSE.exe"), b"synthetic game fingerprint").unwrap();
        fs::write(victim.join("keep.txt"), b"untouched victim").unwrap();
        let mut altered = original.clone();
        altered.plan.game_root = victim.canonicalize().unwrap();
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&altered).unwrap(),
        )
        .unwrap();
        let before = snapshot(&victim, true).unwrap();
        let ledger_before = fs::read(engine.ledger_path("skycraft").unwrap()).unwrap();
        for rollback in [true, false] {
            assert_eq!(
                engine.repair("skycraft", rollback).unwrap_err().code,
                "INSTALLATION_AUTHORITY"
            );
        }
        assert_eq!(
            engine.uninstall("skycraft").unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        assert!(same_members(&before, &snapshot(&victim, true).unwrap()));
        assert_eq!(
            fs::read(victim.join("keep.txt")).unwrap(),
            b"untouched victim"
        );
        assert_eq!(
            fs::read(engine.ledger_path("skycraft").unwrap()).unwrap(),
            ledger_before
        );
        altered = original.clone();
        altered.plan.package_id = "other-package".into();
        util::atomic_write(
            &engine.ledger_path("other-package").unwrap(),
            &serde_json::to_vec(&altered).unwrap(),
        )
        .unwrap();
        assert_eq!(
            engine.uninstall("other-package").unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&original).unwrap(),
        )
        .unwrap();
        engine.uninstall("skycraft").unwrap();
    }
    #[test]
    fn disappearance_from_discovery_blocks_restore() {
        let f = Fixture::new();
        let engine = f.engine();
        engine.install(f.plan(false), &Fixture::changes()).unwrap();
        let metadata = f.root.join("steam/steamapps/appmanifest_489830.acf");
        let bytes = fs::read(&metadata).unwrap();
        fs::remove_file(&metadata).unwrap();
        assert_eq!(
            engine.uninstall("skycraft").unwrap_err().code,
            "INSTALLATION_AUTHORITY"
        );
        fs::write(metadata, bytes).unwrap();
        engine.uninstall("skycraft").unwrap();
    }
    #[test]
    fn edited_write_baseline_and_cleanup_intent_cannot_mutate_untouched_files() {
        let f = Fixture::new();
        let engine = f.engine();
        let original = engine.install(f.plan(true), &Fixture::changes()).unwrap();
        let before = snapshot(&f.game, true).unwrap();
        let victim = f.game.join("untouched.bin");
        for mode in 0..4 {
            let mut edited = original.clone();
            if mode <= 1 {
                let write = &mut edited.plan.writes[1];
                write.path = "untouched.bin".into();
                write.temp_path = format!(".nosblox-{}-1.tmp", edited.plan.transaction_id);
                write.post_sha256 = util::sha256_file(&victim).unwrap();
                write.size = fs::metadata(&victim).unwrap().len();
                if mode == 1 {
                    edited
                        .plan
                        .baseline
                        .retain(|entry| entry.path != "untouched.bin");
                }
            } else if mode == 2 {
                edited.plan.created_directories.push("foreign-empty".into());
            } else {
                edited.plan.writes[0].pre_sha256 = Some(util::sha256(b"forged original"));
            }
            util::atomic_write(
                &engine.ledger_path("skycraft").unwrap(),
                &serde_json::to_vec(&edited).unwrap(),
            )
            .unwrap();
            for rollback in [false, true] {
                let error = engine.repair("skycraft", rollback).unwrap_err();
                assert!(
                    matches!(error.code, "JOURNAL_CORRUPT" | "JOURNAL_AUTHORITY"),
                    "{error}"
                );
            }
            assert!(
                engine
                    .uninstall_confirmed("skycraft", &original.plan.transaction_id)
                    .is_err()
            );
            let after = snapshot(&f.game, true).unwrap();
            assert!(same_members(&before, &after));
            for (a, b) in before.iter().zip(after.iter()) {
                assert_eq!(a.sha256, b.sha256);
            }
        }
        // Even coordinated edits to both local copies cannot change a claimed game owner.
        let mut edited = original.clone();
        edited.plan.created_directories.push("foreign-empty".into());
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&edited).unwrap(),
        )
        .unwrap();
        let intent = engine
            .transaction_dir(&original)
            .unwrap()
            .join("intent.json");
        util::atomic_write(&intent, &serde_json::to_vec(&edited.plan).unwrap()).unwrap();
        assert_eq!(
            engine.uninstall("skycraft").unwrap_err().code,
            "INSTALLATION_MANAGED"
        );
        assert_eq!(fs::read(&victim).unwrap(), b"synthetic untouched content");
        util::atomic_write(&intent, &serde_json::to_vec(&original.plan).unwrap()).unwrap();
        util::atomic_write(
            &engine.ledger_path("skycraft").unwrap(),
            &serde_json::to_vec(&original).unwrap(),
        )
        .unwrap();
        engine.uninstall("skycraft").unwrap();
        engine.verify("skycraft", true).unwrap();
    }
    #[test]
    fn native_approval_and_revocation_gate_install_and_launch_but_not_restore() {
        let f = Fixture::new();
        let engine = f.engine();
        let raw = plan(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &f.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: false,
            },
            &Fixture::changes(),
        )
        .unwrap();
        assert_eq!(
            engine
                .install(raw.clone(), &Fixture::changes())
                .unwrap_err()
                .code,
            "APPROVAL_REQUIRED"
        );
        assert!(!f.game.join(OWNER_MARKER).exists());
        let store = crate::trust::TrustStore::new(&f.data).unwrap();
        for artifact in native_artifacts(&raw).unwrap() {
            store.approve(&artifact, true).unwrap();
        }
        let deployed = engine.install(raw, &Fixture::changes()).unwrap();
        engine.check_execution_approval(&deployed.plan).unwrap();
        let revoked = deployed
            .plan
            .writes
            .iter()
            .find(|e| e.path == "skse64_loader.exe")
            .unwrap()
            .post_sha256
            .clone();
        util::atomic_write(&f.data.join("blocklist.json"),&serde_json::to_vec(&serde_json::json!({"schema_version":1,"revoked":[{"sha256":revoked,"reason":"fixture local withdrawal"}]})).unwrap()).unwrap();
        assert_eq!(
            engine
                .check_execution_approval(&deployed.plan)
                .unwrap_err()
                .code,
            "REVOKED_HASH"
        );
        engine.uninstall("skycraft").unwrap();
        assert_eq!(
            engine
                .install(deployed.plan.clone(), &Fixture::changes())
                .unwrap_err()
                .code,
            "REVOKED_HASH"
        );
    }
    #[cfg(windows)]
    #[test]
    fn readonly_fixture_target_stops_deploy_before_any_game_write() {
        let f = Fixture::new();
        let before = snapshot(&f.game, true).unwrap();
        let target = f.game.join("Data/existing.ini");
        let original = fs::metadata(&target).unwrap().permissions();
        let mut readonly = original.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&target, readonly).unwrap();
        let result = f.engine().install(f.plan(false), &Fixture::changes());
        fs::set_permissions(&target, original).unwrap();
        let error = result.unwrap_err();
        assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE");
        assert!(error.message.contains("Never elevate"));
        assert!(!f.game.join(OWNER_MARKER).exists());
        let after = snapshot(&f.game, true).unwrap();
        assert!(same_members(&before, &after));
        for (before, after) in before.iter().zip(after.iter()) {
            assert_eq!(before.sha256, after.sha256);
        }
    }
    /// Runs the system icacls on a folder inside a fixture this test created.
    #[cfg(windows)]
    fn icacls(path: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
        assert!(path.starts_with(std::env::temp_dir()));
        assert!(path.to_string_lossy().contains("nosblox-fixture-"));
        let exe =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32\\icacls.exe");
        std::process::Command::new(exe)
            .arg(path)
            .args(args)
            .output()
    }
    #[cfg(windows)]
    fn set_acl(path: &Path, args: &[&str]) -> String {
        let output = icacls(path, args).unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "icacls {args:?} failed: {text}");
        text
    }
    #[cfg(windows)]
    fn current_user_sid() -> String {
        let exe =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32\\whoami.exe");
        let output = std::process::Command::new(exe)
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let sid = text.trim().rsplit(',').next().unwrap().trim_matches('"');
        assert!(sid.starts_with("S-1-5-"), "{text}");
        sid.to_owned()
    }
    /// Restores inherited permissions on drop, also after a failed assertion, so the
    /// fixture can always delete its temporary tree.
    #[cfg(windows)]
    struct AclReset(PathBuf);
    #[cfg(windows)]
    impl Drop for AclReset {
        fn drop(&mut self) {
            match icacls(&self.0, &["/reset", "/T", "/Q"]) {
                Ok(output) if output.status.success() => {}
                other => eprintln!("could not reset ACL on {}: {other:?}", self.0.display()),
            }
        }
    }
    #[cfg(windows)]
    fn assert_tree_unchanged(before: &[TreeEntry], game: &Path) {
        assert!(!game.join(OWNER_MARKER).exists());
        let after = snapshot(game, true).unwrap();
        assert!(same_members(before, &after));
        for (before, after) in before.iter().zip(after.iter()) {
            assert_eq!(before.sha256, after.sha256, "{}", before.path);
            if !before.directory {
                assert_eq!(before.modified_ns, after.modified_ns, "{}", before.path);
            }
        }
    }
    /// The ACL shape of a Steam library folder: no inherited entries, the user holds
    /// "Modify" (which has DELETE but not FILE_DELETE_CHILD), SYSTEM holds Full control.
    #[cfg(windows)]
    fn steam_library_acl(f: &Fixture) -> AclReset {
        let reset = AclReset(f.game.clone());
        let user = format!("*{}:(OI)(CI)M", current_user_sid());
        set_acl(
            &f.game,
            &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:(OI)(CI)F"],
        );
        for folder in [f.game.clone(), f.game.join("Data")] {
            assert!(
                util::access::open_with(&folder, util::access::FILE_DELETE_CHILD, true).is_err(),
                "fixture must lack FILE_DELETE_CHILD like a Steam library"
            );
        }
        reset
    }
    #[cfg(windows)]
    #[test]
    fn steam_library_modify_acl_passes_probe_and_round_trips_exactly() {
        let f = Fixture::new();
        let _reset = steam_library_acl(&f);
        let touched = f.game.join("Data/existing.ini");
        let acl_before = set_acl(&touched, &[]);
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let planned = f.plan(true);
        engine.require_writable_plan(&planned).unwrap();
        assert_eq!(
            engine.install(planned, &Fixture::changes()).unwrap().state,
            State::Deployed
        );
        assert!(f.game.join(OWNER_MARKER).exists());
        assert_eq!(
            fs::read(f.game.join("Data/SKSE/Plugins/Test.dll")).unwrap(),
            b"synthetic plugin, not a PE"
        );
        engine.verify("skycraft", true).unwrap();
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        let verified = engine.verify("skycraft", true).unwrap();
        assert!(verified.full);
        assert_tree_unchanged(&before, &f.game);
        assert_eq!(set_acl(&touched, &[]), acl_before);
    }
    #[cfg(windows)]
    #[test]
    fn steam_library_modify_acl_rolls_back_an_interrupted_deploy() {
        let f = Fixture::new();
        let _reset = steam_library_acl(&f);
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let mut synced = 0;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "temp.synced" {
                synced += 1;
                if synced == 2 {
                    return Err(Error::new("INJECTED", "fixture interruption"));
                }
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err().code, "INJECTED");
        let ledger = engine.load("skycraft").unwrap();
        assert_eq!(ledger.state, State::Applying);
        // A staging file inside a folder this transaction created is still present.
        assert!(f.game.join(&ledger.plan.writes[1].temp_path).exists());
        assert_eq!(
            engine.repair("skycraft", true).unwrap().state,
            State::Restored
        );
        engine.verify("skycraft", false).unwrap();
        assert_tree_unchanged(&before, &f.game);
    }
    #[cfg(windows)]
    #[test]
    fn read_execute_acl_refuses_before_any_game_write() {
        let f = Fixture::new();
        let _reset = AclReset(f.game.clone());
        let user = format!("*{}:(OI)(CI)RX", current_user_sid());
        set_acl(
            &f.game,
            &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:(OI)(CI)F"],
        );
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let planned = f.plan(false);
        let probe = engine.require_writable_plan(&planned).unwrap_err();
        assert_eq!(probe.code, "INSTALLATION_NOT_WRITABLE");
        let error = engine.install(planned, &Fixture::changes()).unwrap_err();
        assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE");
        assert!(error.message.contains("Never elevate"), "{error}");
        assert_tree_unchanged(&before, &f.game);
    }
    #[cfg(windows)]
    #[test]
    fn overwrite_target_without_delete_refuses_before_any_game_write() {
        let f = Fixture::new();
        let _reset = steam_library_acl(&f);
        let target = f.game.join("Data/existing.ini");
        let user = format!("*{}:(RX,W)", current_user_sid());
        set_acl(
            &target,
            &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:F"],
        );
        let before = snapshot(&f.game, true).unwrap();
        let error = f
            .engine()
            .install(f.plan(false), &Fixture::changes())
            .unwrap_err();
        assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE");
        assert!(error.message.contains("existing.ini"), "{error}");
        assert!(error.message.contains("Never elevate"), "{error}");
        assert_tree_unchanged(&before, &f.game);
    }
    /// Another program holding an overwrite target open without delete sharing is
    /// not a permission problem: the commit retries sharing violations. NTFS checks
    /// access before sharing, so a held target with every right fails the probe's
    /// open with a sharing violation and passes the descriptor cross-check, while a
    /// held target missing a right is refused by the open itself with access denied.
    #[cfg(windows)]
    #[test]
    fn overwrite_target_held_open_is_judged_by_its_permissions() {
        use std::os::windows::fs::OpenOptionsExt;
        for deletable in [true, false] {
            let f = Fixture::new();
            let _reset = steam_library_acl(&f);
            let target = f.game.join("Data/existing.ini");
            if !deletable {
                let user = format!("*{}:(RX,W)", current_user_sid());
                set_acl(
                    &target,
                    &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:F"],
                );
            }
            let planned = f.plan(false);
            let holder = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(1 | 2)
                .open(&target)
                .unwrap();
            let sharing = util::access::open_with(&target, util::access::DELETE, false)
                .unwrap_err()
                .raw_os_error();
            let result = f.engine().require_writable_plan(&planned);
            drop(holder);
            if deletable {
                assert_eq!(sharing, Some(32));
                result.unwrap();
            } else {
                assert_eq!(sharing, Some(5));
                let error = result.unwrap_err();
                assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE");
                // Refused by the direct open, not by the descriptor cross-check.
                assert!(error.message.contains("(os error 5)"), "{error}");
                assert!(!error.message.contains("Cannot read"), "{error}");
            }
        }
    }
    /// A folder may let the user create entries that the user then cannot delete.
    /// The probe must refuse that before the first write, because a rollback or
    /// uninstall could never remove what the transaction added.
    #[cfg(windows)]
    #[test]
    fn unremovable_new_entries_refuse_before_any_game_write() {
        let sid = current_user_sid();
        let cases = [
            // New files inherit only read & execute.
            (format!("*{sid}:(OI)(CI)(IO)(RX)"), "New files in"),
            // New files inherit Modify, but new folders inherit nothing for the user.
            (format!("*{sid}:(OI)(IO)M"), "The new folder"),
        ];
        for (inheritable, expected) in cases {
            let f = Fixture::new();
            let _reset = AclReset(f.game.clone());
            let data = f.game.join("Data");
            let this_folder = format!("*{sid}:M");
            set_acl(
                &data,
                &[
                    "/inheritance:r",
                    "/grant:r",
                    &this_folder,
                    "*S-1-5-18:(OI)(CI)F",
                ],
            );
            set_acl(&data, &["/grant", &inheritable]);
            set_acl(&data.join("existing.ini"), &["/grant", &this_folder]);
            let before = snapshot(&f.game, true).unwrap();
            let error = f
                .engine()
                .install(f.plan(false), &Fixture::changes())
                .unwrap_err();
            assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE", "{error}");
            assert!(error.message.contains(expected), "{error}");
            assert!(error.message.contains("Never elevate"), "{error}");
            assert_tree_unchanged(&before, &f.game);
        }
    }
    /// A probe refusal must leave no ledger and no transaction. The CLI's JSON
    /// install rolls back any unfinished ledger of its transaction, and that
    /// rollback would write the ownership marker into the refused game folder.
    #[cfg(windows)]
    #[test]
    fn refused_install_leaves_nothing_to_roll_back() {
        let f = Fixture::new();
        let _reset = AclReset(f.game.clone());
        // The folders keep the %TEMP% ACL with FILE_DELETE_CHILD; only the
        // overwrite target forbids writes.
        let target = f.game.join("Data/existing.ini");
        let user = format!("*{}:(R)", current_user_sid());
        set_acl(
            &target,
            &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:F"],
        );
        assert!(
            util::access::open_with(&f.game.join("Data"), util::access::FILE_DELETE_CHILD, true)
                .is_ok()
        );
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let planned = f.plan(false);
        let transaction = f.data.join("transactions").join(&planned.transaction_id);
        let error = engine.install(planned, &Fixture::changes()).unwrap_err();
        assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE", "{error}");
        assert!(error.message.contains("existing.ini"), "{error}");
        assert!(engine.load("skycraft").is_err());
        assert!(!f.data.join("ledgers/skycraft.json").exists());
        assert!(!transaction.exists());
        assert_tree_unchanged(&before, &f.game);
        // Once the permissions are fixed nothing blocks a fresh install.
        set_acl(&f.game, &["/reset", "/T", "/Q"]);
        assert_eq!(
            engine
                .install(f.plan(false), &Fixture::changes())
                .unwrap()
                .state,
            State::Deployed
        );
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert_tree_unchanged(&before, &f.game);
    }
    /// When the probe in apply refuses after the ledger was saved (the permissions
    /// changed since install_inner checked them), the rollback the CLI starts must
    /// finish without a game write: the folder may not even accept the marker.
    #[cfg(windows)]
    #[test]
    fn rollback_of_a_refused_planned_deploy_writes_nothing() {
        let f = Fixture::new();
        let _reset = AclReset(f.game.clone());
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let read_execute = format!("*{}:(OI)(CI)RX", current_user_sid());
        let mut restricted = false;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "journal.planned.after" && !restricted {
                restricted = true;
                set_acl(
                    &f.game,
                    &[
                        "/inheritance:r",
                        "/grant:r",
                        &read_execute,
                        "*S-1-5-18:(OI)(CI)F",
                    ],
                );
            }
            Ok(())
        });
        assert!(
            restricted,
            "the install stopped before the planned journal: {:?}",
            result.as_ref().err()
        );
        assert_eq!(result.unwrap_err().code, "INSTALLATION_NOT_WRITABLE");
        let ledger = engine.load("skycraft").unwrap();
        assert_eq!(ledger.state, State::Planned);
        assert!(!ledger.owner_creation_started);
        // What install_with_rollback in the CLI does next.
        assert_eq!(
            engine.repair("skycraft", true).unwrap().state,
            State::Restored
        );
        engine.verify("skycraft", false).unwrap();
        assert_tree_unchanged(&before, &f.game);
        set_acl(&f.game, &["/reset", "/T", "/Q"]);
        assert_eq!(
            engine
                .install(f.plan(false), &Fixture::changes())
                .unwrap()
                .state,
            State::Deployed
        );
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert_tree_unchanged(&before, &f.game);
    }
    /// A rollback must not open an original it never replaced for writing: its
    /// recorded metadata already matches, and its own ACL may forbid attribute writes.
    #[cfg(windows)]
    #[test]
    fn rollback_leaves_metadata_of_untouched_originals_alone() {
        let f = Fixture::new();
        let _reset = AclReset(f.game.clone());
        let before = snapshot(&f.game, true).unwrap();
        let engine = f.engine();
        let target = f.game.join("Data/existing.ini");
        let user = format!("*{}:(R)", current_user_sid());
        let mut injected = false;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "journal.owner-ready.after" && !injected {
                injected = true;
                set_acl(
                    &target,
                    &["/inheritance:r", "/grant:r", &user, "*S-1-5-18:F"],
                );
                return Err(Error::new("INJECTED", "fixture interruption"));
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err().code, "INJECTED");
        let ledger = engine.load("skycraft").unwrap();
        assert_eq!(ledger.state, State::Planned);
        assert!(ledger.owner_ready);
        assert!(f.game.join(OWNER_MARKER).exists());
        assert!(
            util::access::open_with(&target, util::access::FILE_WRITE_ATTRIBUTES, false).is_err()
        );
        assert_eq!(
            engine.repair("skycraft", true).unwrap().state,
            State::Restored
        );
        engine.verify("skycraft", false).unwrap();
        assert_tree_unchanged(&before, &f.game);
        set_acl(&f.game, &["/reset", "/T", "/Q"]);
        assert_eq!(
            engine
                .install(f.plan(false), &Fixture::changes())
                .unwrap()
                .state,
            State::Deployed
        );
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert_tree_unchanged(&before, &f.game);
    }
    /// The descriptor computed for a not-yet-created entry must predict what the
    /// file system really grants once that entry exists.
    #[cfg(windows)]
    #[test]
    fn computed_child_rights_match_the_file_system() {
        use util::access::*;
        let sid = current_user_sid();
        let user = |grant: &str| format!("*{sid}:{grant}");
        let system = "*S-1-5-18:(OI)(CI)F".to_owned();
        let shapes = [
            // Steam library: inherited Modify only.
            vec![user("(OI)(CI)M"), system.clone()],
            // New entries inherit read & execute only.
            vec![user("M"), system.clone(), user("(OI)(CI)(IO)(RX)")],
            // New files inherit Modify, new folders nothing.
            vec![user("M"), system.clone(), user("(OI)(IO)M")],
            // Inheritable entries exist, none for the user.
            vec![user("M"), system.clone()],
            // No inheritable entry at all: the token's default DACL applies.
            vec![user("M"), "*S-1-5-18:F".to_owned()],
            // Users may add entries; CREATOR OWNER gives the creator Full control.
            vec![
                "*S-1-5-32-545:(OI)(CI)RX".to_owned(),
                system.clone(),
                "*S-1-5-32-545:(CI)(WD,AD)".to_owned(),
                "*S-1-3-0:(OI)(CI)(IO)F".to_owned(),
            ],
        ];
        let token = Token::current().unwrap();
        for (index, grants) in shapes.iter().enumerate() {
            let f = Fixture::new();
            let folder = f.root.join(format!("probe-{index}"));
            fs::create_dir(&folder).unwrap();
            let _reset = AclReset(folder.clone());
            set_acl(
                &folder,
                &["/inheritance:r", "/grant:r", &grants[0], &grants[1]],
            );
            for grant in &grants[2..] {
                set_acl(&folder, &["/grant", grant]);
            }
            let parent = Descriptor::of(&folder).unwrap();
            let predicted_file = parent
                .inherited(false, &token)
                .unwrap()
                .granted(&token)
                .unwrap();
            let predicted_folder = parent
                .inherited(true, &token)
                .unwrap()
                .granted(&token)
                .unwrap();
            // The shapes really differ: (new file deletable, new folder deletable).
            let expected = [(true, true), (false, false), (true, false), (false, false)];
            let deletable = expected.get(index).copied().unwrap_or((true, true));
            assert_eq!(
                (predicted_file & DELETE != 0, predicted_folder & DELETE != 0),
                deletable,
                "shape {index}"
            );
            fs::write(folder.join("child.bin"), b"synthetic").unwrap();
            fs::create_dir(folder.join("child")).unwrap();
            for right in [
                FILE_READ_DATA,
                FILE_ADD_FILE,
                FILE_WRITE_ATTRIBUTES,
                DELETE,
                FILE_GENERIC_READ,
                FILE_GENERIC_WRITE,
            ] {
                assert_eq!(
                    open_with(&folder.join("child.bin"), right, false).is_ok(),
                    predicted_file & right == right,
                    "file right {right:#x} for {grants:?}"
                );
            }
            for right in [
                FILE_ADD_FILE,
                FILE_ADD_SUBDIRECTORY,
                FILE_DELETE_CHILD,
                DELETE,
            ] {
                assert_eq!(
                    open_with(&folder.join("child"), right, true).is_ok(),
                    predicted_folder & right == right,
                    "folder right {right:#x} for {grants:?}"
                );
            }
        }
    }
    #[test]
    fn replay_reconstructs_missing_backup_only_from_matching_original() {
        let f = Fixture::new();
        let engine = f.engine();
        let mut interrupted = false;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "journal.write-0-ready.after" && !interrupted {
                interrupted = true;
                return Err(Error::new("INJECTED", "fixture interruption"));
            }
            Ok(())
        });
        assert!(
            interrupted,
            "the install stopped before the injected fault: {:?}",
            result.as_ref().err()
        );
        assert!(result.is_err());
        let ledger = engine.load("skycraft").unwrap();
        let backup = engine.transaction_dir(&ledger).unwrap().join("pre-0");
        fs::remove_file(&backup).unwrap();
        assert_eq!(
            engine.repair("skycraft", false).unwrap().state,
            State::Deployed
        );
        assert_eq!(fs::read(backup).unwrap(), b"original bytes\r\n");
        engine.uninstall("skycraft").unwrap();
        engine.verify("skycraft", false).unwrap();
    }
    #[test]
    fn replay_refuses_lost_backup_after_original_was_replaced() {
        let f = Fixture::new();
        let engine = f.engine();
        let mut interrupted = false;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "replace.after" && !interrupted {
                interrupted = true;
                return Err(Error::new("INJECTED", "fixture interruption"));
            }
            Ok(())
        });
        assert!(
            interrupted,
            "the install stopped before the injected fault: {:?}",
            result.as_ref().err()
        );
        assert!(result.is_err());
        let ledger = engine.load("skycraft").unwrap();
        fs::remove_file(engine.transaction_dir(&ledger).unwrap().join("pre-0")).unwrap();
        assert_eq!(
            engine.repair("skycraft", false).unwrap_err().code,
            "PRE_IMAGE_MISSING"
        );
        assert_eq!(engine.load("skycraft").unwrap().state, State::Applying);
    }
    #[test]
    fn unexplained_terminal_temp_collision_is_never_deleted() {
        let f = Fixture::new();
        let engine = f.engine();
        let ledger = engine.install(f.plan(false), &Fixture::changes()).unwrap();
        let temp = f.game.join(&ledger.plan.writes[0].temp_path);
        fs::write(&temp, b"foreign temporary bytes").unwrap();
        assert_eq!(engine.uninstall("skycraft").unwrap_err().code, "OWNERSHIP");
        assert_eq!(fs::read(temp).unwrap(), b"foreign temporary bytes");
    }
    #[test]
    fn substituted_or_edited_stage_never_replaces_original() {
        for substitute in [true, false] {
            let f = Fixture::new();
            let engine = f.engine();
            let planned = f.plan(false);
            let temporary = f.game.join(&planned.writes[0].temp_path);
            let mut changed = false;
            let result = engine.install_inner(planned, &Fixture::changes(), &mut |step| {
                let point = if substitute {
                    "temp.create.after"
                } else {
                    "replace.before"
                };
                if step == point && !changed {
                    changed = true;
                    if substitute {
                        let foreign = f.root.join("foreign-stage.bin");
                        fs::write(&foreign, b"foreign staging bytes").unwrap();
                        fs::remove_file(&temporary).unwrap();
                        fs::rename(foreign, &temporary).unwrap();
                    } else {
                        fs::write(&temporary, b"foreign staging bytes").unwrap();
                    }
                }
                Ok(())
            });
            assert!(
                changed,
                "the install stopped before the staged file was changed: {:?}",
                result.as_ref().err()
            );
            assert_eq!(result.unwrap_err().code, "OWNERSHIP");
            assert_eq!(
                fs::read(f.game.join("Data/existing.ini")).unwrap(),
                b"original bytes\r\n"
            );
            assert_eq!(fs::read(&temporary).unwrap(), b"foreign staging bytes");
            assert_eq!(engine.load("skycraft").unwrap().state, State::Applying);
        }
    }
    #[test]
    fn installation_owner_is_shared_across_data_directories() {
        let f = Fixture::new();
        let stale_plan = f.plan(false);
        let first = f.engine();
        first.install(f.plan(false), &Fixture::changes()).unwrap();
        let second =
            Engine::with_steam_roots(&f.root.join("second-data"), vec![f.root.join("steam")])
                .unwrap();
        assert!(second.install(stale_plan, &Fixture::changes()).is_err());
        assert_eq!(
            plan(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &f.game,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec![],
                    full_baseline: false
                },
                &Fixture::changes()
            )
            .unwrap_err()
            .code,
            "INSTALLATION_MANAGED"
        );
        first.verify("skycraft", false).unwrap();
        first.uninstall("skycraft").unwrap();
        assert!(!f.game.join(OWNER_MARKER).exists());
    }
    #[test]
    fn confirmation_cannot_restore_a_replacement_transaction() {
        let f = Fixture::new();
        let engine = f.engine();
        let first = engine.install(f.plan(false), &Fixture::changes()).unwrap();
        engine.uninstall("skycraft").unwrap();
        let second = engine.install(f.plan(false), &Fixture::changes()).unwrap();
        assert_ne!(first.plan.transaction_id, second.plan.transaction_id);
        assert_eq!(
            engine
                .uninstall_confirmed("skycraft", &first.plan.transaction_id)
                .unwrap_err()
                .code,
            "PLAN_DRIFT"
        );
        assert_eq!(engine.load("skycraft").unwrap().state, State::Deployed);
        engine.uninstall("skycraft").unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn replacement_retry_preserves_intervening_writer_edits() {
        use std::{
            io::{Seek, SeekFrom, Write},
            os::windows::fs::OpenOptionsExt,
            sync::mpsc,
        };
        let f = Fixture::new();
        let engine = f.engine();
        let file = f.game.join("Data/existing.ini");
        let mut writer = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(1 | 2)
            .open(&file)
            .unwrap();
        let (send, receive) = mpsc::channel();
        let edit = std::thread::spawn(move || {
            // No signal means the install stopped before "replace.before"; the
            // result assertion below then names its error (RV6).
            if receive.recv().is_err() {
                return;
            }
            writer.seek(SeekFrom::Start(0)).unwrap();
            writer.write_all(b"foreign edited settings").unwrap();
            writer.set_len(23).unwrap();
            writer.sync_all().unwrap();
        });
        let mut notified = false;
        let result = engine.install_inner(f.plan(false), &Fixture::changes(), &mut |step| {
            if step == "replace.before" && !notified {
                send.send(()).unwrap();
                notified = true;
            }
            Ok(())
        });
        // Let a waiting writer thread go when the hook never fired; without this
        // the join waited forever (an elevated SSH run hung here for 35 minutes).
        drop(send);
        edit.join().unwrap();
        assert_eq!(result.unwrap_err().code, "TOUCHED_DRIFT");
        assert_eq!(fs::read(&file).unwrap(), b"foreign edited settings");
    }
    #[test]
    fn fault_at_every_install_and_restore_step_recovers() {
        fault_matrix(false, None);
    }
    /// The same matrix with player-installed files kept in place: no crash point
    /// or repair ever writes, owns or removes them.
    #[test]
    fn fault_at_every_step_with_kept_in_place_files_never_touches_them() {
        fault_matrix(true, None);
    }
    #[test]
    fn fault_at_every_game_addition_restore_step_recovers() {
        fault_matrix(false, Some(false));
        fault_matrix(false, Some(true));
    }
    fn edit_debug_addition(f: &Fixture) {
        let path = f.game.join("Debug.log");
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, b"edited").unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(time))
            .unwrap();
    }
    #[test]
    fn crash_after_removal_refusal_never_repins_and_deletes_the_edit() {
        let golden = Fixture::new();
        let engine = golden.engine();
        engine
            .install(golden.plan(false), &Fixture::changes())
            .unwrap();
        fs::write(golden.game.join("Debug.log"), b"before").unwrap();
        let mut labels = Vec::new();
        let mut edit = true;
        engine
            .uninstall_additions_inner("skycraft", true, &mut |label| {
                if edit && label == "game-addition.remove.before" {
                    edit = false;
                    edit_debug_addition(&golden);
                }
                labels.push(label.to_owned());
                Ok(())
            })
            .unwrap();
        let mut covered = 0;
        for (fault, label) in labels.iter().enumerate().filter(|(_, label)| {
            label.contains("game-addition-Debug.log-kept")
                || label.contains("game-additions-finalized")
                || label.contains("owner-release")
                || label.contains("owner.remove")
                || label.contains("journal.restored")
                || label.as_str() == "restore.verified"
        }) {
            let f = Fixture::new();
            let engine = f.engine();
            engine.install(f.plan(false), &Fixture::changes()).unwrap();
            fs::write(f.game.join("Debug.log"), b"before").unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "deploy::tests::crash_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env("NOSBLOX_DATA_DIR", &f.data)
                .env("NOSBLOX_TEST_FIXTURE", &f.root)
                .env("NOSBLOX_TEST_FAULT", fault.to_string())
                .env("NOSBLOX_TEST_DIRECTION", "restore")
                .env("NOSBLOX_TEST_ADDITIONS", "remove")
                .env("NOSBLOX_TEST_EDIT_ADDITION", "1")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(81), "{fault} {label}");
            let restored = engine.repair("skycraft", false).unwrap();
            assert_eq!(restored.state, State::Restored, "{fault} {label}");
            assert_eq!(
                fs::read(f.game.join("Debug.log")).unwrap(),
                b"edited",
                "{fault} {label}"
            );
            assert!(restored.unowned_additions[0].removal_refused);
            assert!(!f.game.join(OWNER_MARKER).exists());
            engine.verify("skycraft", false).unwrap();
            covered += 1;
        }
        assert!(covered >= 4);
        eprintln!("FAULT_COVERAGE removal refusal: {covered} real child-process exits");
    }
    fn fault_matrix(kept: bool, additions: Option<bool>) {
        let plan = |f: &Fixture| {
            if kept {
                f.plan_kept(false)
            } else {
                f.plan(false)
            }
        };
        let prepare = |f: &Fixture| {
            if kept {
                f.add_kept();
            }
        };
        for restore in [false, true] {
            if additions.is_some() && !restore {
                continue;
            }
            let golden = Fixture::new();
            prepare(&golden);
            let engine = golden.engine();
            let mut labels = Vec::new();
            if restore {
                engine.install(plan(&golden), &Fixture::changes()).unwrap();
                if additions.is_some() {
                    play_additions(&golden);
                }
                engine
                    .uninstall_additions_inner("skycraft", additions == Some(true), &mut |label| {
                        labels.push(label.to_owned());
                        Ok(())
                    })
                    .unwrap();
            } else {
                engine
                    .install_inner(plan(&golden), &Fixture::changes(), &mut |label| {
                        labels.push(label.to_owned());
                        Ok(())
                    })
                    .unwrap();
            }
            assert!(labels.len() > 40);
            for (fault, label) in labels.iter().enumerate() {
                let f = Fixture::new();
                prepare(&f);
                let times = if kept { f.kept_times() } else { Vec::new() };
                let engine = f.engine();
                if restore {
                    engine.install(plan(&f), &Fixture::changes()).unwrap();
                    if additions.is_some() {
                        play_additions(&f);
                    }
                }
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "deploy::tests::crash_child",
                        "--ignored",
                        "--nocapture",
                    ])
                    .env("NOSBLOX_DATA_DIR", &f.data)
                    .env("NOSBLOX_TEST_FIXTURE", &f.root)
                    .env("NOSBLOX_TEST_FAULT", fault.to_string())
                    .env(
                        "NOSBLOX_TEST_DIRECTION",
                        if restore { "restore" } else { "deploy" },
                    )
                    .env("NOSBLOX_TEST_KEPT", if kept { "1" } else { "0" })
                    .env(
                        "NOSBLOX_TEST_ADDITIONS",
                        match additions {
                            None => "none",
                            Some(false) => "preserve",
                            Some(true) => "remove",
                        },
                    )
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .unwrap();
                assert_eq!(
                    status.code(),
                    Some(81),
                    "did not crash at {} ({})",
                    fault,
                    label
                );
                let repaired = engine
                    .repair("skycraft", false)
                    .unwrap_or_else(|e| panic!("recovery failed at {fault} {label}: {e}"));
                // A crash before the first restore-intent commit legitimately stays deployed.
                assert!(matches!(repaired.state, State::Restored | State::Deployed));
                engine.verify("skycraft", false).unwrap();
                if kept {
                    f.assert_kept(&times);
                }
                if repaired.state == State::Deployed {
                    engine
                        .uninstall_with_game_additions("skycraft", additions == Some(true))
                        .unwrap();
                    engine.verify("skycraft", false).unwrap();
                }
                if let Some(remove) = additions {
                    let completed = engine.load("skycraft").unwrap();
                    assert_eq!(
                        completed.unowned_additions.len(),
                        if remove { 0 } else { 4 },
                        "{fault} {label}"
                    );
                    assert!(!f.game.join(OWNER_MARKER).exists());
                }
                if kept {
                    f.assert_kept(&times);
                }
            }
            eprintln!(
                "FAULT_COVERAGE {}{} {:?}: {} real child-process exits",
                if restore { "restore" } else { "install" },
                if kept { " with kept files" } else { "" },
                additions,
                labels.len()
            );
        }
    }
    #[test]
    #[ignore = "Test-only child process driven by fault matrix"]
    fn crash_child() {
        let root = PathBuf::from(std::env::var_os("NOSBLOX_TEST_FIXTURE").unwrap());
        assert!(root.starts_with(std::env::temp_dir()));
        assert!(
            root.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("nosblox-fixture-")
        );
        let f = Fixture {
            game: root.join("steam/steamapps/common/FixtureSkyrim"),
            data: root.join("data"),
            root,
        };
        let engine = f.engine();
        let fault = std::env::var("NOSBLOX_TEST_FAULT")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let mut index = 0;
        let mut edit_addition = std::env::var("NOSBLOX_TEST_EDIT_ADDITION").as_deref() == Ok("1");
        let mut hook = |label: &str| {
            if edit_addition && label == "game-addition.remove.before" {
                edit_addition = false;
                edit_debug_addition(&f);
            }
            if index == fault {
                std::process::exit(81);
            }
            index += 1;
            Ok(())
        };
        if std::env::var("NOSBLOX_TEST_DIRECTION").unwrap() == "restore" {
            engine
                .uninstall_additions_inner(
                    "skycraft",
                    std::env::var("NOSBLOX_TEST_ADDITIONS").as_deref() == Ok("remove"),
                    &mut hook,
                )
                .unwrap();
        } else {
            let planned = if std::env::var("NOSBLOX_TEST_KEPT").as_deref() == Ok("1") {
                f.plan_kept(false)
            } else {
                f.plan(false)
            };
            engine
                .install_inner(planned, &Fixture::changes(), &mut hook)
                .unwrap();
        }
        std::process::exit(82);
    }
}

// The CLI operation lock also protects Mac port and catalog commands. Keep its
// exclusion/release test on Mac independently of the Windows passthrough fixtures.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn lock_is_exclusive() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).unwrap();
            }
        }
        let root = Temp(
            std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("nosblox-operation-lock-{}", util::unique_id())),
        );
        let engine = Engine::with_steam_roots(&root.0, vec![]).unwrap();
        let lock = engine.lock().unwrap();
        assert!(engine.lock().is_err());
        drop(lock);
        assert!(engine.lock().is_ok());
    }
}

#[cfg(test)]
#[path = "tv6_tests.rs"]
mod tv6_tests;
