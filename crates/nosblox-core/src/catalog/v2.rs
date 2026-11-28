//! Manifest schema v2 (docs/adr/0014-manifest-v2-entry-kinds.md).
//!
//! v2 adds data only: an entry kind on top of the two data models (`kind`
//! passthrough or port), listing fields, a pinned upstream release as a second
//! runtime shape of the port model, and bring-your-own-file requirements. Nothing
//! here runs, downloads or hashes anything; later rows add that behaviour.
use super::{Kind, Package, bounded_text, https_url, identifier};
use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const SCHEMA_V1: u32 = 1;
pub const SCHEMA_V2: u32 = 2;

/// What an entry is, for the hub (hub-redesign.md 3.1). It never changes how a
/// package is installed or run: that is `kind`, and [`EntryKind::model`] fixes the
/// one data model each entry kind may use.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    ModPackage,
    SourcePort,
    Engine,
    Recompilation,
    DecompPort,
    CrossplayAddon,
    Tool,
}
/// Closed entry-kind vocabulary, in the order of hub-redesign.md 3.1.
pub const ENTRY_KINDS: [&str; 7] = [
    "mod-package",
    "source-port",
    "engine",
    "recompilation",
    "decomp-port",
    "crossplay-addon",
    "tool",
];
impl EntryKind {
    pub const ALL: [Self; 7] = [
        Self::ModPackage,
        Self::SourcePort,
        Self::Engine,
        Self::Recompilation,
        Self::DecompPort,
        Self::CrossplayAddon,
        Self::Tool,
    ];
    pub fn as_str(self) -> &'static str {
        ENTRY_KINDS[Self::ALL.iter().position(|kind| *kind == self).unwrap_or(0)]
    }
    /// The only data model this entry kind may use. Files placed into an owned
    /// retail game are passthrough; a separate program run from nosblox's own
    /// folders under the supervisor is a port.
    pub fn model(self) -> Kind {
        match self {
            Self::ModPackage | Self::Tool => Kind::Passthrough,
            Self::SourcePort
            | Self::Engine
            | Self::Recompilation
            | Self::DecompPort
            | Self::CrossplayAddon => Kind::Port,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Macos,
}
pub const PLATFORMS: [&str; 2] = ["windows", "macos"];
impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Windows => PLATFORMS[0],
            Self::Macos => PLATFORMS[1],
        }
    }
}

/// The new `execution` value. It lives in [`PinnedRelease`], never in `port`.
pub const PINNED_RELEASE: &str = "pinned-release";
/// Archive formats nosblox already reads; a release artifact is one of them.
pub const RELEASE_FORMATS: [&str; 2] = ["zip", "7z"];
pub const RELEASE_ACQUISITIONS: [&str; 2] = ["direct", "manual"];
/// Upper bounds: anything larger is refused as absurd, not merely large.
pub const MAX_RELEASE_BYTES: u64 = 8 << 30;
pub const MAX_USER_FILE_BYTES: u64 = 128 << 30;
pub const MAX_RELEASE_ARTIFACTS: usize = 16;
pub const MAX_USER_FILES: usize = 16;
pub const MAX_ACCEPTED_FILES: usize = 64;
pub const MAX_RUN_ARGS: usize = 64;
pub const MAX_RUN_ARG_CHARS: usize = 1024;
pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_SUMMARY_CHARS: usize = 1024;
pub const MAX_LABEL_CHARS: usize = 120;
pub const MAX_PERSON_CHARS: usize = 256;
pub const MAX_SPDX_CHARS: usize = 256;
/// Top-level fields that exist only in v2. A v1 manifest carrying any of them,
/// even empty or null, is refused as it always was (v1 is `deny_unknown_fields`).
pub const V2_FIELDS: [&str; 7] = [
    "entry_kind",
    "title",
    "summary",
    "licence_spdx",
    "platforms",
    "user_files",
    "release",
];
/// Program files a Windows run target or any run target may not be: each would
/// start a shell or script host instead of the pinned program.
pub const SCRIPT_SUFFIXES: [&str; 31] = [
    ".bat", ".cmd", ".com", ".ps1", ".psm1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".wsh", ".msc",
    ".lnk", ".url", ".scr", ".pif", ".hta", ".cpl", ".msi", ".reg", ".sh", ".bash", ".zsh",
    ".command", ".tool", ".py", ".pl", ".rb", ".app", ".jar", ".dmg",
];

