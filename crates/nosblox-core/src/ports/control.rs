//! Moving the running lobby host's one window between lobbies
//! (`bo2rust-client-control/v1`, shared with BO2Rust's `t6-client --frontend`).
//!
//! Every game session that friends can join is a lobby host: its own lobby server
//! stays up the whole session, and its window can dial a friend's lobby and come back
//! without any process restarting. nosblox writes one command per switch into
//! `<session>/control/` and waits for the window's status file:
//! - `cmd-<seq>.json` (`join`, `home` or `leave`), written as `cmd-<seq>.json.tmp`
//!   (create-new, user-only) and then made visible under its final name;
//! - for a join, the friend's code in `join-<seq>.token`, created new and user-only in
//!   the same format as `join-code.token`, and deleted once its status is final;
//! - `status-<seq>.json` and `current.json`, written by the window only.
//!
//! The control folder is part of the session's secrets: it is created user-only,
//! deleted with the other secret files at every session end, and its code files are
//! covered by the code scan. The friend's code never appears in an argument, a
//! command, a status, this module's output or an error (SD8). Status and current files
//! come from the game, so they are read bounded and strictly, and only their closed
//! set of values is passed on: never their free text.
//!
//! macOS only: a failed join that reports OS error 65 in under one second is
//! classified as `LOCAL_NETWORK_BLOCKED`. The error names the privacy setting and
//! how to recover when the launcher that started the game has since exited.
//!
//! Typed details come from the game status file for that command.
//!
//! Each command carries an optional `trace` (at most 96 characters of
//! `[A-Za-z0-9._:-]`): the Nostr invite ID for a join when the request names one,
//! else this process's diagnostics `op`. The window echoes it in its `DIAG` lines, so
//! one trace follows a switch across both programs (docs/design/diagnostics.md 3, 5).
//! Diagnostics records: `switch.cmd`, `switch.status` (each status change this
//! process sees), `switch.current` and `switch.result`.

use super::{
    join::JoinRequest,
    prepared,
    secret::{self, CONTROL_DIR},
    session::{self, Layout, Phase, SessionKind, SessionPlan, SessionState},
};
use crate::{Error, Result, catalog::Package};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const COMMAND_SCHEMA: &str = "bo2rust-client-control/v1";
pub const STATUS_SCHEMA: &str = "bo2rust-client-control-status/v1";
pub const CURRENT_SCHEMA: &str = "bo2rust-client-control-current/v1";
pub const CURRENT_FILE: &str = "current.json";
/// How long a switch waits for a final status (the window polls about every 250 ms).
pub const JOIN_TIMEOUT: Duration = Duration::from_secs(90);
pub const HOME_TIMEOUT: Duration = Duration::from_secs(30);
/// Status and current files are small fixed documents.
const MAX_CONTROL_FILE: u64 = 4096;
/// Most control folder entries looked at to find the next seq.
pub(super) const MAX_ENTRIES: usize = 10_000;
/// Seqs tried when another process claims the same one first.
const MAX_CLAIMS: u32 = 64;
const POLL: Duration = Duration::from_millis(100);
/// How often a waiting switch checks that the session and its window still run.
const ALIVE_EVERY: Duration = Duration::from_millis(500);

/// The window's failure codes (the contract's closed set).
pub const FAILURE_CODES: [&str; 8] = [
    "HOST_UNREACHABLE",
    "JOIN_CODE_REJECTED",
    "LOBBY_FULL",
    "BASELINE_MISMATCH",
    "GAME_ENDED",
    "BAD_COMMAND",
    "CODE_FILE_UNREADABLE",
    "INTERNAL",
];

/// What a switch asks the window to do.
#[derive(Clone, Copy, Debug)]
pub enum SwitchRequest<'a> {
    /// Join a friend's lobby from their `nosblox-port-join/v1` (stdin).
    Join(&'a JoinRequest),
    /// Back to this session's own lobby.
    Home,
    /// Disconnect to the MULTIPLAYER menu.
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SwitchOp {
    Join,
    Home,
    Leave,
}

impl SwitchRequest<'_> {
    pub fn op(&self) -> SwitchOp {
        match self {
            Self::Join(_) => SwitchOp::Join,
            Self::Home => SwitchOp::Home,
            Self::Leave => SwitchOp::Leave,
        }
    }
    fn timeout(&self) -> Duration {
        match self {
            Self::Join(_) => JOIN_TIMEOUT,
            Self::Home | Self::Leave => HOME_TIMEOUT,
        }
    }
}

