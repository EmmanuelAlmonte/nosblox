//! Player-side help for the manual prerequisites: plain guidance, where a
//! download usually lands, which file is which, already installed copies and
//! plain wrong-file diagnosis.
//!
//! Read-only. Nothing here downloads, writes, extracts to disk or executes. A
//! file is identified only by its pinned byte size and SHA-256; an unverified
//! file is at most hashed and, for diagnosis, given the bounded archive listing
//! (member names, never member bytes).
use crate::cache::read_local;
use crate::catalog::{Operation, Package};
use crate::components::{ArchiveFormat, ManualCheck, ManualSpec, archive_truncated, list_archive};
use crate::deploy::PresentRequirement;
use crate::{Error, Result, util};
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Names browsers and download tools use while a download is still running.
pub const PARTIAL_SUFFIXES: [&str; 5] = [".crdownload", ".part", ".tmp", ".download", ".!ut"];
/// Top-level entries examined per searched folder.
pub const MAX_DIR_ENTRIES: usize = 4096;
/// Files hashed per scan; only files whose size equals a pinned size are hashed.
pub const MAX_HASHED: usize = 32;
/// Files given a bounded archive listing per scan.
pub const MAX_DIAGNOSED: usize = 16;
/// Larger files are never read for diagnosis; both archives are a few MiB.
pub const MAX_DIAGNOSE_BYTES: u64 = 64 * 1024 * 1024;
/// Mod Organizer 2 instances examined.
pub const MAX_MO2_INSTANCES: usize = 32;
/// Explicit extra folders accepted per scan.
pub const MAX_EXTRA_DIRS: usize = 16;
const MAX_INI_BYTES: u64 = 1024 * 1024;

/// Plain-language guidance for one manual component.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Guide {
    /// The exact file name to click on the official files page.
    pub file_label: String,
    pub section: String,
    pub steps: Vec<String>,
    pub avoid: Vec<String>,
}

/// Short display name of a manual component.
pub fn title(spec: &ManualSpec) -> &'static str {
    match spec.check {
        ManualCheck::Skse => "SKSE64 (Skyrim Script Extender)",
        ManualCheck::AddressLibrary => "Address Library for SKSE Plugins",
    }
}

fn short_name(check: ManualCheck) -> &'static str {
    match check {
        ManualCheck::Skse => "SKSE",
        ManualCheck::AddressLibrary => "Address Library",
    }
}

/// The Nexus file name the player clicks, derived from the recorded pin: Nexus
/// saves "<file name> <mod id> <version> <date> <suffix>.<ext>".
pub fn file_label(spec: &ManualSpec) -> String {
    let derived = spec.pin.as_ref().and_then(|pin| {
        let id = mod_id(&spec.source_page)?;
        let (label, _) = pin.filename.split_once(&format!(" {id} "))?;
        (!label.trim().is_empty()).then(|| label.trim().to_owned())
    });
    derived.unwrap_or_else(|| match spec.check {
        ManualCheck::Skse => "Skyrim Script Extender (SKSE64) Steam".to_owned(),
        ManualCheck::AddressLibrary => format!(
            "Address Library All in One ({}) v{}",
            spec.game_version, spec.version
        ),
    })
}

