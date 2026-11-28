//! Read-only installation evidence; discovery never admits a game for deployment.
//!
//! Steam KeyValues bounds and discovery cases are ported from Bridgeworks
//! src/install/discovery.mjs and test/install-discovery.test.mjs (local reference).
//! No license file was present in that reference; attribution is retained here.

use crate::{Error, Result};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, Metadata, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 256 * 1024;
const MAX_ROOTS: usize = 16;
const MAX_QUEUE: usize = 32;
const MAX_ENTRIES: usize = 4096;
const MAX_MANIFESTS: usize = 2048;

#[derive(Debug, Clone, Serialize)]
pub struct SteamInstallation {
    pub source: String,
    pub app_id: String,
    pub name: String,
    pub build_id: Option<String>,
    pub install_path: PathBuf,
    pub metadata_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Discovery {
    pub installations: Vec<SteamInstallation>,
    pub diagnostics: Vec<String>,
    pub inspected_roots: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fingerprint {
    pub file_version: Option<String>,
    pub sha256: String,
    pub size: u64,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("INVALID_STEAM_METADATA", message)
}

enum Token {
    Open,
    Close,
    Text(String),
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    count: usize,
}

fn metadata_whitespace(ch: char) -> bool {
    // ECMAScript whitespace used by Bridgeworks; Rust additionally treats NEL
    // as whitespace, and does not include BOM in str::trim.
    matches!(ch, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' |
        '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' |
        '\u{205f}' | '\u{3000}' | '\u{feff}')
}

impl Parser<'_> {
    fn pop(&mut self) -> Option<char> {
        let ch = self.text[self.at..].chars().next()?;
        self.at += ch.len_utf8();
        Some(ch)
    }

    fn token(&mut self) -> Result<Option<Token>> {
        self.count += 1;
        if self.count > 16000 {
            return Err(invalid("Too many metadata tokens"));
        }
        loop {
            let rest = &self.text[self.at..];
            if let Some(ch) = rest.chars().next()
                && metadata_whitespace(ch)
            {
                self.pop();
                continue;
            }
            if rest.starts_with("//") {
                while let Some(ch) = self.pop() {
                    if ch == '\n' {
                        break;
                    }
                }
                continue;
            }
            break;
        }
        match self.pop() {
            None => return Ok(None),
            Some('{') => return Ok(Some(Token::Open)),
            Some('}') => return Ok(Some(Token::Close)),
            Some('"') => {}
            _ => return Err(invalid("Expected a quoted metadata token")),
        }
        let mut value = String::new();
        let mut units = 0;
        while let Some(mut ch) = self.pop() {
            if ch == '"' {
                return Ok(Some(Token::Text(value)));
            }
            if ch == '\\' && matches!(self.text[self.at..].chars().next(), Some('\\' | '"')) {
                ch = self.pop().expect("peeked character");
            }
            // Match JavaScript's UTF-16 character bound, including astral text.
            units += ch.len_utf16();
            if units > 4096 {
                return Err(invalid("Metadata token exceeds bound"));
            }
            value.push(ch);
        }
        Err(invalid("Unterminated metadata string"))
    }

    fn object(&mut self, depth: usize, nested: bool) -> Result<Value> {
        if depth > 8 {
            return Err(invalid("Metadata nesting exceeds bound"));
        }
        let mut result = Map::new();
        loop {
            let key = match self.token()? {
                None if !nested => return Ok(Value::Object(result)),
                None => return Err(invalid("Unterminated metadata object")),
                Some(Token::Close) if nested => return Ok(Value::Object(result)),
                Some(Token::Close) => return Err(invalid("Unexpected closing brace")),
                Some(Token::Text(key)) => key,
                _ => return Err(invalid("Invalid metadata key")),
            };
            if key.is_empty()
                || result.contains_key(&key)
                || matches!(key.as_str(), "__proto__" | "constructor" | "prototype")
            {
                return Err(invalid("Invalid or duplicate metadata key"));
            }
            let value = match self.token()? {
                Some(Token::Open) => self.object(depth + 1, true)?,
                Some(Token::Text(value)) => Value::String(value),
                _ => return Err(invalid("Missing metadata value")),
            };
            result.insert(key, value);
        }
    }
}

/// Parse the bounded, quoted Valve KeyValues subset. UTF-8 is enforced by `str`;
/// callers reading bytes must decode strictly, rather than replacing bad bytes.
pub fn parse_steam_metadata(text: &str) -> Result<Value> {
    if text.len() > MAX_BYTES || text.contains('\0') {
        return Err(invalid("Invalid or oversized Steam metadata"));
    }
    Parser {
        text,
        at: 0,
        count: 0,
    }
    .object(0, false)
}

fn local_root(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    path.is_absolute()
        && !["\\\\", "//", "\\??\\"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        && !text.contains('\0')
}

fn canonical_local(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // canonicalize creates a verbatim *disk* path; it is not a supplied
        // device namespace or a network root.
        matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        local_root(path)
    }
}

fn checked_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    if !canonical_local(&absolute) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Only local disk paths are allowed",
        ));
    }
    // Reject links/reparse points before canonicalization can traverse them.
    for ancestor in absolute.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(ancestor) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(
                    "MISSING",
                    format!("Path is absent: {}", ancestor.display()),
                ));
            }
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        crate::util::reject_link(ancestor)?;
    }
    let canonical = absolute.canonicalize()?;
    if !canonical_local(&canonical) {
        return Err(Error::new("PATH_ESCAPE", "Canonical path is not local"));
    }
    Ok(canonical)
}

