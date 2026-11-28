use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

mod v2;
pub use v2::{
    AcceptedFile, ENTRY_KINDS, EntryKind, MAX_RELEASE_BYTES, MAX_USER_FILE_BYTES, PINNED_RELEASE,
    PLATFORMS, PinnedRelease, Platform, RELEASE_FORMATS, ReleaseArtifact, ReleaseRun, SCHEMA_V1,
    SCHEMA_V2, SCRIPT_SUFFIXES, USER_FILE_PLACEHOLDER_PREFIX, UserFile, V2_FIELDS, spdx_expression,
    user_file_placeholder,
};

/// The data model: where a package writes and how it runs. Schema v2 adds an
/// [`EntryKind`] on top; it never adds a third model (ADR 0014).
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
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
    // Schema v2 only (ADR 0014). Absent from v1 manifests and from their
    // serialization; a v1 manifest carrying any of them is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_kind: Option<EntryKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence_spdx: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<Platform>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_files: Vec<UserFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<PinnedRelease>,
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
/// Closed P4.2 vocabulary. A path placeholder starts its argument and may be
/// followed only by `/` and a safe relative path inside that root.
pub const PATH_PLACEHOLDERS: [&str; 5] = [
    "game_dir",
    "assets_dir",
    "session_dir",
    "save_dir",
    "runtime_dir",
];
/// Value placeholders are always a whole argument (ports-m4.md JF0):
/// - `shutdown_token`: a fresh per-session secret (32 lowercase hex), never part of a build;
/// - `world`: the prepared folder's receipt `launch.world`, spliced as several
///   arguments, server roles only;
/// - `bind`: `<lan ip>:0`, `server-lobby-host` only.
pub const VALUE_PLACEHOLDERS: [&str; 3] = ["shutdown_token", "world", "bind"];
/// `a` or `b`, only inside a `{session_dir}/` tail of [`SLOT_ROLE`]'s arguments.
pub const SLOT_PLACEHOLDER: &str = "{slot}";
/// The role whose instances are seats `a` and `b`.
pub const SLOT_ROLE: &str = "client";
pub const SLOTS: [&str; 2] = ["a", "b"];
/// Closed role ids (ports-m4.md JF0). Each role's executable is a build output.
pub const PORT_ROLE_IDS: [&str; 8] = [
    "prepare-verify",
    "protocol-probe",
    "server",
    "client",
    "server-lobby-host",
    "client-lobby-host",
    "server-identity-only",
    "client-joiner",
];
/// Roles that receive the receipt's world arguments through `{world}`.
pub const SERVER_ROLE_IDS: [&str; 3] = ["server", "server-lobby-host", "server-identity-only"];
pub const BIND_ROLE: &str = "server-lobby-host";
/// Generated-file schemas nosblox reads (produced by a role) or writes (consumed by roles).
pub const READY_SCHEMA: &str = "t6-session/ready-v1";
pub const LAUNCH_SCHEMA: &str = "t6-mp-client-launch/v1";
pub const IDENTITY_SCHEMA: &str = "t6-session/identity-v1";
pub const USERINFO_SCHEMA: &str = "t6-userinfo/v1";
pub const CONNECTED_SCHEMA: &str = "t6-client/connected-v1";
/// The prepared folder's receipt (`prepared.json`, written by BO2Rust's `t6-prepare`).
pub const PREPARED_SCHEMA: &str = "t6-prepared-assets/v1";
/// The world descriptor schema a `prepared-root` server reports (launcher-prepare §5 item 7).
pub const WORLD_SCHEMA: &str = "t6-session/world-v4";
/// The only runnable content mode (ports-m4.md SD1) and the inputs it declares.
pub const PREPARED_ROOT_MODE: &str = "prepared-root";
pub const PREPARED_MARKER: &str = "t6-prepared-root.json";
pub const PREPARED_RECEIPT: &str = "prepared.json";
/// Seats per client role: `{slot}` is `a` or `b`.
pub const MAX_SLOTS: u32 = 2;
/// Where each `t6-mp-client-launch/v1` member comes from (launcher-prepare §5 item 5).
pub const LAUNCH_SERVER_SOURCE: &str = "launcher.server";
pub const LAUNCH_RECEIPT_SOURCE: &str = "receipt.client_launch";
/// Copied from the readiness or identity `baseline` (source `baseline.<member>`).
/// `secondary` is copied only when the baseline has one.
pub const LAUNCH_BASELINE_FIELDS: [&str; 5] = [
    "scene_sha256",
    "world_sha256",
    "profile_sha256",
    "tick_duration_us",
    "secondary",
];
/// Static members taken from the receipt's `launch.client_launch`.
pub const LAUNCH_RECEIPT_FIELDS: [&str; 11] = [
    "render_scene_path",
    "render_scene_format",
    "coordinate_transform_path",
    "authority_profile_path",
    "weapon_source",
    "width",
    "height",
    "fov",
    "near",
    "far",
    "prepared_assets",
];
/// Receipt members that are paths and must lie under the prepared folder.
pub const LAUNCH_PATH_FIELDS: [&str; 3] = [
    "render_scene_path",
    "coordinate_transform_path",
    "authority_profile_path",
];
pub const RENDER_SCENE_FORMATS: [&str; 2] = ["fastfile-collision", "gfx-textured"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArgContext<'a> {
    Build,
    Role(&'a str),
}

fn templates(value: &str, context: ArgContext) -> Result<()> {
    if value.is_empty() || value.len() > 4096 || value.contains('\0') {
        return Err(Error::new("INVALID_MANIFEST", "Invalid launch value"));
    }
    if let Some(suffix) = value.strip_prefix('{') {
        let (name, tail) = suffix
            .split_once('}')
            .ok_or_else(|| Error::new("INVALID_MANIFEST", "Unclosed placeholder"))?;
        if PATH_PLACEHOLDERS.contains(&name) {
            if context == ArgContext::Build && name != "runtime_dir" {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Build arguments may only use {runtime_dir}",
                ));
            }
            if tail.is_empty() {
                return Ok(());
            }
            let rel = tail.strip_prefix('/').ok_or_else(|| {
                Error::new(
                    "PATH_ESCAPE",
                    "A path placeholder needs '/' before its path",
                )
            })?;
            // `{slot}` is the one placeholder allowed inside a path: a client seat's
            // own session file, a single name in the session folder.
            let rel = if name == "session_dir"
                && context == ArgContext::Role(SLOT_ROLE)
                && !rel.contains('/')
            {
                rel.replace(SLOT_PLACEHOLDER, SLOTS[0])
            } else {
                rel.to_owned()
            };
            if rel.contains(['{', '}']) {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "One placeholder per path argument; {slot} only names a client's own session file",
                ));
            }
            return util::validate_rel(&rel);
        }
        if VALUE_PLACEHOLDERS.contains(&name) {
            if !tail.is_empty() {
                return Err(Error::new(
                    "INVALID_MANIFEST",
                    "A value placeholder must be the whole argument",
                ));
            }
            let ArgContext::Role(role) = context else {
                return Err(Error::new(
                    "INVALID_MANIFEST",
                    "Build arguments may only use {runtime_dir}",
                ));
            };
            if name == "world" && !SERVER_ROLE_IDS.contains(&role) {
                return Err(Error::new(
                    "INVALID_MANIFEST",
                    format!("{{world}} is for server roles only, not {role:?}"),
                ));
            }
            if name == "bind" && role != BIND_ROLE {
                return Err(Error::new(
                    "INVALID_MANIFEST",
                    format!("{{bind}} is for {BIND_ROLE} only, not {role:?}"),
                ));
            }
            return Ok(());
        }
        return Err(Error::new(
            "PATH_ESCAPE",
            format!("Unknown placeholder {{{name}}}"),
        ));
    }
    if value.contains(['{', '}'])
        || value.starts_with('/')
        || value.contains('\\')
        || (value.len() >= 2 && value.as_bytes()[1] == b':')
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Placeholders must start an argument; absolute or escaping paths are refused",
        ));
    }
    Ok(())
}