/// One file of an upstream's prebuilt release, pinned exactly (hub-redesign.md 3.2).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseArtifact {
    pub id: String,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    /// The official HTTPS download URL on the project's own release host.
    pub source_url: String,
    pub checked_on: String,
    /// Who acquired or reviewed the pin (attribution text, like `creator`).
    pub acquired_by: String,
    pub acquisition: String,
    pub format: String,
    /// Absent: the same file serves every platform the entry lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
}
/// What to run inside a release: a path inside one extracted artifact and fixed
/// arguments. Never a shell string; the only placeholder is a whole
/// `{user-file:<id>}` argument for a declared player file.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRun {
    pub platform: Platform,
    /// The [`ReleaseArtifact`] id whose extracted folder holds `exe`.
    pub artifact: String,
    /// Relative to that artifact's extracted folder inside the entry's own folder.
    pub exe: String,
    pub args: Vec<String>,
}
/// The port model's second runtime shape: an upstream's pinned prebuilt release
/// instead of a source build. Run only under the ports supervisor (HX11).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedRelease {
    /// Always [`PINNED_RELEASE`].
    pub execution: String,
    pub artifacts: Vec<ReleaseArtifact>,
    /// Exactly one per platform in the package's `platforms`.
    pub run: Vec<ReleaseRun>,
}
/// A file the player supplies (ROM, disc image, owned game file). The manifest
/// names only what is accepted, never where it is: no path appears here.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UserFile {
    pub id: String,
    pub label: String,
    pub accepted: Vec<AcceptedFile>,
}
/// One entry of the project's published list of accepted files.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptedFile {
    pub label: String,
    pub sha256: String,
    pub size: u64,
    /// The HTTPS page the project published this hash on.
    pub source_url: String,
    pub checked_on: String,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("INVALID_MANIFEST", message)
}

/// `YYYY-MM-DD` with a plausible month and day.
pub(crate) fn iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let number = |range: std::ops::Range<usize>| value[range].parse::<u32>().unwrap_or(0);
    (1..=12).contains(&number(5..7)) && (1..=31).contains(&number(8..10))
}

/// An SPDX licence expression without parentheses: identifiers joined by single
/// spaces and `AND`, `OR` or `WITH`. `NOASSERTION` is syntax-valid; whether an
/// entry can be listed with it is the catalog's decision (HX9).
pub fn spdx_expression(value: &str) -> bool {
    if !bounded_text(value, MAX_SPDX_CHARS) {
        return false;
    }
    value.split(' ').enumerate().all(|(index, token)| {
        if index % 2 == 1 {
            matches!(token, "AND" | "OR" | "WITH")
        } else {
            !token.is_empty()
                && !matches!(token, "AND" | "OR" | "WITH")
                && token.as_bytes()[0].is_ascii_alphanumeric()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        }
    }) && value.split(' ').count() % 2 == 1
}

fn person(value: &str) -> bool {
    bounded_text(value, MAX_PERSON_CHARS)
}

