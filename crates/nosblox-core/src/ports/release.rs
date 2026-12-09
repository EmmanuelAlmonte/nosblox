//! `execution: pinned-release` entries under the ports supervisor (ports-m4.md,
//! "Amendment: pinned releases (HX11, 2026-11-19)"; hub-redesign.md D4, D5).
//!
//! An entry's pinned upstream release is:
//! - **admitted** first: a port-model entry whose required game is on the
//!   online/anti-cheat policy list, or is not in the registry, is refused before
//!   anything is read, cached, unpacked or started ([`admit`]);
//! - **obtained** only through the existing content-addressed cache: a file the
//!   player picked or left in Downloads with the pinned size and SHA-256
//!   ([`import_files`]), or the CLI's existing `direct` HTTPS path. This module
//!   has no network code;
//! - **unpacked** by the existing guarded zip and 7z readers into
//!   `<data>/ports/<package>/release/<artifact sha256>/` only, through a temp
//!   sibling that is renamed into place. The record of every file (path, size,
//!   SHA-256, format, approval reasons, stamp) is written beside the folder last;
//!   a folder without a valid record is never trusted ([`setup`]);
//! - **approved** per hash by the player: every file the content or name rule
//!   calls native, runnable or a container, and always the run target
//!   ([`approve`]). A new hash needs a new approval; the blocklist is checked at
//!   set-up, approval, planning and again in the session host;
//! - **run** as the manifest's run target for this platform only, with its
//!   argument vector and the working directory set to its unpacked folder, under
//!   the ports supervisor's Job Object ([`plan_play`], [`start`], [`host_session`],
//!   [`stop`]). Windows only in this build.
//!
//! The program owns its simulation, saves and networking. nosblox starts and stops
//! it and never forwards its traffic.

use super::session::{self, HostProbe, Phase, StateError};
use crate::{
    Error, Result,
    cache::{self, ArtifactPin, Cache, Provenance},
    catalog::{
        self, AcceptedFile, Kind, PINNED_RELEASE, Package, PinnedRelease, Platform, Registry,
        ReleaseArtifact, ReleaseRun,
    },
    components::{self, ArchiveFormat, ArchiveMember},
    inspect::{self, Analysis, Format},
    reports::{ReportStore, Stored},
    trust::{NativeArtifact, TrustStore},
    userfiles, util,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

pub const RECORD_SCHEMA: &str = "nosblox-release-unpacked/v1";
pub const PLAN_SCHEMA: &str = "nosblox-release-plan/v1";
pub const SESSION_SCHEMA: &str = "nosblox-release-session-plan/v1";
pub const STATE_SCHEMA: &str = "nosblox-release-session-state/v1";
pub const POINTER_SCHEMA: &str = "nosblox-release-current-session/v1";
pub const DEFAULT_STOP_GRACE: Duration = Duration::from_secs(15);
/// Most entries a release folder may hold when it is checked before a launch.
pub const MAX_SCAN_ENTRIES: usize = 65_536;
/// Deepest folder nesting checked before a launch.
pub const MAX_SCAN_DEPTH: usize = 64;
/// Bytes of an unrecorded or changed file read to classify it by content.
pub const CLASSIFY_PREFIX_BYTES: u64 = 64 * 1024;
/// Most files a Downloads folder scan looks at.
pub const MAX_DOWNLOAD_ENTRIES: usize = 10_000;
pub const OWNERSHIP: &str =
    "the release's run target started by nosblox and its Job-inherited descendants; nothing else";
/// Names that run as native code on Windows or macOS, whatever their content.
pub const NATIVE_SUFFIXES: [&str; 11] = [
    ".exe", ".dll", ".sys", ".ocx", ".asi", ".so", ".dylib", ".bundle", ".node", ".efi", ".drv",
];
/// Containers that may hold native code or classes.
pub const CONTAINER_SUFFIXES: [&str; 3] = [".zip", ".jar", ".7z"];
/// Why a file needs the player's approval (`UnpackedFile.approval`).
pub const REASONS: [&str; 6] = [
    "run-target",
    "native-code",
    "container",
    "native-name",
    "script-name",
    "partial-analysis",
];
const MAX_RECORD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_STATE_BYTES: u64 = 1024 * 1024;
const POLL: Duration = Duration::from_millis(50);
/// How long `start` waits for the session host to report the program started.
const HOST_WAIT: Duration = Duration::from_secs(60);
/// How long the host and `stop` wait for an ended Job to empty.
const TERMINATE_WAIT: Duration = Duration::from_secs(10);
/// Written by `stop` before it asks the program to close (Windows sessions only).
#[cfg_attr(not(windows), allow(dead_code))]
const STOP_FLAG: &str = "stop-requested";
/// Written by `stop` just before it ends the Job Object.
#[cfg_attr(not(windows), allow(dead_code))]
const JOB_ENDED_MARKER: &str = "job-ended";
const UNPACK_PREFIX: &str = ".unpack-";
const DISCARD_PREFIX: &str = ".discard-";
const REMOVE_PREFIX: &str = ".remove-";

fn changed(message: impl Into<String>) -> Error {
    Error::new("RELEASE_CHANGED", message)
}

// ---------------------------------------------------------------------------
// Layout

/// `<data>/ports/<package>/…` for a pinned release.
#[derive(Clone, Debug)]
pub struct ReleaseLayout {
    pub data_dir: PathBuf,
    pub package: String,
}

impl ReleaseLayout {
    /// The same data-folder and package-id rules as the local-dev layout.
    pub fn new(data_dir: &Path, package: &str) -> Result<Self> {
        let layout = session::Layout::new(data_dir, package)?;
        Ok(Self {
            data_dir: layout.data_dir,
            package: layout.package,
        })
    }
    pub fn port_dir(&self) -> PathBuf {
        self.data_dir.join("ports").join(&self.package)
    }
    /// Every unpacked folder, its record and every leftover live here.
    pub fn release_dir(&self) -> PathBuf {
        self.port_dir().join("release")
    }
    pub fn unpacked_dir(&self, sha256: &str) -> PathBuf {
        self.release_dir().join(sha256)
    }
    pub fn record_path(&self, sha256: &str) -> PathBuf {
        self.release_dir().join(format!("{sha256}.json"))
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.port_dir().join("sessions")
    }
    fn pointer(&self) -> PathBuf {
        self.port_dir().join("release-session.json")
    }
    fn rel(&self, tail: &str) -> String {
        format!("ports/{}/{tail}", self.package)
    }
    /// An existing declared path, every component checked for links.
    fn existing(&self, tail: &str) -> Result<PathBuf> {
        util::safe_join(&self.data_dir, &self.rel(tail))
    }
}

// ---------------------------------------------------------------------------
// Admission and the run target

/// The pinned release of a port-model entry, or `NOT_A_PINNED_RELEASE`.
pub fn release_of(package: &Package) -> Result<&PinnedRelease> {
    match &package.release {
        Some(release) if package.kind == Kind::Port && release.execution == PINNED_RELEASE => {
            Ok(release)
        }
        _ => Err(Error::new(
            "NOT_A_PINNED_RELEASE",
            format!(
                "{} is not a pinned release (execution: {PINNED_RELEASE})",
                package.id
            ),
        )),
    }
}

/// Admission of a pinned release, before anything else happens. Every required
/// game must be a registry game, and none may be on the online/anti-cheat policy
/// list, whatever its role. An unknown game fails closed (`UNKNOWN_GAME`).
pub fn admit(package: &Package, registry: &Registry) -> Result<()> {
    release_of(package)?;
    for requirement in &package.requires.games {
        let game = registry.game(&requirement.game_id).map_err(|_| {
            Error::new(
                "UNKNOWN_GAME",
                format!(
                    "{} needs {}, which is not in nosblox's game registry; nothing was set up",
                    package.id, requirement.game_id
                ),
            )
        })?;
        if game.policy.online_anti_cheat {
            return Err(policy_refused(
                package,
                &requirement.game_id,
                &game.policy.notes,
            ));
        }
    }
    Ok(())
}

/// Admission for every port-model entry (also `local-dev`): a required game on
/// the online/anti-cheat policy list is refused, top-level or in a content mode,
/// unless it is a registered read-only content source used in that role (Black
/// Ops 2 for BO2Rust, ports-m4.md P4.1). Pinned releases also need [`admit`].
pub fn admit_port_games(package: &Package, registry: &Registry) -> Result<()> {
    let modes = package
        .port
        .iter()
        .flat_map(|port| &port.content_modes)
        .flat_map(|mode| &mode.requires);
    for requirement in package.requires.games.iter().chain(modes) {
        let Ok(game) = registry.game(&requirement.game_id) else {
            continue;
        };
        let read_only =
            requirement.role == "content-source" && game.content_source.as_ref().is_some();
        if game.policy.online_anti_cheat && !read_only {
            return Err(policy_refused(
                package,
                &requirement.game_id,
                &game.policy.notes,
            ));
        }
    }
    Ok(())
}

fn policy_refused(package: &Package, game: &str, notes: &str) -> Error {
    Error::new(
        "POLICY_REFUSED",
        format!(
            "{} is refused: it needs {game}, an online/anti-cheat title ({notes}). nosblox never runs software for these games",
            package.id
        ),
    )
}

/// The platform this build runs on, if pinned releases know it.
pub fn this_platform() -> Option<Platform> {
    if cfg!(windows) {
        Some(Platform::Windows)
    } else if cfg!(target_os = "macos") {
        Some(Platform::Macos)
    } else {
        None
    }
}

/// The run target of one platform and the release files that platform uses.
#[derive(Clone, Debug)]
pub struct Target<'a> {
    pub platform: Platform,
    pub run: &'a ReleaseRun,
    pub artifacts: Vec<&'a ReleaseArtifact>,
}

impl Target<'_> {
    /// The artifact whose unpacked folder holds the run target.
    pub fn run_artifact(&self) -> Result<&ReleaseArtifact> {
        self.artifacts
            .iter()
            .copied()
            .find(|artifact| artifact.id == self.run.artifact)
            .ok_or_else(|| Error::new("RELEASE_CONTRACT", "The run target names no artifact"))
    }
}

pub fn target(package: &Package, platform: Platform) -> Result<Target<'_>> {
    let release = release_of(package)?;
    let run = release
        .run
        .iter()
        .find(|run| run.platform == platform)
        .ok_or_else(|| {
            Error::new(
                "UNSUPPORTED_PLATFORM",
                format!("{} has no run target for {}", package.id, platform.as_str()),
            )
        })?;
    let artifacts: Vec<_> = release
        .artifacts
        .iter()
        .filter(|artifact| artifact.platform.is_none_or(|p| p == platform))
        .collect();
    let target = Target {
        platform,
        run,
        artifacts,
    };
    target.run_artifact()?;
    // The existing cache and guarded readers hold an archive in memory and stop
    // at their bounds; a larger pin cannot be obtained or unpacked yet.
    for artifact in &target.artifacts {
        if artifact.size > cache::MAX_ARTIFACT_BYTES {
            return Err(Error::new(
                "RELEASE_TOO_LARGE",
                format!(
                    "{} is {} bytes; nosblox's cache and archive readers take at most {} bytes, so it cannot be set up",
                    artifact.filename,
                    artifact.size,
                    cache::MAX_ARTIFACT_BYTES
                ),
            ));
        }
    }
    Ok(target)
}

fn current_target(package: &Package) -> Result<Target<'_>> {
    let platform = this_platform().ok_or_else(|| {
        Error::new(
            "UNSUPPORTED_PLATFORM",
            "Pinned releases run on Windows and macOS only",
        )
    })?;
    target(package, platform)
}

fn format_of(artifact: &ReleaseArtifact) -> Result<ArchiveFormat> {
    match artifact.format.as_str() {
        "zip" => Ok(ArchiveFormat::Zip),
        "7z" => Ok(ArchiveFormat::SevenZip),
        other => Err(Error::new(
            "RELEASE_CONTRACT",
            format!("Unknown release format {other:?}"),
        )),
    }
}