/// Where the window is connected (`current.json`), as `port-status` shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    /// In this session's own lobby.
    Own,
    /// In a friend's lobby.
    Remote,
    /// On the MULTIPLAYER menu, connected to no lobby.
    Menu,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    pub state: ConnectionState,
    pub server: Option<String>,
    pub player: Option<u32>,
    pub last_seq: u32,
}

impl Connection {
    pub(crate) fn valid(&self) -> bool {
        match &self.server {
            Some(address) => server(address).is_some(),
            None => self.state == ConnectionState::Menu,
        }
    }
}

/// `port-switch --json`: the command's final status, without any free text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchReport {
    pub package: String,
    pub session_id: String,
    pub op: SwitchOp,
    pub seq: u32,
    /// `admitted` (join, home) or `left` (leave).
    pub state: String,
    pub server: Option<String>,
    pub own: Option<bool>,
    pub player: Option<u32>,
    /// A join: the session folder scanned for the friend's code just before its
    /// file was deleted (`clean` or `found: <files>`).
    pub code_scan: Option<String>,
}

fn control_dir(session_dir: &Path) -> PathBuf {
    session_dir.join(CONTROL_DIR)
}

/// A canonical `a.b.c.d:port`, as the contract writes servers.
fn server(text: &str) -> Option<String> {
    text.parse::<SocketAddrV4>()
        .ok()
        .filter(|address| address.to_string() == text)
        .map(|_| text.to_owned())
}

/// Bounded, link-refusing read of one control file; `None` when it is missing,
/// being replaced, too large or not a regular file.
pub(super) fn read_control(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CONTROL_FILE {
        return None;
    }
    use std::io::Read;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(path)
        .ok()?
        .take(MAX_CONTROL_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_CONTROL_FILE).then_some(bytes)
}

/// `control/current.json` of a session folder. Never fails: a missing, partly
/// written or malformed file is `None` (it comes from the game).
pub fn read_current(session_dir: &Path) -> Option<Connection> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Current {
        schema: String,
        state: ConnectionState,
        server: Option<String>,
        player: Option<u32>,
        last_seq: u32,
    }
    let bytes = read_control(&control_dir(session_dir).join(CURRENT_FILE))?;
    let current: Current = serde_json::from_slice(&bytes).ok()?;
    if current.schema != CURRENT_SCHEMA {
        return None;
    }
    let connection = Connection {
        state: current.state,
        server: current.server,
        player: current.player,
        last_seq: current.last_seq,
    };
    connection.valid().then_some(connection)
}

/// One `status-<seq>.json`, checked; `None` until it is a whole, valid document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: StatusState,
    pub server: Option<String>,
    pub own: Option<bool>,
    pub player: Option<u32>,
    /// The leading code of `error`, only when it is in [`FAILURE_CODES`]; else
    /// `INTERNAL`. The window's text is never kept.
    pub failure: Option<&'static str>,
    pub os_error: Option<i32>,
    pub ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusState {
    Connecting,
    Admitted,
    Failed,
    Left,
    Superseded,
}
impl StatusState {
    pub fn is_final(self) -> bool {
        !matches!(self, Self::Connecting)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Admitted => "admitted",
            Self::Failed => "failed",
            Self::Left => "left",
            Self::Superseded => "superseded",
        }
    }
}

pub fn read_status(session_dir: &Path, seq: u32) -> Option<Status> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Doc {
        schema: String,
        seq: u32,
        state: StatusState,
        server: Option<String>,
        own: Option<bool>,
        player: Option<u32>,
        error: Option<String>,
        os_error: Option<i32>,
        ms: Option<u64>,
    }
    let bytes = read_control(&control_dir(session_dir).join(format!("status-{seq}.json")))?;
    let doc: Doc = serde_json::from_slice(&bytes).ok()?;
    if doc.schema != STATUS_SCHEMA || doc.seq != seq {
        return None;
    }
    let server = match doc.server {
        Some(text) => Some(server(&text)?),
        None => None,
    };
    let failure = (doc.state == StatusState::Failed).then(|| {
        let code = doc
            .error
            .as_deref()
            .and_then(|error| error.split(':').next())
            .map(str::trim)
            .unwrap_or_default();
        FAILURE_CODES
            .iter()
            .find(|known| **known == code)
            .copied()
            .unwrap_or("INTERNAL")
    });
    Some(Status {
        state: doc.state,
        server,
        own: doc.own,
        player: doc.player,
        failure,
        os_error: doc.os_error,
        ms: doc.ms,
    })
}

