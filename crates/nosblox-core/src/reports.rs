//! Report store, lineage, capability diff and evidence
//! (docs/design/verification-and-tips.md 2.2 to 2.4, rows TV2 and TV3).
//!
//! `inspect` stays free of file IO: this module reads the exact bytes, checks
//! their SHA-256 and hands the same buffer to the analyser. Reports and lineage
//! are local same-user records, not tamper-proof evidence.
//!
//! Nothing here creates `<data>` or `<data>/reports/` except at the moment a
//! report or a lineage file is written. Every reader treats a file it cannot
//! use as missing. Same-run content supplies TV6 decisions; stored reports
//! never narrow them. Reports stay outside the Plan, its digest and ledger.
use crate::cache::{self, reject_link_chain};
use crate::catalog::Package;
use crate::components::{self, ArchiveFormat};
use crate::deploy::{self, Change, Plan};
use crate::inspect::{self, Analysis, Capability, Format, Limits, Note, Reason, Report};
use crate::ports::runtime::{self, RuntimeRecord};
use crate::signature::{self, MAX_FACT_BYTES, Origin, SignatureFact, SourceSignatureFact};
use crate::util::{self, valid_hash};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A stored report is compact JSON of at most this many bytes.
pub const MAX_REPORT_BYTES: usize = 1024 * 1024;
pub const MAX_LINEAGE_BYTES: usize = 1024 * 1024;
pub const MAX_LINEAGE_KEYS: usize = 4096;
/// Entries kept under one lineage key, newest last.
pub const MAX_LINEAGE_ENTRIES: usize = 8;
/// How long an append waits for `lineage.lock`.
pub const LINEAGE_LOCK_WAIT: Duration = Duration::from_secs(2);
const LINEAGE_SCHEMA: u32 = 1;
const REPORTS_DIR: &str = "reports";
const LINEAGE_FILE: &str = "lineage.json";
const LINEAGE_LOCK: &str = "lineage.lock";
/// The source fact of a port, in its runtime folder (HX16).
pub const SOURCE_SIGNATURE_FILE: &str = "source-signature.json";

// ---------------------------------------------------------------------------
// Reading pinned bytes

/// Result of [`read_pinned`]. Only `Bytes` leads to a report made from bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinnedRead {
    /// Exactly the bytes whose SHA-256 is the expected one.
    Bytes(Vec<u8>),
    Missing,
    /// Over the cap: nothing was read.
    TooLarge {
        size: u64,
    },
    /// The bytes on disk do not have the expected SHA-256.
    Mismatch,
    /// A link, a non-regular file, a path error or an I/O error.
    Unreadable,
}

/// Reads `root/rel` once, in one pass, and returns the bytes only when their
/// SHA-256 equals `expected_sha256`. Used for a kept-in-place game file and a
/// port build output. The link count is not checked: cargo hard-links every
/// build output.
pub fn read_pinned(root: &Path, rel: &str, expected_sha256: &str, cap: u64) -> PinnedRead {
    match fs::symlink_metadata(root) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return PinnedRead::Missing,
        Err(_) => return PinnedRead::Unreadable,
    }
    let Ok(path) = util::safe_join(root, rel) else {
        return PinnedRead::Unreadable;
    };
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return PinnedRead::Missing,
        Err(_) => return PinnedRead::Unreadable,
    }
    if util::reject_link(&path).is_err() {
        return PinnedRead::Unreadable;
    }
    let Ok(file) = open_without_following(&path) else {
        return PinnedRead::Unreadable;
    };
    let Ok(metadata) = file.metadata() else {
        return PinnedRead::Unreadable;
    };
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return PinnedRead::Unreadable;
    }
    if metadata.len() > cap {
        return PinnedRead::TooLarge {
            size: metadata.len(),
        };
    }
    let mut bytes = Vec::new();
    if file
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
    {
        return PinnedRead::Unreadable;
    }
    if bytes.len() as u64 > cap
        || !valid_hash(expected_sha256)
        || util::sha256(&bytes) != expected_sha256
    {
        return PinnedRead::Mismatch;
    }
    PinnedRead::Bytes(bytes)
}

/// Opens the path itself, never a link's target. The default share mode is
/// kept: a running port session holds its outputs open for reading.
fn open_without_following(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT
        options.custom_flags(0x0020_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

/// The report of a file over its cap (2.2 step 3): nothing was read, so it
/// lists nothing. It is shown and never stored.
pub fn too_large_report(sha256: &str, size: u64) -> Report {
    Report {
        schema_version: inspect::SCHEMA_VERSION,
        analyzer: inspect::ANALYZER,
        sha256: sha256.to_owned(),
        size,
        format: Format::Unknown,
        analysis: Analysis::None,
        reason: Some(Reason::TooLarge),
        pe: None,
        macho: None,
        capabilities: Vec::new(),
        notes: Vec::new(),
        members: None,
    }
}

enum CacheRead {
    Bytes(Vec<u8>),
    NotCached,
    TooLarge { size: u64 },
    Mismatch,
    Unreadable,
}

/// `<data>/cache/<sha256>`, read once and hash-checked.
fn read_cached(data_dir: &Path, sha256: &str, cap: u64) -> CacheRead {
    if !valid_hash(sha256) {
        return CacheRead::NotCached;
    }
    let path = data_dir.join("cache").join(sha256);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return CacheRead::NotCached,
        Err(_) => return CacheRead::Unreadable,
    };
    if metadata.is_file() && metadata.len() > cap {
        return CacheRead::TooLarge {
            size: metadata.len(),
        };
    }
    match cache::read_local(&path) {
        Ok(bytes) if bytes.len() as u64 > cap => CacheRead::TooLarge {
            size: bytes.len() as u64,
        },
        Ok(bytes) if util::sha256(&bytes) == sha256 => CacheRead::Bytes(bytes),
        Ok(_) => CacheRead::Mismatch,
        Err(_) => CacheRead::Unreadable,
    }
}

// ---------------------------------------------------------------------------
// Report store

/// `<data>/reports/<sha256>.json`. The constructor creates nothing.
#[derive(Clone, Debug)]
pub struct ReportStore {
    dir: PathBuf,
}

/// What a stored report is good for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// Known schema, the file's own hash and the current analyser.
    Current(Box<Report>),
    /// A readable report made by another analyser version. Never shown.
    AnalyzerChanged,
    Missing,
    /// Treated as missing; the next write replaces it.
    Unreadable(String),
}

fn absolute_data_dir(data_dir: &Path) -> Result<()> {
    if !data_dir.is_absolute()
        || data_dir
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Report root must be absolute without traversal",
        ));
    }
    Ok(())
}