// ---------------------------------------------------------------------------
// Classification: which files need the player's approval

/// A cheap identity of a file on disk: size, modification time and the file
/// system's own file id. A change makes the drift check hash the file again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Stamp {
    pub size: u64,
    pub modified_ns: u64,
    pub volume: u64,
    pub index: u64,
}

fn stamp_of_file(file: &File) -> Result<Stamp> {
    let metadata = file.metadata()?;
    let identity = util::file_identity(file)?;
    Ok(Stamp {
        size: metadata.len(),
        modified_ns: metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
            .unwrap_or(0),
        volume: identity.volume,
        index: identity.index,
    })
}

/// One unpacked file as recorded at set-up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UnpackedFile {
    /// Relative to the unpacked folder, `/`-separated.
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// The capability report's format id (`pe`, `zip`, `unknown`, …).
    pub format: String,
    /// Why the player must approve this hash ([`REASONS`]); empty for data.
    pub approval: Vec<String>,
    /// Set once the file is on disk; absent only while planning from the cache.
    pub stamp: Option<Stamp>,
}

impl UnpackedFile {
    pub fn needs_approval(&self) -> bool {
        !self.approval.is_empty()
    }
}

fn lower_suffix(path: &str, suffixes: &[&str]) -> bool {
    let lower = path.to_ascii_lowercase();
    suffixes.iter().any(|suffix| lower.ends_with(suffix))
}

/// The name part of the rule: native, script or container names.
fn name_reasons(path: &str) -> Vec<String> {
    let mut reasons = vec![];
    if lower_suffix(path, &NATIVE_SUFFIXES) {
        reasons.push("native-name".to_owned());
    }
    if lower_suffix(path, &catalog::SCRIPT_SUFFIXES) {
        reasons.push("script-name".to_owned());
    }
    if lower_suffix(path, &CONTAINER_SUFFIXES) {
        reasons.push("container".to_owned());
    }
    reasons
}

/// The content part: native code and classes by format, containers that may hold
/// them, and any analysed format whose analysis is not complete.
fn content_reasons(report: &inspect::Report) -> Vec<String> {
    let mut reasons = vec![];
    match report.format {
        Format::Pe | Format::Class | Format::Macho | Format::Elf => {
            reasons.push("native-code".to_owned())
        }
        Format::Zip | Format::Sevenz => reasons.push("container".to_owned()),
        Format::Unknown => {}
    }
    if report.format != Format::Unknown && report.analysis != Analysis::Full {
        reasons.push("partial-analysis".to_owned());
    }
    reasons
}

fn merge(mut reasons: Vec<String>, more: Vec<String>) -> Vec<String> {
    for reason in more {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
    reasons.sort_by_key(|reason| REASONS.iter().position(|known| known == reason));
    reasons
}

/// One member's record entry and, when it needs approval, its capability report.
struct Classified {
    file: UnpackedFile,
    report: Option<inspect::Report>,
}

/// Every member classified, sorted by path. The run target must be one of them
/// and be this platform's native program by content.
fn classify(members: &[ArchiveMember], run: Option<(&str, Platform)>) -> Result<Vec<Classified>> {
    let mut files = vec![];
    let mut found_exe = false;
    for member in members {
        let report = inspect::analyze(&member.path, &member.bytes);
        // An empty file holds no code; it has no hash to approve. Once it gains
        // content, its stamp changes and the name and content rule refuse it.
        let mut reasons = if member.bytes.is_empty() {
            vec![]
        } else {
            merge(name_reasons(&member.path), content_reasons(&report))
        };
        if let Some((exe, platform)) = run
            && member.path == exe
        {
            let native = match platform {
                Platform::Windows => report.format == Format::Pe,
                Platform::Macos => report.format == Format::Macho,
            };
            if !native {
                return Err(Error::new(
                    "RELEASE_CONTRACT",
                    format!(
                        "The run target {exe} is not a {} program by content (format {})",
                        platform.as_str(),
                        report.format.id()
                    ),
                ));
            }
            found_exe = true;
            reasons = merge(vec!["run-target".to_owned()], reasons);
        }
        files.push(Classified {
            file: UnpackedFile {
                path: member.path.clone(),
                size: member.bytes.len() as u64,
                sha256: member.sha256.clone(),
                format: report.format.id().to_owned(),
                stamp: None,
                approval: reasons.clone(),
            },
            report: (!reasons.is_empty()).then_some(report),
        });
    }
    if let Some((exe, _)) = run
        && !found_exe
    {
        return Err(Error::new(
            "RELEASE_CONTRACT",
            format!("The release has no file {exe} (the manifest's run target)"),
        ));
    }
    files.sort_by(|a, b| a.file.path.cmp(&b.file.path));
    Ok(files)
}

/// The pinned archive from the cache, its bytes checked against the pin, read by
/// the existing guarded reader (traversal, absolute and drive paths, links and
/// reparse entries, entry count, total and per-file size, duplicate and
/// case-colliding names are refused there).
fn read_pinned_archive(cached: &Path, artifact: &ReleaseArtifact) -> Result<Vec<ArchiveMember>> {
    let bytes = cache::read_local(cached)?;
    if bytes.len() as u64 != artifact.size || util::sha256(&bytes) != artifact.sha256 {
        return Err(Error::new(
            "CACHE_CORRUPT",
            format!(
                "The cached {} differs from its pin ({} bytes, sha256 {}); it was left as it is",
                artifact.filename, artifact.size, artifact.sha256
            ),
        ));
    }
    components::read_archive_bytes(&bytes, format_of(artifact)?)
}

// ---------------------------------------------------------------------------
// Cache and manual acquisition

/// `<data>/cache/<sha256>` when it holds a file of the pinned size. Its hash is
/// checked again whenever it is read for unpacking.
pub fn cached(data_dir: &Path, artifact: &ReleaseArtifact) -> Result<Option<PathBuf>> {
    let path = data_dir.join("cache").join(&artifact.sha256);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == artifact.size => {
            util::reject_link(&path)?;
            Ok(Some(path))
        }
        Ok(_) => Err(Error::new(
            "CACHE_CORRUPT",
            format!(
                "The cache entry for {} is not a regular file of {} bytes; it was left as it is",
                artifact.filename, artifact.size
            ),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The pin the existing cache import checks (exact bytes and SHA-256).
pub fn pin_of(artifact: &ReleaseArtifact, acquired_by: &str) -> ArtifactPin {
    ArtifactPin {
        filename: artifact.filename.clone(),
        size: artifact.size,
        sha256: artifact.sha256.clone(),
        provenance: Provenance {
            acquired_by: acquired_by.to_owned(),
            source_url: artifact.source_url.clone(),
            acquired_on: artifact.checked_on.clone(),
        },
    }
}

/// One artifact placed into the cache from a local file.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Obtained {
    pub artifact: String,
    pub filename: String,
    pub from: PathBuf,
    pub cached: PathBuf,
}

/// Manual acquisition (and a direct file the player already has): each artifact
/// of this platform that is not cached yet is looked for in `files` and in the
/// top level of each of `dirs` (the Downloads folder), by its pinned size, then
/// imported through the existing cache import, which checks exact bytes and
/// SHA-256. Files of another size are never opened. Nothing is downloaded.
pub fn import_files(
    package: &Package,
    data_dir: &Path,
    files: &[PathBuf],
    dirs: &[PathBuf],
) -> Result<Vec<Obtained>> {
    admit(package, &Registry::bundled()?)?;
    let target = current_target(package)?;
    TrustStore::new(data_dir)?.check_hashes(&archive_hashes(&target))?;
    let mut candidates: Vec<PathBuf> = files.to_vec();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten().take(MAX_DOWNLOAD_ENTRIES) {
            let name = entry.file_name();
            if name.to_str().is_none_or(crate::setup::is_partial_download) {
                continue;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                candidates.push(entry.path());
            }
        }
    }
    let mut obtained = vec![];
    for artifact in &target.artifacts {
        if cached(data_dir, artifact)?.is_some() {
            continue;
        }
        for candidate in &candidates {
            let Ok(metadata) = fs::symlink_metadata(candidate) else {
                continue;
            };
            if !metadata.is_file() || metadata.len() != artifact.size {
                continue;
            }
            if util::sha256_file(candidate).ok().as_deref() != Some(artifact.sha256.as_str()) {
                continue;
            }
            let path = Cache::new(data_dir)?.import(
                candidate,
                &pin_of(artifact, "the player (local file with the pinned bytes)"),
            )?;
            obtained.push(Obtained {
                artifact: artifact.id.clone(),
                filename: artifact.filename.clone(),
                from: candidate.clone(),
                cached: path,
            });
            break;
        }
    }
    Ok(obtained)
}

fn archive_hashes(target: &Target<'_>) -> Vec<String> {
    target
        .artifacts
        .iter()
        .map(|artifact| artifact.sha256.clone())
        .collect()
}

/// What the player does to obtain one artifact by hand.
pub fn manual_steps(artifact: &ReleaseArtifact) -> String {
    format!(
        "Download {} ({} bytes) from {} and leave it in your Downloads folder as it is; nosblox finds it by its size and checks its SHA-256",
        artifact.filename, artifact.size, artifact.source_url
    )
}

// ---------------------------------------------------------------------------
// Records

/// `release/<sha256>.json`: what one artifact unpacked to. Written last; the
/// folder is trusted only while this record is valid.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UnpackRecord {
    pub schema: String,
    pub package: String,
    pub artifact: String,
    pub sha256: String,
    pub size: u64,
    pub format: String,
    pub files: Vec<UnpackedFile>,
}

/// The valid record of `artifact` with its folder present, `None` without one.
/// A record that does not describe exactly this artifact is `RELEASE_RECORD`.
pub fn read_record(
    layout: &ReleaseLayout,
    artifact: &ReleaseArtifact,
) -> Result<Option<UnpackRecord>> {
    let path = layout.record_path(&artifact.sha256);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let path = layout.existing(&format!("release/{}.json", artifact.sha256))?;
    let bytes = read_bounded(&path, MAX_RECORD_BYTES, "RELEASE_RECORD")?;
    let record: UnpackRecord = serde_json::from_slice(&bytes)
        .map_err(|error| Error::new("RELEASE_RECORD", format!("{}: {error}", path.display())))?;
    let mut seen = BTreeSet::new();
    let invalid = record.schema != RECORD_SCHEMA
        || record.package != layout.package
        || record.artifact != artifact.id
        || record.sha256 != artifact.sha256
        || record.size != artifact.size
        || record.format != artifact.format
        || record.files.iter().any(|file| {
            util::validate_rel(&file.path).is_err()
                || !seen.insert(file.path.to_ascii_uppercase())
                || !util::valid_hash(&file.sha256)
                || file.stamp.is_none()
                || file
                    .approval
                    .iter()
                    .any(|reason| !REASONS.contains(&reason.as_str()))
        });
    if invalid {
        return Err(Error::new(
            "RELEASE_RECORD",
            format!(
                "The record of {} does not describe this pinned file; run setup again",
                artifact.filename
            ),
        ));
    }
    match fs::symlink_metadata(layout.unpacked_dir(&artifact.sha256)) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            layout.existing(&format!("release/{}", artifact.sha256))?;
            Ok(Some(record))
        }
        Ok(_) => Err(Error::new(
            "RELEASE_RECORD",
            "The unpacked folder is not a plain folder; run setup again",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What is set up under `<data>/ports/<package>/release/`, read raw for the
/// updates view (`hub::updates`): the `(artifact id, archive SHA-256)` of every
/// unpack record that names its own file and package and has its folder beside
/// it. Read-only. `setup` of a newer pin leaves the older pin's folder, so two
/// pairs may share an artifact id.
pub fn unpacked_pins(data_dir: &Path, package: &str) -> Result<Vec<(String, String)>> {
    let layout = ReleaseLayout::new(data_dir, package)?;
    match fs::symlink_metadata(layout.release_dir()) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error.into()),
    }
    let dir = layout.existing("release")?;
    let mut pins = vec![];
    for entry in fs::read_dir(&dir)?.take(MAX_DOWNLOAD_ENTRIES) {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let Some(sha256) = name
            .strip_suffix(".json")
            .filter(|stem| util::valid_hash(stem))
        else {
            continue;
        };
        let bytes = read_bounded(&dir.join(&name), MAX_RECORD_BYTES, "RELEASE_RECORD")?;
        let record: UnpackRecord = serde_json::from_slice(&bytes)
            .map_err(|error| Error::new("RELEASE_RECORD", format!("release/{name}: {error}")))?;
        if record.schema != RECORD_SCHEMA
            || record.package != layout.package
            || record.sha256 != sha256
        {
            return Err(Error::new(
                "RELEASE_RECORD",
                format!("release/{name} does not describe its own folder"),
            ));
        }
        // A record without its folder is not a set-up.
        if fs::symlink_metadata(layout.unpacked_dir(sha256))
            .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        {
            pins.push((record.artifact, record.sha256));
        }
    }
    pins.sort();
    Ok(pins)
}

fn read_bounded(path: &Path, max: u64, code: &'static str) -> Result<Vec<u8>> {
    util::reject_link(path).map_err(|error| Error::new(code, error.message))?;
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > max {
        return Err(Error::new(
            code,
            format!(
                "{} is not a regular file of at most {max} bytes",
                path.display()
            ),
        ));
    }
    let mut bytes = vec![];
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::new(
            code,
            format!("{} grew past {max} bytes", path.display()),
        ));
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Unpacking

/// Writes `members` into a new temp sibling, renames it to `release/<sha256>/`,
/// stamps every file and writes the record last. `hook` is called at
/// `file-<n>` (after the n-th file), `renamed` and `recorded`; a hook error
/// returns at once without cleanup, as a crash there would. A later setup never
/// trusts what such a crash leaves: a temp folder or a folder without a record.
fn unpack(
    layout: &ReleaseLayout,
    artifact: &ReleaseArtifact,
    mut files: Vec<UnpackedFile>,
    members: &[ArchiveMember],
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<UnpackRecord> {
    let release = layout.existing("release")?;
    let temp = release.join(format!("{UNPACK_PREFIX}{}", util::unique_id()));
    fs::create_dir(&temp)?;
    let canonical = temp.canonicalize()?;
    let by_path: BTreeMap<&str, &ArchiveMember> =
        members.iter().map(|m| (m.path.as_str(), m)).collect();
    for (index, file) in files.iter().enumerate() {
        let member = by_path
            .get(file.path.as_str())
            .ok_or_else(|| Error::new("RELEASE_CONTRACT", "A classified file has no member"))?;
        let path = write_member(&temp, &canonical, &file.path, &member.bytes)?;
        debug_assert!(path.starts_with(&temp));
        hook(&format!("file-{}", index + 1))?;
    }
    let destination = layout.unpacked_dir(&artifact.sha256);
    if fs::symlink_metadata(&destination).is_ok() {
        return Err(Error::new(
            "RELEASE_RECORD",
            format!("{} already exists; run setup again", destination.display()),
        ));
    }
    super::prepared::rename_dir(&temp, &destination)?;
    hook("renamed")?;
    for file in &mut files {
        let path = util::safe_join(&destination, &file.path)?;
        let handle = File::open(&path)?;
        file.stamp = Some(stamp_of_file(&handle)?);
    }
    let record = UnpackRecord {
        schema: RECORD_SCHEMA.into(),
        package: layout.package.clone(),
        artifact: artifact.id.clone(),
        sha256: artifact.sha256.clone(),
        size: artifact.size,
        format: artifact.format.clone(),
        files,
    };
    util::atomic_write(
        &layout.record_path(&artifact.sha256),
        &serde_json::to_vec_pretty(&record)?,
    )?;
    hook("recorded")?;
    Ok(record)
}

/// One member, created new inside `root`: every parent is created inside the
/// fresh folder and checked to resolve inside it; nothing is followed or replaced.
fn write_member(root: &Path, canonical: &Path, rel: &str, bytes: &[u8]) -> Result<PathBuf> {
    util::validate_rel(rel)?;
    let mut current = root.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(Error::new(
                    "ARCHIVE_DUPLICATE",
                    format!("{rel}: a parent is not a folder"),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)?;
            }
            Err(error) => return Err(error.into()),
        }
        util::reject_link(&current)?;
        if !current.canonicalize()?.starts_with(canonical) {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Unpacking left the release folder",
            ));
        }
    }
    current.push(parts[parts.len() - 1]);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&current)?;
    output.write_all(bytes)?;
    output.sync_all()?;
    drop(output);
    if !current.canonicalize()?.starts_with(canonical) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Unpacking left the release folder",
        ));
    }
    Ok(current)
}

