//! Bring-your-own-file check (hub-redesign.md D6 and flow 4; backlog HX10).
//!
//! A port-model entry lists the files a player may supply (`user_files`, ADR 0014)
//! by SHA-256 and size; it never names a path. The player points nosblox at their
//! own file. It is opened read-only with full sharing, never followed through a
//! link, size-checked first and hashed only when an accepted file has that size.
//! The file never leaves the PC: it is not uploaded, copied, cached, logged or
//! sent to `nosblox-social`, and it is never modified, moved or deleted.
//!
//! On a match one small record is written under the data root,
//! `user-files/<package>/<user-file>.json`, readable by the current user alone
//! (the same user-only files as `ports::secret`). It is the only place nosblox
//! writes the path: a pinned release receives it as an argument of its own
//! process (`ports::release`), and no plan or session file holds it.
//! [`verified_path`] re-checks that record before each use and re-hashes a file
//! that changed; `unchanged_path` is its read-only form, which never hashes.
//!
//! Not built: finding the file in a known location (no location list exists and
//! scanning a player's disk needs its own decision), and running a project's own
//! extractor (D6b).
use crate::{
    Error, Result,
    catalog::{AcceptedFile, MAX_USER_FILE_BYTES, Package},
    ports::secret,
    util::{self, FileIdentity},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Folder under the data root that holds the records.
pub const RECORD_DIR: &str = "user-files";
pub const RECORD_SCHEMA: &str = "nosblox-user-file-record/v1";
/// Bounded read buffer for hashing.
pub const HASH_BUFFER_BYTES: usize = 64 * 1024;

/// No record, or the recorded file is gone.
pub const MISSING: &str = "USER_FILE_MISSING";
/// The file no longer matches its record or any accepted file.
pub const CHANGED: &str = "USER_FILE_CHANGED";
/// The recorded hash is no longer on the entry's accepted list.
pub const NOT_ACCEPTED: &str = "USER_FILE_NOT_ACCEPTED";
pub const TOO_LARGE: &str = "USER_FILE_TOO_LARGE";
pub const UNREADABLE: &str = "USER_FILE_UNREADABLE";
pub const NOT_REGULAR: &str = "USER_FILE_NOT_REGULAR";
pub const CHANGED_WHILE_READING: &str = "USER_FILE_CHANGED_WHILE_READING";
/// The given path is not absolute, has `..` or is not valid Unicode.
pub const PATH: &str = "USER_FILE_PATH";
/// The package has no player-file requirement with this id, or an id is malformed.
pub const UNKNOWN: &str = "USER_FILE_UNKNOWN";
/// The record could not be written or removed, or the data root is not absolute.
pub const RECORD: &str = "USER_FILE_RECORD";

/// Every error code this module returns, closed.
pub const ERROR_CODES: [&str; 10] = [
    MISSING,
    CHANGED,
    NOT_ACCEPTED,
    TOO_LARGE,
    UNREADABLE,
    NOT_REGULAR,
    CHANGED_WHILE_READING,
    PATH,
    UNKNOWN,
    RECORD,
];

/// The result of one check, closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Matched,
    NoMatch,
    TooLarge,
    Unreadable,
    NotARegularFile,
    ChangedWhileReading,
}
pub const OUTCOMES: [&str; 6] = [
    "matched",
    "no-match",
    "too-large",
    "unreadable",
    "not-a-regular-file",
    "changed-while-reading",
];
impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Matched => OUTCOMES[0],
            Self::NoMatch => OUTCOMES[1],
            Self::TooLarge => OUTCOMES[2],
            Self::Unreadable => OUTCOMES[3],
            Self::NotARegularFile => OUTCOMES[4],
            Self::ChangedWhileReading => OUTCOMES[5],
        }
    }
    /// The error code [`verified_path`] uses for this read result.
    fn code(self) -> &'static str {
        match self {
            Self::Matched | Self::NoMatch => CHANGED,
            Self::TooLarge => TOO_LARGE,
            Self::Unreadable => UNREADABLE,
            Self::NotARegularFile => NOT_REGULAR,
            Self::ChangedWhileReading => CHANGED_WHILE_READING,
        }
    }
}

