//! P4.5 supervised multi-role port sessions (docs/design/ports-m4.md: slice 1's
//! one-PC session, run from the prepared folder since slice 2, JF1; the lobby
//! host and the joiner of slice 2, JF2 and JF3).
//!
//! A session has three parts:
//! - `plan_session` checks everything before anything starts (runtime outputs on
//!   disk, native approval, blocklist, content files, the imported prepared folder,
//!   its world arguments and the receipt's cross-check; for a joiner also the
//!   invite's rev and prepared digest) and builds the exact processes, arguments
//!   and files. It writes nothing.
//! - `start` (or `start_joiner`, which first writes the invite's code into a new,
//!   user-only `join-code.token`) creates the session folder, writes `plan.json`,
//!   starts a separate session host process (through the caller) and returns once
//!   the host reports the session up. The CLI may then exit.
//! - `host_session` runs in that host. It owns one named Job Object and runs
//!   `t6-prepare verify` (exit 0 required) first. Then, per kind:
//!   - Play: userinfo files, the server, readiness, the launch file, two clients;
//!   - lobby host: user-only token, code and userinfo files, the protocol probe,
//!     the server on `<lan ip>:0`, readiness on that IP, the launch file, one host
//!     window, then the user-only invite (`join-invite.json`);
//!   - joiner: the protocol probe (equal to the invite's), the identity-only
//!     server, userinfo and launch file (server = the invite address), one joiner
//!     window whose outcome it reads from its stdout lines and connected marker.
//!
//!   It records every exit until the Job is empty. At the end of a lobby host or
//!   joiner session it scans the session folder for the code (`codeScan`), then
//!   deletes the secret files.
//!
//! `stop` (any later process) writes the port's own shutdown file with the
//! per-session token, waits a bounded time, then ends the Job Object. A joiner has
//! no stop file (`t6-client`), so its Job is ended at once.
//!
//! The port owns simulation and networking; nosblox only starts and stops
//! processes and reads or writes the declared files. The Job has no
//! kill-on-close limit, so neither CLI exit nor host exit kills the session.

mod ownership;
mod status;
mod view;
pub use status::{
    ContentStatus, HostStatus, PortStatus, RuntimeStatus, SessionPresence, port_readiness,
    port_status, session_presence, verify_content_folder,
};
pub use view::{Lobby, LobbyPhase, LobbyPlayer};
pub(crate) use view::{observed_connection, wait_for_observation};

use crate::{
    Error, Result,
    catalog::{self, GeneratedFile, Package, Port, Role},
    ports::{
        active,
        control::{self, Connection},
        join::{self, JoinInvite, JoinOutcome, JoinRequest},
        prepared, secret,
    },
    trust::{NativeArtifact, TrustStore},
    util,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const RUNTIME_SCHEMA: &str = "nosblox-port-runtime/v1";
pub const PLAN_SCHEMA: &str = "nosblox-port-session-plan/v1";
pub const STATE_SCHEMA: &str = "nosblox-port-session-state/v1";
pub const POINTER_SCHEMA: &str = "nosblox-port-current-session/v1";
/// BO2Rust `t6-session` shutdown request (main.rs:1366-1390 at 26e88487).
pub const SHUTDOWN_SCHEMA: &str = "t6-session/shutdown-v1";
/// The only runnable content mode (ports-m4.md SD1).
pub const CONTENT_MODE: &str = catalog::PREPARED_ROOT_MODE;
/// `world.world_kind` the server reports for owned FastFile collision (launcher-prepare §5 item 7).
pub const OWNED_FASTFILE_WORLD: &str = "owned_fastfile_clipmap";
pub const MAX_READY_BYTES: u64 = 64 * 1024;
/// `t6-client` reads at most 1 KiB of a userinfo file.
pub const MAX_USERINFO_BYTES: usize = 1024;
/// Fallback in-game names (ports-m4.md SD12): seat `a` and `b` of Play, used when the
/// player has no usable nosblox name.
pub const SEAT_NAMES: [&str; 2] = ["Host", "Guest"];
/// The longest in-game name nosblox writes (SD12, 2026-11-30). BO2Rust's
/// `t6_types::clean_name` keeps up to 31 bytes; 24 ASCII characters fit inside it.
pub const MAX_PLAYER_NAME_CHARS: usize = 24;

/// The player's nosblox name as a `t6-userinfo/v1` name (SD12, 2026-11-30). The text is
/// untrusted: only printable ASCII is kept, without `\`, `"` and `^` (BO2Rust colour
/// escapes); any whitespace becomes one space; the result is trimmed and cut to
/// [`MAX_PLAYER_NAME_CHARS`]. A subset of BO2Rust's own `clean_name`, so the game shows
/// it unchanged. None when nothing is left. Idempotent: a clean name maps to itself.
pub fn player_name(raw: &str) -> Option<String> {
    let mut name = String::new();
    for c in raw.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if !(' '..='~').contains(&c) || matches!(c, '\\' | '"' | '^') {
            continue;
        }
        if c == ' ' && (name.is_empty() || name.ends_with(' ')) {
            continue;
        }
        name.push(c);
    }
    let name: String = name.chars().take(MAX_PLAYER_NAME_CHARS).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}
pub const MIN_TICK_DURATION_US: u32 = 1_000;
pub const MAX_TICK_DURATION_US: u32 = 1_000_000;
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(180);
/// `t6-client --protocol-version` must answer within 10 s (JF2 step 3).
pub const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_STOP_GRACE: Duration = Duration::from_secs(15);
/// `t6-client/connected-v1` markers are at most 64 KiB.
pub const MAX_CONNECTED_BYTES: u64 = 64 * 1024;
/// The joiner's client stdout is read line by line; longer lines are skipped.
const MAX_CLIENT_LINE: usize = 16 * 1024;
/// At most this much new client stdout is read per poll.
const MAX_STDOUT_READ: usize = 1024 * 1024;
/// The probe prints one short line.
const MAX_PROBE_STDOUT: u64 = 1024;
/// A joiner's stop request: nosblox's own flag in the session folder (no port reads it).
const JOINER_STOP_FILE: &str = "shutdown.json";
/// Exit code given to processes still running when nosblox ends the Job.
#[cfg(not(unix))]
pub const TERMINATED_EXIT_CODE: u32 = 1;
/// On Unix: ended with `SIGKILL`, read as `128 + 9`.
#[cfg(unix)]
pub const TERMINATED_EXIT_CODE: u32 = 137;
/// The manifest role that runs `t6-client --protocol-version`.
pub const PROBE_ROLE: &str = "protocol-probe";
pub const OWNERSHIP: &str = "t6-prepare verify, the protocol probe, the server and clients started by nosblox, and their Job-inherited descendants; nothing else";
/// How long `start` waits for the host beyond the verify and readiness bounds.
const HOST_MARGIN: Duration = Duration::from_secs(60);
/// How long the host and `stop` wait for a terminated Job to empty.
const TERMINATE_WAIT: Duration = Duration::from_secs(10);
const MAX_STATE_BYTES: u64 = 1024 * 1024;
const POLL: Duration = Duration::from_millis(50);
/// Written by `stop` just before it ends the Job Object.
const JOB_ENDED_MARKER: &str = "job-ended";

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// `t6-prepare verify` before anything else starts (JF1: 300 s).
    pub verify: Duration,
    /// `t6-client --protocol-version` (lobby host and joiner: 10 s).
    pub probe: Duration,
    /// The server's readiness file, or the joiner's identity-only run (180 s).
    pub ready: Duration,
    pub stop_grace: Duration,
}
impl Default for Timeouts {
    fn default() -> Self {
        Self {
            verify: prepared::DEFAULT_VERIFY_TIMEOUT,
            probe: DEFAULT_PROBE_TIMEOUT,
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
    /// `D/ports/<package>`.
    pub fn port_dir(&self) -> PathBuf {
        self.data_dir.join("ports").join(&self.package)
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

pub(crate) fn port_of(package: &Package) -> Result<&Port> {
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
pub(crate) fn verify_outputs(layout: &Layout, record: &RuntimeRecord) -> Result<PathBuf> {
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

/// Read-only recheck of exactly the selected manifest's recorded build outputs.
pub fn verify_built_runtime(package: &Package, data_dir: &Path) -> Result<usize> {
    let port = package
        .port
        .as_ref()
        .ok_or_else(|| Error::new("PORT_NOT_EXECUTABLE", "Not a port"))?;
    let layout = Layout::new(data_dir, &package.id)?;
    let record = read_runtime(&layout, port)?;
    verify_outputs(&layout, &record)?;
    Ok(record.outputs.len())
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

pub(crate) fn check_runtime_blocklist(data_dir: &Path, artifacts: &[NativeArtifact]) -> Result<()> {
    let hashes = artifacts
        .iter()
        .map(|artifact| artifact.sha256.clone())
        .collect::<Vec<_>>();
    TrustStore::new(data_dir)?.check_hashes(&hashes)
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

pub(crate) fn checked_game_dir(game_dir: Option<&Path>) -> Result<PathBuf> {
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
// Session plan

/// What a session runs (ports-m4.md SD5, JF2 and JF3). Serialized as the desktop's
/// `PortSession.kind`: `play`, `host` or `join`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionKind {
    /// One PC: a server and two loopback clients (slice 1's barrier).
    Play,
    /// Host for friends: a lobby server on this PC's LAN address and one window.
    #[serde(rename = "host")]
    LobbyHost,
    /// Join a friend's lobby from an invite: an identity build and one window.
    #[serde(rename = "join")]
    Joiner,
}

/// What `plan_session` plans.
#[derive(Clone, Copy, Debug)]
pub enum SessionRequest<'a> {
    Play,
    /// `--lan-address`: RFC1918, or loopback for the CLI and fixtures (SD5).
    LobbyHost {
        lan: Ipv4Addr,
    },
    /// The friend's `nosblox-port-join/v1` (stdin); its code never enters the plan.
    Joiner {
        request: &'a JoinRequest,
    },
}

/// Lobby host files (JF2). The secret files' contents never enter the plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LobbyPlan {
    /// The server binds `<bind>:0` and must report this IP.
    pub bind: Ipv4Addr,
    pub host_token_file: PathBuf,
    pub join_code_file: PathBuf,
    pub invite_file: PathBuf,
    /// The host window's `t6-client/connected-v1` marker ("lobby open").
    pub connected_file: PathBuf,
}

/// Joiner data from the invite, without its code (JF3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinPlan {
    /// The host's address: the launch file's `server` and the marker's expected server.
    pub address: SocketAddrV4,
    /// The host's protocol; the local probe must print the same number.
    pub protocol: u16,
    /// Written new and user-only by `start_joiner` before the session host starts.
    pub join_code_file: PathBuf,
    pub connected_file: PathBuf,
    /// The Nostr invite the request named (`inviteId`): the diagnostics `corr` of
    /// this session, never a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
}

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

/// Where one `t6-mp-client-launch/v1` member's value comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum LaunchValue {
    /// Fixed at planning: the schema id, or a checked receipt member with its
    /// paths expanded.
    Literal { value: serde_json::Value },
    /// The server address nosblox chose (Play: the readiness `address`).
    Server,
    /// A readiness `baseline` member; `secondary` is left out when absent.
    Baseline { field: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchField {
    pub key: String,
    pub value: LaunchValue,
}

/// A `t6-userinfo/v1` file the host creates before the clients start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserinfoFile {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPlan {
    pub schema: String,
    pub package: String,
    pub rev: String,
    pub kind: SessionKind,
    pub content_mode: String,
    pub session_id: String,
    pub job_name: String,
    pub game_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub save_dir: PathBuf,
    pub session_dir: PathBuf,
    /// The server's readiness file; a joiner's `identity.json`.
    pub ready_file: PathBuf,
    pub launch_file: PathBuf,
    /// The port's shutdown file; a joiner's is nosblox's own stop flag.
    pub shutdown_file: PathBuf,
    /// 32 lowercase hex, fresh per session. Only in the session's plan.json.
    pub shutdown_token: String,
    /// `t6-prepare verify`, the host's first step.
    pub verify: ProcessSpec,
    /// `t6-client --protocol-version` (lobby host and joiner).
    #[serde(default)]
    pub probe: Option<ProcessSpec>,
    /// Play: `server`; lobby host: `server-lobby-host`; joiner: `server-identity-only`.
    pub server: ProcessSpec,
    pub clients: Vec<ProcessSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playtest: Option<super::playtest::Role>,
    #[serde(default)]
    pub lobby: Option<LobbyPlan>,
    #[serde(default)]
    pub join: Option<JoinPlan>,
    pub userinfo: Vec<UserinfoFile>,
    pub launch_fields: Vec<LaunchField>,
    pub outputs: Vec<RuntimeOutput>,
    pub artifacts: Vec<NativeArtifact>,
    /// The imported folder's identity (JF1) and its exact receipt bytes.
    pub prepared_digest: String,
    pub receipt_sha256: String,
    /// Readiness identity: the receipt's hashes of the world's --profile and --transform.
    pub profile_sha256: String,
    pub transform_sha256: String,
    pub world_kind: String,
    pub verify_timeout_ms: u64,
    #[serde(default)]
    pub probe_timeout_ms: u64,
    pub ready_timeout_ms: u64,
    pub stop_grace_ms: u64,
}

impl SessionPlan {
    /// This PC's player is seat `a` (Play), the lobby host's or the joiner's one window:
    /// its in-game name becomes the cleaned `raw` (SD12, 2026-11-30). With no usable
    /// name the seat name stays. Play's seat `b` stays `Guest`.
    pub fn with_player_name(mut self, raw: Option<&str>) -> Self {
        if let (Some(name), Some(file)) = (raw.and_then(player_name), self.userinfo.first_mut()) {
            file.name = name;
        }
        self
    }

    /// Exactly what `start` runs, with the token redacted.
    pub fn describe(&self) -> Vec<String> {
        let what = match (&self.kind, &self.lobby, &self.join) {
            (SessionKind::LobbyHost, Some(lobby), _) => format!(
                "host for friends from the {} folder on {}, one window, two seats; Windows may ask once to allow t6-session (it runs from one fixed path, so updates do not ask again)",
                self.content_mode, lobby.bind
            ),
            (SessionKind::Joiner, _, Some(join)) => format!(
                "join the host at {} from the {} folder, one window",
                join.address, self.content_mode
            ),
            _ => format!("Play from the {} folder, loopback only", self.content_mode),
        };
        let mut lines = vec![
            format!(
                "Session {} for {} at {} ({what})",
                self.session_id, self.package, self.rev
            ),
            format!(
                "Black Ops 2 folder (read only): {}",
                self.game_dir.display()
            ),
            format!(
                "Prepared folder (read only, verified first): {} (digest {})",
                self.assets_dir.display(),
                self.prepared_digest
            ),
            format!("Session folder: {}", self.session_dir.display()),
        ];
        let show = |spec: &ProcessSpec| {
            format!(
                "{} {}: {} {}",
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
            )
        };
        lines.push(format!(
            "First run {}; nothing else starts unless it exits 0 within {} s",
            show(&self.verify),
            self.verify_timeout_ms / 1000
        ));
        let userinfo = self
            .userinfo
            .iter()
            .map(|file| format!("{} ({})", file.path.display(), file.name))
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(lobby) = &self.lobby {
            lines.push(format!(
                "Then create new, readable only by you: {}, {} (a fresh join code) and {}; their contents are never shown",
                lobby.host_token_file.display(),
                lobby.join_code_file.display(),
                userinfo
            ));
        }
        if let Some(probe) = &self.probe {
            lines.push(format!(
                "Then run {}; it must print T6_PROTOCOL <n> within {} s{}",
                show(probe),
                self.probe_timeout_ms / 1000,
                match &self.join {
                    Some(join) => format!(" and n must equal the host's {}", join.protocol),
                    None => String::new(),
                }
            ));
        }
        match (&self.kind, &self.join) {
            (SessionKind::Joiner, Some(join)) => {
                lines.push(format!(
                    "Build this PC's world identity (about 1-2 minutes, at most {} s): {}",
                    self.ready_timeout_ms / 1000,
                    show(&self.server)
                ));
                for spec in &self.clients {
                    lines.push(format!("Start {}", show(spec)));
                }
                lines.push(format!(
                    "The window starts after {} is valid; nosblox writes {} (server {}) and {}. The join code is only in {}, written new and readable only by you before the session starts",
                    self.ready_file.display(),
                    self.launch_file.display(),
                    join.address,
                    userinfo,
                    join.join_code_file.display()
                ));
                lines.push(format!(
                    "Outcome: {} naming {} (admitted) or the window's CLIENT_JOIN FAILED lines",
                    join.connected_file.display(),
                    join.address
                ));
            }
            _ => {
                for spec in std::iter::once(&self.server).chain(&self.clients) {
                    lines.push(format!("Start {}", show(spec)));
                }
                match &self.lobby {
                    Some(lobby) => {
                        lines.push(format!(
                            "The window starts after {} reports {} with a port; nosblox writes {}",
                            self.ready_file.display(),
                            lobby.bind,
                            self.launch_file.display()
                        ));
                        lines.push(format!(
                            "Then nosblox writes the invite {} (readable only by you; only `port-invite` prints it). The lobby is open once {} appears",
                            lobby.invite_file.display(),
                            lobby.connected_file.display()
                        ));
                    }
                    None => lines.push(format!(
                        "Clients start after {} reports a loopback address; nosblox writes {} and {}",
                        self.ready_file.display(),
                        self.launch_file.display(),
                        userinfo
                    )),
                }
            }
        }
        if self.kind != SessionKind::Play {
            lines.push(
                "At the end nosblox scans the session folder for the join code and deletes the secret files"
                    .into(),
            );
        }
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

fn port_role<'a>(port: &'a Port, id: &str) -> Result<&'a Role> {
    port.roles
        .iter()
        .find(|role| role.id == id)
        .ok_or_else(|| Error::new("PORT_CONTRACT", format!("The manifest has no {id} role")))
}

/// The one generated file of `schema` that `role` produces (`produced`) or consumes.
fn generated<'a>(
    port: &'a Port,
    schema: &str,
    role: &str,
    produced: bool,
) -> Result<&'a GeneratedFile> {
    port.generated_files
        .iter()
        .find(|file| {
            file.schema == schema
                && if produced {
                    file.producer == role
                } else {
                    file.consumers.iter().any(|consumer| consumer == role)
                }
        })
        .ok_or_else(|| {
            Error::new(
                "PORT_CONTRACT",
                format!("The manifest declares no {schema} file for {role}"),
            )
        })
}

struct Roots {
    game: PathBuf,
    assets: PathBuf,
    session: PathBuf,
    save: PathBuf,
    runtime: PathBuf,
    /// The receipt's world, spliced and checked (prepared::expand_world).
    world: Vec<String>,
    /// `{bind}` of the lobby host server: `<lan ip>:0`.
    bind: Option<String>,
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
    fn tokens(&self) -> prepared::Tokens<'_> {
        prepared::Tokens {
            prepared: &self.assets,
            game: &self.game,
            session: &self.session,
        }
    }
    /// A role's validated arguments (catalog::templates) for one instance: `{world}`
    /// becomes the world's arguments and `{slot}` the instance's seat.
    fn args(&self, args: &[String], slot: Option<&str>) -> Result<Vec<String>> {
        let mut out = Vec::with_capacity(args.len() + self.world.len());
        for arg in args {
            if arg == "{world}" {
                out.extend(self.world.iter().cloned());
            } else if arg == "{bind}" {
                out.push(self.bind.clone().ok_or_else(|| {
                    Error::new(
                        "PORT_CONTRACT",
                        "{bind} is only available to the lobby host",
                    )
                })?);
            } else {
                out.push(self.expand(arg, slot)?);
            }
        }
        Ok(out)
    }
    fn expand(&self, arg: &str, slot: Option<&str>) -> Result<String> {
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
                format!("{{{name}}} is not available in port sessions"),
            )
        })?;
        let tail = match slot {
            Some(slot) if name == "session_dir" => tail.replace(catalog::SLOT_PLACEHOLDER, slot),
            _ => tail.to_owned(),
        };
        let path = self.path(root, &tail)?;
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
        prepared::join_rel(root, rel)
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

/// `t6-mp-client-launch/v1` members from the manifest mapping (catalog::launch_fields);
/// the receipt's static members are checked and expanded here.
fn launch_fields(
    file: &GeneratedFile,
    receipt: &prepared::Receipt,
    tokens: &prepared::Tokens,
) -> Result<Vec<LaunchField>> {
    let mapping = file
        .fields
        .as_object()
        .ok_or_else(|| Error::new("PORT_CONTRACT", "Launch fields must be an object"))?;
    let mut members =
        prepared::client_launch_members(receipt, &prepared::receipt_keys(&file.fields), tokens)?;
    mapping
        .iter()
        .map(|(key, source)| {
            let source = source.as_str().unwrap_or_default();
            let value = if key == "schema" {
                LaunchValue::Literal {
                    value: catalog::LAUNCH_SCHEMA.into(),
                }
            } else if source == catalog::LAUNCH_SERVER_SOURCE {
                LaunchValue::Server
            } else if source == catalog::LAUNCH_RECEIPT_SOURCE {
                LaunchValue::Literal {
                    value: members.remove(key).ok_or_else(|| {
                        Error::new("PORT_CONTRACT", format!("No receipt value for {key}"))
                    })?,
                }
            } else if let Some(field) = source.strip_prefix("baseline.") {
                LaunchValue::Baseline {
                    field: field.to_owned(),
                }
            } else {
                return Err(Error::new(
                    "PORT_CONTRACT",
                    format!("Unknown launch source {source:?}"),
                ));
            };
            Ok(LaunchField {
                key: key.clone(),
                value,
            })
        })
        .collect()
}

/// The single `<flag> <value>` pair in `args`; none or several give `None`.
fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut values = args
        .windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str());
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