/// Plain text for each failure code; the window's own text is never shown.
fn failure_text(code: &str) -> &'static str {
    match code {
        "HOST_UNREACHABLE" => "The friend's lobby could not be reached",
        "JOIN_CODE_REJECTED" => "The friend's lobby refused this invite's join code",
        "LOBBY_FULL" => "The friend's lobby is full",
        "BASELINE_MISMATCH" => {
            "The friend's lobby runs another world, profile, tick, mode or held weapons"
        }
        "GAME_ENDED" => "The game ended",
        "BAD_COMMAND" => "The game window refused the command",
        "CODE_FILE_UNREADABLE" => "The game window could not read the join code file",
        LOCAL_NETWORK_BLOCKED => {
            "macOS blocked the connection to the friend's lobby (No route to host). If nosblox was \
             reopened while this game was running, stop the game and press Play again. Otherwise \
             turn on nosblox under System Settings > Privacy & Security > Local Network"
        }
        _ => "The game window could not switch lobbies; its log has the details",
    }
}

/// nosblox's own code for a join that macOS's Local Network privacy check blocked. It
/// is not one of the window's [`FAILURE_CODES`]: the window reports `INTERNAL`.
pub const LOCAL_NETWORK_BLOCKED: &str = "LOCAL_NETWORK_BLOCKED";
/// The macOS errno for a refused route, and the timing bound for Local Network denial.
const EHOSTUNREACH_MACOS: i32 = 65;
const BLOCKED_WITHIN_MS: u64 = 1000;

/// The largest seq in the control folder (commands, their temp files, status and
/// code files) or the window's `last_seq`.
fn highest_seq(control: &Path, current: Option<&Connection>) -> Result<u32> {
    let mut highest = current.map_or(0, |current| current.last_seq);
    for entry in fs::read_dir(control)?.take(MAX_ENTRIES) {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let digits = name
            .strip_prefix("cmd-")
            .and_then(|rest| {
                rest.strip_suffix(".json.tmp")
                    .or_else(|| rest.strip_suffix(".json"))
            })
            .or_else(|| {
                name.strip_prefix("status-")
                    .and_then(|rest| rest.strip_suffix(".json"))
            })
            .or_else(|| {
                name.strip_prefix("join-")
                    .and_then(|rest| rest.strip_suffix(".token"))
            });
        if let Some(seq) = digits.and_then(|digits| digits.parse::<u32>().ok()) {
            highest = highest.max(seq);
        }
    }
    Ok(highest)
}

/// The running lobby host whose window a switch moves.
pub(super) struct Target {
    pub(super) id: String,
    pub(super) plan: SessionPlan,
    pub(super) host_pid: u32,
}

fn not_running(package: &str) -> Error {
    Error::new(
        "SESSION_NOT_RUNNING",
        format!(
            "No {package} game is running; press Play (`nosblox launch {package} --host --lan-address <ip>`) first"
        ),
    )
}

/// The window's process is recorded and has not exited.
fn window_alive(plan: &SessionPlan, state: &SessionState) -> bool {
    plan.clients.iter().all(|client| {
        state.processes.iter().any(|process| {
            process.role == client.role
                && process.instance == client.instance
                && process.exit_code.is_none()
        })
    })
}