fn regular(metadata: &Metadata) -> Result<()> {
    if !metadata.is_file() {
        return Err(Error::new("UNSAFE_FILE", "Expected a regular file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::new("PATH_ESCAPE", "Reparse point is not allowed"));
        }
    }
    Ok(())
}

fn unchanged(before: &Metadata, after: &Metadata) -> Result<()> {
    regular(after)?;
    let same = before.len() == after.len() && before.modified()? == after.modified()?;
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        same && before.dev() == after.dev()
            && before.ino() == after.ino()
            && before.ctime() == after.ctime()
            && before.ctime_nsec() == after.ctime_nsec()
    };
    #[cfg(windows)]
    let same = {
        use std::os::windows::fs::MetadataExt;
        same && before.creation_time() == after.creation_time()
            && before.file_attributes() == after.file_attributes()
    };
    if !same {
        return Err(Error::new("FILE_CHANGED", "File changed during inspection"));
    }
    Ok(())
}

// Retain a read handle throughout hashing/resource inspection. Windows denies
// writers/deletion; Unix uses nonblocking/no-follow open and identity checks.
fn open_regular(path: &Path) -> Result<(PathBuf, File, Metadata)> {
    let canonical = checked_path(path)?;
    let before = fs::symlink_metadata(&canonical)?;
    regular(&before)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x0020_0000); // READ / OPEN_REPARSE_POINT
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x800 | 0x20000); // O_NONBLOCK | O_NOFOLLOW
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x4 | 0x100); // O_NONBLOCK | O_NOFOLLOW
    }
    let file = options.open(&canonical)?;
    unchanged(&before, &file.metadata()?)?;
    if checked_path(path)? != canonical {
        return Err(Error::new("FILE_CHANGED", "Path changed during open"));
    }
    Ok((canonical, file, before))
}

fn finish_read(path: &Path, canonical: &Path, file: &File, before: &Metadata) -> Result<()> {
    unchanged(before, &file.metadata()?)?;
    if checked_path(path)? != canonical {
        return Err(Error::new("FILE_CHANGED", "Path changed during inspection"));
    }
    unchanged(before, &fs::symlink_metadata(canonical)?)
}