/// Moves an untrusted folder aside and deletes it. Returns what is left behind.
fn discard(layout: &ReleaseLayout, path: &Path) -> Result<Option<PathBuf>> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(None);
    }
    let aside = layout
        .release_dir()
        .join(format!("{DISCARD_PREFIX}{}", util::unique_id()));
    super::prepared::rename_dir(path, &aside)?;
    Ok(super::prepared::remove_tree(&aside).err().map(|_| aside))
}

/// Temp, discarded and removed folders an earlier run left in `release/`.
fn leftovers(layout: &ReleaseLayout) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    let Ok(entries) = fs::read_dir(layout.release_dir()) else {
        return Ok(found);
    };
    for entry in entries.flatten().take(MAX_DOWNLOAD_ENTRIES) {
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| {
            [UNPACK_PREFIX, DISCARD_PREFIX, REMOVE_PREFIX]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        }) && entry.file_type()?.is_dir()
        {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

/// One artifact as `setup` left it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpackedSummary {
    pub artifact: String,
    pub sha256: String,
    pub dir: PathBuf,
    pub files: u64,
    pub bytes: u64,
    /// Already unpacked and unchanged: nothing was written.
    pub reused: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupReport {
    pub package: String,
    pub version: String,
    pub platform: Platform,
    pub unpacked: Vec<UnpackedSummary>,
    /// `<artifact id>/<path>` of files the program had written inside a folder that
    /// was unpacked fresh; they were deleted with it (the plan's `setupReplaces`).
    pub replaced: Vec<String>,
    /// Folders a crash or an earlier change left that could not be deleted yet.
    pub leftovers: Vec<PathBuf>,
}

pub fn setup(package: &Package, data_dir: &Path) -> Result<SetupReport> {
    setup_with(package, data_dir, &mut |_| Ok(()))
}

/// [`setup`] with the unpacking test hook (`file-<n>`, `renamed`, `recorded`).
///
/// Order: admission, the run target and size bounds, the blocklist for every
/// pinned archive, every artifact cached (else `ARTIFACT_MISSING`); then, under
/// the entry's lock and with no session running, per artifact: an unchanged
/// trusted folder is kept; anything else there is discarded, the archive is read
/// and checked again, every member's hash is checked against the blocklist and
/// the capability reports are stored before anything is written, then it is
/// unpacked.
pub fn setup_with(
    package: &Package,
    data_dir: &Path,
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<SetupReport> {
    admit(package, &Registry::bundled()?)?;
    let target = current_target(package)?;
    let trust = TrustStore::new(data_dir)?;
    trust.check_hashes(&archive_hashes(&target))?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    // Every artifact is either unpacked and unchanged, or cached, before anything
    // is written.
    let mut work = vec![];
    for artifact in &target.artifacts {
        let exe = (artifact.id == target.run.artifact).then_some(target.run.exe.as_str());
        let trusted = read_record(&layout, artifact)
            .ok()
            .flatten()
            .filter(|record| check_record(&layout, record, exe).is_ok());
        let source = match &trusted {
            Some(_) => None,
            None => Some(cached(data_dir, artifact)?.ok_or_else(|| missing(artifact))?),
        };
        work.push((*artifact, exe, trusted, source));
    }
    cache::reject_link_chain(&layout.port_dir())?;
    fs::create_dir_all(layout.release_dir())?;
    layout.existing("release")?;
    let _lock = util::installation_lock(&layout.port_dir())?;
    if let Some(id) = running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is running; stop it with `nosblox release stop {}` first",
                package.id
            ),
        ));
    }
    let mut left = vec![];
    for path in leftovers(&layout)? {
        if super::prepared::remove_tree(&path).is_err() {
            left.push(path);
        }
    }
    let store = ReportStore::new(data_dir)?;
    let mut unpacked = vec![];
    let mut replaced = vec![];
    for (artifact, exe, trusted, source) in work {
        let (Some(path), None) = (source, &trusted) else {
            if let Some(record) = &trusted {
                unpacked.push(summary(&layout, record, true));
            }
            continue;
        };
        // Read and checked before the old folder goes: a refusal leaves it as it was.
        let members = read_pinned_archive(&path, artifact)?;
        let classified = classify(&members, exe.map(|exe| (exe, target.platform)))?;
        let hashes: Vec<String> = classified.iter().map(|c| c.file.sha256.clone()).collect();
        trust.check_hashes(&hashes)?;
        for report in classified.iter().filter_map(|c| c.report.as_ref()) {
            store.write(report)?;
        }
        // Neither a record nor a folder of this hash is trusted now. What the
        // program wrote inside that folder goes with it; the report names it.
        let dir = layout.unpacked_dir(&artifact.sha256);
        if fs::symlink_metadata(&dir).is_ok() {
            let old = read_record(&layout, artifact).ok().flatten();
            replaced.extend(
                unrecorded_files(&dir, old.as_ref())
                    .into_iter()
                    .map(|path| format!("{}/{path}", artifact.id)),
            );
        }
        let record = layout.record_path(&artifact.sha256);
        if fs::symlink_metadata(&record).is_ok() {
            fs::remove_file(&record)?;
        }
        left.extend(discard(&layout, &dir)?);
        let files = classified.into_iter().map(|c| c.file).collect();
        let record = unpack(&layout, artifact, files, &members, hook)?;
        unpacked.push(summary(&layout, &record, false));
    }
    Ok(SetupReport {
        package: package.id.clone(),
        version: package.version.clone(),
        platform: target.platform,
        unpacked,
        replaced,
        leftovers: left,
    })
}

fn missing(artifact: &ReleaseArtifact) -> Error {
    Error::new(
        "ARTIFACT_MISSING",
        format!(
            "{} is not obtained yet. {}",
            artifact.filename,
            if artifact.acquisition == "manual" {
                manual_steps(artifact)
            } else {
                format!(
                    "Approve its download from {}, or {}",
                    artifact.source_url,
                    manual_steps(artifact)
                )
            }
        ),
    )
}

fn summary(layout: &ReleaseLayout, record: &UnpackRecord, reused: bool) -> UnpackedSummary {
    UnpackedSummary {
        artifact: record.artifact.clone(),
        sha256: record.sha256.clone(),
        dir: layout.unpacked_dir(&record.sha256),
        files: record.files.len() as u64,
        bytes: record.files.iter().map(|file| file.size).sum(),
        reused,
    }
}

// ---------------------------------------------------------------------------
// Drift: the recorded files on disk