fn role_args(role: &str, args: &[String]) -> Result<()> {
    for arg in args {
        templates(arg, ArgContext::Role(role))?;
    }
    for once in ["{shutdown_token}", "{world}", "{bind}"] {
        if args.iter().filter(|arg| *arg == once).count() > 1 {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("A role may pass {once} at most once"),
            ));
        }
    }
    if SERVER_ROLE_IDS.contains(&role) && !args.iter().any(|arg| arg == "{world}") {
        return Err(Error::new(
            "INVALID_MANIFEST",
            format!("Server role {role:?} must pass the prepared folder's {{world}}"),
        ));
    }
    Ok(())
}

/// A closed set of described members, each a short text for reviewers.
fn described_fields(fields: &serde_json::Value, schema: &str, keys: &[&str]) -> Result<()> {
    let object = fields.as_object().ok_or_else(|| {
        Error::new(
            "INVALID_MANIFEST",
            format!("{schema} fields must be an object"),
        )
    })?;
    for (key, value) in object {
        if !keys.contains(&key.as_str())
            || !value.as_str().is_some_and(|text| bounded_text(text, 1024))
        {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("Unknown {schema} field {key:?}"),
            ));
        }
    }
    if !keys.iter().all(|key| object.contains_key(*key)) {
        return Err(Error::new(
            "INVALID_MANIFEST",
            format!("{schema} fields need {}", keys.join(", ")),
        ));
    }
    Ok(())
}

fn userinfo_fields(fields: &serde_json::Value) -> Result<()> {
    described_fields(fields, USERINFO_SCHEMA, &["schema", "name"])?;
    if fields["schema"] != USERINFO_SCHEMA {
        return Err(Error::new(
            "INVALID_MANIFEST",
            format!("A userinfo file's schema member is {USERINFO_SCHEMA}"),
        ));
    }
    Ok(())
}

