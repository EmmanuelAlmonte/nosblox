//! P4.5 supervised multi-role port sessions (docs/design/ports-m4.md, slice 1:
//! BO2Rust `owned-fastfiles` on loopback).
//!
//! A session has three parts:
//! - `plan_launch` checks everything before anything starts (runtime outputs on
//!   disk, native approval, blocklist, assets and their binding, content files)
//!   and builds the exact processes, arguments and files. It writes nothing.
//! - `start` creates the session folder, writes `plan.json`, starts a separate
//!   session host process (through the caller) and returns once the host reports
//!   the server ready and every client started. The CLI may then exit.
//! - `host_session` runs in that host. It owns one named Job Object, starts the
//!   server, reads its readiness file, writes the client launch file, starts the
//!   clients and records every exit until the Job is empty.
//!
//! `stop` (any later process) writes the port's own shutdown file with the
//! per-session token, waits a bounded time, then ends the Job Object.
//!
//! The port owns simulation and networking; nosblox only starts and stops
//! processes and reads or writes the declared files. The Job has no
//! kill-on-close limit, so neither CLI exit nor host exit kills the session.

use crate::{
    Error, Result,
    catalog::{self, GeneratedFile, Package, Port, Role},
    trust::{NativeArtifact, TrustStore},
    util,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const RUNTIME_SCHEMA: &str = "nosblox-port-runtime/v1";
pub const PLAN_SCHEMA: &str = "nosblox-port-session-plan/v1";
pub const STATE_SCHEMA: &str = "nosblox-port-session-state/v1";
pub const POINTER_SCHEMA: &str = "nosblox-port-current-session/v1";
/// BO2Rust `t6-session` shutdown request (main.rs:1366-1390 at 26e88487).
pub const SHUTDOWN_SCHEMA: &str = "t6-session/shutdown-v1";
/// Slice 1 supports only this content mode (ports-m4.md E4).
pub const CONTENT_MODE: &str = "owned-fastfiles";
/// `world.world_kind` the server reports for direct FastFile collision (G9).
pub const OWNED_FASTFILE_WORLD: &str = "owned_fastfile_clipmap";
pub const MAX_READY_BYTES: u64 = 64 * 1024;
/// Same bounds `t6-client` applies to these files (launch.rs at 26e88487).
pub const MAX_PROFILE_BYTES: u64 = 1024 * 1024;
pub const MAX_TRANSFORM_BYTES: u64 = 64 * 1024;
pub const MIN_TICK_DURATION_US: u32 = 1_000;
pub const MAX_TICK_DURATION_US: u32 = 1_000_000;
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(180);
pub const DEFAULT_STOP_GRACE: Duration = Duration::from_secs(15);
/// Exit code given to processes still running when nosblox ends the Job.
pub const TERMINATED_EXIT_CODE: u32 = 1;
pub const OWNERSHIP: &str =
    "server and clients started by nosblox, and their Job-inherited descendants; nothing else";
/// How long `start` waits for the host beyond the readiness bound.
const HOST_MARGIN: Duration = Duration::from_secs(60);
/// How long the host and `stop` wait for a terminated Job to empty.
const TERMINATE_WAIT: Duration = Duration::from_secs(10);
const MAX_STATE_BYTES: u64 = 1024 * 1024;
const POLL: Duration = Duration::from_millis(50);
/// Written by `stop` just before it ends the Job Object.
const JOB_ENDED_MARKER: &str = "job-ended";

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub ready: Duration,
    pub stop_grace: Duration,
}
impl Default for Timeouts {
    fn default() -> Self {
        Self {
            ready: DEFAULT_READY_TIMEOUT,
            stop_grace: DEFAULT_STOP_GRACE,
        }
    }
}

/// `D/ports/<package>/…` from the slice 1 contract.
#[derive(Clone, Debug)]
pub struct Layout {
    pub data_dir: PathBuf,
    pub package: String,
}
impl Layout {
    pub fn new(data_dir: &Path, package: &str) -> Result<Self> {
        if !data_dir.is_absolute()
            || data_dir
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(Error::new(
                "DATA_DIR",
                "Data directory must be absolute without traversal",
            ));
        }
        if package.is_empty()
            || package.len() > 80
            || !package
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(Error::new("INVALID_MANIFEST", "Invalid package id"));
        }
        Ok(Self {
            data_dir: data_dir.to_owned(),
            package: package.to_owned(),
        })
    }
    fn rel(&self, tail: &str) -> String {
        format!("ports/{}/{tail}", self.package)
    }
    pub fn runtime_dir(&self, rev: &str) -> PathBuf {
        self.data_dir.join(self.rel(&format!("runtime/{rev}")))
    }
    pub fn assets_dir(&self) -> PathBuf {
        self.data_dir.join(self.rel("assets"))
    }
    pub fn saves_dir(&self) -> PathBuf {
        self.data_dir.join(self.rel("saves"))
    }
    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir.join(self.rel("sessions"))
    }
    fn pointer(&self) -> PathBuf {
        self.data_dir.join(self.rel("current-session.json"))
    }
    /// Existing declared path, with every component checked for links.
    fn existing(&self, tail: &str) -> Result<PathBuf> {
        util::safe_join(&self.data_dir, &self.rel(tail))
    }
}

// ---------------------------------------------------------------------------
// runtime.json (written by `prepare`, session A) and native approval

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOutput {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeRecord {
    pub schema: String,
    pub package: String,
    pub rev: String,
    pub outputs: Vec<RuntimeOutput>,
}

fn port_of(package: &Package) -> Result<&Port> {
    let port = package.port.as_ref().ok_or_else(|| {
        Error::new(
            "PORT_NOT_EXECUTABLE",
            format!("{} is not a port", package.id),
        )
    })?;
    if port.execution != "local-dev" {
        return Err(Error::new(
            "PORT_NOT_EXECUTABLE",
            format!(
                "{} is validate-only; only `execution: local-dev` ports may run (ports-m4.md)",
                package.id
            ),
        ));
    }
    Ok(port)
}

pub fn read_runtime(layout: &Layout, port: &Port) -> Result<RuntimeRecord> {
    let rev = &port.runtime.rev;
    let path = layout.runtime_dir(rev).join("runtime.json");
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::new(
                "RUNTIME_MISSING",
                format!(
                    "No runtime is built for {} at {rev}. Run `nosblox prepare {}` first.",
                    layout.package, layout.package
                ),
            ));
        }
        Err(error) => return Err(error.into()),
    }
    let path = layout.existing(&format!("runtime/{rev}/runtime.json"))?;
    let bytes = read_bounded(&path, MAX_STATE_BYTES, "RUNTIME_INVALID")?;
    let record: RuntimeRecord = serde_json::from_slice(&bytes)
        .map_err(|error| Error::new("RUNTIME_INVALID", format!("runtime.json: {error}")))?;
    let declared: BTreeSet<&str> = port
        .runtime
        .build
        .outputs
        .iter()
        .map(|output| output.path.as_str())
        .collect();
    let recorded: BTreeSet<&str> = record
        .outputs
        .iter()
        .map(|output| output.path.as_str())
        .collect();
    if record.schema != RUNTIME_SCHEMA
        || record.package != layout.package
        || record.rev != *rev
        || recorded.len() != record.outputs.len()
        || recorded != declared
        || record
            .outputs
            .iter()
            .any(|output| output.size == 0 || !util::valid_hash(&output.sha256))
    {
        return Err(Error::new(
            "RUNTIME_INVALID",
            format!(
                "runtime.json does not describe exactly this manifest's build outputs at {rev}; rebuild with `nosblox prepare {}`",
                layout.package
            ),
        ));
    }
    Ok(record)
}

/// The bytes on disk must still match runtime.json.
fn verify_outputs(layout: &Layout, record: &RuntimeRecord) -> Result<PathBuf> {
    let dir = layout.existing(&format!("runtime/{}", record.rev))?;
    for output in &record.outputs {
        let path = util::safe_join(&dir, &output.path)?;
        let current = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                format!(
                    "{} bytes, sha256 {}",
                    metadata.len(),
                    util::sha256_file(&path)?
                )
            }
            Ok(_) => "not a regular file".to_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing".to_owned(),
            Err(error) => return Err(error.into()),
        };
        let recorded = format!("{} bytes, sha256 {}", output.size, output.sha256);
        if current != recorded {
            return Err(Error::new(
                "RUNTIME_CHANGED",
                format!(
                    "{} changed since it was built: recorded {recorded}; now {current}. Rebuild and approve again with `nosblox prepare {}`.",
                    output.path, layout.package
                ),
            ));
        }
    }
    Ok(dir)
}