fn read_metadata(path: &Path, root: &Path) -> Result<(Value, String)> {
    let (canonical, mut file, before) = open_regular(path)?;
    if !canonical.starts_with(root) {
        return Err(invalid("Metadata leaves its Steam root"));
    }
    if before.len() > MAX_BYTES as u64 {
        return Err(invalid("Metadata file exceeds bound"));
    }
    let mut bytes = vec![0; before.len() as usize];
    file.read_exact(&mut bytes)?;
    let mut extra = [0];
    if file.read(&mut extra)? != 0 {
        return Err(invalid("Metadata changed during read"));
    }
    finish_read(path, &canonical, &file, &before)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid("Metadata is not UTF-8"))?;
    Ok((
        parse_steam_metadata(text)?,
        format!("{:x}", Sha256::digest(&bytes)),
    ))
}

fn directory_within(root: &Path, path: &Path) -> Result<PathBuf> {
    let canonical = checked_path(path)?;
    if !canonical.starts_with(root) || !fs::metadata(&canonical)?.is_dir() {
        return Err(invalid(
            "Directory leaves its configured root or is not a directory",
        ));
    }
    Ok(canonical)
}

fn diagnostic(report: &mut Discovery, code: &str, path: &Path, message: impl std::fmt::Display) {
    report
        .diagnostics
        .push(format!("{code}: {}: {message}", path.display()));
}

fn is_missing(error: &Error) -> bool {
    error.code == "MISSING"
}

fn optional_metadata(path: &Path, root: &Path) -> Result<Option<Value>> {
    match checked_path(path) {
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(error),
        Ok(_) => read_metadata(path, root).map(|(value, _)| Some(value)),
    }
}

fn digits(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.bytes().all(|ch| ch.is_ascii_digit())
}

fn installation(path: &Path, root: &Path, apps: &Path) -> Result<SteamInstallation> {
    let (data, metadata_hash) = read_metadata(path, root)?;
    let app = data
        .get("AppState")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Missing AppState object"))?;
    let app_id = app
        .get("appid")
        .and_then(Value::as_str)
        .filter(|id| digits(id, 12))
        .ok_or_else(|| invalid("Invalid application identity"))?;
    if path.file_name().and_then(|name| name.to_str()) != Some(&format!("appmanifest_{app_id}.acf"))
    {
        return Err(invalid("Manifest filename and application identity differ"));
    }
    let name = app
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| {
            name.chars().any(|ch| !metadata_whitespace(ch))
                && name.encode_utf16().count() <= 256
                && !name.chars().any(|ch| ch < '\u{20}')
        })
        .ok_or_else(|| invalid("Invalid application name"))?;
    let dir = app
        .get("installdir")
        .and_then(Value::as_str)
        .filter(|dir| {
            !dir.is_empty() && dir.encode_utf16().count() <= 256 && !dir.contains(['/', '\\', ':'])
        })
        .ok_or_else(|| invalid("Invalid installation directory"))?;
    crate::util::validate_rel(dir)?;
    let build_id = match app.get("buildid") {
        None => None,
        Some(Value::String(id)) if digits(id, 20) => Some(id.clone()),
        _ => return Err(invalid("Invalid Steam build identifier")),
    };
    let common = directory_within(root, &crate::util::safe_join(apps, "common")?)?;
    let install_path = directory_within(&common, &crate::util::safe_join(&common, dir)?)?;
    Ok(SteamInstallation {
        source: "steam".into(),
        app_id: app_id.into(),
        name: name.into(),
        build_id,
        install_path,
        metadata_hash,
    })
}