/// Secret files have fixed names in the session folder (ports-m4.md JF0).
fn require_session_file(role: &Role, args: &[String], flag: &str, name: &str) -> Result<()> {
    if flag_value(args, flag) != Some(format!("{{session_dir}}/{name}").as_str()) {
        return Err(Error::new(
            "PORT_CONTRACT",
            format!(
                "Role {} must pass {flag} {{session_dir}}/{name} exactly once",
                role.id
            ),
        ));
    }
    Ok(())
}

/// Flags that carry a secret file's path.
const SECRET_FLAGS: [&str; 3] = [
    "--lobby-host-token-file",
    "--join-token-file",
    "--join-code-file",
];

/// Checks everything and builds the exact session; writes nothing. A joiner's
/// request must name this PC's runtime rev (`REV_MISMATCH`) and prepared digest
/// (`PREPARED_MISMATCH`); its code never enters the plan.
pub fn plan_session(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
    request: &SessionRequest,
    timeouts: Timeouts,
) -> Result<SessionPlan> {
    let started = Instant::now();
    let result = plan_checked(package, data_dir, game_dir, request, timeouts);
    let (kind, corr, address) = match request {
        SessionRequest::Play => ("play", None, None),
        SessionRequest::LobbyHost { lan } => ("host", None, Some(lan.to_string())),
        SessionRequest::Joiner { request } => (
            "join",
            request.invite_id(),
            Some(request.invite().address().to_string()),
        ),
    };
    match &result {
        Ok(plan) => super::diag::session(
            nosblox_diag::Level::Info,
            "session.plan",
            plan,
            serde_json::json!({
                "package": package.id, "rev": super::diag::short(&plan.rev),
                "prepared": super::diag::short(&plan.prepared_digest),
                "address": address, "clients": plan.clients.len(),
                "protocol": plan.join.as_ref().map(|join| join.protocol),
                "ok": true, "ms": super::diag::ms(started),
            }),
        ),
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["package"] = package.id.clone().into();
            fields["kind"] = kind.into();
            fields["address"] = address.into();
            fields["ok"] = false.into();
            fields["ms"] = super::diag::ms(started).into();
            nosblox_diag::warn("session.plan", corr, fields);
        }
    }
    result
}

fn plan_checked(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
    request: &SessionRequest,
    timeouts: Timeouts,
) -> Result<SessionPlan> {
    plan_for_role(package, data_dir, game_dir, Some(request), timeouts)
}