fn mod_id(source_page: &str) -> Option<&str> {
    let rest = source_page.split("/mods/").nth(1)?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Runtime as players see it: "1.7.104" for "1.7.104.0".
fn runtime_label(version: &str) -> String {
    let mut parts: Vec<&str> = version.split('.').collect();
    while parts.len() > 3 && parts.last() == Some(&"0") {
        parts.pop();
    }
    parts.join(".")
}

pub fn guide(spec: &ManualSpec) -> Guide {
    let label = file_label(spec);
    let extension = spec
        .pin
        .as_ref()
        .and_then(|pin| pin.filename.rsplit_once('.'))
        .map(|(_, ext)| format!(".{}", ext.to_ascii_lowercase()))
        .unwrap_or_else(|| "archive".into());
    let game = runtime_label(&spec.game_version);
    let keep = format!(
        "Leave the downloaded {extension} file as it is; don't open or extract it. nosblox finds it in your Downloads folder and checks it."
    );
    let yourself = "You don't need to install it yourself: nosblox installs it for SkyCraft and can undo that again.".to_owned();
    match spec.check {
        ManualCheck::Skse => Guide {
            steps: vec![
                "Open the official SKSE64 page on Nexus Mods and sign in with your own Nexus account (a free account is enough).".into(),
                format!("Open the Files tab. Under \"Main files\", find \"{label}\", version {}.", spec.version),
                "Click \"Manual download\" and let your browser save the file.".into(),
                keep,
            ],
            avoid: vec![
                "Not the GOG version: your Skyrim is the Steam version.".into(),
                format!("Not older SKSE releases such as 2.2.6; they are for older Skyrim versions, and yours is {game}."),
                "Not SKSE VR, and not files for Skyrim Special Edition 1.5.97.".into(),
                yourself,
            ],
            file_label: label,
            section: "Main files".into(),
        },
        ManualCheck::AddressLibrary => Guide {
            steps: vec![
                "Open the official Address Library for SKSE Plugins page on Nexus Mods and sign in with your own Nexus account (a free account is enough).".into(),
                format!("Open the Files tab. Under \"Main files\", find \"{label}\"."),
                "Click \"Manual download\" and let your browser save the file.".into(),
                keep,
            ],
            avoid: vec![
                "Not the \"Offsets\" files; those are lookup tables for mod authors.".into(),
                format!("Not the Special Edition (1.5.97) or Anniversary Edition (1.6) files, and not the older 1.7.99 file. Your Skyrim is {game}."),
                yourself,
            ],
            file_label: label,
            section: "Main files".into(),
        },
    }
}

/// How much of a component is already in the game folder with its pinned bytes.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Presence {
    pub component: String,
    /// Target files the reviewed package installs for this component.
    pub total: usize,
    /// Target files already present with exactly the pinned member SHA-256.
    pub matching: usize,
    /// Target files present with other content (or not a plain file).
    pub different: usize,
    pub missing: usize,
    #[serde(skip)]
    pub requirements: Vec<PresentRequirement>,
}

impl Presence {
    /// Every target file is already present with its pinned bytes.
    pub fn satisfied(&self) -> bool {
        self.total > 0 && self.matching == self.total
    }
    /// A plain description of what install will do with existing files.
    pub fn note(&self, name: &str) -> String {
        if self.satisfied() {
            format!(
                "{name} is already installed in this Skyrim folder: all {} files match the verified version. nosblox uses them as they are, never changes them and leaves them in place when you uninstall.",
                self.total
            )
        } else if self.matching + self.different == 0 {
            format!(
                "nosblox installs {} {name} files and removes them again when you uninstall.",
                self.total
            )
        } else {
            let present = if self.missing == 0 {
                format!(
                    "All {} {name} files are already in this Skyrim folder",
                    self.total
                )
            } else {
                format!(
                    "{} of {} {name} files are already in this Skyrim folder",
                    self.matching + self.different,
                    self.total
                )
            };
            format!(
                "{present} ({} match the verified version, {} {}), so this isn't the exact verified set. nosblox installs the verified set; it backs up each existing file it replaces and puts your originals back when you uninstall.",
                self.matching,
                self.different,
                if self.different == 1 {
                    "differs"
                } else {
                    "differ"
                }
            )
        }
    }
}

/// Compares the package's reviewed target files for `component` with the game
/// folder. Errors (links, unreadable files) are returned to the caller.
pub fn presence(package: &Package, component: &str, root: &Path) -> Result<Presence> {
    let mut result = Presence {
        component: component.to_owned(),
        ..Presence::default()
    };
    let Some(spec) = package.passthrough.as_ref() else {
        return Ok(result);
    };
    for operation in &spec.operations {
        let Operation::Copy {
            artifact,
            destination,
            sha256,
            root: target_root,
            ..
        } = operation
        else {
            continue;
        };
        if artifact != component || target_root != "game" {
            continue;
        }
        result.total += 1;
        let path = util::safe_join(root, destination)?;
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => result.missing += 1,
            Err(error) => return Err(error.into()),
            Ok(metadata) if !metadata.is_file() => result.different += 1,
            Ok(_) => {
                if util::sha256_file(&path)? == *sha256 {
                    result.matching += 1;
                    result.requirements.push(PresentRequirement {
                        path: destination.clone(),
                        sha256: sha256.clone(),
                        component: component.to_owned(),
                    });
                } else {
                    result.different += 1;
                }
            }
        }
    }
    Ok(result)
}

/// Where a candidate file was found.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Downloads,
    Vortex,
    Mo2,
    Dir,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Location {
    pub source: Source,
    pub path: PathBuf,
    pub exists: bool,
    /// Why this folder was not searched, when it was skipped on purpose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<&'static str>,
}