/// Inspect only bounded Steam metadata at explicitly selected local roots.
pub fn discover_steam(roots: &[PathBuf]) -> Result<Discovery> {
    if roots.len() > MAX_ROOTS || roots.iter().any(|root| !local_root(root)) {
        return Err(invalid(
            "Provide at most 16 absolute local Steam roots; UNC/device roots are forbidden",
        ));
    }
    let mut queue = roots.to_vec();
    let mut seen = HashSet::new();
    let mut report = Discovery {
        installations: Vec::new(),
        diagnostics: Vec::new(),
        inspected_roots: 0,
    };
    let mut cursor = 0;
    while cursor < queue.len() && seen.len() < MAX_ROOTS {
        let requested = queue[cursor].clone();
        cursor += 1;
        let root = match checked_path(&requested) {
            Ok(root) if fs::metadata(&root)?.is_dir() => root,
            Ok(_) => {
                diagnostic(
                    &mut report,
                    "ROOT_UNREADABLE",
                    &requested,
                    "Expected a directory",
                );
                continue;
            }
            Err(error) if is_missing(&error) => continue,
            Err(error) => {
                diagnostic(&mut report, "ROOT_UNREADABLE", &requested, error);
                continue;
            }
        };
        // Canonical Windows paths normalize disk spelling; case folding also
        // prevents duplicate library entries with a different drive/path case.
        #[cfg(windows)]
        let identity = root.to_string_lossy().to_lowercase();
        #[cfg(not(windows))]
        let identity = root.clone();
        if !seen.insert(identity) {
            continue;
        }
        let apps_path = root.join("steamapps");
        let apps = match directory_within(&root, &apps_path) {
            Ok(apps) => apps,
            Err(error) if is_missing(&error) => continue,
            Err(error) => {
                diagnostic(&mut report, "APPS_UNREADABLE", &apps_path, error);
                continue;
            }
        };
        let libraries_path = apps.join("libraryfolders.vdf");
        let libraries = (|| -> Result<()> {
            let Some(data) = optional_metadata(&libraries_path, &root)? else {
                return Ok(());
            };
            let libraries = data
                .get("libraryfolders")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("Missing libraryfolders object"))?;
            for (id, entry) in libraries {
                if !digits(id, 4096) {
                    continue;
                }
                let candidate = entry
                    .as_str()
                    .or_else(|| entry.get("path").and_then(Value::as_str))
                    .map(PathBuf::from)
                    .filter(|path| local_root(path))
                    .ok_or_else(|| invalid("Invalid Steam library path"))?;
                if queue.len() >= MAX_QUEUE {
                    diagnostic(
                        &mut report,
                        "LIBRARY_LIMIT",
                        &root,
                        "Additional library roots were not inspected",
                    );
                    break;
                }
                queue.push(candidate);
            }
            Ok(())
        })();
        if let Err(error) = libraries {
            diagnostic(&mut report, "LIBRARIES_UNREADABLE", &libraries_path, error);
        }
        let entries = match fs::read_dir(&apps) {
            Ok(entries) => entries,
            Err(error) => {
                diagnostic(&mut report, "APPS_UNREADABLE", &apps, error);
                continue;
            }
        };
        let mut manifests = Vec::new();
        for (count, entry) in entries.enumerate() {
            if count >= MAX_ENTRIES {
                diagnostic(
                    &mut report,
                    "DIRECTORY_LIMIT",
                    &apps,
                    "Only the first 4096 directory entries were inspected",
                );
                break;
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    diagnostic(&mut report, "APPS_UNREADABLE", &apps, error);
                    break;
                }
            };
            let name = entry.file_name();
            if name
                .to_str()
                .and_then(|name| name.strip_prefix("appmanifest_")?.strip_suffix(".acf"))
                .is_some_and(|id| digits(id, 4096))
            {
                manifests.push(entry.path());
            }
        }
        manifests.sort();
        if manifests.len() > MAX_MANIFESTS {
            diagnostic(
                &mut report,
                "MANIFEST_LIMIT",
                &apps,
                "Only the first 2048 manifests were inspected",
            );
        }
        for path in manifests.into_iter().take(MAX_MANIFESTS) {
            match installation(&path, &root, &apps) {
                Ok(app) => report.installations.push(app),
                Err(error) => diagnostic(&mut report, "INSTALLATION_UNVERIFIED", &path, error),
            }
        }
    }
    report.inspected_roots = seen.len();
    if cursor < queue.len() && seen.len() >= MAX_ROOTS {
        diagnostic(
            &mut report,
            "ROOT_LIMIT",
            Path::new("Steam"),
            "At most 16 distinct existing Steam roots are inspected",
        );
    }
    Ok(report)
}