/// Refuses a linked or non-directory `<data>/reports`. Absent is fine.
fn check_reports_dir(dir: &Path) -> Result<()> {
    reject_link_chain(dir)?;
    match fs::symlink_metadata(dir) {
        Ok(metadata) if !metadata.is_dir() => Err(Error::new(
            "PATH_ESCAPE",
            "The reports folder is not a directory",
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// A bounded regular file below `<data>/reports`; `None` when it is absent.
fn read_bounded(path: &Path, max: usize) -> Result<Option<Vec<u8>>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    util::reject_link(path)?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(Error::new(
            "REPORT_UNREADABLE",
            "Expected a bounded regular file",
        ));
    }
    let file = open_without_following(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(Error::new("REPORT_UNREADABLE", "Expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(Error::new("REPORT_UNREADABLE", "File exceeds its bound"));
    }
    Ok(Some(bytes))
}

impl ReportStore {
    pub fn new(data_dir: &Path) -> Result<Self> {
        absolute_data_dir(data_dir)?;
        Ok(Self {
            dir: data_dir.join(REPORTS_DIR),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, sha256: &str) -> Result<PathBuf> {
        if !valid_hash(sha256) {
            return Err(Error::new("INVALID_HASH", "Expected lowercase SHA-256"));
        }
        Ok(self.dir.join(format!("{sha256}.json")))
    }

    /// Writes the report over whatever is stored for its hash, so a planted or
    /// stale file is replaced. A report over 1 MiB, and the report of a file
    /// that was never read, are not stored.
    pub fn write(&self, report: &Report) -> Result<()> {
        let path = self.path(&report.sha256)?;
        if report.reason == Some(Reason::TooLarge) {
            return Err(Error::new(
                "REPORT_NOT_STORED",
                "The report of a file over its size cap is never stored",
            ));
        }
        let bytes = serde_json::to_vec(report)?;
        if bytes.len() > MAX_REPORT_BYTES {
            return Err(Error::new(
                "REPORT_TOO_LARGE",
                "A report over 1 MiB is not stored",
            ));
        }
        check_reports_dir(&self.dir)?;
        util::atomic_write(&path, &bytes)
    }

    fn signature_path(&self, sha256: &str) -> Result<PathBuf> {
        if !valid_hash(sha256) {
            return Err(Error::new("INVALID_HASH", "Expected lowercase SHA-256"));
        }
        Ok(self.dir.join(format!("{sha256}.signature.json")))
    }

    /// Writes a signature fact beside its report, `<sha256>.signature.json`,
    /// over whatever is stored. A fact that is not well formed is not stored.
    pub fn write_signature(&self, fact: &SignatureFact) -> Result<()> {
        let path = self.signature_path(&fact.sha256)?;
        if !fact.is_well_formed() {
            return Err(Error::new(
                "REPORT_NOT_STORED",
                "A signature fact that is not well formed is never stored",
            ));
        }
        let bytes = serde_json::to_vec(fact)?;
        if bytes.len() > MAX_FACT_BYTES {
            return Err(Error::new(
                "REPORT_TOO_LARGE",
                "A signature fact over 16 KiB is not stored",
            ));
        }
        check_reports_dir(&self.dir)?;
        util::atomic_write(&path, &bytes)
    }

    /// The stored signature fact of a hash: `Ok(None)` when there is none, an
    /// error for a file that cannot be used (treat it as missing).
    pub fn read_signature(&self, sha256: &str) -> Result<Option<SignatureFact>> {
        let path = self.signature_path(sha256)?;
        check_reports_dir(&self.dir)?;
        let Some(bytes) = read_bounded(&path, MAX_FACT_BYTES)? else {
            return Ok(None);
        };
        let fact: SignatureFact = serde_json::from_slice(&bytes)?;
        if fact.sha256 != sha256 || !fact.is_well_formed() {
            return Err(Error::new(
                "REPORT_UNREADABLE",
                "The stored signature fact is not well formed or names another file",
            ));
        }
        Ok(Some(fact))
    }

    /// Never fails: a file that cannot be used is `Missing` or `Unreadable`.
    pub fn read(&self, sha256: &str) -> Stored {
        let Ok(path) = self.path(sha256) else {
            return Stored::Unreadable("not a SHA-256".into());
        };
        if let Err(error) = check_reports_dir(&self.dir) {
            return Stored::Unreadable(error.to_string());
        }
        let bytes = match read_bounded(&path, MAX_REPORT_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Stored::Missing,
            Err(error) => return Stored::Unreadable(error.to_string()),
        };
        let value: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(error) => return Stored::Unreadable(error.to_string()),
        };
        if value["schema_version"].as_u64() != Some(u64::from(inspect::SCHEMA_VERSION)) {
            return Stored::Unreadable("unknown report schema".into());
        }
        if value["sha256"].as_str() != Some(sha256) {
            return Stored::Unreadable("the report names another file".into());
        }
        match value["analyzer"].as_u64() {
            Some(analyzer) if analyzer == u64::from(inspect::ANALYZER) => {}
            Some(_) => return Stored::AnalyzerChanged,
            None => return Stored::Unreadable("the report has no analyzer".into()),
        }
        match serde_json::from_value::<Report>(value) {
            Ok(report) if report.reason == Some(Reason::TooLarge) => {
                Stored::Unreadable("a stored report cannot be of a file that was not read".into())
            }
            Ok(report) => Stored::Current(Box::new(report)),
            Err(error) => Stored::Unreadable(error.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// Slots and the report set

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// A source archive: `artifact:<artifact id>`.
    Archive,
    /// A file the plan writes: its deployed relative path.
    Written,
    /// A kept-in-place file: its deployed relative path.
    Kept,
    /// A port build output: `RuntimeOutput.path`.
    Output,
}

/// One place a hash can be approved in. `<package id>|<name>` is its lineage key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    pub sha256: String,
    pub kind: SlotKind,
    /// A native artifact, which needs local approval. A container does not.
    pub native: bool,
}

fn is_container_name(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".zip", ".jar", ".7z"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

/// The report set of a passthrough plan, decided from the plan alone so every
/// command computes the same set: each native artifact
/// (`deploy::native_artifacts`), then each written or kept container, which is
/// a non-native entry whose path ends in `.zip`, `.jar` or `.7z`.
pub fn plan_slots(plan: &Plan) -> Result<Vec<Slot>> {
    // The native rule stays in deploy: it is asked with the resolved archives
    // only, as `plan --json` does, and without the tree baseline.
    let light = Plan {
        schema_version: plan.schema_version,
        transaction_id: plan.transaction_id.clone(),
        package_id: plan.package_id.clone(),
        package_version: plan.package_version.clone(),
        game_id: plan.game_id.clone(),
        game_root: plan.game_root.clone(),
        game_executable: plan.game_executable.clone(),
        game_sha256: plan.game_sha256.clone(),
        baseline: Vec::new(),
        writes: plan.writes.clone(),
        created_directories: Vec::new(),
        external_state: Vec::new(),
        full_baseline: plan.full_baseline,
        source_artifacts: plan
            .source_artifacts
            .iter()
            .filter(|artifact| valid_hash(&artifact.sha256))
            .cloned()
            .collect(),
        native_sources: plan.native_sources.clone(),
        verified_present: plan.verified_present.clone(),
        transaction_started_ns: None,
    };
    let native = deploy::native_artifacts(&light)?;
    let mut rest = native.as_slice();
    let mut slots = Vec::new();
    // Archives come first, in `source_artifacts` order.
    for artifact in &light.source_artifacts {
        if let Some(first) = rest.first()
            && first.name == artifact.filename
            && first.sha256 == artifact.sha256
        {
            slots.push(Slot {
                name: format!("artifact:{}", artifact.id),
                sha256: artifact.sha256.clone(),
                kind: SlotKind::Archive,
                native: true,
            });
            rest = &rest[1..];
        }
    }
    let written: BTreeSet<&str> = plan.writes.iter().map(|w| w.path.as_str()).collect();
    let mut native_paths = BTreeSet::new();
    for artifact in rest {
        native_paths.insert(artifact.name.clone());
        slots.push(Slot {
            name: artifact.name.clone(),
            sha256: artifact.sha256.clone(),
            kind: if written.contains(artifact.name.as_str()) {
                SlotKind::Written
            } else {
                SlotKind::Kept
            },
            native: true,
        });
    }
    for entry in &plan.writes {
        if !native_paths.contains(&entry.path) && is_container_name(&entry.path) {
            slots.push(Slot {
                name: entry.path.clone(),
                sha256: entry.post_sha256.clone(),
                kind: SlotKind::Written,
                native: false,
            });
        }
    }
    for entry in &plan.verified_present {
        if !native_paths.contains(&entry.path) && is_container_name(&entry.path) {
            slots.push(Slot {
                name: entry.path.clone(),
                sha256: entry.sha256.clone(),
                kind: SlotKind::Kept,
                native: false,
            });
        }
    }
    Ok(slots)
}

/// The report set of a port: its recorded outputs, in order.
pub fn port_slots(record: &RuntimeRecord) -> Vec<Slot> {
    record
        .outputs
        .iter()
        .map(|output| Slot {
            name: output.path.clone(),
            sha256: output.sha256.clone(),
            kind: SlotKind::Output,
            native: true,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Collecting reports

/// Why a file of the report set has no report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnavailableReason {
    ArchiveNotCached,
    RuntimeNotBuilt,
    FileMissing,
    HashMismatch,
    Unreadable,
}

impl UnavailableReason {
    pub const ALL: [Self; 5] = [
        Self::ArchiveNotCached,
        Self::RuntimeNotBuilt,
        Self::FileMissing,
        Self::HashMismatch,
        Self::Unreadable,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::ArchiveNotCached => "archive-not-cached",
            Self::RuntimeNotBuilt => "runtime-not-built",
            Self::FileMissing => "file-missing",
            Self::HashMismatch => "hash-mismatch",
            Self::Unreadable => "unreadable",
        }
    }
}

/// `name` is the slot name; `sha256` is null only for a port that is not built.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unavailable {
    pub name: String,
    pub sha256: Option<String>,
    pub reason: UnavailableReason,
}

/// Bounds of a collection run; tests lower them.
#[derive(Clone, Debug)]
pub struct Options {
    pub limits: Limits,
    /// Cap of a kept-in-place file and of a port output.
    pub file_cap: u64,
    /// Cap of a cached source archive.
    pub archive_cap: u64,
    /// Also compute the Authenticode fact of each file read from disk
    /// (`inspect` only, TV12). Off for every other command.
    pub signatures: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            file_cap: components::MAX_FILE_BYTES,
            archive_cap: cache::MAX_ARTIFACT_BYTES,
            signatures: false,
        }
    }
}

/// The reports of one package, as one command run sees them.
#[derive(Clone, Debug)]
pub struct Collected {
    /// The report set, in order.
    pub slots: Vec<Slot>,
    pub memo: crate::approval::Memo,
    /// Consent completeness before any stored display report is filled in.
    pub approval_incomplete: bool,
    /// Keyed by SHA-256.
    pub reports: BTreeMap<String, Report>,
    /// Hashes whose report was computed in this run from hash-checked bytes.
    /// Only these are ever written to the store.
    pub computed: BTreeSet<String>,
    pub unavailable: Vec<Unavailable>,
    /// Authenticode facts keyed by SHA-256, when `Options::signatures` is on.
    /// Never part of a report, a diff or the evidence.
    pub signatures: BTreeMap<String, SignatureFact>,
    pub hash_pin: HashPin,
    /// One line each, for stderr.
    pub warnings: Vec<String>,
}

impl Collected {
    fn empty(hash_pin: HashPin) -> Self {
        Self {
            slots: Vec::new(),
            memo: crate::approval::Memo::default(),
            approval_incomplete: false,
            reports: BTreeMap::new(),
            computed: BTreeSet::new(),
            unavailable: Vec::new(),
            signatures: BTreeMap::new(),
            hash_pin,
            warnings: Vec::new(),
        }
    }

    fn add_computed(&mut self, sha256: &str, bytes: &[u8], options: &Options, origin: Origin<'_>) {
        if !self.reports.contains_key(sha256) {
            let report = self.memo.analyze(bytes, &options.limits).clone();
            if options.signatures {
                self.signatures
                    .insert(sha256.to_owned(), signature::authenticode(&report, origin));
            }
            self.reports.insert(sha256.to_owned(), report);
            self.computed.insert(sha256.to_owned());
        }
    }

    fn add_too_large(&mut self, sha256: &str, size: u64, options: &Options) {
        if !self.reports.contains_key(sha256) {
            let report = too_large_report(sha256, size);
            if options.signatures {
                self.signatures.insert(
                    sha256.to_owned(),
                    signature::authenticode(&report, Origin::Member),
                );
            }
            self.reports.insert(sha256.to_owned(), report);
        }
    }

    fn miss(&mut self, slot: &Slot, reason: UnavailableReason) {
        self.unavailable.push(Unavailable {
            name: slot.name.clone(),
            sha256: Some(slot.sha256.clone()),
            reason,
        });
    }

    /// The reason a slot has no report, when it has none.
    pub fn unavailable_for(&self, slot: &Slot) -> Option<UnavailableReason> {
        self.unavailable
            .iter()
            .find(|entry| entry.name == slot.name)
            .map(|entry| entry.reason)
    }

    /// Writes every report computed in this run over whatever is stored, and
    /// beside it the signature fact computed from the same file, if any.
    /// Returns one warning per file that could not be stored.
    pub fn store(&self, store: &ReportStore) -> Vec<String> {
        let mut warnings = Vec::new();
        for sha256 in &self.computed {
            let Some(report) = self.reports.get(sha256) else {
                continue;
            };
            if let Err(error) = store.write(report) {
                warnings.push(format!(
                    "capability report {sha256} was not stored: {error}"
                ));
                // A fact is stored only beside a stored report.
                continue;
            }
            if let Some(fact) = self.signatures.get(sha256)
                && let Err(error) = store.write_signature(fact)
            {
                warnings.push(format!("signature fact {sha256} was not stored: {error}"));
            }
        }
        warnings
    }

    /// A stored report stands in only for a hash that already has a lineage
    /// entry in its slot and whose archive or output is no longer on this PC.
    /// It is never shown for a hash that still needs approval.
    pub fn fill_from_store(&mut self, package: &str, lineage: &Lineage, store: &ReportStore) {
        let slots = self.slots.clone();
        let mut filled = BTreeSet::new();
        for slot in &slots {
            let gone = matches!(
                (slot.kind, self.unavailable_for(slot)),
                (
                    SlotKind::Archive | SlotKind::Written,
                    Some(UnavailableReason::ArchiveNotCached)
                ) | (SlotKind::Output, Some(UnavailableReason::FileMissing))
            );
            if !gone || !lineage.has(&Lineage::key(package, &slot.name), &slot.sha256) {
                continue;
            }
            if !self.reports.contains_key(&slot.sha256) {
                let Stored::Current(report) = store.read(&slot.sha256) else {
                    continue;
                };
                self.reports.insert(slot.sha256.clone(), *report);
            }
            filled.insert(slot.name.clone());
        }
        self.unavailable
            .retain(|entry| !filled.contains(&entry.name));
    }
}

fn archive_format(name: &str) -> Option<ArchiveFormat> {
    match name {
        "zip" => Some(ArchiveFormat::Zip),
        "7z" => Some(ArchiveFormat::SevenZip),
        _ => None,
    }
}

fn candidate_slots(plan: &Plan) -> Result<Vec<Slot>> {
    let mut slots = plan_slots(plan)?;
    for file in deploy::plan_files(plan) {
        if !slots
            .iter()
            .any(|slot| slot.kind != SlotKind::Archive && slot.name == file.path)
        {
            slots.push(Slot {
                name: file.path.into(),
                sha256: file.sha256.into(),
                kind: if file.write.is_some() {
                    SlotKind::Written
                } else {
                    SlotKind::Kept
                },
                native: true,
            });
        }
    }
    // Source archives first; then writes and kept files in plan order.
    let mut ordered: Vec<_> = slots
        .iter()
        .filter(|slot| slot.kind == SlotKind::Archive)
        .cloned()
        .collect();
    for file in deploy::plan_files(plan) {
        if let Some(slot) = slots
            .iter()
            .find(|slot| slot.kind != SlotKind::Archive && slot.name == file.path)
        {
            ordered.push(slot.clone());
        }
    }
    Ok(ordered)
}

/// Reports of a passthrough plan from bytes on this PC. Each cached source
/// archive is read once, hash-checked and analysed from that buffer; the bytes
/// of a written file come from `held` (the member bytes `install` already
/// holds) or from the archive member whose SHA-256 is the planned one. A kept
/// file is read from the plan's game folder. Writes nothing.
pub fn collect_plan(
    data_dir: &Path,
    plan: &Plan,
    held: Option<&[Change]>,
    options: &Options,
) -> Collected {
    let slots = match candidate_slots(plan) {
        Ok(slots) => slots,
        Err(error) => {
            let mut out = Collected::empty(HashPin::NotChecked);
            out.warnings
                .push(format!("capability reports were not computed: {error}"));
            return out;
        }
    };
    let mut out = Collected::empty(HashPin::Matches);
    out.slots = slots.clone();
    let mut mismatch = false;
    let mut not_cached = plan
        .source_artifacts
        .iter()
        .any(|artifact| !valid_hash(&artifact.sha256));
    let mut undecoded = false;
    // Written files not resolved to bytes yet, by slot index.
    let mut open: Vec<usize> = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if slot.kind != SlotKind::Written {
            continue;
        }
        match held {
            None => open.push(index),
            Some(changes) => match changes.iter().find(|change| change.path == slot.name) {
                Some(change) if util::sha256(&change.bytes) == slot.sha256 => {
                    out.add_computed(&slot.sha256, &change.bytes, options, Origin::Member);
                }
                Some(_) => {
                    mismatch = true;
                    out.miss(slot, UnavailableReason::HashMismatch);
                }
                None => out.miss(slot, UnavailableReason::FileMissing),
            },
        }
    }
    for artifact in &plan.source_artifacts {
        if !valid_hash(&artifact.sha256) {
            continue;
        }
        let slot = slots
            .iter()
            .find(|slot| slot.kind == SlotKind::Archive && slot.sha256 == artifact.sha256);
        let read = read_cached(data_dir, &artifact.sha256, options.archive_cap);
        let bytes = match read {
            CacheRead::Bytes(bytes) => bytes,
            CacheRead::NotCached => {
                not_cached = true;
                if let Some(slot) = slot {
                    out.miss(slot, UnavailableReason::ArchiveNotCached);
                }
                continue;
            }
            CacheRead::TooLarge { size } => {
                undecoded = true;
                if let Some(slot) = slot {
                    out.add_too_large(&slot.sha256, size, options);
                }
                continue;
            }
            CacheRead::Mismatch => {
                mismatch = true;
                if let Some(slot) = slot {
                    out.miss(slot, UnavailableReason::HashMismatch);
                }
                continue;
            }
            CacheRead::Unreadable => {
                undecoded = true;
                if let Some(slot) = slot {
                    out.miss(slot, UnavailableReason::Unreadable);
                }
                continue;
            }
        };
        if let Some(slot) = slot {
            let cache_dir = data_dir.join("cache");
            out.add_computed(
                &slot.sha256,
                &bytes,
                options,
                Origin::File {
                    root: &cache_dir,
                    rel: &slot.sha256,
                    cap: options.archive_cap,
                },
            );
        }
        if open.is_empty() {
            continue;
        }
        let members = archive_format(&artifact.format)
            .ok_or_else(|| Error::new("ARCHIVE_FORMAT", "Unknown artifact archive"))
            .and_then(|format| components::read_archive_bytes(&bytes, format));
        drop(bytes);
        match members {
            Ok(members) => {
                for member in &members {
                    open.retain(|index| {
                        let slot = &slots[*index];
                        if slot.sha256 != member.sha256 {
                            return true;
                        }
                        out.add_computed(&slot.sha256, &member.bytes, options, Origin::Member);
                        false
                    });
                }
            }
            Err(error) => {
                undecoded = true;
                out.warnings.push(format!(
                    "archive {} could not be decoded for its reports: {error}",
                    artifact.id
                ));
            }
        }
    }
    for index in open {
        let slot = &slots[index];
        if out.reports.contains_key(&slot.sha256) {
            continue;
        }
        if not_cached {
            out.miss(slot, UnavailableReason::ArchiveNotCached);
        } else if undecoded {
            out.miss(slot, UnavailableReason::Unreadable);
        } else {
            mismatch = true;
            out.miss(slot, UnavailableReason::HashMismatch);
        }
    }
    for slot in slots.iter().filter(|slot| slot.kind == SlotKind::Kept) {
        match read_pinned(&plan.game_root, &slot.name, &slot.sha256, options.file_cap) {
            PinnedRead::Bytes(bytes) => out.add_computed(
                &slot.sha256,
                &bytes,
                options,
                Origin::File {
                    root: &plan.game_root,
                    rel: &slot.name,
                    cap: options.file_cap,
                },
            ),
            PinnedRead::TooLarge { size } => out.add_too_large(&slot.sha256, size, options),
            PinnedRead::Missing => {
                mismatch = true;
                out.miss(slot, UnavailableReason::FileMissing);
            }
            PinnedRead::Mismatch => {
                mismatch = true;
                out.miss(slot, UnavailableReason::HashMismatch);
            }
            PinnedRead::Unreadable => out.miss(slot, UnavailableReason::Unreadable),
        }
    }
    if let Ok(set) = crate::approval::set(plan, &out.memo) {
        out.approval_incomplete = set.iter().any(|r| {
            r.approval.iter().any(|why| why == "content-not-read")
                && out.unavailable.iter().any(|u| {
                    u.name == r.artifact.name && u.reason == UnavailableReason::ArchiveNotCached
                })
        });
        out.slots.retain(|slot| {
            set.iter().any(|r| {
                r.artifact.sha256 == slot.sha256
                    && (r.artifact.name == slot.name || slot.kind == SlotKind::Archive)
            })
        });
        for slot in &mut out.slots {
            slot.native = true;
        }
        let hashes: BTreeSet<_> = out.slots.iter().map(|slot| slot.sha256.clone()).collect();
        out.reports.retain(|hash, _| hashes.contains(hash));
        out.computed.retain(|hash| hashes.contains(hash));
        out.signatures.retain(|hash, _| hashes.contains(hash));
        out.unavailable
            .retain(|entry| out.slots.iter().any(|slot| slot.name == entry.name));
    }
    out.hash_pin = if mismatch {
        HashPin::Mismatch
    } else if not_cached {
        HashPin::NotChecked
    } else {
        HashPin::Matches
    };
    out
}

/// Reports of a port's build outputs, read from its runtime folder. With no
/// runtime record each declared output is listed as not built. Writes nothing.
pub fn collect_port(
    data_dir: &Path,
    package: &Package,
    record: Option<&RuntimeRecord>,
    options: &Options,
) -> Collected {
    let Some(record) = record else {
        let mut out = Collected::empty(HashPin::NotChecked);
        match runtime::recipe(package) {
            Ok(recipe) => {
                for path in recipe.outputs {
                    out.unavailable.push(Unavailable {
                        name: path,
                        sha256: None,
                        reason: UnavailableReason::RuntimeNotBuilt,
                    });
                }
            }
            Err(error) => out
                .warnings
                .push(format!("capability reports were not computed: {error}")),
        }
        return out;
    };
    let mut out = Collected::empty(HashPin::Matches);
    out.slots = port_slots(record);
    let root = match runtime::runtime_dir(data_dir, package) {
        Ok(root) => root,
        Err(error) => {
            out.warnings
                .push(format!("capability reports were not computed: {error}"));
            for slot in out.slots.clone() {
                out.miss(&slot, UnavailableReason::Unreadable);
            }
            return out;
        }
    };
    let mut mismatch = false;
    for slot in out.slots.clone() {
        match read_pinned(&root, &slot.name, &slot.sha256, options.file_cap) {
            PinnedRead::Bytes(bytes) => out.add_computed(
                &slot.sha256,
                &bytes,
                options,
                Origin::File {
                    root: &root,
                    rel: &slot.name,
                    cap: options.file_cap,
                },
            ),
            PinnedRead::TooLarge { size } => out.add_too_large(&slot.sha256, size, options),
            PinnedRead::Missing => {
                mismatch = true;
                out.miss(&slot, UnavailableReason::FileMissing);
            }
            PinnedRead::Mismatch => {
                mismatch = true;
                out.miss(&slot, UnavailableReason::HashMismatch);
            }
            PinnedRead::Unreadable => out.miss(&slot, UnavailableReason::Unreadable),
        }
    }
    if mismatch {
        out.hash_pin = HashPin::Mismatch;
    }
    out
}

/// For a command that holds no bytes (`status --json`): each slot's stored
/// report, used only when its hash has a lineage entry in that slot.
pub fn collect_stored(
    slots: Vec<Slot>,
    package: &str,
    lineage: Option<&Lineage>,
    store: &ReportStore,
) -> Collected {
    let mut out = Collected::empty(HashPin::NotChecked);
    for slot in &slots {
        if out.reports.contains_key(&slot.sha256) {
            continue;
        }
        let known = lineage
            .is_some_and(|lineage| lineage.has(&Lineage::key(package, &slot.name), &slot.sha256));
        match known.then(|| store.read(&slot.sha256)) {
            Some(Stored::Current(report)) => {
                out.reports.insert(slot.sha256.clone(), *report);
            }
            _ => out.miss(slot, UnavailableReason::FileMissing),
        }
    }
    out.slots = slots;
    out
}

// ---------------------------------------------------------------------------
// Source signature facts (HX16)

/// Writes the source fact of a port into its runtime folder
/// (`<runtime>/source-signature.json`). Only `prepare` calls this.
pub fn write_source_signature(runtime_dir: &Path, fact: &SourceSignatureFact) -> Result<()> {
    absolute_data_dir(runtime_dir)?;
    if !fact.is_well_formed() {
        return Err(Error::new(
            "REPORT_NOT_STORED",
            "A source fact that is not well formed is never stored",
        ));
    }
    reject_link_chain(runtime_dir)?;
    if !fs::symlink_metadata(runtime_dir)?.is_dir() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "The runtime folder is not a directory",
        ));
    }
    util::atomic_write(
        &runtime_dir.join(SOURCE_SIGNATURE_FILE),
        &serde_json::to_vec(fact)?,
    )
}

/// The source fact recorded for `rev`: `Ok(None)` when there is none or the
/// runtime folder is absent, an error for a file that cannot be used.
pub fn read_source_signature(runtime_dir: &Path, rev: &str) -> Result<Option<SourceSignatureFact>> {
    absolute_data_dir(runtime_dir)?;
    match fs::symlink_metadata(runtime_dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    reject_link_chain(runtime_dir)?;
    let Some(bytes) = read_bounded(&runtime_dir.join(SOURCE_SIGNATURE_FILE), MAX_FACT_BYTES)?
    else {
        return Ok(None);
    };
    let fact: SourceSignatureFact = serde_json::from_slice(&bytes)?;
    if fact.rev != rev || !fact.is_well_formed() {
        return Err(Error::new(
            "REPORT_UNREADABLE",
            "The source fact is not well formed or names another commit",
        ));
    }
    Ok(Some(fact))
}

// ---------------------------------------------------------------------------
// Lineage

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineageEntry {
    pub sha256: String,
    /// Informational `unix:<seconds>`: when the entry was appended.
    pub approved_at: String,
}

/// `<data>/reports/lineage.json`: which hash was approved in each slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lineage {
    pub schema_version: u32,
    pub entries: BTreeMap<String, Vec<LineageEntry>>,
}

impl Default for Lineage {
    fn default() -> Self {
        Self {
            schema_version: LINEAGE_SCHEMA,
            entries: BTreeMap::new(),
        }
    }
}

impl Lineage {
    /// `<package id>|<slot>`. A slot never holds `|`: ids are `[a-z0-9-]` and
    /// relative paths refuse it.
    pub fn key(package: &str, slot: &str) -> String {
        format!("{package}|{slot}")
    }

    pub fn has(&self, key: &str, sha256: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entries| entries.iter().any(|entry| entry.sha256 == sha256))
    }

    /// The diff baseline: the newest entry under the key whose hash differs.
    pub fn baseline(&self, key: &str, sha256: &str) -> Option<&str> {
        self.entries
            .get(key)?
            .iter()
            .rev()
            .find(|entry| entry.sha256 != sha256)
            .map(|entry| entry.sha256.as_str())
    }

    /// What the reader accepts as a key. The writer leaves out any other key,
    /// so one long file name cannot make the whole record unreadable.
    fn valid_key(key: &str) -> bool {
        !key.is_empty()
            && key.len() <= 4096
            && key.contains('|')
            && !key.chars().any(char::is_control)
    }

    fn validate(&self) -> Result<()> {
        let bad = self.schema_version != LINEAGE_SCHEMA
            || self.entries.len() > MAX_LINEAGE_KEYS
            || self.entries.iter().any(|(key, entries)| {
                !Self::valid_key(key)
                    || entries.is_empty()
                    || entries.len() > MAX_LINEAGE_ENTRIES
                    || entries.iter().any(|entry| {
                        !valid_hash(&entry.sha256)
                            || entry
                                .approved_at
                                .strip_prefix("unix:")
                                .and_then(|value| value.parse::<u64>().ok())
                                .is_none()
                    })
            });
        if bad {
            return Err(Error::new(
                "LINEAGE_UNREADABLE",
                "lineage.json is not a valid lineage record",
            ));
        }
        Ok(())
    }
}

/// Reads the lineage file without a lock and without creating anything. An
/// absent file is an empty lineage. A file that is there but cannot be used is
/// `LINEAGE_UNREADABLE`; a linked path keeps its own error code.
pub fn read_lineage(data_dir: &Path) -> Result<Lineage> {
    absolute_data_dir(data_dir)?;
    let dir = data_dir.join(REPORTS_DIR);
    check_reports_dir(&dir)?;
    let path = dir.join(LINEAGE_FILE);
    let bytes = match read_bounded(&path, MAX_LINEAGE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(Lineage::default()),
        Err(error) if error.code == "PATH_ESCAPE" => return Err(error),
        Err(error) => return Err(Error::new("LINEAGE_UNREADABLE", error.to_string())),
    };
    let lineage: Lineage = serde_json::from_slice(&bytes)
        .map_err(|error| Error::new("LINEAGE_UNREADABLE", error.to_string()))?;
    lineage.validate()?;
    Ok(lineage)
}

/// What one append did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Appended {
    /// Entries written.
    pub added: usize,
    /// Keys left out because 4,096 keys exist or the file would pass 1 MiB.
    pub skipped: Vec<String>,
    /// Keys left out because the reader would refuse them: over 4,096 bytes
    /// or with a control character.
    pub refused: Vec<String>,
    /// The file on disk could not be read and was replaced.
    pub replaced_unreadable: bool,
}