impl Location {
    /// A folder that is not on a local drive (a network share, device or
    /// verbatim path) is listed as not searched and never touched, so a scan
    /// never opens a network connection.
    pub fn new(source: Source, path: PathBuf) -> Self {
        let local = is_local_path(&path);
        let exists = local && path.is_dir();
        Self {
            source,
            path,
            exists,
            skipped: (!local).then_some("not a folder on a local drive"),
        }
    }
}

/// An absolute path on a local drive letter (`C:\...`). UNC shares, device
/// paths (`\\?\`, `\\.\`) and relative paths are not. Elsewhere: any
/// absolute path that is not a `//` network path.
pub fn is_local_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        matches!(
            components.next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
        ) && matches!(components.next(), Some(Component::RootDir))
    }
    #[cfg(not(windows))]
    {
        path.is_absolute() && !path.to_string_lossy().starts_with("//")
    }
}

/// The user's Downloads folder. `NOSBLOX_DOWNLOADS_DIR` overrides it (tests and
/// unusual setups); otherwise the Windows Downloads known folder.
pub fn downloads_dir() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("NOSBLOX_DOWNLOADS_DIR") {
        let path = PathBuf::from(value);
        return path.is_absolute().then_some(path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::{
            Foundation::HANDLE,
            System::Com::CoTaskMemFree,
            UI::Shell::{FOLDERID_Downloads, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath},
        };
        // SAFETY: the returned buffer is owned by us and freed exactly once below.
        if let Ok(value) = unsafe {
            SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DONT_VERIFY, HANDLE::default())
        } {
            let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe { value.as_wide() }));
            unsafe { CoTaskMemFree(Some(value.0.cast())) };
            return path.is_absolute().then_some(path);
        }
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let path = PathBuf::from(home).join("Downloads");
    path.is_absolute().then_some(path)
}

/// Default download folders: Downloads, Vortex's Skyrim SE downloads and every
/// Mod Organizer 2 instance's configured download folder. Portable MO2
/// instances are not discoverable; pass them as extra folders.
pub fn default_locations() -> Vec<Location> {
    let mut locations = Vec::new();
    if let Some(path) = downloads_dir() {
        locations.push(Location::new(Source::Downloads, path));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from)
        && appdata.is_absolute()
    {
        locations.push(Location::new(
            Source::Vortex,
            appdata.join("Vortex").join("downloads").join("skyrimse"),
        ));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        && local.is_absolute()
    {
        for path in mo2_download_dirs(&local.join("ModOrganizer")) {
            locations.push(Location::new(Source::Mo2, path));
        }
    }
    locations
}

/// Download folders of the MO2 instances under `root` (normally
/// %LOCALAPPDATA%\ModOrganizer), bounded and without following links.
pub fn mo2_download_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut instances: Vec<PathBuf> = entries
        .take(MAX_DIR_ENTRIES)
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| util::reject_link(path).is_ok())
        .collect();
    instances.sort();
    instances.truncate(MAX_MO2_INSTANCES);
    instances
        .into_iter()
        .map(|instance| {
            mo2_ini_download_dir(&instance).unwrap_or_else(|| instance.join("downloads"))
        })
        .collect()
}

fn mo2_ini_download_dir(instance: &Path) -> Option<PathBuf> {
    let ini = instance.join("ModOrganizer.ini");
    let metadata = fs::symlink_metadata(&ini).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_INI_BYTES || util::reject_link(&ini).is_err() {
        return None;
    }
    let text = String::from_utf8_lossy(&fs::read(&ini).ok()?).into_owned();
    Some(parse_mo2_download_dir(&text, instance))
}

/// Reads `download_directory` from the [Settings] section of ModOrganizer.ini,
/// resolving `%BASE_DIR%` (base_directory, else the instance folder) and Qt's
/// `@ByteArray(...)` wrapper. Without a setting, MO2 uses <base>/downloads.
pub fn parse_mo2_download_dir(text: &str, instance: &Path) -> PathBuf {
    let mut section = String::new();
    let mut base = None;
    let mut download = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        if section != "settings" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote_qt(value.trim());
        match key.trim().to_ascii_lowercase().as_str() {
            "base_directory" if !value.is_empty() => base = Some(value),
            "download_directory" if !value.is_empty() => download = Some(value),
            _ => {}
        }
    }
    let base = base
        .map(|b| absolute_or(instance, &b))
        .unwrap_or_else(|| instance.to_path_buf());
    let Some(value) = download else {
        return base.join("downloads");
    };
    const BASE: &str = "%BASE_DIR%";
    match value.get(..BASE.len()) {
        Some(prefix) if prefix.eq_ignore_ascii_case(BASE) => {
            let rest = value[BASE.len()..].trim_start_matches(['/', '\\']);
            if rest.is_empty() {
                base
            } else {
                base.join(rest)
            }
        }
        _ => absolute_or(instance, &value),
    }
}