pub(super) fn find_target(package: &Package, data_dir: &Path) -> Result<Target> {
    let layout = Layout::new(data_dir, &package.id)?;
    let running = session::running_now(&layout)?.ok_or_else(|| not_running(&package.id))?;
    if running.plan.kind != SessionKind::LobbyHost {
        return Err(Error::new(
            "SWITCH_UNSUPPORTED",
            format!(
                "Session {} is not a lobby host (Play or a joiner window cannot change lobbies); stop it with `nosblox stop {}`",
                running.id, package.id
            ),
        ));
    }
    let state = running
        .state
        .as_ref()
        .ok_or_else(|| not_running(&package.id))?;
    if state.phase != Phase::Ready || !window_alive(&running.plan, state) {
        return Err(Error::new(
            "SESSION_NOT_RUNNING",
            format!("Session {}'s game window is not running", running.id),
        ));
    }
    Ok(Target {
        id: running.id,
        plan: running.plan,
        host_pid: state.host_pid,
    })
}

/// SD7 against the running session's own runtime: rev, prepared digest, the imported
/// folder unchanged since the session started, and the protocol its probe found
/// (recorded in its own invite). The package version is the desktop's port check.
fn check_join(plan: &SessionPlan, request: &JoinRequest) -> Result<()> {
    if request.rev() != plan.rev {
        return Err(Error::new(
            "REV_MISMATCH",
            format!(
                "The host runs BO2Rust {}; this PC has {}. Use the same BO2Rust version.",
                request.rev(),
                plan.rev
            ),
        ));
    }
    if request.prepared() != plan.prepared_digest {
        return Err(Error::new(
            "PREPARED_MISMATCH",
            format!(
                "The host's prepared folder has digest {}; this PC's has {}. Import the same folder.",
                request.prepared(),
                plan.prepared_digest
            ),
        ));
    }
    let folder = prepared::read_folder(&plan.assets_dir)?;
    if folder.receipt_sha256 != plan.receipt_sha256 {
        return Err(Error::new(
            "PREPARED_CHANGED",
            "The prepared folder changed after this game started; stop it and press Play again",
        ));
    }
    let lobby = plan
        .lobby
        .as_ref()
        .ok_or_else(|| Error::new("SESSION_RECORD", "The lobby host plan is incomplete"))?;
    let own = session::read_own_invite(lobby)?;
    let local = own.protocol();
    let host = request.invite().protocol();
    if host != local {
        return Err(Error::new(
            "DIFFERENT_BUILD",
            format!("protocol host={host} local={local}"),
        ));
    }
    if request.invite().address() == own.address() {
        return Err(Error::new(
            "OWN_LOBBY",
            "This invite is for this PC's own lobby; use home to go back to it",
        ));
    }
    Ok(())
}