/// Lifecycle states and review records belong to catalog records (HX9), never to
/// a package: a package cannot make claims about its own review.
fn reject_catalog_claims(value: &serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object {
                let name: String = key
                    .chars()
                    .filter(|c| !matches!(c, '_' | '-'))
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                if matches!(
                    name.as_str(),
                    "lifecycle"
                        | "review"
                        | "reviews"
                        | "reviewed"
                        | "reviewedby"
                        | "reviewer"
                        | "curator"
                        | "curated"
                        | "listed"
                        | "revoked"
                        | "revocation"
                        | "approved"
                        | "approval"
                ) {
                    return Err(Error::new(
                        "CATALOG_FIELDS_FORBIDDEN",
                        format!(
                            "Review and lifecycle data belong to catalog records, not to a package: {key}"
                        ),
                    ));
                }
                reject_catalog_claims(child)?;
            }
        }
        serde_json::Value::Array(array) => {
            for child in array {
                reject_catalog_claims(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Checks on the raw JSON before typing: a v1 manifest may not carry v2 fields in
/// any form, and v2 may not carry catalog claims anywhere.
pub(crate) fn raw(value: &serde_json::Value) -> Result<()> {
    let version = value.get("schema_version").and_then(|v| v.as_u64());
    if version == Some(u64::from(SCHEMA_V2)) {
        return reject_catalog_claims(value);
    }
    if let Some(object) = value.as_object()
        && let Some(field) = V2_FIELDS.iter().find(|field| object.contains_key(**field))
    {
        return Err(invalid(format!("{field} needs schema_version {SCHEMA_V2}")));
    }
    Ok(())
}

/// Version-dependent checks on a typed package, run before the model checks.
pub(crate) fn header(package: &Package, value: &serde_json::Value) -> Result<()> {
    if package.schema_version == SCHEMA_V1 {
        let has_v2 = package.entry_kind.is_some()
            || package.title.is_some()
            || package.summary.is_some()
            || package.licence_spdx.is_some()
            || !package.platforms.is_empty()
            || !package.user_files.is_empty()
            || package.release.is_some();
        if has_v2 {
            return Err(invalid(format!(
                "v2 fields need schema_version {SCHEMA_V2}"
            )));
        }
        return Ok(());
    }
    reject_catalog_claims(value)?;
    let entry_kind = package
        .entry_kind
        .ok_or_else(|| invalid("A v2 manifest needs entry_kind"))?;
    if entry_kind.model() != package.kind {
        return Err(invalid(format!(
            "Entry kind {} uses the {:?} data model, not {:?}",
            entry_kind.as_str(),
            entry_kind.model(),
            package.kind
        )));
    }
    if !package
        .title
        .as_deref()
        .is_some_and(|title| bounded_text(title, MAX_TITLE_CHARS))
        || !package
            .summary
            .as_deref()
            .is_some_and(|summary| bounded_text(summary, MAX_SUMMARY_CHARS))
    {
        return Err(invalid("A v2 manifest needs a bounded title and summary"));
    }
    if !package.licence_spdx.as_deref().is_some_and(spdx_expression) {
        return Err(Error::new(
            "INVALID_PROVENANCE",
            "A v2 manifest needs an SPDX licence expression in licence_spdx",
        ));
    }
    if !https_url(&package.repo) {
        return Err(Error::new(
            "INVALID_PROVENANCE",
            "A v2 manifest's repo is the upstream's HTTPS repository URL",
        ));
    }
    // The v1-shaped blocks a v2 entry may still carry get the v2 pin checks.
    for artifact in &package.artifacts {
        let size = artifact.size.resolved()?;
        if !https_url(&artifact.source_url)
            || !iso_date(&artifact.checked_on)
            || size > MAX_RELEASE_BYTES
        {
            return Err(invalid(format!(
                "Invalid v2 artifact pin {:?}: HTTPS source, date or 1 byte to 8 GiB",
                artifact.id
            )));
        }
    }
    if let Some(port) = &package.port
        && !https_url(&port.runtime.git)
    {
        return Err(Error::new(
            "INVALID_PROVENANCE",
            "A v2 source build names an HTTPS repository",
        ));
    }
    let platforms: BTreeSet<_> = package.platforms.iter().collect();
    if platforms.is_empty() || platforms.len() != package.platforms.len() {
        return Err(invalid("platforms must list distinct platforms"));
    }
    match package.kind {
        Kind::Passthrough => {
            // Deployment writes a Windows game installation (AGENTS.md).
            if package.platforms != [Platform::Windows] {
                return Err(invalid("Passthrough entries are Windows-only"));
            }
            if package.release.is_some() || !package.user_files.is_empty() {
                return Err(invalid(
                    "Passthrough entries deploy into a detected game; they have no release or player files",
                ));
            }
        }
        Kind::Port => user_files(&package.user_files)?,
    }
    Ok(())
}

fn user_files(files: &[UserFile]) -> Result<()> {
    if files.len() > MAX_USER_FILES {
        return Err(invalid("Too many player-file requirements"));
    }
    let mut ids = BTreeSet::new();
    for file in files {
        identifier(&file.id)?;
        if !ids.insert(file.id.as_str()) {
            return Err(invalid("Duplicate player-file requirement"));
        }
        if !bounded_text(&file.label, MAX_LABEL_CHARS)
            || file.accepted.is_empty()
            || file.accepted.len() > MAX_ACCEPTED_FILES
        {
            return Err(invalid(
                "A player-file requirement needs a label and 1 to 64 accepted files",
            ));
        }
        let mut hashes = BTreeSet::new();
        for accepted in &file.accepted {
            if !bounded_text(&accepted.label, MAX_LABEL_CHARS)
                || !util::valid_hash(&accepted.sha256)
                || !hashes.insert(accepted.sha256.as_str())
                || accepted.size == 0
                || accepted.size > MAX_USER_FILE_BYTES
                || !https_url(&accepted.source_url)
                || !iso_date(&accepted.checked_on)
            {
                return Err(invalid(
                    "Accepted files need a label, a distinct SHA-256, 1 byte to 128 GiB, an HTTPS source and a date",
                ));
            }
        }
    }
    Ok(())
}

/// The one release-argument placeholder (ports-m4.md amendment HX11): the whole
/// argument `{user-file:<id>}`, replaced at launch by the absolute path of the
/// player's verified file for that `user_files` id.
pub const USER_FILE_PLACEHOLDER_PREFIX: &str = "{user-file:";

/// The `user_files` id of an argument that is exactly `{user-file:<id>}`.
pub fn user_file_placeholder(value: &str) -> Option<&str> {
    value
        .strip_prefix(USER_FILE_PLACEHOLDER_PREFIX)?
        .strip_suffix('}')
        .filter(|id| identifier(id).is_ok())
}

fn run_arg(value: &str, user_files: &BTreeSet<&str>) -> Result<()> {
    if value.is_empty()
        || value.chars().count() > MAX_RUN_ARG_CHARS
        || value.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}')
    {
        return Err(invalid("Invalid run argument"));
    }
    // The whole argument `{user-file:<declared id>}` is the only placeholder;
    // every other brace form, also with an undeclared id, stays refused.
    if let Some(id) = user_file_placeholder(value) {
        if user_files.contains(id) {
            return Ok(());
        }
        return Err(Error::new(
            "PATH_ESCAPE",
            format!("Run argument names an undeclared player file {id:?}"),
        ));
    }
    // Each `=`-separated part, so `--dir=/x` and `--dir=C:/x` are refused too.
    let absolute =
        |part: &str| part.starts_with('/') || (part.len() >= 2 && part.as_bytes()[1] == b':');
    if value.contains(['{', '}'])
        || value.contains('\\')
        || value.split('=').any(absolute)
        || value.split(['/', '=']).any(|part| part == "..")
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Run arguments are fixed data: no placeholder but a whole {user-file:<id>}, no absolute or escaping paths",
        ));
    }
    Ok(())
}

