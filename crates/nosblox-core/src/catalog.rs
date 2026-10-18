use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Passthrough,
    Port,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PinSize {
    Resolved(u64),
    Marker(String),
}
impl PinSize {
    pub fn resolved(&self) -> Result<u64> {
        match self {
            Self::Resolved(size) if *size > 0 => Ok(*size),
            _ => Err(Error::new("UNRESOLVED", "Artifact byte size is UNRESOLVED")),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source_repo: String,
    pub commit: String,
    /// SPDX-style identifier, or NOASSERTION when no project licence is established.
    pub licence_identifier: String,
    /// Relative to the source repository at `commit`, not the game installation.
    pub notices_path: String,
    pub source_url: String,
    pub checked_on: String,
    pub note: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum TipRole {
    Author,
    Porter,
    Upstream,
    Component,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TipRecipient {
    /// Format only: no cryptographic validation or attribution is implied.
    pub pubkey: String,
    pub weight: u32,
    pub role: TipRole,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub works: Vec<String>,
    pub missing: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GameRequirement {
    pub game_id: String,
    pub versions: Vec<String>,
    pub role: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentRequirement {
    pub component_id: String,
    pub version: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRequirement {
    pub account_id: String,
    pub delegated_to: String,
    pub instructions: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Requires {
    pub games: Vec<GameRequirement>,
    pub components: Vec<ComponentRequirement>,
    pub accounts: Vec<AccountRequirement>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub filename: String,
    pub size: PinSize,
    pub sha256: String,
    pub source_url: String,
    pub checked_on: String,
    pub acquisition: String,
    pub format: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub source: String,
    pub destination: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Operation {
    ExtractTo {
        artifact: String,
        root: String,
        destination: String,
        members: Vec<Member>,
    },
    Copy {
        artifact: String,
        member: String,
        root: String,
        destination: String,
        sha256: String,
    },
    RequireFile {
        root: String,
        path: String,
        sha256: Option<String>,
    },
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub via: String,
    pub exe: String,
    pub args: Vec<String>,
    pub working_dir: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalState {
    pub root: String,
    pub path: String,
    pub removal: String,
    pub purpose: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Log {
    pub label: String,
    pub root: String,
    pub path: String,
    pub optional: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Passthrough {
    pub operations: Vec<Operation>,
    pub launch: Launch,
    pub external_state: Vec<ExternalState>,
    pub logs: Vec<Log>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContentMode {
    pub id: String,
    pub requires: Vec<GameRequirement>,
    pub verify_files: Vec<String>,
    pub inputs: Vec<RootPath>,
    pub notes: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RootPath {
    pub root: String,
    pub path: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildRecipe {
    pub tool: String,
    pub args: Vec<String>,
    pub outputs: Vec<RootPath>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRuntime {
    pub kind: String,
    pub git: String,
    pub rev: String,
    pub build: BuildRecipe,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedFile {
    pub id: String,
    pub root: String,
    pub path: String,
    pub schema: String,
    pub producer: String,
    pub consumers: Vec<String>,
    pub fields: serde_json::Value,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub id: String,
    pub exe: RootPath,
    pub args: Vec<String>,
    #[serde(default)]
    pub args_by_content_mode: BTreeMap<String, Vec<String>>,
    pub count: u32,
    pub produces: Vec<String>,
    pub consumes: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub content_modes: Vec<ContentMode>,
    pub runtime: SourceRuntime,
    pub roles: Vec<Role>,
    pub generated_files: Vec<GeneratedFile>,
    pub saves: RootPath,
    pub contract: String,
    pub execution: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub kind: Kind,
    pub creator: String,
    #[serde(default, rename = "tipRecipients")]
    pub tip_recipients: Vec<TipRecipient>,
    #[serde(rename = "runtimeDownloads")]
    pub runtime_downloads: bool,
    #[serde(
        default,
        rename = "runtimeDownloadDescription",
        skip_serializing_if = "String::is_empty"
    )]
    pub runtime_download_description: String,
    #[serde(
        default,
        rename = "runtimeDownloadSources",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub runtime_download_sources: Vec<String>,
    pub repo: String,
    pub license: String,
    pub notices: Vec<String>,
    pub provenance: Vec<Provenance>,
    pub status: Status,
    pub requires: Requires,
    pub artifacts: Vec<Artifact>,
    pub passthrough: Option<Passthrough>,
    pub port: Option<Port>,
}

fn identifier(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 80
        || !value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::new("INVALID_MANIFEST", "Invalid identifier"));
    }
    Ok(())
}
fn root_path(path: &RootPath) -> Result<()> {
    if !matches!(
        path.root.as_str(),
        "game" | "assets" | "save" | "session" | "runtime" | "source"
    ) {
        return Err(Error::new("PATH_ESCAPE", "Unknown declared root"));
    }
    util::validate_rel(&path.path)
}
fn strings_resolved(value: &serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::String(s) if s.contains("UNRESOLVED") => Err(Error::new(
            "UNRESOLVED",
            "Manifest contains UNRESOLVED values; supply and pin manual components",
        )),
        serde_json::Value::Array(a) => {
            for v in a {
                strings_resolved(v)?;
            }
            Ok(())
        }
        serde_json::Value::Object(o) => {
            for v in o.values() {
                strings_resolved(v)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
/// Author-controlled annotations cannot assert payment gates or external trust results.
/// Check the raw value as well as typed values: generated fields contain arbitrary JSON.
fn reject_authored_claims(value: &serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object {
                let name: String = key
                    .chars()
                    .filter(|c| !matches!(c, '_' | '-'))
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                let code = match name.as_str() {
                    "price" | "paywall" | "unlock" | "purchase" | "licencekey" | "licensekey" => {
                        Some("PAYMENT_FIELDS_FORBIDDEN")
                    }
                    "verified" | "safe" | "scanned" | "malwarefree" | "trustlevel" | "trust"
                    | "safety" => Some("TRUST_FIELDS_FORBIDDEN"),
                    _ => None,
                };
                if let Some(code) = code {
                    return Err(Error::new(
                        code,
                        format!("Prohibited authored field: {key}"),
                    ));
                }
                reject_authored_claims(child)?;
            }
        }
        serde_json::Value::Array(array) => {
            for child in array {
                reject_authored_claims(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn bounded_text(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.chars().count() <= max
        && value.trim() == value
        && !value.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}')
}
fn https_url(value: &str) -> bool {
    if value.chars().count() > 4096
        || value
            .chars()
            .any(|c| c.is_whitespace() || c <= '\u{1f}' || c == '\u{7f}' || c == '\\')
    {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.split('.').all(|label| {
        !label.is_empty()
            && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}
fn provenance_metadata(provenance: &Provenance) -> Result<()> {
    if !https_url(&provenance.source_repo)
        || !https_url(&provenance.source_url)
        || provenance.commit.len() != 40
        || !provenance.commit.bytes().all(|b| b.is_ascii_hexdigit())
        || !bounded_text(&provenance.licence_identifier, 128)
        || !provenance.licence_identifier.as_bytes()[0].is_ascii_alphanumeric()
        || !provenance
            .licence_identifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
        || provenance.checked_on.len() != 10
        || !provenance.checked_on.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
        || provenance.note.is_empty()
        || provenance.note.contains('\0')
    {
        return Err(Error::new(
            "INVALID_PROVENANCE",
            "Invalid repository, commit, licence or source annotation",
        ));
    }
    util::validate_rel(&provenance.notices_path)
}
fn templates(value: &str) -> Result<()> {
    if value.len() > 4096 || value.contains('\0') {
        return Err(Error::new("INVALID_MANIFEST", "Invalid launch value"));
    }
    let mut rest = value;
    while let Some((_, suffix)) = rest.split_once('{') {
        let (name, tail) = suffix
            .split_once('}')
            .ok_or_else(|| Error::new("INVALID_MANIFEST", "Unclosed root template"))?;
        if !matches!(
            name,
            "game_dir"
                | "assets_dir"
                | "save_dir"
                | "session_dir"
                | "runtime_dir"
                | "source_dir"
                | "collision_source_sha256"
        ) {
            return Err(Error::new("PATH_ESCAPE", "Unknown root template"));
        }
        if let Some(rel) = tail.strip_prefix('/') {
            let piece = rel.split_whitespace().next().unwrap_or("");
            util::validate_rel(piece)?;
        }
        rest = tail;
    }
    if rest.contains('}')
        || value.starts_with('/')
        || value.contains('\\')
        || (value.len() >= 2 && value.as_bytes()[1] == b':')
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Absolute or escaping launch path",
        ));
    }
    Ok(())
}
impl Package {
    pub fn load(path: &Path) -> Result<Self> {
        let value: serde_json::Value = util::read_json(path)?;
        Self::from_value(value)
    }
    pub fn from_value(value: serde_json::Value) -> Result<Self> {
        reject_authored_claims(&value)?;
        strings_resolved(&value)?;
        let package: Self = serde_json::from_value(value)?;
        package.validate()?;
        Ok(package)
    }
    pub fn validate(&self) -> Result<()> {
        let value = serde_json::to_value(self)?;
        reject_authored_claims(&value)?;
        strings_resolved(&value)?;
        if self.schema_version != 1
            || self.version.is_empty()
            || self.creator.is_empty()
            || self.license.is_empty()
        {
            return Err(Error::new(
                "INVALID_MANIFEST",
                "Missing identity or unsupported schema version",
            ));
        }
        if !bounded_text(&self.creator, 256) {
            return Err(Error::new(
                "INVALID_CREATOR",
                "Creator must be bounded human attribution text",
            ));
        }
        if self.provenance.is_empty() {
            return Err(Error::new(
                "INVALID_PROVENANCE",
                "Source provenance is required",
            ));
        }
        for source in &self.provenance {
            provenance_metadata(source)?;
        }
        for recipient in &self.tip_recipients {
            if recipient.pubkey.len() != 64
                || !recipient
                    .pubkey
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                || !(1..=10_000).contains(&recipient.weight)
            {
                return Err(Error::new(
                    "INVALID_TIP_RECIPIENT",
                    "Tip public key must be 64 lowercase hex characters; weight must be 1..10000",
                ));
            }
        }
        if self.runtime_downloads {
            if !bounded_text(&self.runtime_download_description, 4096)
                || self.runtime_download_sources.is_empty()
                || self.runtime_download_sources.len() > 64
                || !self
                    .runtime_download_sources
                    .iter()
                    .all(|url| https_url(url))
            {
                return Err(Error::new(
                    "INVALID_RUNTIME_DOWNLOADS",
                    "Runtime downloads require a description and declared official HTTPS source URLs",
                ));
            }
        } else if !self.runtime_download_description.is_empty()
            || !self.runtime_download_sources.is_empty()
        {
            return Err(Error::new(
                "INVALID_RUNTIME_DOWNLOADS",
                "runtimeDownloads=false cannot declare runtime downloads",
            ));
        }
        identifier(&self.id)?;
        let mut ids = BTreeSet::new();
        for artifact in &self.artifacts {
            identifier(&artifact.id)?;
            if !ids.insert(artifact.id.as_str()) {
                return Err(Error::new("INVALID_MANIFEST", "Duplicate artifact"));
            }
            util::validate_rel(&artifact.filename)?;
            if artifact.filename.contains('/')
                || !util::valid_hash(&artifact.sha256)
                || !matches!(artifact.format.as_str(), "zip" | "7z")
                || !matches!(artifact.acquisition.as_str(), "direct" | "manual")
                || !artifact.source_url.starts_with("https://")
            {
                return Err(Error::new(
                    "INVALID_MANIFEST",
                    "Invalid artifact pin or acquisition",
                ));
            }
            artifact.size.resolved()?;
        }
        for game in &self.requires.games {
            identifier(&game.game_id)?;
            if game.versions.is_empty()
                || !matches!(game.role.as_str(), "host" | "companion" | "content-source")
            {
                return Err(Error::new("INVALID_MANIFEST", "Invalid game requirement"));
            }
        }
        match self.kind {
            Kind::Passthrough => {
                if self.port.is_some() {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Passthrough cannot contain port execution",
                    ));
                }
                let spec = self.passthrough.as_ref().ok_or_else(|| {
                    Error::new("INVALID_MANIFEST", "Missing passthrough specification")
                })?;
                if spec.operations.is_empty() {
                    return Err(Error::new("INVALID_MANIFEST", "Empty deployment"));
                }
                let mut destinations = BTreeSet::new();
                for op in &spec.operations {
                    let (root, destination) = match op {
                        Operation::ExtractTo {
                            artifact,
                            root,
                            destination,
                            members,
                        } => {
                            if !ids.contains(artifact.as_str()) || members.is_empty() {
                                return Err(Error::new(
                                    "INVALID_MANIFEST",
                                    "Unknown artifact or empty archive member plan",
                                ));
                            }
                            util::validate_rel(destination)?;
                            for member in members {
                                util::validate_rel(&member.source)?;
                                util::validate_rel(&member.destination)?;
                                if !util::valid_hash(&member.sha256)
                                    || member.size == 0
                                    || !destinations.insert(
                                        format!("{root}/{destination}/{}", member.destination)
                                            .to_ascii_lowercase(),
                                    )
                                {
                                    return Err(Error::new(
                                        "INVALID_MANIFEST",
                                        "Invalid/duplicate deployed member",
                                    ));
                                }
                            }
                            (root, destination)
                        }
                        Operation::Copy {
                            artifact,
                            member,
                            root,
                            destination,
                            sha256,
                        } => {
                            if !ids.contains(artifact.as_str()) || !util::valid_hash(sha256) {
                                return Err(Error::new(
                                    "INVALID_MANIFEST",
                                    "Unknown artifact or invalid copy hash",
                                ));
                            }
                            util::validate_rel(member)?;
                            if !destinations
                                .insert(format!("{root}/{destination}").to_ascii_lowercase())
                            {
                                return Err(Error::new(
                                    "INVALID_MANIFEST",
                                    "Duplicate destination",
                                ));
                            }
                            (root, destination)
                        }
                        Operation::RequireFile { root, path, sha256 } => {
                            if sha256.as_ref().is_some_and(|h| !util::valid_hash(h)) {
                                return Err(Error::new(
                                    "INVALID_MANIFEST",
                                    "Invalid required-file pin",
                                ));
                            }
                            (root, path)
                        }
                    };
                    if root != "game" {
                        return Err(Error::new(
                            "PATH_ESCAPE",
                            "Milestone 1 deployments require the declared game root",
                        ));
                    }
                    util::validate_rel(destination)?;
                }
                util::validate_rel(&spec.launch.exe)?;
                if spec.launch.working_dir != "game"
                    || spec.launch.via != "skse64"
                    || !spec.launch.args.is_empty()
                    || spec.launch.exe != "skse64_loader.exe"
                {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Unapproved passthrough launch contract",
                    ));
                }
                for state in &spec.external_state {
                    if !matches!(state.root.as_str(), "localappdata" | "documents")
                        || state.removal != "explicit-opt-in"
                    {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "External state must preserve by default",
                        ));
                    }
                    util::validate_rel(&state.path)?;
                }
                for log in &spec.logs {
                    if !matches!(log.root.as_str(), "localappdata" | "documents") {
                        return Err(Error::new("PATH_ESCAPE", "Unknown log root"));
                    }
                    util::validate_rel(&log.path)?;
                }
            }
            Kind::Port => {
                if self.passthrough.is_some() {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Port cannot write into a game installation",
                    ));
                }
                let spec = self
                    .port
                    .as_ref()
                    .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing port specification"))?;
                // ports-m4.md: only `local-dev` ports may run, and only under the P4.5
                // supervisor. Validation does not start anything.
                if !matches!(spec.execution.as_str(), "validate-only" | "local-dev")
                    || spec.contract != "none"
                    || spec.runtime.kind != "source"
                    || spec.runtime.build.tool != "cargo"
                    || spec.runtime.rev.len() != 40
                    || !spec.runtime.rev.bytes().all(|b| b.is_ascii_hexdigit())
                    || !spec.runtime.git.starts_with("https://")
                {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Invalid source-build port contract or execution value",
                    ));
                }
                for value in &spec.runtime.build.args {
                    templates(value)?;
                }
                for output in &spec.runtime.build.outputs {
                    root_path(output)?;
                    if output.root != "runtime" {
                        return Err(Error::new(
                            "PATH_ESCAPE",
                            "Build outputs must use the runtime root",
                        ));
                    }
                }
                if spec.content_modes.is_empty() || spec.roles.is_empty() {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Port needs content modes and process roles",
                    ));
                }
                let mut roles = BTreeSet::new();
                for role in &spec.roles {
                    identifier(&role.id)?;
                    if !roles.insert(role.id.as_str()) || role.count == 0 || role.count > 2 {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Duplicate role or invalid process count",
                        ));
                    }
                    root_path(&role.exe)?;
                    if role.exe.root != "runtime" {
                        return Err(Error::new(
                            "PATH_ESCAPE",
                            "Port executable must use runtime root",
                        ));
                    }
                    for arg in &role.args {
                        templates(arg)?;
                    }
                    for (mode, args) in &role.args_by_content_mode {
                        identifier(mode)?;
                        for arg in args {
                            templates(arg)?;
                        }
                    }
                }
                let mut generated = BTreeSet::new();
                for file in &spec.generated_files {
                    identifier(&file.id)?;
                    root_path(&RootPath {
                        root: file.root.clone(),
                        path: file.path.clone(),
                    })?;
                    if file.root != "session"
                        || !generated.insert(file.id.as_str())
                        || (!roles.contains(file.producer.as_str()) && file.producer != "launcher")
                        || file
                            .consumers
                            .iter()
                            .any(|c| !roles.contains(c.as_str()) && c != "launcher")
                    {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Invalid generated-file contract",
                        ));
                    }
                    strings_resolved(&file.fields)?;
                }
                for role in &spec.roles {
                    if role
                        .produces
                        .iter()
                        .chain(&role.consumes)
                        .any(|file| !generated.contains(file.as_str()))
                    {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Unknown generated-file dependency",
                        ));
                    }
                }
                let mut modes = BTreeSet::new();
                for mode in &spec.content_modes {
                    identifier(&mode.id)?;
                    if !modes.insert(mode.id.as_str()) {
                        return Err(Error::new("INVALID_MANIFEST", "Duplicate content mode"));
                    }
                    for file in &mode.verify_files {
                        util::validate_rel(file)?;
                    }
                    for input in &mode.inputs {
                        root_path(input)?;
                    }
                }
                for role in &spec.roles {
                    if role
                        .args_by_content_mode
                        .keys()
                        .any(|mode| !modes.contains(mode.as_str()))
                    {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Role references an unknown content mode",
                        ));
                    }
                }
                root_path(&spec.saves)?;
                if spec.saves.root != "save" {
                    return Err(Error::new(
                        "PATH_ESCAPE",
                        "Saves need their own declared root",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub online_anti_cheat: bool,
    pub offline_modding_allowed: bool,
    pub notes: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub version: String,
    pub file_version: String,
    pub sha256: Vec<String>,
    pub source: String,
    pub checked_on: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub id: String,
    pub steam_app_id: Option<u64>,
    pub store_package_family: Option<String>,
    pub executable: Option<String>,
    pub versions: Vec<Version>,
    pub policy: Policy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_source: Option<ContentSource>,
}
/// A game nosblox only reads files from for ports (ports-m4.md P4.1). It is never
/// a deployment target and its retail executables are never launched.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContentSource {
    pub role: String,
    pub deploy: bool,
    pub launch_retail: bool,
    pub steam_app_ids: Vec<u64>,
    pub install_dir: String,
    pub verify_files: Vec<String>,
    pub hash_files: Vec<String>,
    pub retail_executables: Vec<String>,
    pub source: String,
    pub checked_on: String,
}
impl ContentSource {
    pub fn validate(&self) -> Result<()> {
        if self.role != "content-source"
            || self.deploy
            || self.launch_retail
            || self.steam_app_ids.is_empty()
            || self.verify_files.is_empty()
            || self.install_dir.is_empty()
            || self.install_dir.contains(['/', '\\', ':'])
            || self
                .hash_files
                .iter()
                .any(|file| !self.verify_files.contains(file))
        {
            return Err(Error::new(
                "INVALID_REGISTRY",
                "Content sources are read-only: role content-source, no deploy, no retail launch",
            ));
        }
        util::validate_rel(&self.install_dir)?;
        for file in self.verify_files.iter().chain(&self.retail_executables) {
            util::validate_rel(file)?;
        }
        strings_resolved(&serde_json::to_value(self)?)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub schema_version: u32,
    pub games: Vec<Game>,
}
impl Registry {
    pub fn bundled() -> Result<Self> {
        Ok(serde_json::from_str(include_str!(
            "../../../registry/games.json"
        ))?)
    }
    pub fn game(&self, id: &str) -> Result<&Game> {
        self.games
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| Error::new("UNKNOWN_GAME", id))
    }
    pub fn admit(&self, id: &str) -> Result<()> {
        let game = self.game(id)?;
        if game.content_source.is_some() {
            return Err(Error::new(
                "POLICY_REFUSED",
                format!("Deployment refused for {id}: read-only content source"),
            ));
        }
        let policy = &game.policy;
        if policy.online_anti_cheat || !policy.offline_modding_allowed {
            return Err(Error::new(
                "POLICY_REFUSED",
                format!("Deployment refused for {id}: {}", policy.notes),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture_manifest() -> serde_json::Value {
        let mut value = repository_manifest();
        for artifact in value["artifacts"].as_array_mut().unwrap() {
            if artifact["filename"] == "UNRESOLVED" {
                artifact["filename"] = "synthetic.7z".into();
                artifact["size"] = 1.into();
                artifact["sha256"] = "0".repeat(64).into();
            }
        }
        value
    }
    fn repository_manifest() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap()
    }
    fn manual_artifact_indexes(value: &serde_json::Value) -> Vec<usize> {
        let indexes: Vec<_> = value["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, artifact)| artifact["acquisition"] == "manual")
            .map(|(index, _)| index)
            .collect();
        assert_eq!(indexes.len(), 2, "SKSE and Address Library are manual");
        indexes
    }
    #[test]
    fn unresolved_manual_packages_cannot_validate() {
        // Independent of the recorded pins: return them to the pre-acquisition marker.
        let mut unpinned = repository_manifest();
        for index in manual_artifact_indexes(&unpinned) {
            for field in ["filename", "size", "sha256"] {
                unpinned["artifacts"][index][field] = "UNRESOLVED".into();
            }
        }
        assert_eq!(
            Package::from_value(unpinned).unwrap_err().code,
            "UNRESOLVED"
        );
        let pinned = repository_manifest();
        for index in manual_artifact_indexes(&pinned) {
            for field in ["filename", "size", "sha256"] {
                let mut value = pinned.clone();
                value["artifacts"][index][field] = "UNRESOLVED".into();
                assert_eq!(
                    Package::from_value(value).unwrap_err().code,
                    "UNRESOLVED",
                    "{index}/{field}"
                );
            }
        }
    }
    #[test]
    fn recorded_manual_pins_validate_with_component_operations() {
        let package = Package::from_value(repository_manifest()).unwrap();
        let operations = &package.passthrough.as_ref().unwrap().operations;
        for artifact in package
            .artifacts
            .iter()
            .filter(|a| a.acquisition == "manual")
        {
            assert!(artifact.size.resolved().unwrap() > 0, "{}", artifact.id);
            assert_eq!(artifact.sha256.len(), 64, "{}", artifact.id);
            assert!(
                operations.iter().any(|operation| matches!(
                    operation,
                    Operation::Copy { artifact: id, .. } if *id == artifact.id
                )),
                "{} has no reviewed component operations",
                artifact.id
            );
        }
    }
    #[test]
    fn both_execution_kinds_validate_after_resolved_fixture_pins() {
        Package::from_value(fixture_manifest()).unwrap();
        let port = serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        Package::from_value(port).unwrap();
    }
    fn port_manifest() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap()
    }
    #[test]
    fn forward_metadata_preserves_both_kinds_attribution_and_recipe_context() {
        for value in [fixture_manifest(), port_manifest()] {
            let package = Package::from_value(value.clone()).unwrap();
            assert_eq!(package.creator, value["creator"].as_str().unwrap());
            assert!(package.tip_recipients.is_empty());
            let encoded = serde_json::to_value(&package).unwrap();
            assert_eq!(encoded["provenance"], value["provenance"]);
            assert_eq!(encoded["runtimeDownloads"], value["runtimeDownloads"]);
            assert!(encoded.get("creatorPubkey").is_none());
            assert!(encoded.get("identity").is_none());
            Package::from_value(encoded).unwrap();
        }
        let sky = Package::from_value(fixture_manifest()).unwrap();
        assert!(sky.runtime_downloads);
        assert_eq!(
            sky.provenance[0].commit,
            "bfcaf178524b92c2cdeb88e4ce0f13ef9ded6f32"
        );
        assert_eq!(sky.provenance[0].licence_identifier, "MIT");
        let port = Package::from_value(port_manifest()).unwrap();
        assert!(!port.runtime_downloads);
        assert_eq!(
            port.provenance[0].commit,
            "e2761bd9edd7ed4c399d6176106b977803686e89"
        );
        let runtime = &port.port.as_ref().unwrap().runtime;
        // Emma's pin (ports-m4.md E2): passed BO2Rust gate raid-full-play-67.
        assert_eq!(runtime.rev, "26e88487dbca1979eca1ad046da839a07d8988ef");
        assert!(port.provenance.iter().any(|p| p.commit == runtime.rev
            && p.source_repo == runtime.git
            && p.checked_on == "2026-10-17"));
        // Earlier observations stay on record.
        assert!(
            port.provenance
                .iter()
                .any(|p| p.commit == "9efac0eb75c7b02ce249cb9d2d39b895bab581a6")
        );
        assert!(
            port.provenance
                .iter()
                .all(|p| p.licence_identifier == "NOASSERTION" && p.notices_path == "NOTICE")
        );
    }
    #[test]
    fn tips_are_optional_and_only_check_public_format_weight_and_role() {
        for mut value in [fixture_manifest(), port_manifest()] {
            value.as_object_mut().unwrap().remove("tipRecipients");
            assert!(
                Package::from_value(value.clone())
                    .unwrap()
                    .tip_recipients
                    .is_empty()
            );
            // Deliberately synthetic test strings, never published recipient identities.
            for role in ["author", "porter", "upstream", "component"] {
                value["tipRecipients"] = serde_json::json!([
                    {"pubkey": "a".repeat(64), "weight": 1, "role": role},
                    {"pubkey": "0".repeat(64), "weight": 10000, "role": role}
                ]);
                let package = Package::from_value(value.clone()).unwrap();
                assert_eq!(package.tip_recipients.len(), 2);
            }
        }
        for key in [
            "A".repeat(64),
            "g".repeat(64),
            "a".repeat(63),
            "a".repeat(65),
            "npub1example".into(),
        ] {
            let mut value = port_manifest();
            value["tipRecipients"] =
                serde_json::json!([{"pubkey": key, "weight": 1, "role": "author"}]);
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_TIP_RECIPIENT"
            );
        }
        for weight in [
            serde_json::json!(0),
            serde_json::json!(10001),
            serde_json::json!(-1),
            serde_json::json!(1.5),
            serde_json::json!("1"),
        ] {
            let mut value = port_manifest();
            value["tipRecipients"] =
                serde_json::json!([{"pubkey": "a".repeat(64), "weight": weight, "role": "author"}]);
            assert!(Package::from_value(value).is_err());
        }
        let mut value = port_manifest();
        value["tipRecipients"] =
            serde_json::json!([{"pubkey": "a".repeat(64), "weight": 1, "role": "wallet"}]);
        assert!(Package::from_value(value).is_err());
    }
    #[test]
    fn provenance_requires_exact_source_metadata_and_safe_notice_paths() {
        for field in [
            "source_repo",
            "commit",
            "licence_identifier",
            "notices_path",
            "source_url",
            "checked_on",
            "note",
        ] {
            let mut value = port_manifest();
            value["provenance"][0]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(Package::from_value(value).is_err(), "{field}");
        }
        for (field, bad) in [
            ("source_repo", "http://github.com/example/project"),
            ("source_repo", "https://"),
            ("source_repo", "https://user@github.com/project"),
            ("source_repo", "https://bad host/project"),
            ("source_url", "https://github.com/invalid\\path"),
            ("commit", "bfcaf178"),
            ("commit", "gggggggggggggggggggggggggggggggggggggggg"),
            ("licence_identifier", ""),
            ("licence_identifier", "invented licence grant"),
            ("checked_on", "today"),
            ("note", ""),
        ] {
            let mut value = port_manifest();
            value["provenance"][0][field] = bad.into();
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_PROVENANCE",
                "{field}: {bad}"
            );
        }
        for path in [
            "../NOTICE",
            "/NOTICE",
            "C:/NOTICE",
            "dir\\NOTICE",
            "NOTICE:ads",
            "dir//NOTICE",
            "dir/NUL.txt",
            "dir/CON/NOTICE",
            "dir/NOTICE.",
        ] {
            let mut value = port_manifest();
            value["provenance"][0]["notices_path"] = path.into();
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "PATH_ESCAPE",
                "{path}"
            );
        }
        let mut value = port_manifest();
        value["provenance"] = serde_json::json!([]);
        assert_eq!(
            Package::from_value(value).unwrap_err().code,
            "INVALID_PROVENANCE"
        );
    }
    #[test]
    fn runtime_download_flag_is_required_and_boolean() {
        for base in [fixture_manifest(), port_manifest()] {
            let mut missing = base.clone();
            missing.as_object_mut().unwrap().remove("runtimeDownloads");
            assert!(Package::from_value(missing).is_err());
            for bad in [
                serde_json::Value::Null,
                serde_json::json!("false"),
                serde_json::json!(0),
                serde_json::json!([]),
            ] {
                let mut value = base.clone();
                value["runtimeDownloads"] = bad;
                assert!(Package::from_value(value).is_err());
            }
        }
    }
    #[test]
    fn runtime_download_details_are_conditional_and_declared_https_sources() {
        for field in ["runtimeDownloadDescription", "runtimeDownloadSources"] {
            let mut value = fixture_manifest();
            value.as_object_mut().unwrap().remove(field);
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_RUNTIME_DOWNLOADS"
            );
        }
        for description in ["".into(), " ".into(), "x\nclaim".into(), "x".repeat(4097)] {
            let mut value = fixture_manifest();
            value["runtimeDownloadDescription"] = description.into();
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_RUNTIME_DOWNLOADS"
            );
        }
        for sources in [
            serde_json::json!([]),
            serde_json::json!(["http://fabricmc.net/"]),
            serde_json::json!(["https://"]),
            serde_json::json!(vec!["https://fabricmc.net/"; 65]),
        ] {
            let mut value = fixture_manifest();
            value["runtimeDownloadSources"] = sources;
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_RUNTIME_DOWNLOADS"
            );
        }
        for field in ["runtimeDownloadDescription", "runtimeDownloadSources"] {
            let mut value = port_manifest();
            value[field] = fixture_manifest()[field].clone();
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_RUNTIME_DOWNLOADS"
            );
        }
        let mut value = port_manifest();
        value["runtimeDownloadDescription"] = "".into();
        value["runtimeDownloadSources"] = serde_json::json!([]);
        Package::from_value(value).unwrap();
        let mut value = port_manifest();
        value["runtimeDownloads"] = true.into();
        value["runtimeDownloadDescription"] = "Declared fixture downloads".into();
        value["runtimeDownloadSources"] = serde_json::json!(["https://fabricmc.net/"]);
        Package::from_value(value).unwrap();
    }
    const FORBIDDEN: &[(&str, &str)] = &[
        ("price", "PAYMENT_FIELDS_FORBIDDEN"),
        ("paywall", "PAYMENT_FIELDS_FORBIDDEN"),
        ("unlock", "PAYMENT_FIELDS_FORBIDDEN"),
        ("purchase", "PAYMENT_FIELDS_FORBIDDEN"),
        ("licencekey", "PAYMENT_FIELDS_FORBIDDEN"),
        ("licenseKey", "PAYMENT_FIELDS_FORBIDDEN"),
        ("verified", "TRUST_FIELDS_FORBIDDEN"),
        ("safe", "TRUST_FIELDS_FORBIDDEN"),
        ("scanned", "TRUST_FIELDS_FORBIDDEN"),
        ("malwareFree", "TRUST_FIELDS_FORBIDDEN"),
        ("trustlevel", "TRUST_FIELDS_FORBIDDEN"),
        ("trust", "TRUST_FIELDS_FORBIDDEN"),
        ("safety", "TRUST_FIELDS_FORBIDDEN"),
        ("license_key", "PAYMENT_FIELDS_FORBIDDEN"),
        ("TRUST_LEVEL", "TRUST_FIELDS_FORBIDDEN"),
        ("malware-free", "TRUST_FIELDS_FORBIDDEN"),
        ("_p-r-i-c-e_", "PAYMENT_FIELDS_FORBIDDEN"),
    ];
    #[test]
    fn prohibited_fields_are_rejected_before_type_or_unresolved_checks() {
        for &(key, code) in FORBIDDEN {
            for location in ["top", "provenance", "generated"] {
                let mut value = port_manifest();
                let annotation = serde_json::json!({"nested": [{"deeper": {key: false}}]});
                match location {
                    "top" => value[key] = false.into(),
                    "provenance" => value["provenance"][0]["annotation"] = annotation,
                    _ => value["port"]["generated_files"][0]["fields"]["annotation"] = annotation,
                }
                value["version"] = "UNRESOLVED".into();
                assert_eq!(
                    Package::from_value(value).unwrap_err().code,
                    code,
                    "{location}/{key}"
                );
            }
        }
    }
    #[test]
    fn direct_validation_checks_arbitrary_generated_objects_and_arrays() {
        let value = port_manifest();
        let mut package = Package::from_value(value).unwrap();
        package.port.as_mut().unwrap().generated_files[0].fields = serde_json::json!({"options": [{"label": "safe", "enabled": true}], "nested": {"values": [1, null]}});
        package.validate().unwrap();
        for &(key, code) in FORBIDDEN {
            package.port.as_mut().unwrap().generated_files[0].fields =
                serde_json::json!({"options": [{"nested": {key: null}}]});
            assert_eq!(package.validate().unwrap_err().code, code, "{key}");
        }
    }
    #[test]
    fn creator_is_bounded_human_attribution_without_authored_identity_fields() {
        for bad in [
            " ".into(),
            " leading".into(),
            "trailing ".into(),
            "claim\nname".into(),
            "x".repeat(257),
        ] {
            let mut value = port_manifest();
            value["creator"] = bad.into();
            assert_eq!(
                Package::from_value(value).unwrap_err().code,
                "INVALID_CREATOR"
            );
        }
        let mut value = port_manifest();
        value["creator"] = "É".repeat(256).into();
        Package::from_value(value).unwrap();
        for key in [
            "creatorPubkey",
            "creator_pubkey",
            "identity",
            "signingKey",
            "privateKey",
        ] {
            let mut value = port_manifest();
            value[key] = "untrusted authored identity".into();
            assert!(Package::from_value(value).is_err(), "{key}");
        }
    }
    #[test]
    fn unknown_operations_and_fields_are_rejected() {
        let mut value = fixture_manifest();
        value["passthrough"]["operations"][1]["op"] = "run-shell".into();
        assert!(Package::from_value(value).is_err());
        let mut value = fixture_manifest();
        value["passthrough"]["launch"]["shell"] = "cmd.exe".into();
        assert!(Package::from_value(value).is_err());
    }
    #[test]
    fn escaped_roots_members_and_launches_are_rejected() {
        for path in [
            "../escape",
            "C:/outside",
            "//server/share",
            "dir/../../x",
            "safe/file:ads",
            "dir\\escape",
            "Data/NUL.txt",
        ] {
            let mut value = fixture_manifest();
            value["passthrough"]["operations"][1]["members"][0]["destination"] = path.into();
            assert!(Package::from_value(value).is_err(), "{path}");
        }
        let mut value = fixture_manifest();
        value["passthrough"]["operations"][1]["root"] = "outside".into();
        assert_eq!(Package::from_value(value).unwrap_err().code, "PATH_ESCAPE");
    }
    #[test]
    fn port_has_separate_roles_generated_files_and_source_build() {
        let value = serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        let package = Package::from_value(value).unwrap();
        let port = package.port.unwrap();
        assert_eq!(port.roles.len(), 2);
        assert_eq!(port.content_modes.len(), 2);
        assert_eq!(port.generated_files.len(), 2);
        assert_eq!(port.runtime.build.tool, "cargo");
        assert_eq!(port.execution, "local-dev");
    }
    #[test]
    fn execution_accepts_exactly_validate_only_and_local_dev() {
        for accepted in ["validate-only", "local-dev"] {
            let mut value = port_manifest();
            value["port"]["execution"] = accepted.into();
            let package = Package::from_value(value).unwrap();
            assert_eq!(package.port.unwrap().execution, accepted);
        }
        for refused in [
            "",
            "run",
            "local",
            "native",
            "Local-Dev",
            "local-dev ",
            " validate-only",
            "local_dev",
            "validate_only",
            "UNRESOLVED",
        ] {
            let mut value = port_manifest();
            value["port"]["execution"] = refused.into();
            let error = Package::from_value(value).unwrap_err();
            assert!(
                matches!(error.code, "INVALID_MANIFEST" | "UNRESOLVED"),
                "{refused:?}: {}",
                error.code
            );
        }
        for refused in [serde_json::Value::Null, true.into(), 1.into()] {
            let mut value = port_manifest();
            value["port"]["execution"] = refused;
            assert!(Package::from_value(value).is_err());
        }
        let mut value = port_manifest();
        value["port"].as_object_mut().unwrap().remove("execution");
        assert!(Package::from_value(value).is_err());
    }
    #[test]
    fn a_port_without_local_dev_stays_validate_only() {
        let mut value = port_manifest();
        value["id"] = "fixture-port".into();
        value["port"]["execution"] = "validate-only".into();
        let package = Package::from_value(value).unwrap();
        assert_eq!(package.port.unwrap().execution, "validate-only");
        // Accepting local-dev keeps every other port check.
        let mut value = port_manifest();
        value["port"]["contract"] = "port-sdk".into();
        assert_eq!(
            Package::from_value(value).unwrap_err().code,
            "INVALID_MANIFEST"
        );
        let mut value = port_manifest();
        value["port"]["roles"][0]["exe"]["root"] = "game".into();
        assert_eq!(Package::from_value(value).unwrap_err().code, "PATH_ESCAPE");
    }
    #[test]
    fn bo2rust_owned_fastfiles_matches_the_pinned_direct_mode_contract() {
        let port = Package::from_value(port_manifest()).unwrap().port.unwrap();
        let mode = port
            .content_modes
            .iter()
            .find(|mode| mode.id == "owned-fastfiles")
            .unwrap();
        assert_eq!(
            mode.verify_files,
            ["zone/all/common_mp.ff", "zone/all/mp_raid.ff"]
        );
        let server = &port.roles[0];
        let args = &server.args_by_content_mode["owned-fastfiles"];
        assert_eq!(&server.args, args);
        for pair in [
            ["--bo2-root", "{game_dir}"],
            ["--brush-mask", "8454161"],
            ["--triangles", "true"],
            ["--ready", "{session_dir}/server-ready.json"],
            ["--wait-clients", "2"],
        ] {
            assert!(args.windows(2).any(|w| w == pair), "{pair:?}");
        }
        let prepared = &server.args_by_content_mode["prepared-content"];
        assert!(
            prepared
                .windows(2)
                .any(|w| w == ["--collision-source", "{assets_dir}/collision-source.json"])
        );
    }
    #[test]
    fn port_escape_and_missing_generated_references_are_rejected() {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        value["port"]["roles"][0]["args"][2] = "{assets_dir}/../outside".into();
        assert!(Package::from_value(value).is_err());
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        value["port"]["roles"][1]["consumes"][0] = "missing-file".into();
        assert!(Package::from_value(value).is_err());
    }
}
