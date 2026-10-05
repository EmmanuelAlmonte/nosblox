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
    pub source_url: String,
    pub checked_on: String,
    pub note: String,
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
        strings_resolved(&value)?;
        let package: Self = serde_json::from_value(value)?;
        package.validate()?;
        Ok(package)
    }
    pub fn validate(&self) -> Result<()> {
        strings_resolved(&serde_json::to_value(self)?)?;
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
                if spec.execution != "validate-only"
                    || spec.contract != "none"
                    || spec.runtime.kind != "source"
                    || spec.runtime.build.tool != "cargo"
                    || spec.runtime.rev.len() != 40
                    || !spec.runtime.rev.bytes().all(|b| b.is_ascii_hexdigit())
                    || !spec.runtime.git.starts_with("https://")
                {
                    return Err(Error::new(
                        "INVALID_MANIFEST",
                        "Invalid source-build or validation-only port contract",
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
        let policy = &self.game(id)?.policy;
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
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
        for artifact in value["artifacts"].as_array_mut().unwrap() {
            if artifact["filename"] == "UNRESOLVED" {
                artifact["filename"] = "synthetic.7z".into();
                artifact["size"] = 1.into();
                artifact["sha256"] = "0".repeat(64).into();
            }
        }
        value
    }
    #[test]
    fn unresolved_manual_packages_cannot_validate() {
        let value = serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
        assert_eq!(Package::from_value(value).unwrap_err().code, "UNRESOLVED");
    }
    #[test]
    fn both_execution_kinds_validate_after_resolved_fixture_pins() {
        Package::from_value(fixture_manifest()).unwrap();
        let port = serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        Package::from_value(port).unwrap();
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
        assert_eq!(port.execution, "validate-only");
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