pub fn default_steam_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    let roots = ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|value| PathBuf::from(value).join("Steam"))
        .collect::<Vec<_>>();
    // Steam's own Mac folder, then the Steam-style library folder that holds
    // game files copied from a Windows PC when the Mac has no Steam
    // (docs/design/macos.md, "Black Ops 2 on the Mac").
    #[cfg(target_os = "macos")]
    let roots = std::env::var_os("HOME")
        .map(|home| {
            let home = PathBuf::from(home);
            vec![
                home.join("Library/Application Support/Steam"),
                home.join("Games/SteamLibrary"),
            ]
        })
        .unwrap_or_default();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let roots = std::env::var_os("HOME")
        .map(|home| {
            let home = PathBuf::from(home);
            vec![home.join(".local/share/Steam"), home.join(".steam/steam")]
        })
        .unwrap_or_default();
    let mut unique = Vec::new();
    for root in roots {
        if local_root(&root) && !unique.contains(&root) {
            unique.push(root);
        }
    }
    unique
}

pub fn fingerprint(path: &Path) -> Result<Fingerprint> {
    let (canonical, mut file, before) = open_regular(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    // A growing file cannot make the hash loop run forever.
    let mut remaining = before.len();
    while remaining != 0 {
        let limit = remaining.min(buffer.len() as u64) as usize;
        let count = file.read(&mut buffer[..limit])?;
        if count == 0 {
            return Err(Error::new("FILE_CHANGED", "File shrank during hashing"));
        }
        hasher.update(&buffer[..count]);
        remaining -= count as u64;
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(Error::new("FILE_CHANGED", "File grew during hashing"));
    }
    let file_version = platform_version(&canonical)?;
    finish_read(path, &canonical, &file, &before)?;
    Ok(Fingerprint {
        file_version,
        sha256: format!("{:x}", hasher.finalize()),
        size: before.len(),
    })
}

/// One read-only content file inside a content-source root.
#[derive(Debug, Clone, Serialize)]
pub struct ContentFile {
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
}

/// Result of checking a content-source root: present files (hashed only where the
/// registry asks for it) and the relative paths that are missing.
#[derive(Debug, Clone, Serialize)]
pub struct ContentCheck {
    pub root: PathBuf,
    pub present: Vec<ContentFile>,
    pub missing: Vec<String>,
}

impl ContentCheck {
    pub fn complete(&self) -> bool {
        self.missing.is_empty()
    }
}

/// Check each `verify_files` path inside `root` without writing anything. Escapes
/// (traversal, links, reparse points, canonical paths outside the root) are errors,
/// not missing files.
pub fn content_check(root: &Path, spec: &crate::catalog::ContentSource) -> Result<ContentCheck> {
    spec.validate()?;
    let canonical_root = checked_path(root)?;
    if !fs::metadata(&canonical_root)?.is_dir() {
        return Err(Error::new(
            "GAME_MISSING",
            "Content source root is not a directory",
        ));
    }
    let mut check = ContentCheck {
        root: canonical_root.clone(),
        present: Vec::new(),
        missing: Vec::new(),
    };
    for relative in &spec.verify_files {
        let joined = crate::util::safe_join(&canonical_root, relative)?;
        let canonical = match checked_path(&joined) {
            Err(error) if is_missing(&error) => {
                check.missing.push(relative.clone());
                continue;
            }
            other => other?,
        };
        if !canonical.starts_with(&canonical_root) {
            return Err(Error::new(
                "PATH_ESCAPE",
                format!("{relative} leaves the content source root"),
            ));
        }
        let metadata = fs::symlink_metadata(&canonical)?;
        regular(&metadata)?;
        let sha256 = if spec.hash_files.contains(relative) {
            Some(fingerprint(&canonical)?.sha256)
        } else {
            None
        };
        check.present.push(ContentFile {
            path: relative.clone(),
            size: metadata.len(),
            sha256,
        });
    }
    Ok(check)
}

/// Steam installations of a content source: matching app id and install folder,
/// one entry per distinct folder (BO2's apps share one folder).
pub fn content_candidates(
    discovery: &Discovery,
    spec: &crate::catalog::ContentSource,
) -> Vec<SteamInstallation> {
    let mut found: Vec<SteamInstallation> = Vec::new();
    for installation in &discovery.installations {
        let id_matches = spec
            .steam_app_ids
            .iter()
            .any(|id| id.to_string() == installation.app_id);
        let dir_matches = installation.install_path.file_name().is_some_and(|name| {
            name.to_string_lossy()
                .eq_ignore_ascii_case(&spec.install_dir)
        });
        if id_matches
            && dir_matches
            && !found
                .iter()
                .any(|seen| seen.install_path == installation.install_path)
        {
            found.push(installation.clone());
        }
    }
    found
}

/// The first Steam folder of `game_id` that holds every `verify_files` path, or
/// None. Read-only: nothing is deployed to or launched from the folder.
pub fn content_source(roots: &[PathBuf], game_id: &str) -> Result<Option<PathBuf>> {
    let registry = crate::catalog::Registry::bundled()?;
    let spec = registry
        .game(game_id)?
        .content_source
        .as_ref()
        .ok_or_else(|| {
            Error::new(
                "NOT_CONTENT_SOURCE",
                format!("{game_id} is not a content source"),
            )
        })?;
    spec.validate()?;
    let discovery = discover_steam(roots)?;
    for installation in content_candidates(&discovery, spec) {
        let check = content_check(&installation.install_path, spec)?;
        if check.complete() {
            return Ok(Some(check.root));
        }
    }
    Ok(None)
}

pub fn executable_version(path: &Path) -> Result<Option<String>> {
    let (canonical, file, before) = open_regular(path)?;
    let version = platform_version(&canonical)?;
    finish_read(path, &canonical, &file, &before)?;
    Ok(version)
}

#[cfg(not(windows))]
fn platform_version(_path: &Path) -> Result<Option<String>> {
    Ok(None)
}

#[cfg(windows)]
fn platform_version(path: &Path) -> Result<Option<String>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Foundation::GetLastError,
            Storage::FileSystem::{
                GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
            },
        },
        core::{PCWSTR, w},
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: wide is terminated and lives through both read-only version APIs.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None) };
    if size == 0 {
        let error = unsafe { GetLastError() };
        if matches!(error.0, 0 | 1812..=1815) {
            return Ok(None);
        }
        return Err(Error::new(
            "VERSION_RESOURCE",
            format!("GetFileVersionInfoSizeW failed: {}", error.0),
        ));
    }
    if size as usize > MAX_BYTES {
        return Err(Error::new(
            "VERSION_RESOURCE",
            "Version resource exceeds 256 KiB",
        ));
    }
    let mut bytes = vec![0_u8; size as usize];
    unsafe { GetFileVersionInfoW(PCWSTR(wide.as_ptr()), 0, size, bytes.as_mut_ptr().cast()) }
        .map_err(|error| Error::new("VERSION_RESOURCE", error.to_string()))?;
    let mut value = std::ptr::null_mut();
    let mut length = 0;
    if !unsafe { VerQueryValueW(bytes.as_ptr().cast(), w!("\\"), &mut value, &mut length) }
        .as_bool()
    {
        return Err(Error::new(
            "VERSION_RESOURCE",
            "Missing fixed version resource",
        ));
    }
    let address = value as usize;
    let start = bytes.as_ptr() as usize;
    if length < std::mem::size_of::<VS_FIXEDFILEINFO>() as u32
        || address < start
        || address
            .checked_add(std::mem::size_of::<VS_FIXEDFILEINFO>())
            .is_none_or(|end| end > start + bytes.len())
    {
        return Err(Error::new(
            "VERSION_RESOURCE",
            "Invalid fixed version resource",
        ));
    }
    // SAFETY: range checked above; bytes need not be aligned for this structure.
    let info = unsafe { std::ptr::read_unaligned(value.cast::<VS_FIXEDFILEINFO>()) };
    if info.dwSignature != 0xfeef04bd {
        return Err(Error::new(
            "VERSION_RESOURCE",
            "Invalid fixed version signature",
        ));
    }
    Ok(Some(format!(
        "{}.{}.{}.{}",
        info.dwFileVersionMS >> 16,
        info.dwFileVersionMS & 0xffff,
        info.dwFileVersionLS >> 16,
        info.dwFileVersionLS & 0xffff
    )))
}