fn run_exe(platform: Platform, exe: &str) -> Result<()> {
    util::validate_rel(exe)?;
    let lower = exe.to_ascii_lowercase();
    let script = SCRIPT_SUFFIXES.iter().any(|suffix| lower.ends_with(suffix));
    let native = match platform {
        Platform::Windows => lower.ends_with(".exe"),
        Platform::Macos => !lower.ends_with(".exe"),
    };
    if script || !native {
        return Err(invalid(format!(
            "Run target {exe:?} is not a native {} program",
            platform.as_str()
        )));
    }
    Ok(())
}

/// The port model with a pinned release: validated here, run only by HX11.
pub(crate) fn release(package: &Package) -> Result<()> {
    let release = package
        .release
        .as_ref()
        .ok_or_else(|| invalid("Missing release"))?;
    if package.port.is_some() || package.passthrough.is_some() {
        return Err(invalid(
            "A pinned release has neither a source build nor a passthrough deployment",
        ));
    }
    if !package.artifacts.is_empty() {
        return Err(invalid(
            "A pinned release lists its files in release.artifacts only",
        ));
    }
    if release.execution != PINNED_RELEASE {
        return Err(invalid(format!("release.execution is {PINNED_RELEASE}")));
    }
    if release.artifacts.is_empty() || release.artifacts.len() > MAX_RELEASE_ARTIFACTS {
        return Err(invalid("A release pins 1 to 16 files"));
    }
    let platforms: BTreeSet<Platform> = package.platforms.iter().copied().collect();
    let mut ids = BTreeSet::new();
    let mut hashes = BTreeSet::new();
    for artifact in &release.artifacts {
        identifier(&artifact.id)?;
        if !ids.insert(artifact.id.as_str()) {
            return Err(invalid("Duplicate release artifact"));
        }
        util::validate_rel(&artifact.filename)?;
        if artifact.filename.contains('/')
            || !util::valid_hash(&artifact.sha256)
            || !hashes.insert(artifact.sha256.as_str())
            || artifact.size == 0
            || artifact.size > MAX_RELEASE_BYTES
            || !https_url(&artifact.source_url)
            || !iso_date(&artifact.checked_on)
            || !person(&artifact.acquired_by)
            || !RELEASE_ACQUISITIONS.contains(&artifact.acquisition.as_str())
            || !RELEASE_FORMATS.contains(&artifact.format.as_str())
            || artifact.platform.is_some_and(|p| !platforms.contains(&p))
        {
            return Err(invalid(format!(
                "Invalid release pin {:?}: name, 1 byte to 8 GiB, SHA-256, HTTPS source, date, acquired_by, acquisition, format or platform",
                artifact.id
            )));
        }
    }
    let user_files: BTreeSet<&str> = package
        .user_files
        .iter()
        .map(|file| file.id.as_str())
        .collect();
    let mut covered = BTreeSet::new();
    for run in &release.run {
        if !platforms.contains(&run.platform) || !covered.insert(run.platform) {
            return Err(invalid(
                "One run target per listed platform, and only for listed platforms",
            ));
        }
        let artifact = release
            .artifacts
            .iter()
            .find(|artifact| artifact.id == run.artifact)
            .ok_or_else(|| invalid("Run target names an unknown release artifact"))?;
        if artifact.platform.is_some_and(|p| p != run.platform) {
            return Err(invalid(
                "Run target uses another platform's release artifact",
            ));
        }
        run_exe(run.platform, &run.exe)?;
        if run.args.len() > MAX_RUN_ARGS {
            return Err(invalid("Too many run arguments"));
        }
        for arg in &run.args {
            run_arg(arg, &user_files)?;
        }
    }
    if covered != platforms {
        return Err(invalid("Every listed platform needs a run target"));
    }
    Ok(())
}