/// Appends one entry per slot whose newest entry is another hash. Called only
/// after the native approval gate returned success. Best effort: the caller
/// turns any error into one warning and carries on.
pub fn append_lineage(data_dir: &Path, package: &str, slots: &[Slot]) -> Result<Appended> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| Error::new("CLOCK", error.to_string()))?
        .as_secs();
    append_lineage_with(data_dir, package, slots, LINEAGE_LOCK_WAIT, now)
}

fn load_for_append(data_dir: &Path) -> Result<(Lineage, bool)> {
    match read_lineage(data_dir) {
        Ok(lineage) => Ok((lineage, false)),
        // Treated as missing: the write below replaces it.
        Err(error) if error.code == "LINEAGE_UNREADABLE" => Ok((Lineage::default(), true)),
        Err(error) => Err(error),
    }
}

/// The entries to append as `(key, hash)`, and the keys left out because the
/// reader would refuse them.
type Pending<'a> = (Vec<(String, &'a str)>, Vec<String>);

fn pending<'a>(lineage: &Lineage, package: &str, slots: &'a [Slot]) -> Pending<'a> {
    let mut seen = BTreeSet::new();
    let mut refused = Vec::new();
    let entries = slots
        .iter()
        .filter(|slot| valid_hash(&slot.sha256))
        .map(|slot| (Lineage::key(package, &slot.name), slot.sha256.as_str()))
        .filter(|(key, sha256)| {
            if !seen.insert(key.clone()) {
                return false;
            }
            if !Lineage::valid_key(key) {
                refused.push(key.clone());
                return false;
            }
            lineage
                .entries
                .get(key)
                .and_then(|entries| entries.last())
                .is_none_or(|newest| newest.sha256 != *sha256)
        })
        .collect();
    (entries, refused)
}