pub fn documents_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::{
            Foundation::HANDLE,
            System::Com::CoTaskMemFree,
            UI::Shell::{FOLDERID_Documents, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath},
        };
        // DONT_VERIFY retrieves the configured (possibly redirected) folder
        // without creating it or requiring it to be presently reachable.
        let value = unsafe {
            SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DONT_VERIFY, HANDLE::default())
        }
        .map_err(|error| Error::new("DOCUMENTS_DIR", error.to_string()))?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(unsafe { value.as_wide() }));
        unsafe { CoTaskMemFree(Some(value.0.cast())) };
        Ok(path)
    }
    #[cfg(not(windows))]
    {
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Documents known-folder resolution requires Windows",
        ))
    }
}

const MINECRAFT_FAMILY: &str = "Microsoft.MinecraftJavaEdition_8wekyb3d8bbwe";

fn minecraft_report(rows: Value) -> Result<Value> {
    let rows = rows
        .as_array()
        .ok_or_else(|| Error::new("STORE_QUERY", "Expected package array"))?;
    if rows.len() > 4 {
        return Err(Error::new("STORE_QUERY", "Too many package registrations"));
    }
    let mut packages = Vec::new();
    for row in rows {
        if row.get("package_family").and_then(Value::as_str) != Some(MINECRAFT_FAMILY) {
            return Err(Error::new("STORE_QUERY", "Unexpected package family"));
        }
        let placeholder = row
            .get("placeholder_present")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        packages.push(serde_json::json!({
            "package_family": MINECRAFT_FAMILY,
            "package_full_name": row.get("package_full_name"),
            "registration_status": row.get("registration_status"),
            "install_path": row.get("install_path"),
            "applications": row.get("applications"),
            "placeholder_present": placeholder,
            "status": if placeholder { "registered-placeholder" } else { "registered" },
        }));
    }
    Ok(serde_json::json!({
        "source": "microsoft-store", "package_family": MINECRAFT_FAMILY,
        "registered": !packages.is_empty(), "informational": true, "packages": packages,
        "note": "Package registration and helper presence only. Account entitlement is delegated to bundled Prism.",
    }))
}