/// No public recipe or disk input can select the private guest variant.
fn plan_for_role(
    package: &Package,
    data_dir: &Path,
    game_dir: Option<&Path>,
    request: Option<&SessionRequest>,
    timeouts: Timeouts,
) -> Result<SessionPlan> {
    let kind = match request {
        Some(SessionRequest::Play) => SessionKind::Play,
        Some(SessionRequest::LobbyHost { lan }) => {
            join::lan_address(&lan.to_string())?;
            SessionKind::LobbyHost
        }
        Some(SessionRequest::Joiner { .. }) | None => SessionKind::Joiner,
    };
    let port = port_of(package)?;
    super::release::admit_port_games(package, &catalog::Registry::bundled()?)?;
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
    if let Some(SessionRequest::Joiner { request }) = request
        && request.rev() != record.rev
    {
        return Err(Error::new(
            "REV_MISMATCH",
            format!(
                "The host runs BO2Rust {}; this PC has {}. Use the same BO2Rust version.",
                request.rev(),
                record.rev
            ),
        ));
    }
    let runtime = verify_outputs(&layout, &record)?;
    let artifacts: Vec<_> = record
        .outputs
        .iter()
        .map(|output| output_artifact(port, output))
        .collect();
    check_runtime_blocklist(data_dir, &artifacts)?;
    let folder = prepared::read_imported(&layout)?;
    let receipt = &folder.receipt;
    let digest = prepared::prepared_digest(receipt);
    if let Some(SessionRequest::Joiner { request }) = request
        && request.prepared() != digest
    {
        return Err(Error::new(
            "PREPARED_MISMATCH",
            format!(
                "The host's prepared folder has digest {}; this PC's has {digest}. Import the same folder.",
                request.prepared()
            ),
        ));
    }
    let data = data_dir.canonicalize()?;
    if game.starts_with(&data) || data.starts_with(&game) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "The nosblox data folder and the Black Ops 2 folder must not contain each other",
        ));
    }

    let (server_id, client_id) = match kind {
        SessionKind::Play => ("server", catalog::SLOT_ROLE),
        SessionKind::LobbyHost => ("server-lobby-host", "client-lobby-host"),
        SessionKind::Joiner => ("server-identity-only", "client-joiner"),
    };
    let verify = prepared::verify_role(port)?;
    let server = port_role(port, server_id)?;
    let client = port_role(port, client_id)?;
    let probe = match kind {
        SessionKind::Play => None,
        _ => Some(port_role(port, PROBE_ROLE)?),
    };
    let ready_schema = match kind {
        SessionKind::Joiner => catalog::IDENTITY_SCHEMA,
        _ => catalog::READY_SCHEMA,
    };
    let ready = generated(port, ready_schema, &server.id, true)?;
    let launch = generated(port, catalog::LAUNCH_SCHEMA, &client.id, false)?;
    let userinfo = generated(port, catalog::USERINFO_SCHEMA, &client.id, false)?;
    let connected = match kind {
        SessionKind::Play => None,
        _ => Some(generated(
            port,
            catalog::CONNECTED_SCHEMA,
            &client.id,
            true,
        )?),
    };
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
    if let Some(connected) = connected
        && flag_value(client_args, "--connected")
            != Some(format!("{{session_dir}}/{}", connected.path).as_str())
    {
        return Err(Error::new(
            "PORT_CONTRACT",
            "The window must write the declared connected marker",
        ));
    }
    let mut names: Vec<&str> = vec![&ready.path, &launch.path];
    names.extend(connected.map(|file| file.path.as_str()));
    if names.iter().any(|path| path.contains(['/', '{'])) {
        return Err(Error::new(
            "PORT_CONTRACT",
            "The readiness, launch and connected files are fixed names in the session folder",
        ));
    }
    let shutdown = match kind {
        SessionKind::Joiner => {
            if server_args.iter().any(|arg| arg == "{shutdown_token}")
                || flag_value(server_args, "--shutdown").is_some()
            {
                return Err(Error::new(
                    "PORT_CONTRACT",
                    "The identity-only server takes no shutdown file or token",
                ));
            }
            JOINER_STOP_FILE.to_owned()
        }
        _ => shutdown_rel(server_args)?,
    };
    if client_args.iter().any(|arg| arg == "{shutdown_token}") {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Only the server receives the shutdown token",
        ));
    }
    match kind {
        SessionKind::LobbyHost => {
            require_session_file(
                server,
                server_args,
                "--lobby-host-token-file",
                secret::LOBBY_TOKEN_FILE,
            )?;
            require_session_file(
                server,
                server_args,
                "--join-token-file",
                secret::JOIN_CODE_FILE,
            )?;
            require_session_file(
                client,
                client_args,
                "--join-code-file",
                secret::JOIN_CODE_FILE,
            )?;
            require_session_file(
                client,
                client_args,
                "--lobby-host-token-file",
                secret::LOBBY_TOKEN_FILE,
            )?;
        }
        SessionKind::Joiner => {
            require_session_file(
                client,
                client_args,
                "--join-code-file",
                secret::JOIN_CODE_FILE,
            )?;
            if server_args
                .iter()
                .chain(client_args)
                .any(|arg| arg == "--lobby-host-token-file" || arg == "--join-token-file")
            {
                return Err(Error::new(
                    "PORT_CONTRACT",
                    "A joiner never holds the lobby host token or serves a join code",
                ));
            }
        }
        SessionKind::Play => {
            if server_args
                .iter()
                .chain(client_args)
                .any(|arg| SECRET_FLAGS.contains(&arg.as_str()))
            {
                return Err(Error::new(
                    "PORT_CONTRACT",
                    "Play sessions have no join code or lobby host token",
                ));
            }
        }
    }
    let mut session_names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    session_names.push(shutdown.clone());
    let distinct: BTreeSet<String> = session_names
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    if distinct.len() != session_names.len()
        || session_names.iter().any(|name| {
            [
                "plan.json",
                "state.json",
                "session.log",
                "logs",
                JOB_ENDED_MARKER,
            ]
            .iter()
            .chain(secret::SECRET_FILES.iter())
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        })
    {
        return Err(Error::new(
            "PORT_CONTRACT",
            "Session files must have distinct names",
        ));
    }
    match kind {
        SessionKind::Play if client.count as usize > catalog::SLOTS.len() => {
            return Err(Error::new("PORT_CONTRACT", "Play has two client seats"));
        }
        SessionKind::LobbyHost | SessionKind::Joiner if client.count != 1 => {
            return Err(Error::new(
                "PORT_CONTRACT",
                "The lobby host and the joiner open one window",
            ));
        }
        _ => {}
    }

    let session_id = util::unique_id();
    let session = child_path(data_dir)?
        .join("ports")
        .join(&package.id)
        .join("sessions")
        .join(&session_id);
    let bind = match request {
        Some(SessionRequest::LobbyHost { lan }) => Some(format!("{lan}:0")),
        _ => None,
    };
    let mut roots = Roots {
        game: child_path(&game)?,
        assets: child_path(&folder.dir)?,
        save: child_path(data_dir)?
            .join("ports")
            .join(&package.id)
            .join("saves"),
        runtime: child_path(&runtime)?,
        session,
        world: vec![],
        bind: bind.clone(),
    };
    roots.world = prepared::expand_world(
        &receipt.launch.world,
        &roots.tokens(),
        &prepared::reserved_session_names(port),
    )?;
    // Every role runs from the rev-independent launch folder (`active/`), which
    // `start` fills with this rev's approved outputs; one firewall rule fits all revs.
    let launch_root = active::root_of(&roots.runtime)?;
    let exe = |role: &Role| roots.path(&launch_root, &format!("/{}", role.exe.path));
    // macOS: the windows run from the client's app bundle in the same folder, so the
    // system (and computer-use agents) sees them as an app (ports-m4.md P4.3).
    let client_exe = match active::client_bundle(&package.id, port)
        .filter(|bundle| bundle.output == client.exe.path)
    {
        Some(bundle) => roots.path(&launch_root, &format!("/{}", bundle.executable))?,
        None => exe(client)?,
    };
    let verify_spec = ProcessSpec {
        role: verify.id.clone(),
        instance: 1,
        exe: exe(verify)?,
        args: prepared::verify_args(verify, &roots.assets, &roots.game)?,
    };
    // SD2: the receipt's own recipe for each role must expand to the same arguments.
    let values = |slot: Option<&'static str>| prepared::RoleValues {
        tokens: roots.tokens(),
        slot,
        bind: bind.as_deref(),
    };
    let probe_spec = match probe {
        Some(role) => {
            let spec = ProcessSpec {
                role: role.id.clone(),
                instance: 1,
                exe: exe(role)?,
                args: roots.args(role_args(role, &mode.id), None)?,
            };
            prepared::check_drift(receipt, role, &spec.args, &values(None))?;
            Some(spec)
        }
        None => None,
    };
    let server_spec = ProcessSpec {
        role: server.id.clone(),
        instance: 1,
        exe: exe(server)?,
        args: roots.args(server_args, None)?,
    };
    prepared::check_drift(receipt, server, &server_spec.args, &values(None))?;
    // Seat a and b for Play; the lobby host is Host and a joiner Guest (SD12).
    let seats: Vec<(Option<&'static str>, &str)> = match kind {
        SessionKind::Play => catalog::SLOTS
            .iter()
            .take(client.count as usize)
            .zip(SEAT_NAMES)
            .map(|(slot, name)| (Some(*slot), name))
            .collect(),
        SessionKind::LobbyHost => vec![(None, SEAT_NAMES[0])],
        SessionKind::Joiner => vec![(None, SEAT_NAMES[1])],
    };
    let mut client_specs = vec![];
    let mut userinfo_files = vec![];
    for (index, (slot, name)) in seats.into_iter().enumerate() {
        let spec = ProcessSpec {
            role: client.id.clone(),
            instance: index as u32 + 1,
            exe: client_exe.clone(),
            args: roots.args(client_args, slot)?,
        };
        prepared::check_drift(receipt, client, &spec.args, &values(slot))?;
        client_specs.push(spec);
        let rel = match slot {
            Some(slot) => userinfo.path.replace(catalog::SLOT_PLACEHOLDER, slot),
            None if userinfo.path.contains(['/', '{']) => {
                return Err(Error::new(
                    "PORT_CONTRACT",
                    "The window's userinfo file is a fixed name in the session folder",
                ));
            }
            None => userinfo.path.clone(),
        };
        userinfo_files.push(UserinfoFile {
            path: Roots::join(&roots.session, &rel)?,
            name: name.to_owned(),
        });
    }
    let launch_fields = launch_fields(launch, receipt, &roots.tokens())?;
    let profile_sha256 = receipt.world_product_sha256("--profile")?;
    let transform_sha256 = receipt.world_product_sha256("--transform")?;
    let connected_file = connected.map(|file| roots.session.join(&file.path));
    let lobby = match (request, &connected_file) {
        (Some(SessionRequest::LobbyHost { lan }), Some(connected)) => Some(LobbyPlan {
            bind: *lan,
            host_token_file: roots.session.join(secret::LOBBY_TOKEN_FILE),
            join_code_file: roots.session.join(secret::JOIN_CODE_FILE),
            invite_file: roots.session.join(secret::INVITE_FILE),
            connected_file: connected.clone(),
        }),
        _ => None,
    };
    let join = match (request, &connected_file) {
        (Some(SessionRequest::Joiner { request }), Some(connected)) => Some(JoinPlan {
            address: request.invite().address(),
            protocol: request.invite().protocol(),
            join_code_file: roots.session.join(secret::JOIN_CODE_FILE),
            connected_file: connected.clone(),
            invite_id: request.invite_id().map(str::to_owned),
        }),
        // Private guest BO2 frontend contract: a syntactically valid local
        // placeholder is required in the launch document but never dialed.
        (None, Some(connected)) => Some(JoinPlan {
            address: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1),
            protocol: 52, // exact reviewed INTERNET_AUTHORITY_PIN protocol
            join_code_file: roots.session.join(secret::JOIN_CODE_FILE),
            connected_file: connected.clone(),
            invite_id: None,
        }),
        _ => None,
    };

    Ok(SessionPlan {
        schema: PLAN_SCHEMA.into(),
        package: package.id.clone(),
        rev: record.rev.clone(),
        kind,
        content_mode: mode.id.clone(),
        job_name: job_name(&package.id, &session_id),
        session_id,
        ready_file: roots.session.join(&ready.path),
        launch_file: roots.session.join(&launch.path),
        shutdown_file: roots.session.join(&shutdown),
        shutdown_token: random_token()?,
        verify: verify_spec,
        probe: probe_spec,
        server: server_spec,
        clients: client_specs,
        playtest: None,
        lobby,
        join,
        userinfo: userinfo_files,
        launch_fields,
        outputs: record.outputs,
        artifacts,
        prepared_digest: digest,
        receipt_sha256: folder.receipt_sha256.clone(),
        profile_sha256,
        transform_sha256,
        world_kind: OWNED_FASTFILE_WORLD.into(),
        game_dir: roots.game,
        assets_dir: roots.assets,
        runtime_dir: roots.runtime,
        save_dir: roots.save,
        session_dir: roots.session,
        verify_timeout_ms: duration_ms(timeouts.verify),
        probe_timeout_ms: duration_ms(timeouts.probe),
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
    secret::random_bytes(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------------------
// Readiness (t6-session/ready-v1, BO2Rust t6-session main.rs:27-34 at 26e88487)

/// The held scorestreak kinds a BO2Rust lobby server with class weapons always
/// reports (t6-session main.rs:1093-1101 at d60deaa7); its frontend clients set the
/// same kinds after admitting class weapons (t6-client launch.rs:169-172).
pub const LOBBY_HELD: [&str; 2] = ["death_machine", "war_machine"];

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
    /// A non-default map; a prepared Raid world has none (launcher-prepare §5 item 7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<serde_json::Value>,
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

/// Which server address a readiness file may report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressRule {
    /// Play: any loopback address with a port.
    Loopback,
    /// The lobby host: exactly the `--lan-address` IP with a nonzero port (JF2 step 4).
    Exact(IpAddr),
}

#[derive(Clone, Debug)]
pub struct ReadinessExpectation {
    pub address: AddressRule,
    /// A lobby host server (`server-lobby-host`); it reports [`LOBBY_HELD`].
    pub lobby: bool,
    pub world_schema: String,
    pub world_kind: String,
    pub profile_sha256: String,
    pub transform_sha256: String,
}
impl ReadinessExpectation {
    pub fn of(plan: &SessionPlan) -> Self {
        Self {
            address: match &plan.lobby {
                Some(lobby) => AddressRule::Exact(IpAddr::V4(lobby.bind)),
                None => AddressRule::Loopback,
            },
            lobby: plan.lobby.is_some(),
            world_schema: catalog::WORLD_SCHEMA.into(),
            world_kind: plan.world_kind.clone(),
            profile_sha256: plan.profile_sha256.clone(),
            transform_sha256: plan.transform_sha256.clone(),
        }
    }
}

/// `t6-client` names a secondary weapon by its asset name (for example `fiveseven_mp`).
fn weapon_name(value: &serde_json::Value) -> bool {
    value.as_str().is_some_and(|name| {
        (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Returns the server address the clients will use: loopback for Play, exactly
/// the LAN IP with a nonzero port for the lobby host.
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
    match expect.address {
        AddressRule::Loopback if !ready.address.ip().is_loopback() || ready.address.port() == 0 => {
            return Err(Error::new(
                "READINESS_ADDRESS",
                format!(
                    "The server reported {}; Play accepts only a loopback address with a port",
                    ready.address
                ),
            ));
        }
        AddressRule::Exact(ip) if ready.address.ip() != ip || ready.address.port() == 0 => {
            return Err(Error::new(
                "READINESS_ADDRESS",
                format!(
                    "The server reported {}; the lobby host must report {ip} with a nonzero port",
                    ready.address
                ),
            ));
        }
        _ => {}
    }
    check_world(&ready.baseline, &ready.world, expect)?;
    Ok(ready.address)
}

/// `t6-session/identity-v1` (`--identity-only true`): the joiner's own baseline and
/// world, the same members a readiness file carries (launcher-prepare §5).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub schema: String,
    pub baseline: ReadyBaseline,
    pub world: ReadyWorld,
}

/// Reads the identity file after its process exited: bounded, strict, complete.
pub fn read_identity(path: &Path) -> Result<Identity> {
    let malformed = |why: String| Error::new("IDENTITY_MALFORMED", why);
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| malformed("The identity-only server wrote no identity file".into()))?;
    if util::reject_link(path).is_err() || !metadata.is_file() {
        return Err(malformed("The identity file is not a regular file".into()));
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(MAX_READY_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_READY_BYTES {
        return Err(malformed(format!(
            "The identity file exceeds {MAX_READY_BYTES} bytes"
        )));
    }
    let identity: Identity = serde_json::from_slice(&bytes).map_err(|error| {
        malformed(format!(
            "identity.json is not {}: {error}",
            catalog::IDENTITY_SCHEMA
        ))
    })?;
    if identity.schema != catalog::IDENTITY_SCHEMA {
        return Err(malformed(format!(
            "Identity schema {:?} is not {}",
            identity.schema,
            catalog::IDENTITY_SCHEMA
        )));
    }
    Ok(identity)
}

/// A window's `t6-client/connected-v1` marker: `None` while absent or still being
/// written; bounded to 64 KiB, never a link.
pub fn read_connected(path: &Path) -> Result<Option<join::ConnectedMarker>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if util::reject_link(path).is_err() || !metadata.is_file() {
        return Err(Error::new(
            "CONNECTED_MALFORMED",
            "The connected marker is not a regular file",
        ));
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(MAX_CONNECTED_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONNECTED_BYTES {
        return Err(Error::new(
            "CONNECTED_MALFORMED",
            format!("The connected marker exceeds {MAX_CONNECTED_BYTES} bytes"),
        ));
    }
    join::parse_connected(&bytes)
}

/// The identity's world and baseline pass the same checks as readiness (JF0).
pub fn check_identity(identity: &Identity, expect: &ReadinessExpectation) -> Result<()> {
    check_world(&identity.baseline, &identity.world, expect)
}

/// World and baseline rules shared by readiness and identity files.
fn check_world(
    baseline: &ReadyBaseline,
    world: &ReadyWorld,
    expect: &ReadinessExpectation,
) -> Result<()> {
    if world.world_kind != expect.world_kind
        || world.schema != expect.world_schema
        || world.map.is_some()
    {
        return Err(Error::new(
            "READINESS_WORLD",
            format!(
                "The server reported world {:?} of kind {:?}{}; {CONTENT_MODE} needs {:?} of kind {:?} without a map",
                world.schema,
                world.world_kind,
                if world.map.is_some() {
                    " with a map"
                } else {
                    ""
                },
                expect.world_schema,
                expect.world_kind
            ),
        ));
    }
    let tick = baseline.tick_duration_us;
    if !(MIN_TICK_DURATION_US..=MAX_TICK_DURATION_US).contains(&tick) {
        return Err(Error::new(
            "READINESS_TICK",
            format!(
                "tick_duration_us {tick} is outside {MIN_TICK_DURATION_US}..={MAX_TICK_DURATION_US}"
            ),
        ));
    }
    let hashes = [
        &baseline.scene_sha256,
        &baseline.world_sha256,
        &baseline.profile_sha256,
        &world.scene_sha256,
        &world.collision_scene_sha256,
        &world.collision_source_sha256,
        &world.transform_sha256,
    ];
    if hashes.iter().any(|hash| !util::valid_hash(hash))
        || world.scene_sha256 != baseline.scene_sha256
        || baseline.profile_sha256 != expect.profile_sha256
        || world.transform_sha256 != expect.transform_sha256
    {
        return Err(Error::new(
            "READINESS_IDENTITY",
            "Readiness hashes do not match the prepared folder's profile and transform",
        ));
    }
    // nosblox hosts use default options (launcher-join D9): only a secondary
    // weapon may reach the clients, through the manifest's launch mapping. A lobby
    // server's held kinds are the fixed default below; frontend clients set the
    // same kinds themselves, so they never pass through the mapping.
    let b = baseline;
    let held_ok = b
        .held
        .as_ref()
        .is_none_or(|held| expect.lobby && *held == serde_json::json!(LOBBY_HELD));
    if b.game_mode.is_some()
        || b.weapon.is_some()
        || !held_ok
        || b.secondary
            .as_ref()
            .is_some_and(|value| !weapon_name(value))
    {
        return Err(Error::new(
            "READINESS_UNSUPPORTED",
            "The server reported a game mode, weapon, held streaks or an invalid secondary that the manifest's launch mapping cannot pass to clients",
        ));
    }
    Ok(())
}

/// `t6-mp-client-launch/v1` from the plan's checked members, the chosen server
/// address and the server's baseline.
pub fn launch_document(
    fields: &[LaunchField],
    server: SocketAddr,
    baseline: &ReadyBaseline,
) -> Result<serde_json::Value> {
    let mut document = serde_json::Map::new();
    for field in fields {
        let value = match &field.value {
            LaunchValue::Literal { value } => value.clone(),
            LaunchValue::Server => server.to_string().into(),
            LaunchValue::Baseline { field } => match field.as_str() {
                "scene_sha256" => baseline.scene_sha256.clone().into(),
                "world_sha256" => baseline.world_sha256.clone().into(),
                "profile_sha256" => baseline.profile_sha256.clone().into(),
                "tick_duration_us" => baseline.tick_duration_us.into(),
                "secondary" => match &baseline.secondary {
                    Some(value) => value.clone(),
                    None => continue,
                },
                other => {
                    return Err(Error::new(
                        "PORT_CONTRACT",
                        format!("Unknown baseline field {other}"),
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
    /// Windows FILETIME from the supervisor's own handle before the process starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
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
    /// Lobby host: the host window's connected marker named the server (JF2 step 6).
    #[serde(default)]
    pub lobby_open: bool,
    /// Joiner: the window's outcome so far, final once it exited (JF3 step 5).
    #[serde(default)]
    pub join: Option<JoinOutcome>,
    /// Lobby host and joiner: `clean` or `found: <files>`, recorded at the end.
    #[serde(default)]
    pub code_scan: Option<String>,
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
            lobby_open: false,
            join: None,
            code_scan: None,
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
        "PREPARED_VERIFY_FAILED",
        "PREPARED_INCOMPLETE",
        "PREPARED_CHANGED",
        "PREPARED_MISSING",
        "PREPARED_INVALID",
        "PORT_CONTRACT",
        "PORT_CONTRACT_DRIFT",
        "PROTOCOL_PROBE_FAILED",
        "DIFFERENT_BUILD",
        "IDENTITY_TIMEOUT",
        "IDENTITY_FAILED",
        "IDENTITY_MALFORMED",
        "SECRET_FILE",
        "TOKEN",
        "UnsupportedWindows",
        "UNSUPPORTED_PLATFORM",
        "PROCESS_WAIT",
        "ELEVATED_LAUNCH",
        "PROCESS_START",
        "PATH_ESCAPE",
        "SESSION_RECORD",
        "SUPERVISOR_WINDOWS",
        "GAME_ENVIRONMENT",
        "LAUNCH_PATH",
        "INTERNET_CONTROLLER_REQUIRED",
        "IO",
    ];
    CODES
        .iter()
        .find(|known| **known == code)
        .copied()
        .unwrap_or("SESSION_FAILED")
}

/// A session that was up and has already ended (a joiner window that closed at
/// once, say) finished without an error after starting every planned client; the
/// host starts clients only after readiness. `start` reports it as up.
fn came_up(plan: &SessionPlan, state: &SessionState) -> bool {
    state.error.is_none()
        && plan.clients.iter().all(|client| {
            state
                .processes
                .iter()
                .any(|process| process.role == client.role && process.instance == client.instance)
        })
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
            .into_iter()
            .chain(plan.userinfo.iter().map(|file| &file.path))
            .chain(plan.lobby.iter().flat_map(|lobby| {
                [
                    &lobby.host_token_file,
                    &lobby.join_code_file,
                    &lobby.invite_file,
                    &lobby.connected_file,
                ]
            }))
            .chain(
                plan.join
                    .iter()
                    .flat_map(|join| [&join.join_code_file, &join.connected_file]),
            )
            .any(|file| file.parent() != Some(plan.session_dir.as_path()))
        || plan.lobby.as_ref().is_some_and(|lobby| {
            lobby.host_token_file.file_name() != Some(secret::LOBBY_TOKEN_FILE.as_ref())
                || lobby.join_code_file.file_name() != Some(secret::JOIN_CODE_FILE.as_ref())
                || lobby.invite_file.file_name() != Some(secret::INVITE_FILE.as_ref())
                || join::lan_address(&lobby.bind.to_string()).is_err()
        })
        || plan.join.as_ref().is_some_and(|join| {
            join.join_code_file.file_name() != Some(secret::JOIN_CODE_FILE.as_ref())
                || join.protocol == 0
        })
        || match plan.kind {
            SessionKind::Play => plan.probe.is_some() || plan.lobby.is_some() || plan.join.is_some(),
            SessionKind::LobbyHost => {
                plan.probe.is_none() || plan.lobby.is_none() || plan.join.is_some()
            }
            SessionKind::Joiner => {
                plan.probe.is_none() || plan.join.is_none() || plan.lobby.is_some()
            }
        }
        // SD12 (2026-11-30): a clean player name; older plans' Host and Guest are clean.
        || plan.userinfo.iter().any(|file| {
            player_name(&file.name).as_deref() != Some(file.name.as_str())
        })
        || !util::valid_hash(&plan.prepared_digest)
        || !util::valid_hash(&plan.receipt_sha256)
        || plan.runtime_dir.canonicalize()?
            != layout
                .existing(&format!("runtime/{}", plan.rev))?
                .canonicalize()?
        || plan.assets_dir.canonicalize()? != layout.existing("assets")?.canonicalize()?
        // Every executable is a recorded output below one launch root; approvals
        // cover exactly the outputs.
        || launch_root(&plan).is_none()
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
    if let Some(role) = plan.playtest {
        role.check_record(&plan)?;
    }
    Ok(plan)
}

/// The folder every executable of `plan` runs from, each one a recorded output
/// below it: the launch folder (`active/`), or the rev's build folder for plans
/// written before it existed.
pub(crate) fn launch_root(plan: &SessionPlan) -> Option<PathBuf> {
    let at_output = |root: &Path, spec: &ProcessSpec| {
        plan.outputs
            .iter()
            .any(|output| Some(spec.exe.clone()) == Roots::join(root, &output.path).ok())
    };
    // The windows run from the app bundle (macOS) or, like every other role, from
    // their output's path.
    let runs_from = |root: &Path, bundle: Option<&active::AppBundle>| {
        [&plan.verify, &plan.server]
            .into_iter()
            .chain(&plan.probe)
            .all(|spec| at_output(root, spec))
            && plan.clients.iter().all(|spec| match bundle {
                Some(bundle) => {
                    Roots::join(root, &bundle.executable).ok().as_ref() == Some(&spec.exe)
                }
                None => at_output(root, spec),
            })
    };
    let active = active::root_of(&plan.runtime_dir).ok()?;
    if runs_from(&active, plan_bundle(plan).as_ref()) {
        Some(active)
    } else if runs_from(&plan.runtime_dir, None) {
        Some(plan.runtime_dir.clone())
    } else {
        None
    }
}

/// macOS: the app bundle in the launch folder that `plan`'s windows run from, if
/// they do. Always `None` where nosblox builds no bundles.
pub(crate) fn plan_bundle(plan: &SessionPlan) -> Option<active::AppBundle> {
    if !active::APP_BUNDLES {
        return None;
    }
    let root = active::root_of(&plan.runtime_dir).ok()?;
    let first = plan.clients.first()?;
    plan.outputs
        .iter()
        .filter_map(|output| active::AppBundle::new(&plan.package, &output.path).ok())
        .find(|bundle| Roots::join(&root, &bundle.executable).ok().as_ref() == Some(&first.exe))
}

/// A session whose Job still has running processes.
pub(crate) struct Running {
    pub(crate) id: String,
    pub(crate) plan: SessionPlan,
    pub(crate) state: Option<SessionState>,
}

fn running(layout: &Layout) -> Result<Option<Running>> {
    let Some((id, dir)) = latest_session(layout)? else {
        return Ok(None);
    };
    let Ok(plan) = load_plan(&layout.data_dir, &dir) else {
        return Ok(None);
    };
    let state = read_state(&dir).ok().flatten();
    if state.as_ref().is_some_and(SessionState::terminal) {
        return Ok(None);
    }
    if active_processes(&plan, &dir)?.unwrap_or(0) == 0 {
        return Ok(None);
    }
    Ok(Some(Running { id, plan, state }))
}

/// The latest session while its Job still has running processes (`control`).
pub(crate) fn running_now(layout: &Layout) -> Result<Option<Running>> {
    let found = running(layout)?;
    if let Some(session) = &found
        && ownership::host_lost(&session.plan.session_dir)?
    {
        return Err(ownership::lost_error());
    }
    Ok(found)
}

/// The id of a session whose Job still has running processes.
pub(crate) fn running_session(layout: &Layout) -> Result<Option<String>> {
    Ok(running(layout)?.map(|running| running.id))
}

/// Most session folders `remove_ended_secrets` looks at.
const MAX_SESSION_FOLDERS: usize = 10_000;

/// Deletes the secret files of every ended session that a crash left behind
/// (ports-m4.md "Stop and cleanup"): its state is terminal or its Job is empty. A
/// folder without `state.json` may be starting right now and is left alone.
/// Best effort; returns the session folders whose files could not be removed.
pub fn remove_ended_secrets(layout: &Layout) -> Vec<PathBuf> {
    let mut left = vec![];
    let Ok(sessions) = layout.existing("sessions") else {
        return left;
    };
    let Ok(entries) = fs::read_dir(&sessions) else {
        return left;
    };
    for entry in entries.flatten().take(MAX_SESSION_FOLDERS) {
        let name = entry.file_name();
        let Some(id) = name.to_str().filter(|id| valid_id(id)) else {
            continue;
        };
        let Ok(dir) = layout.existing(&format!("sessions/{id}")) else {
            continue;
        };
        if !dir.is_dir() || !secret::has_secrets(&dir) {
            continue;
        }
        let Ok(Some(state)) = read_state(&dir) else {
            continue;
        };
        let ended = state.terminal()
            || match load_plan(&layout.data_dir, &dir) {
                Ok(plan) => active_processes(&plan, &dir)
                    .map(|count| count.unwrap_or(0) == 0)
                    .unwrap_or(false),
                // A folder whose plan no longer loads has no session host.
                Err(_) => true,
            };
        if ended {
            let removed = secret::remove_secrets(&dir);
            nosblox_diag::info(
                "session.recover",
                Some(id),
                serde_json::json!({"session": id, "reason": "ended session kept secret files",
                    "terminal": state.terminal(), "secrets_removed": removed.is_ok()}),
            );
            if removed.is_err() {
                left.push(dir);
            }
        }
    }
    left
}

/// The session's running processes, seen from any process: on Windows its Job's
/// accounting (`None` without a Job), on Unix its recorded processes still running
/// the plan's executables.
fn active_processes(plan: &SessionPlan, dir: &Path) -> Result<Option<u32>> {
    #[cfg(windows)]
    {
        if let Some(job) = sys::Job::open(&plan.job_name)? {
            return job.active().map(Some);
        }
        if ownership::host_lost(dir)? {
            return Ok(Some(sys::recorded_orphans(plan, false)?.len() as u32));
        }
        Ok(None)
    }
    #[cfg(unix)]
    {
        Ok(Some(sys::recorded_alive(plan, dir)?.len() as u32))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (plan, dir);
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// start / stop

/// `launch` JSON: Play keeps slice 1's `{package, sessionId, server, clients}`; the
/// CLI prints `{package, sessionId, address}` for a lobby host or joiner.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchReport {
    pub package: String,
    pub session_id: String,
    #[serde(skip)]
    pub kind: Option<SessionKind>,
    /// The server's address; a joiner's is the invite's (the host's) address.
    pub server: String,
    pub clients: usize,
}

/// Returns `Some(description)` once the session host has exited.
pub type HostProbe = Box<dyn FnMut() -> Option<String>>;

/// Creates the session folder and plan, starts the host through `spawn_host`
/// and waits until the host reports the session up: Play, the server ready and
/// every client started; a lobby host, also its invite written. A joiner starts
/// with [`start_joiner`].
pub fn start(
    plan: &SessionPlan,
    data_dir: &Path,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    if plan.kind == SessionKind::Joiner {
        return Err(Error::new(
            "PORT_CONTRACT",
            "A joiner session starts with its invite (start_joiner)",
        ));
    }
    start_session(plan, data_dir, None, spawn_host)
}

/// Starts a joiner session (JF3): writes the invite's code into a new, user-only
/// `join-code.token` in the new session folder before the session host starts,
/// then waits until the joiner window started. The plan holds only that path.
pub fn start_joiner(
    plan: &SessionPlan,
    data_dir: &Path,
    invite: &JoinInvite,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    let join = plan
        .join
        .as_ref()
        .filter(|_| plan.kind == SessionKind::Joiner)
        .ok_or_else(|| Error::new("PORT_CONTRACT", "Not a joiner session plan"))?;
    if invite.address() != join.address || invite.protocol() != join.protocol {
        return Err(Error::new(
            "INVITE_INVALID",
            "The invite does not match the planned joiner session",
        ));
    }
    start_session(
        plan,
        data_dir,
        Some((&join.join_code_file, invite.code())),
        spawn_host,
    )
}

fn start_session(
    plan: &SessionPlan,
    data_dir: &Path,
    code: Option<(&Path, &str)>,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    let started = Instant::now();
    super::diag::session(
        nosblox_diag::Level::Info,
        "session.start",
        plan,
        serde_json::json!({"step": "begin", "package": plan.package,
            "rev": super::diag::short(&plan.rev)}),
    );
    let result = start_checked(plan, data_dir, code, spawn_host);
    match &result {
        Ok(report) => super::diag::session(
            nosblox_diag::Level::Info,
            "session.start",
            plan,
            serde_json::json!({"step": "up", "ok": true, "server": report.server,
                "clients": report.clients, "ms": super::diag::ms(started)}),
        ),
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["step"] = "failed".into();
            fields["ok"] = false.into();
            fields["ms"] = super::diag::ms(started).into();
            super::diag::session(nosblox_diag::Level::Error, "session.start", plan, fields);
        }
    }
    result
}

fn start_checked(
    plan: &SessionPlan,
    data_dir: &Path,
    code: Option<(&Path, &str)>,
    spawn_host: impl FnOnce(&Path) -> Result<HostProbe>,
) -> Result<LaunchReport> {
    if let Some(role) = plan.playtest {
        role.check_start(plan)?;
    }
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
    remove_ended_secrets(&layout);
    let sessions = layout.sessions_dir();
    fs::create_dir_all(&sessions)?;
    let sessions = layout.existing("sessions")?;
    // Unix: user-only, like the secret files it holds (docs/design/macos.md).
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(sessions.join(&plan.session_id))?;
    }
    #[cfg(not(unix))]
    fs::create_dir(sessions.join(&plan.session_id))?;
    let session_dir = layout.existing(&format!("sessions/{}", plan.session_id))?;
    if session_dir.canonicalize()? != plan.session_dir.canonicalize()? {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Session folder resolves outside the data folder",
        ));
    }
    if let Some((path, code)) = code {
        if path.parent() != Some(plan.session_dir.as_path()) || !secret::valid_join_code(code) {
            return Err(Error::new(
                "SESSION_RECORD",
                "The join code file must be a canonical code in the new session folder",
            ));
        }
        if let Err(error) = secret::create_user_only(path, code.as_bytes()) {
            let _ = secret::remove_secrets(&session_dir);
            return Err(error);
        }
    }
    let prepared = (|| -> Result<()> {
        // Every new session runs from the launch folder (P4.3), which gets this rev's
        // approved bytes before the plan exists. A plan rooted in `runtime/<rev>`
        // (written before the folder existed) is never started again.
        if planned_root(plan)? != active::root_of(&plan.runtime_dir)? {
            return Err(Error::new(
                "SESSION_RECORD",
                "This session plan runs from a build folder; plan the session again",
            ));
        }
        active::sync(
            &layout,
            &plan.rev,
            &plan.runtime_dir,
            &plan.outputs,
            &plan.artifacts,
            plan_bundle(plan).as_ref(),
        )?;
        // A lobby other PCs reach starts only from the path the firewall knows.
        crate::ports::firewall::check_here(plan)?;
        if let Some(role) = plan.playtest {
            role.write_script(&session_dir)?;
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
        )
    })();
    let spawned = match prepared {
        Ok(()) => spawn_host(&session_dir).map_err(|error| ("SESSION_HOST", error)),
        Err(error) => Err((error.code, error)),
    };
    if spawned.is_ok() {
        super::diag::session(
            nosblox_diag::Level::Info,
            "session.process",
            plan,
            serde_json::json!({"role": "session-host", "step": "spawned"}),
        );
    }
    let mut probe = match spawned {
        Ok(probe) => probe,
        Err((code, error)) => {
            // No session host owns the secret file; nothing will use it.
            let _ = secret::remove_secrets(&session_dir);
            let mut state = SessionState::starting(plan);
            state.phase = Phase::Failed;
            state.error = Some(StateError {
                code: code.into(),
                message: error.to_string(),
            });
            let _ = write_state(plan, &state);
            return Err(error);
        }
    };
    let private_internet = std::iter::once(&plan.server)
        .chain(&plan.clients)
        .flat_map(|role| &role.args)
        .any(|arg| is_private_control_flag(arg));
    let deadline = Instant::now()
        + Duration::from_millis(plan.verify_timeout_ms)
        + Duration::from_millis(plan.probe_timeout_ms)
        + Duration::from_millis(plan.ready_timeout_ms)
        + if private_internet {
            Duration::from_secs(45)
                + if plan.kind == SessionKind::Joiner {
                    Duration::from_millis(plan.ready_timeout_ms)
                } else {
                    Duration::ZERO
                }
        } else {
            Duration::ZERO
        }
        + HOST_MARGIN;
    let report = |state: SessionState| LaunchReport {
        package: plan.package.clone(),
        session_id: plan.session_id.clone(),
        kind: Some(plan.kind),
        server: state.server.unwrap_or_default(),
        clients: plan.clients.len(),
    };
    loop {
        // A state file mid-replacement is retried on the next poll.
        if let Ok(Some(state)) = read_state(&session_dir) {
            match state.phase {
                Phase::Ready => return Ok(report(state)),
                Phase::Finished if came_up(plan, &state) => return Ok(report(state)),
                Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                Phase::Starting => {}
            }
        }
        if let Some(exit) = probe() {
            if let Ok(Some(state)) = read_state(&session_dir) {
                match state.phase {
                    Phase::Ready => continue,
                    Phase::Finished if came_up(plan, &state) => return Ok(report(state)),
                    Phase::Finished | Phase::Failed => return Err(state_error(&state)),
                    Phase::Starting => {}
                }
            }
            // The host died without finishing; its secret files have no owner now.
            let removed = secret::remove_secrets(&session_dir);
            super::diag::session(
                nosblox_diag::Level::Error,
                "session.recover",
                plan,
                serde_json::json!({"reason": "host exited before the session was up",
                    "host_exit": nosblox_diag::text(&exit),
                    "secrets_removed": removed.is_ok()}),
            );
            return Err(Error::new(
                "SESSION_HOST",
                format!("The session host exited before the session was up: {exit}"),
            ));
        }
        if Instant::now() >= deadline {
            if private_internet {
                let _ = write_shutdown(plan);
            }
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

/// Orderly stop from any process: the port's shutdown file and token, and a close
/// request to the session's game windows (as their close button), then, after
/// `stop_grace`, the Job Object is ended. A joiner has no stop file (`t6-client`):
/// with no window to close, its Job is ended at once and its window exits with code 1.
pub fn stop(package: &Package, data_dir: &Path) -> Result<StopReport> {
    let started = Instant::now();
    let result = stop_checked(package, data_dir);
    match &result {
        Ok((report, id)) => {
            let exits: Vec<serde_json::Value> = report
                .exits
                .iter()
                .map(|exit| serde_json::json!({"role": exit.role, "exit": exit.code}))
                .collect();
            nosblox_diag::info(
                "session.stop",
                Some(id),
                serde_json::json!({"step": "done", "package": package.id, "ok": true,
                    "session": id, "exits": exits, "ms": super::diag::ms(started)}),
            );
        }
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["step"] = "done".into();
            fields["package"] = package.id.clone().into();
            fields["ok"] = false.into();
            fields["ms"] = super::diag::ms(started).into();
            nosblox_diag::warn("session.stop", None, fields);
        }
    }
    result.map(|(report, _)| report)
}

/// [`stop`] and the ID of the session it stopped.
fn stop_checked(package: &Package, data_dir: &Path) -> Result<(StopReport, String)> {
    let layout = Layout::new(data_dir, &package.id)?;
    remove_ended_secrets(&layout);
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
    super::diag::session(
        nosblox_diag::Level::Info,
        "session.stop",
        &plan,
        serde_json::json!({"step": "requested", "grace_ms": plan.stop_grace_ms}),
    );
    let terminal = || {
        read_state(&dir)
            .ok()
            .flatten()
            .is_some_and(|state| state.terminal())
    };
    end_session(&plan, &dir, terminal, not_running)?;
    // The host records the exits it observed through its own handles.
    let deadline = Instant::now() + TERMINATE_WAIT;
    let state = loop {
        match read_state(&dir) {
            Ok(Some(state)) if state.terminal() => break Some(state),
            Ok(Some(state)) if ownership::host_lost(&dir)? => {
                break Some(ownership::finish_orphan(&plan, state)?);
            }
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
    Ok((
        StopReport {
            package: package.id.clone(),
            stopped: true,
            exits,
        },
        plan.session_id,
    ))
}

/// Tells the host that exits from here on were caused by nosblox.
fn write_job_ended(plan: &SessionPlan, dir: &Path) -> Result<()> {
    util::atomic_write(
        &dir.join(JOB_ENDED_MARKER),
        if plan.kind == SessionKind::Joiner {
            b"stopped by nosblox: t6-client has no stop file".as_slice()
        } else {
            b"stop grace period expired".as_slice()
        },
    )
}

/// `stop`'s shutdown request, close request and, after the grace period, the end
/// of the Job, through the session's named Job Object.
#[cfg(windows)]
fn end_session(
    plan: &SessionPlan,
    dir: &Path,
    terminal: impl Fn() -> bool,
    not_running: impl Fn() -> Error,
) -> Result<()> {
    let Some(job) = sys::Job::open(&plan.job_name)? else {
        if terminal() {
            return Err(not_running());
        }
        if ownership::host_lost(dir)? {
            return ownership::stop_windows_orphan(plan, dir);
        }
        write_shutdown(plan)?;
        super::diag::session(
            nosblox_diag::Level::Error,
            "session.recover",
            plan,
            serde_json::json!({"reason": "session host gone; shutdown request written",
                "code": "SESSION_HOST"}),
        );
        return Err(Error::new(
            "SESSION_HOST",
            "The session host is gone, so its Job cannot be ended or checked. The shutdown request was written; close any remaining BO2Rust windows yourself.",
        ));
    };
    if job.active()? == 0 || terminal() {
        return Err(not_running());
    }
    write_shutdown(plan)?;
    // A frontend window that never connected (a host still on its main menu)
    // does not see its server stop, so it would wait out the grace period (JF7).
    let pids: Vec<u32> = read_state(dir)
        .ok()
        .flatten()
        .map(|state| {
            state
                .processes
                .iter()
                .filter(|p| p.exit_code.is_none())
                .map(|p| p.pid)
                .collect()
        })
        .unwrap_or_default();
    let asked = job.close_windows(&pids).unwrap_or(0);
    // The joiner has no stop file: only its window's close request helps it.
    let grace = Instant::now()
        + if plan.kind == SessionKind::Joiner && asked == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(plan.stop_grace_ms)
        };
    while job.active()? > 0 && Instant::now() < grace {
        std::thread::sleep(POLL);
    }
    if job.active()? > 0 {
        super::diag::session(
            nosblox_diag::Level::Warn,
            "session.stop",
            plan,
            serde_json::json!({"step": "terminate-job", "windows_asked": asked,
                "active": job.active().unwrap_or(0)}),
        );
        write_job_ended(plan, dir)?;
        job.terminate()?;
        let deadline = Instant::now() + TERMINATE_WAIT;
        while job.active()? > 0 && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
    }
    Ok(())
}

/// The same steps on Unix, where the session's recorded processes that still run
/// the plan's executables stand in for the Job (docs/design/macos.md). Unlike a
/// Job, this also reaches processes whose session host is gone.
#[cfg(unix)]
fn end_session(
    plan: &SessionPlan,
    dir: &Path,
    terminal: impl Fn() -> bool,
    not_running: impl Fn() -> Error,
) -> Result<()> {
    let alive = || sys::recorded_alive(plan, dir);
    if alive()?.is_empty() || terminal() {
        return Err(not_running());
    }
    write_shutdown(plan)?;
    // A frontend window that never connected does not see its server stop (JF7).
    let windows: Vec<u32> = alive()?
        .into_iter()
        .filter(|(_, role)| plan.clients.iter().any(|client| &client.role == role))
        .map(|(pid, _)| pid)
        .collect();
    for &pid in &windows {
        sys::signal_recorded(pid, libc::SIGTERM);
    }
    let grace = Instant::now()
        + if plan.kind == SessionKind::Joiner && windows.is_empty() {
            Duration::ZERO
        } else {
            Duration::from_millis(plan.stop_grace_ms)
        };
    while !alive()?.is_empty() && Instant::now() < grace {
        std::thread::sleep(POLL);
    }
    let left = alive()?;
    if !left.is_empty() {
        super::diag::session(
            nosblox_diag::Level::Warn,
            "session.stop",
            plan,
            serde_json::json!({"step": "terminate-job", "windows_asked": windows.len(),
                "active": left.len()}),
        );
        write_job_ended(plan, dir)?;
        for (pid, _) in left {
            sys::signal_recorded(pid, libc::SIGKILL);
        }
        let deadline = Instant::now() + TERMINATE_WAIT;
        while !alive()?.is_empty() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn end_session(
    _plan: &SessionPlan,
    _dir: &Path,
    _terminal: impl Fn() -> bool,
    _not_running: impl Fn() -> Error,
) -> Result<()> {
    Err(Error::new(
        "UNSUPPORTED_PLATFORM",
        "Port sessions require Windows or Unix",
    ))
}

/// `port-invite` (JF2): `{"schema":"nosblox-port-invite/v1","sessionId","rev",
/// "prepared","invite":{t6-join-invite/v1}}`. It holds the join code; only the
/// desktop backend reads it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortInvite {
    pub schema: String,
    pub session_id: String,
    pub rev: String,
    pub prepared: String,
    pub invite: JoinInvite,
}

/// The running lobby host's invite, only while its server runs.
pub fn port_invite(package: &Package, data_dir: &Path) -> Result<PortInvite> {
    let result = port_invite_checked(package, data_dir);
    match &result {
        // Never the code: address, protocol, rev, prepared prefix and session only.
        Ok(invite) => nosblox_diag::info(
            "session.invite",
            Some(&invite.session_id),
            serde_json::json!({"session": invite.session_id, "ok": true,
                "address": invite.invite.address().to_string(),
                "protocol": invite.invite.protocol(),
                "rev": super::diag::short(&invite.rev),
                "prepared": super::diag::short(&invite.prepared)}),
        ),
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["package"] = package.id.clone().into();
            fields["ok"] = false.into();
            nosblox_diag::info("session.invite", None, fields);
        }
    }
    result
}

fn port_invite_checked(package: &Package, data_dir: &Path) -> Result<PortInvite> {
    let layout = Layout::new(data_dir, &package.id)?;
    let refuse = || {
        Error::new(
            "SESSION_NOT_RUNNING",
            format!(
                "No {} lobby-host session is running; host one with `nosblox launch {} --host --lan-address <ip>`",
                package.id, package.id
            ),
        )
    };
    let Some(running) = running_now(&layout)? else {
        return Err(refuse());
    };
    let (Some(lobby), Some(state)) = (&running.plan.lobby, &running.state) else {
        return Err(refuse());
    };
    let server_runs = state
        .processes
        .iter()
        .any(|process| process.role == running.plan.server.role && process.exit_code.is_none());
    if running.plan.kind != SessionKind::LobbyHost || state.phase != Phase::Ready || !server_runs {
        return Err(refuse());
    }
    let invite = read_own_invite(lobby)
        .ok()
        .filter(|invite| state.server.as_deref() == Some(invite.address().to_string().as_str()))
        .ok_or_else(|| {
            Error::new(
                "SESSION_RECORD",
                "The lobby host's invite file is missing or does not match its server",
            )
        })?;
    // The window plays in a friend's lobby: no one is sent into this empty one until
    // it is back (`bo2rust-client-control/v1`). Sent invites stay valid.
    if observed_connection(&running.plan.session_dir, &running.id, state.host_pid)
        .is_some_and(|current| current.state == control::ConnectionState::Remote)
    {
        return Err(Error::new(
            "LOBBY_AWAY",
            "This PC's game window is in a friend's lobby; its own lobby's join details wait until it is back",
        ));
    }
    Ok(PortInvite {
        schema: join::PORT_INVITE_SCHEMA.into(),
        session_id: running.id,
        rev: running.plan.rev.clone(),
        prepared: running.plan.prepared_digest.clone(),
        invite,
    })
}

/// The lobby host's own `join-invite.json` (its address, code and probed protocol).
pub(crate) fn read_own_invite(lobby: &LobbyPlan) -> Result<JoinInvite> {
    let bytes = read_bounded(
        &lobby.invite_file,
        join::MAX_INVITE_BYTES as u64,
        "SESSION_RECORD",
    )?;
    JoinInvite::parse(&bytes)
        .map_err(|_| Error::new("SESSION_RECORD", "The lobby host's invite file is invalid"))
}

/// Session host entry point: owns the Job until it is empty.
pub fn host_session(data_dir: &Path, session_dir: &Path) -> Result<()> {
    #[cfg(any(windows, unix))]
    {
        host::host(data_dir, session_dir)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (data_dir, session_dir);
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Port sessions require Windows or Unix",
        ))
    }
}

/// Trusted Desktop-side handoff after authenticated signaling and broker
/// provisioning. This is not a shell/IPC request or a serialized session plan.
#[cfg(windows)]
pub struct InternetAuthorityLaunch {
    pub ice: super::internet_control::TrustedControllerIce,
    pub binding: super::internet_control::PrivateSeatBinding,
    /// Fast in-memory check of the original accepted invite, updated on
    /// revocation, cancellation or failed answer delivery. Do not do I/O here.
    pub seat_is_live: Box<dyn Fn() -> bool + Send>,
    pub join_code: String,
    /// Accepts a matching authenticated Offer, after the authority begins
    /// loading in parallel. Closed channels cancel this one-seat launch.
    pub offer: std::sync::mpsc::Receiver<super::internet_control::ControllerFrame>,
    pub answer: std::sync::mpsc::SyncSender<super::internet_control::ControllerFrame>,
}

#[cfg(windows)]
const INTERNET_AUTHORITY_PIN: &str = "2071886f9073ea13c121e139a17f3d40de373ce4";

/// Start from the approved built-in recipe, never from a caller-provided
/// executable, arguments, disk plan or metadata-only CLI request.
#[cfg(windows)]
pub fn start_internet_authority(
    data_dir: &Path,
    game_dir: Option<&Path>,
    timeouts: Timeouts,
    controller: InternetAuthorityLaunch,
) -> Result<LaunchReport> {
    controller.check()?;
    start_internet_host(
        data_dir,
        game_dir,
        timeouts,
        ProvisionedInternet::Authority(controller),
        "private-stdio-v1",
    )
}

/// Host exactly two independently accepted seats in the same authority.
#[cfg(windows)]
pub fn start_internet_group(
    data_dir: &Path,
    game_dir: Option<&Path>,
    timeouts: Timeouts,
    controllers: [InternetAuthorityLaunch; 2],
) -> Result<LaunchReport> {
    let controller = ProvisionedInternet::Group(controllers);
    controller.check()?;
    start_internet_host(data_dir, game_dir, timeouts, controller, "private-stdio-v2")
}

#[cfg(windows)]
fn start_internet_host(
    data_dir: &Path,
    game_dir: Option<&Path>,
    timeouts: Timeouts,
    controller: ProvisionedInternet,
    mode: &'static str,
) -> Result<LaunchReport> {
    let package = internet_runtime_package()?;
    let mut plan = plan_checked(
        &package,
        data_dir,
        game_dir,
        &SessionRequest::LobbyHost {
            lan: Ipv4Addr::LOCALHOST,
        },
        timeouts,
    )?;
    require_ordinary_roles(&plan)?;
    if plan.server.role != "server-lobby-host"
        || plan
            .server
            .args
            .iter()
            .filter(|arg| *arg == "--bind")
            .count()
            != 1
        || flag_value(&plan.server.args, "--bind") != Some("127.0.0.1:0")
    {
        return Err(Error::new(
            "PORT_CONTRACT",
            "The approved Internet authority requires the exact host-loopback recipe.",
        ));
    }
    plan.server
        .args
        .extend(["--internet-control".into(), mode.into()]);
    start_internet_role(data_dir, plan, controller)
}

/// In-process receipt of an authenticated v2 guest seat. The provider routes
/// one opaque offer and answer and revokes the lease on signaling failure.
#[cfg(windows)]
pub struct InternetGuestLaunch {
    pub ice: super::internet_control::TrustedControllerIce,
    pub binding: super::internet_control::PrivateSeatBinding,
    pub seat_is_live: Box<dyn Fn() -> bool + Send>,
    pub join_code: String,
    pub offer: std::sync::mpsc::SyncSender<super::internet_control::ControllerFrame>,
    pub answer: std::sync::mpsc::Receiver<super::internet_control::ControllerFrame>,
}

#[cfg(windows)]
impl InternetGuestLaunch {
    fn check(&self) -> Result<()> {
        check_internet_provision(
            &self.binding,
            &self.seat_is_live,
            &self.ice,
            &self.join_code,
        )
    }
}

#[cfg(windows)]
enum ProvisionedInternet {
    Authority(InternetAuthorityLaunch),
    Group([InternetAuthorityLaunch; 2]),
    Guest(InternetGuestLaunch),
}

#[cfg(windows)]
impl ProvisionedInternet {
    fn check(&self) -> Result<()> {
        match self {
            Self::Authority(authority) => authority.check(),
            Self::Group([first, second]) => {
                if first.binding.session != second.binding.session
                    || first.binding.slot != 0
                    || second.binding.slot != 1
                    || first.binding.guest_signer == second.binding.guest_signer
                    || first.binding.key == second.binding.key
                    || first.join_code != second.join_code
                {
                    return Err(internet_controller_failed());
                }
                first.check()?;
                second.check()
            }
            Self::Guest(guest) => guest.check(),
        }
    }
}

#[cfg(windows)]
pub fn start_internet_guest(
    data_dir: &Path,
    game_dir: Option<&Path>,
    timeouts: Timeouts,
    controller: InternetGuestLaunch,
) -> Result<LaunchReport> {
    controller.check()?;
    let package = internet_runtime_package()?;
    let mut plan = plan_for_role(&package, data_dir, game_dir, None, timeouts)?;
    require_ordinary_roles(&plan)?;
    let [client] = plan.clients.as_mut_slice() else {
        return Err(internet_controller_failed());
    };
    client
        .args
        .extend(["--internet-control".into(), "private-stdio-v1".into()]);
    checked_windows_role_control(&plan.package, client, client.role == "client-joiner", true)?;
    start_internet_role(data_dir, plan, ProvisionedInternet::Guest(controller))
}

#[cfg(windows)]
fn internet_runtime_package() -> Result<Package> {
    if crate::supervisor::is_elevated()? {
        return Err(Error::new(
            "ELEVATED_LAUNCH",
            "Internet sessions are not allowed in an elevated process.",
        ));
    }
    let package = Package::from_value(serde_json::from_str(include_str!(
        "../../../../manifests/bo2rust.json"
    ))?)?;
    if port_of(&package)?.runtime.rev != INTERNET_AUTHORITY_PIN {
        return Err(Error::new(
            "INTERNET_RUNTIME_PIN",
            "The built-in BO2 runtime is not the reviewed Internet revision.",
        ));
    }
    Ok(package)
}

#[cfg(windows)]
fn start_internet_role(
    data_dir: &Path,
    plan: SessionPlan,
    controller: ProvisionedInternet,
) -> Result<LaunchReport> {
    let owned_plan = plan.clone();
    let data = data_dir.to_owned();
    start_session(&plan, data_dir, None, move |_| {
        let host = std::thread::Builder::new()
            .name("bo2-internet-supervisor".into())
            .spawn(move || host::host_provisioned(&data, &owned_plan, controller))?;
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "Internet session stopped".into())
        }))
    })
}

#[cfg(windows)]
fn credentialed_turn(ice: &super::internet_control::TrustedControllerIce) -> bool {
    ice.servers.iter().any(|server| {
        !server.username.is_empty()
            && !server.credential.is_empty()
            && server
                .urls
                .iter()
                .any(|url| url.starts_with("turn:") || url.starts_with("turns:"))
    })
}

#[cfg(windows)]
impl InternetAuthorityLaunch {
    fn check(&self) -> Result<()> {
        check_internet_provision(
            &self.binding,
            &self.seat_is_live,
            &self.ice,
            &self.join_code,
        )
    }
}

#[cfg(windows)]
fn check_internet_provision(
    binding: &super::internet_control::PrivateSeatBinding,
    is_live: &dyn Fn() -> bool,
    ice: &super::internet_control::TrustedControllerIce,
    code: &str,
) -> Result<()> {
    let lease = super::internet_control::ControllerLease {
        session: binding.session.clone(),
        slot: binding.slot,
        expires: binding.deadline().ok_or_else(internet_controller_failed)?,
        is_live,
    };
    if !secret::valid_join_code(code)
        || !credentialed_turn(ice)
        || !super::internet_control::valid_authority_config(ice, &lease, Instant::now())
    {
        return Err(internet_controller_failed());
    }
    Ok(())
}

#[cfg(windows)]
fn internet_controller_failed() -> Error {
    Error::new(
        "INTERNET_CONTROLLER_REQUIRED",
        "The verified private Internet controller could not start or its accepted seat ended.",
    )
}

/// The launch root of a loaded plan (checked by `load_plan`).
fn planned_root(plan: &SessionPlan) -> Result<PathBuf> {
    launch_root(plan)
        .ok_or_else(|| Error::new("SESSION_RECORD", "Session plan does not match its folder"))
}

/// Exact bytes of one runtime output, read through `file` (both platforms' locks).
fn check_output_bytes(file: &mut fs::File, output: &RuntimeOutput) -> Result<()> {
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
    Ok(())
}

/// Windows: the session's processes live in one named Job Object.
/// Provisioned Internet roles additionally die when the Desktop owner exits.
#[cfg(windows)]
pub(in crate::ports) mod sys {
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
                BOOL, CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ALREADY_EXISTS,
                ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, GetLastError, HANDLE, HWND, LPARAM,
                TRUE, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
            },
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
                    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
                    JobObjectExtendedLimitInformation, OpenJobObjectW, QueryInformationJobObject,
                    SetInformationJobObject, TerminateJobObject,
                },
                Threading::{
                    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
                    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
                    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
                    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
                    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
                    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
                    UpdateProcThreadAttribute, WaitForSingleObject,
                },
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
            },
        },
        core::{PCWSTR, PWSTR},
    };

    const JOB_OBJECT_QUERY: u32 = 0x0004;
    const JOB_OBJECT_TERMINATE: u32 = 0x0008;

    struct Handle(HANDLE);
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

    fn abandoned(reason: &str, error: Error) -> Error {
        Error::new(error.code, format!("{reason}: {}", error.message))
    }

    fn wide(value: &std::ffi::OsStr) -> Result<Vec<u16>> {
        let mut wide: Vec<u16> = value.encode_wide().collect();
        if wide.contains(&0) {
            return Err(Error::new("PATH_ESCAPE", "NUL in a process path"));
        }
        wide.push(0);
        Ok(wide)
    }

    pub(in crate::ports) struct Job(Handle);

    impl Job {
        /// A new Job named `name`; an existing one is refused, never adopted.
        pub(in crate::ports) fn create(name: &str) -> Result<Self> {
            let name = wide(name.as_ref())?;
            match unsafe { CreateJobObjectW(None, PCWSTR(name.as_ptr())) } {
                Ok(job) if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS => {
                    drop(Handle(job));
                    Err(Error::new(
                        "SESSION_RECORD",
                        "The session Job already exists; refusing to adopt it",
                    ))
                }
                Ok(job) => Ok(Self(Handle(job))),
                Err(error) => Err(api(error)),
            }
        }

        pub(in crate::ports) fn open(name: &str) -> Result<Option<Self>> {
            let name = wide(name.as_ref())?;
            match unsafe {
                OpenJobObjectW(
                    JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
                    false,
                    PCWSTR(name.as_ptr()),
                )
            } {
                Ok(handle) => Ok(Some(Self(Handle(handle)))),
                Err(error)
                    if error.code()
                        == windows::core::HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) =>
                {
                    Ok(None)
                }
                Err(error) => Err(api(error)),
            }
        }

        pub(in crate::ports) fn active(&self) -> Result<u32> {
            let mut value = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            unsafe {
                QueryInformationJobObject(
                    self.0.0,
                    JobObjectBasicAccountingInformation,
                    (&mut value as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    None,
                )
                .map_err(api)?;
            }
            Ok(value.ActiveProcesses)
        }

        pub(in crate::ports) fn terminate(&self) -> Result<()> {
            unsafe { TerminateJobObject(self.0.0, TERMINATED_EXIT_CODE) }.map_err(api)
        }

        pub(super) fn kill_on_close(&self) -> Result<()> {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            unsafe {
                SetInformationJobObject(
                    self.0.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            }
            .map_err(api)
        }

        /// Asks every visible top-level window of `pids` to close (`WM_CLOSE`, as its
        /// close button does). Only processes still in the Job count: a recorded PID
        /// may belong to another program by now. Returns how many windows were asked.
        pub(in crate::ports) fn close_windows(&self, pids: &[u32]) -> Result<usize> {
            let mut owned = Vec::new();
            for &pid in pids {
                let Ok(process) =
                    (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
                else {
                    continue;
                };
                let process = Handle(process);
                let mut inside = BOOL(0);
                if unsafe { IsProcessInJob(process.0, self.0.0, &mut inside) }.is_ok()
                    && inside.as_bool()
                {
                    owned.push(pid);
                }
            }
            if owned.is_empty() {
                return Ok(0);
            }
            struct Search {
                pids: Vec<u32>,
                windows: Vec<HWND>,
            }
            unsafe extern "system" fn each(window: HWND, data: LPARAM) -> BOOL {
                // SAFETY: `data` is the `Search` below, alive for the whole EnumWindows call.
                let search = unsafe { &mut *(data.0 as *mut Search) };
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
                if search.pids.contains(&pid) && unsafe { IsWindowVisible(window) }.as_bool() {
                    search.windows.push(window);
                }
                TRUE
            }
            let mut search = Search {
                pids: owned,
                windows: Vec::new(),
            };
            unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize)) }
                .map_err(api)?;
            for window in &search.windows {
                unsafe { PostMessageW(*window, WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(api)?;
            }
            Ok(search.windows.len())
        }

        /// `exe` created suspended and assigned to this Job; it runs no code until
        /// [`Started::resume`]. Windows find their own windows, so `window` is unused.
        pub(in crate::ports) fn start(
            &self,
            exe: &Path,
            args: &[OsString],
            cwd: &Path,
            environment: &Environment,
            stdio: [&File; 3],
            _window: bool,
        ) -> Result<Started> {
            let (process, thread, pid) = create_suspended(exe, args, cwd, environment, stdio)?;
            if let Err(error) = unsafe { AssignProcessToJobObject(self.0.0, process.0) } {
                // The suspended process has run no code yet; ending it is safe.
                unsafe {
                    let _ = TerminateProcess(process.0, TERMINATED_EXIT_CODE);
                }
                return Err(abandoned("Job assignment failed", api(error)));
            }
            let created = match crate::supervisor::windows_process_created(process.0) {
                Ok(created) => created,
                Err(error) => {
                    unsafe {
                        let _ = TerminateProcess(process.0, TERMINATED_EXIT_CODE);
                    }
                    return Err(error);
                }
            };
            Ok(Started {
                process,
                thread,
                pid,
                created,
            })
        }
    }

    pub(in crate::ports) struct Started {
        process: Handle,
        thread: Handle,
        pub(in crate::ports) pid: u32,
        pub(super) created: u64,
    }

    impl Started {
        pub(in crate::ports) fn resume(self) -> Result<Proc> {
            if unsafe { ResumeThread(self.thread.0) } == u32::MAX {
                let error = api(windows::core::Error::from_win32());
                // Still suspended: it has run no code yet.
                unsafe {
                    let _ = TerminateProcess(self.process.0, TERMINATED_EXIT_CODE);
                }
                return Err(abandoned("Resume failed", error));
            }
            Ok(Proc(self.process))
        }
    }

    pub(in crate::ports) struct Proc(Handle);

    impl Proc {
        pub(in crate::ports) fn exit_code(&mut self) -> Result<Option<u32>> {
            match unsafe { WaitForSingleObject(self.0.0, 0) } {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    unsafe { GetExitCodeProcess(self.0.0, &mut code) }.map_err(api)?;
                    Ok(Some(code))
                }
                _ => Err(Error::new("SUPERVISOR_WINDOWS", "Process wait failed")),
            }
        }

        pub(in crate::ports) fn kill(&mut self) {
            unsafe {
                let _ = TerminateProcess(self.0.0, TERMINATED_EXIT_CODE);
            }
        }
    }

    /// The Job's name can vanish when its last handle closes while members are
    /// still alive. Match the recorded creation time and planned image before
    /// handing Stop a process handle. PID reuse never gives it a kill target.
    pub(super) fn recorded_orphans(plan: &SessionPlan, terminate: bool) -> Result<Vec<Proc>> {
        let Some(state) = read_state(&plan.session_dir)? else {
            return Ok(vec![]);
        };
        let specs = [Some(&plan.verify), plan.probe.as_ref(), Some(&plan.server)]
            .into_iter()
            .flatten()
            .chain(&plan.clients);
        let mut found = Vec::new();
        for record in state
            .processes
            .iter()
            .filter(|record| record.exit_code.is_none())
        {
            let Some(created) = record.created else {
                continue;
            };
            let mut rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            if terminate {
                rights |= PROCESS_TERMINATE;
            }
            let handle = match unsafe { OpenProcess(rights, false, record.pid) } {
                Ok(handle) => Handle(handle),
                Err(error)
                    if error.code()
                        == windows::core::HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) =>
                {
                    continue;
                }
                Err(error) => return Err(api(error)),
            };
            let mut process = Proc(handle);
            if process.exit_code()?.is_some()
                || crate::supervisor::windows_process_created(process.0.0)? != created
            {
                continue;
            }
            let Some(spec) = specs
                .clone()
                .find(|spec| spec.role == record.role && spec.instance == record.instance)
            else {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "A remaining process has no matching role in the session plan",
                ));
            };
            let expected = spec.exe.canonicalize()?;
            let image = crate::supervisor::windows_process_image(process.0.0)
                .and_then(|image| image.canonicalize().ok());
            if image.as_ref() != Some(&expected) {
                if process.exit_code()?.is_some() {
                    continue;
                }
                return Err(Error::new(
                    "SESSION_HOST",
                    "Could not verify the image of a remaining session process",
                ));
            }
            found.push(process);
        }
        Ok(found)
    }

    pub(in crate::ports) type Environment = Vec<u16>;

    pub(in crate::ports) fn environment() -> Result<Environment> {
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

    pub(in crate::ports) fn null_input() -> Result<File> {
        Ok(File::open("NUL")?)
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

    /// Each output opened so it cannot be written, renamed or deleted, then hashed;
    /// the handles are kept for the whole session.
    pub(in crate::ports) struct OutputLocks(#[allow(dead_code)] Vec<File>);

    impl OutputLocks {
        /// Nothing to check: the open handles deny every change.
        pub(in crate::ports) fn check(&self) -> Result<()> {
            Ok(())
        }
    }

    pub(in crate::ports) fn lock_outputs(plan: &SessionPlan) -> Result<OutputLocks> {
        let root = planned_root(plan)?;
        let mut locks = vec![];
        for output in &plan.outputs {
            let path = util::safe_join(&root, &output.path)?;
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
            check_output_bytes(&mut file, output)?;
            locks.push(file);
        }
        Ok(OutputLocks(locks))
    }
}

/// Unix (docs/design/macos.md): each role process leads its own process group,
/// and the session's container is the list of those groups. A group is signalled
/// only while its leader is unreaped, so its ID cannot name another program's group.
/// Other processes (`stop`, `port-status`) find the processes through `state.json`
/// and use a recorded PID only while it still runs one of the plan's executables.
#[cfg(unix)]
mod sys {
    use super::*;
    use std::{
        cell::RefCell,
        ffi::OsString,
        fs::File,
        os::unix::{
            fs::MetadataExt,
            process::{CommandExt, ExitStatusExt},
        },
        process::{Child, Command},
        rc::Rc,
    };

    /// A signal death reads as `128 + signal`, as a shell reports it.
    fn exit_code(status: std::process::ExitStatus) -> u32 {
        match (status.code(), status.signal()) {
            (Some(code), _) => code as u32,
            (None, Some(signal)) => 128 + signal as u32,
            (None, None) => u32::MAX,
        }
    }

    struct Member {
        child: Child,
        /// A game window: the target of a close request.
        window: bool,
        exit: Option<u32>,
    }

    impl Member {
        fn poll(&mut self) -> Result<Option<u32>> {
            if self.exit.is_none()
                && let Some(status) = self
                    .child
                    .try_wait()
                    .map_err(|error| Error::new("PROCESS_WAIT", error.to_string()))?
            {
                self.exit = Some(exit_code(status));
            }
            Ok(self.exit)
        }

        fn signal(&mut self, signal: libc::c_int) {
            if matches!(self.poll(), Ok(None)) {
                // SAFETY: kill has no memory preconditions. The leader is unreaped, so
                // its process group ID is still this child's.
                unsafe {
                    libc::kill(-(self.child.id() as libc::pid_t), signal);
                }
            }
        }
    }

    #[derive(Default)]
    pub(super) struct Job {
        members: RefCell<Vec<Rc<RefCell<Member>>>>,
    }

    impl Job {
        pub(super) fn create(_name: &str) -> Result<Self> {
            Ok(Self::default())
        }

        /// Members whose process has not exited.
        pub(super) fn active(&self) -> Result<u32> {
            let mut count = 0;
            for member in self.members.borrow().iter() {
                if member.borrow_mut().poll()?.is_none() {
                    count += 1;
                }
            }
            Ok(count)
        }

        pub(super) fn terminate(&self) -> Result<()> {
            for member in self.members.borrow().iter() {
                member.borrow_mut().signal(libc::SIGKILL);
            }
            Ok(())
        }

        /// Asks the running game windows among `pids` to close (`SIGTERM`, as quitting
        /// the app). Returns how many were asked.
        pub(super) fn close_windows(&self, pids: &[u32]) -> Result<usize> {
            let mut asked = 0;
            for member in self.members.borrow().iter() {
                let mut member = member.borrow_mut();
                if member.window && pids.contains(&member.child.id()) && member.poll()?.is_none() {
                    member.signal(libc::SIGTERM);
                    asked += 1;
                }
            }
            Ok(asked)
        }

        /// Starts `exe` in its own process group with exactly `environment` and the
        /// three standard files. Rust opens every other descriptor close-on-exec.
        pub(super) fn start(
            &self,
            exe: &Path,
            args: &[OsString],
            cwd: &Path,
            environment: &Environment,
            stdio: [&File; 3],
            window: bool,
        ) -> Result<Started> {
            let child = Command::new(exe)
                .args(args)
                .env_clear()
                .envs(environment.iter().map(|(key, value)| (key, value)))
                .current_dir(cwd)
                .stdin(stdio[0].try_clone()?)
                .stdout(stdio[1].try_clone()?)
                .stderr(stdio[2].try_clone()?)
                .process_group(0)
                .spawn()
                .map_err(|error| {
                    Error::new(
                        "PROCESS_START",
                        format!("Cannot start {}: {error}", exe.display()),
                    )
                })?;
            let pid = child.id();
            let member = Rc::new(RefCell::new(Member {
                child,
                window,
                exit: None,
            }));
            self.members.borrow_mut().push(member.clone());
            Ok(Started { member, pid })
        }
    }

    pub(super) struct Started {
        member: Rc<RefCell<Member>>,
        pub(super) pid: u32,
    }

    impl Started {
        /// There is no suspended start: the process already runs.
        pub(super) fn resume(self) -> Result<Proc> {
            Ok(Proc(self.member))
        }
    }

    pub(super) struct Proc(Rc<RefCell<Member>>);

    impl Proc {
        pub(super) fn exit_code(&mut self) -> Result<Option<u32>> {
            self.0.borrow_mut().poll()
        }

        pub(super) fn kill(&mut self) {
            self.0.borrow_mut().signal(libc::SIGKILL);
        }
    }

    pub(super) type Environment = Vec<(OsString, OsString)>;

    pub(super) fn environment() -> Result<Environment> {
        crate::supervisor::game_environment()
    }

    pub(super) fn null_input() -> Result<File> {
        Ok(File::open("/dev/null")?)
    }

    #[derive(Debug, PartialEq, Eq)]
    struct FileStamp {
        device: u64,
        inode: u64,
        size: u64,
        modified: (i64, i64),
        /// A writer can put the modification time back; only the kernel sets this.
        changed: (i64, i64),
    }

    fn stamp(metadata: &fs::Metadata) -> FileStamp {
        FileStamp {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }

    /// Unix has no deny-write open. Each output's identity is recorded with its
    /// hash and checked again before every start (docs/design/macos.md).
    pub(super) struct OutputLocks(Vec<(PathBuf, FileStamp)>);

    impl OutputLocks {
        pub(super) fn check(&self) -> Result<()> {
            for (path, recorded) in &self.0 {
                let now = fs::symlink_metadata(path).ok().map(|m| stamp(&m));
                if now.as_ref() != Some(recorded) {
                    return Err(Error::new(
                        "RUNTIME_CHANGED",
                        format!(
                            "{} changed after the session was planned; rebuild and approve again",
                            path.display()
                        ),
                    ));
                }
            }
            Ok(())
        }
    }

    pub(super) fn lock_outputs(plan: &SessionPlan) -> Result<OutputLocks> {
        let root = planned_root(plan)?;
        let mut locks = vec![];
        let lock = |locks: &mut Vec<(PathBuf, FileStamp)>,
                    rel: &str,
                    output: &RuntimeOutput|
         -> Result<()> {
            let path = util::safe_join(&root, rel)?;
            let mut file = File::open(&path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || fs::symlink_metadata(&path)?.file_type().is_symlink() {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Runtime output must be a regular file",
                ));
            }
            check_output_bytes(&mut file, output)?;
            let recorded = stamp(&metadata);
            locks.push((path, recorded));
            Ok(())
        };
        for output in &plan.outputs {
            lock(&mut locks, &output.path, output)?;
        }
        // macOS: the windows run the bundle's copy, so it is hashed too, and its
        // Info.plist must be exactly the generated one.
        let bundle = plan_bundle(plan);
        if let Some(bundle) = &bundle {
            let output = plan
                .outputs
                .iter()
                .find(|output| output.path == bundle.output)
                .ok_or_else(|| Error::new("SESSION_RECORD", "The app bundle is not an output"))?;
            lock(&mut locks, &bundle.executable, output)?;
            let plist = util::safe_join(&root, &bundle.info_plist)?;
            active::check_plist(&plist, bundle)?;
            let recorded = stamp(&fs::symlink_metadata(&plist)?);
            locks.push((plist, recorded));
        }
        let locks = OutputLocks(locks);
        // The bytes just hashed are the ones on disk now.
        locks.check()?;
        Ok(locks)
    }

    /// The executable `pid` runs now, if it can be read.
    #[cfg(target_os = "macos")]
    fn running_image(pid: u32) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStrExt;
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer is writable for its whole length, which is passed.
        let length = unsafe {
            libc::proc_pidpath(
                pid as libc::c_int,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
            )
        };
        (length > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&buffer[..length as usize])))
    }

    #[cfg(not(target_os = "macos"))]
    fn running_image(pid: u32) -> Option<PathBuf> {
        fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    /// The recorded processes of `dir` that have no recorded exit and still run one
    /// of the plan's executables, with their roles.
    pub(super) fn recorded_alive(plan: &SessionPlan, dir: &Path) -> Result<Vec<(u32, String)>> {
        let Some(state) = read_state(dir)? else {
            return Ok(vec![]);
        };
        let images: Vec<PathBuf> = [Some(&plan.verify), plan.probe.as_ref(), Some(&plan.server)]
            .into_iter()
            .flatten()
            .chain(&plan.clients)
            .filter_map(|spec| spec.exe.canonicalize().ok())
            .collect();
        Ok(state
            .processes
            .into_iter()
            .filter(|process| process.exit_code.is_none())
            .filter(|process| {
                running_image(process.pid)
                    .and_then(|image| image.canonicalize().ok())
                    .is_some_and(|image| images.contains(&image))
            })
            .map(|process| (process.pid, process.role))
            .collect())
    }

    /// Signals the process group of a process [`recorded_alive`] just found.
    pub(super) fn signal_recorded(pid: u32, signal: libc::c_int) {
        // SAFETY: kill has no memory preconditions. Each role process leads its own
        // group, and the caller found it running the plan's executable.
        unsafe {
            libc::kill(-(pid as libc::pid_t), signal);
        }
    }
}