pub fn append_lineage_with(
    data_dir: &Path,
    package: &str,
    slots: &[Slot],
    wait: Duration,
    now_secs: u64,
) -> Result<Appended> {
    let (lineage, unreadable) = load_for_append(data_dir)?;
    let (entries, refused) = pending(&lineage, package, slots);
    if !unreadable && entries.is_empty() {
        // Nothing to write: no folder, no lock file.
        return Ok(Appended {
            refused,
            ..Appended::default()
        });
    }
    let dir = data_dir.join(REPORTS_DIR);
    check_reports_dir(&dir)?;
    fs::create_dir_all(&dir)?;
    check_reports_dir(&dir)?;
    let lock_path = dir.join(LINEAGE_LOCK);
    if fs::symlink_metadata(&lock_path).is_ok() {
        util::reject_link(&lock_path)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(_) if started.elapsed() < wait => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                return Err(Error::new(
                    "LINEAGE_BUSY",
                    format!("lineage.lock stayed taken: {error}"),
                ));
            }
        }
    }
    // Read again under the lock: another command may have appended meanwhile.
    let (mut lineage, unreadable) = load_for_append(data_dir)?;
    let mut done = Appended {
        replaced_unreadable: unreadable,
        refused,
        ..Appended::default()
    };
    for (key, sha256) in pending(&lineage, package, slots).0 {
        if !lineage.entries.contains_key(&key) && lineage.entries.len() >= MAX_LINEAGE_KEYS {
            done.skipped.push(key);
            continue;
        }
        let before = lineage.entries.get(&key).cloned();
        let entries = lineage.entries.entry(key.clone()).or_default();
        entries.push(LineageEntry {
            sha256: sha256.to_owned(),
            approved_at: format!("unix:{now_secs}"),
        });
        while entries.len() > MAX_LINEAGE_ENTRIES {
            entries.remove(0);
        }
        if serde_json::to_vec(&lineage)?.len() > MAX_LINEAGE_BYTES {
            match before {
                Some(entries) => lineage.entries.insert(key.clone(), entries),
                None => lineage.entries.remove(&key),
            };
            done.skipped.push(key);
            continue;
        }
        done.added += 1;
    }
    if done.added > 0 || unreadable {
        let bytes = serde_json::to_vec(&lineage)?;
        if bytes.len() > MAX_LINEAGE_BYTES {
            return Err(Error::new("LINEAGE_LIMIT", "lineage.json would pass 1 MiB"));
        }
        util::atomic_write(&dir.join(LINEAGE_FILE), &bytes)?;
    }
    drop(lock);
    Ok(done)
}