/// Every `t6-mp-client-launch/v1` member and its one allowed source.
fn launch_fields(fields: &serde_json::Value) -> Result<()> {
    let object = fields
        .as_object()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Launch fields must be an object"))?;
    for (key, value) in object {
        let expected = if key == "schema" {
            LAUNCH_SCHEMA.to_owned()
        } else if key == "server" {
            LAUNCH_SERVER_SOURCE.to_owned()
        } else if LAUNCH_BASELINE_FIELDS.contains(&key.as_str()) {
            format!("baseline.{key}")
        } else if LAUNCH_RECEIPT_FIELDS.contains(&key.as_str()) {
            LAUNCH_RECEIPT_SOURCE.to_owned()
        } else {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("Unknown launch field {key:?}"),
            ));
        };
        if value.as_str() != Some(expected.as_str()) {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("Launch field {key:?} has an unknown mapping; expected {expected:?}"),
            ));
        }
    }
    let required = ["schema", "server"]
        .into_iter()
        .chain(LAUNCH_BASELINE_FIELDS)
        .chain(LAUNCH_RECEIPT_FIELDS);
    for key in required {
        if !object.contains_key(key) {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("Launch fields miss {key:?}"),
            ));
        }
    }
    Ok(())
}

/// Validates one generated file's own shape; returns whether nosblox writes it
/// (true) or a role produces it for nosblox to read (false).
fn generated_shape(file: &GeneratedFile) -> Result<bool> {
    let concrete = file.path.replace(SLOT_PLACEHOLDER, SLOTS[0]);
    if file.root != "session" || concrete.contains(['{', '}', '/']) {
        return Err(Error::new(
            "INVALID_MANIFEST",
            "Generated files are single names in the session folder; only {slot} may appear in them",
        ));
    }
    util::validate_rel(&concrete)?;
    strings_resolved(&file.fields)?;
    Ok(match file.schema.as_str() {
        READY_SCHEMA => {
            described_fields(
                &file.fields,
                READY_SCHEMA,
                &["address", "baseline", "world"],
            )?;
            false
        }
        IDENTITY_SCHEMA => {
            described_fields(&file.fields, IDENTITY_SCHEMA, &["baseline", "world"])?;
            false
        }
        CONNECTED_SCHEMA => {
            described_fields(&file.fields, CONNECTED_SCHEMA, &["player", "server"])?;
            false
        }
        LAUNCH_SCHEMA => {
            launch_fields(&file.fields)?;
            true
        }
        USERINFO_SCHEMA => {
            userinfo_fields(&file.fields)?;
            true
        }
        _ => {
            return Err(Error::new(
                "INVALID_MANIFEST",
                format!("Unknown generated-file schema {:?}", file.schema),
            ));
        }
    })
}
/// Closed source-tag vocabulary: fully qualified, printable ASCII git tag refs.
/// No revision expressions, options, hidden components or lock-file names.
pub fn validate_source_tag(tag: &str) -> Result<()> {
    let valid = tag.len() <= 255
        && tag.starts_with("refs/tags/")
        && !tag.contains("..")
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        && tag["refs/tags/".len()..].split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.ends_with(".lock")
        });
    if !valid {
        return Err(Error::new(
            "INVALID_SOURCE_TAG",
            "Expected a refs/tags/ name of at most 255 ASCII bytes",
        ));
    }
    Ok(())
}