/// Writes `bytes` as the next command: claims a seq with create-new files (the code
/// file first, for a join), then makes `cmd-<seq>.json` appear complete. Returns
/// the seq and, for a join, its code file.
fn write_command(
    control: &Path,
    session_dir: &Path,
    request: &SwitchRequest,
    trace: Option<&str>,
) -> Result<(u32, Option<PathBuf>)> {
    let mut seq = highest_seq(control, read_current(session_dir).as_ref())?;
    for _ in 0..MAX_CLAIMS {
        seq = seq
            .checked_add(1)
            .ok_or_else(|| Error::new("SWITCH_FAILED", "No control seq is left"))?;
        let code_file = control.join(format!("join-{seq}.token"));
        let mut command = serde_json::json!({
            "schema": COMMAND_SCHEMA,
            "seq": seq,
            "op": request.op(),
        });
        if let Some(trace) = trace.and_then(nosblox_diag::trace_id) {
            command["trace"] = trace.into();
        }
        if let SwitchRequest::Join(join) = request {
            command["server"] = join.invite().address().to_string().into();
            command["code_file"] = format!("join-{seq}.token").into();
            match secret::create_user_only(&code_file, join.invite().code().as_bytes()) {
                Ok(()) => {}
                Err(error) if error.message.contains("already exists") => continue,
                Err(error) => return Err(error),
            }
        }
        let release = |code_file: &Path| {
            if matches!(request, SwitchRequest::Join(_)) {
                secret::remove_file_retrying(code_file);
            }
        };
        let temp = control.join(format!("cmd-{seq}.json.tmp"));
        let bytes = serde_json::to_vec(&command)?;
        match secret::create_user_only(&temp, &bytes) {
            Ok(()) => {}
            Err(error) if error.message.contains("already exists") => {
                release(&code_file);
                continue;
            }
            Err(error) => {
                release(&code_file);
                return Err(error);
            }
        }
        // A rename that never replaces: a hard link fails when the name exists, so two
        // switch processes can never overwrite each other's command.
        let final_path = control.join(format!("cmd-{seq}.json"));
        let linked = fs::hard_link(&temp, &final_path);
        secret::remove_file_retrying(&temp);
        match linked {
            Ok(()) => {
                return Ok((
                    seq,
                    matches!(request, SwitchRequest::Join(_)).then_some(code_file),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                release(&code_file);
            }
            Err(error) => {
                release(&code_file);
                return Err(error.into());
            }
        }
    }
    Err(Error::new(
        "SWITCH_BUSY",
        "Other switches kept claiming the next control seq; try again",
    ))
}

/// `port-switch`: moves the running lobby host's window (join, home or leave) and
/// waits for its final status. The session's own lobby server keeps running.
pub fn switch(package: &Package, data_dir: &Path, request: SwitchRequest) -> Result<SwitchReport> {
    switch_within(package, data_dir, request, request.timeout())
}

/// [`switch`] with an explicit wait bound (tests).
pub fn switch_within(
    package: &Package,
    data_dir: &Path,
    request: SwitchRequest,
    timeout: Duration,
) -> Result<SwitchReport> {
    let started = Instant::now();
    let invite = match &request {
        SwitchRequest::Join(join) => join.invite_id(),
        SwitchRequest::Home | SwitchRequest::Leave => None,
    };
    let op = nosblox_diag::op();
    // The invite for a join, else this process's op; neither when it is not a safe ID.
    let trace = invite
        .or(op.as_deref())
        .and_then(nosblox_diag::trace_id)
        .map(str::to_owned);
    let result = switch_traced(package, data_dir, request, timeout, trace.as_deref());
    let mut fields = match &result {
        Ok(report) => serde_json::json!({"ok": true, "session": report.session_id,
            "switch_seq": report.seq, "state": report.state, "server": report.server,
            "own": report.own, "player": report.player, "code_scan": report.code_scan}),
        Err(error) => {
            let mut fields = super::diag::error(error);
            fields["ok"] = false.into();
            fields
        }
    };
    // Not `op`: that is an envelope key, so `nosblox_diag::record` would drop it.
    fields["switch"] = serde_json::to_value(request.op()).unwrap_or_default();
    fields["trace"] = trace.clone().into();
    fields["ms"] = super::diag::ms(started).into();
    let corr = invite
        .map(str::to_owned)
        .or_else(|| result.as_ref().ok().map(|report| report.session_id.clone()));
    nosblox_diag::record(
        if result.is_ok() {
            nosblox_diag::Level::Info
        } else {
            nosblox_diag::Level::Warn
        },
        "switch.result",
        corr.as_deref(),
        None,
        fields,
    );
    result
}

/// `switch.current` for `session`: where its window is now (`current.json`).
pub(crate) fn log_current(session: &str, current: &Connection, seen_by: &str) {
    nosblox_diag::info(
        "switch.current",
        Some(session),
        serde_json::json!({"session": session, "state": current.state,
            "server": current.server, "player": current.player,
            "last_seq": current.last_seq, "seen_by": seen_by}),
    );
}

fn switch_traced(
    package: &Package,
    data_dir: &Path,
    request: SwitchRequest,
    timeout: Duration,
    trace: Option<&str>,
) -> Result<SwitchReport> {
    let target = find_target(package, data_dir)?;
    if let SwitchRequest::Join(join) = &request {
        check_join(&target.plan, join)?;
    }
    let session_dir = target.plan.session_dir.clone();
    let control = control_dir(&session_dir);
    secret::ensure_user_only_dir(&control)?;
    let (seq, code_file) = write_command(&control, &session_dir, &request, trace)?;
    let corr = match &request {
        SwitchRequest::Join(join) => join.invite_id().unwrap_or(&target.id),
        SwitchRequest::Home | SwitchRequest::Leave => &target.id,
    }
    .to_owned();
    nosblox_diag::info(
        "switch.cmd",
        Some(&corr),
        serde_json::json!({"session": target.id, "switch_seq": seq, "switch": request.op(),
            "server": match &request {
                SwitchRequest::Join(join) => Some(join.invite().address().to_string()),
                SwitchRequest::Home | SwitchRequest::Leave => None,
            },
            "trace": trace.and_then(nosblox_diag::trace_id)}),
    );
    let outcome = wait_final(package, data_dir, &target, seq, timeout, &corr);
    if let Some(current) = read_current(&session_dir) {
        log_current(&target.id, &current, "switch");
    }
    // The friend's code is scanned for, then deleted, whatever the outcome.
    let code_scan = match (&request, &code_file) {
        (SwitchRequest::Join(join), Some(file)) => {
            let scan = match secret::scan_for_code(&session_dir, join.invite().code()) {
                Ok(scan) => scan.to_string(),
                Err(error) => format!("not scanned: {}", error.message),
            };
            if !secret::remove_file_retrying(file) {
                return Err(Error::new(
                    "SECRET_FILE",
                    format!("Could not remove {CONTROL_DIR}/join-{seq}.token"),
                ));
            }
            Some(scan)
        }
        _ => None,
    };
    let status = outcome?;
    if matches!(status.state, StatusState::Admitted | StatusState::Left) {
        session::wait_for_observation(&session_dir, &target.id, target.host_pid, seq);
    }
    match status.state {
        StatusState::Admitted | StatusState::Left => Ok(SwitchReport {
            package: package.id.clone(),
            session_id: target.id,
            op: request.op(),
            seq,
            state: status.state.as_str().into(),
            server: status.server,
            own: status.own,
            player: status.player,
            code_scan,
        }),
        StatusState::Failed => {
            let mut code = status.failure.unwrap_or("INTERNAL");
            if cfg!(target_os = "macos")
                && matches!(&request, SwitchRequest::Join(_))
                && status.os_error == Some(EHOSTUNREACH_MACOS)
                && status.ms.is_some_and(|ms| ms < BLOCKED_WITHIN_MS)
            {
                code = LOCAL_NETWORK_BLOCKED;
            }
            Err(Error::new(code, failure_text(code)))
        }
        StatusState::Superseded => Err(Error::new(
            "SWITCH_SUPERSEDED",
            "A newer switch replaced this one before the game window ran it",
        )),
        StatusState::Connecting => unreachable!("wait_final returns final states only"),
    }
}

fn wait_final(
    package: &Package,
    data_dir: &Path,
    target: &Target,
    seq: u32,
    timeout: Duration,
    corr: &str,
) -> Result<Status> {
    let deadline = Instant::now() + timeout;
    let mut checked = Instant::now();
    let mut seen: Option<Status> = None;
    loop {
        let status = read_status(&target.plan.session_dir, seq);
        if let Some(status) = &status
            && seen.as_ref() != Some(status)
        {
            // Each status change this process sees; only the closed values.
            nosblox_diag::record(
                if status.state == StatusState::Failed {
                    nosblox_diag::Level::Warn
                } else {
                    nosblox_diag::Level::Info
                },
                "switch.status",
                Some(corr),
                None,
                serde_json::json!({"session": target.id, "switch_seq": seq,
                    "state": status.state.as_str(), "server": status.server,
                    "own": status.own, "player": status.player, "error": status.failure}),
            );
            seen = Some(status.clone());
        }
        if let Some(status) = status
            && status.state.is_final()
        {
            return Ok(status);
        }
        if checked.elapsed() >= ALIVE_EVERY {
            checked = Instant::now();
            let alive = find_target(package, data_dir).is_ok_and(|now| now.id == target.id);
            if !alive {
                return Err(Error::new(
                    "SESSION_ENDED",
                    "The game window closed before it switched lobbies",
                ));
            }
        }
        if Instant::now() >= deadline {
            return Err(Error::new(
                "SWITCH_TIMEOUT",
                format!(
                    "The game window did not finish switching within {} s",
                    timeout.as_secs()
                ),
            ));
        }
        std::thread::sleep(POLL);
    }
}

/// True while the window is in a friend's lobby: join details for this session's own
/// lobby are paused then (its invites stay valid).
pub fn away(session_dir: &Path) -> bool {
    read_current(session_dir).is_some_and(|current| current.state == ConnectionState::Remote)
}