/// Query only the exact current-user Minecraft Java Store family and its manifest.
/// Helper/stub versions are deliberately not treated as gameplay versions.
pub fn detect_minecraft() -> Result<Value> {
    #[cfg(windows)]
    {
        minecraft_report(store_query()?)
    }
    #[cfg(not(windows))]
    {
        let mut report = minecraft_report(serde_json::json!([]))?;
        report["status"] = "unsupported-platform".into();
        Ok(report)
    }
}

#[cfg(windows)]
fn store_query() -> Result<Value> {
    use std::{
        ffi::OsString,
        time::{Duration, Instant},
    };
    const QUERY: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$rows = @(Get-AppxPackage -Name 'Microsoft.MinecraftJavaEdition' | Where-Object { $_.PackageFamilyName -ceq 'Microsoft.MinecraftJavaEdition_8wekyb3d8bbwe' } | Select-Object -First 4 | ForEach-Object {
    $p = $_
    $m = Get-AppxPackageManifest -Package $p.PackageFullName
    $apps = @($m.Package.Applications.Application | Select-Object -First 32 | ForEach-Object { @{ id = [string]$_.Id; executable = [string]$_.Executable; entry_point = [string]$_.EntryPoint } })
    @{ package_family = [string]$p.PackageFamilyName; package_full_name = [string]$p.PackageFullName; registration_status = [string]$p.Status; install_path = [string]$p.InstallLocation; applications = $apps; placeholder_present = [bool](Test-Path -LiteralPath (Join-Path $p.InstallLocation 'MCPlaceholderStub.exe') -PathType Leaf) }
})
[System.IO.File]::WriteAllText($env:NOSBLOX_METADATA_RESULT, (ConvertTo-Json -InputObject $rows -Depth 6 -Compress), [System.Text.UTF8Encoding]::new($false))
"#;
    let mut environment = crate::supervisor::game_environment()?;
    let system = environment
        .iter()
        .find(|(name, _)| name.to_string_lossy().eq_ignore_ascii_case("SystemRoot"))
        .map(|(_, value)| PathBuf::from(value))
        .ok_or_else(|| Error::new("STORE_QUERY", "Trusted SystemRoot unavailable"))?;
    let root =
        std::env::temp_dir().join(format!("nosblox-store-query-{}", crate::util::unique_id()));
    crate::cache::reject_link_chain(&root)?;
    fs::create_dir(&root)?;
    let result_path = root.join("result.json");
    environment.push((
        OsString::from("NOSBLOX_METADATA_RESULT"),
        result_path.as_os_str().to_owned(),
    ));
    let result = (|| -> Result<Value> {
        let child = crate::util::spawn_no_handles(
            &system.join("System32/WindowsPowerShell/v1.0/powershell.exe"),
            &[
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                QUERY.into(),
            ],
            &environment,
        )?;
        let start = Instant::now();
        loop {
            if let Some(code) = child.try_wait()? {
                if code != 0 {
                    return Err(Error::new("STORE_QUERY", "Fixed metadata query failed"));
                }
                break;
            }
            if start.elapsed() > Duration::from_secs(15) {
                child.terminate_owned_helper()?;
                let _ = child.wait();
                return Err(Error::new(
                    "STORE_QUERY",
                    "Fixed metadata query exceeded 15 seconds",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        crate::util::reject_link(&result_path)?;
        let file = File::open(&result_path)?;
        if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_BYTES as u64 {
            return Err(Error::new(
                "STORE_QUERY",
                "Metadata output exceeds regular-file/size bound",
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::new("STORE_QUERY", "Metadata output grew past bound"));
        }
        Ok(serde_json::from_slice(&bytes)?)
    })();
    if result_path.exists() {
        fs::remove_file(&result_path)?;
    }
    fs::remove_dir(&root)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minecraft_reports_only_exact_registration_and_placeholder_evidence() {
        let value = minecraft_report(serde_json::json!([{
            "package_family": MINECRAFT_FAMILY, "placeholder_present": true,
            "applications": [{ "id": "Game", "executable": "GameLaunchHelper.exe" }],
            "file_version": "1.0.5.0", "ownership": true,
        }]))
        .unwrap();
        assert_eq!(value["packages"][0]["status"], "registered-placeholder");
        assert_eq!(value["informational"], true);
        assert!(value["packages"][0].get("file_version").is_none());
        assert!(value["packages"][0].get("ownership").is_none());
        assert_eq!(
            minecraft_report(serde_json::json!([])).unwrap()["registered"],
            false
        );
        assert!(minecraft_report(serde_json::json!([{"package_family": "Other"}])).is_err());
        assert!(minecraft_report(Value::Null).is_err());
    }
}
