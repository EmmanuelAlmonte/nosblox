//! Local consent keyed by native-artifact SHA-256 and size, never a safety verdict.
//! The original name and source are retained as approval evidence, not match keys.
//! Callers measure archive/member bytes, show the metadata and obtain consent.
//! Install and launch use the same gate; uninstall/restore must not use this gate.
use crate::cache::reject_link_chain;
use crate::util::{atomic_write, reject_link, unique_id, valid_hash, validate_rel};
use crate::{Error, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{HashMap, HashSet};
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Literal provenance label for authored synthetic fixtures only.
pub const LOCAL_FIXTURE_SOURCE: &str = "local-fixture";
const APPROVAL_NOTICE: &str = "Explicit local approval only; not verification or a safety claim.";
const MAX_JSON_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeArtifact {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub source: String,
}

impl NativeArtifact {
    /// Names may be relative archive-member paths; hashes use lowercase hex.
    pub fn validate(&self) -> Result<()> {
        validate_rel(&self.name)?;
        if self.name.len() > 1024
            || self.name.split('/').any(|part| part.len() > 255)
            || self.name.chars().any(char::is_control)
            || self.name.trim() != self.name
            || self.size == 0
            || self.name.split('/').any(|part| {
                let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
                matches!(stem.as_str(), "CLOCK$" | "CONIN$" | "CONOUT$")
                    || ["COM", "LPT"].iter().any(|prefix| {
                        stem.strip_prefix(prefix)
                            .is_some_and(|suffix| matches!(suffix, "¹" | "²" | "³"))
                    })
            })
            || !valid_hash(&self.sha256)
        {
            return Err(Error::new(
                "INVALID_ARTIFACT",
                "Invalid name, byte size or SHA-256",
            ));
        }
        source_kind(&self.source)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SourceKind {
    Https,
    LocalFixture,
}

// Syntax validation only: neither an HTTPS URL nor a fixture label proves safety.
fn source_kind(source: &str) -> Result<SourceKind> {
    if source == LOCAL_FIXTURE_SOURCE {
        return Ok(SourceKind::LocalFixture);
    }
    if source.len() > 4096
        || source
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        || source.contains('\\')
    {
        return Err(Error::new(
            "INVALID_SOURCE",
            "Expected HTTPS or local-fixture",
        ));
    }
    let authority = source
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .filter(|host| !host.is_empty() && !host.contains('@'))
        .ok_or_else(|| Error::new("INVALID_SOURCE", "Expected HTTPS or local-fixture"))?;
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| Error::new("INVALID_SOURCE", "Invalid HTTPS IPv6 authority"))?;
        host.parse::<std::net::Ipv6Addr>()
            .map_err(|_| Error::new("INVALID_SOURCE", "Invalid HTTPS IPv6 host"))?;
        (
            host,
            tail.strip_prefix(':')
                .or(if tail.is_empty() { None } else { Some("") }),
        )
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)));
        if host.is_empty()
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(Error::new("INVALID_SOURCE", "Invalid HTTPS host"));
        }
        (host, port)
    };
    if host.is_empty()
        || port.is_some_and(|port| {
            port.is_empty()
                || !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u16>().map_or(true, |port| port == 0)
        })
    {
        return Err(Error::new("INVALID_SOURCE", "Invalid HTTPS authority"));
    }
    Ok(SourceKind::Https)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    schema_version: u32,
    explicit_local_approval: bool,
    approval_notice: String,
    artifact: NativeArtifact,
    source_kind: SourceKind,
    /// Informational Unix seconds string. It grants no authority or expiry.
    approved_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Blocklist {
    schema_version: u32,
    revoked: Vec<Revocation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revocation {
    sha256: String,
    reason: String,
}

#[derive(Clone, Debug)]
pub struct TrustStore {
    data_dir: PathBuf,
}

impl TrustStore {
    /// Takes an explicit absolute root. Reads never create a store or blocklist.
    pub fn new(data_dir: &Path) -> Result<Self> {
        if !data_dir.is_absolute()
            || data_dir
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Approval root must be absolute without traversal",
            ));
        }
        let store = Self {
            data_dir: data_dir.to_path_buf(),
        };
        store.validate_roots()?;
        reject_link_chain(&store.data_dir.join("blocklist.json"))?;
        Ok(store)
    }

    /// Reloads the local file on every call; absent means an empty blocklist.
    pub fn check_blocklist(&self, hash: &str) -> Result<()> {
        self.check_hashes(&[hash.to_owned()])
    }

    /// Revocation-only gate for all hashes, including non-native archive members.
    pub fn check_hashes(&self, hashes: &[String]) -> Result<()> {
        self.validate_roots()?;
        for hash in hashes {
            if !valid_hash(hash) {
                return Err(Error::new("INVALID_HASH", "Expected lowercase SHA-256"));
            }
        }
        let Some(list) =
            read_optional::<Blocklist>(&self.data_dir.join("blocklist.json"), "INVALID_BLOCKLIST")?
        else {
            return Ok(());
        };
        let mut seen = HashSet::new();
        if list.schema_version != 1 {
            return Err(Error::new(
                "INVALID_BLOCKLIST",
                "Unsupported blocklist schema",
            ));
        }
        for entry in &list.revoked {
            if !valid_hash(&entry.sha256)
                || !seen.insert(&entry.sha256)
                || entry.reason.trim().is_empty()
                || entry.reason.len() > 4096
                || entry.reason.chars().any(char::is_control)
            {
                return Err(Error::new(
                    "INVALID_BLOCKLIST",
                    "Invalid or duplicate revocation",
                ));
            }
        }
        for hash in hashes {
            if let Some(entry) = list.revoked.iter().find(|entry| &entry.sha256 == hash) {
                return Err(Error::new(
                    "REVOKED_HASH",
                    format!(
                        "SHA-256 {hash} is revoked: {}. Install and launch are blocked; uninstall/restore remains available.",
                        entry.reason
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Complete install/launch gate. Check all revocations before any approvals.
    pub fn check_artifacts(&self, artifacts: &[NativeArtifact]) -> Result<()> {
        let missing = self.missing_approvals(artifacts)?;
        if let Some(first) = missing.first() {
            return Err(Error::new(
                "APPROVAL_REQUIRED",
                format!(
                    "Explicit local approval required for {} (SHA-256 {}); {} artifact(s) awaiting approval",
                    first.name,
                    first.sha256,
                    missing.len()
                ),
            ));
        }
        Ok(())
    }

    /// Returns one missing descriptor per SHA-256, preserving the first name/source.
    /// Conflicting sizes or corrupt records fail closed; aliases share consent.
    pub fn missing_approvals(&self, artifacts: &[NativeArtifact]) -> Result<Vec<NativeArtifact>> {
        let mut unique = HashMap::new();
        for artifact in artifacts {
            artifact.validate()?;
            if let Some(prior) = unique.insert(&artifact.sha256, artifact.size)
                && prior != artifact.size
            {
                return Err(Error::new(
                    "APPROVAL_MISMATCH",
                    "One SHA-256 has conflicting byte sizes",
                ));
            }
        }
        let hashes = artifacts
            .iter()
            .map(|artifact| artifact.sha256.clone())
            .collect::<Vec<_>>();
        self.check_hashes(&hashes)?;
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        for artifact in artifacts {
            if seen.insert(&artifact.sha256) && !self.has_approval(artifact)? {
                missing.push(artifact.clone());
            }
        }
        Ok(missing)
    }

    /// The caller must show exact metadata and obtain explicit consent first.
    /// Confirmation cannot override revocation or repair a broken approval record.
    /// Existing hash/size consent keeps its original name, source and timestamp.
    pub fn approve(&self, artifact: &NativeArtifact, confirmed: bool) -> Result<()> {
        if !confirmed {
            return Err(Error::new(
                "APPROVAL_REQUIRED",
                "Explicit local approval was not confirmed",
            ));
        }
        artifact.validate()?;
        self.check_blocklist(&artifact.sha256)?;
        if self.has_approval(artifact)? {
            return Ok(());
        }
        let approval = Approval {
            schema_version: 1,
            explicit_local_approval: true,
            approval_notice: APPROVAL_NOTICE.into(),
            artifact: artifact.clone(),
            source_kind: source_kind(&artifact.source)?,
            approved_at: format!(
                "unix:{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|error| Error::new("CLOCK", error.to_string()))?
                    .as_secs()
            ),
        };
        self.validate_roots()?;
        fs::create_dir_all(self.data_dir.join("approvals"))?;
        self.validate_roots()?;
        let stage = self
            .data_dir
            .join("approvals")
            .join(format!(".approval-{}.tmp", unique_id()));
        atomic_write(&stage, &serde_json::to_vec_pretty(&approval)?)?;
        // Publish a complete synced file without overwriting a concurrent record.
        let publish = (|| -> Result<()> {
            self.check_blocklist(&artifact.sha256)?;
            reject_link_chain(&self.approval_path(artifact))?;
            match fs::hard_link(&stage, self.approval_path(artifact)) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(error) => Err(error.into()),
            }
        })();
        let cleanup = fs::remove_file(&stage);
        publish?;
        cleanup?;
        #[cfg(unix)]
        File::open(self.data_dir.join("approvals"))?.sync_all()?;
        if !self.has_approval(artifact)? {
            return Err(Error::new(
                "INVALID_APPROVAL",
                "Approval publication was not visible",
            ));
        }
        self.check_blocklist(&artifact.sha256)
    }

    fn approval_path(&self, artifact: &NativeArtifact) -> PathBuf {
        self.data_dir
            .join("approvals")
            .join(format!("{}.json", artifact.sha256))
    }

    fn has_approval(&self, artifact: &NativeArtifact) -> Result<bool> {
        self.validate_roots()?;
        let Some(record) =
            read_optional::<Approval>(&self.approval_path(artifact), "INVALID_APPROVAL")?
        else {
            return Ok(false);
        };
        record.artifact.validate()?;
        if record.schema_version != 1
            || !record.explicit_local_approval
            || record.approval_notice != APPROVAL_NOTICE
            || record.source_kind != source_kind(&record.artifact.source)?
            || record
                .approved_at
                .strip_prefix("unix:")
                .and_then(|value| value.parse::<u64>().ok())
                .is_none()
        {
            return Err(Error::new(
                "INVALID_APPROVAL",
                "Invalid local approval record",
            ));
        }
        if record.artifact.sha256 != artifact.sha256 || record.artifact.size != artifact.size {
            return Err(Error::new(
                "APPROVAL_MISMATCH",
                "Approval differs from SHA-256 or byte size",
            ));
        }
        Ok(true)
    }

    fn validate_roots(&self) -> Result<()> {
        for root in [&self.data_dir, &self.data_dir.join("approvals")] {
            reject_link_chain(root)?;
            match fs::symlink_metadata(root) {
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(Error::new(
                        "PATH_ESCAPE",
                        "Approval root is not a directory",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

fn read_optional<T: DeserializeOwned>(path: &Path, code: &'static str) -> Result<Option<T>> {
    reject_link_chain(path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() || metadata.len() > MAX_JSON_BYTES => {
            return Err(Error::new(code, "Expected bounded regular JSON file"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    reject_link(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_JSON_BYTES {
        return Err(Error::new(code, "Expected bounded regular JSON file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Hardlinked approval/blocklist is refused",
            ));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed handle remains open; info is writable storage.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(|error| Error::new(code, error.to_string()))?;
        if info.nNumberOfLinks != 1 || metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Linked approval/blocklist is refused",
            ));
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_JSON_BYTES + 1).read_to_end(&mut bytes)?;
    reject_link_chain(path)?;
    if bytes.len() as u64 > MAX_JSON_BYTES {
        return Err(Error::new(code, "JSON exceeds size bound"));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| Error::new(code, error.to_string()))
}