/// Transport arguments are already bound by the manifest and prepared recipe.
/// Never inject this flag or attach its child stdout to a normal role log.
#[cfg(windows)]
fn checked_windows_role_control(
    package: &str,
    spec: &ProcessSpec,
    verified_planned_role: bool,
    private_pipe: bool,
) -> Result<()> {
    let flags = spec
        .args
        .iter()
        .filter(|arg| is_private_control_flag(arg))
        .count();
    if !private_pipe && flags == 0 {
        return Ok(());
    }
    let expected = match spec.role.as_str() {
        "server-lobby-host" => Some(&["--lobby", "--join-token-file"][..]),
        "client-joiner" => Some(
            &[
                "--frontend",
                "--join-only",
                "--join-on-start",
                "--join-code-file",
            ][..],
        ),
        _ => None,
    };
    if package != "bo2rust"
        || !verified_planned_role
        || !private_pipe
        || flags != 1
        || !spec.args.windows(2).any(|p| {
            p[0] == "--internet-control"
                && (p[1] == "private-stdio-v1"
                    || (spec.role == "server-lobby-host" && p[1] == "private-stdio-v2"))
        })
        || !expected.is_some_and(|flags| {
            flags
                .iter()
                .all(|flag| spec.args.iter().any(|arg| arg == flag))
        })
    {
        return Err(Error::new(
            "INTERNET_CONTROLLER_REQUIRED",
            "This internet role needs a verified BO2 runtime, approved recipe, and private controller.",
        ));
    }
    Ok(())
}