// ---------------------------------------------------------------------------
// Capability diff

/// Closed set; `None` (JSON null) means a full comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffReason {
    NotFullyAnalysed,
    NotAnalysed,
    AnalyzerChanged,
    BaselineReportMissing,
    LineageUnreadable,
    NoBaseline,
}

impl DiffReason {
    pub const ALL: [Self; 6] = [
        Self::NotFullyAnalysed,
        Self::NotAnalysed,
        Self::AnalyzerChanged,
        Self::BaselineReportMissing,
        Self::LineageUnreadable,
        Self::NoBaseline,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::NotFullyAnalysed => "not-fully-analysed",
            Self::NotAnalysed => "not-analysed",
            Self::AnalyzerChanged => "analyzer-changed",
            Self::BaselineReportMissing => "baseline-report-missing",
            Self::LineageUnreadable => "lineage-unreadable",
            Self::NoBaseline => "no-baseline",
        }
    }
}

/// Always an object. The lists hold ids sorted as in a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diff {
    pub baseline_sha256: Option<String>,
    pub reason: Option<DiffReason>,
    pub added: Vec<Capability>,
    pub removed: Vec<Capability>,
    pub notes_added: Vec<Note>,
    pub notes_removed: Vec<Note>,
}

impl Diff {
    fn empty(baseline: Option<&str>, reason: DiffReason) -> Self {
        Self {
            baseline_sha256: baseline.map(str::to_owned),
            reason: Some(reason),
            added: Vec::new(),
            removed: Vec::new(),
            notes_added: Vec::new(),
            notes_removed: Vec::new(),
        }
    }
}