/// What a check found. Holds no path. `sha256` of a file that did not match is
/// shown to the player only and never stored.
#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub package: String,
    pub user_file: String,
    pub result: Outcome,
    /// `matched`: the accepted file's label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted_label: Option<String>,
    /// The measured size, when it could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The measured SHA-256, when the file was hashed completely.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// `no-match` only: `size` (stopped before hashing) or `sha256`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mismatch: Option<&'static str>,
    /// Bytes read for hashing; 0 when the check stopped before hashing.
    pub hashed_bytes: u64,
    /// True when a record was written (only on `matched`).
    pub recorded: bool,
    pub message: String,
}

/// The one record of a matched file. The path is private machine data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub schema: String,
    pub package: String,
    pub user_file: String,
    pub sha256: String,
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub modified_unix_ns: i64,
    /// Volume serial and file index on Windows, device and inode on Unix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_identity: Option<FileIdentity>,
    pub path: PathBuf,
    pub checked_at_unix: u64,
}

/// Size, time and identity of an open file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Measured {
    pub size: u64,
    pub modified_unix_ns: i64,
    pub identity: Option<FileIdentity>,
}

/// A read refusal: the file is absent, or one of the closed read results.
#[derive(Debug)]
pub(crate) enum Refusal {
    NotFound,
    Read(Outcome, String),
}
impl Refusal {
    fn outcome(self) -> (Outcome, String) {
        match self {
            Self::NotFound => (Outcome::Unreadable, "The file was not found".into()),
            Self::Read(outcome, message) => (outcome, message),
        }
    }
    fn error(self) -> Error {
        match self {
            Self::NotFound => Error::new(MISSING, "The checked file is gone; check it again"),
            Self::Read(outcome, message) => Error::new(outcome.code(), message),
        }
    }
}

/// Lowercase letters, digits and hyphens, at most 80 (the manifest id rule).
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `<data_root>/user-files/<package>/<user_file>.json`; both ids checked first.
pub fn record_path(data_root: &Path, package_id: &str, user_file_id: &str) -> Result<PathBuf> {
    if !valid_id(package_id) || !valid_id(user_file_id) {
        return Err(Error::new(UNKNOWN, "Invalid package or player-file id"));
    }
    if !data_root.is_absolute() {
        return Err(Error::new(RECORD, "Data directory must be absolute"));
    }
    Ok(data_root
        .join(RECORD_DIR)
        .join(package_id)
        .join(format!("{user_file_id}.json")))
}

/// The requirement `user_file_id` of `package`.
pub fn requirement<'a>(
    package: &'a Package,
    user_file_id: &str,
) -> Result<&'a crate::catalog::UserFile> {
    package
        .user_files
        .iter()
        .find(|file| file.id == user_file_id)
        .ok_or_else(|| {
            Error::new(
                UNKNOWN,
                format!(
                    "{} has no player-file requirement {user_file_id:?}",
                    package.id
                ),
            )
        })
}

/// A path the player gave: absolute, no `..`, valid Unicode (the record is JSON).
/// Errors never quote the path.
fn require_usable_path(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::new(
            PATH,
            "Give the full path of your file (an absolute path)",
        ));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Error::new(
            PATH,
            "Give the full path of your file without '..'",
        ));
    }
    if path.to_str().is_none() {
        return Err(Error::new(PATH, "The path is not valid Unicode"));
    }
    Ok(())
}