fn unquote_qt(value: &str) -> String {
    let value = value
        .strip_prefix("@ByteArray(")
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or(value);
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    value.replace("\\\\", "\\")
}

fn absolute_or(instance: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        instance.join(path)
    }
}

/// A name browsers give an unfinished download.
pub fn is_partial_download(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PARTIAL_SUFFIXES
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

/// A name that looks like one of the manual components.
pub fn looks_related(name: &str, specs: &[ManualSpec]) -> bool {
    let lower = name.to_ascii_lowercase();
    if [
        "skse",
        "script extender",
        "address library",
        "address-library",
        "addresslib",
        "versionlib",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return true;
    }
    names_mod_id(&lower, specs)
}

/// A name that clearly means one of the components itself (the Nexus file
/// names, the SKSE release archive or its mod id), not merely a mod that
/// mentions SKSE, such as "Engine Fixes - SKSE64 Plugin".
fn strongly_related(name: &str, specs: &[ManualSpec]) -> bool {
    let lower = name.to_ascii_lowercase();
    let named = [
        "script extender",
        "address library",
        "address-library",
        "addresslib",
        "versionlib",
    ]
    .iter()
    .any(|word| lower.contains(word));
    // The SKSE release archives are named skse64_<release>[_gog] / sksevr_...
    let skse_release = ["skse64_", "sksevr_"]
        .iter()
        .any(|word| lower.contains(word))
        || ["skse64 ", "skse_"]
            .iter()
            .any(|prefix| lower.starts_with(prefix));
    named || skse_release || names_mod_id(&lower, specs)
}

/// The name contains a component's Nexus mod id as a separate number.
fn names_mod_id(lower: &str, specs: &[ManualSpec]) -> bool {
    specs
        .iter()
        .filter_map(|s| mod_id(&s.source_page))
        .any(|id| {
            lower.match_indices(id).any(|(at, _)| {
                let before = lower[..at].chars().next_back();
                let after = lower[at + id.len()..].chars().next();
                !before.is_some_and(|c| c.is_ascii_digit())
                    && !after.is_some_and(|c| c.is_ascii_digit())
            })
        })
}

fn archive_extension(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".7z", ".zip", ".rar"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Size within a tenth of a pinned size (but not equal): worth explaining.
fn size_close(size: u64, specs: &[ManualSpec]) -> bool {
    specs
        .iter()
        .filter_map(|s| s.pin.as_ref())
        .any(|pin| size != pin.size && size.abs_diff(pin.size) <= pin.size / 10)
}

/// Returns the spec whose pin this file is, by byte size first and then SHA-256.
/// Files of any other size are never read.
pub fn identify<'a>(path: &Path, specs: &'a [ManualSpec]) -> Result<Option<&'a ManualSpec>> {
    let size = fs::symlink_metadata(path)?.len();
    if !specs
        .iter()
        .filter_map(|s| s.pin.as_ref())
        .any(|pin| pin.size == size)
    {
        return Ok(None);
    }
    let bytes = read_local(path)?;
    let hash = util::sha256(&bytes);
    Ok(specs.iter().find(|s| {
        s.pin
            .as_ref()
            .is_some_and(|pin| pin.size == bytes.len() as u64 && pin.sha256 == hash)
    }))
}

/// Why a file is not an accepted manual component, in plain words.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Diagnosis {
    /// Stable code: INCOMPLETE_DOWNLOAD, NOT_AN_ARCHIVE, WRONG_FILE, GOG_BUILD,
    /// UNSUPPORTED_RUNTIME, SPECIAL_EDITION_1_5_97, WRONG_VERSION, MODIFIED_COPY,
    /// FILE_NOT_FOUND or UNREADABLE_FILE.
    pub code: &'static str,
    pub message: String,
    /// The component this file seems meant to be, when that is recognizable.
    pub component: Option<String>,
    /// The archive listing itself shows SKSE or Address Library content (not
    /// just the file name). Scans report weakly named files only with evidence.
    #[serde(skip)]
    pub evidence: bool,
}

