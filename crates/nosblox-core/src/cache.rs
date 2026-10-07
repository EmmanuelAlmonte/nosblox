//! Local-only, content-addressed artifact imports. This module has no downloader.
use crate::util::{
    atomic_write, reject_link, safe_join, sha256, unique_id, valid_hash, validate_rel,
};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub acquired_by: String,
    pub source_url: String,
    pub acquired_on: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactPin {
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub provenance: Provenance,
}

impl ArtifactPin {
    pub fn validate(&self) -> Result<()> {
        validate_rel(&self.filename)?;
        if self.filename.contains('/')
            || !resolved(&self.filename)
            || self.size == 0
            || self.size > MAX_ARTIFACT_BYTES
            || !valid_hash(&self.sha256)
            || !resolved(&self.provenance.acquired_by)
            || !resolved(&self.provenance.acquired_on)
            || !official_url(&self.provenance.source_url)
        {
            return Err(Error::new(
                "UNRESOLVED_PIN",
                "An exact filename, nonzero byte size, SHA-256 and acquisition provenance are required",
            ));
        }
        Ok(())
    }
}

pub(crate) fn resolved(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.to_ascii_uppercase().contains("UNRESOLVED")
        && !value.chars().any(char::is_control)
}

pub(crate) fn official_url(value: &str) -> bool {
    resolved(value)
        && value.starts_with("https://")
        && value.len() > 8
        && !value.chars().any(char::is_whitespace)
}

/// Check every existing ancestor, including ancestors above the declared root.
pub(crate) fn reject_link_chain(path: &Path) -> Result<()> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    for ancestor in absolute.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => reject_link(ancestor)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(crate) fn read_local(file: &Path) -> Result<Vec<u8>> {
    reject_link_chain(file)?;
    let input = File::open(file)?;
    reject_hardlinks(&input)?;
    let before = input.metadata()?;
    if !before.is_file() || before.len() > MAX_ARTIFACT_BYTES {
        return Err(Error::new(
            "ARTIFACT_LIMIT",
            "Expected a regular artifact no larger than 512 MiB",
        ));
    }
    let mut bytes = Vec::new();
    input.take(MAX_ARTIFACT_BYTES + 1).read_to_end(&mut bytes)?;
    let after = fs::metadata(file)?;
    reject_link_chain(file)?;
    if bytes.len() as u64 != before.len()
        || after.len() != before.len()
        || after.modified()? != before.modified()?
    {
        return Err(Error::new("FILE_CHANGED", "Artifact changed during import"));
    }
    Ok(bytes)
}

/// Identity is the pinned content: byte size and SHA-256. The recorded filename is
/// provenance only, so a browser-renamed copy ("... (1).7z") with the same bytes
/// is the same artifact, while any byte difference is refused.
pub(crate) fn verify_bytes(bytes: &[u8], pin: &ArtifactPin) -> Result<()> {
    pin.validate()?;
    if bytes.len() as u64 != pin.size || sha256(bytes) != pin.sha256 {
        return Err(Error::new(
            "PIN_MISMATCH",
            "Artifact byte size or SHA-256 differs from its pin",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(data_dir: &Path) -> Result<Self> {
        reject_link_chain(data_dir)?;
        fs::create_dir_all(data_dir)?;
        let root = safe_join(data_dir, "cache")?;
        fs::create_dir_all(&root)?;
        reject_link_chain(&root)?;
        Ok(Self { root })
    }

    pub fn import(&self, file: &Path, pin: &ArtifactPin) -> Result<PathBuf> {
        pin.validate()?;
        let bytes = read_local(file)?;
        verify_bytes(&bytes, pin)?;
        reject_link_chain(&self.root)?;
        let destination = safe_join(&self.root, &pin.sha256)?;
        if fs::symlink_metadata(&destination).is_ok() {
            verify_cached(&destination, pin)?;
            return Ok(destination);
        }
        // Stage and fsync, then atomically publish without replacing a competing entry.
        let stage = safe_join(&self.root, &format!(".import-{}", unique_id()))?;
        atomic_write(&stage, &bytes)?;
        let publish = fs::hard_link(&stage, &destination);
        let cleanup = fs::remove_file(&stage);
        match publish {
            Ok(()) => cleanup?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                cleanup?;
            }
            Err(e) => {
                cleanup?;
                return Err(e.into());
            }
        }
        verify_cached(&destination, pin)?;
        Ok(destination)
    }
}

fn verify_cached(path: &Path, pin: &ArtifactPin) -> Result<()> {
    reject_link_chain(path)?;
    let bytes = read_local(path)?;
    if bytes.len() as u64 != pin.size || sha256(&bytes) != pin.sha256 {
        return Err(Error::new(
            "CACHE_CORRUPT",
            "Existing cache entry fails its size/SHA-256 pin; it was preserved",
        ));
    }
    Ok(())
}

fn reject_hardlinks(file: &File) -> Result<()> {
    #[cfg(not(any(unix, windows)))]
    let _ = file;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 1 {
            return Err(Error::new(
                "UNSAFE_FILE",
                "Hardlinked artifact is not allowed",
            ));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed handle stays open and info points to writable storage.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(|e| Error::new("IO", e.to_string()))?;
        if info.nNumberOfLinks != 1 {
            return Err(Error::new(
                "UNSAFE_FILE",
                "Hardlinked artifact is not allowed",
            ));
        }
    }
    Ok(())
}