/// Path shapes that never name a regular file: Windows device and verbatim
/// namespaces (`\\.\`, `\\?\`), alternate data streams (`file:stream`) and
/// reserved device names. Plain drive and `\\server\share` paths pass; what they
/// open is checked on the handle.
fn shape_refusal(path: &Path) -> Option<&'static str> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let mut components = path.components();
        match components.next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(_) | Prefix::UNC(..) => {}
                Prefix::DeviceNS(_)
                | Prefix::Verbatim(_)
                | Prefix::VerbatimDisk(_)
                | Prefix::VerbatimUNC(..) => {
                    return Some("Device and verbatim paths (\\\\.\\, \\\\?\\) are not accepted");
                }
            },
            _ => return Some("The path has no drive or share"),
        }
        for component in components {
            let Component::Normal(name) = component else {
                continue;
            };
            let name = name.to_string_lossy();
            if name.contains(':') {
                return Some("Alternate data streams (name:stream) are not accepted");
            }
            let stem = name
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end_matches(' ')
                .to_ascii_uppercase();
            let numbered = (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit();
            if numbered
                || matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
            {
                return Some("Reserved device names are not files");
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

fn unix_ns(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).ok(),
        Err(before) => i64::try_from(before.duration().as_nanos()).ok().map(|n| -n),
    }
}

fn measure(file: &File) -> std::result::Result<Measured, Refusal> {
    let unreadable = |message: String| Refusal::Read(Outcome::Unreadable, message);
    let metadata = file
        .metadata()
        .map_err(|e| unreadable(format!("Cannot read the file's size: {e}")))?;
    let modified = metadata
        .modified()
        .map_err(|e| unreadable(format!("Cannot read the file's time: {e}")))?;
    let modified_unix_ns = unix_ns(modified)
        .ok_or_else(|| unreadable("The file's modification time is out of range".into()))?;
    Ok(Measured {
        size: metadata.len(),
        modified_unix_ns,
        identity: util::file_identity(file).ok(),
    })
}

/// Opens `path` read-only on one handle, sharing read, write and delete, without
/// following a final link, and checks on that handle that it is a regular disk
/// file. Every later step uses this handle; the path is never reopened.
pub(crate) fn open_regular(path: &Path) -> std::result::Result<(File, Measured), Refusal> {
    let not_regular = |message: &str| Refusal::Read(Outcome::NotARegularFile, message.into());
    if let Some(reason) = shape_refusal(path) {
        return Err(not_regular(reason));
    }
    let link = fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refusal::NotFound,
        _ => Refusal::Read(Outcome::Unreadable, format!("Cannot read the file: {e}")),
    })?;
    if let Some(reason) = irregular(&link) {
        return Err(not_regular(reason));
    }
    let file = open_shared(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refusal::NotFound,
        _ => Refusal::Read(Outcome::Unreadable, format!("Cannot open the file: {e}")),
    })?;
    let metadata = file.metadata().map_err(|e| {
        Refusal::Read(
            Outcome::Unreadable,
            format!("Cannot read the file's type: {e}"),
        )
    })?;
    if let Some(reason) = irregular(&metadata) {
        return Err(not_regular(reason));
    }
    if !disk_file(&file) {
        return Err(not_regular("This is a device, pipe or other special file"));
    }
    let measured = measure(&file)?;
    Ok((file, measured))
}

fn irregular(metadata: &fs::Metadata) -> Option<&'static str> {
    if metadata.file_type().is_symlink() {
        return Some("Links are not accepted; choose the file itself");
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Some("Reparse points and links are not accepted; choose the file itself");
        }
    }
    if metadata.is_dir() {
        return Some("This is a folder, not a file");
    }
    if !metadata.is_file() {
        return Some("This is a device, pipe or other special file");
    }
    None
}