fn truncated(report: &Report) -> bool {
    report
        .members
        .as_ref()
        .is_some_and(|members| members.truncated)
}

fn fully_read(report: &Report) -> bool {
    report.analysis == Analysis::Full && !truncated(report)
}

/// Compares a report with the stored report of its baseline. The reasons are
/// tested in a fixed order and the first that applies wins:
/// `baseline-report-missing`, `analyzer-changed`, `not-analysed`,
/// `not-fully-analysed`, then a full comparison.
pub fn diff_reports(current: &Report, baseline_sha256: &str, baseline: &Stored) -> Diff {
    let baseline_report = match baseline {
        Stored::Missing | Stored::Unreadable(_) => {
            return Diff::empty(Some(baseline_sha256), DiffReason::BaselineReportMissing);
        }
        Stored::AnalyzerChanged => {
            return Diff::empty(Some(baseline_sha256), DiffReason::AnalyzerChanged);
        }
        Stored::Current(report) => report,
    };
    if current.analyzer != baseline_report.analyzer {
        return Diff::empty(Some(baseline_sha256), DiffReason::AnalyzerChanged);
    }
    if current.analysis == Analysis::None || baseline_report.analysis == Analysis::None {
        return Diff::empty(Some(baseline_sha256), DiffReason::NotAnalysed);
    }
    let ids = |report: &Report| -> BTreeSet<Capability> {
        report.capabilities.iter().map(|found| found.id).collect()
    };
    let notes = |report: &Report| -> BTreeSet<Note> { report.notes.iter().copied().collect() };
    let (now, before) = (ids(current), ids(baseline_report));
    let (notes_now, notes_before) = (notes(current), notes(baseline_report));
    let mut diff = Diff {
        baseline_sha256: Some(baseline_sha256.to_owned()),
        reason: None,
        added: now.difference(&before).copied().collect(),
        removed: before.difference(&now).copied().collect(),
        notes_added: notes_now.difference(&notes_before).copied().collect(),
        notes_removed: notes_before.difference(&notes_now).copied().collect(),
    };
    if !fully_read(current) || !fully_read(baseline_report) {
        // `added` stays, so an update cannot hide a new capability by making
        // itself hard to read.
        diff.reason = Some(DiffReason::NotFullyAnalysed);
        diff.removed.clear();
        diff.notes_removed.clear();
    }
    diff
}