impl Diagnosis {
    fn new(code: &'static str, message: impl Into<String>, component: Option<&ManualSpec>) -> Self {
        Self {
            code,
            message: message.into(),
            component: component.map(|s| s.id.clone()),
            evidence: false,
        }
    }
    fn with_evidence(mut self) -> Self {
        self.evidence = true;
        self
    }
    pub fn into_error(self) -> Error {
        Error::new(self.code, self.message)
    }
}

/// The component a file name points to, when it clearly names exactly one.
fn name_hint<'a>(name: &str, specs: &'a [ManualSpec]) -> Option<&'a ManualSpec> {
    let lower = name.to_ascii_lowercase();
    let skse = ["skse", "script extender"]
        .iter()
        .any(|w| lower.contains(w));
    let library = [
        "address library",
        "address-library",
        "addresslib",
        "versionlib",
    ]
    .iter()
    .any(|w| lower.contains(w));
    match (skse, library) {
        (true, false) => spec_for(specs, ManualCheck::Skse),
        (false, true) => spec_for(specs, ManualCheck::AddressLibrary),
        _ => None,
    }
}

fn spec_for(specs: &[ManualSpec], check: ManualCheck) -> Option<&ManualSpec> {
    specs.iter().find(|s| s.check == check)
}

/// Explains why `path` is not one of `specs`' pinned files. Reads at most
/// [`MAX_DIAGNOSE_BYTES`] and lists member names only.
pub fn diagnose(path: &Path, specs: &[ManualSpec]) -> Diagnosis {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let only = (specs.len() == 1)
        .then(|| &specs[0])
        .or_else(|| name_hint(&name, specs));
    if is_partial_download(&name) {
        return Diagnosis::new(
            "INCOMPLETE_DOWNLOAD",
            "This download hasn't finished yet. Wait until your browser says it is complete; nosblox picks it up then.",
            only,
        );
    }
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Diagnosis::new(
                "FILE_NOT_FOUND",
                "That file isn't there any more. It may have been moved, renamed or deleted; choose it again.",
                only,
            );
        }
        Err(error) => {
            return Diagnosis::new(
                "UNREADABLE_FILE",
                format!("nosblox couldn't read this file: {error}."),
                only,
            );
        }
    };
    if !metadata.is_file() {
        return Diagnosis::new(
            "NOT_AN_ARCHIVE",
            "This is a folder or a shortcut, not the downloaded .7z or .zip file. Choose the archive file itself.",
            only,
        );
    }
    if metadata.len() == 0 {
        return Diagnosis::new(
            "INCOMPLETE_DOWNLOAD",
            "This file is empty, so the download hasn't finished or it failed. Wait for it to finish, or download it again.",
            only,
        );
    }
    if metadata.len() > MAX_DIAGNOSE_BYTES {
        return Diagnosis::new(
            "WRONG_FILE",
            "This file is far too large to be SKSE or Address Library. Choose the archive you downloaded from the official page.",
            only,
        );
    }
    let bytes = match read_local(path) {
        Ok(bytes) => bytes,
        Err(error) if error.code == "FILE_CHANGED" => {
            return Diagnosis::new(
                "INCOMPLETE_DOWNLOAD",
                "This file is still changing, so it is probably still downloading. Wait for it to finish, then try again.",
                only,
            );
        }
        Err(error) => {
            return Diagnosis::new(
                "UNREADABLE_FILE",
                format!(
                    "nosblox couldn't read this file safely ({}). Use the plain file your browser downloaded.",
                    error.message
                ),
                only,
            );
        }
    };
    diagnose_bytes(&name, &bytes, specs)
}