/// Approval evidence for one build output; approvals match on size and SHA-256.
pub fn output_artifact(port: &Port, output: &RuntimeOutput) -> NativeArtifact {
    NativeArtifact {
        name: output
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&output.path)
            .to_owned(),
        size: output.size,
        sha256: output.sha256.clone(),
        source: format!("{}#{}", port.runtime.git, port.runtime.rev),
    }
}

fn check_approved(data_dir: &Path, artifacts: &[NativeArtifact]) -> Result<()> {
    // Revocation is checked for every hash before approvals (trust.rs).
    let missing = TrustStore::new(data_dir)?.missing_approvals(artifacts)?;
    if !missing.is_empty() {
        let listed: Vec<_> = missing
            .iter()
            .map(|artifact| {
                format!(
                    "{} ({} bytes, sha256 {})",
                    artifact.name, artifact.size, artifact.sha256
                )
            })
            .collect();
        return Err(Error::new(
            "NATIVE_APPROVAL_REQUIRED",
            format!(
                "Not approved: {}. Approve with `nosblox prepare --approve-native`; approval is consent, not a safety claim.",
                listed.join("; ")
            ),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Assets (G9): profile.json must bind transform.json by SHA-256

#[derive(Clone, Debug)]
struct Assets {
    dir: PathBuf,
    profile_sha256: String,
    transform_sha256: String,
}

fn check_assets(layout: &Layout) -> Result<Assets> {
    let mut missing = vec![];
    for name in ["profile.json", "transform.json"] {
        if !layout.assets_dir().join(name).is_file() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        return Err(Error::new(
            "ASSETS_MISSING",
            format!(
                "Missing {} in {}. Copy your BO2Rust profile.json and transform.json there.",
                missing.join(" and "),
                layout.assets_dir().display()
            ),
        ));
    }
    let dir = layout.existing("assets")?;
    let profile = read_bounded(
        &util::safe_join(&dir, "profile.json")?,
        MAX_PROFILE_BYTES,
        "ASSETS_INVALID",
    )?;
    let transform = read_bounded(
        &util::safe_join(&dir, "transform.json")?,
        MAX_TRANSFORM_BYTES,
        "ASSETS_INVALID",
    )?;
    let document: serde_json::Value = serde_json::from_slice(&profile)
        .map_err(|error| Error::new("ASSETS_INVALID", format!("profile.json: {error}")))?;
    let transform_sha256 = util::sha256(&transform);
    match document
        .get("coordinate_transform_sha256")
        .and_then(|value| value.as_str())
    {
        Some(bound) if bound == transform_sha256 => {}
        Some(bound) => {
            return Err(Error::new(
                "ASSETS_UNBOUND",
                format!(
                    "profile.json binds transform SHA-256 {bound}, but transform.json is {transform_sha256}. Copy the matching pair."
                ),
            ));
        }
        None => {
            return Err(Error::new(
                "ASSETS_UNBOUND",
                "profile.json has no coordinate_transform_sha256",
            ));
        }
    }
    Ok(Assets {
        dir,
        profile_sha256: util::sha256(&profile),
        transform_sha256,
    })
}

fn read_bounded(path: &Path, max: u64, code: &'static str) -> Result<Vec<u8>> {
    util::reject_link(path).map_err(|error| Error::new(code, error.message))?;
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > max {
        return Err(Error::new(
            code,
            format!(
                "{} is not a regular file of at most {max} bytes",
                path.display()
            ),
        ));
    }
    let mut bytes = vec![];
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::new(
            code,
            format!("{} grew past {max} bytes", path.display()),
        ));
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Content (P4.1 minimum): every verify_files path inside the game folder

fn content_missing(game_dir: &Path, verify: &[String]) -> Result<Vec<String>> {
    let mut missing = vec![];
    for rel in verify {
        let path = util::safe_join(game_dir, rel)?;
        if !path.is_file() {
            missing.push(rel.clone());
        }
    }
    Ok(missing)
}

fn checked_game_dir(game_dir: Option<&Path>) -> Result<PathBuf> {
    let Some(game_dir) = game_dir else {
        return Err(Error::new(
            "GAME_MISSING",
            "No Black Ops 2 folder. Pass --game-dir with your Steam Black Ops 2 folder.",
        ));
    };
    if !game_dir.is_absolute() || !game_dir.is_dir() {
        return Err(Error::new(
            "GAME_MISSING",
            format!("{} is not an absolute folder", game_dir.display()),
        ));
    }
    for ancestor in game_dir.ancestors() {
        util::reject_link(ancestor)?;
    }
    Ok(game_dir.canonicalize()?)
}

fn child_path(path: &Path) -> Result<PathBuf> {
    let canonical = path.canonicalize()?;
    #[cfg(windows)]
    {
        util::ordinary_child_path(&canonical)
    }
    #[cfg(not(windows))]
    {
        Ok(canonical)
    }
}

// ---------------------------------------------------------------------------
// port-status

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentStatus {
    pub game_dir: Option<PathBuf>,
    pub missing: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub rev: String,
    pub built: bool,
    pub approved: bool,
    pub outputs: Vec<RuntimeOutput>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetStatus {
    pub profile: bool,
    pub transform: bool,
    pub bound: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPresence {
    pub running: bool,
    pub id: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortStatus {
    pub package: String,
    pub content: ContentStatus,
    pub runtime: RuntimeStatus,
    pub assets: AssetStatus,
    pub session: SessionPresence,
}

/// Read-only. Never creates the data folder or any session file.
pub fn port_status(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
) -> Result<PortStatus> {
    let port = package
        .port
        .as_ref()
        .ok_or_else(|| Error::new("PORT_NOT_EXECUTABLE", "Not a port"))?;
    let layout = Layout::new(data_dir, &package.id)?;
    let verify = port
        .content_modes
        .iter()
        .find(|mode| mode.id == CONTENT_MODE)
        .map(|mode| mode.verify_files.clone())
        .unwrap_or_default();
    let content = match game_dir {
        None => ContentStatus {
            game_dir: None,
            missing: verify,
        },
        Some(dir) => {
            let missing = checked_game_dir(Some(dir))
                .and_then(|root| content_missing(&root, &verify))
                .unwrap_or(verify);
            ContentStatus {
                game_dir: Some(dir.to_owned()),
                missing,
            }
        }
    };
    let record = read_runtime(&layout, port).ok();
    let built = record
        .as_ref()
        .is_some_and(|record| verify_outputs(&layout, record).is_ok());
    let approved = built
        && record.as_ref().is_some_and(|record| {
            let artifacts: Vec<_> = record
                .outputs
                .iter()
                .map(|output| output_artifact(port, output))
                .collect();
            check_approved(data_dir, &artifacts).is_ok()
        });
    let assets = AssetStatus {
        profile: layout.assets_dir().join("profile.json").is_file(),
        transform: layout.assets_dir().join("transform.json").is_file(),
        bound: check_assets(&layout).is_ok(),
    };
    let running = running_session(&layout)?;
    Ok(PortStatus {
        package: package.id.clone(),
        content,
        runtime: RuntimeStatus {
            rev: port.runtime.rev.clone(),
            built,
            approved,
            outputs: record.map(|record| record.outputs).unwrap_or_default(),
        },
        assets,
        session: SessionPresence {
            running: running.is_some(),
            id: running,
        },
    })
}

// ---------------------------------------------------------------------------
// Session plan

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessSpec {
    pub role: String,
    pub instance: u32,
    pub exe: PathBuf,
    /// Expanded arguments. The per-session token stays `{shutdown_token}` here
    /// and is substituted only by the host, so plans can be shown safely.
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum LaunchValue {
    Literal { value: String },
    Path { path: PathBuf },
    Readiness { field: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchField {
    pub key: String,
    pub value: LaunchValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPlan {
    pub schema: String,
    pub package: String,
    pub rev: String,
    pub content_mode: String,
    pub session_id: String,
    pub job_name: String,
    pub game_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub save_dir: PathBuf,
    pub session_dir: PathBuf,
    pub ready_file: PathBuf,
    pub launch_file: PathBuf,
    pub shutdown_file: PathBuf,
    /// 32 lowercase hex, fresh per session. Only in the session's plan.json.
    pub shutdown_token: String,
    pub server: ProcessSpec,
    pub clients: Vec<ProcessSpec>,
    pub launch_fields: Vec<LaunchField>,
    pub outputs: Vec<RuntimeOutput>,
    pub artifacts: Vec<NativeArtifact>,
    pub profile_sha256: String,
    pub transform_sha256: String,
    pub world_kind: String,
    pub ready_timeout_ms: u64,
    pub stop_grace_ms: u64,
}

impl SessionPlan {
    /// Exactly what `start` runs, with the token redacted.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Session {} for {} at {} ({}), loopback only",
                self.session_id, self.package, self.rev, self.content_mode
            ),
            format!(
                "Black Ops 2 folder (read only): {}",
                self.game_dir.display()
            ),
            format!("Session folder: {}", self.session_dir.display()),
        ];
        for spec in std::iter::once(&self.server).chain(&self.clients) {
            lines.push(format!(
                "Start {} {}: {} {}",
                spec.role,
                spec.instance,
                spec.exe.display(),
                spec.args
                    .iter()
                    .map(|arg| if arg == "{shutdown_token}" {
                        "<per-session token>".to_owned()
                    } else {
                        arg.clone()
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        lines.push(format!(
            "Clients start after {} reports a loopback address; nosblox writes {}",
            self.ready_file.display(),
            self.launch_file.display()
        ));
        lines.push(format!(
            "Working directory: {}; logs: {}",
            self.session_dir.display(),
            self.session_dir.join("logs").display()
        ));
        lines.push(format!(
            "Environment: only {}",
            crate::supervisor::GAME_ENVIRONMENT_ALLOWLIST.join(", ")
        ));
        lines.push(format!("Ownership: {OWNERSHIP}"));
        lines
    }
}

fn generated<'a>(port: &'a Port, schema: &str) -> Result<&'a GeneratedFile> {
    port.generated_files
        .iter()
        .find(|file| file.schema == schema)
        .ok_or_else(|| {
            Error::new(
                "PORT_CONTRACT",
                format!("The manifest declares no {schema} file"),
            )
        })
}

struct Roots {
    game: PathBuf,
    assets: PathBuf,
    session: PathBuf,
    save: PathBuf,
    runtime: PathBuf,
}
impl Roots {
    fn get(&self, name: &str) -> Option<&Path> {
        Some(match name {
            "game_dir" => &self.game,
            "assets_dir" => &self.assets,
            "session_dir" => &self.session,
            "save_dir" => &self.save,
            "runtime_dir" => &self.runtime,
            _ => return None,
        })
    }
    /// One validated argument (catalog::templates) into a concrete value.
    fn expand(&self, arg: &str) -> Result<String> {
        if arg == "{shutdown_token}" {
            return Ok(arg.to_owned());
        }
        let Some(rest) = arg.strip_prefix('{') else {
            return Ok(arg.to_owned());
        };
        let (name, tail) = rest
            .split_once('}')
            .ok_or_else(|| Error::new("PORT_CONTRACT", "Unclosed placeholder"))?;
        let root = self.get(name).ok_or_else(|| {
            Error::new(
                "PORT_CONTRACT",
                format!("{{{name}}} is not available in {CONTENT_MODE} sessions"),
            )
        })?;
        let path = self.path(root, tail)?;
        path.to_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::new("LAUNCH_PATH", "Session paths must be valid Unicode"))
    }
    fn path(&self, root: &Path, tail: &str) -> Result<PathBuf> {
        if tail.is_empty() {
            return Ok(root.to_owned());
        }
        let rel = tail
            .strip_prefix('/')
            .ok_or_else(|| Error::new("PATH_ESCAPE", "Invalid placeholder path"))?;
        Self::join(root, rel)
    }
    /// A safe relative path below `root`, with Windows separators.
    fn join(root: &Path, rel: &str) -> Result<PathBuf> {
        util::validate_rel(rel)?;
        let mut path = root.to_owned();
        for part in rel.split('/') {
            path.push(part);
        }
        Ok(path)
    }
    fn template_path(&self, value: &str) -> Result<PathBuf> {
        let rest = value
            .strip_prefix('{')
            .ok_or_else(|| Error::new("PORT_CONTRACT", "Launch path needs a placeholder"))?;
        let (name, tail) = rest
            .split_once('}')
            .ok_or_else(|| Error::new("PORT_CONTRACT", "Unclosed placeholder"))?;
        let root = self
            .get(name)
            .ok_or_else(|| Error::new("PORT_CONTRACT", "Unknown launch root"))?;
        self.path(root, tail)
    }
}

/// The server must pass `--shutdown {session_dir}/<file> --shutdown-token
/// {shutdown_token}` (BO2Rust main.rs:333-341 at 26e88487) so nosblox can stop it.
fn shutdown_rel(args: &[String]) -> Result<String> {
    let refuse = || {
        Error::new(
            "PORT_CONTRACT",
            "The server role must pass --shutdown {session_dir}/<file> --shutdown-token {shutdown_token}; without them nosblox cannot stop it in order",
        )
    };
    let token = args
        .windows(2)
        .filter(|pair| pair == &["--shutdown-token", "{shutdown_token}"])
        .count();
    let paths: Vec<_> = args
        .windows(2)
        .filter(|pair| pair[0] == "--shutdown")
        .map(|pair| pair[1].as_str())
        .collect();
    match (token, paths.as_slice()) {
        (1, [path]) => {
            let rel = path.strip_prefix("{session_dir}/").ok_or_else(refuse)?;
            if rel.contains('/') {
                return Err(refuse());
            }
            util::validate_rel(rel)?;
            Ok(rel.to_owned())
        }
        _ => Err(refuse()),
    }
}

fn role_args<'a>(role: &'a Role, mode: &str) -> &'a [String] {
    role.args_by_content_mode
        .get(mode)
        .map_or(role.args.as_slice(), |args| args.as_slice())
}

/// Checks everything and builds the exact session; writes nothing.
pub fn plan_launch(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
    timeouts: Timeouts,
) -> Result<SessionPlan> {
    let port = port_of(package)?;
    let layout = Layout::new(data_dir, &package.id)?;
    let mode = port
        .content_modes
        .iter()
        .find(|mode| mode.id == CONTENT_MODE)
        .ok_or_else(|| {
            Error::new(
                "PORT_CONTRACT",
                format!("The manifest has no {CONTENT_MODE} content mode"),
            )
        })?;
    let game = checked_game_dir(game_dir)?;
    let missing = content_missing(&game, &mode.verify_files)?;
    if !missing.is_empty() {
        return Err(Error::new(
            "CONTENT_MISSING",
            format!(
                "{} is missing {}; choose the Black Ops 2 folder that has them",
                game_dir.unwrap_or(&game).display(),
                missing.join(", ")
            ),
        ));
    }
    let record = read_runtime(&layout, port)?;
    let runtime = verify_outputs(&layout, &record)?;
    let artifacts: Vec<_> = record
        .outputs
        .iter()
        .map(|output| output_artifact(port, output))
        .collect();
    check_approved(data_dir, &artifacts)?;
    let assets = check_assets(&layout)?;
    let data = data_dir.canonicalize()?;
    if game.starts_with(&data) || data.starts_with(&game) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "The nosblox data folder and the Black Ops 2 folder must not contain each other",
        ));
    }

    let ready = generated(port, catalog::READY_SCHEMA)?;
    let launch = generated(port, catalog::LAUNCH_SCHEMA)?;
    let server = port
        .roles
        .iter()
        .find(|role| role.id == ready.producer)
        .ok_or_else(|| Error::new("PORT_CONTRACT", "Readiness has no producing role"))?;
    let clients: Vec<&Role> = port
        .roles
        .iter()
        .filter(|role| launch.consumers.contains(&role.id))
        .collect();
    if port.roles.len() != 2 || clients.len() != 1 || clients[0].id == server.id {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Slice 1 runs exactly one server role and one client role",
        ));
    }
    let client = clients[0];
    let server_args = role_args(server, &mode.id);
    let client_args = role_args(client, &mode.id);
    let ready_arg = format!("{{session_dir}}/{}", ready.path);
    let launch_arg = format!("{{session_dir}}/{}", launch.path);
    if !server_args.contains(&ready_arg) || !client_args.contains(&launch_arg) {
        return Err(Error::new(
            "PORT_CONTRACT",
            "The server must write the declared readiness file and clients must read the declared launch file",
        ));
    }
    if ready.path.contains('/') || launch.path.contains('/') {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Generated files live directly in the session folder",
        ));
    }
    let shutdown = shutdown_rel(server_args)?;
    if client_args.iter().any(|arg| arg == "{shutdown_token}") {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Only the server receives the shutdown token",
        ));
    }
    if [&ready.path, &launch.path]
        .iter()
        .any(|path| **path == shutdown || *path == "plan.json" || *path == "state.json")
        || ready.path == launch.path
    {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Session files must have distinct names",
        ));
    }

    let session_id = util::unique_id();
    let session = child_path(data_dir)?
        .join("ports")
        .join(&package.id)
        .join("sessions")
        .join(&session_id);
    let roots = Roots {
        game: child_path(&game)?,
        assets: child_path(&assets.dir)?,
        save: child_path(data_dir)?
            .join("ports")
            .join(&package.id)
            .join("saves"),
        runtime: child_path(&runtime)?,
        session,
    };
    let spec = |role: &Role, instance: u32, args: &[String]| -> Result<ProcessSpec> {
        Ok(ProcessSpec {
            role: role.id.clone(),
            instance,
            exe: roots.path(&roots.runtime, &format!("/{}", role.exe.path))?,
            args: args
                .iter()
                .map(|arg| roots.expand(arg))
                .collect::<Result<_>>()?,
        })
    };
    let server_spec = spec(server, 1, server_args)?;
    let client_specs = (1..=client.count)
        .map(|instance| spec(client, instance, client_args))
        .collect::<Result<Vec<_>>>()?;

    let mut fields: BTreeMap<String, serde_json::Value> = launch
        .fields
        .as_object()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|(key, _)| key != "content_mode_overrides")
        .collect();
    if let Some(overrides) = launch
        .fields
        .get("content_mode_overrides")
        .and_then(|value| value.get(&mode.id))
        .and_then(|value| value.as_object())
    {
        for (key, value) in overrides {
            fields.insert(key.clone(), value.clone());
        }
    }
    let launch_fields = fields
        .into_iter()
        .map(|(key, value)| {
            let text = value
                .as_str()
                .ok_or_else(|| Error::new("PORT_CONTRACT", "Launch values are strings"))?;
            let value = if text.starts_with("readiness.") {
                LaunchValue::Readiness {
                    field: text.to_owned(),
                }
            } else if catalog::LAUNCH_PATH_FIELDS.contains(&key.as_str()) {
                LaunchValue::Path {
                    path: roots.template_path(text)?,
                }
            } else {
                LaunchValue::Literal {
                    value: text.to_owned(),
                }
            };
            Ok(LaunchField { key, value })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(SessionPlan {
        schema: PLAN_SCHEMA.into(),
        package: package.id.clone(),
        rev: record.rev.clone(),
        content_mode: mode.id.clone(),
        job_name: job_name(&package.id, &session_id),
        session_id,
        ready_file: roots.session.join(&ready.path),
        launch_file: roots.session.join(&launch.path),
        shutdown_file: roots.session.join(&shutdown),
        shutdown_token: random_token()?,
        game_dir: roots.game,
        assets_dir: roots.assets,
        runtime_dir: roots.runtime,
        save_dir: roots.save,
        session_dir: roots.session,
        server: server_spec,
        clients: client_specs,
        launch_fields,
        outputs: record.outputs,
        artifacts,
        profile_sha256: assets.profile_sha256,
        transform_sha256: assets.transform_sha256,
        world_kind: OWNED_FASTFILE_WORLD.into(),
        ready_timeout_ms: duration_ms(timeouts.ready),
        stop_grace_ms: duration_ms(timeouts.stop_grace),
    })
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn job_name(package: &str, id: &str) -> String {
    format!("Local\\nosblox-port-{package}-{id}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn valid_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 128 bits from the OS generator, as 32 lowercase hex characters.
pub fn random_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "bcryptprimitives", kind = "raw-dylib")]
        unsafe extern "system" {
            fn ProcessPrng(data: *mut u8, len: usize) -> i32;
        }
        if unsafe { ProcessPrng(bytes.as_mut_ptr(), bytes.len()) } == 0 {
            return Err(Error::new("TOKEN", "OS random generator failed"));
        }
    }
    #[cfg(not(windows))]
    {
        fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------------------
// Readiness (t6-session/ready-v1, BO2Rust t6-session main.rs:27-34 at 26e88487)

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyBaseline {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_mode: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<serde_json::Value>,
    pub scene_sha256: String,
    pub world_sha256: String,
    pub profile_sha256: String,
    pub tick_duration_us: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<serde_json::Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyWorld {
    pub schema: String,
    pub scene_sha256: String,
    pub collision_scene_sha256: String,
    pub collision_source_sha256: String,
    pub transform_sha256: String,
    pub brush_contents_mask: u32,
    pub include_unclassified_triangles: bool,
    pub world_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_candidate: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_models: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_collision: Option<serde_json::Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Readiness {
    pub schema: String,
    pub address: SocketAddr,
    pub baseline: ReadyBaseline,
    pub world: ReadyWorld,
}

#[derive(Debug)]
pub enum ReadyRead {
    /// Absent, or still being written (the server writes, then flushes).
    Pending,
    Ready(Box<Readiness>),
}

/// Bounded, strict read. A truncated document is `Pending`; anything else that
/// does not parse is refused at once.
pub fn read_readiness(path: &Path) -> Result<ReadyRead> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ReadyRead::Pending);
        }
        Err(error) => return Err(error.into()),
    };
    if util::reject_link(path).is_err() || !metadata.is_file() {
        return Err(Error::new(
            "READINESS_UNSAFE",
            "The readiness file is not a regular file",
        ));
    }
    if metadata.len() > MAX_READY_BYTES {
        return Err(Error::new(
            "READINESS_TOO_LARGE",
            format!("The readiness file exceeds {MAX_READY_BYTES} bytes"),
        ));
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(MAX_READY_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_READY_BYTES {
        return Err(Error::new(
            "READINESS_TOO_LARGE",
            format!("The readiness file exceeds {MAX_READY_BYTES} bytes"),
        ));
    }
    match serde_json::from_slice::<Readiness>(&bytes) {
        Ok(ready) => Ok(ReadyRead::Ready(Box::new(ready))),
        Err(error) if error.is_eof() => Ok(ReadyRead::Pending),
        Err(error) => Err(Error::new(
            "READINESS_MALFORMED",
            format!(
                "server-ready.json is not {}: {error}",
                catalog::READY_SCHEMA
            ),
        )),
    }
}

#[derive(Clone, Debug)]
pub struct ReadinessExpectation {
    pub world_kind: String,
    pub profile_sha256: String,
    pub transform_sha256: String,
}

/// Returns the loopback server address the clients will use.
pub fn check_readiness(ready: &Readiness, expect: &ReadinessExpectation) -> Result<SocketAddr> {
    if ready.schema != catalog::READY_SCHEMA {
        return Err(Error::new(
            "READINESS_MALFORMED",
            format!(
                "Readiness schema {:?} is not {}",
                ready.schema,
                catalog::READY_SCHEMA
            ),
        ));
    }
    if !ready.address.ip().is_loopback() || ready.address.port() == 0 {
        return Err(Error::new(
            "READINESS_ADDRESS",
            format!(
                "The server reported {}; slice 1 accepts only a loopback address with a port",
                ready.address
            ),
        ));
    }
    if ready.world.world_kind != expect.world_kind {
        return Err(Error::new(
            "READINESS_WORLD",
            format!(
                "The server reported world_kind {:?}; {CONTENT_MODE} needs {:?}",
                ready.world.world_kind, expect.world_kind
            ),
        ));
    }
    let tick = ready.baseline.tick_duration_us;
    if !(MIN_TICK_DURATION_US..=MAX_TICK_DURATION_US).contains(&tick) {
        return Err(Error::new(
            "READINESS_TICK",
            format!(
                "tick_duration_us {tick} is outside {MIN_TICK_DURATION_US}..={MAX_TICK_DURATION_US}"
            ),
        ));
    }
    let hashes = [
        &ready.baseline.scene_sha256,
        &ready.baseline.world_sha256,
        &ready.baseline.profile_sha256,
        &ready.world.scene_sha256,
        &ready.world.collision_scene_sha256,
        &ready.world.collision_source_sha256,
        &ready.world.transform_sha256,
    ];
    if hashes.iter().any(|hash| !util::valid_hash(hash))
        || ready.world.scene_sha256 != ready.baseline.scene_sha256
        || ready.baseline.profile_sha256 != expect.profile_sha256
        || ready.world.transform_sha256 != expect.transform_sha256
    {
        return Err(Error::new(
            "READINESS_IDENTITY",
            "Readiness hashes do not match the session's profile.json and transform.json",
        ));
    }
    let b = &ready.baseline;
    if b.game_mode.is_some() || b.weapon.is_some() || b.secondary.is_some() || b.held.is_some() {
        return Err(Error::new(
            "READINESS_UNSUPPORTED",
            "The server reported a game mode, weapon or held streaks that the manifest's launch mapping cannot pass to clients",
        ));
    }
    Ok(ready.address)
}

/// `t6-mp-client-launch/v1` from the manifest's closed mapping.
pub fn launch_document(fields: &[LaunchField], ready: &Readiness) -> Result<serde_json::Value> {
    let mut document = serde_json::Map::new();
    for field in fields {
        let value = match &field.value {
            LaunchValue::Literal { value } => serde_json::Value::from(value.as_str()),
            LaunchValue::Path { path } => {
                serde_json::Value::from(path.to_str().ok_or_else(|| {
                    Error::new("LAUNCH_PATH", "Session paths must be valid Unicode")
                })?)
            }
            LaunchValue::Readiness { field } => match field.as_str() {
                "readiness.address" => ready.address.to_string().into(),
                "readiness.baseline.scene_sha256" => ready.baseline.scene_sha256.clone().into(),
                "readiness.baseline.world_sha256" => ready.baseline.world_sha256.clone().into(),
                "readiness.baseline.profile_sha256" => ready.baseline.profile_sha256.clone().into(),
                "readiness.baseline.tick_duration_us" => ready.baseline.tick_duration_us.into(),
                other => {
                    return Err(Error::new(
                        "PORT_CONTRACT",
                        format!("Unknown readiness field {other}"),
                    ));
                }
            },
        };
        document.insert(field.key.clone(), value);
    }
    Ok(document.into())
}

// ---------------------------------------------------------------------------
// Session state (written by the host; read by start, stop and port-status)

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Starting,
    Ready,
    Finished,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessRecord {
    pub role: String,
    pub instance: u32,
    pub pid: u32,
    pub exit_code: Option<u32>,
    /// Still running when nosblox ended the Job.
    pub terminated: bool,
    pub stdout: PathBuf,
    pub stderr: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateError {
    pub code: String,
    pub message: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionState {
    pub schema: String,
    pub session_id: String,
    pub phase: Phase,
    pub host_pid: u32,
    pub server: Option<String>,
    pub processes: Vec<ProcessRecord>,
    pub stop_requested: bool,
    pub error: Option<StateError>,
    pub notes: Vec<String>,
}
impl SessionState {
    fn starting(plan: &SessionPlan) -> Self {
        Self {
            schema: STATE_SCHEMA.into(),
            session_id: plan.session_id.clone(),
            phase: Phase::Starting,
            host_pid: std::process::id(),
            server: None,
            processes: vec![],
            stop_requested: false,
            error: None,
            notes: vec![],
        }
    }
    fn terminal(&self) -> bool {
        matches!(self.phase, Phase::Finished | Phase::Failed)
    }
}

fn state_path(plan: &SessionPlan) -> PathBuf {
    plan.session_dir.join("state.json")
}

pub fn read_state(session_dir: &Path) -> Result<Option<SessionState>> {
    let path = session_dir.join("state.json");
    if !path.exists() {
        return Ok(None);
    }
    let bytes = read_bounded(&path, MAX_STATE_BYTES, "SESSION_RECORD")?;
    let state: SessionState = serde_json::from_slice(&bytes)?;
    if state.schema != STATE_SCHEMA {
        return Err(Error::new("SESSION_RECORD", "Unknown session state schema"));
    }
    Ok(Some(state))
}

fn write_state(plan: &SessionPlan, state: &SessionState) -> Result<()> {
    util::atomic_write(&state_path(plan), &serde_json::to_vec_pretty(state)?)
}

/// Known codes keep the `CODE: message` form across processes.
fn static_code(code: &str) -> &'static str {
    const CODES: &[&str] = &[
        "READINESS_TIMEOUT",
        "READINESS_MALFORMED",
        "READINESS_TOO_LARGE",
        "READINESS_UNSAFE",
        "READINESS_ADDRESS",
        "READINESS_WORLD",
        "READINESS_TICK",
        "READINESS_IDENTITY",
        "READINESS_UNSUPPORTED",
        "SERVER_EXITED",
        "STOPPED",
        "RUNTIME_CHANGED",
        "RUNTIME_INVALID",
        "NATIVE_APPROVAL_REQUIRED",
        "REVOKED_HASH",
        "APPROVAL_MISMATCH",
        "ASSETS_UNBOUND",
        "ASSETS_INVALID",
        "ELEVATED_LAUNCH",
        "PROCESS_START",
        "PATH_ESCAPE",
        "SESSION_RECORD",
        "SUPERVISOR_WINDOWS",
        "GAME_ENVIRONMENT",
        "LAUNCH_PATH",
        "IO",
    ];
    CODES
        .iter()
        .find(|known| **known == code)
        .copied()
        .unwrap_or("SESSION_FAILED")
}

fn state_error(state: &SessionState) -> Error {
    match &state.error {
        Some(error) => Error::new(static_code(&error.code), error.message.clone()),
        None => Error::new(
            "SESSION_FAILED",
            "The session ended before the server was ready",
        ),
    }
}

// ---------------------------------------------------------------------------
// Pointer to the latest session, so a new CLI process can find it

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pointer {
    schema: String,
    id: String,
}

fn latest_session(layout: &Layout) -> Result<Option<(String, PathBuf)>> {
    let path = layout.pointer();
    if !path.exists() {
        return Ok(None);
    }
    let bytes = read_bounded(&path, 4096, "SESSION_RECORD")?;
    let pointer: Pointer = serde_json::from_slice(&bytes)?;
    if pointer.schema != POINTER_SCHEMA || !valid_id(&pointer.id) {
        return Err(Error::new(
            "SESSION_RECORD",
            "Invalid current-session record",
        ));
    }
    let dir = layout.existing(&format!("sessions/{}", pointer.id))?;
    Ok(Some((pointer.id, dir)))
}

/// Reads and checks a session's plan against its folder and layout.
pub fn load_plan(data_dir: &Path, session_dir: &Path) -> Result<SessionPlan> {
    let bytes = read_bounded(
        &session_dir.join("plan.json"),
        MAX_STATE_BYTES,
        "SESSION_RECORD",
    )?;
    let plan: SessionPlan = serde_json::from_slice(&bytes)?;
    let layout = Layout::new(data_dir, &plan.package)?;
    let expected = layout.existing(&format!("sessions/{}", plan.session_id))?;
    let invalid = plan.schema != PLAN_SCHEMA
        || !valid_id(&plan.session_id)
        || session_dir.file_name().and_then(|name| name.to_str()) != Some(&plan.session_id)
        || session_dir.canonicalize()? != expected.canonicalize()?
        || plan.session_dir.canonicalize()? != expected.canonicalize()?
        || plan.job_name != job_name(&plan.package, &plan.session_id)
        || !valid_token(&plan.shutdown_token)
        || [&plan.ready_file, &plan.launch_file, &plan.shutdown_file]
            .iter()
            .any(|file| file.parent() != Some(plan.session_dir.as_path()))
        || plan.runtime_dir.canonicalize()?
            != layout
                .existing(&format!("runtime/{}", plan.rev))?
                .canonicalize()?
        || plan.assets_dir.canonicalize()? != layout.existing("assets")?.canonicalize()?
        // Every executable is a recorded output; approvals cover exactly the outputs.
        || std::iter::once(&plan.server).chain(&plan.clients).any(|spec| {
            !plan.outputs.iter().any(|output| {
                Some(spec.exe.clone())
                    == Roots::join(&plan.runtime_dir, &output.path).ok()
            })
        })
        || plan.artifacts.len() != plan.outputs.len()
        || plan
            .artifacts
            .iter()
            .zip(&plan.outputs)
            .any(|(artifact, output)| {
                artifact.sha256 != output.sha256 || artifact.size != output.size
            })
        || plan.outputs.is_empty()
        || plan.clients.is_empty();
    if invalid {
        return Err(Error::new(
            "SESSION_RECORD",
            "Session plan does not match its folder",
        ));
    }
    Ok(plan)
}

/// The id of a session whose Job still has running processes.
fn running_session(layout: &Layout) -> Result<Option<String>> {
    let Some((id, dir)) = latest_session(layout)? else {
        return Ok(None);
    };
    let Ok(plan) = load_plan(&layout.data_dir, &dir) else {
        return Ok(None);
    };
    let terminal = read_state(&dir)
        .ok()
        .flatten()
        .is_some_and(|state| state.terminal());
    if terminal {
        return Ok(None);
    }
    Ok((active_processes(&plan.job_name)?.unwrap_or(0) > 0).then_some(id))
}

fn active_processes(job: &str) -> Result<Option<u32>> {
    #[cfg(windows)]
    {
        win::open_job(job)?
            .map(|handle| win::active(&handle))
            .transpose()
    }
    #[cfg(not(windows))]
    {
        let _ = job;
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// start / stop

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchReport {
    pub package: String,
    pub session_id: String,
    pub server: String,
    pub clients: usize,
}

/// Returns `Some(description)` once the session host has exited.
pub type HostProbe = Box<dyn FnMut() -> Option<String>>;

/// Creates the session folder and plan, starts the host through `spawn_host`
/// and waits until the host reports the server ready and every client started.
pub fn start(
    plan: &SessionPlan,
    data_dir: &Path,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    let layout = Layout::new(data_dir, &plan.package)?;
    if let Some(id) = running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is still running; stop it with `nosblox stop {}`",
                plan.package
            ),
        ));
    }
    let sessions = layout.sessions_dir();
    fs::create_dir_all(&sessions)?;
    let sessions = layout.existing("sessions")?;
    fs::create_dir(sessions.join(&plan.session_id))?;
    let session_dir = layout.existing(&format!("sessions/{}", plan.session_id))?;
    if session_dir.canonicalize()? != plan.session_dir.canonicalize()? {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Session folder resolves outside the data folder",
        ));
    }
    fs::create_dir_all(layout.saves_dir())?;
    layout.existing("saves")?;
    util::atomic_write(
        &session_dir.join("plan.json"),
        &serde_json::to_vec_pretty(plan)?,
    )?;
    util::atomic_write(
        &layout.pointer(),
        &serde_json::to_vec(&Pointer {
            schema: POINTER_SCHEMA.into(),
            id: plan.session_id.clone(),
        })?,
    )?;
    let mut probe = match spawn_host(&session_dir) {
        Ok(probe) => probe,
        Err(error) => {
            let mut state = SessionState::starting(plan);
            state.phase = Phase::Failed;
            state.error = Some(StateError {
                code: "SESSION_HOST".into(),
                message: error.to_string(),
            });
            let _ = write_state(plan, &state);
            return Err(error);
        }
    };
    let deadline = Instant::now() + Duration::from_millis(plan.ready_timeout_ms) + HOST_MARGIN;
    loop {
        // A state file mid-replacement is retried on the next poll.
        if let Ok(Some(state)) = read_state(&session_dir) {
            match state.phase {
                Phase::Ready => {
                    return Ok(LaunchReport {
                        package: plan.package.clone(),
                        session_id: plan.session_id.clone(),
                        server: state.server.unwrap_or_default(),
                        clients: plan.clients.len(),
                    });
                }
                Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                Phase::Starting => {}
            }
        }
        if let Some(exit) = probe() {
            if let Ok(Some(state)) = read_state(&session_dir) {
                match state.phase {
                    Phase::Ready => continue,
                    Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                    Phase::Starting => {}
                }
            }
            return Err(Error::new(
                "SESSION_HOST",
                format!("The session host exited before the server was ready: {exit}"),
            ));
        }
        if Instant::now() >= deadline {
            return Err(Error::new(
                "SESSION_HOST",
                "The session host did not report readiness in time",
            ));
        }
        std::thread::sleep(POLL);
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Exit {
    pub role: String,
    pub code: Option<u32>,
}
#[derive(Clone, Debug, Serialize)]
pub struct StopReport {
    pub package: String,
    pub stopped: bool,
    pub exits: Vec<Exit>,
}

/// Writes the port's shutdown request once, atomically.
fn write_shutdown(plan: &SessionPlan) -> Result<()> {
    if plan.shutdown_file.exists() {
        return Ok(());
    }
    let request = serde_json::json!({"schema": SHUTDOWN_SCHEMA, "token": plan.shutdown_token});
    util::atomic_write(&plan.shutdown_file, &serde_json::to_vec(&request)?)
}

/// Orderly stop from any process: the port's shutdown file and token first,
/// then, after `stop_grace`, the Job Object is ended.
pub fn stop(package: &Package, data_dir: &Path) -> Result<StopReport> {
    let layout = Layout::new(data_dir, &package.id)?;
    let not_running = || {
        Error::new(
            "SESSION_NOT_RUNNING",
            format!("No {} session is running", package.id),
        )
    };
    let Some((_, dir)) = latest_session(&layout)? else {
        return Err(not_running());
    };
    let plan = load_plan(data_dir, &dir)?;
    #[cfg(windows)]
    {
        let terminal = || {
            read_state(&dir)
                .ok()
                .flatten()
                .is_some_and(|state| state.terminal())
        };
        let Some(job) = win::open_job(&plan.job_name)? else {
            if terminal() {
                return Err(not_running());
            }
            write_shutdown(&plan)?;
            return Err(Error::new(
                "SESSION_HOST",
                "The session host is gone, so its Job cannot be ended or checked. The shutdown request was written; close any remaining BO2Rust windows yourself.",
            ));
        };
        if win::active(&job)? == 0 || terminal() {
            return Err(not_running());
        }
        write_shutdown(&plan)?;
        let grace = Instant::now() + Duration::from_millis(plan.stop_grace_ms);
        while win::active(&job)? > 0 && Instant::now() < grace {
            std::thread::sleep(POLL);
        }
        if win::active(&job)? > 0 {
            // Tells the host that exits from here on were caused by nosblox.
            util::atomic_write(&dir.join(JOB_ENDED_MARKER), b"stop grace period expired")?;
            win::terminate(&job)?;
            let deadline = Instant::now() + TERMINATE_WAIT;
            while win::active(&job)? > 0 && Instant::now() < deadline {
                std::thread::sleep(POLL);
            }
        }
        drop(job);
        // The host records the exits it observed through its own handles.
        let deadline = Instant::now() + TERMINATE_WAIT;
        let state = loop {
            match read_state(&dir) {
                Ok(Some(state)) if state.terminal() => break Some(state),
                _ if Instant::now() >= deadline => break read_state(&dir).ok().flatten(),
                _ => std::thread::sleep(POLL),
            }
        };
        let exits = state
            .map(|state| {
                state
                    .processes
                    .into_iter()
                    .map(|process| Exit {
                        role: process.role,
                        code: process.exit_code,
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(StopReport {
            package: package.id.clone(),
            stopped: true,
            exits,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = plan;
        Err(Error::new(
            "UnsupportedWindows",
            "Port sessions require Windows Job Objects",
        ))
    }
}

/// Session host entry point: owns the Job until it is empty.
pub fn host_session(data_dir: &Path, session_dir: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        win::host(data_dir, session_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = (data_dir, session_dir);
        Err(Error::new(
            "UnsupportedWindows",
            "Port sessions require Windows Job Objects",
        ))
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        ffi::OsString,
        fs::{File, OpenOptions},
        mem::size_of,
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows::{
        Win32::{
            Foundation::{
                CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ALREADY_EXISTS,
                ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
            },
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW,
                    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
                    OpenJobObjectW, QueryInformationJobObject, TerminateJobObject,
                },
                Threading::{
                    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
                    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
                    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
                    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread,
                    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
                    UpdateProcThreadAttribute, WaitForSingleObject,
                },
            },
        },
        core::{PCWSTR, PWSTR},
    };

    const JOB_OBJECT_QUERY: u32 = 0x0004;
    const JOB_OBJECT_TERMINATE: u32 = 0x0008;

    pub(super) struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // Closing a handle never ends a process: the Job has no kill-on-close.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn api(error: windows::core::Error) -> Error {
        Error::new("SUPERVISOR_WINDOWS", error.to_string())
    }

    fn wide(value: &std::ffi::OsStr) -> Result<Vec<u16>> {
        let mut wide: Vec<u16> = value.encode_wide().collect();
        if wide.contains(&0) {
            return Err(Error::new("PATH_ESCAPE", "NUL in a process path"));
        }
        wide.push(0);
        Ok(wide)
    }

    pub(super) fn open_job(name: &str) -> Result<Option<Handle>> {
        let name = wide(name.as_ref())?;
        match unsafe {
            OpenJobObjectW(
                JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
                false,
                PCWSTR(name.as_ptr()),
            )
        } {
            Ok(handle) => Ok(Some(Handle(handle))),
            Err(error)
                if error.code() == windows::core::HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) =>
            {
                Ok(None)
            }
            Err(error) => Err(api(error)),
        }
    }

    pub(super) fn active(job: &Handle) -> Result<u32> {
        let mut value = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                job.0,
                JobObjectBasicAccountingInformation,
                (&mut value as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            )
            .map_err(api)?;
        }
        Ok(value.ActiveProcesses)
    }

    pub(super) fn terminate(job: &Handle) -> Result<()> {
        unsafe { TerminateJobObject(job.0, TERMINATED_EXIT_CODE) }.map_err(api)
    }

    fn exit_code(process: &Handle) -> Result<Option<u32>> {
        match unsafe { WaitForSingleObject(process.0, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                unsafe { GetExitCodeProcess(process.0, &mut code) }.map_err(api)?;
                Ok(Some(code))
            }
            _ => Err(Error::new("SUPERVISOR_WINDOWS", "Process wait failed")),
        }
    }

    fn environment_block() -> Result<Vec<u16>> {
        let mut block = vec![];
        for (key, value) in crate::supervisor::game_environment()? {
            block.extend(key.encode_wide());
            block.push(b'=' as u16);
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        if block.len() == 1 {
            block.push(0);
        }
        Ok(block)
    }

    /// An inheritable duplicate that exists only for one CreateProcessW call.
    struct Inheritable(HANDLE);
    impl Drop for Inheritable {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    fn inheritable(file: &File) -> Result<Inheritable> {
        let mut target = HANDLE::default();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                HANDLE(file.as_raw_handle()),
                GetCurrentProcess(),
                &mut target,
                0,
                true,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(api)?;
        Ok(Inheritable(target))
    }

    /// Suspended child whose only inherited handles are its three standard
    /// handles (PROC_THREAD_ATTRIBUTE_HANDLE_LIST). No shell is involved.
    fn create_suspended(
        exe: &Path,
        args: &[OsString],
        cwd: &Path,
        environment: &[u16],
        stdio: [&File; 3],
    ) -> Result<(Handle, Handle, u32)> {
        let application = wide(exe.as_os_str())?;
        let directory = wide(cwd.as_os_str())?;
        let mut command = util::quote_windows(exe.as_os_str())?;
        for arg in args {
            command.push(b' ' as u16);
            command.extend(util::quote_windows(arg)?);
        }
        command.push(0);
        let handles = [
            inheritable(stdio[0])?,
            inheritable(stdio[1])?,
            inheritable(stdio[2])?,
        ];
        let list = [handles[0].0, handles[1].0, handles[2].0];
        let mut size = 0usize;
        unsafe {
            // The first call only reports the size.
            let _ = InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST(std::ptr::null_mut()),
                1,
                0,
                &mut size,
            );
        }
        if size == 0 {
            return Err(Error::new(
                "PROCESS_START",
                "Process attribute list size unavailable",
            ));
        }
        // u64 storage keeps the opaque list aligned.
        let mut storage = vec![0u64; size.div_ceil(8)];
        let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) }.map_err(api)?;
        struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for Attributes {
            fn drop(&mut self) {
                unsafe { DeleteProcThreadAttributeList(self.0) }
            }
        }
        let attributes = Attributes(attributes);
        unsafe {
            UpdateProcThreadAttribute(
                attributes.0,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(list.as_ptr().cast()),
                std::mem::size_of_val(&list),
                None,
                None,
            )
        }
        .map_err(api)?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = list[0];
        startup.StartupInfo.hStdOutput = list[1];
        startup.StartupInfo.hStdError = list[2];
        startup.lpAttributeList = attributes.0;
        let mut info = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(application.as_ptr()),
                PWSTR(command.as_mut_ptr()),
                None,
                None,
                true,
                CREATE_SUSPENDED
                    | CREATE_NEW_PROCESS_GROUP
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                Some(environment.as_ptr().cast()),
                PCWSTR(directory.as_ptr()),
                &startup.StartupInfo,
                &mut info,
            )
        }
        .map_err(|error| {
            Error::new(
                "PROCESS_START",
                format!("Cannot start {}: {error}", exe.display()),
            )
        })?;
        drop(attributes);
        drop(handles);
        Ok((
            Handle(info.hProcess),
            Handle(info.hThread),
            info.dwProcessId,
        ))
    }

    /// Opens each output so it cannot be written, renamed or deleted, then hashes
    /// those exact bytes. The handles are kept for the whole session.
    fn lock_outputs(plan: &SessionPlan) -> Result<Vec<File>> {
        let mut locks = vec![];
        for output in &plan.outputs {
            let path = util::safe_join(&plan.runtime_dir, &output.path)?;
            let mut file = OpenOptions::new()
                .read(true)
                .share_mode(0x1)
                .custom_flags(0x0020_0000)
                .open(&path)?;
            use std::os::windows::fs::MetadataExt;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Runtime output must be a regular file",
                ));
            }
            let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
            let mut buffer = vec![0u8; 65536];
            let mut size = 0u64;
            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                sha2::Digest::update(&mut hasher, &buffer[..n]);
            }
            let sha256 = format!("{:x}", sha2::Digest::finalize(hasher));
            if size != output.size || sha256 != output.sha256 {
                return Err(Error::new(
                    "RUNTIME_CHANGED",
                    format!(
                        "{} changed after the session was planned (now {size} bytes, sha256 {sha256}); rebuild and approve again",
                        output.path
                    ),
                ));
            }
            locks.push(file);
        }
        Ok(locks)
    }

    fn check_assets_unchanged(plan: &SessionPlan) -> Result<()> {
        let profile = read_bounded(
            &plan.assets_dir.join("profile.json"),
            MAX_PROFILE_BYTES,
            "ASSETS_INVALID",
        )?;
        let transform = read_bounded(
            &plan.assets_dir.join("transform.json"),
            MAX_TRANSFORM_BYTES,
            "ASSETS_INVALID",
        )?;
        if util::sha256(&profile) != plan.profile_sha256
            || util::sha256(&transform) != plan.transform_sha256
        {
            return Err(Error::new(
                "ASSETS_UNBOUND",
                "profile.json or transform.json changed after the session was planned",
            ));
        }
        Ok(())
    }

    struct Process {
        record: usize,
        handle: Handle,
    }

    struct Host<'a> {
        plan: &'a SessionPlan,
        state: SessionState,
        job: Handle,
        processes: Vec<Process>,
        environment: Vec<u16>,
        terminated: bool,
        _locks: Vec<File>,
    }

    impl Host<'_> {
        fn save(&self) {
            // Readers may hold the file briefly; a failed write is retried on the next change.
            for _ in 0..5 {
                if write_state(self.plan, &self.state).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn note(&mut self, note: String) {
            if !self.state.notes.contains(&note) {
                self.state.notes.push(note);
            }
        }

        fn spawn(&mut self, spec: &ProcessSpec) -> Result<()> {
            let logs = self.plan.session_dir.join("logs");
            fs::create_dir_all(&logs)?;
            let name = format!("{}-{}", spec.role, spec.instance);
            let stdout_path = logs.join(format!("{name}.stdout.log"));
            let stderr_path = logs.join(format!("{name}.stderr.log"));
            let create = |path: &Path| OpenOptions::new().write(true).create_new(true).open(path);
            let stdout = create(&stdout_path)?;
            let stderr = create(&stderr_path)?;
            let stdin = File::open("NUL")?;
            let args: Vec<OsString> = spec
                .args
                .iter()
                .map(|arg| {
                    if arg == "{shutdown_token}" {
                        OsString::from(&self.plan.shutdown_token)
                    } else {
                        OsString::from(arg)
                    }
                })
                .collect();
            let (process, thread, pid) = create_suspended(
                &spec.exe,
                &args,
                &self.plan.session_dir,
                &self.environment,
                [&stdin, &stdout, &stderr],
            )?;
            // The suspended process has run no code yet; ending it is safe.
            let abandon = |reason: &str, error: Error| {
                unsafe {
                    let _ = TerminateProcess(process.0, TERMINATED_EXIT_CODE);
                }
                Error::new(error.code, format!("{reason}: {}", error.message))
            };
            if let Err(error) = unsafe { AssignProcessToJobObject(self.job.0, process.0) } {
                return Err(abandon("Job assignment failed", api(error)));
            }
            self.state.processes.push(ProcessRecord {
                role: spec.role.clone(),
                instance: spec.instance,
                pid,
                exit_code: None,
                terminated: false,
                stdout: stdout_path,
                stderr: stderr_path,
            });
            self.save();
            if unsafe { ResumeThread(thread.0) } == u32::MAX {
                return Err(abandon(
                    "Resume failed",
                    api(windows::core::Error::from_win32()),
                ));
            }
            self.processes.push(Process {
                record: self.state.processes.len() - 1,
                handle: process,
            });
            Ok(())
        }

        fn poll(&mut self) -> Result<()> {
            let mut changed = false;
            let ended_by_stop =
                !self.terminated && self.plan.session_dir.join(JOB_ENDED_MARKER).exists();
            if ended_by_stop {
                self.note("Ended the Job Object: `stop` grace period expired".into());
            }
            for process in &self.processes {
                let record = &mut self.state.processes[process.record];
                if record.exit_code.is_none()
                    && let Some(code) = exit_code(&process.handle)?
                {
                    record.exit_code = Some(code);
                    record.terminated |= ended_by_stop && code == TERMINATED_EXIT_CODE;
                    changed = true;
                }
            }
            if changed {
                self.save();
            }
            Ok(())
        }

        fn server_exit(&self) -> Option<u32> {
            self.processes
                .first()
                .and_then(|process| self.state.processes[process.record].exit_code)
        }

        fn await_ready(&mut self) -> Result<Box<Readiness>> {
            let expect = ReadinessExpectation {
                world_kind: self.plan.world_kind.clone(),
                profile_sha256: self.plan.profile_sha256.clone(),
                transform_sha256: self.plan.transform_sha256.clone(),
            };
            let deadline = Instant::now() + Duration::from_millis(self.plan.ready_timeout_ms);
            loop {
                self.poll()?;
                if let ReadyRead::Ready(ready) = read_readiness(&self.plan.ready_file)? {
                    check_readiness(&ready, &expect)?;
                    return Ok(ready);
                }
                if let Some(code) = self.server_exit() {
                    return Err(Error::new(
                        "SERVER_EXITED",
                        format!(
                            "The server exited with code {code} (0x{code:08x}) before it was ready; see {}",
                            self.state.processes[0].stderr.display()
                        ),
                    ));
                }
                if self.plan.shutdown_file.exists() {
                    return Err(Error::new("STOPPED", "Stopped before the server was ready"));
                }
                if Instant::now() >= deadline {
                    return Err(Error::new(
                        "READINESS_TIMEOUT",
                        format!(
                            "The server did not write {} within {} ms",
                            self.plan.ready_file.display(),
                            self.plan.ready_timeout_ms
                        ),
                    ));
                }
                std::thread::sleep(POLL);
            }
        }

        fn terminate_job(&mut self, reason: &str) -> Result<()> {
            if self.terminated {
                return Ok(());
            }
            self.terminated = true;
            self.poll()?;
            for process in &self.processes {
                let record = &mut self.state.processes[process.record];
                if record.exit_code.is_none() {
                    record.terminated = true;
                }
            }
            self.note(format!("Ended the Job Object: {reason}"));
            terminate(&self.job)?;
            self.save();
            Ok(())
        }

        /// Asks the server to stop through its own shutdown file, then ends the Job.
        fn end(&mut self, reason: &str) -> Result<()> {
            if active(&self.job)? == 0 {
                return Ok(());
            }
            if self.server_exit().is_none() && !self.processes.is_empty() {
                if let Err(error) = write_shutdown(self.plan) {
                    self.note(format!("Shutdown request failed: {error}"));
                }
                let grace = Instant::now() + Duration::from_millis(self.plan.stop_grace_ms);
                while active(&self.job)? > 0 && Instant::now() < grace {
                    self.poll()?;
                    std::thread::sleep(POLL);
                }
            }
            if active(&self.job)? > 0 {
                self.terminate_job(reason)?;
            }
            Ok(())
        }

        fn run(&mut self, data_dir: &Path) -> Result<()> {
            if crate::supervisor::is_elevated()? {
                return Err(Error::new(
                    "ELEVATED_LAUNCH",
                    "Port launch refused: nosblox is elevated. Run it from a normal, unelevated terminal.",
                ));
            }
            self._locks = lock_outputs(self.plan)?;
            check_approved(data_dir, &self.plan.artifacts)?;
            check_assets_unchanged(self.plan)?;
            self.environment = environment_block()?;
            fs::create_dir_all(&self.plan.save_dir)?;
            let server = self.plan.server.clone();
            self.spawn(&server)?;
            let ready = self.await_ready()?;
            self.state.server = Some(ready.address.to_string());
            let document = launch_document(&self.plan.launch_fields, &ready)?;
            if self.plan.launch_file.exists() {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "The client launch file already exists",
                ));
            }
            util::atomic_write(
                &self.plan.launch_file,
                &serde_json::to_vec_pretty(&document)?,
            )?;
            for client in self.plan.clients.clone() {
                self.spawn(&client)?;
            }
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise()
        }

        /// Records exits until the Job is empty. An unexpected server exit ends
        /// the session after the grace period; a client exit does not.
        fn supervise(&mut self) -> Result<()> {
            let grace = Duration::from_millis(self.plan.stop_grace_ms);
            let mut server_gone: Option<Instant> = None;
            let mut stop_seen: Option<Instant> = None;
            loop {
                // Checked before exits are read: an exit caused by the stop
                // request can only be seen after the request exists.
                if stop_seen.is_none() && self.plan.shutdown_file.exists() {
                    stop_seen = Some(Instant::now());
                    self.state.stop_requested = true;
                    self.save();
                }
                self.poll()?;
                if server_gone.is_none()
                    && let Some(code) = self.server_exit()
                {
                    server_gone = Some(Instant::now());
                    if stop_seen.is_none() {
                        self.state.error = Some(StateError {
                            code: "SERVER_EXITED".into(),
                            message: format!(
                                "The server exited with code {code} (0x{code:08x}) without a stop request"
                            ),
                        });
                        self.save();
                    }
                }
                if active(&self.job)? == 0 {
                    return Ok(());
                }
                // `stop` normally ends the Job; this covers a stop process that died.
                let overdue = match (server_gone, stop_seen) {
                    (_, Some(seen)) => seen.elapsed() >= grace + TERMINATE_WAIT,
                    (Some(gone), None) => gone.elapsed() >= grace,
                    (None, None) => false,
                };
                if overdue {
                    self.terminate_job(if stop_seen.is_some() {
                        "processes outlived the stop grace period"
                    } else {
                        "the server exited; clients cannot continue without it"
                    })?;
                }
                std::thread::sleep(POLL);
            }
        }

        fn finish(&mut self) {
            let deadline = Instant::now() + TERMINATE_WAIT;
            loop {
                let _ = self.poll();
                match active(&self.job) {
                    Ok(0) => break,
                    Ok(_) if Instant::now() < deadline => std::thread::sleep(POLL),
                    Ok(count) => {
                        self.note(format!(
                            "{count} Job processes were still active when the host stopped watching"
                        ));
                        break;
                    }
                    Err(error) => {
                        self.note(format!("Job accounting unavailable: {error}"));
                        break;
                    }
                }
            }
            // Job accounting drops a process before its handle is signalled, so
            // wait for each owned handle to report its exit code.
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let _ = self.poll();
                let pending = self
                    .processes
                    .iter()
                    .any(|process| self.state.processes[process.record].exit_code.is_none());
                if !pending {
                    break;
                }
                if Instant::now() >= deadline {
                    self.note("Some exit codes were not yet available".into());
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            self.state.phase = match &self.state.error {
                Some(error) if error.code != "STOPPED" => Phase::Failed,
                _ => Phase::Finished,
            };
            let mut text = format!(
                "session {}: {:?}\nownership: {OWNERSHIP}\n",
                self.plan.session_id, self.state.phase
            );
            if let Some(error) = &self.state.error {
                text.push_str(&format!("error: {}: {}\n", error.code, error.message));
            }
            for process in &self.state.processes {
                text.push_str(&format!(
                    "{} {} pid {}: exit {:?}{}\n",
                    process.role,
                    process.instance,
                    process.pid,
                    process.exit_code,
                    if process.terminated {
                        " (ended by nosblox)"
                    } else {
                        ""
                    }
                ));
            }
            for note in &self.state.notes {
                text.push_str(&format!("note: {note}\n"));
            }
            let _ = util::atomic_write(&self.plan.session_dir.join("session.log"), text.as_bytes());
            // The terminal state is published last, after the summary exists.
            self.save();
        }
    }

    pub(super) fn host(data_dir: &Path, session_dir: &Path) -> Result<()> {
        let plan = load_plan(data_dir, session_dir)?;
        let mut state = SessionState::starting(&plan);
        write_state(&plan, &state)?;
        let name = wide(plan.job_name.as_ref())?;
        let job = match unsafe { CreateJobObjectW(None, PCWSTR(name.as_ptr())) } {
            Ok(job) if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS => {
                drop(Handle(job));
                Err(Error::new(
                    "SESSION_RECORD",
                    "The session Job already exists; refusing to adopt it",
                ))
            }
            Ok(job) => Ok(Handle(job)),
            Err(error) => Err(api(error)),
        };
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                state.phase = Phase::Failed;
                state.error = Some(StateError {
                    code: error.code.into(),
                    message: error.message.clone(),
                });
                let _ = write_state(&plan, &state);
                return Err(error);
            }
        };
        let mut host = Host {
            plan: &plan,
            state,
            job,
            processes: vec![],
            environment: vec![],
            terminated: false,
            _locks: vec![],
        };
        let result = host.run(data_dir);
        if let Err(error) = &result {
            host.state.error = Some(StateError {
                code: error.code.into(),
                message: error.message.clone(),
            });
            host.save();
            if let Err(cleanup) = host.end(&error.to_string()) {
                host.note(format!("Ending the session failed: {cleanup}"));
            }
        }
        host.finish();
        result
    }
}