/// One diff per hash that has a report, keyed by SHA-256. A hash that fills
/// more than one slot uses the first slot in report-set order. `lineage` is
/// `None` when `lineage.json` could not be read.
pub fn diffs(
    package: &str,
    collected: &Collected,
    lineage: Option<&Lineage>,
    store: &ReportStore,
) -> BTreeMap<String, Diff> {
    let mut out = BTreeMap::new();
    for slot in &collected.slots {
        let Some(report) = collected.reports.get(&slot.sha256) else {
            continue;
        };
        if out.contains_key(&slot.sha256) {
            continue;
        }
        let diff = match lineage {
            None => Diff::empty(None, DiffReason::LineageUnreadable),
            Some(lineage) => {
                match lineage.baseline(&Lineage::key(package, &slot.name), &slot.sha256) {
                    None => Diff::empty(None, DiffReason::NoBaseline),
                    Some(baseline) => diff_reports(report, baseline, &store.read(baseline)),
                }
            }
        };
        out.insert(slot.sha256.clone(), diff);
    }
    out
}

// ---------------------------------------------------------------------------
// Evidence and level

/// Every check lists its outcomes worst first; the package value is the worst
/// value over its artifacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HashPin {
    Mismatch,
    /// The bytes are not on this PC, or this command did not hash them.
    NotChecked,
    Matches,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlocklistCheck {
    Listed,
    /// The blocklist file does not load.
    Unreadable,
    NotListed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LocalApproval {
    Missing,
    Present,
    NotNeeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapabilityCheck {
    /// At least one expected report is missing.
    NotAvailable,
    /// At least one report has `analysis: none`.
    NotAnalysed,
    /// At least one report is `partial` or truncated.
    Partial,
    /// Every report is `full`.
    Ran,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PinnedSource {
    /// A port that nosblox built on this PC from the pinned commit.
    Recorded,
    NotApplicable,
}

impl HashPin {
    pub const ALL: [Self; 3] = [Self::Mismatch, Self::NotChecked, Self::Matches];
    pub fn id(self) -> &'static str {
        match self {
            Self::Mismatch => "mismatch",
            Self::NotChecked => "not-checked",
            Self::Matches => "matches",
        }
    }
}

impl BlocklistCheck {
    pub const ALL: [Self; 3] = [Self::Listed, Self::Unreadable, Self::NotListed];
    pub fn id(self) -> &'static str {
        match self {
            Self::Listed => "listed",
            Self::Unreadable => "unreadable",
            Self::NotListed => "not-listed",
        }
    }

    /// From the result of a blocklist read (`TrustStore::check_hashes`):
    /// `REVOKED_HASH` is `listed`, every other error is `unreadable`.
    pub fn of(result: &Result<()>) -> Self {
        match result {
            Ok(()) => Self::NotListed,
            Err(error) if error.code == "REVOKED_HASH" => Self::Listed,
            Err(_) => Self::Unreadable,
        }
    }
}

impl LocalApproval {
    pub const ALL: [Self; 3] = [Self::Missing, Self::Present, Self::NotNeeded];
    pub fn id(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Present => "present",
            Self::NotNeeded => "not-needed",
        }
    }
}