/// Checks one unpacked folder against its record:
/// - the run target (when `exe` is given) is a recorded regular file that needs
///   approval;
/// - every file that needs approval is present, not a link and still has its
///   recorded stamp, or, when the stamp changed, its recorded size and SHA-256;
/// - every other recorded file whose stamp changed, and every file the record
///   does not list, must not be native, runnable or a container by name or by
///   its first bytes; one that cannot be read is refused (fail closed);
/// - links and reparse points anywhere in the folder are refused.
///
/// A recorded data file the program deleted is not drift.
pub fn check_record(
    layout: &ReleaseLayout,
    record: &UnpackRecord,
    exe: Option<&str>,
) -> Result<()> {
    let dir = layout.existing(&format!("release/{}", record.sha256))?;
    let remedy = format!(
        "Run `nosblox release setup {} --yes` to unpack the pinned file again, then approve it",
        layout.package
    );
    if let Some(exe) = exe {
        util::validate_rel(exe)?;
        let recorded = record
            .files
            .iter()
            .find(|file| file.path == exe)
            .filter(|file| file.approval.iter().any(|r| r == "run-target"))
            .ok_or_else(|| {
                changed(format!(
                    "The run target {exe} is not in the record. {remedy}"
                ))
            })?;
        let path = util::safe_join(&dir, &recorded.path)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            _ => {
                return Err(changed(format!(
                    "The run target {exe} is missing or not a regular file. {remedy}"
                )));
            }
        }
    }
    let recorded: BTreeMap<String, &UnpackedFile> = record
        .files
        .iter()
        .map(|file| (file.path.to_ascii_uppercase(), file))
        .collect();
    for file in &record.files {
        let path = match util::safe_join(&dir, &file.path) {
            Ok(path) => path,
            Err(error) => {
                return Err(changed(format!(
                    "{}: {}. {remedy}",
                    file.path, error.message
                )));
            }
        };
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => metadata,
            Ok(_) => {
                return Err(changed(format!(
                    "{} is not a regular file now. {remedy}",
                    file.path
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if file.needs_approval() {
                    return Err(changed(format!("{} is missing. {remedy}", file.path)));
                }
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let _ = metadata;
        let handle = File::open(&path)?;
        let stamp = stamp_of_file(&handle)?;
        if Some(&stamp) == file.stamp.as_ref() {
            continue;
        }
        if file.needs_approval() {
            let (size, sha256) = hash_handle(handle)?;
            if size != file.size || sha256 != file.sha256 {
                return Err(changed(format!(
                    "{} changed since setup: recorded {} bytes, sha256 {}; now {size} bytes, sha256 {sha256}. {remedy}",
                    file.path, file.size, file.sha256
                )));
            }
        } else {
            refuse_runnable(&path, &file.path, &remedy)?;
        }
    }
    // Files the record does not list (the program may write data into its folder).
    let mut entries = 0usize;
    let mut pending = vec![(dir.clone(), String::new(), 0usize)];
    while let Some((folder, prefix, depth)) = pending.pop() {
        if depth > MAX_SCAN_DEPTH {
            return Err(changed(format!(
                "{} is nested too deeply to check. {remedy}",
                folder.display()
            )));
        }
        for entry in fs::read_dir(&folder)? {
            entries += 1;
            if entries > MAX_SCAN_ENTRIES {
                return Err(changed(format!(
                    "The release folder holds more than {MAX_SCAN_ENTRIES} entries. {remedy}"
                )));
            }
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(|| {
                changed(format!(
                    "A name in {} is not valid Unicode. {remedy}",
                    folder.display()
                ))
            })?;
            let rel = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let path = entry.path();
            if util::reject_link(&path).is_err() {
                return Err(changed(format!(
                    "{rel} is a link or reparse point. {remedy}"
                )));
            }
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_dir() {
                pending.push((path, rel, depth + 1));
                continue;
            }
            if recorded.contains_key(&rel.to_ascii_uppercase()) {
                continue;
            }
            refuse_runnable(&path, &rel, &remedy)?;
        }
    }
    Ok(())
}

fn hash_handle(mut handle: File) -> Result<(u64, String)> {
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    let mut buffer = vec![0u8; 65536];
    let mut size = 0u64;
    loop {
        let n = handle.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        sha2::Digest::update(&mut hasher, &buffer[..n]);
    }
    Ok((size, format!("{:x}", sha2::Digest::finalize(hasher))))
}

/// A file that is not an approved, recorded program must not be one: refused by
/// name, by its first bytes, or when it cannot be read.
fn refuse_runnable(path: &Path, rel: &str, remedy: &str) -> Result<()> {
    if !name_reasons(rel).is_empty() {
        return Err(changed(format!(
            "{rel} is a program, script or archive that was not approved at setup. {remedy}"
        )));
    }
    let mut prefix = vec![];
    let read =
        File::open(path).and_then(|file| file.take(CLASSIFY_PREFIX_BYTES).read_to_end(&mut prefix));
    if read.is_err() {
        return Err(changed(format!(
            "{rel} cannot be read to check it. {remedy}"
        )));
    }
    let format = inspect::analyze(rel, &prefix).format;
    if matches!(
        format,
        Format::Pe | Format::Class | Format::Macho | Format::Elf | Format::Sevenz | Format::Zip
    ) || prefix.starts_with(b"PK\x03\x04")
    {
        return Err(changed(format!(
            "{rel} holds native code or an archive ({}) that was not approved at setup. {remedy}",
            format.id()
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Plan and approval

/// What a pinned release needs next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    /// A pinned file is not in the cache yet.
    Obtain,
    /// Everything is cached; unpacking is next.
    Setup,
    /// Unpacked; a hash is not approved yet.
    Approve,
    /// Approved and unchanged: Play.
    Ready,
    Running,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObtainItem {
    pub id: String,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub source_url: String,
    pub checked_on: String,
    pub acquired_by: String,
    pub acquisition: String,
    pub format: String,
    pub cached: bool,
    /// Manual acquisition: what the player does.
    pub steps: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpackItem {
    pub artifact: String,
    pub sha256: String,
    pub into: PathBuf,
    pub unpacked: bool,
    pub files: Option<u64>,
    pub bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFileItem {
    pub id: String,
    pub label: String,
    /// The run argument it replaces: `{user-file:<id>}`.
    pub argument: String,
    pub verified: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPlan {
    pub artifact: String,
    /// Relative to the unpacked folder.
    pub exe: String,
    pub exe_path: PathBuf,
    pub working_dir: PathBuf,
    /// As the manifest has them; `{user-file:<id>}` is replaced at launch.
    pub args: Vec<String>,
    pub user_files: Vec<UserFileItem>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalItem {
    /// `<artifact id>/<path in its folder>`.
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub source: String,
    pub format: String,
    pub reasons: Vec<String>,
    pub approved: bool,
    /// Original local consent time (Unix seconds), matched to the exact hash and size.
    pub approved_at: Option<u64>,
    /// Capability ids from the stored report (`network`, `process-start`, …).
    pub capabilities: Vec<String>,
}

/// `release plan --json`: everything the desktop's one consent screen shows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleasePlan {
    pub schema: String,
    pub package: String,
    pub version: String,
    pub title: Option<String>,
    pub entry_kind: Option<String>,
    pub licence_spdx: Option<String>,
    pub repo: String,
    pub platform: Platform,
    pub stage: Stage,
    pub obtain: Vec<ObtainItem>,
    pub unpack: Vec<UnpackItem>,
    pub run: RunPlan,
    /// False until every pinned file is cached: the files to approve are known
    /// only from the archives' contents.
    pub approvals_known: bool,
    pub approvals: Vec<ApprovalItem>,
    /// Folders and files nosblox writes for this entry.
    pub writes: Vec<PathBuf>,
    /// What set-up and removal never touch.
    pub keeps: Vec<String>,
    /// The manifest's runtime-download disclosure (what the program itself may
    /// download when it runs; nosblox does not check those files).
    pub runtime_downloads: RuntimeDownloads,
    /// Files that `setup` would delete because it unpacks a folder fresh: files
    /// the program wrote inside a folder that is not trusted or has drifted.
    pub setup_replaces: Vec<String>,
    /// SHA-256 over the pins, the run target, the runtime-download disclosure and
    /// the approval set; `approve` needs it back (`--expect-plan`). Null until
    /// `approvalsKnown`.
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeDownloads {
    pub declared: bool,
    pub description: String,
    pub sources: Vec<String>,
}

/// Most file names listed in `setupReplaces` and `unrecorded`.
const MAX_LISTED: usize = 1000;

/// Files in `dir` (relative, `/`-separated) that `record` does not list; every
/// file without a record. Bounded; links are listed, never followed.
fn unrecorded_files(dir: &Path, record: Option<&UnpackRecord>) -> Vec<String> {
    let recorded: BTreeSet<String> = record
        .iter()
        .flat_map(|record| &record.files)
        .map(|file| file.path.to_ascii_uppercase())
        .collect();
    let mut found = vec![];
    let mut seen = 0usize;
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SCAN_ENTRIES || found.len() >= MAX_LISTED {
                found.sort();
                return found;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            match fs::symlink_metadata(entry.path()) {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                    pending.push((entry.path(), rel));
                }
                _ if recorded.contains(&rel.to_ascii_uppercase()) => {}
                _ => found.push(rel),
            }
        }
    }
    found.sort();
    found
}

fn artifact_name(artifact: &ReleaseArtifact, path: &str) -> String {
    format!("{}/{path}", artifact.id)
}

struct Inventory<'a> {
    target: Target<'a>,
    /// Per artifact of this platform: its cache entry and trusted record.
    entries: Vec<(&'a ReleaseArtifact, Option<PathBuf>, Option<UnpackRecord>)>,
}

fn inventory<'a>(package: &'a Package, layout: &ReleaseLayout) -> Result<Inventory<'a>> {
    let target = current_target(package)?;
    let mut entries = vec![];
    for artifact in target.artifacts.clone() {
        let cache = cached(&layout.data_dir, artifact)?;
        let record = read_record(layout, artifact).ok().flatten();
        entries.push((artifact, cache, record));
    }
    Ok(Inventory { target, entries })
}

/// The approval set from the records, or, with `read_archives`, from the cached
/// archives in memory when something is not unpacked yet. `None` while a file is
/// not unpacked and not read.
type ApprovalSet<'a> = Vec<(&'a ReleaseArtifact, UnpackedFile, Option<inspect::Report>)>;

fn approval_set<'a>(
    inventory: &Inventory<'a>,
    read_archives: bool,
) -> Result<Option<ApprovalSet<'a>>> {
    let mut set = vec![];
    for (artifact, cache, record) in &inventory.entries {
        let exe = (artifact.id == inventory.target.run.artifact)
            .then_some(inventory.target.run.exe.as_str());
        if let Some(record) = record {
            for file in record.files.iter().filter(|f| f.needs_approval()) {
                set.push((*artifact, file.clone(), None));
            }
            continue;
        }
        let Some(cache) = cache.as_ref().filter(|_| read_archives) else {
            return Ok(None);
        };
        let members = read_pinned_archive(cache, artifact)?;
        for item in classify(&members, exe.map(|e| (e, inventory.target.platform)))? {
            if item.file.needs_approval() {
                set.push((*artifact, item.file, item.report));
            }
        }
    }
    Ok(Some(set))
}

fn native_artifact(artifact: &ReleaseArtifact, file: &UnpackedFile) -> NativeArtifact {
    NativeArtifact {
        name: artifact_name(artifact, &file.path),
        size: file.size,
        sha256: file.sha256.clone(),
        source: artifact.source_url.clone(),
    }
}

fn runtime_downloads(package: &Package) -> RuntimeDownloads {
    RuntimeDownloads {
        declared: package.runtime_downloads,
        description: package.runtime_download_description.clone(),
        sources: package.runtime_download_sources.clone(),
    }
}

fn plan_digest(
    package: &Package,
    target: &Target<'_>,
    approvals: &[ApprovalItem],
) -> Result<String> {
    let mut set: Vec<(&str, u64, &str)> = approvals
        .iter()
        .map(|item| (item.name.as_str(), item.size, item.sha256.as_str()))
        .collect();
    set.sort();
    let pins: Vec<_> = target
        .artifacts
        .iter()
        .map(|a| {
            serde_json::json!([
                a.id,
                a.filename,
                a.size,
                a.sha256,
                a.source_url,
                a.acquisition,
                a.format
            ])
        })
        .collect();
    let canonical = serde_json::json!({
        "schema": PLAN_SCHEMA,
        "package": package.id,
        "version": package.version,
        "platform": target.platform,
        "artifacts": pins,
        "run": [target.run.artifact, target.run.exe, target.run.args],
        "runtimeDownloads": [
            package.runtime_downloads,
            package.runtime_download_description,
            package.runtime_download_sources,
        ],
        "approvals": set,
    });
    Ok(util::sha256(&serde_json::to_vec(&canonical)?))
}

/// Read-only: admission, the run target, the blocklist for the pinned archives,
/// then what is obtained, unpacked, run and approved. Never creates a folder, and
/// never hashes a player's file or rewrites its record: a file that changed since
/// it was checked shows as not verified.
pub fn plan(package: &Package, data_dir: &Path) -> Result<ReleasePlan> {
    plan_with(package, data_dir, &|id, accepted| {
        userfiles::unchanged_path(data_dir, &package.id, id, accepted)
    })
}

/// The player-file resolver: `(user_files id, accepted list) -> verified path`.
pub type UserFileResolver<'a> = dyn Fn(&str, &[AcceptedFile]) -> Result<PathBuf> + 'a;

/// [`plan`] with the player-file resolver as a parameter (test seam).
pub fn plan_with(
    package: &Package,
    data_dir: &Path,
    resolve: &UserFileResolver<'_>,
) -> Result<ReleasePlan> {
    plan_inner(package, data_dir, resolve, true)
}

/// `read_archives`: when a file is cached but not unpacked, read and classify
/// the archive in memory (up to the cache bound) to know the approval set.
/// `status` passes false and stays cheap.
fn plan_inner(
    package: &Package,
    data_dir: &Path,
    resolve: &UserFileResolver<'_>,
    read_archives: bool,
) -> Result<ReleasePlan> {
    admit(package, &Registry::bundled()?)?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let inventory = inventory(package, &layout)?;
    let trust = TrustStore::new(data_dir)?;
    trust.check_hashes(&archive_hashes(&inventory.target))?;
    let store = ReportStore::new(data_dir)?;
    let set = approval_set(&inventory, read_archives)?;
    let approvals_known = set.is_some();
    let mut approvals = vec![];
    for (artifact, file, report) in set.unwrap_or_default() {
        let native = native_artifact(artifact, &file);
        let capabilities = match report {
            Some(report) => Some(report),
            None => match store.read(&file.sha256) {
                Stored::Current(report) => Some(*report),
                _ => None,
            },
        }
        .map(|report| {
            report
                .capabilities
                .iter()
                .map(|finding| finding.id.id().to_owned())
                .collect()
        })
        .unwrap_or_default();
        let approved_at = trust.approval_at(&native)?;
        approvals.push(ApprovalItem {
            approved: approved_at.is_some(),
            approved_at,
            name: native.name,
            size: native.size,
            sha256: native.sha256,
            source: native.source,
            format: file.format,
            reasons: file.approval,
            capabilities,
        });
    }
    let run_artifact = inventory.target.run_artifact()?;
    let working_dir = layout.unpacked_dir(&run_artifact.sha256);
    let mut user_files = vec![];
    for arg in &inventory.target.run.args {
        let Some(id) = catalog::user_file_placeholder(arg) else {
            continue;
        };
        let declared = package
            .user_files
            .iter()
            .find(|file| file.id == id)
            .ok_or_else(|| {
                Error::new(
                    "PATH_ESCAPE",
                    "Run argument names an undeclared player file",
                )
            })?;
        let resolved =
            resolve(id, &declared.accepted).and_then(|path| checked_user_file(id, &path));
        user_files.push(UserFileItem {
            id: id.to_owned(),
            label: declared.label.clone(),
            argument: arg.clone(),
            verified: resolved.is_ok(),
            problem: resolved.err().map(|error| error.to_string()),
        });
    }
    let any_missing = inventory
        .entries
        .iter()
        .any(|(_, cache, record)| cache.is_none() && record.is_none());
    let all_unpacked = inventory
        .entries
        .iter()
        .all(|(_, _, record)| record.is_some());
    let running = running_session(&layout)?.is_some();
    let stage = if running {
        Stage::Running
    } else if any_missing {
        Stage::Obtain
    } else if !all_unpacked {
        Stage::Setup
    } else if approvals.iter().any(|item| !item.approved) {
        Stage::Approve
    } else {
        Stage::Ready
    };
    let digest = if approvals_known {
        Some(plan_digest(package, &inventory.target, &approvals)?)
    } else {
        None
    };
    let mut setup_replaces = vec![];
    for (artifact, _, record) in &inventory.entries {
        let dir = layout.unpacked_dir(&artifact.sha256);
        if fs::symlink_metadata(&dir).is_err() {
            continue;
        }
        let exe = (artifact.id == inventory.target.run.artifact)
            .then_some(inventory.target.run.exe.as_str());
        let fresh = match record {
            Some(record) => check_record(&layout, record, exe).is_err(),
            None => true,
        };
        if fresh {
            setup_replaces.extend(
                unrecorded_files(&dir, record.as_ref())
                    .into_iter()
                    .map(|path| format!("{}/{path}", artifact.id)),
            );
        }
    }
    Ok(ReleasePlan {
        schema: PLAN_SCHEMA.into(),
        package: package.id.clone(),
        version: package.version.clone(),
        title: package.title.clone(),
        entry_kind: package.entry_kind.map(|kind| kind.as_str().to_owned()),
        licence_spdx: package.licence_spdx.clone(),
        repo: package.repo.clone(),
        platform: inventory.target.platform,
        stage,
        obtain: inventory
            .entries
            .iter()
            .map(|(artifact, cache, _)| ObtainItem {
                id: artifact.id.clone(),
                filename: artifact.filename.clone(),
                size: artifact.size,
                sha256: artifact.sha256.clone(),
                source_url: artifact.source_url.clone(),
                checked_on: artifact.checked_on.clone(),
                acquired_by: artifact.acquired_by.clone(),
                acquisition: artifact.acquisition.clone(),
                format: artifact.format.clone(),
                cached: cache.is_some(),
                steps: (artifact.acquisition == "manual").then(|| manual_steps(artifact)),
            })
            .collect(),
        unpack: inventory
            .entries
            .iter()
            .map(|(artifact, _, record)| UnpackItem {
                artifact: artifact.id.clone(),
                sha256: artifact.sha256.clone(),
                into: layout.unpacked_dir(&artifact.sha256),
                unpacked: record.is_some(),
                files: record.as_ref().map(|r| r.files.len() as u64),
                bytes: record
                    .as_ref()
                    .map(|r| r.files.iter().map(|f| f.size).sum()),
            })
            .collect(),
        run: RunPlan {
            artifact: run_artifact.id.clone(),
            exe: inventory.target.run.exe.clone(),
            exe_path: working_dir.join(&inventory.target.run.exe),
            working_dir,
            args: inventory.target.run.args.clone(),
            user_files,
        },
        approvals_known,
        approvals,
        writes: vec![
            data_dir.join("cache"),
            layout.release_dir(),
            layout.sessions_dir(),
            data_dir.join("approvals"),
            data_dir.join("reports"),
        ],
        keeps: vec![
            "Your own files (player files) are only read, never copied or changed".into(),
            "Folders the program writes outside its release folder (saves, settings)".into(),
            "The downloaded files in nosblox's cache".into(),
        ],
        runtime_downloads: runtime_downloads(package),
        setup_replaces,
        digest,
    })
}

/// A player file must be an absolute, regular file that is not a link. The
/// refusal names the requirement, never the path.
fn checked_user_file(id: &str, path: &Path) -> Result<PathBuf> {
    let missing = || {
        Error::new(
            "USER_FILE_MISSING",
            format!("Your file for {id} is not a regular file; check it again"),
        )
    };
    if !path.is_absolute() {
        return Err(missing());
    }
    util::reject_link(path).map_err(|_| missing())?;
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(path.to_owned()),
        _ => Err(missing()),
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveReport {
    pub package: String,
    pub digest: String,
    pub approved: Vec<NativeArtifact>,
}

/// Approves exactly the plan's approval set, only when everything is unpacked
/// and unchanged and the plan's digest is the one the player saw. Approval is
/// consent, not a safety claim; a blocklisted hash cannot be approved.
pub fn approve(
    package: &Package,
    data_dir: &Path,
    expect_digest: &str,
    confirmed: bool,
) -> Result<ApproveReport> {
    let plan = plan(package, data_dir)?;
    if !matches!(plan.stage, Stage::Approve | Stage::Ready) {
        return Err(Error::new(
            "SETUP_REQUIRED",
            format!(
                "Set {} up first (`nosblox release setup {} --yes`); its files are approved after they are unpacked",
                package.id, package.id
            ),
        ));
    }
    let digest = plan.digest.clone().unwrap_or_default();
    if digest != expect_digest {
        return Err(Error::new(
            "PLAN_CHANGED",
            "The files to approve differ from the plan you saw; read the plan again",
        ));
    }
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let inventory = inventory(package, &layout)?;
    check_all(&layout, &inventory)?;
    let trust = TrustStore::new(data_dir)?;
    let artifacts: Vec<NativeArtifact> = approval_set(&inventory, true)?
        .unwrap_or_default()
        .into_iter()
        .map(|(artifact, file, _)| native_artifact(artifact, &file))
        .collect();
    trust.check_hashes(&recorded_hashes(&inventory))?;
    for artifact in &artifacts {
        trust.approve(artifact, confirmed)?;
    }
    Ok(ApproveReport {
        package: package.id.clone(),
        digest,
        approved: artifacts,
    })
}

/// Every pinned archive hash and every recorded file hash.
fn recorded_hashes(inventory: &Inventory<'_>) -> Vec<String> {
    let mut hashes = archive_hashes(&inventory.target);
    for (_, _, record) in &inventory.entries {
        for file in record.iter().flat_map(|record| &record.files) {
            hashes.push(file.sha256.clone());
        }
    }
    hashes
}

/// Every artifact unpacked, trusted and without drift.
fn check_all(layout: &ReleaseLayout, inventory: &Inventory<'_>) -> Result<()> {
    for (artifact, _, record) in &inventory.entries {
        let record = record.as_ref().ok_or_else(|| {
            Error::new(
                "SETUP_REQUIRED",
                format!(
                    "{} is not unpacked; run `nosblox release setup {} --yes`",
                    artifact.filename, layout.package
                ),
            )
        })?;
        let exe = (artifact.id == inventory.target.run.artifact)
            .then_some(inventory.target.run.exe.as_str());
        check_record(layout, record, exe)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sessions

/// One approved file the session host holds open against writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedFile {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub stamp: Stamp,
}

/// `plan.json` of a release session; written by `start`, read by the host.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPlan {
    pub schema: String,
    pub package: String,
    pub version: String,
    pub session_id: String,
    pub job_name: String,
    /// The run artifact's SHA-256: its unpacked folder is the working directory.
    pub run_sha256: String,
    pub working_dir: PathBuf,
    pub exe: PathBuf,
    /// The argument vector as the manifest has it. A `{user-file:<id>}` argument
    /// stays a placeholder here: the host replaces it with the verified path only
    /// in the program's own arguments, so no path of a player's file is written
    /// to the session folder. Never a shell line.
    pub args: Vec<String>,
    /// The declared player files those placeholders name, with their accepted
    /// lists, for the host's check right before it starts the program.
    #[serde(default)]
    pub user_files: Vec<catalog::UserFile>,
    pub locked: Vec<LockedFile>,
    pub approvals: Vec<NativeArtifact>,
    /// Every archive and recorded file hash, checked against the blocklist again.
    pub hashes: Vec<String>,
    pub stop_grace_ms: u64,
}

impl SessionPlan {
    /// Exactly what the host starts.
    pub fn describe(&self) -> Vec<String> {
        vec![
            format!(
                "Session {} for {} {}",
                self.session_id, self.package, self.version
            ),
            format!("Start {} {}", self.exe.display(), self.args.join(" ")),
            format!("Working directory: {}", self.working_dir.display()),
            format!(
                "Before it starts: {} approved files held unchanged, blocklist and approvals checked again",
                self.locked.len()
            ),
            format!(
                "Environment: only {}",
                crate::supervisor::GAME_ENVIRONMENT_ALLOWLIST.join(", ")
            ),
            format!("Ownership: {OWNERSHIP}"),
        ]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlayOptions {
    pub stop_grace: Duration,
}
impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            stop_grace: DEFAULT_STOP_GRACE,
        }
    }
}

fn job_name(package: &str, id: &str) -> String {
    format!("Local\\nosblox-release-{package}-{id}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Checks everything before a launch and builds the exact session; writes nothing
/// and hashes no player file (a file that changed since its check is refused).
pub fn plan_play(package: &Package, data_dir: &Path, options: PlayOptions) -> Result<SessionPlan> {
    plan_play_with(package, data_dir, options, &|id, accepted| {
        userfiles::unchanged_path(data_dir, &package.id, id, accepted)
    })
}

/// [`plan_play`] with the player-file resolver as a parameter (test seam). The
/// resolved path must still be an absolute regular file.
pub fn plan_play_with(
    package: &Package,
    data_dir: &Path,
    options: PlayOptions,
    resolve: &UserFileResolver<'_>,
) -> Result<SessionPlan> {
    admit(package, &Registry::bundled()?)?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let inventory = inventory(package, &layout)?;
    // Keep this before the platform refusal: macOS must still report a revoked
    // hash or damaged store, even though it cannot run pinned-release Play yet.
    TrustStore::new(data_dir)?.check_hashes(&recorded_hashes(&inventory))?;
    if inventory.target.platform != Platform::Windows || !cfg!(windows) {
        return Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Running a pinned release is built for Windows only so far; set-up and approval work, Play does not",
        ));
    }
    if crate::supervisor::is_elevated()? {
        return Err(elevated());
    }
    check_all(&layout, &inventory)?;
    let trust = TrustStore::new(data_dir)?;
    let hashes = recorded_hashes(&inventory);
    trust.check_hashes(&hashes)?;
    let mut approvals = vec![];
    let mut locked = vec![];
    for (artifact, _, record) in &inventory.entries {
        let record = record
            .as_ref()
            .ok_or_else(|| Error::new("SETUP_REQUIRED", "Not unpacked"))?;
        let dir = layout.existing(&format!("release/{}", record.sha256))?;
        for file in record.files.iter().filter(|f| f.needs_approval()) {
            approvals.push(native_artifact(artifact, file));
            locked.push(LockedFile {
                path: util::ordinary_child_path(
                    &util::safe_join(&dir, &file.path)?.canonicalize()?,
                )?,
                size: file.size,
                sha256: file.sha256.clone(),
                stamp: file
                    .stamp
                    .clone()
                    .ok_or_else(|| Error::new("RELEASE_RECORD", "No stamp"))?,
            });
        }
    }
    let missing = trust.missing_approvals(&approvals)?;
    if !missing.is_empty() {
        return Err(Error::new(
            "NATIVE_APPROVAL_REQUIRED",
            format!(
                "Not approved: {}. Approve with `nosblox release approve {} --expect-plan <digest> --yes`; approval is consent, not a safety claim.",
                missing
                    .iter()
                    .map(|a| format!("{} ({} bytes, sha256 {})", a.name, a.size, a.sha256))
                    .collect::<Vec<_>>()
                    .join("; "),
                package.id
            ),
        ));
    }
    let run_artifact = inventory.target.run_artifact()?;
    let working = layout.existing(&format!("release/{}", run_artifact.sha256))?;
    let exe = util::safe_join(&working, &inventory.target.run.exe)?;
    let working_dir = util::ordinary_child_path(&working.canonicalize()?)?;
    let exe = util::ordinary_child_path(&exe.canonicalize()?)?;
    if !exe.starts_with(&working_dir) || !locked.iter().any(|file| file.path == exe) {
        return Err(changed(
            "The run target resolves outside its unpacked folder",
        ));
    }
    // A player file is checked here so Play fails early, but its path is not
    // kept: the plan carries the placeholder and the host resolves it.
    let mut user_files: Vec<catalog::UserFile> = vec![];
    for arg in &inventory.target.run.args {
        match catalog::user_file_placeholder(arg) {
            Some(id) => {
                let declared = package
                    .user_files
                    .iter()
                    .find(|file| file.id == id)
                    .ok_or_else(|| {
                        Error::new(
                            "PATH_ESCAPE",
                            "Run argument names an undeclared player file",
                        )
                    })?;
                checked_user_file(id, &resolve(id, &declared.accepted)?)?;
                if !user_files.iter().any(|file| file.id == id) {
                    user_files.push(declared.clone());
                }
            }
            None if arg.contains(['{', '}']) => {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Unknown run argument placeholder",
                ));
            }
            None => {}
        }
    }
    let args = inventory.target.run.args.clone();
    let session_id = util::unique_id();
    Ok(SessionPlan {
        schema: SESSION_SCHEMA.into(),
        package: package.id.clone(),
        version: package.version.clone(),
        job_name: job_name(&package.id, &session_id),
        session_id,
        run_sha256: run_artifact.sha256.clone(),
        working_dir,
        exe,
        args,
        user_files,
        locked,
        approvals,
        hashes,
        stop_grace_ms: u64::try_from(options.stop_grace.as_millis()).unwrap_or(u64::MAX),
    })
}

fn elevated() -> Error {
    Error::new(
        "ELEVATED_LAUNCH",
        "Launch refused: nosblox is elevated. Run it from a normal, unelevated session; never as administrator.",
    )
}

/// `state.json` of a release session, written by the host.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionState {
    pub schema: String,
    pub session_id: String,
    pub phase: Phase,
    pub host_pid: u32,
    pub pid: Option<u32>,
    pub exit_code: Option<u32>,
    /// Still running when nosblox ended the Job.
    pub terminated: bool,
    pub stop_requested: bool,
    pub error: Option<StateError>,
    pub notes: Vec<String>,
    pub stdout: Option<PathBuf>,
    pub stderr: Option<PathBuf>,
}

impl SessionState {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn starting(plan: &SessionPlan) -> Self {
        Self {
            schema: STATE_SCHEMA.into(),
            session_id: plan.session_id.clone(),
            phase: Phase::Starting,
            host_pid: std::process::id(),
            pid: None,
            exit_code: None,
            terminated: false,
            stop_requested: false,
            error: None,
            notes: vec![],
            stdout: None,
            stderr: None,
        }
    }
    pub fn terminal(&self) -> bool {
        matches!(self.phase, Phase::Finished | Phase::Failed)
    }
}

pub fn read_state(session_dir: &Path) -> Result<Option<SessionState>> {
    let path = session_dir.join("state.json");
    if fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let bytes = read_bounded(&path, MAX_STATE_BYTES, "SESSION_RECORD")?;
    let state: SessionState = serde_json::from_slice(&bytes)?;
    if state.schema != STATE_SCHEMA {
        return Err(Error::new("SESSION_RECORD", "Unknown session state schema"));
    }
    Ok(Some(state))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pointer {
    schema: String,
    id: String,
}

fn latest_session(layout: &ReleaseLayout) -> Result<Option<(String, PathBuf)>> {
    let path = layout.pointer();
    if fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let bytes = read_bounded(&path, 4096, "SESSION_RECORD")?;
    let pointer: Pointer = serde_json::from_slice(&bytes)?;
    if pointer.schema != POINTER_SCHEMA || !valid_id(&pointer.id) {
        return Err(Error::new(
            "SESSION_RECORD",
            "Invalid current-session record",
        ));
    }
    let dir = layout.existing(&format!("sessions/{}", pointer.id))?;
    Ok(Some((pointer.id, dir)))
}

/// Reads a session's plan and checks it against its folder and the layout.
pub fn load_plan(data_dir: &Path, session_dir: &Path) -> Result<SessionPlan> {
    let bytes = read_bounded(
        &session_dir.join("plan.json"),
        MAX_STATE_BYTES,
        "SESSION_RECORD",
    )?;
    let plan: SessionPlan = serde_json::from_slice(&bytes)?;
    let layout = ReleaseLayout::new(data_dir, &plan.package)?;
    let expected = layout.existing(&format!("sessions/{}", plan.session_id))?;
    let release = layout.existing("release")?.canonicalize()?;
    let working = layout
        .existing(&format!("release/{}", plan.run_sha256))?
        .canonicalize()?;
    let canonical = |path: &Path| path.canonicalize().ok();
    let invalid = plan.schema != SESSION_SCHEMA
        || !valid_id(&plan.session_id)
        || !util::valid_hash(&plan.run_sha256)
        || session_dir.file_name().and_then(|name| name.to_str()) != Some(&plan.session_id)
        || session_dir.canonicalize()? != expected.canonicalize()?
        || plan.job_name != job_name(&plan.package, &plan.session_id)
        || canonical(&plan.working_dir) != Some(working.clone())
        || !canonical(&plan.exe).is_some_and(|exe| exe.starts_with(&working))
        || !plan.locked.iter().any(|file| file.path == plan.exe)
        || plan
            .locked
            .iter()
            .any(|file| !canonical(&file.path).is_some_and(|path| path.starts_with(&release)))
        || plan.locked.len() != plan.approvals.len()
        || plan
            .locked
            .iter()
            .zip(&plan.approvals)
            .any(|(file, approval)| file.sha256 != approval.sha256 || file.size != approval.size)
        || plan.args.iter().any(|arg| arg.contains('\0'))
        // The only brace argument is a placeholder of a player file the plan declares.
        || plan
            .args
            .iter()
            .any(|arg| match catalog::user_file_placeholder(arg) {
                Some(id) => !plan.user_files.iter().any(|file| file.id == id),
                None => arg.contains(['{', '}']),
            });
    if invalid {
        return Err(Error::new(
            "SESSION_RECORD",
            "Session plan does not match its folder",
        ));
    }
    Ok(plan)
}

/// Known codes keep the `CODE: message` form across processes.
fn static_code(code: &str) -> &'static str {
    const CODES: &[&str] = &[
        "RELEASE_CHANGED",
        "RELEASE_RECORD",
        "NATIVE_APPROVAL_REQUIRED",
        "REVOKED_HASH",
        "APPROVAL_MISMATCH",
        "INVALID_BLOCKLIST",
        "INVALID_APPROVAL",
        "ELEVATED_LAUNCH",
        "PROCESS_START",
        "PATH_ESCAPE",
        "SESSION_RECORD",
        "SUPERVISOR_WINDOWS",
        "GAME_ENVIRONMENT",
        "LAUNCH_PATH",
        "UNSUPPORTED_PLATFORM",
        "STOPPED",
        "IO",
    ];
    // The host resolves player files, so their refusals keep their codes too.
    CODES
        .iter()
        .chain(userfiles::ERROR_CODES.iter())
        .find(|known| **known == code)
        .copied()
        .unwrap_or("SESSION_FAILED")
}

fn state_error(state: &SessionState) -> Error {
    match &state.error {
        Some(error) => Error::new(static_code(&error.code), error.message.clone()),
        None => Error::new(
            "SESSION_FAILED",
            "The session ended before the program started",
        ),
    }
}

/// `release play --json`: `{package, sessionId, pid}`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchReport {
    pub package: String,
    pub session_id: String,
    pub pid: u32,
}

/// Creates the session folder and plan, starts the host through `spawn_host` and
/// returns once the host reports the program started. The CLI may then exit; the
/// program keeps running.
pub fn start(
    plan: &SessionPlan,
    data_dir: &Path,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    let layout = ReleaseLayout::new(data_dir, &plan.package)?;
    if let Some(id) = running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is still running; stop it with `nosblox release stop {}`",
                plan.package
            ),
        ));
    }
    fs::create_dir_all(layout.sessions_dir())?;
    let sessions = layout.existing("sessions")?;
    fs::create_dir(sessions.join(&plan.session_id))?;
    let session_dir = layout.existing(&format!("sessions/{}", plan.session_id))?;
    util::atomic_write(
        &session_dir.join("plan.json"),
        &serde_json::to_vec_pretty(plan)?,
    )?;
    util::atomic_write(
        &layout.pointer(),
        &serde_json::to_vec(&Pointer {
            schema: POINTER_SCHEMA.into(),
            id: plan.session_id.clone(),
        })?,
    )?;
    let mut probe = spawn_host(&session_dir)?;
    let deadline = Instant::now() + HOST_WAIT;
    let report = |state: &SessionState| -> Result<LaunchReport> {
        Ok(LaunchReport {
            package: plan.package.clone(),
            session_id: plan.session_id.clone(),
            pid: state.pid.ok_or_else(|| state_error(state))?,
        })
    };
    loop {
        if let Ok(Some(state)) = read_state(&session_dir) {
            match state.phase {
                Phase::Ready => return report(&state),
                Phase::Finished if state.error.is_none() && state.pid.is_some() => {
                    return report(&state);
                }
                Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                Phase::Starting => {}
            }
        }
        if let Some(exit) = probe() {
            if let Ok(Some(state)) = read_state(&session_dir) {
                match state.phase {
                    Phase::Ready => return report(&state),
                    Phase::Finished if state.error.is_none() && state.pid.is_some() => {
                        return report(&state);
                    }
                    Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                    Phase::Starting => {}
                }
            }
            return Err(Error::new(
                "SESSION_HOST",
                format!("The session host exited before the program started: {exit}"),
            ));
        }
        if Instant::now() >= deadline {
            return Err(Error::new(
                "SESSION_HOST",
                "The session host did not report the program started in time",
            ));
        }
        std::thread::sleep(POLL);
    }
}