fn is_private_control_flag(arg: &str) -> bool {
    arg == "--internet-control" || arg.starts_with("--internet-control=")
}

/// The file-based host entry cannot authenticate a seat or carry ICE secrets.
/// Refuse the entire plan before ownership, verification, or any child starts,
/// including if a marker was inserted into a probe or another non-network role.
#[cfg(any(windows, unix))]
fn require_ordinary_roles(plan: &SessionPlan) -> Result<()> {
    let roles = [Some(&plan.verify), plan.probe.as_ref(), Some(&plan.server)]
        .into_iter()
        .flatten()
        .chain(&plan.clients);
    if roles
        .flat_map(|role| &role.args)
        .any(|arg| is_private_control_flag(arg))
    {
        return Err(Error::new(
            "INTERNET_CONTROLLER_REQUIRED",
            "An Internet session must be started by the authenticated in-memory controller.",
        ));
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod windows_private_role_tests {
    use super::*;
    use crate::ports::internet_control::{
        AuthorityOffer, ControllerFrame, ControllerIceServer, ControllerLease, ControllerOutput,
        OwnedInternetAuthority, TrustedControllerIce,
    };
    use std::{cell::Cell, io};

    #[test]
    fn controller_flag_requires_exact_windows_role_and_never_ordinary_stdio() {
        let mut authority = ProcessSpec {
            role: "server-lobby-host".into(),
            instance: 1,
            exe: PathBuf::from("approved-test-image.exe"),
            args: [
                "server",
                "--lobby",
                "tdm",
                "--join-token-file",
                "private.token",
            ]
            .map(String::from)
            .to_vec(),
        };
        assert!(checked_windows_role_control("bo2rust", &authority, false, false).is_ok());
        assert!(checked_windows_role_control("bo2rust", &authority, true, true).is_err());
        authority
            .args
            .extend(["--internet-control".into(), "private-stdio-v1".into()]);
        assert!(checked_windows_role_control("bo2rust", &authority, true, true).is_ok());
        for (package, checked, pipe) in [
            ("bo2rust", false, true),
            ("bo2rust", true, false),
            ("other", true, true),
        ] {
            let error =
                checked_windows_role_control(package, &authority, checked, pipe).unwrap_err();
            assert_eq!(error.code, "INTERNET_CONTROLLER_REQUIRED");
        }
        authority
            .args
            .push("--internet-control=private-stdio-v1".into());
        assert!(checked_windows_role_control("bo2rust", &authority, true, true).is_err());
        authority.role = "server-identity-only".into();
        assert!(checked_windows_role_control("bo2rust", &authority, true, true).is_err());
    }

    #[test]
    fn windows_job_inherits_only_private_controller_input_and_output() {
        let process = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        struct FixtureDir(PathBuf);
        impl Drop for FixtureDir {
            fn drop(&mut self) {
                for dir in [self.0.join("guest"), self.0.join("timeout"), self.0.clone()] {
                    let logs = dir.join("logs");
                    for name in [
                        "server-lobby-host-1.stdout.log",
                        "server-lobby-host-1.stderr.log",
                        "client-joiner-1.stdout.log",
                        "client-joiner-1.stderr.log",
                    ] {
                        let _ = fs::remove_file(logs.join(name));
                    }
                    let _ = fs::remove_file(dir.join("guest-answer.ok"));
                    let _ = fs::remove_dir(logs);
                    let _ = fs::remove_dir(dir);
                }
            }
        }
        let cwd =
            FixtureDir(std::env::temp_dir().join(format!("nosblox-private-{}", util::unique_id())));
        fs::create_dir(&cwd.0).unwrap();
        // Real Win32 Job/handle inheritance with a non-networked protocol fixture.
        // Values enter only through stdin, never argv or the ordinary role logs.
        let ready = r#"
$ErrorActionPreference = 'Stop'
$x = [Console]::ReadLine() | ConvertFrom-Json
[Console]::Error.WriteLine('discarded-private-fixture')
if ($x.session.Length -eq 32 -and $x.ice[0].credential -and $x.relay_only) {
    [Console]::WriteLine('ordinary output cannot reach controller events')
    [Console]::WriteLine('INTERNET_CONTROL_READY')
} else { [Console]::WriteLine('INTERNET_CONTROL_INVALID') }
$offer = [Console]::ReadLine() | ConvertFrom-Json
if ($offer.session -ne $x.session -or $offer.slot -ne 0 -or $offer.key.Length -ne 64 -or $offer.guest_signer.Length -ne 64) { exit 5 }
$answer = @{ session = $offer.session; slot = $offer.slot; sealed = $offer.sealed } | ConvertTo-Json -Compress
[Console]::WriteLine('INTERNET_ANSWER ' + $answer)
[void][Console]::ReadLine()
"#;
        let silent = "[void][Console]::ReadLine(); [void][Console]::ReadLine()";
        let active = Cell::new(true);
        let live = || active.get();
        let start = |job_name: &str, dir: &Path, body: &str, timeout| {
            let expires = Instant::now() + Duration::from_secs(15);
            OwnedInternetAuthority::start(
                TrustedControllerIce {
                    servers: vec![ControllerIceServer {
                        urls: vec!["turn:127.0.0.1:9".into()],
                        username: "fixture-user".into(),
                        credential: "fixture-private-input".into(),
                    }],
                    relay_only: true,
                    expires,
                },
                ControllerLease {
                    session: "aa".repeat(16),
                    slot: 0,
                    expires,
                    is_live: &live,
                },
                timeout,
                |ends| {
                    let cleanup = host::spawn_verified_role_fixture(
                        process.clone(),
                        body,
                        dir,
                        job_name.into(),
                        false,
                        ends,
                    )
                    .map_err(|_| io::Error::other("Windows verified fixture role did not start"))?;
                    Ok(Box::new(cleanup))
                },
            )
        };
        let job_name = format!("nosblox-fixture-private-{}", util::unique_id());
        let mut role = start(&job_name, &cwd.0, ready, Duration::from_secs(5)).unwrap();
        let job = sys::Job::open(&job_name).unwrap().unwrap();
        assert!(job.active().unwrap() > 0);
        let sealed = "bc".repeat(35);
        let deadline = Instant::now() + Duration::from_secs(3);
        role.send_offer(
            AuthorityOffer {
                frame: ControllerFrame::for_seat("aa".repeat(16), 0, sealed.clone()).unwrap(),
                expires_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
                    + 10,
                guest_signer: "dd".repeat(32),
                key: "ee".repeat(32),
            },
            deadline,
        )
        .unwrap();
        let ControllerOutput::Frame(answer) = role.receive_until(deadline).unwrap() else {
            panic!("missing fixture answer");
        };
        assert_eq!(answer.into_sealed(), sealed);
        active.set(false);
        assert_eq!(
            role.receive_until(Instant::now() + Duration::from_secs(2))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(job.active().unwrap(), 0);
        drop(role);
        active.set(true);
        for extension in ["stdout", "stderr"] {
            let log = cwd
                .0
                .join("logs")
                .join(format!("server-lobby-host-1.{extension}.log"));
            assert_eq!(fs::metadata(log).unwrap().len(), 0);
        }
        let timeout_dir = cwd.0.join("timeout");
        fs::create_dir(&timeout_dir).unwrap();
        let timeout_name = format!("nosblox-fixture-timeout-{}", util::unique_id());
        let timeout = start(
            &timeout_name,
            &timeout_dir,
            silent,
            Duration::from_millis(200),
        )
        .err()
        .unwrap();
        assert_eq!(timeout.kind(), io::ErrorKind::TimedOut);
        assert!(sys::Job::open(&timeout_name).unwrap().is_none());

        let guest_dir = cwd.0.join("guest");
        fs::create_dir(&guest_dir).unwrap();
        let guest_job = format!("nosblox-fixture-guest-{}", util::unique_id());
        let script = r#"
$ErrorActionPreference = 'Stop'
$seat = [Console]::ReadLine() | ConvertFrom-Json
if ($seat.key.Length -ne 64 -or $seat.guest_signer.Length -ne 64 -or -not $seat.ice[0].credential) { exit 7 }
$frame = @{ session = $seat.session; slot = $seat.slot; sealed = ('bc' * 35) } | ConvertTo-Json -Compress
[Console]::WriteLine('INTERNET_OFFER ' + $frame)
$answer = [Console]::ReadLine() | ConvertFrom-Json
if ($answer.session -ne $seat.session -or $answer.slot -ne $seat.slot -or $answer.sealed -ne ('ef' * 35)) { exit 8 }
[IO.File]::WriteAllText((Join-Path $pwd 'guest-answer.ok'), 'accepted')
[void][Console]::ReadLine()
"#;
        let deadline = Instant::now() + Duration::from_secs(5);
        let session = "ab".repeat(16);
        let (mut guest, offer) = OwnedInternetAuthority::start_guest(
            TrustedControllerIce {
                servers: vec![ControllerIceServer {
                    urls: vec!["turn:127.0.0.1:9".into()],
                    username: "fixture-user".into(),
                    credential: "private-fixture".into(),
                }],
                relay_only: true,
                expires: deadline,
            },
            crate::ports::internet_control::PrivateSeatBinding {
                session: session.clone(),
                slot: 1,
                expires_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
                    + 10,
                guest_signer: "aa".repeat(32),
                key: "cc".repeat(32),
            },
            ControllerLease {
                session: session.clone(),
                slot: 1,
                expires: deadline,
                is_live: &live,
            },
            deadline,
            |ends| {
                host::spawn_verified_role_fixture(
                    process.clone(),
                    script,
                    &guest_dir,
                    guest_job.clone(),
                    true,
                    ends,
                )
                .map(|cleanup| Box::new(cleanup) as Box<dyn FnOnce()>)
                .map_err(io::Error::other)
            },
        )
        .unwrap();
        assert_eq!(offer.into_sealed(), "bc".repeat(35));
        guest
            .apply_guest_answer(
                ControllerFrame::for_seat(session, 1, "ef".repeat(35)).unwrap(),
                deadline,
            )
            .unwrap();
        let marker = guest_dir.join("guest-answer.ok");
        while !marker.is_file() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        assert_eq!(fs::read_to_string(marker).unwrap(), "accepted");
        guest.stop();
        assert!(sys::Job::open(&guest_job).unwrap().is_none());
        for extension in ["stdout", "stderr"] {
            let log = guest_dir
                .join("logs")
                .join(format!("client-joiner-1.{extension}.log"));
            assert_eq!(fs::metadata(log).unwrap().len(), 0);
        }
    }
}

#[cfg(all(test, unix))]
mod private_internet_pipe_tests {
    use super::*;
    use crate::ports::internet_control::{
        ControllerChildStdio, ControllerIceServer, ControllerLease, OwnedInternetAuthority,
        TrustedControllerIce,
    };
    use std::{cell::Cell, ffi::OsString, fs::File, io};

    #[test]
    fn verified_authority_handoff_closes_and_reaps_on_revocation_or_startup_timeout() {
        let job = sys::Job::create("fixture-internet-controller").unwrap();
        let environment = sys::environment().unwrap();
        let stderr = File::options().write(true).open("/dev/null").unwrap();
        // Verify shape, never pass the dummy credential to argv. Only the JSON
        // sent down the anonymous pipe contains its value.
        let authority = r#"IFS= read -r secret || exit 2
case "$secret" in
  *'"session"'*'"ice"'*'"credential"'*'"relay_only"'*) printf '%s\n' 'ordinary output' INTERNET_CONTROL_READY ;;
  *) printf '%s\n' INTERNET_CONTROL_INVALID ;;
esac
IFS= read -r command"#;
        let silent = "IFS= read -r start; IFS= read -r command";
        let active = Cell::new(true);
        let live = || active.get();
        let start = |body: &str, timeout| {
            let args = [OsString::from("-c"), OsString::from(body)];
            let expires = Instant::now() + Duration::from_secs(10);
            OwnedInternetAuthority::start(
                TrustedControllerIce {
                    servers: vec![ControllerIceServer {
                        urls: vec!["turn:127.0.0.1:9".into()],
                        username: "synthetic-user".into(),
                        credential: "synthetic-credential".into(),
                    }],
                    relay_only: true,
                    expires,
                },
                ControllerLease {
                    session: "aa".repeat(16),
                    slot: 0,
                    expires,
                    is_live: &live,
                },
                timeout,
                |child_ends: ControllerChildStdio| {
                    let mut child = job
                        .start(
                            Path::new("/bin/sh"),
                            &args,
                            Path::new("/"),
                            &environment,
                            child_ends.files(&stderr),
                            false,
                        )
                        .and_then(|role| role.resume())
                        .map_err(|_| io::Error::other("Dummy authority could not start."))?;
                    Ok(Box::new(move || {
                        child.kill();
                        let deadline = Instant::now() + Duration::from_secs(2);
                        while child.exit_code().unwrap().is_none() && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }))
                },
            )
        };
        let mut ready = start(authority, Duration::from_secs(3)).unwrap();
        assert_eq!(job.active().unwrap(), 1);
        active.set(false);
        let canceled = ready
            .receive_until(Instant::now() + Duration::from_secs(3))
            .err()
            .unwrap();
        assert_eq!(canceled.kind(), io::ErrorKind::Interrupted);
        assert_eq!(job.active().unwrap(), 0);
        drop(ready);
        active.set(true);
        let timeout = start(silent, Duration::from_millis(80)).err().unwrap();
        assert_eq!(timeout.kind(), io::ErrorKind::TimedOut);
        assert_eq!(job.active().unwrap(), 0);
    }
}

#[cfg(windows)]
fn wait_controller_frame(
    controller: &mut super::internet_control::OwnedInternetAuthority<'_>,
    input: &std::sync::mpsc::Receiver<super::internet_control::ControllerFrame>,
    deadline: Instant,
) -> Result<super::internet_control::ControllerFrame> {
    use std::sync::mpsc::RecvTimeoutError;
    loop {
        controller
            .poll_lease()
            .map_err(|_| internet_controller_failed())?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(internet_controller_failed());
        }
        match input.recv_timeout(POLL.min(remaining)) {
            Ok(frame) => return Ok(frame),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(internet_controller_failed()),
        }
    }
}