#[cfg(windows)]
fn open_shared(path: &Path) -> std::io::Result<File> {
    util::access::open_with(path, util::access::FILE_GENERIC_READ, false)
}
#[cfg(unix)]
fn open_shared(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // No-follow, and a FIFO swapped in after the type check cannot block the open.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}
#[cfg(not(any(windows, unix)))]
fn open_shared(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn disk_file(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{FILE_TYPE_DISK, GetFileType},
    };
    unsafe { GetFileType(HANDLE(file.as_raw_handle())) == FILE_TYPE_DISK }
}
#[cfg(not(windows))]
fn disk_file(_file: &File) -> bool {
    true
}

/// Streams SHA-256 of the open file with a bounded buffer, reading at most its
/// measured size plus one byte, and measures again afterwards. `observer` sees
/// the running byte count after every chunk (a test hook; callers pass a no-op).
pub(crate) fn hash_open(
    file: &mut File,
    before: &Measured,
    observer: &mut dyn FnMut(u64),
) -> std::result::Result<(String, u64), Refusal> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; HASH_BUFFER_BYTES];
    let mut count = 0_u64;
    let limit = before.size.saturating_add(1);
    let mut reader = file.take(limit);
    loop {
        let n = reader.read(&mut buffer).map_err(|e| {
            Refusal::Read(Outcome::Unreadable, format!("Reading the file failed: {e}"))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        count = count.saturating_add(n as u64);
        observer(count);
    }
    let after = measure(reader.get_ref())?;
    if count != before.size
        || after.size != before.size
        || after.modified_unix_ns != before.modified_unix_ns
    {
        return Err(Refusal::Read(
            Outcome::ChangedWhileReading,
            "The file changed while it was being read; close the program using it and check again"
                .into(),
        ));
    }
    Ok((format!("{:x}", hasher.finalize()), count))
}

fn size_message(size: u64) -> String {
    format!("size does not match any accepted file ({size} bytes)")
}

/// The check itself, without a record: one open handle, size first, then hash.
/// `cap` is [`MAX_USER_FILE_BYTES`] outside tests.
pub(crate) fn inspect_with(
    path: &Path,
    accepted: &[AcceptedFile],
    cap: u64,
    observer: &mut dyn FnMut(u64),
) -> (Check, Option<Measured>) {
    let mut check = Check {
        package: String::new(),
        user_file: String::new(),
        result: Outcome::Unreadable,
        accepted_label: None,
        size: None,
        sha256: None,
        mismatch: None,
        hashed_bytes: 0,
        recorded: false,
        message: String::new(),
    };
    let refused = |mut check: Check, refusal: Refusal| {
        let (outcome, message) = refusal.outcome();
        check.result = outcome;
        check.message = message;
        (check, None)
    };
    let (mut file, measured) = match open_regular(path) {
        Ok(opened) => opened,
        Err(refusal) => return refused(check, refusal),
    };
    check.size = Some(measured.size);
    if measured.size > cap {
        check.result = Outcome::TooLarge;
        check.message = format!(
            "The file is larger than the {cap}-byte limit ({} bytes)",
            measured.size
        );
        return (check, None);
    }
    if !accepted.iter().any(|file| file.size == measured.size) {
        check.result = Outcome::NoMatch;
        check.mismatch = Some("size");
        check.message = size_message(measured.size);
        return (check, None);
    }
    let (digest, count) = match hash_open(&mut file, &measured, observer) {
        Ok(hashed) => hashed,
        Err(refusal) => return refused(check, refusal),
    };
    check.hashed_bytes = count;
    match accepted
        .iter()
        .find(|file| file.size == measured.size && file.sha256 == digest)
    {
        Some(found) => {
            check.result = Outcome::Matched;
            check.accepted_label = Some(found.label.clone());
            check.message = format!("Matched: {}", found.label);
            check.sha256 = Some(digest);
            (check, Some(measured))
        }
        None => {
            check.result = Outcome::NoMatch;
            check.mismatch = Some("sha256");
            check.message = "The file's SHA-256 does not match any accepted file".into();
            check.sha256 = Some(digest);
            (check, None)
        }
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes the record user-only and atomically: a new user-only temp file in the
/// record folder (created, written, flushed), then renamed over the record.
/// Every failure is [`RECORD`].
fn write_record(data_root: &Path, record: &Record) -> Result<()> {
    write_record_unmapped(data_root, record).map_err(|error| {
        Error::new(
            RECORD,
            format!(
                "The record could not be written ({}: {})",
                error.code, error.message
            ),
        )
    })
}
fn write_record_unmapped(data_root: &Path, record: &Record) -> Result<()> {
    let path = record_path(data_root, &record.package, &record.user_file)?;
    let dir = path
        .parent()
        .ok_or_else(|| Error::new("PATH_ESCAPE", "Missing parent"))?;
    create_private_dir(dir)?;
    util::reject_link(&data_root.join(RECORD_DIR))?;
    util::reject_link(dir)?;
    let temp = dir.join(format!(".nosblox-{}.tmp", util::unique_id()));
    let bytes = serde_json::to_vec_pretty(record)?;
    let result =
        secret::create_user_only(&temp, &bytes).and_then(|()| util::atomic_replace(&temp, &path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    #[cfg(not(windows))]
    File::open(dir)?.sync_all()?;
    Ok(())
}

fn create_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(dir)?;
    Ok(())
}

/// The record, if one exists. A record that is a link, not user-only, malformed or
/// about another requirement is refused as [`MISSING`]: check the file again.
pub fn read_record(
    data_root: &Path,
    package_id: &str,
    user_file_id: &str,
) -> Result<Option<Record>> {
    let path = record_path(data_root, package_id, user_file_id)?;
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => {
            return Err(Error::new(
                MISSING,
                "The record of this file cannot be read; check the file again",
            ));
        }
    }
    let unusable = |why: &str| {
        Error::new(
            MISSING,
            format!("The record of this file is unusable ({why}); check the file again"),
        )
    };
    util::reject_link(&path).map_err(|_| unusable("it is a link"))?;
    secret::check_user_only(&path).map_err(|_| unusable("it is not readable by you alone"))?;
    let record: Record = util::read_json(&path).map_err(|_| unusable("it is not valid"))?;
    if record.schema != RECORD_SCHEMA
        || record.package != package_id
        || record.user_file != user_file_id
        || !util::valid_hash(&record.sha256)
        || record.size == 0
        || record.size > MAX_USER_FILE_BYTES
        || require_usable_path(&record.path).is_err()
    {
        return Err(unusable("it does not belong to this requirement"));
    }
    Ok(Some(record))
}

/// Checks the player's file at `path` against requirement `user_file_id` of
/// `package`. On `matched` it writes the record; any other result writes nothing
/// and keeps an earlier record. `Err` only for a malformed request (unknown id,
/// relative path) or a failed record write.
pub fn check(
    data_root: &Path,
    package: &Package,
    user_file_id: &str,
    path: &Path,
) -> Result<Check> {
    check_with(
        data_root,
        package,
        user_file_id,
        path,
        MAX_USER_FILE_BYTES,
        &mut |_| {},
    )
}

pub(crate) fn check_with(
    data_root: &Path,
    package: &Package,
    user_file_id: &str,
    path: &Path,
    cap: u64,
    observer: &mut dyn FnMut(u64),
) -> Result<Check> {
    let requirement = requirement(package, user_file_id)?;
    record_path(data_root, &package.id, user_file_id)?;
    require_usable_path(path)?;
    let (mut check, measured) = inspect_with(path, &requirement.accepted, cap, observer);
    check.package = package.id.clone();
    check.user_file = user_file_id.to_owned();
    if let (Outcome::Matched, Some(measured), Some(sha256)) =
        (check.result, measured, check.sha256.clone())
    {
        write_record(
            data_root,
            &Record {
                schema: RECORD_SCHEMA.into(),
                package: package.id.clone(),
                user_file: user_file_id.to_owned(),
                sha256,
                size: measured.size,
                modified_unix_ns: measured.modified_unix_ns,
                file_identity: measured.identity,
                path: path.to_path_buf(),
                checked_at_unix: now_unix(),
            },
        )?;
        check.recorded = true;
        check.message = format!(
            "Matched: {}. Recorded on this PC only.",
            check.accepted_label.as_deref().unwrap_or_default()
        );
    }
    Ok(check)
}

/// Re-verification before use. Returns the recorded path only when the record
/// exists, the file is still a regular file, its size, modification time and file
/// identity equal the record, and the recorded SHA-256 is still accepted. When
/// size, time or identity changed it re-hashes once and updates the record on a
/// match. Never returns a path that was not just verified.
pub fn verified_path(
    data_root: &Path,
    package_id: &str,
    user_file_id: &str,
    accepted: &[AcceptedFile],
) -> Result<PathBuf> {
    verify(
        data_root,
        package_id,
        user_file_id,
        accepted,
        Some(MAX_USER_FILE_BYTES),
        &mut |_| {},
    )
}

/// [`verified_path`] for read-only callers (`release plan`, `release status` and
/// the planning step of Play): it never hashes and never writes the record. A
/// file whose size, modification time or identity changed is [`CHANGED`] until it
/// is checked again or used by a caller that may hash.
pub(crate) fn unchanged_path(
    data_root: &Path,
    package_id: &str,
    user_file_id: &str,
    accepted: &[AcceptedFile],
) -> Result<PathBuf> {
    verify(
        data_root,
        package_id,
        user_file_id,
        accepted,
        None,
        &mut |_| {},
    )
}

/// `rehash`: `None` never hashes (status); `Some(cap)` re-hashes a changed file.
pub(crate) fn verify(
    data_root: &Path,
    package_id: &str,
    user_file_id: &str,
    accepted: &[AcceptedFile],
    rehash: Option<u64>,
    observer: &mut dyn FnMut(u64),
) -> Result<PathBuf> {
    let record = read_record(data_root, package_id, user_file_id)?
        .ok_or_else(|| Error::new(MISSING, "No file has been checked for this requirement"))?;
    if !accepted
        .iter()
        .any(|file| file.sha256 == record.sha256 && file.size == record.size)
    {
        return Err(Error::new(
            NOT_ACCEPTED,
            "The entry no longer accepts the file you checked; check an accepted file",
        ));
    }
    let (mut file, measured) = open_regular(&record.path).map_err(Refusal::error)?;
    let same_identity = match (&record.file_identity, &measured.identity) {
        (Some(recorded), Some(now)) => recorded == now,
        _ => true,
    };
    if measured.size == record.size
        && measured.modified_unix_ns == record.modified_unix_ns
        && same_identity
    {
        return Ok(record.path);
    }
    let changed = || {
        Error::new(
            CHANGED,
            "The file changed since it was checked and no longer matches; check it again",
        )
    };
    let Some(cap) = rehash else {
        return Err(changed());
    };
    if measured.size > cap {
        return Err(Error::new(TOO_LARGE, "The file is larger than the limit"));
    }
    if !accepted.iter().any(|file| file.size == measured.size) {
        return Err(changed());
    }
    let (digest, _) = hash_open(&mut file, &measured, observer).map_err(Refusal::error)?;
    if !accepted
        .iter()
        .any(|file| file.size == measured.size && file.sha256 == digest)
    {
        return Err(changed());
    }
    write_record(
        data_root,
        &Record {
            sha256: digest,
            size: measured.size,
            modified_unix_ns: measured.modified_unix_ns,
            file_identity: measured.identity,
            checked_at_unix: now_unix(),
            ..record.clone()
        },
    )?;
    Ok(record.path)
}

/// State of one requirement, closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Matched,
    NotProvided,
    Changed,
}

#[derive(Clone, Debug, Serialize)]
pub struct AcceptedView {
    pub label: String,
    pub size: u64,
}

/// One requirement's status. `path` is filled only when asked for.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub user_file: String,
    pub label: String,
    pub accepted: Vec<AcceptedView>,
    pub state: State,
    /// `changed`: the error code that explains why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `matched`: the accepted file's label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// Every requirement of `package`, cheaply: no hashing. A file whose size, time or
/// identity changed shows as `changed` until it is checked again or used.
pub fn status(data_root: &Path, package: &Package, show_path: bool) -> Result<Vec<Status>> {
    let mut statuses = Vec::new();
    for requirement in &package.user_files {
        let mut status = Status {
            user_file: requirement.id.clone(),
            label: requirement.label.clone(),
            accepted: requirement
                .accepted
                .iter()
                .map(|file| AcceptedView {
                    label: file.label.clone(),
                    size: file.size,
                })
                .collect(),
            state: State::NotProvided,
            reason: None,
            message: None,
            matched_label: None,
            path: None,
        };
        let record = match read_record(data_root, &package.id, &requirement.id) {
            Ok(None) => {
                statuses.push(status);
                continue;
            }
            Ok(Some(record)) => Some(record),
            Err(error) => {
                status.state = State::Changed;
                status.reason = Some(error.code);
                status.message = Some(error.message);
                statuses.push(status);
                continue;
            }
        };
        match verify(
            data_root,
            &package.id,
            &requirement.id,
            &requirement.accepted,
            None,
            &mut |_| {},
        ) {
            Ok(_) => {
                status.state = State::Matched;
                status.matched_label = record.as_ref().and_then(|record| {
                    requirement
                        .accepted
                        .iter()
                        .find(|file| file.sha256 == record.sha256)
                        .map(|file| file.label.clone())
                });
            }
            Err(error) => {
                status.state = State::Changed;
                status.reason = Some(error.code);
                status.message = Some(error.message);
            }
        }
        if show_path {
            status.path = record.map(|record| record.path);
        }
        statuses.push(status);
    }
    Ok(statuses)
}

/// Removes the record only; the player's file is never touched. True when a
/// record existed.
pub fn forget(data_root: &Path, package_id: &str, user_file_id: &str) -> Result<bool> {
    let path = record_path(data_root, package_id, user_file_id)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => Err(Error::new(
            MISSING,
            "The record path is a folder; nothing was removed",
        )),
        // remove_file deletes a link itself, never its target.
        Ok(_) => {
            fs::remove_file(&path).map_err(|error| {
                Error::new(RECORD, format!("The record could not be removed: {error}"))
            })?;
            if let Some(dir) = path.parent() {
                let _ = fs::remove_dir(dir);
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(Error::new(
            RECORD,
            format!("The record could not be read: {error}"),
        )),
    }
}

#[cfg(test)]
#[path = "userfiles_tests.rs"]
mod tests;