/// [`diagnose`] for bytes already read; `name` is the file's name.
pub fn diagnose_bytes(name: &str, bytes: &[u8], specs: &[ManualSpec]) -> Diagnosis {
    let only = (specs.len() == 1)
        .then(|| &specs[0])
        .or_else(|| name_hint(name, specs));
    let skse = spec_for(specs, ManualCheck::Skse);
    let library = spec_for(specs, ManualCheck::AddressLibrary);
    let format = if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        ArchiveFormat::SevenZip
    } else if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        ArchiveFormat::Zip
    } else if bytes.starts_with(b"Rar!\x1a\x07") {
        return Diagnosis::new(
            "WRONG_FILE",
            "This is a RAR archive. SKSE and Address Library come as .7z or .zip files from their official pages; download the original file there.",
            only,
        );
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        let message = if head.trim_start().starts_with("<!doctype html") || head.contains("<html") {
            "This is a saved web page, not the download. On the official page click \"Manual download\" and wait for the archive file itself."
        } else {
            "This isn't a .7z or .zip archive, so it can't be SKSE or Address Library. Download the original file again from the official page."
        };
        return Diagnosis::new("NOT_AN_ARCHIVE", message, only);
    };
    let names = match list_archive(bytes, format) {
        Ok(names) => names,
        Err(_) if archive_truncated(bytes, format) => {
            return Diagnosis::new(
                "INCOMPLETE_DOWNLOAD",
                "This archive is cut off, so the download didn't finish. Download it again from the official page.",
                only,
            );
        }
        Err(_) => {
            return Diagnosis::new(
                "WRONG_FILE",
                "nosblox couldn't read this archive: it may be damaged, encrypted or repacked. Download the original file again from the official page.",
                only,
            );
        }
    };
    let lower: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let basenames: Vec<&str> = lower
        .iter()
        .map(|n| n.rsplit('/').next().unwrap_or(n))
        .collect();
    let has_skse = basenames
        .iter()
        .any(|b| *b == "skse64_loader.exe" || (b.starts_with("skse64_") && b.ends_with(".dll")));
    let has_vr = basenames
        .iter()
        .any(|b| b.starts_with("sksevr_") && (b.ends_with(".exe") || b.ends_with(".dll")));
    let library_versions: Vec<Vec<u32>> = basenames
        .iter()
        .filter_map(|b| library_runtime(b))
        .collect();
    let offsets = basenames
        .iter()
        .any(|b| b.contains("offsets") && !b.ends_with(".bin"));
    if has_vr && !has_skse {
        let diagnosis = match skse {
            Some(spec) => Diagnosis::new(
                "WRONG_FILE",
                format!(
                    "This is SKSE VR, which is for Skyrim VR. Choose \"{}\" (version {}) under Main files instead.",
                    file_label(spec),
                    spec.version
                ),
                Some(spec),
            ),
            None => not_this_component(specs, "This is SKSE VR, not "),
        };
        return diagnosis.with_evidence();
    }
    if has_skse {
        let Some(spec) = skse else {
            return not_this_component(specs, "This is SKSE, not ").with_evidence();
        };
        return diagnose_skse(name, &lower, &basenames, spec).with_evidence();
    }
    if !library_versions.is_empty() || offsets {
        let Some(spec) = library else {
            return not_this_component(specs, "This is Address Library, not ").with_evidence();
        };
        return diagnose_library(&library_versions, offsets, spec).with_evidence();
    }
    let wanted: Vec<String> = specs
        .iter()
        .map(|s| format!("\"{}\"", file_label(s)))
        .collect();
    Diagnosis::new(
        "WRONG_FILE",
        format!(
            "This archive doesn't contain {} files. Check that you downloaded {} from its official page.",
            if specs.len() == 1 {
                short_name(specs[0].check)
            } else {
                "SKSE or Address Library"
            },
            wanted.join(" or ")
        ),
        only,
    )
}

fn not_this_component(specs: &[ManualSpec], prefix: &str) -> Diagnosis {
    let spec = specs.first();
    let wanted = spec
        .map(|s| {
            format!(
                "{}. Choose \"{}\" instead.",
                short_name(s.check),
                file_label(s)
            )
        })
        .unwrap_or_else(|| "the file this step needs.".into());
    Diagnosis::new("WRONG_FILE", format!("{prefix}{wanted}"), spec)
}

fn version_numbers(text: &str, separator: char) -> Option<Vec<u32>> {
    let parts: Vec<u32> = text
        .split(separator)
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then_some(parts)
}

fn trimmed(mut parts: Vec<u32>) -> Vec<u32> {
    while parts.len() > 3 && parts.last() == Some(&0) {
        parts.pop();
    }
    parts
}