/// The id of a session whose program still runs.
pub fn running_session(layout: &ReleaseLayout) -> Result<Option<String>> {
    let Some((id, dir)) = latest_session(layout)? else {
        return Ok(None);
    };
    let Ok(plan) = load_plan(&layout.data_dir, &dir) else {
        return Ok(None);
    };
    let state = read_state(&dir).ok().flatten();
    if state.as_ref().is_some_and(SessionState::terminal) {
        return Ok(None);
    }
    Ok((active(&plan)? > 0).then_some(id))
}

/// Processes still in the session's Job, seen from any process.
fn active(plan: &SessionPlan) -> Result<u32> {
    #[cfg(windows)]
    {
        Ok(match session::sys::Job::open(&plan.job_name)? {
            Some(job) => job.active()?,
            None => 0,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = plan;
        Ok(0)
    }
}

/// `release status --json` session part.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    pub running: bool,
    pub id: Option<String>,
    pub pid: Option<u32>,
    pub exit_code: Option<u32>,
    pub stop_requested: bool,
    /// Ended by nosblox's stop after the grace period.
    pub terminated: bool,
    pub error: Option<StateError>,
    pub log_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactStatus {
    pub id: String,
    pub cached: bool,
    pub unpacked: bool,
    pub files: Option<u64>,
}

/// `release status --json`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseStatus {
    pub package: String,
    pub version: String,
    pub platform: Platform,
    pub stage: Stage,
    pub artifacts: Vec<ArtifactStatus>,
    pub approvals_known: bool,
    pub approvals_missing: usize,
    /// The plan's digest, for `approve --expect-plan`.
    pub digest: Option<String>,
    /// A drift or record problem that blocks Play, with its remedy.
    pub problem: Option<String>,
    /// The player files the run arguments name: checked and unchanged, or what is
    /// wrong (not checked yet, or changed since its check). Never hashed here.
    pub user_files: Vec<UserFileItem>,
    pub session: SessionStatus,
}

/// Read-only and cheap: never reads a cached archive, so `approvalsKnown` and
/// `digest` stay false and null until setup (`plan` reads the archives). Never
/// creates the data folder or any session file, and never hashes a player's file
/// or rewrites its record.
pub fn status(package: &Package, data_dir: &Path) -> Result<ReleaseStatus> {
    let plan = plan_inner(
        package,
        data_dir,
        &|id, accepted| userfiles::unchanged_path(data_dir, &package.id, id, accepted),
        false,
    )?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let problem = if matches!(plan.stage, Stage::Approve | Stage::Ready) {
        check_all(&layout, &inventory(package, &layout)?)
            .err()
            .map(|error| error.to_string())
    } else {
        None
    };
    let mut session = SessionStatus::default();
    if let Some((id, dir)) = latest_session(&layout)? {
        let state = read_state(&dir).ok().flatten();
        let running = match load_plan(data_dir, &dir) {
            Ok(session_plan) => {
                !state.as_ref().is_some_and(SessionState::terminal) && active(&session_plan)? > 0
            }
            Err(_) => false,
        };
        session = SessionStatus {
            running,
            id: Some(id),
            pid: state.as_ref().and_then(|s| s.pid),
            exit_code: state.as_ref().and_then(|s| s.exit_code),
            stop_requested: state.as_ref().is_some_and(|s| s.stop_requested),
            terminated: state.as_ref().is_some_and(|s| s.terminated),
            error: state.and_then(|s| s.error),
            log_dir: Some(dir.join("logs")),
        };
    }
    Ok(ReleaseStatus {
        package: plan.package,
        version: plan.version,
        platform: plan.platform,
        stage: plan.stage,
        artifacts: plan
            .obtain
            .iter()
            .zip(&plan.unpack)
            .map(|(obtain, unpack)| ArtifactStatus {
                id: obtain.id.clone(),
                cached: obtain.cached,
                unpacked: unpack.unpacked,
                files: unpack.files,
            })
            .collect(),
        approvals_known: plan.approvals_known,
        approvals_missing: plan.approvals.iter().filter(|a| !a.approved).count(),
        digest: plan.digest,
        problem,
        user_files: plan.run.user_files,
        session,
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopReport {
    pub package: String,
    pub stopped: bool,
    pub exit_code: Option<u32>,
    /// Still running after the grace period, so nosblox ended its Job.
    pub terminated: bool,
}

/// Orderly stop from any process: a close request to the program's windows (as
/// its close button), the grace period, then the end of the session's Job.
/// Only processes inside that Job are asked or ended, so a reused PID of another
/// program is never touched.
pub fn stop(package: &Package, data_dir: &Path) -> Result<StopReport> {
    release_of(package)?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let not_running = || {
        Error::new(
            "SESSION_NOT_RUNNING",
            format!("No {} session is running", package.id),
        )
    };
    let Some((_, dir)) = latest_session(&layout)? else {
        return Err(not_running());
    };
    let plan = load_plan(data_dir, &dir)?;
    if read_state(&dir)
        .ok()
        .flatten()
        .is_some_and(|state| state.terminal())
    {
        return Err(not_running());
    }
    end_session(&plan, &dir, not_running)?;
    let deadline = Instant::now() + TERMINATE_WAIT;
    let state = loop {
        match read_state(&dir) {
            Ok(Some(state)) if state.terminal() => break Some(state),
            _ if Instant::now() >= deadline => break read_state(&dir).ok().flatten(),
            _ => std::thread::sleep(POLL),
        }
    };
    Ok(StopReport {
        package: package.id.clone(),
        stopped: true,
        exit_code: state.as_ref().and_then(|s| s.exit_code),
        terminated: state.is_some_and(|s| s.terminated),
    })
}

#[cfg(windows)]
fn end_session(plan: &SessionPlan, dir: &Path, not_running: impl Fn() -> Error) -> Result<()> {
    let Some(job) = session::sys::Job::open(&plan.job_name)? else {
        return Err(not_running());
    };
    if job.active()? == 0 {
        return Err(not_running());
    }
    util::atomic_write(&dir.join(STOP_FLAG), b"stop requested by nosblox")?;
    let pids: Vec<u32> = read_state(dir)
        .ok()
        .flatten()
        .and_then(|state| state.pid.filter(|_| state.exit_code.is_none()))
        .into_iter()
        .collect();
    let asked = job.close_windows(&pids).unwrap_or(0);
    let grace = Instant::now()
        + if asked == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(plan.stop_grace_ms)
        };
    while job.active()? > 0 && Instant::now() < grace {
        std::thread::sleep(POLL);
    }
    if job.active()? > 0 {
        util::atomic_write(&dir.join(JOB_ENDED_MARKER), b"stop grace period expired")?;
        job.terminate()?;
        let deadline = Instant::now() + TERMINATE_WAIT;
        while job.active()? > 0 && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn end_session(_plan: &SessionPlan, _dir: &Path, not_running: impl Fn() -> Error) -> Result<()> {
    Err(not_running())
}

/// Session host entry point: owns the Job until it is empty.
pub fn host_session(data_dir: &Path, session_dir: &Path) -> Result<()> {
    host_session_with(data_dir, session_dir, &|| Ok(false))
}

/// [`host_session`] with an extra elevation check (test seam). It can only add a
/// refusal: the real check runs too.
pub fn host_session_with(
    data_dir: &Path,
    session_dir: &Path,
    elevated_check: &dyn Fn() -> Result<bool>,
) -> Result<()> {
    #[cfg(windows)]
    {
        host::host(data_dir, session_dir, elevated_check)
    }
    #[cfg(not(windows))]
    {
        let _ = (data_dir, session_dir, elevated_check);
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Running a pinned release is built for Windows only so far",
        ))
    }
}

#[cfg(windows)]
mod host {
    use super::*;
    use session::sys::{Environment, Job, Proc};
    use std::{ffi::OsString, os::windows::fs::OpenOptionsExt};

    /// Opened so no other process can write, rename or delete it; not following
    /// a reparse point. The handles live for the whole session.
    fn lock(file: &LockedFile) -> Result<File> {
        util::reject_link(&file.path).map_err(|e| changed(e.message))?;
        let handle = OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .custom_flags(0x0020_0000)
            .open(&file.path)
            .map_err(|error| changed(format!("{}: {error}", file.path.display())))?;
        use std::os::windows::fs::MetadataExt;
        let metadata = handle.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
            return Err(changed(format!(
                "{} is not a regular file",
                file.path.display()
            )));
        }
        if stamp_of_file(&handle)? != file.stamp {
            let (size, sha256) = hash_handle(handle.try_clone()?)?;
            if size != file.size || sha256 != file.sha256 {
                return Err(changed(format!(
                    "{} changed after the session was planned (now {size} bytes, sha256 {sha256}); run setup again",
                    file.path.display()
                )));
            }
        }
        Ok(handle)
    }

    /// The program's argument vector: each `{user-file:<id>}` placeholder becomes
    /// the path of the player's file, verified now with the hashing check
    /// (`userfiles::verified_path`) against the accepted list the plan carries.
    /// The path exists only in this vector; it is never written to disk here.
    fn launch_args(plan: &SessionPlan, data_dir: &Path) -> Result<Vec<OsString>> {
        let mut args = vec![];
        for arg in &plan.args {
            let Some(id) = catalog::user_file_placeholder(arg) else {
                args.push(OsString::from(arg));
                continue;
            };
            let declared = plan
                .user_files
                .iter()
                .find(|file| file.id == id)
                .ok_or_else(|| {
                    Error::new(
                        "PATH_ESCAPE",
                        "Run argument names an undeclared player file",
                    )
                })?;
            let path = userfiles::verified_path(data_dir, &plan.package, id, &declared.accepted)?;
            args.push(checked_user_file(id, &path)?.into_os_string());
        }
        Ok(args)
    }

    struct Host<'a> {
        plan: &'a SessionPlan,
        dir: PathBuf,
        state: SessionState,
        job: Option<Job>,
        process: Option<Proc>,
        terminated: bool,
    }

    impl Host<'_> {
        fn save(&self) {
            for _ in 0..5 {
                if util::atomic_write(
                    &self.dir.join("state.json"),
                    &serde_json::to_vec_pretty(&self.state).unwrap_or_default(),
                )
                .is_ok()
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn note(&mut self, note: String) {
            if !self.state.notes.contains(&note) {
                self.state.notes.push(note);
            }
        }

        fn run(
            &mut self,
            data_dir: &Path,
            elevated_check: &dyn Fn() -> Result<bool>,
            locks: &mut Vec<File>,
        ) -> Result<()> {
            if elevated_check()? || crate::supervisor::is_elevated()? {
                return Err(elevated());
            }
            for file in &self.plan.locked {
                locks.push(lock(file)?);
            }
            let trust = TrustStore::new(data_dir)?;
            trust.check_hashes(&self.plan.hashes)?;
            let missing = trust.missing_approvals(&self.plan.approvals)?;
            if let Some(first) = missing.first() {
                return Err(Error::new(
                    "NATIVE_APPROVAL_REQUIRED",
                    format!("{} is not approved", first.name),
                ));
            }
            // The rest of the folder (unrecorded or changed files) once more,
            // now that the approved files are held.
            let package = &self.plan.package;
            let layout = ReleaseLayout::new(data_dir, package)?;
            let record_path = layout.record_path(&self.plan.run_sha256);
            let bytes = read_bounded(&record_path, MAX_RECORD_BYTES, "RELEASE_RECORD")?;
            let record: UnpackRecord = serde_json::from_slice(&bytes)
                .map_err(|error| Error::new("RELEASE_RECORD", error.to_string()))?;
            if record.sha256 != self.plan.run_sha256 || record.package != *package {
                return Err(Error::new(
                    "RELEASE_RECORD",
                    "The run folder's record changed",
                ));
            }
            check_record(&layout, &record, None)?;
            let environment: Environment = session::sys::environment()?;
            let job = Job::create(&self.plan.job_name)?;
            let logs = self.dir.join("logs");
            fs::create_dir_all(&logs)?;
            let stdout_path = logs.join("program.stdout.log");
            let stderr_path = logs.join("program.stderr.log");
            let create = |path: &Path| OpenOptions::new().write(true).create_new(true).open(path);
            let stdout = create(&stdout_path)?;
            let stderr = create(&stderr_path)?;
            let stdin = session::sys::null_input()?;
            let args = launch_args(self.plan, data_dir)?;
            let started = job.start(
                &self.plan.exe,
                &args,
                &self.plan.working_dir,
                &environment,
                [&stdin, &stdout, &stderr],
                true,
            )?;
            self.state.pid = Some(started.pid);
            self.state.stdout = Some(stdout_path);
            self.state.stderr = Some(stderr_path);
            self.save();
            self.job = Some(job);
            self.process = Some(started.resume()?);
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise()
        }

        fn poll(&mut self) -> Result<()> {
            let ended_by_stop = !self.terminated && self.dir.join(JOB_ENDED_MARKER).exists();
            if ended_by_stop {
                self.terminated = true;
                self.note("Ended the Job Object: `stop` grace period expired".into());
            }
            if self.state.exit_code.is_none()
                && let Some(process) = self.process.as_mut()
                && let Some(code) = process.exit_code()?
            {
                self.state.exit_code = Some(code);
                self.state.terminated |= self.terminated;
                self.save();
            }
            Ok(())
        }

        fn supervise(&mut self) -> Result<()> {
            let grace = Duration::from_millis(self.plan.stop_grace_ms);
            let mut stop_seen: Option<Instant> = None;
            loop {
                if stop_seen.is_none() && self.dir.join(STOP_FLAG).exists() {
                    stop_seen = Some(Instant::now());
                    self.state.stop_requested = true;
                    self.save();
                }
                self.poll()?;
                let active = self.job.as_ref().map(|job| job.active()).transpose()?;
                if active.unwrap_or(0) == 0 {
                    return Ok(());
                }
                // `stop` normally ends the Job; this covers a stop process that died.
                if let Some(seen) = stop_seen
                    && seen.elapsed() >= grace + TERMINATE_WAIT
                    && !self.terminated
                {
                    self.terminated = true;
                    self.note("Ended the Job Object: processes outlived the stop request".into());
                    if let Some(job) = &self.job {
                        job.terminate()?;
                    }
                }
                std::thread::sleep(POLL);
            }
        }

        fn finish(&mut self) {
            let deadline = Instant::now() + TERMINATE_WAIT;
            loop {
                let _ = self.poll();
                let active = self.job.as_ref().map(|job| job.active());
                match active {
                    None | Some(Ok(0)) => break,
                    Some(Ok(_)) if Instant::now() < deadline => std::thread::sleep(POLL),
                    Some(Ok(count)) => {
                        self.note(format!(
                            "{count} Job processes were still active when the host stopped watching"
                        ));
                        break;
                    }
                    Some(Err(error)) => {
                        self.note(format!("Job accounting unavailable: {error}"));
                        break;
                    }
                }
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while self.process.is_some()
                && self.state.exit_code.is_none()
                && Instant::now() < deadline
            {
                let _ = self.poll();
                std::thread::sleep(Duration::from_millis(10));
            }
            self.state.phase = match &self.state.error {
                Some(_) => Phase::Failed,
                None => Phase::Finished,
            };
            let mut text = format!(
                "session {}: {:?}\nownership: {OWNERSHIP}\n",
                self.plan.session_id, self.state.phase
            );
            if let Some(error) = &self.state.error {
                text.push_str(&format!("error: {}: {}\n", error.code, error.message));
            }
            text.push_str(&format!(
                "program pid {:?}: exit {:?}{}\n",
                self.state.pid,
                self.state.exit_code,
                if self.state.terminated {
                    " (ended by nosblox)"
                } else {
                    ""
                }
            ));
            for note in &self.state.notes {
                text.push_str(&format!("note: {note}\n"));
            }
            let _ = util::atomic_write(&self.dir.join("session.log"), text.as_bytes());
            self.save();
        }
    }

    pub(super) fn host(
        data_dir: &Path,
        session_dir: &Path,
        elevated_check: &dyn Fn() -> Result<bool>,
    ) -> Result<()> {
        let plan = load_plan(data_dir, session_dir)?;
        let mut host = Host {
            plan: &plan,
            dir: session_dir.to_owned(),
            state: SessionState::starting(&plan),
            job: None,
            process: None,
            terminated: false,
        };
        host.save();
        let mut locks = vec![];
        let result = host.run(data_dir, elevated_check, &mut locks);
        if let Err(error) = &result {
            host.state.error = Some(StateError {
                code: error.code.into(),
                message: error.message.clone(),
            });
            host.save();
            if let Some(job) = &host.job
                && job.active().unwrap_or(0) > 0
            {
                host.terminated = true;
                let _ = job.terminate();
            }
        }
        host.finish();
        drop(locks);
        result
    }
}

// ---------------------------------------------------------------------------
// Removal

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalTarget {
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
    /// Files in the unpacked folders that the record does not list: written by
    /// the program inside its own folder, deleted with it.
    pub unrecorded: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPlan {
    pub package: String,
    pub remove: Option<RemovalTarget>,
    /// What stays: session logs, the cache, approvals, reports, the player's own
    /// files and everything the program wrote outside its release folder.
    pub keep: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalReport {
    pub package: String,
    pub removed: Option<RemovalTarget>,
    pub keep: Vec<String>,
    /// A moved folder that could not be deleted; the next removal retries it.
    pub leftovers: Vec<PathBuf>,
}

fn keep_list(layout: &ReleaseLayout) -> Vec<String> {
    vec![
        format!("Session logs: {}", layout.sessions_dir().display()),
        format!(
            "Downloaded files in the cache: {}",
            layout.data_dir.join("cache").display()
        ),
        "Approvals and capability reports".into(),
        "Your own files (player files)".into(),
        "Saves and settings the program wrote outside its release folder".into(),
    ]
}

/// Read-only. Admission is not needed: a refused or blocklisted entry can still
/// be removed.
pub fn removal_plan(package: &Package, data_dir: &Path) -> Result<RemovalPlan> {
    release_of(package)?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let remove = match fs::symlink_metadata(layout.release_dir()) {
        Ok(_) => Some(removal_target(&layout, package)?),
        Err(_) => None,
    };
    Ok(RemovalPlan {
        package: package.id.clone(),
        remove,
        keep: keep_list(&layout),
    })
}

fn removal_target(layout: &ReleaseLayout, package: &Package) -> Result<RemovalTarget> {
    let root = layout.existing("release")?;
    let mut recorded = BTreeSet::new();
    let release = release_of(package)?;
    for artifact in &release.artifacts {
        if let Ok(Some(record)) = read_record(layout, artifact) {
            for file in &record.files {
                recorded.insert(format!("{}/{}", record.sha256, file.path).to_ascii_uppercase());
            }
        }
    }
    let (mut files, mut bytes, mut unrecorded) = (0, 0, vec![]);
    let mut pending = vec![(root.clone(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                pending.push((entry.path(), rel));
                continue;
            }
            files += 1;
            bytes += metadata.len();
            let in_unpacked = rel
                .split_once('/')
                .is_some_and(|(top, _)| util::valid_hash(top));
            if in_unpacked
                && !recorded.contains(&rel.to_ascii_uppercase())
                && unrecorded.len() < 1000
            {
                unrecorded.push(rel);
            }
        }
    }
    unrecorded.sort();
    Ok(RemovalTarget {
        path: root,
        files,
        bytes,
        unrecorded,
    })
}

/// Deletes `<data>/ports/<package>/release/` (every unpacked folder, its records
/// and leftovers), refused while a session runs. The folder is moved aside first,
/// so a file in use stops removal before anything is deleted.
pub fn remove(package: &Package, data_dir: &Path) -> Result<RemovalReport> {
    release_of(package)?;
    let layout = ReleaseLayout::new(data_dir, &package.id)?;
    let keep = keep_list(&layout);
    if fs::symlink_metadata(layout.release_dir()).is_err() {
        return Ok(RemovalReport {
            package: package.id.clone(),
            removed: None,
            keep,
            leftovers: vec![],
        });
    }
    cache::reject_link_chain(&layout.port_dir())?;
    let _lock = util::installation_lock(&layout.port_dir())?;
    if let Some(id) = running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is running; stop it with `nosblox release stop {}` first. Nothing was removed",
                package.id
            ),
        ));
    }
    let target = removal_target(&layout, package)?;
    let mut left = vec![];
    // Earlier removals that could not finish.
    if let Ok(entries) = fs::read_dir(layout.port_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|name| name.starts_with(REMOVE_PREFIX) && name.ends_with("-release"))
                && super::prepared::remove_tree(&entry.path()).is_err()
            {
                left.push(entry.path());
            }
        }
    }
    let aside = layout
        .port_dir()
        .join(format!("{REMOVE_PREFIX}{}-release", util::unique_id()));
    super::prepared::rename_dir(&target.path, &aside).map_err(|error| {
        Error::new(
            "PORT_FILES_IN_USE",
            format!(
                "{}; a file in it may be in use. Nothing was removed",
                error.message
            ),
        )
    })?;
    if super::prepared::remove_tree(&aside).is_err() {
        left.push(aside);
    }
    Ok(RemovalReport {
        package: package.id.clone(),
        removed: Some(target),
        keep,
        leftovers: left,
    })
}