impl Package {
    pub fn load(path: &Path) -> Result<Self> {
        let value: serde_json::Value = util::read_json(path)?;
        Self::from_value(value)
    }
    /// The port model's execution value (`validate-only`, `local-dev` or
    /// `pinned-release`); `None` for passthrough packages.
    pub fn execution(&self) -> Option<&str> {
        self.release
            .as_ref()
            .map(|release| release.execution.as_str())
            .or_else(|| self.port.as_ref().map(|port| port.execution.as_str()))
    }
    pub fn from_value(value: serde_json::Value) -> Result<Self> {
        reject_authored_claims(&value)?;
        // Before UNRESOLVED: callers that tolerate UNRESOLVED and then deserialize
        // directly (CLI preview) must still see a v1 manifest with v2 fields refused.
        v2::raw(&value)?;
        strings_resolved(&value)?;
        let mut package: Self = serde_json::from_value(value)?;
        package.native_executables();
        package.validate()?;
        Ok(package)
    }
    /// Port manifests name build outputs and role executables with the Windows
    /// `.exe`; elsewhere the same output has no suffix (docs/design/macos.md). A no-op
    /// on Windows.
    fn native_executables(&mut self) {
        let Some(port) = self.port.as_mut() else {
            return;
        };
        let native = |path: &mut String| {
            if let Some(stem) = path.strip_suffix(".exe") {
                *path = format!("{stem}{}", std::env::consts::EXE_SUFFIX);
            }
        };
        port.runtime
            .build
            .outputs
            .iter_mut()
            .for_each(|output| native(&mut output.path));
        port.roles
            .iter_mut()
            .for_each(|role| native(&mut role.exe.path));
    }
    pub fn validate(&self) -> Result<()> {
        let value = serde_json::to_value(self)?;
        reject_authored_claims(&value)?;
        strings_resolved(&value)?;
        if !matches!(self.schema_version, SCHEMA_V1 | SCHEMA_V2)
            || self.version.is_empty()
            || self.creator.is_empty()
            || self.license.is_empty()
        {
            return Err(Error::new(
                "INVALID_MANIFEST",
                "Missing identity or unsupported schema version",
            ));
        }
        v2::header(self, &value)?;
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
            // v2 only (header refuses `release` in v1): the port model's pinned-release shape.
            Kind::Port if self.release.is_some() => v2::release(self)?,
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
                if let Some(tag) = &spec.runtime.tag {
                    validate_source_tag(tag)?;
                    if spec.execution != "local-dev" {
                        return Err(Error::new(
                            "INVALID_SOURCE_TAG",
                            "A source tag is only allowed for a local-dev port",
                        ));
                    }
                }
                for value in &spec.runtime.build.args {
                    templates(value, ArgContext::Build)?;
                }
                let mut outputs = BTreeSet::new();
                for output in &spec.runtime.build.outputs {
                    root_path(output)?;
                    if output.root != "runtime" || !outputs.insert(output.path.as_str()) {
                        return Err(Error::new(
                            "PATH_ESCAPE",
                            "Build outputs must be distinct paths in the runtime root",
                        ));
                    }
                }
                if spec.content_modes.is_empty() || spec.roles.is_empty() {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Port needs content modes and process roles",
                    ));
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
                    // A prepared root is recognised by its marker and receipt (SD1).
                    if mode.id == PREPARED_ROOT_MODE
                        && ![PREPARED_MARKER, PREPARED_RECEIPT].iter().all(|name| {
                            mode.inputs
                                .iter()
                                .any(|input| input.root == "assets" && input.path == *name)
                        })
                    {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            format!(
                                "{PREPARED_ROOT_MODE} needs the assets inputs {PREPARED_MARKER} and {PREPARED_RECEIPT}"
                            ),
                        ));
                    }
                }
                let mut roles = BTreeSet::new();
                for role in &spec.roles {
                    identifier(&role.id)?;
                    if !PORT_ROLE_IDS.contains(&role.id.as_str()) {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            format!("Unknown port role id {:?}", role.id),
                        ));
                    }
                    // Client seats are `a` and `b`; every other role runs once.
                    let limit = if role.id == SLOT_ROLE { MAX_SLOTS } else { 1 };
                    if !roles.insert(role.id.as_str()) || role.count == 0 || role.count > limit {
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
                    if !outputs.contains(role.exe.path.as_str()) {
                        return Err(Error::new(
                            "PATH_ESCAPE",
                            "Port executable must be a declared build output",
                        ));
                    }
                    role_args(&role.id, &role.args)?;
                    for (mode, args) in &role.args_by_content_mode {
                        identifier(mode)?;
                        if !modes.contains(mode.as_str()) {
                            return Err(Error::new(
                                "INVALID_MANIFEST",
                                "Role references an unknown content mode",
                            ));
                        }
                        role_args(&role.id, args)?;
                    }
                }
                let mut generated = BTreeSet::new();
                // A role reads or writes at most one file of each schema, so a session
                // finds "the readiness file of this role" without guessing.
                let mut per_role = BTreeSet::new();
                for file in &spec.generated_files {
                    identifier(&file.id)?;
                    if !generated.insert(file.id.as_str()) {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Duplicate generated-file id",
                        ));
                    }
                    // Readiness, identity and connected markers are produced by one role
                    // and read only by nosblox; launch and userinfo files are written by
                    // nosblox for roles to read.
                    let written_by_launcher = generated_shape(file)?;
                    let shape = if written_by_launcher {
                        file.producer == "launcher"
                            && !file.consumers.is_empty()
                            && file.consumers.iter().all(|c| roles.contains(c.as_str()))
                    } else {
                        roles.contains(file.producer.as_str()) && file.consumers == ["launcher"]
                    };
                    let producer_declares = file.producer == "launcher"
                        || spec.roles.iter().any(|role| {
                            role.id == file.producer && role.produces.contains(&file.id)
                        });
                    let consumers_declare = file.consumers.iter().all(|consumer| {
                        consumer == "launcher"
                            || spec.roles.iter().any(|role| {
                                &role.id == consumer && role.consumes.contains(&file.id)
                            })
                    });
                    if !shape || !producer_declares || !consumers_declare {
                        return Err(Error::new(
                            "INVALID_MANIFEST",
                            "Invalid generated-file contract",
                        ));
                    }
                    // Each role that touches the file names it as a session argument.
                    let argument = format!("{{session_dir}}/{}", file.path);
                    for role_id in std::iter::once(&file.producer).chain(&file.consumers) {
                        let Some(role) = spec.roles.iter().find(|role| &role.id == role_id) else {
                            continue;
                        };
                        if !role.args.contains(&argument)
                            || (file.path.contains(SLOT_PLACEHOLDER) && role.id != SLOT_ROLE)
                            || !per_role.insert((role.id.as_str(), file.schema.as_str()))
                        {
                            return Err(Error::new(
                                "INVALID_MANIFEST",
                                format!(
                                    "Role {:?} must pass {argument} once per schema; {{slot}} files belong to {SLOT_ROLE}",
                                    role.id
                                ),
                            ));
                        }
                    }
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
        // macos.md MP6: BO2Rust main with mac-native and mac-audio (after JF0's launcher-join and P1/P2).
        assert_eq!(runtime.rev, "5211c776e89616b8694ce2e3301f390d29bb899d");
        assert!(port.provenance.iter().any(|p| p.commit == runtime.rev
            && p.source_repo == runtime.git
            && p.checked_on == "2026-10-26"));
        // Earlier observations, including Emma's slice 1 pin (E2) and the JF0 pin, stay on record.
        for commit in [
            "9efac0eb75c7b02ce249cb9d2d39b895bab581a6",
            "26e88487dbca1979eca1ad046da839a07d8988ef",
            "d60deaa72f726455a36a8a252240f328b820aef7",
        ] {
            assert!(port.provenance.iter().any(|p| p.commit == commit));
        }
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
        package.validate().unwrap();
        // P4.2: generated-file fields are a closed mapping, so arbitrary objects are refused.
        package.port.as_mut().unwrap().generated_files[0].fields = serde_json::json!({"options": [{"label": "safe", "enabled": true}], "nested": {"values": [1, null]}});
        assert_eq!(package.validate().unwrap_err().code, "INVALID_MANIFEST");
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
        assert_eq!(
            port.roles
                .iter()
                .map(|role| role.id.as_str())
                .collect::<Vec<_>>(),
            PORT_ROLE_IDS
        );
        assert_eq!(port.content_modes.len(), 1);
        assert_eq!(port.generated_files.len(), 9);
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
    /// Index of a role in the shipped manifest.
    fn at(id: &str) -> usize {
        PORT_ROLE_IDS.iter().position(|role| *role == id).unwrap()
    }
    fn args(port: &Port, id: &str) -> Vec<String> {
        port.roles[at(id)].args.clone()
    }
    #[test]
    fn bo2rust_prepared_root_matches_the_slice_2_launch_contract() {
        let port = Package::from_value(port_manifest()).unwrap().port.unwrap();
        let mode = &port.content_modes[0];
        assert_eq!(mode.id, PREPARED_ROOT_MODE);
        assert_eq!(
            mode.verify_files,
            ["zone/all/common_mp.ff", "zone/all/mp_raid.ff"]
        );
        assert_eq!(
            mode.inputs
                .iter()
                .map(|input| (input.root.as_str(), input.path.as_str()))
                .collect::<Vec<_>>(),
            [("assets", PREPARED_MARKER), ("assets", PREPARED_RECEIPT)]
        );
        let build = &port.runtime.build;
        assert!(build.args.windows(2).any(|w| w == ["-p", "t6-prepare"]));
        assert_eq!(
            build.outputs.last().unwrap().path,
            format!("release/t6-prepare{}", std::env::consts::EXE_SUFFIX)
        );
        // ports-m4.md JF0 role table, exactly.
        let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let s = "{session_dir}";
        let table = [
            (
                "prepare-verify",
                "t6-prepare",
                "verify --out {assets_dir} --bo2-root {game_dir}".to_owned(),
            ),
            (
                "protocol-probe",
                "t6-client",
                "--protocol-version".to_owned(),
            ),
            (
                "server",
                "t6-session",
                format!(
                    "server {{world}} --wait-clients 2 --ready {s}/server-ready.json --shutdown {s}/shutdown.json --shutdown-token {{shutdown_token}}"
                ),
            ),
            (
                "client",
                "t6-client",
                format!(
                    "--launch {s}/client-launch.json --userinfo-file {s}/client-{{slot}}-userinfo.json --connected {s}/client-{{slot}}-connected.json"
                ),
            ),
            (
                "server-lobby-host",
                "t6-session",
                format!(
                    "server {{world}} --wait-clients 0 --lobby tdm --lobby-host-token-file {s}/lobby-host.token --join-token-file {s}/join-code.token --bind {{bind}} --ready {s}/server-ready.json --shutdown {s}/shutdown.json --shutdown-token {{shutdown_token}}"
                ),
            ),
            (
                "client-lobby-host",
                "t6-client",
                format!(
                    "--launch {s}/client-launch.json --userinfo-file {s}/client-a-userinfo.json --connected {s}/client-a-connected.json --frontend --join-code-file {s}/join-code.token --lobby-host-token-file {s}/lobby-host.token"
                ),
            ),
            (
                "server-identity-only",
                "t6-session",
                format!("server {{world}} --identity-only true --ready {s}/identity.json"),
            ),
            (
                "client-joiner",
                "t6-client",
                format!(
                    "--launch {s}/client-launch.json --userinfo-file {s}/client-a-userinfo.json --frontend --join-only --join-code-file {s}/join-code.token --join-on-start --connected {s}/client-join-connected.json"
                ),
            ),
        ];
        for (id, exe, expected) in table {
            let role = &port.roles[at(id)];
            assert_eq!(
                role.exe.path,
                format!("release/{exe}{}", std::env::consts::EXE_SUFFIX),
                "{id}"
            );
            assert_eq!(role.args, words(&expected), "{id}");
            assert!(role.args_by_content_mode.is_empty(), "{id}");
            assert_eq!(role.count, if id == SLOT_ROLE { 2 } else { 1 }, "{id}");
        }
    }
    #[test]
    fn port_escape_and_missing_generated_references_are_rejected() {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        value["port"]["roles"][at("prepare-verify")]["args"][2] = "{assets_dir}/../outside".into();
        assert!(Package::from_value(value).is_err());
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        value["port"]["roles"][at("client")]["consumes"][0] = "missing-file".into();
        assert!(Package::from_value(value).is_err());
    }
    fn refused(edit: impl FnOnce(&mut serde_json::Value)) -> &'static str {
        refusal(edit).code
    }
    fn refusal(edit: impl FnOnce(&mut serde_json::Value)) -> Error {
        let mut value = port_manifest();
        edit(&mut value);
        Package::from_value(value).unwrap_err()
    }
    fn accepted(edit: impl FnOnce(&mut serde_json::Value)) {
        let mut value = port_manifest();
        edit(&mut value);
        Package::from_value(value).unwrap();
    }
    #[test]
    fn servers_pass_the_pinned_shutdown_file_and_per_session_token() {
        let port = Package::from_value(port_manifest()).unwrap().port.unwrap();
        for id in ["server", "server-lobby-host"] {
            assert!(args(&port, id).windows(4).any(|w| w
                == [
                    "--shutdown",
                    "{session_dir}/shutdown.json",
                    "--shutdown-token",
                    "{shutdown_token}"
                ]));
        }
    }
    #[test]
    fn placeholders_are_a_closed_vocabulary() {
        let server = at("server");
        for arg in [
            "{source_dir}/x",
            "{home}",
            "{GAME_DIR}",
            "{game_dir",
            "x{game_dir}",
            "--root={game_dir}",
            "{game_dir}{assets_dir}",
            "{game_dir}/{assets_dir}",
            "{game_dir}x",
            "{game_dir}/../x",
            "{game_dir}/a/../../x",
            "{game_dir}/C:/x",
            "{shutdown_token}x",
            "x{shutdown_token}",
            "{collision_source_sha256}",
            "}",
            "/abs",
            "C:/abs",
            "a\\b",
        ] {
            let code = refused(|value| value["port"]["roles"][server]["args"][2] = arg.into());
            assert!(matches!(code, "PATH_ESCAPE" | "INVALID_MANIFEST"), "{arg}");
        }
        for arg in [
            "{game_dir}",
            "{save_dir}/x.json",
            "{runtime_dir}/release",
            "plain-text",
        ] {
            accepted(|value| value["port"]["roles"][at("protocol-probe")]["args"][0] = arg.into());
        }
    }
    /// JA1: role-only placeholders and the closed role set.
    #[test]
    fn world_bind_and_slot_are_refused_outside_their_roles() {
        let (server, client, lobby) = (at("server"), at("client"), at("server-lobby-host"));
        type Edit = Box<dyn FnOnce(&mut serde_json::Value)>;
        let cases: Vec<(&str, Edit)> = vec![
            (
                "unknown role id",
                Box::new(|v| v["port"]["roles"][at("protocol-probe")]["id"] = "probe".into()),
            ),
            (
                "launcher as a role",
                Box::new(|v| v["port"]["roles"][at("protocol-probe")]["id"] = "launcher".into()),
            ),
            (
                "{world} inside an argument",
                Box::new(move |v| v["port"]["roles"][server]["args"][1] = "x{world}".into()),
            ),
            (
                "{world} with a tail",
                Box::new(move |v| v["port"]["roles"][server]["args"][1] = "{world}/x".into()),
            ),
            (
                "{world} twice",
                Box::new(move |v| {
                    v["port"]["roles"][server]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{world}".into())
                }),
            ),
            (
                "{world} on a client",
                Box::new(move |v| {
                    v["port"]["roles"][client]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{world}".into())
                }),
            ),
            (
                "a server without {world}",
                Box::new(move |v| v["port"]["roles"][server]["args"][1] = "--quiet".into()),
            ),
            (
                "{bind} on another role",
                Box::new(move |v| {
                    v["port"]["roles"][server]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{bind}".into())
                }),
            ),
            (
                "{bind} with a tail",
                Box::new(move |v| {
                    let args = v["port"]["roles"][lobby]["args"].as_array_mut().unwrap();
                    let at = args.iter().position(|a| a == "{bind}").unwrap();
                    args[at] = "{bind}:0".into();
                }),
            ),
            (
                "{slot} alone",
                Box::new(move |v| {
                    v["port"]["roles"][client]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{slot}".into())
                }),
            ),
            (
                "{slot} outside a session tail",
                Box::new(move |v| {
                    v["port"]["roles"][client]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{assets_dir}/client-{slot}.json".into())
                }),
            ),
            (
                "{slot} in a session subfolder",
                Box::new(move |v| {
                    v["port"]["roles"][client]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{session_dir}/seat/{slot}.json".into())
                }),
            ),
            (
                "{slot} on another role",
                Box::new(move |v| {
                    v["port"]["roles"][server]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("{session_dir}/x-{slot}.json".into())
                }),
            ),
            (
                "{slot} inside a value",
                Box::new(move |v| {
                    v["port"]["roles"][client]["args"]
                        .as_array_mut()
                        .unwrap()
                        .push("seat-{slot}".into())
                }),
            ),
            (
                "three client seats",
                Box::new(move |v| v["port"]["roles"][client]["count"] = 3.into()),
            ),
            (
                "two servers",
                Box::new(move |v| v["port"]["roles"][server]["count"] = 2.into()),
            ),
            (
                "an unknown schema",
                Box::new(|v| {
                    v["port"]["generated_files"][3]["schema"] = "t6-session/identity-v2".into()
                }),
            ),
            (
                "the receipt as a session file",
                Box::new(|v| v["port"]["generated_files"][3]["schema"] = PREPARED_SCHEMA.into()),
            ),
            (
                "prepared-root without its receipt",
                Box::new(|v| {
                    v["port"]["content_modes"][0]["inputs"]
                        .as_array_mut()
                        .unwrap()
                        .pop();
                }),
            ),
            (
                "a {slot} file of another role",
                Box::new(|v| {
                    v["port"]["generated_files"][7]["path"] = "client-{slot}-connected.json".into()
                }),
            ),
            (
                "a file its role does not name",
                Box::new(|v| v["port"]["generated_files"][3]["path"] = "other.json".into()),
            ),
            (
                "a file in a subfolder",
                Box::new(|v| v["port"]["generated_files"][3]["path"] = "sub/identity.json".into()),
            ),
            (
                "two readiness files for one role",
                Box::new(move |v| {
                    v["port"]["generated_files"][2]["producer"] = "server".into();
                    v["port"]["roles"][server]["produces"]
                        .as_array_mut()
                        .unwrap()
                        .push("lobby-readiness".into());
                }),
            ),
        ];
        for (what, edit) in cases {
            let code = refused(edit);
            assert!(
                matches!(code, "INVALID_MANIFEST" | "PATH_ESCAPE"),
                "{what}: {code}"
            );
        }
        // The shipped placeholders in their own roles are accepted.
        accepted(|_| {});
        accepted(move |v| v["port"]["roles"][client]["count"] = 1.into());
        accepted(move |v| {
            v["port"]["roles"][client]["args"]
                .as_array_mut()
                .unwrap()
                .push("{session_dir}/client-{slot}-extra.json".into())
        });
    }
    #[test]
    fn build_arguments_may_use_only_the_runtime_root() {
        for arg in [
            "{game_dir}",
            "{session_dir}/x",
            "{shutdown_token}",
            "{world}",
            "{bind}",
            "{slot}",
        ] {
            let code = refused(|value| value["port"]["runtime"]["build"]["args"][4] = arg.into());
            assert!(matches!(code, "PATH_ESCAPE" | "INVALID_MANIFEST"), "{arg}");
        }
    }
    #[test]
    fn shutdown_token_is_passed_at_most_once_per_role() {
        let code = refused(|value| {
            let args = value["port"]["roles"][at("server")]["args"]
                .as_array_mut()
                .unwrap();
            args.push("--again".into());
            args.push("{shutdown_token}".into());
        });
        assert_eq!(code, "INVALID_MANIFEST");
    }
    #[test]
    fn role_executables_must_be_declared_build_outputs() {
        assert_eq!(
            refused(|value| value["port"]["roles"][1]["exe"]["path"] = "release/other.exe".into()),
            "PATH_ESCAPE"
        );
        assert_eq!(
            refused(|value| value["port"]["roles"][0]["exe"]["root"] = "assets".into()),
            "PATH_ESCAPE"
        );
        assert_eq!(
            refused(|value| value["port"]["roles"][0]["exe"]["path"] = "../t6-session.exe".into()),
            "PATH_ESCAPE"
        );
        assert_eq!(
            refused(
                |value| value["port"]["runtime"]["build"]["outputs"][1]["root"] = "game".into()
            ),
            "PATH_ESCAPE"
        );
    }
    #[test]
    fn role_counts_are_bounded() {
        for count in [0, 3, 5, 100] {
            assert_eq!(
                refused(|value| value["port"]["roles"][at("client")]["count"] = count.into()),
                "INVALID_MANIFEST",
                "client {count}"
            );
        }
        for count in [1, 2] {
            accepted(|value| value["port"]["roles"][at("client")]["count"] = count.into());
        }
        for id in PORT_ROLE_IDS.iter().filter(|id| **id != SLOT_ROLE) {
            assert_eq!(
                refused(|value| value["port"]["roles"][at(id)]["count"] = 2.into()),
                "INVALID_MANIFEST",
                "{id}"
            );
        }
    }
    #[test]
    fn generated_file_schemas_and_mappings_are_closed() {
        // Refused by the closed schema set itself, on a role-produced and on a
        // launcher-written file, not by a later contract check.
        for at in [0, 1] {
            for schema in ["t6-session/ready-v2", "t6-session/shutdown-v1", "", "other"] {
                let error =
                    refusal(|value| value["port"]["generated_files"][at]["schema"] = schema.into());
                assert_eq!(error.code, "INVALID_MANIFEST", "{schema}");
                assert!(
                    error.message.contains("Unknown generated-file schema"),
                    "{schema}: {}",
                    error.message
                );
            }
        }
        // Readiness: produced by its role, read only by nosblox.
        assert_eq!(
            refused(|value| value["port"]["generated_files"][0]["producer"] = "launcher".into()),
            "INVALID_MANIFEST"
        );
        assert_eq!(
            refused(|value| value["port"]["generated_files"][0]["consumers"] =
                serde_json::json!(["client"])),
            "INVALID_MANIFEST"
        );
        // The launch configuration as readiness: nosblox writes it, so it cannot be ready-v1.
        assert_eq!(
            refused(|value| value["port"]["generated_files"][1]["schema"] = READY_SCHEMA.into()),
            "INVALID_MANIFEST"
        );
        // Launch configuration: written by nosblox, every member one known source.
        let fields = "/port/generated_files/1/fields";
        for (key, replacement) in [
            ("server", serde_json::json!("readiness.address")),
            ("server", serde_json::json!("127.0.0.1:1")),
            ("scene_sha256", serde_json::json!("baseline.world_sha256")),
            ("secondary", serde_json::json!("receipt.client_launch")),
            ("tick_duration_us", serde_json::json!(20000)),
            ("schema", serde_json::json!("t6-mp-client-launch/v2")),
            (
                "render_scene_path",
                serde_json::json!("{assets_dir}/scene.json"),
            ),
            (
                "prepared_assets",
                serde_json::json!("baseline.prepared_assets"),
            ),
            ("weapon", serde_json::json!("receipt.client_launch")),
            ("map", serde_json::json!("receipt.client_launch")),
            ("command", serde_json::json!("x")),
        ] {
            let code = refused(|value| {
                value
                    .pointer_mut(fields)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .insert(key.into(), replacement.clone());
            });
            assert_eq!(code, "INVALID_MANIFEST", "{key} {replacement}");
        }
        for key in ["profile_sha256", "secondary", "prepared_assets", "server"] {
            assert_eq!(
                refused(|value| {
                    value["port"]["generated_files"][1]["fields"]
                        .as_object_mut()
                        .unwrap()
                        .remove(key);
                }),
                "INVALID_MANIFEST",
                "{key}"
            );
        }
        assert_eq!(
            refused(|value| value["port"]["generated_files"][0]["fields"]["extra"] = "x".into()),
            "INVALID_MANIFEST"
        );
        assert_eq!(
            refused(|value| value["port"]["generated_files"][1]["producer"] = "server".into()),
            "INVALID_MANIFEST"
        );
        // Userinfo: written by nosblox with its own schema member.
        assert_eq!(
            refused(
                |value| value["port"]["generated_files"][4]["fields"]["schema"] =
                    "t6-userinfo/v2".into()
            ),
            "INVALID_MANIFEST"
        );
        assert_eq!(
            refused(|value| value["port"]["generated_files"][4]["producer"] = "client".into()),
            "INVALID_MANIFEST"
        );
        // Identity and connected markers are read by nosblox only.
        for index in [3, 6] {
            assert_eq!(
                refused(
                    |value| value["port"]["generated_files"][index]["consumers"] =
                        serde_json::json!(["launcher", "client"])
                ),
                "INVALID_MANIFEST",
                "{index}"
            );
        }
    }
}