fn dotted(parts: &[u32]) -> String {
    parts
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// "skse64_1_7_104.dll" -> [1, 7, 104].
fn skse_runtime(basename: &str) -> Option<Vec<u32>> {
    let middle = basename.strip_prefix("skse64_")?.strip_suffix(".dll")?;
    let parts = version_numbers(middle, '_')?;
    (parts.len() >= 3 && parts[0] == 1).then_some(parts)
}

/// "versionlib-1-6-1170-0.bin" / "version-1-5-97-0.bin" -> [1, 6, 1170].
fn library_runtime(basename: &str) -> Option<Vec<u32>> {
    let middle = basename
        .strip_prefix("versionlib-")
        .or_else(|| basename.strip_prefix("version-"))?
        .strip_suffix(".bin")?;
    let parts: Vec<u32> = middle
        .split('-')
        .take(4)
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    (parts.len() >= 3 && parts[0] == 1).then(|| trimmed(parts))
}

/// SKSE release from its wrapper folder, e.g. "skse64_2_03_01" -> "2.3.1".
fn skse_release(paths: &[String]) -> Option<String> {
    paths.iter().find_map(|path| {
        let (folder, _) = path.split_once('/')?;
        let rest = folder.strip_prefix("skse64_")?;
        let rest = rest.strip_suffix("_gog").unwrap_or(rest);
        let parts = version_numbers(rest, '_')?;
        (parts.len() >= 2 && parts[0] >= 2).then(|| dotted(&parts))
    })
}

fn diagnose_skse(name: &str, paths: &[String], basenames: &[&str], spec: &ManualSpec) -> Diagnosis {
    let label = file_label(spec);
    let wanted = format!("choose \"{label}\" version {} instead", spec.version);
    let game = trimmed(version_numbers(&spec.game_version, '.').unwrap_or_default());
    let game_label = dotted(&game);
    let release = skse_release(paths);
    let release_text = release
        .as_ref()
        .map(|r| format!(" {r}"))
        .unwrap_or_default();
    let has_gog_word = |text: &str| {
        text.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == "gog")
    };
    let gog = has_gog_word(name) || paths.iter().any(|p| has_gog_word(p));
    if gog {
        return Diagnosis::new(
            "GOG_BUILD",
            format!(
                "This is the GOG version of SKSE. Your Skyrim is the Steam version, so {wanted} under Main files."
            ),
            Some(spec),
        );
    }
    let runtimes: Vec<Vec<u32>> = basenames.iter().filter_map(|b| skse_runtime(b)).collect();
    if !runtimes.is_empty() && !runtimes.contains(&game) {
        let special = runtimes.iter().all(|r| r.get(1) == Some(&5));
        if special {
            return Diagnosis::new(
                "SPECIAL_EDITION_1_5_97",
                format!(
                    "This SKSE{release_text} is for Skyrim Special Edition 1.5.97, an older version of the game. Your Skyrim is {game_label}, so {wanted}."
                ),
                Some(spec),
            );
        }
        let found: Vec<String> = runtimes.iter().map(|r| dotted(r)).collect();
        return Diagnosis::new(
            "UNSUPPORTED_RUNTIME",
            format!(
                "This SKSE{release_text} is for Skyrim {}. Your Skyrim is {game_label}, so {wanted}.",
                found.join(", ")
            ),
            Some(spec),
        );
    }
    if let Some(release) = release
        && version_numbers(&release, '.') != version_numbers(&spec.version, '.')
    {
        return Diagnosis::new(
            "WRONG_VERSION",
            format!(
                "This is SKSE {release}. SkyCraft was checked with SKSE {}, so {wanted}.",
                spec.version
            ),
            Some(spec),
        );
    }
    Diagnosis::new(
        "MODIFIED_COPY",
        format!(
            "This looks like SKSE {} for Skyrim {game_label}, but it isn't the exact file from the official page; it may have been repacked or changed. Download \"{label}\" again and use that file unchanged.",
            spec.version
        ),
        Some(spec),
    )
}

fn diagnose_library(versions: &[Vec<u32>], offsets: bool, spec: &ManualSpec) -> Diagnosis {
    let label = file_label(spec);
    let game = trimmed(version_numbers(&spec.game_version, '.').unwrap_or_default());
    let game_label = dotted(&game);
    if versions.is_empty() && offsets {
        return Diagnosis::new(
            "WRONG_FILE",
            format!(
                "This is the Address Library \"Offsets\" file for mod authors. Choose \"{label}\" under Main files instead."
            ),
            Some(spec),
        );
    }
    if versions.contains(&game) {
        return Diagnosis::new(
            "MODIFIED_COPY",
            format!(
                "This Address Library includes Skyrim {game_label}, but it isn't the exact verified file; it may be another release or a repacked copy. Download \"{label}\" again and use that file unchanged."
            ),
            Some(spec),
        );
    }
    if versions.iter().all(|v| v.get(1) == Some(&5)) {
        return Diagnosis::new(
            "SPECIAL_EDITION_1_5_97",
            format!(
                "This Address Library is for Skyrim Special Edition 1.5.97, an older version of the game. Your Skyrim is {game_label}, so choose \"{label}\" instead."
            ),
            Some(spec),
        );
    }
    let mut found: Vec<String> = versions
        .iter()
        .map(|v| dotted(v))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let more = found.len() > 3;
    found.truncate(3);
    Diagnosis::new(
        "UNSUPPORTED_RUNTIME",
        format!(
            "This Address Library is for Skyrim {}{}, not your Skyrim {game_label}. Choose \"{label}\" instead.",
            found.join(", "),
            if more { " and others" } else { "" }
        ),
        Some(spec),
    )
}