impl CapabilityCheck {
    pub const ALL: [Self; 4] = [
        Self::NotAvailable,
        Self::NotAnalysed,
        Self::Partial,
        Self::Ran,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::NotAvailable => "not-available",
            Self::NotAnalysed => "not-analysed",
            Self::Partial => "partial",
            Self::Ran => "ran",
        }
    }

    /// Over every report the package expects: each slot of its report set.
    pub fn of(collected: &Collected) -> Self {
        if !collected.unavailable.is_empty()
            || collected
                .slots
                .iter()
                .any(|slot| !collected.reports.contains_key(&slot.sha256))
        {
            return Self::NotAvailable;
        }
        let reports = || {
            collected
                .slots
                .iter()
                .filter_map(|slot| collected.reports.get(&slot.sha256))
        };
        if reports().any(|report| report.analysis == Analysis::None) {
            Self::NotAnalysed
        } else if reports().any(|report| !fully_read(report)) {
            Self::Partial
        } else {
            Self::Ran
        }
    }
}

impl PinnedSource {
    pub const ALL: [Self; 2] = [Self::Recorded, Self::NotApplicable];
    pub fn id(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::NotApplicable => "not-applicable",
        }
    }
}

/// The only levels this slice can reach. `scanned`, `source-matched` and
/// `reviewed` need evidence nosblox does not have, so no code path names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Blocked,
    Unverified,
}

impl Level {
    pub fn id(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Unverified => "unverified",
        }
    }
}

/// The five checks that can vary. The other four are fixed in this slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvidenceInput {
    pub hash_pin: HashPin,
    pub local_approval: LocalApproval,
    pub blocklist: BlocklistCheck,
    pub capability_report: CapabilityCheck,
    pub built_from_pinned_source: PinnedSource,
    pub curator_recorded: bool,
    pub rebuild_recorded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub outcome: &'static str,
}

/// Local records of what nosblox checked on this PC. Not a safety result, and
/// it holds no timestamp: the outcomes are computed when the command runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub level: Level,
    pub checks: Vec<Check>,
}

/// The nine check ids, in the order `checks` always has.
pub const CHECK_IDS: [&str; 9] = [
    "hash-pin",
    "local-approval",
    "blocklist",
    "capability-report",
    "built-from-pinned-source",
    "antivirus",
    "dependency-scan",
    "reproducible-build",
    "curator-attestation",
];

/// `level` is `blocked` only when a hash of the package is on the local
/// blocklist. Everything else is `unverified`, whatever the other checks say.
pub fn evidence(input: &EvidenceInput) -> Evidence {
    let outcomes = [
        input.hash_pin.id(),
        input.local_approval.id(),
        input.blocklist.id(),
        input.capability_report.id(),
        input.built_from_pinned_source.id(),
        "not-run",
        "not-run",
        if input.rebuild_recorded {
            "recorded"
        } else {
            "not-run"
        },
        if input.curator_recorded {
            "recorded"
        } else {
            "none"
        },
    ];
    Evidence {
        level: if input.blocklist == BlocklistCheck::Listed {
            Level::Blocked
        } else {
            Level::Unverified
        },
        checks: CHECK_IDS
            .iter()
            .zip(outcomes)
            .map(|(id, outcome)| Check { id, outcome })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_names_are_decided_by_the_three_suffixes_only() {
        for name in ["a.zip", "Data/x.JAR", "b.7Z", "dir.zip/inner.7z"] {
            assert!(is_container_name(name), "{name}");
        }
        for name in ["a.zip.txt", "zip", "a.dll", "a.jar/readme"] {
            assert!(!is_container_name(name), "{name}");
        }
    }

    #[test]
    fn every_closed_id_is_distinct_and_matches_its_serialised_form() {
        for reason in UnavailableReason::ALL {
            assert_eq!(serde_json::json!(reason), reason.id());
        }
        for reason in DiffReason::ALL {
            assert_eq!(serde_json::json!(reason), reason.id());
        }
        assert_eq!(serde_json::json!(Level::Blocked), Level::Blocked.id());
        assert_eq!(serde_json::json!(Level::Unverified), Level::Unverified.id());
        let ids: BTreeSet<&str> = CHECK_IDS.iter().copied().collect();
        assert_eq!(ids.len(), CHECK_IDS.len());
    }
}