#[cfg(any(windows, unix))]
mod host {
    use super::*;
    use std::{
        ffi::OsString,
        fs::{File, OpenOptions},
        io::{Seek, SeekFrom},
    };
    use sys::{Environment, Job, OutputLocks, Proc};

    /// The receipt the plan was made from is still the imported one.
    fn check_prepared_unchanged(plan: &SessionPlan) -> Result<()> {
        let folder = prepared::read_folder(&plan.assets_dir)?;
        if folder.receipt_sha256 != plan.receipt_sha256 {
            return Err(Error::new(
                "PREPARED_CHANGED",
                "The prepared folder changed after the session was planned; launch again",
            ));
        }
        Ok(())
    }

    struct Process {
        record: usize,
        handle: Proc,
    }

    struct Host<'a> {
        plan: &'a SessionPlan,
        state: SessionState,
        job: Job,
        processes: Vec<Process>,
        /// Index of the server in `processes`, once it has started (Play and lobby host).
        server: Option<usize>,
        /// Indexes of the clients in `processes`.
        clients: Vec<usize>,
        environment: Environment,
        terminated: bool,
        locks: Option<OutputLocks>,
        #[cfg(windows)]
        roles_verified: bool,
        /// The join code, in memory only (lobby host and joiner), for the code scan
        /// and to keep it out of the recorded failure arguments.
        code: Option<String>,
        /// The joiner window's stdout read so far, and its unfinished line.
        stdout_offset: u64,
        line: Vec<u8>,
        skipping_line: bool,
        tracker: join::JoinTracker,
        join_final: bool,
        /// What the diagnostics records last reported (docs/design/diagnostics.md 4.7).
        logged: Logged,
        view: view::Publisher,
    }

    /// The state last written to the diagnostics, so each change is one record.
    #[derive(Default)]
    struct Logged {
        phase: Option<Phase>,
        lobby_open: bool,
        stop_requested: bool,
        join: Option<JoinOutcome>,
        error: Option<String>,
        current: Option<control::Connection>,
        current_checked: Option<Instant>,
    }

    impl<'a> Host<'a> {
        fn new(
            plan: &'a SessionPlan,
            state: SessionState,
            job: Job,
            view: view::Publisher,
        ) -> Self {
            Self {
                plan,
                state,
                job,
                processes: vec![],
                server: None,
                clients: vec![],
                environment: Environment::default(),
                terminated: false,
                locks: None,
                #[cfg(windows)]
                roles_verified: false,
                code: None,
                stdout_offset: 0,
                line: vec![],
                skipping_line: false,
                tracker: join::JoinTracker::default(),
                join_final: false,
                view,
                logged: Logged {
                    phase: Some(Phase::Starting),
                    ..Logged::default()
                },
            }
        }

        fn save(&mut self) {
            self.report();
            // Readers may hold the file briefly; a failed write is retried on the next change.
            for _ in 0..5 {
                if write_state(self.plan, &self.state).is_ok() {
                    self.publish_view();
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// One diagnostics record per change of phase, lobby, stop request, join
        /// outcome or error. Built field by field: the plan and state are never
        /// serialized into a record (the plan holds the shutdown token).
        fn report(&mut self) {
            use nosblox_diag::Level;
            let plan = self.plan;
            if self.state.error.as_ref().map(|error| &error.code) != self.logged.error.as_ref() {
                self.logged.error = self.state.error.as_ref().map(|error| error.code.clone());
                if let Some(error) = &self.state.error {
                    super::super::diag::session(
                        if error.code == "STOPPED" {
                            Level::Info
                        } else {
                            Level::Error
                        },
                        "session.error",
                        plan,
                        serde_json::json!({"code": error.code,
                            "error": nosblox_diag::text(&error.message)}),
                    );
                }
            }
            if self.state.stop_requested && !self.logged.stop_requested {
                self.logged.stop_requested = true;
                super::super::diag::session(
                    Level::Info,
                    "session.stop",
                    plan,
                    serde_json::json!({"step": "seen-by-host"}),
                );
            }
            if self.state.lobby_open && !self.logged.lobby_open {
                self.logged.lobby_open = true;
                super::super::diag::session(
                    Level::Info,
                    "session.lobby",
                    plan,
                    serde_json::json!({"open": true, "server": self.state.server}),
                );
            }
            if self.state.join.is_some() && self.state.join != self.logged.join {
                self.logged.join = self.state.join.clone();
                // The outcome holds only the closed failure ID and an argument the
                // host already checked for the code (`client_line`).
                let (state, failure) = match &self.state.join {
                    Some(JoinOutcome::Joining) => ("joining", None),
                    Some(JoinOutcome::Admitted) => ("admitted", None),
                    Some(JoinOutcome::Failed { failure }) => ("failed", Some(failure.clone())),
                    None => ("none", None),
                };
                super::super::diag::session(
                    if failure.is_some() {
                        Level::Warn
                    } else {
                        Level::Info
                    },
                    "session.join",
                    plan,
                    serde_json::json!({"state": state, "failure": failure,
                        "server": self.state.server, "final": self.join_final}),
                );
            }
            if self.logged.phase.as_ref() != Some(&self.state.phase) {
                self.logged.phase = Some(self.state.phase.clone());
                let phase = match self.state.phase {
                    Phase::Starting => "starting",
                    Phase::Ready => "ready",
                    Phase::Finished => "finished",
                    Phase::Failed => "failed",
                };
                let mut fields = serde_json::json!({"phase": phase, "server": self.state.server,
                    "host_pid": self.state.host_pid});
                if self.state.terminal() {
                    fields["code"] = self.state.error.as_ref().map(|e| e.code.clone()).into();
                    fields["code_scan"] = self.state.code_scan.clone().into();
                    fields["exits"] = self
                        .state
                        .processes
                        .iter()
                        .map(|process| {
                            serde_json::json!({"role": process.role, "instance": process.instance,
                                "pid": process.pid, "exit": process.exit_code,
                                "terminated": process.terminated})
                        })
                        .collect::<Vec<_>>()
                        .into();
                    fields["notes"] = self.state.notes.len().into();
                }
                super::super::diag::session(
                    if self.state.phase == Phase::Failed {
                        Level::Error
                    } else {
                        Level::Info
                    },
                    "session.phase",
                    plan,
                    fields,
                );
            }
        }

        /// `session.step`: one record per host step with its outcome and duration.
        fn step<T>(&mut self, name: &str, run: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
            let started = Instant::now();
            super::super::diag::session(
                nosblox_diag::Level::Debug,
                "session.step",
                self.plan,
                serde_json::json!({"step": name, "state": "begin"}),
            );
            let result = run(self);
            let mut fields = match &result {
                Ok(_) => serde_json::json!({"ok": true}),
                Err(error) => {
                    let mut fields = super::super::diag::error(error);
                    fields["ok"] = false.into();
                    fields
                }
            };
            fields["step"] = name.into();
            fields["state"] = "end".into();
            fields["ms"] = super::super::diag::ms(started).into();
            super::super::diag::session(
                if result.is_ok() {
                    nosblox_diag::Level::Info
                } else {
                    nosblox_diag::Level::Error
                },
                "session.step",
                self.plan,
                fields,
            );
            result
        }

        /// Refresh the window connection and server roster about every 250 ms.
        fn watch_view(&mut self) {
            if self
                .logged
                .current_checked
                .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
            {
                return;
            }
            self.logged.current_checked = Some(Instant::now());
            self.publish_view();
        }

        fn publish_view(&mut self) {
            let Ok(current) = self
                .view
                .refresh(self.plan, &self.state, self.code.as_deref())
            else {
                return;
            };
            if current != self.logged.current {
                if let Some(now) = &current {
                    control::log_current(&self.plan.session_id, now, "session-host");
                }
                self.logged.current = current;
            }
        }

        fn note(&mut self, note: String) {
            if !self.state.notes.contains(&note) {
                super::super::diag::session(
                    nosblox_diag::Level::Warn,
                    "session.note",
                    self.plan,
                    serde_json::json!({"note": nosblox_diag::text(&note)}),
                );
                self.state.notes.push(note);
            }
        }

        /// Starts one process in the Job; returns its index in `processes`. A game
        /// `window` is the target of close requests.
        fn spawn(&mut self, spec: &ProcessSpec, window: bool) -> Result<usize> {
            #[cfg(windows)]
            {
                self.spawn_with_private_stdio(spec, window, None)
            }
            #[cfg(unix)]
            {
                self.spawn_role(spec, window)
            }
        }

        #[cfg(windows)]
        fn spawn_with_private_stdio(
            &mut self,
            spec: &ProcessSpec,
            window: bool,
            control: Option<crate::ports::internet_control::ControllerChildStdio>,
        ) -> Result<usize> {
            let approved_role = self.roles_verified
                && match spec.role.as_str() {
                    "server-lobby-host" => {
                        !window
                            && self.plan.kind == SessionKind::LobbyHost
                            && &self.plan.server == spec
                    }
                    "client-joiner" => {
                        window
                            && self.plan.kind == SessionKind::Joiner
                            && self.plan.clients.contains(spec)
                    }
                    _ => false,
                };
            checked_windows_role_control(
                &self.plan.package,
                spec,
                approved_role,
                control.is_some(),
            )?;
            self.spawn_role(spec, window, control)
        }

        fn spawn_role(
            &mut self,
            spec: &ProcessSpec,
            window: bool,
            #[cfg(windows)] control: Option<crate::ports::internet_control::ControllerChildStdio>,
        ) -> Result<usize> {
            if let Some(locks) = &self.locks {
                locks.check()?;
            }
            let logs = self.plan.session_dir.join("logs");
            fs::create_dir_all(&logs)?;
            let name = format!("{}-{}", spec.role, spec.instance);
            let stdout_path = logs.join(format!("{name}.stdout.log"));
            let stderr_path = logs.join(format!("{name}.stderr.log"));
            let create = |path: &Path| OpenOptions::new().write(true).create_new(true).open(path);
            let stdout = create(&stdout_path)?;
            let stderr = create(&stderr_path)?;
            let stdin = sys::null_input()?;
            let mut args: Vec<OsString> = spec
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
            if window && let Some(role) = self.plan.playtest {
                args.extend(role.args(&self.plan.session_dir));
            }
            // Controller stdout is only an anonymous pipe. Both normal log files
            // stay empty for private traffic, including the controller's stderr.
            #[cfg(windows)]
            let discarded;
            #[cfg(windows)]
            let stdio = if let Some(control) = &control {
                discarded = OpenOptions::new().write(true).open("NUL")?;
                control.files(&discarded)
            } else {
                [&stdin, &stdout, &stderr]
            };
            #[cfg(unix)]
            let stdio = [&stdin, &stdout, &stderr];
            let started = self.job.start(
                &spec.exe,
                &args,
                &self.plan.session_dir,
                &self.environment,
                stdio,
                window,
            )?;
            #[cfg(windows)]
            drop(control);
            // No arguments: the host put the shutdown token into them.
            super::super::diag::session(
                nosblox_diag::Level::Info,
                "session.process",
                self.plan,
                serde_json::json!({"role": spec.role, "instance": spec.instance,
                    "proc_pid": started.pid, "exe": spec.exe.display().to_string(),
                    "step": "spawned", "window": window}),
            );
            self.state.processes.push(ProcessRecord {
                role: spec.role.clone(),
                instance: spec.instance,
                pid: started.pid,
                #[cfg(windows)]
                created: Some(started.created),
                #[cfg(not(windows))]
                created: None,
                exit_code: None,
                terminated: false,
                stdout: stdout_path,
                stderr: stderr_path,
            });
            self.save();
            let handle = started.resume()?;
            self.processes.push(Process {
                record: self.state.processes.len() - 1,
                handle,
            });
            Ok(self.processes.len() - 1)
        }

        fn exit_of(&self, index: usize) -> Option<u32> {
            self.state.processes[self.processes[index].record].exit_code
        }

        /// Waits for one process to exit within `timeout_ms`; a stop request ends the
        /// wait with `STOPPED`, the deadline ends the process with `timeout`.
        fn wait_exit(
            &mut self,
            index: usize,
            timeout_ms: u64,
            during: &str,
            timeout: Error,
        ) -> Result<u32> {
            let deadline = Instant::now() + Duration::from_millis(timeout_ms);
            loop {
                self.poll()?;
                if self.plan.shutdown_file.exists() {
                    return Err(Error::new("STOPPED", format!("Stopped while {during}")));
                }
                if let Some(code) = self.exit_of(index) {
                    return Ok(code);
                }
                if Instant::now() >= deadline {
                    self.processes[index].handle.kill();
                    let record = self.processes[index].record;
                    self.state.processes[record].terminated = true;
                    return Err(timeout);
                }
                std::thread::sleep(POLL);
            }
        }

        /// `t6-prepare verify` under this Job, bounded; exit 0 and a complete,
        /// install-checked report are required (prepared::verify_result).
        fn verify_prepared(&mut self) -> Result<()> {
            let spec = self.plan.verify.clone();
            let index = self.spawn(&spec, false)?;
            let timeout_ms = self.plan.verify_timeout_ms;
            let code = self.wait_exit(
                index,
                timeout_ms,
                "the prepared folder was being verified",
                Error::new(
                    "PREPARED_VERIFY_FAILED",
                    format!(
                        "t6-prepare verify did not finish within {} s",
                        timeout_ms / 1000
                    ),
                ),
            )?;
            let stdout = &self.state.processes[self.processes[index].record].stdout;
            let mut bytes = vec![];
            File::open(stdout)?
                .take(prepared::MAX_VERIFY_STDOUT + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > prepared::MAX_VERIFY_STDOUT {
                return Err(Error::new(
                    "PREPARED_VERIFY_FAILED",
                    format!(
                        "t6-prepare verify printed more than {} bytes",
                        prepared::MAX_VERIFY_STDOUT
                    ),
                ));
            }
            prepared::verify_result(code, &bytes)
        }

        /// `t6-userinfo/v1` per seat, created new before any client starts; user-only
        /// for the lobby host and the joiner (JF2 step 2).
        fn write_userinfo(&self) -> Result<()> {
            for file in &self.plan.userinfo {
                let bytes = serde_json::to_vec(
                    &serde_json::json!({"schema": catalog::USERINFO_SCHEMA, "name": file.name}),
                )?;
                if bytes.len() > MAX_USERINFO_BYTES {
                    return Err(Error::new(
                        "SESSION_RECORD",
                        "A userinfo file exceeds 1 KiB",
                    ));
                }
                if self.plan.kind != SessionKind::Play {
                    secret::create_user_only(&file.path, &bytes)?;
                    continue;
                }
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&file.path)?;
                std::io::Write::write_all(&mut output, &bytes)?;
                output.sync_all()?;
            }
            Ok(())
        }

        /// The client launch file from the plan's members, `server` and a baseline.
        fn write_launch(&self, server: SocketAddr, baseline: &ReadyBaseline) -> Result<()> {
            let document = launch_document(&self.plan.launch_fields, server, baseline)?;
            if self.plan.launch_file.exists() {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "The client launch file already exists",
                ));
            }
            util::atomic_write(
                &self.plan.launch_file,
                &serde_json::to_vec_pretty(&document)?,
            )
        }

        /// `t6-client --protocol-version` under this Job (JF2 step 3, JF3 step 2):
        /// exit 0 within the bound and stdout exactly `T6_PROTOCOL <1..65535>`.
        fn probe(&mut self) -> Result<u16> {
            let spec = self.plan.probe.clone().ok_or_else(|| {
                Error::new("PORT_CONTRACT", "The session plan has no protocol probe")
            })?;
            let index = self.spawn(&spec, false)?;
            let timeout_ms = self.plan.probe_timeout_ms;
            let failed = |why: String| {
                Error::new(
                    "PROTOCOL_PROBE_FAILED",
                    format!("t6-client --protocol-version {why}"),
                )
            };
            let code = self.wait_exit(
                index,
                timeout_ms,
                "the protocol version was checked",
                failed(format!("did not finish within {} s", timeout_ms / 1000)),
            )?;
            let stdout = &self.state.processes[self.processes[index].record].stdout;
            let mut bytes = vec![];
            File::open(stdout)?
                .take(MAX_PROBE_STDOUT + 1)
                .read_to_end(&mut bytes)?;
            match join::parse_protocol(&bytes) {
                Some(protocol) if code == 0 => Ok(protocol),
                _ => Err(failed(format!(
                    "exited with {code} without printing exactly T6_PROTOCOL <1..65535>"
                ))),
            }
        }

        /// `server-identity-only` (JF3 step 3): exit 0 within the bound, then a valid
        /// `identity.json` with the same world checks as readiness.
        fn build_identity(&mut self) -> Result<Identity> {
            let spec = self.plan.server.clone();
            let index = self.spawn(&spec, false)?;
            let timeout_ms = self.plan.ready_timeout_ms;
            let code = self.wait_exit(
                index,
                timeout_ms,
                "this PC's world identity was built",
                Error::new(
                    "IDENTITY_TIMEOUT",
                    format!(
                        "The identity-only server did not finish within {} s",
                        timeout_ms / 1000
                    ),
                ),
            )?;
            if code != 0 {
                return Err(Error::new(
                    "IDENTITY_FAILED",
                    format!(
                        "The identity-only server exited with code {code} (0x{code:08x}); see {}",
                        self.state.processes[self.processes[index].record]
                            .stderr
                            .display()
                    ),
                ));
            }
            let identity = read_identity(&self.plan.ready_file)?;
            check_identity(&identity, &ReadinessExpectation::of(self.plan))?;
            Ok(identity)
        }

        fn poll(&mut self) -> Result<()> {
            let mut changed = false;
            let ended_by_stop =
                !self.terminated && self.plan.session_dir.join(JOB_ENDED_MARKER).exists();
            if ended_by_stop {
                self.note(if self.plan.kind == SessionKind::Joiner {
                    "Ended the Job Object: stopped by nosblox (t6-client has no stop file)".into()
                } else {
                    "Ended the Job Object: `stop` grace period expired".into()
                });
            }
            for process in &mut self.processes {
                let record = &mut self.state.processes[process.record];
                if record.exit_code.is_none()
                    && let Some(code) = process.handle.exit_code()?
                {
                    record.exit_code = Some(code);
                    record.terminated |= ended_by_stop && code == TERMINATED_EXIT_CODE;
                    changed = true;
                    super::super::diag::session(
                        if code == 0 {
                            nosblox_diag::Level::Info
                        } else {
                            nosblox_diag::Level::Warn
                        },
                        "session.process",
                        self.plan,
                        serde_json::json!({"role": record.role, "instance": record.instance,
                            "proc_pid": record.pid, "step": "exited", "exit": code,
                            "terminated": record.terminated}),
                    );
                }
            }
            if changed {
                self.save();
            }
            Ok(())
        }

        fn server_exit(&self) -> Option<u32> {
            self.server.and_then(|index| self.exit_of(index))
        }

        fn await_ready(&mut self) -> Result<Box<Readiness>> {
            self.await_ready_with(|| Ok(()))
        }

        fn await_ready_with(
            &mut self,
            mut check_lease: impl FnMut() -> Result<()>,
        ) -> Result<Box<Readiness>> {
            let expect = ReadinessExpectation::of(self.plan);
            let deadline = Instant::now() + Duration::from_millis(self.plan.ready_timeout_ms);
            loop {
                check_lease()?;
                self.poll()?;
                if let ReadyRead::Ready(ready) = read_readiness(&self.plan.ready_file)? {
                    check_readiness(&ready, &expect)?;
                    super::super::diag::session(
                        nosblox_diag::Level::Info,
                        "session.process",
                        self.plan,
                        serde_json::json!({"role": self.plan.server.role, "step": "ready",
                            "address": ready.address.to_string()}),
                    );
                    return Ok(ready);
                }
                if let (Some(code), Some(index)) = (self.server_exit(), self.server) {
                    return Err(Error::new(
                        "SERVER_EXITED",
                        format!(
                            "The server exited with code {code} (0x{code:08x}) before it was ready; see {}",
                            self.state.processes[self.processes[index].record]
                                .stderr
                                .display()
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
            super::super::diag::session(
                nosblox_diag::Level::Warn,
                "session.stop",
                self.plan,
                serde_json::json!({"step": "terminate-job", "reason": reason}),
            );
            self.job.terminate()?;
            self.save();
            Ok(())
        }

        /// Asks the server to stop through its own shutdown file and the game windows
        /// to close, then ends the Job.
        fn end(&mut self, reason: &str) -> Result<()> {
            if self.job.active()? == 0 {
                return Ok(());
            }
            let mut asked = false;
            if self.server.is_some() && self.server_exit().is_none() {
                if let Err(error) = write_shutdown(self.plan) {
                    self.note(format!("Shutdown request failed: {error}"));
                }
                asked = true;
            }
            // A window still on its main menu never sees its server go (JF7).
            let pids: Vec<u32> = self
                .state
                .processes
                .iter()
                .filter(|process| process.exit_code.is_none())
                .map(|process| process.pid)
                .collect();
            asked |= self.job.close_windows(&pids).unwrap_or(0) > 0;
            if asked {
                let grace = Instant::now() + Duration::from_millis(self.plan.stop_grace_ms);
                while self.job.active()? > 0 && Instant::now() < grace {
                    self.poll()?;
                    std::thread::sleep(POLL);
                }
            }
            if self.job.active()? > 0 {
                self.terminate_job(reason)?;
            }
            Ok(())
        }

        fn run(
            &mut self,
            data_dir: &Path,
            #[cfg(windows)] controller: Option<ProvisionedInternet>,
        ) -> Result<()> {
            #[cfg(windows)]
            if let Some(controller) = &controller {
                controller.check()?;
            }
            if crate::supervisor::is_elevated()? {
                return Err(Error::new(
                    "ELEVATED_LAUNCH",
                    "Port launch refused: nosblox is elevated. Run it from a normal, unelevated terminal.",
                ));
            }
            self.locks = Some(sys::lock_outputs(self.plan)?);
            // Only plans rooted in the launch folder start (P4.3), and a reachable
            // lobby only from the path the firewall knows.
            if planned_root(self.plan)? != active::root_of(&self.plan.runtime_dir)? {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "This session plan runs from a build folder; plan the session again",
                ));
            }
            let layout = Layout::new(data_dir, &self.plan.package)?;
            self.step("checks", |host| {
                active::check_manifest(&layout, &host.plan.rev, &host.plan.outputs)?;
                crate::ports::firewall::check_here(host.plan)?;
                #[cfg(windows)]
                if let Some(controller) = &controller {
                    let root = util::local_data_root()
                        .ok_or_else(internet_controller_failed)?
                        .canonicalize()?;
                    let (spec, path) = match controller {
                        ProvisionedInternet::Authority(_) | ProvisionedInternet::Group(_) => {
                            (&host.plan.server, "release/t6-session.exe")
                        }
                        ProvisionedInternet::Guest(_) => (
                            host.plan
                                .clients
                                .first()
                                .ok_or_else(internet_controller_failed)?,
                            "release/t6-client.exe",
                        ),
                    };
                    let stable = crate::ports::firewall::stable_path(&root, "bo2rust", path);
                    if !crate::ports::firewall::same_path(&spec.exe.canonicalize()?, &stable) {
                        return Err(Error::new(
                            "FIREWALL_PATH",
                            "The Internet role must use the standard Windows launch path.",
                        ));
                    }
                }
                check_runtime_blocklist(data_dir, &host.plan.artifacts)?;
                check_prepared_unchanged(host.plan)
            })?;
            self.environment = sys::environment()?;
            fs::create_dir_all(&self.plan.save_dir)?;
            if let Some(join) = &self.plan.join {
                #[cfg(windows)]
                if let Some(ProvisionedInternet::Guest(guest)) = &controller {
                    secret::create_user_only(&join.join_code_file, guest.join_code.as_bytes())?;
                }
                // Ordinary sessions write it in `start_joiner`; retain for the code scan.
                self.code = Some(secret::read_join_code(&join.join_code_file)?);
            }
            self.step("verify", Self::verify_prepared)?;
            // Verify read the folder; it must still be the planned one.
            check_prepared_unchanged(self.plan)?;
            #[cfg(windows)]
            {
                self.roles_verified = true;
                if let Some(controller) = controller {
                    return match controller {
                        ProvisionedInternet::Authority(authority) => {
                            self.run_internet_authority(authority)
                        }
                        ProvisionedInternet::Group(group) => self.run_internet_group(group),
                        ProvisionedInternet::Guest(guest) => self.run_internet_guest(guest),
                    };
                }
            }
            match self.plan.kind {
                SessionKind::Play => self.run_play(),
                SessionKind::LobbyHost => self.run_lobby_host(),
                SessionKind::Joiner => self.run_joiner(),
            }
        }

        fn start_clients(&mut self) -> Result<()> {
            for client in self.plan.clients.clone() {
                let index = self.spawn(&client, true)?;
                self.clients.push(index);
            }
            Ok(())
        }

        fn run_play(&mut self) -> Result<()> {
            self.write_userinfo()?;
            let server = self.plan.server.clone();
            self.server = Some(self.spawn(&server, false)?);
            let ready = self.step("ready", Self::await_ready)?;
            self.state.server = Some(ready.address.to_string());
            self.write_launch(ready.address, &ready.baseline)?;
            self.step("clients", Self::start_clients)?;
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise(|| Ok(()))
        }

        /// JF2 steps 2-7: secrets, probe, server on the LAN address, launch file,
        /// one host window, then the user-only invite.
        fn run_lobby_host(&mut self) -> Result<()> {
            let lobby =
                self.plan.lobby.clone().ok_or_else(|| {
                    Error::new("SESSION_RECORD", "The lobby host plan is incomplete")
                })?;
            let code = secret::new_join_code()?;
            self.code = Some(code.clone());
            secret::create_user_only(&lobby.host_token_file, random_token()?.as_bytes())?;
            secret::create_user_only(&lobby.join_code_file, code.as_bytes())?;
            // SD15 (2026-12-01): the window's control folder exists from the start, so
            // in-game invites reach a window that never switched. User-only, deleted
            // with the secrets at the end; a later switch finds it and keeps it.
            secret::ensure_user_only_dir(&self.plan.session_dir.join(secret::CONTROL_DIR))?;
            self.write_userinfo()?;
            let protocol = self.step("probe", Self::probe)?;
            let server = self.plan.server.clone();
            self.server = Some(self.spawn(&server, false)?);
            let ready = self.step("ready", Self::await_ready)?;
            let SocketAddr::V4(address) = ready.address else {
                return Err(Error::new(
                    "READINESS_ADDRESS",
                    "The lobby host server reported a non-IPv4 address",
                ));
            };
            self.state.server = Some(ready.address.to_string());
            self.write_launch(ready.address, &ready.baseline)?;
            self.step("clients", Self::start_clients)?;
            let invite = JoinInvite::new(address, &code, protocol)?;
            secret::create_user_only(&lobby.invite_file, &invite.to_json()?)?;
            // The lobby's join details, without the code (diagnostics.md 4.6).
            super::super::diag::session(
                nosblox_diag::Level::Info,
                "details.generate",
                self.plan,
                serde_json::json!({"address": address.to_string(), "protocol": protocol,
                    "rev": super::super::diag::short(&self.plan.rev),
                    "prepared": super::super::diag::short(&self.plan.prepared_digest)}),
            );
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise(|| Ok(()))
        }

        #[cfg(windows)]
        fn run_internet_authority(&mut self, controller: InternetAuthorityLaunch) -> Result<()> {
            use crate::ports::internet_control::{
                AuthorityOffer, ControllerLease, ControllerOutput, OwnedInternetAuthority,
            };

            controller.check()?;
            let lobby = self
                .plan
                .lobby
                .clone()
                .ok_or_else(internet_controller_failed)?;
            if self.plan.kind != SessionKind::LobbyHost || lobby.bind != Ipv4Addr::LOCALHOST {
                return Err(internet_controller_failed());
            }
            let InternetAuthorityLaunch {
                ice,
                binding,
                offer,
                seat_is_live,
                join_code,
                answer,
            } = controller;
            let stop_file = self.plan.shutdown_file.clone();
            let live = || seat_is_live() && !stop_file.exists();
            self.code = Some(join_code.clone());
            secret::create_user_only(&lobby.host_token_file, random_token()?.as_bytes())?;
            secret::create_user_only(&lobby.join_code_file, join_code.as_bytes())?;
            secret::ensure_user_only_dir(&self.plan.session_dir.join(secret::CONTROL_DIR))?;
            self.write_userinfo()?;
            let server = self.plan.server.clone();
            let job = Job::open(&self.plan.job_name)?.ok_or_else(internet_controller_failed)?;
            let seat_expires = binding
                .deadline()
                .ok_or_else(internet_controller_failed)?
                .min(ice.expires);
            let startup_deadline =
                Instant::now() + Duration::from_millis(self.plan.ready_timeout_ms);
            let mut authority = OwnedInternetAuthority::start(
                ice,
                ControllerLease {
                    session: binding.session.clone(),
                    slot: binding.slot,
                    expires: seat_expires,
                    is_live: &live,
                },
                Duration::from_millis(self.plan.ready_timeout_ms),
                |stdio| {
                    if !live() {
                        return Err(std::io::Error::other(
                            "The private authority seat ended before launch.",
                        ));
                    }
                    let index = self
                        .spawn_with_private_stdio(&server, false, Some(stdio))
                        .map_err(|_| std::io::Error::other("Private authority spawn failed."))?;
                    self.server = Some(index);
                    Ok(Box::new(move || {
                        let _ = job.terminate();
                    }))
                },
            )
            .map_err(|_| internet_controller_failed())?;
            let ready = self.step("ready", |host| {
                host.await_ready_with(|| {
                    if Instant::now() >= startup_deadline {
                        return Err(internet_controller_failed());
                    }
                    authority
                        .poll_lease()
                        .map_err(|_| internet_controller_failed())
                })
            })?;
            self.state.server = Some(ready.address.to_string());
            self.write_launch(ready.address, &ready.baseline)?;
            self.step("clients", Self::start_clients)?;
            let frame = wait_controller_frame(&mut authority, &offer, seat_expires)?;
            let deadline = Instant::now() + Duration::from_secs(30);
            authority
                .send_offer(
                    AuthorityOffer {
                        frame,
                        expires_at: binding.expires_at,
                        guest_signer: binding.guest_signer,
                        key: binding.key,
                    },
                    deadline,
                )
                .map_err(|_| internet_controller_failed())?;
            let ControllerOutput::Frame(frame) = authority
                .receive_until(deadline)
                .map_err(|_| internet_controller_failed())?
            else {
                return Err(internet_controller_failed());
            };
            answer
                .try_send(frame)
                .map_err(|_| internet_controller_failed())?;
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise(|| {
                if stop_file.exists() {
                    Ok(())
                } else {
                    authority
                        .poll_lease()
                        .map_err(|_| internet_controller_failed())
                }
            })
        }

        #[cfg(windows)]
        fn run_internet_group(&mut self, mut seats: [InternetAuthorityLaunch; 2]) -> Result<()> {
            use crate::ports::internet_control::{
                AuthorityOffer, ControllerLease, OwnedInternetGroup,
            };
            use std::sync::mpsc::TryRecvError;

            let lobby = self
                .plan
                .lobby
                .clone()
                .ok_or_else(internet_controller_failed)?;
            if self.plan.kind != SessionKind::LobbyHost || lobby.bind != Ipv4Addr::LOCALHOST {
                return Err(internet_controller_failed());
            }
            let stop = self.plan.shutdown_file.clone();
            let running = || !stop.exists();
            let mut deadlines = [Instant::now(); 2];
            for (seat, deadline) in seats.iter().zip(&mut deadlines) {
                *deadline = seat
                    .binding
                    .deadline()
                    .ok_or_else(internet_controller_failed)?
                    .min(seat.ice.expires);
            }
            let code = std::mem::take(&mut seats[0].join_code);
            seats[1].join_code.clear();
            self.code = Some(code.clone());
            secret::create_user_only(&lobby.host_token_file, random_token()?.as_bytes())?;
            secret::create_user_only(&lobby.join_code_file, code.as_bytes())?;
            secret::ensure_user_only_dir(&self.plan.session_dir.join(secret::CONTROL_DIR))?;
            self.write_userinfo()?;
            let server = self.plan.server.clone();
            let job = Job::open(&self.plan.job_name)?.ok_or_else(internet_controller_failed)?;
            let startup = Duration::from_millis(self.plan.ready_timeout_ms);
            let mut group = OwnedInternetGroup::start(
                ControllerLease {
                    session: seats[0].binding.session.clone(),
                    slot: 0,
                    expires: deadlines[0].max(deadlines[1]),
                    is_live: &running,
                },
                startup,
                |stdio| {
                    let index = self
                        .spawn_with_private_stdio(&server, false, Some(stdio))
                        .map_err(|_| std::io::Error::other("Private authority spawn failed."))?;
                    self.server = Some(index);
                    Ok(Box::new(move || {
                        let _ = job.terminate();
                    }))
                },
            )
            .map_err(|_| internet_controller_failed())?;
            let ready = self.step("ready", Self::await_ready)?;
            self.state.server = Some(ready.address.to_string());
            self.write_launch(ready.address, &ready.baseline)?;
            self.step("clients", Self::start_clients)?;
            self.state.phase = Phase::Ready;
            self.save();

            let mut active = [true; 2];
            let mut offered = [false; 2];
            self.supervise(|| {
                if stop.exists() {
                    return Ok(());
                }
                let now = Instant::now();
                let operation = now + Duration::from_secs(1);
                for (slot, seat) in seats.iter_mut().enumerate() {
                    if !active[slot] {
                        continue;
                    }
                    if now >= deadlines[slot] || !(seat.seat_is_live)() {
                        active[slot] = false;
                        group
                            .revoke(slot as u8, operation)
                            .map_err(|_| internet_controller_failed())?;
                    } else if !offered[slot] {
                        match seat.offer.try_recv() {
                            Ok(frame) => {
                                let offer = AuthorityOffer {
                                    frame,
                                    expires_at: seat.binding.expires_at,
                                    guest_signer: seat.binding.guest_signer.clone(),
                                    key: std::mem::take(&mut seat.binding.key),
                                };
                                group
                                    .offer(slot as u8, offer, &seat.ice, operation)
                                    .map_err(|_| internet_controller_failed())?;
                                offered[slot] = true;
                            }
                            Err(TryRecvError::Disconnected) => {
                                active[slot] = false;
                                group
                                    .revoke(slot as u8, operation)
                                    .map_err(|_| internet_controller_failed())?;
                            }
                            Err(TryRecvError::Empty) => {}
                        }
                    }
                }
                if !active.into_iter().any(|seat| seat) {
                    return Err(internet_controller_failed());
                }
                if let Some((slot, frame)) = group
                    .poll_reply()
                    .map_err(|_| internet_controller_failed())?
                {
                    let index = usize::from(slot);
                    if active[index] && seats[index].answer.try_send(frame).is_err() {
                        active[index] = false;
                        group
                            .revoke(slot, operation)
                            .map_err(|_| internet_controller_failed())?;
                    }
                }
                Ok(())
            })
        }

        /// JF3 steps 2-5: probe equal to the invite's, identity build, launch file to
        /// the invite address, one joiner window and its outcome.
        fn run_joiner(&mut self) -> Result<()> {
            let join = self
                .plan
                .join
                .clone()
                .ok_or_else(|| Error::new("SESSION_RECORD", "The joiner plan is incomplete"))?;
            let local = self.step("probe", Self::probe)?;
            if local != join.protocol {
                return Err(Error::new(
                    "DIFFERENT_BUILD",
                    format!("protocol host={} local={local}", join.protocol),
                ));
            }
            let identity = self.step("identity", Self::build_identity)?;
            self.write_userinfo()?;
            self.write_launch(SocketAddr::V4(join.address), &identity.baseline)?;
            self.state.server = Some(join.address.to_string());
            self.step("clients", Self::start_clients)?;
            self.state.join = Some(JoinOutcome::Joining);
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise_joiner(|| Ok(()))
        }

        #[cfg(windows)]
        fn run_internet_guest(&mut self, controller: InternetGuestLaunch) -> Result<()> {
            use crate::ports::internet_control::{ControllerLease, OwnedInternetAuthority};

            controller.check()?;
            let join = self
                .plan
                .join
                .clone()
                .ok_or_else(internet_controller_failed)?;
            if self.plan.kind != SessionKind::Joiner
                || join.address != SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1)
            {
                return Err(internet_controller_failed());
            }
            if self.step("probe", Self::probe)? != join.protocol {
                return Err(Error::new(
                    "DIFFERENT_BUILD",
                    "The Internet guest protocol differs from the reviewed BO2 runtime.",
                ));
            }
            let identity = self.step("identity", Self::build_identity)?;
            self.write_userinfo()?;
            self.write_launch(SocketAddr::V4(join.address), &identity.baseline)?;
            let InternetGuestLaunch {
                ice,
                binding,
                seat_is_live,
                offer,
                answer,
                ..
            } = controller;
            let stop_file = self.plan.shutdown_file.clone();
            let live = || seat_is_live() && !stop_file.exists();
            let client = self
                .plan
                .clients
                .first()
                .cloned()
                .ok_or_else(internet_controller_failed)?;
            let job = Job::open(&self.plan.job_name)?.ok_or_else(internet_controller_failed)?;
            let lease = ControllerLease {
                session: binding.session.clone(),
                slot: binding.slot,
                expires: binding.deadline().ok_or_else(internet_controller_failed)?,
                is_live: &live,
            };
            let startup_end = Instant::now() + Duration::from_millis(self.plan.ready_timeout_ms);
            let (mut guest, outgoing) =
                OwnedInternetAuthority::start_guest(ice, binding, lease, startup_end, |stdio| {
                    if !live() {
                        return Err(std::io::Error::other(
                            "The private guest seat ended before launch.",
                        ));
                    }
                    let index = self
                        .spawn_with_private_stdio(&client, true, Some(stdio))
                        .map_err(|_| std::io::Error::other("Private guest spawn failed."))?;
                    self.clients.push(index);
                    Ok(Box::new(move || {
                        let _ = job.terminate();
                    }))
                })
                .map_err(|_| internet_controller_failed())?;
            offer
                .try_send(outgoing)
                .map_err(|_| internet_controller_failed())?;
            // The native exchange starts at its frontend, not at process creation.
            let deadline = Instant::now() + Duration::from_secs(40);
            let incoming = wait_controller_frame(&mut guest, &answer, deadline)?;
            guest
                .apply_guest_answer(incoming, deadline)
                .map_err(|_| internet_controller_failed())?;
            loop {
                guest
                    .poll_lease()
                    .map_err(|_| internet_controller_failed())?;
                self.poll()?;
                self.watch_join(false)?;
                if self.tracker.is_admitted() {
                    break;
                }
                if self.clients_exited() || Instant::now() >= deadline {
                    return Err(internet_controller_failed());
                }
                std::thread::sleep(POLL);
            }
            // Success is the real BO2 Welcome marker, not ICE or offer delivery.
            self.state.phase = Phase::Ready;
            self.save();
            self.supervise_joiner(|| {
                if stop_file.exists() {
                    Ok(())
                } else {
                    guest.poll_lease().map_err(|_| internet_controller_failed())
                }
            })
        }

        /// Records exits until the Job is empty. An unexpected server exit ends
        /// the session after the grace period. A Play client exit does not; the
        /// lobby host's window closing does (shutdown file, grace, Job end).
        fn supervise(&mut self, mut check_lease: impl FnMut() -> Result<()>) -> Result<()> {
            let grace = Duration::from_millis(self.plan.stop_grace_ms);
            let lobby = self.plan.kind == SessionKind::LobbyHost;
            let mut server_gone: Option<Instant> = None;
            let mut stop_seen: Option<Instant> = None;
            let mut closing: Option<Instant> = None;
            loop {
                check_lease()?;
                // Checked before exits are read: an exit caused by the stop
                // request can only be seen after the request exists.
                if stop_seen.is_none() && closing.is_none() && self.plan.shutdown_file.exists() {
                    stop_seen = Some(Instant::now());
                    self.state.stop_requested = true;
                    self.save();
                }
                self.poll()?;
                if lobby {
                    self.watch_lobby();
                    self.watch_view();
                }
                if server_gone.is_none()
                    && let Some(code) = self.server_exit()
                {
                    server_gone = Some(Instant::now());
                    if stop_seen.is_none() && closing.is_none() {
                        self.state.error = Some(StateError {
                            code: "SERVER_EXITED".into(),
                            message: format!(
                                "The server exited with code {code} (0x{code:08x}) without a stop request"
                            ),
                        });
                        self.save();
                    }
                }
                // JF2: the host window closing ends the session.
                if lobby
                    && closing.is_none()
                    && stop_seen.is_none()
                    && server_gone.is_none()
                    && self.clients_exited()
                {
                    closing = Some(Instant::now());
                    self.note("The host window closed; nosblox ended the session".into());
                    if let Err(error) = write_shutdown(self.plan) {
                        self.note(format!("Shutdown request failed: {error}"));
                    }
                    self.save();
                }
                if self.job.active()? == 0 {
                    return Ok(());
                }
                // `stop` normally ends the Job; this covers a stop process that died.
                let overdue = match (server_gone, stop_seen, closing) {
                    (_, Some(seen), _) => seen.elapsed() >= grace + TERMINATE_WAIT,
                    (_, None, Some(at)) => at.elapsed() >= grace,
                    (Some(gone), None, None) => gone.elapsed() >= grace,
                    (None, None, None) => false,
                };
                if overdue {
                    self.terminate_job(if stop_seen.is_some() {
                        "processes outlived the stop grace period"
                    } else if closing.is_some() {
                        "the server outlived the host window's grace period"
                    } else {
                        "the server exited; clients cannot continue without it"
                    })?;
                }
                std::thread::sleep(POLL);
            }
        }

        fn clients_exited(&self) -> bool {
            !self.clients.is_empty()
                && self
                    .clients
                    .iter()
                    .all(|index| self.exit_of(*index).is_some())
        }

        /// JF2 step 6: the host window's connected marker naming the server opens the lobby.
        fn watch_lobby(&mut self) {
            if self.state.lobby_open {
                return;
            }
            let (Some(lobby), Some(server)) = (&self.plan.lobby, &self.state.server) else {
                return;
            };
            let server = server.parse::<SocketAddr>().ok();
            // The window reported its own lobby through the control folder.
            if control::read_current(&self.plan.session_dir).is_some_and(|current| {
                current.state == control::ConnectionState::Own
                    && current.server.and_then(|text| text.parse().ok()) == server
            }) {
                self.state.lobby_open = true;
                self.save();
                return;
            }
            match read_connected(&lobby.connected_file) {
                Ok(Some(marker)) if Some(marker.server) == server => {
                    self.state.lobby_open = true;
                    self.save();
                }
                Ok(Some(_)) => {
                    self.note("The host window's connected marker names another server".into());
                }
                Ok(None) => {}
                Err(error) => self.note(format!(
                    "The host window's connected marker is unreadable: {}",
                    error.message
                )),
            }
        }

        /// Records the joiner window's outcome until the Job is empty. `stop` ends
        /// the Job at once (no stop file); this covers a stop process that died.
        fn supervise_joiner(&mut self, mut check_lease: impl FnMut() -> Result<()>) -> Result<()> {
            let grace = Duration::from_millis(self.plan.stop_grace_ms);
            let mut stop_seen: Option<Instant> = None;
            loop {
                check_lease()?;
                if stop_seen.is_none() && self.plan.shutdown_file.exists() {
                    stop_seen = Some(Instant::now());
                    self.state.stop_requested = true;
                    self.note(
                        "Stopped by nosblox: t6-client has no stop file, so its Job was ended"
                            .into(),
                    );
                    self.save();
                }
                self.poll()?;
                let exited = self.clients_exited();
                self.watch_join(exited)?;
                if self.job.active()? == 0 {
                    self.watch_join(true)?;
                    return Ok(());
                }
                if let Some(seen) = stop_seen
                    && seen.elapsed() >= grace + TERMINATE_WAIT
                {
                    self.terminate_job("processes outlived the stop request")?;
                }
                std::thread::sleep(POLL);
            }
        }

        /// One line of the joiner window's stdout. A failure argument that holds
        /// the code is dropped, so the code never reaches `state.json`.
        fn client_line(&mut self, line: &[u8]) {
            let Some(mut failure) = join::parse_client_line(line) else {
                return;
            };
            if let (Some(arg), Some(code)) = (&failure.arg, &self.code)
                && secret::text_holds_code(arg, code)
            {
                failure.arg = None;
                self.note("Dropped a failure argument that held the join code".into());
            }
            self.tracker.failure(failure);
        }

        /// JF3 step 5: new `CLIENT_JOIN FAILED` lines, then the connected marker;
        /// `last` (the window exited) makes the outcome final.
        fn watch_join(&mut self, last: bool) -> Result<()> {
            if self.join_final {
                return Ok(());
            }
            let (Some(join), Some(index)) = (self.plan.join.clone(), self.clients.first().copied())
            else {
                return Ok(());
            };
            let stdout = self.state.processes[self.processes[index].record]
                .stdout
                .clone();
            let mut file = File::open(&stdout)?;
            loop {
                file.seek(SeekFrom::Start(self.stdout_offset))?;
                let mut bytes = vec![];
                (&mut file)
                    .take(MAX_STDOUT_READ as u64)
                    .read_to_end(&mut bytes)?;
                self.stdout_offset += bytes.len() as u64;
                for byte in &bytes {
                    if *byte == b'\n' {
                        let line = std::mem::take(&mut self.line);
                        if !self.skipping_line {
                            self.client_line(&line);
                        }
                        self.skipping_line = false;
                    } else if !self.skipping_line {
                        self.line.push(*byte);
                        if self.line.len() > MAX_CLIENT_LINE {
                            // Too long to be a failure line worth keeping.
                            self.line.clear();
                            self.skipping_line = true;
                        }
                    }
                }
                if !last || bytes.len() < MAX_STDOUT_READ {
                    break;
                }
            }
            if last && !self.skipping_line && !self.line.is_empty() {
                let line = std::mem::take(&mut self.line);
                self.client_line(&line);
            }
            if !self.tracker.is_admitted() {
                match read_connected(&join.connected_file) {
                    Ok(Some(marker)) if marker.server == SocketAddr::V4(join.address) => {
                        self.tracker.admitted();
                    }
                    Ok(Some(_)) => self
                        .note("The joiner window's connected marker names another server".into()),
                    Ok(None) => {}
                    Err(error) => self.note(format!(
                        "The joiner window's connected marker is unreadable: {}",
                        error.message
                    )),
                }
            }
            let outcome = if last {
                self.join_final = true;
                self.tracker.finish()
            } else {
                self.tracker.current()
            };
            if self.state.join.as_ref() != Some(&outcome) || last {
                self.state.join = Some(outcome);
                self.save();
            }
            Ok(())
        }

        /// At every end of a lobby host or joiner session: scan the session folder
        /// for the code (`codeScan`), then delete the secret files.
        fn secure_end(&mut self) {
            let file = match (&self.plan.lobby, &self.plan.join) {
                (Some(lobby), _) => Some(lobby.join_code_file.clone()),
                (_, Some(join)) => Some(join.join_code_file.clone()),
                _ => None,
            };
            let code = self
                .code
                .clone()
                .or_else(|| file.and_then(|file| secret::read_join_code(&file).ok()));
            // A friend's code still in the control folder (a switch that never
            // finished) is looked for too.
            let mut codes: Vec<String> = code.into_iter().collect();
            codes.extend(secret::control_codes(&self.plan.session_dir));
            if !codes.is_empty() {
                let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
                self.state.code_scan = Some(
                    match secret::scan_for_codes(&self.plan.session_dir, &codes) {
                        Ok(scan) => scan.to_string(),
                        Err(error) => format!("not scanned: {}", error.message),
                    },
                );
            }
            if let Err(error) = secret::remove_secrets(&self.plan.session_dir) {
                self.note(error.message);
            }
        }

        fn finish(&mut self) {
            let deadline = Instant::now() + TERMINATE_WAIT;
            loop {
                let _ = self.poll();
                match self.job.active() {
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
            if self.plan.kind != SessionKind::Play {
                self.secure_end();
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
            if let Some(join) = &self.state.join {
                text.push_str(&format!("join: {}\n", serde_json::json!(join)));
            }
            if let Some(scan) = &self.state.code_scan {
                text.push_str(&format!("codeScan: {scan}\n"));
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
            // Stop may return as soon as the terminal state is visible. Release
            // output locks first once the owned processes have exited.
            if self.job.active().is_ok_and(|count| count == 0)
                && self
                    .processes
                    .iter()
                    .all(|process| self.state.processes[process.record].exit_code.is_some())
            {
                self.locks = None;
            }
            self.save();
        }
    }

    pub(super) fn host(data_dir: &Path, session_dir: &Path) -> Result<()> {
        let plan = load_plan(data_dir, session_dir)?;
        require_ordinary_roles(&plan)?;
        host_loaded(
            data_dir,
            &plan,
            #[cfg(windows)]
            None,
        )
    }

    #[cfg(all(test, windows))]
    pub(super) fn spawn_verified_role_fixture(
        executable: PathBuf,
        script: &str,
        cwd: &Path,
        job_name: String,
        guest: bool,
        pipe: crate::ports::internet_control::ControllerChildStdio,
    ) -> Result<impl FnOnce() + use<>> {
        let mut spec = ProcessSpec {
            role: if guest {
                "client-joiner"
            } else {
                "server-lobby-host"
            }
            .into(),
            instance: 1,
            exe: executable,
            // The script never interprets these trailing, real authority-role flags.
            args: [
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("{script}\n#"),
                "--internet-control",
                "private-stdio-v1",
            ]
            .map(str::to_owned)
            .to_vec(),
        };
        let flags: &[&str] = if guest {
            &[
                "--frontend",
                "--join-only",
                "--join-on-start",
                "--join-code-file",
            ]
        } else {
            &["--lobby", "--join-token-file"]
        };
        spec.args
            .extend(flags.iter().map(|flag| (*flag).to_owned()));
        let plan = SessionPlan {
            schema: PLAN_SCHEMA.into(),
            package: "bo2rust".into(),
            rev: String::new(),
            kind: if guest {
                SessionKind::Joiner
            } else {
                SessionKind::LobbyHost
            },
            content_mode: String::new(),
            session_id: util::unique_id(),
            job_name,
            game_dir: cwd.into(),
            assets_dir: cwd.into(),
            runtime_dir: cwd.into(),
            save_dir: cwd.into(),
            session_dir: cwd.into(),
            ready_file: cwd.join("ready.json"),
            launch_file: cwd.join("launch.json"),
            shutdown_file: cwd.join("shutdown.json"),
            shutdown_token: String::new(),
            verify: spec.clone(),
            probe: None,
            server: spec.clone(),
            clients: if guest { vec![spec.clone()] } else { vec![] },
            playtest: None,
            lobby: None,
            join: None,
            userinfo: vec![],
            launch_fields: vec![],
            outputs: vec![],
            artifacts: vec![],
            prepared_digest: String::new(),
            receipt_sha256: String::new(),
            profile_sha256: String::new(),
            transform_sha256: String::new(),
            world_kind: String::new(),
            verify_timeout_ms: 0,
            probe_timeout_ms: 0,
            ready_timeout_ms: 0,
            stop_grace_ms: 0,
        };
        let job = Job::create(&plan.job_name)?;
        job.kill_on_close()?;
        let mut host = Host::new(
            &plan,
            SessionState::starting(&plan),
            job,
            view::Publisher::default(),
        );
        host.environment = sys::environment()?;
        host.roles_verified = true;
        let index = host.spawn_with_private_stdio(&spec, guest, Some(pipe))?;
        let mut handle = host.processes.swap_remove(index).handle;
        let job = host.job;
        Ok(move || {
            let _ = job.terminate();
            let deadline = Instant::now() + Duration::from_secs(3);
            while handle.exit_code().is_ok_and(|status| status.is_none())
                && Instant::now() < deadline
            {
                std::thread::sleep(POLL);
            }
        })
    }

    #[cfg(windows)]
    pub(super) fn host_provisioned(
        data_dir: &Path,
        plan: &SessionPlan,
        controller: ProvisionedInternet,
    ) -> Result<()> {
        controller.check()?;
        host_loaded(data_dir, plan, Some(controller))
    }

    fn host_loaded(
        data_dir: &Path,
        plan: &SessionPlan,
        #[cfg(windows)] controller: Option<ProvisionedInternet>,
    ) -> Result<()> {
        let session_dir = &plan.session_dir;
        if let Some(role) = plan.playtest {
            role.check_start(&plan)?;
        }
        let _lease = ownership::start(session_dir)?;
        let mut state = SessionState::starting(&plan);
        write_state(&plan, &state)?;
        let mut view = view::Publisher::default();
        view.refresh(&plan, &state, None)?;
        super::super::diag::session(
            nosblox_diag::Level::Info,
            "session.phase",
            &plan,
            serde_json::json!({"phase": "starting", "host_pid": state.host_pid,
                "package": plan.package, "rev": super::super::diag::short(&plan.rev)}),
        );
        let job = match Job::create(&plan.job_name).and_then(|job| {
            #[cfg(windows)]
            if controller.is_some() {
                job.kill_on_close()?;
            }
            Ok(job)
        }) {
            Ok(job) => job,
            Err(error) => {
                super::super::diag::session(nosblox_diag::Level::Error, "session.phase", &plan, {
                    let mut fields = super::super::diag::error(&error);
                    fields["phase"] = "failed".into();
                    fields["step"] = "job".into();
                    fields
                });
                state.phase = Phase::Failed;
                state.error = Some(StateError {
                    code: error.code.into(),
                    message: error.message.clone(),
                });
                let _ = write_state(&plan, &state);
                let _ = view.refresh(&plan, &state, None);
                return Err(error);
            }
        };
        let mut host = Host::new(plan, state, job, view);
        let result = host.run(
            data_dir,
            #[cfg(windows)]
            controller,
        );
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