/// A verified match found in a searched folder.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Found {
    pub component: String,
    pub path: PathBuf,
    pub source: Source,
}

/// A related-looking file that is not a verified match, with its diagnosis.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct FileDiagnosis {
    pub path: PathBuf,
    pub component: Option<String>,
    pub code: &'static str,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ScanReport {
    pub found: Vec<Found>,
    pub diagnoses: Vec<FileDiagnosis>,
    pub searched: Vec<Location>,
}

/// Searches the top level of each location, read-only and bounded: partial
/// downloads are skipped, only files whose size equals a pinned size are
/// hashed, and only related-looking or nearly-pin-sized files are diagnosed. A
/// file chosen only for its size is reported only when its listing shows SKSE
/// or Address Library content, so unrelated archives stay out of the report.
pub fn scan(locations: &[Location], specs: &[ManualSpec]) -> ScanReport {
    let mut report = ScanReport {
        searched: locations.to_vec(),
        ..ScanReport::default()
    };
    let mut seen_dirs = BTreeSet::new();
    let mut seen_files = BTreeSet::new();
    let mut hashed = 0;
    let mut diagnosed = 0;
    let mut candidates = Vec::new();
    for location in locations {
        if !location.exists || util::reject_link(&location.path).is_err() {
            continue;
        }
        let Ok(canonical) = location.path.canonicalize() else {
            continue;
        };
        if !seen_dirs.insert(canonical) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&location.path) else {
            continue;
        };
        let mut files: Vec<(String, PathBuf, u64)> = entries
            .take(MAX_DIR_ENTRIES)
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let size = entry.metadata().ok()?.len();
                Some((name, entry.path(), size))
            })
            .collect();
        files.sort();
        for (name, path, size) in files {
            if !seen_files.insert(path.clone()) {
                continue;
            }
            // Unfinished downloads are skipped, never opened; the finished file
            // is picked up by a later scan.
            if is_partial_download(&name) {
                continue;
            }
            let pinned = specs
                .iter()
                .filter_map(|s| s.pin.as_ref())
                .any(|pin| pin.size == size);
            if pinned && hashed < MAX_HASHED {
                hashed += 1;
                match identify(&path, specs) {
                    Ok(Some(spec)) => {
                        if !report.found.iter().any(|f| f.component == spec.id) {
                            report.found.push(Found {
                                component: spec.id.clone(),
                                path,
                                source: location.source,
                            });
                        }
                        continue;
                    }
                    Ok(None) => {}
                    Err(_) => {}
                }
                candidates.push((path, strongly_related(&name, specs)));
                continue;
            }
            // A clear component name is always explained. Anything else (an
            // SKSE plugin, an unrelated archive) is read only when its size is
            // close to a pin, and reported only when its listing shows SKSE or
            // Address Library content, so plugin downloads stay out of the
            // report and repeated scans stay cheap.
            let strong = strongly_related(&name, specs);
            if strong || (archive_extension(&name) && size_close(size, specs)) {
                candidates.push((path, strong));
            }
        }
    }
    // Clear component names first, so other files can't use up the slots.
    candidates.sort_by_key(|(_, strong)| !*strong);
    for (path, strong) in candidates {
        if diagnosed >= MAX_DIAGNOSED {
            break;
        }
        diagnosed += 1;
        let diagnosis = diagnose(&path, specs);
        if strong || diagnosis.evidence {
            report.diagnoses.push(file_diagnosis(path, diagnosis));
        }
    }
    // A wrong or old download no longer matters once the verified file was found,
    // and once every component was found nothing is left to explain.
    let found: BTreeSet<_> = report.found.iter().map(|f| f.component.clone()).collect();
    let all_found = specs
        .iter()
        .filter(|s| s.pin.is_some())
        .all(|s| found.contains(&s.id));
    report.diagnoses.retain(|d| match &d.component {
        Some(component) => !found.contains(component),
        None => !all_found,
    });
    report
}

fn file_diagnosis(path: PathBuf, diagnosis: Diagnosis) -> FileDiagnosis {
    FileDiagnosis {
        path,
        component: diagnosis.component,
        code: diagnosis.code,
        message: diagnosis.message,
    }
}
