//! Shell-free, hash-gated loader supervision. Dropping supervision never kills a game.
//! Only the loader and descendants inherited into its Job are owned. In particular,
//! Explorer-launched Prism/Minecraft are outside that boundary.

use crate::{Error, Result, util};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
pub const OWNERSHIP: &str = "loader and Job-inherited descendants only; Explorer-launched Prism/Minecraft are outside this Job";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogSource {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub game_root: PathBuf,
    pub game_executable: String,
    pub planned_game_sha256: String,
    pub loader_relative: String,
    pub loader_sha256: String,
    pub logs: Vec<LogSource>,
    pub data_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogStatus {
    Missing,
    Unchanged,
    Captured,
    TooLarge,
    Unsafe,
    Unavailable,
    ChangedDuringRead,
    BaselineUnavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogReport {
    pub label: String,
    pub status: LogStatus,
    /// Last successful capture, retained even if the source disappears later.
    pub copied_path: Option<PathBuf>,
    pub sha256: Option<String>,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessExit {
    pub pid: u32,
    pub image: Option<PathBuf>,
    pub exit_code: Option<u32>,
    /// High-bit exit codes are exception-like, not proof of a crash's cause.
    pub exception_like: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    Prepared,
    Running,
    Finished,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionReport {
    pub session_dir: PathBuf,
    pub game_root: PathBuf,
    pub job_name: String,
    pub game_image: PathBuf,
    pub origin_pid: u32,
    pub origin_created: u64,
    /// UTC FILETIME (100 ns since 1601); absent on legacy records.
    #[serde(default)]
    pub session_start_utc: Option<u64>,
    #[serde(default)]
    pub boot: Option<BootEvidence>,
    #[serde(default)]
    pub recovery: Option<RecoveryEvidence>,
    pub status: SessionStatus,
    /// A recorded observation; `is_game_active` always rechecks the live Job.
    pub active_job_processes: Option<u32>,
    pub ownership: String,
    pub root_exit: Option<ProcessExit>,
    pub game_exits: Vec<ProcessExit>,
    pub observed_processes: Vec<ProcessExit>,
    pub total_job_processes: u32,
    pub logs: Vec<LogReport>,
    pub notes: Vec<String>,
    log_sources: Vec<LogSource>,
    log_baselines: Vec<Baseline>,
}

/// Kernel-General startup event identity, rather than a clock-derived boot guess.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootEvidence {
    pub identity: String,
    pub boot_utc: u64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootProcess {
    pub pid: u32,
    pub image: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryEvidence {
    Reboot {
        previous: BootEvidence,
        current: BootEvidence,
        session_start_utc: u64,
    },
    ConfirmedClosed {
        inspected_utc: u64,
        canonical_root: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryState {
    ActiveJob { processes: u32 },
    RebootProven,
    ConfirmationRequired,
    RootProcessesRunning,
    InventoryUnavailable,
    Finished,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInspection {
    pub session_dir: PathBuf,
    pub state: RecoveryState,
    pub root_processes: Vec<RootProcess>,
    /// Includes inaccessible process IDs and the failing OS operation; never guessed away.
    pub inventory_errors: Vec<String>,
}

/// Read-only inspection. Call under the Engine operation lock.
pub fn inspect_stale_sessions(data_dir: &Path, game_root: &Path) -> Result<Vec<SessionInspection>> {
    #[cfg(windows)]
    {
        windows_job::recover(data_dir, game_root, false, false)
    }
    #[cfg(not(windows))]
    {
        let _ = (data_dir, game_root);
        Err(Error::new(
            "UnsupportedWindows",
            "Session recovery requires Windows",
        ))
    }
}

/// `false` only inspects. `true` is caller attestation of actual user confirmation.
/// Rechecks OS evidence immediately before persisting, never terminates a process.
pub fn recover_sessions(
    data_dir: &Path,
    game_root: &Path,
    confirmed: bool,
) -> Result<Vec<SessionInspection>> {
    #[cfg(windows)]
    {
        windows_job::recover(data_dir, game_root, confirmed, confirmed)
    }
    #[cfg(not(windows))]
    {
        let _ = (data_dir, game_root, confirmed);
        Err(Error::new(
            "UnsupportedWindows",
            "Session recovery requires Windows",
        ))
    }
}

pub const GAME_ENVIRONMENT_ALLOWLIST: &[&str] = &[
    "SystemRoot",
    "WINDIR",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramData",
    "PATH",
];

/// The variables a Unix game environment copies from nosblox's own environment when
/// set; `PATH` is always the fixed system path, never the CLI's.
pub const UNIX_GAME_ENVIRONMENT: &[&str] = &["HOME", "USER", "LOGNAME", "TMPDIR", "LANG"];
pub const UNIX_GAME_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Explicit OS/game variables only. On Windows PATH comes from GetWindowsDirectoryW,
/// on Unix it is [`UNIX_GAME_PATH`]; never the CLI's PATH.
pub fn game_environment() -> Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    #[cfg(windows)]
    {
        windows_job::environment(None)
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut values = Vec::new();
        for &key in UNIX_GAME_ENVIRONMENT {
            if let Some(value) = std::env::var_os(key) {
                if value
                    .as_bytes()
                    .iter()
                    .any(|b| matches!(b, 0 | b'\n' | b'\r'))
                {
                    return Err(Error::new(
                        "GAME_ENVIRONMENT",
                        format!("Invalid OS environment value: {key}"),
                    ));
                }
                values.push((key.into(), value));
            }
        }
        values.push(("PATH".into(), UNIX_GAME_PATH.into()));
        Ok(values)
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Game environment requires Windows or Unix",
        ))
    }
}

/// Isolated fixture paths; no arbitrary keys or values can enter a game environment.
#[derive(Debug, Clone)]
pub struct FixtureEnvironment {
    pub local_app_data: PathBuf,
    pub temp: PathBuf,
}

pub fn is_elevated() -> Result<bool> {
    #[cfg(windows)]
    {
        windows_job::is_elevated()
    }
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        Ok(unsafe { libc::geteuid() } == 0)
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Elevation check requires Windows or Unix",
        ))
    }
}

/// Injectable refusal seam can strengthen refusal but cannot bypass the OS check.
pub fn launch_with_elevation_check(
    request: &LaunchRequest,
    check: impl FnOnce() -> Result<bool>,
) -> Result<SessionReport> {
    refuse_elevated(check()?)?;
    launch(request)
}

fn refuse_elevated(elevated: bool) -> Result<()> {
    if elevated {
        return Err(Error::new(
            "ELEVATED_LAUNCH",
            "Game launch refused: nosblox is elevated. Close it and run from a normal, unelevated terminal; never Run as administrator.",
        ));
    }
    Ok(())
}

pub fn launch_with_fixture_environment(
    request: &LaunchRequest,
    environment: &FixtureEnvironment,
) -> Result<SessionReport> {
    #[cfg(windows)]
    {
        windows_job::launch(request, |_| Ok(()), false, Some(environment))
    }
    #[cfg(not(windows))]
    {
        let _ = (request, environment);
        Err(Error::new(
            "UnsupportedWindows",
            "Fixture launch requires Windows",
        ))
    }
}

/// Fixed relative paths are supplied by the reviewed plan, never a command line.
pub fn drift_check(request: &LaunchRequest) -> Result<()> {
    let (game, loader) = executable_paths(request)?;
    check_hash(&game, &request.planned_game_sha256, "game executable")?;
    check_hash(&loader, &request.loader_sha256, "loader")
}

fn executable_paths(request: &LaunchRequest) -> Result<(PathBuf, PathBuf)> {
    reject_ancestors(&request.game_root)?;
    if !request.game_root.is_absolute() || !request.game_root.is_dir() {
        return Err(Error::new(
            "PATH_ESCAPE",
            "Game root must be an absolute directory",
        ));
    }
    Ok((
        util::safe_join(&request.game_root, &request.game_executable)?,
        util::safe_join(&request.game_root, &request.loader_relative)?,
    ))
}

fn check_hash(path: &Path, planned: &str, component: &str) -> Result<()> {
    if !util::valid_hash(planned) {
        return Err(Error::new(
            "INVALID_HASH",
            format!("Invalid planned {component} SHA-256"),
        ));
    }
    let current = match util::sha256_file(path) {
        Ok(hash) => hash,
        Err(error) => format!("unavailable ({})", error.code),
    };
    if current != planned {
        let remedy = if component == "loader" {
            "Re-plan and reinstall the loader matching the current game version."
        } else {
            "Re-plan for the current game version and reinstall its matching components."
        };
        return Err(Error::new(
            "VERSION_MISMATCH",
            format!(
                "{component}: planned SHA-256 {planned}; current SHA-256 {current}. {remedy} Never downgrade automatically."
            ),
        ));
    }
    Ok(())
}

/// Source-declared paths only. Resolves Documents through the Windows Known Folder API.
pub fn declared_logs() -> Result<Vec<LogSource>> {
    let documents = crate::detect::documents_dir()?;
    let skse = documents.join("My Games/Skyrim Special Edition/SKSE");
    let mut logs: Vec<_> = [
        "skse64.log",
        "skse64_loader.log",
        "skse64_steam_loader.log",
        "SkyCraft.log",
    ]
    .into_iter()
    .map(|name| LogSource {
        label: name.trim_end_matches(".log").to_owned(),
        path: skse.join(name),
    })
    .collect();
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| Error::new("LOG_SOURCE", "LOCALAPPDATA is unavailable"))?;
    logs.push(LogSource {
        label: "minecraft-latest".into(),
        path: PathBuf::from(local)
            .join("SkyCraft/Prism/instances/SkyCraft/.minecraft/logs/latest.log"),
    });
    Ok(logs)
}

fn reject_ancestors(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Error::new(
            "PATH_ESCAPE",
            "An absolute path without parent traversal is required",
        ));
    }
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => util::reject_link(ancestor)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn validate_sources(sources: &[LogSource]) -> Result<()> {
    if sources.len() > 5 {
        return Err(Error::new(
            "LOG_SOURCE",
            "At most five declared logs are supported",
        ));
    }
    for (index, source) in sources.iter().enumerate() {
        if source.label.is_empty()
            || source.label.len() > 64
            || !source
                .label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || sources[..index]
                .iter()
                .any(|other| other.label == source.label)
        {
            return Err(Error::new(
                "LOG_SOURCE",
                "Log labels must be unique, short ASCII names",
            ));
        }
        // Explicit declarations cannot turn collection into an account/config/dump copier.
        let name = source.path.file_name().and_then(|value| value.to_str());
        if !(matches!(
            name,
            Some("skse64.log" | "skse64_loader.log" | "skse64_steam_loader.log" | "SkyCraft.log")
        ) || (name == Some("latest.log")
            && source
                .path
                .ends_with("SkyCraft/Prism/instances/SkyCraft/.minecraft/logs/latest.log")))
        {
            return Err(Error::new(
                "LOG_SOURCE",
                "Only the five source-declared log filenames are allowed",
            ));
        }
        if !source.path.is_absolute() {
            return Err(Error::new("LOG_SOURCE", "Log source must be absolute"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    modified: SystemTime,
    sha256: String,
    bytes: u64,
}

enum Snapshot {
    Missing,
    File(Stamp, Vec<u8>),
    Failed(LogStatus),
}

fn snapshot(path: &Path) -> Snapshot {
    let read = || -> Result<Option<(Stamp, Vec<u8>)>> {
        reject_ancestors(path)?;
        let before = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !before.is_file() {
            return Err(Error::new(
                "UNSAFE_FILE",
                "Log source must be a regular file",
            ));
        }
        if before.len() > MAX_LOG_BYTES {
            return Err(Error::new("LOG_TOO_LARGE", "Log exceeds capture bound"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Open the reparse point itself, never its target; deny deletion while reading.
            options.custom_flags(0x0020_0000).share_mode(0x1 | 0x2);
        }
        let file = options.open(path)?;
        let opened = file.metadata()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if opened.file_attributes() & 0x400 != 0 {
                return Err(Error::new("UNSAFE_FILE", "Log handle is a reparse point"));
            }
        }
        if !opened.is_file() {
            return Err(Error::new(
                "UNSAFE_FILE",
                "Log handle is not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        (&file).take(MAX_LOG_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_LOG_BYTES {
            return Err(Error::new("LOG_TOO_LARGE", "Log grew beyond capture bound"));
        }
        let after = file.metadata()?;
        reject_ancestors(path)?;
        if opened.len() != after.len()
            || opened.modified()? != after.modified()?
            || after.len() != bytes.len() as u64
        {
            return Err(Error::new("FILE_CHANGED", "Log changed during capture"));
        }
        Ok(Some((
            Stamp {
                modified: after.modified()?,
                sha256: util::sha256(&bytes),
                bytes: after.len(),
            },
            bytes,
        )))
    };
    match read() {
        Ok(None) => Snapshot::Missing,
        Ok(Some((stamp, bytes))) => Snapshot::File(stamp, bytes),
        Err(error) => Snapshot::Failed(match error.code {
            "PATH_ESCAPE" | "UNSAFE_FILE" => LogStatus::Unsafe,
            "LOG_TOO_LARGE" => LogStatus::TooLarge,
            "FILE_CHANGED" => LogStatus::ChangedDuringRead,
            _ => LogStatus::Unavailable,
        }),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Baseline {
    Missing,
    File(Stamp),
    Unavailable,
}

/// Portable collection API, useful for fixtures and for an explicitly detached monitor.
/// Dropping this object preserves the last capture and `session.log` on disk.
pub struct LogCapture {
    pub session_dir: PathBuf,
    sources: Vec<LogSource>,
    baseline: Vec<Baseline>,
    reports: Vec<LogReport>,
}

impl LogCapture {
    pub fn begin(data_dir: &Path, sources: &[LogSource]) -> Result<Self> {
        validate_sources(sources)?;
        reject_ancestors(data_dir)?;
        fs::create_dir_all(data_dir)?;
        let sessions = util::safe_join(data_dir, "sessions")?;
        fs::create_dir_all(&sessions)?;
        let session_dir = util::safe_join(&sessions, &util::unique_id())?;
        fs::create_dir(&session_dir)?;
        let mut baseline = Vec::new();
        let mut reports = Vec::new();
        for source in sources {
            let (initial, status) = match snapshot(&source.path) {
                Snapshot::Missing => (Baseline::Missing, LogStatus::Missing),
                Snapshot::File(stamp, _) => (Baseline::File(stamp), LogStatus::Unchanged),
                Snapshot::Failed(status) => (Baseline::Unavailable, status),
            };
            baseline.push(initial);
            reports.push(LogReport {
                label: source.label.clone(),
                status,
                copied_path: None,
                sha256: None,
                bytes: None,
            });
        }
        let capture = Self {
            session_dir,
            sources: sources.to_vec(),
            baseline,
            reports,
        };
        capture.write_log("baseline captured; launch not yet started", None)?;
        Ok(capture)
    }

    pub fn capture(&mut self) -> Result<Vec<LogReport>> {
        for index in 0..self.sources.len() {
            let report = &mut self.reports[index];
            match snapshot(&self.sources[index].path) {
                Snapshot::Missing => report.status = LogStatus::Missing,
                Snapshot::Failed(status) => report.status = status,
                Snapshot::File(stamp, bytes) => {
                    let changed = match &self.baseline[index] {
                        Baseline::Missing => true,
                        Baseline::File(before) => before != &stamp,
                        Baseline::Unavailable => {
                            report.status = LogStatus::BaselineUnavailable;
                            continue;
                        }
                    };
                    if !changed {
                        report.status = LogStatus::Unchanged;
                        continue;
                    }
                    let destination =
                        util::safe_join(&self.session_dir, &format!("{}.log", report.label))?;
                    // Reuse identical successful captures, but never count a stale baseline.
                    if report.sha256.as_deref() != Some(&stamp.sha256) {
                        util::atomic_write(&destination, &bytes)?;
                    }
                    report.status = LogStatus::Captured;
                    report.copied_path = Some(destination);
                    report.sha256 = Some(stamp.sha256);
                    report.bytes = Some(stamp.bytes);
                }
            }
        }
        self.write_log(
            "capturing; final exit status pending (supervisor may have detached)",
            None,
        )?;
        Ok(self.reports.clone())
    }

    fn write_log(&self, state: &str, report: Option<&SessionReport>) -> Result<()> {
        let mut text = format!("state: {state}\nownership: {OWNERSHIP}\n");
        if let Some(report) = report {
            text.push_str(&format!(
                "session status: {:?}\nJob name: {}\nactive Job processes: {:?}\n",
                report.status, report.job_name, report.active_job_processes
            ));
            text.push_str(&format!(
                "root exit: {:?}\ngame exits: {:?}\nJob total processes: {}\n",
                report.root_exit, report.game_exits, report.total_job_processes
            ));
            for note in &report.notes {
                text.push_str(&format!("note: {note}\n"));
            }
        } else {
            text.push_str("root exit: unavailable\ngame exit: unavailable\n");
        }
        for log in &self.reports {
            text.push_str(&format!(
                "log {}: {:?}; retained bytes: {:?}; SHA-256: {:?}\n",
                log.label, log.status, log.bytes, log.sha256
            ));
        }
        util::atomic_write(
            &util::safe_join(&self.session_dir, "session.log")?,
            text.as_bytes(),
        )
    }
}

/// Call while holding the Engine operation lock, before install/restore writes.
/// Queries named Job accounting, including sessions whose originating CLI exited.
/// An error must not authorize installation mutation.
pub fn is_game_active(data_dir: &Path, game_root: &Path) -> Result<bool> {
    #[cfg(windows)]
    {
        windows_job::is_game_active(data_dir, game_root)
    }
    #[cfg(not(windows))]
    {
        let _ = (data_dir, game_root);
        Err(Error::new(
            "UnsupportedWindows",
            "Active session checks require Windows Job Objects",
        ))
    }
}

pub fn launch(request: &LaunchRequest) -> Result<SessionReport> {
    #[cfg(not(windows))]
    {
        let _ = request;
        Err(Error::new(
            "UnsupportedWindows",
            "Process launch requires Windows Job Objects; drift checks and log capture remain portable",
        ))
    }
    #[cfg(windows)]
    {
        windows_job::launch(request, |_| Ok(()), false, None)
    }
}

/// Starts the CLI keeper after assignment/persistence, before ResumeThread.
/// Callback must await `keeper.ready` (at most 10 s) while the Engine lock is held.
pub fn launch_with_keeper(
    request: &LaunchRequest,
    before_resume: impl FnOnce(&Path) -> Result<()>,
) -> Result<SessionReport> {
    #[cfg(windows)]
    {
        windows_job::launch(request, before_resume, true, None)
    }
    #[cfg(not(windows))]
    {
        let _ = (request, before_resume);
        Err(Error::new(
            "UnsupportedWindows",
            "Process launch requires Windows Job Objects",
        ))
    }
}

/// CLI keeper entry point. Holds a query-only Job handle until the whole Job
/// empties. Takes over log/report writes only after the origin process exits.
pub fn keep_session_alive(session_dir: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        windows_job::keep_session_alive(session_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = session_dir;
        Err(Error::new(
            "UnsupportedWindows",
            "Session keeper requires Windows Job Objects",
        ))
    }
}

#[cfg(windows)]
pub(crate) use windows_job::{
    image as windows_process_image, process_created as windows_process_created,
};

#[cfg(windows)]
mod windows_job {
    use super::*;
    use std::{
        fs::File,
        mem::size_of,
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Foundation::{
                BOOL, CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, FILETIME,
                GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
            },
            Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
            System::{
                EventLog::{
                    EVT_HANDLE, EVT_VARIANT, EvtClose, EvtCreateRenderContext, EvtNext, EvtQuery,
                    EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender,
                    EvtRenderContextValues, EvtRenderEventValues, EvtRenderEventXml,
                    EvtVarTypeFileTime,
                },
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
                    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
                    JobObjectBasicProcessIdList, OpenJobObjectW, QueryInformationJobObject,
                },
                ProcessStatus::K32EnumProcesses,
                SystemInformation::GetWindowsDirectoryW,
                Threading::{
                    CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
                    CreateProcessW, DETACHED_PROCESS, GetCurrentProcess, GetExitCodeProcess,
                    GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_INFORMATION,
                    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                    QueryFullProcessImageNameW, ResumeThread, STARTUPINFOW, TerminateProcess,
                    WaitForSingleObject,
                },
            },
        },
        core::{PCWSTR, PWSTR},
    };

    const MAX_TRACKED: usize = 4096;
    const BOOT_SOURCE: &str = "Windows System/Microsoft-Windows-Kernel-General event 12 StartTime; SHA-256 of full startup event XML";

    fn utc_now() -> Result<u64> {
        let since_unix = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Error::new("BOOT_EVIDENCE", "UTC clock predates Unix epoch"))?;
        u64::try_from(since_unix.as_nanos() / 100 + 116_444_736_000_000_000)
            .map_err(|_| Error::new("BOOT_EVIDENCE", "UTC FILETIME overflow"))
    }

    pub(super) fn is_elevated() -> Result<bool> {
        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(api_error)?;
        }
        let token = Handle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )
            .map_err(api_error)?;
        }
        if length as usize != size_of::<TOKEN_ELEVATION>() {
            return Err(Error::new(
                "SUPERVISOR_WINDOWS",
                "Incomplete token elevation information",
            ));
        }
        Ok(elevation.TokenIsElevated != 0)
    }

    fn fixture_path(path: &Path) -> Result<PathBuf> {
        reject_ancestors(path)?;
        let canonical = path.canonicalize()?;
        let temp = std::env::temp_dir().canonicalize()?;
        if !canonical.is_dir() || canonical == temp || !canonical.starts_with(temp) {
            return Err(Error::new(
                "FIXTURE_ENVIRONMENT",
                "Fixture paths must be existing isolated directories below TEMP",
            ));
        }
        Ok(canonical)
    }

    pub(super) fn environment(
        fixture: Option<&FixtureEnvironment>,
    ) -> Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
        let mut buffer = vec![0u16; 32768];
        let length = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
        if length == 0 || length >= buffer.len() {
            return Err(Error::new(
                "GAME_ENVIRONMENT",
                "Windows directory unavailable",
            ));
        }
        use std::os::windows::ffi::OsStringExt;
        let windows = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length]));
        if !windows.is_absolute() || !windows.is_dir() {
            return Err(Error::new(
                "GAME_ENVIRONMENT",
                "Windows API returned an invalid OS directory",
            ));
        }
        let windows = util::ordinary_child_path(&windows)?;
        let mut values: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
        for &key in GAME_ENVIRONMENT_ALLOWLIST {
            let value = match key {
                "SystemRoot" | "WINDIR" => Some(windows.as_os_str().to_owned()),
                "PATH" => {
                    let mut path = windows.join("System32").into_os_string();
                    path.push(";");
                    path.push(&windows);
                    path.push(";");
                    path.push(windows.join("System32/Wbem"));
                    Some(path)
                }
                "LOCALAPPDATA" if fixture.is_some() => {
                    Some(fixture_path(&fixture.unwrap().local_app_data)?.into_os_string())
                }
                "TEMP" | "TMP" if fixture.is_some() => {
                    Some(fixture_path(&fixture.unwrap().temp)?.into_os_string())
                }
                _ => std::env::var_os(key),
            };
            if let Some(value) = value {
                if value.encode_wide().any(|c| matches!(c, 0 | 10 | 13)) {
                    return Err(Error::new(
                        "GAME_ENVIRONMENT",
                        format!("Invalid OS environment value: {key}"),
                    ));
                }
                let value = if key == "PATH" {
                    value
                } else {
                    util::ordinary_child_path(Path::new(&value))?.into_os_string()
                };
                values.push((key.into(), value));
            }
        }
        values.sort_by_key(|(key, _)| key.to_string_lossy().to_ascii_uppercase());
        Ok(values)
    }

    fn environment_block(fixture: Option<&FixtureEnvironment>) -> Result<Vec<u16>> {
        let mut block = Vec::new();
        for (key, value) in environment(fixture)? {
            block.extend(key.encode_wide());
            block.push(b'=' as u16);
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        Ok(block)
    }

    struct EventHandle(EVT_HANDLE);
    impl Drop for EventHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = EvtClose(self.0);
            }
        }
    }

    fn boot_evidence() -> Result<BootEvidence> {
        let channel = wide(Path::new("System"))?;
        let query = wide(Path::new(
            "*[System[Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12]]",
        ))?;
        let query = EventHandle(unsafe {
            EvtQuery(
                EVT_HANDLE::default(),
                PCWSTR(channel.as_ptr()),
                PCWSTR(query.as_ptr()),
                EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
            )
            .map_err(api_error)?
        });
        let mut events = [0isize];
        let mut count = 0;
        unsafe {
            EvtNext(query.0, &mut events, 1000, 0, &mut count).map_err(api_error)?;
        }
        if count != 1 {
            return Err(Error::new("BOOT_EVIDENCE", "No startup event available"));
        }
        let event = EventHandle(EVT_HANDLE(events[0]));
        let field = wide(Path::new("Event/EventData/Data[@Name='StartTime']"))?;
        let context = EventHandle(unsafe {
            EvtCreateRenderContext(Some(&[PCWSTR(field.as_ptr())]), EvtRenderContextValues.0)
                .map_err(api_error)?
        });
        // u64 storage keeps the variant buffer aligned; rendering is bounded to 64 KiB.
        let mut values = vec![0u64; 8192];
        let mut used = 0;
        let mut properties = 0;
        unsafe {
            EvtRender(
                context.0,
                event.0,
                EvtRenderEventValues.0,
                (values.len() * 8) as u32,
                Some(values.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            )
            .map_err(api_error)?;
        }
        let value = unsafe { &*values.as_ptr().cast::<EVT_VARIANT>() };
        if properties != 1 || value.Type != EvtVarTypeFileTime.0 as u32 {
            return Err(Error::new(
                "BOOT_EVIDENCE",
                "Startup event has no typed StartTime FILETIME",
            ));
        }
        let boot_utc = unsafe { value.Anonymous.FileTimeVal };
        let mut xml = vec![0u16; 32768];
        unsafe {
            EvtRender(
                EVT_HANDLE::default(),
                event.0,
                EvtRenderEventXml.0,
                (xml.len() * 2) as u32,
                Some(xml.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            )
            .map_err(api_error)?;
        }
        let bytes: Vec<u8> = xml[..used as usize / 2]
            .iter()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        Ok(BootEvidence {
            identity: util::sha256(&bytes),
            boot_utc,
            source: BOOT_SOURCE.into(),
        })
    }

    fn reboot_proven(report: &SessionReport, current: &BootEvidence) -> bool {
        let (Some(start), Some(previous)) = (report.session_start_utc, &report.boot) else {
            return false;
        };
        previous.source == BOOT_SOURCE
            && current.source == BOOT_SOURCE
            && util::valid_hash(&previous.identity)
            && util::valid_hash(&current.identity)
            && previous.identity != current.identity
            && current.boot_utc > start
            && previous.boot_utc <= start
            && current.boot_utc > previous.boot_utc
    }

    fn process_inventory(root: &Path) -> (Vec<RootProcess>, Vec<String>) {
        let mut pids = vec![0u32; 65536];
        let mut bytes = 0;
        if !unsafe { K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut bytes) }
            .as_bool()
            || bytes as usize >= pids.len() * 4
        {
            return (
                vec![],
                vec!["K32EnumProcesses failed or exceeded the inventory bound".into()],
            );
        }
        let mut found = Vec::new();
        let mut errors = Vec::new();
        for &pid in &pids[..bytes as usize / 4] {
            let handle = match unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            } {
                Ok(handle) => Handle(handle),
                Err(error) => {
                    errors.push(format!("PID {pid}: OpenProcess unavailable: {error}"));
                    continue;
                }
            };
            // A signalled OS handle proves this exact process exited; PID reuse is irrelevant.
            match exit_code(handle.0) {
                Ok(Some(_)) => continue,
                Err(error) => {
                    errors.push(format!("PID {pid}: process liveness unavailable: {error}"));
                    continue;
                }
                Ok(None) => {}
            }
            let Some(image) = image(handle.0) else {
                errors.push(format!("PID {pid}: QueryFullProcessImageNameW unavailable"));
                continue;
            };
            let image = match image.canonicalize() {
                Ok(image) => image,
                Err(error) => {
                    errors.push(format!(
                        "PID {pid}: canonical full image path {image:?} unavailable: {error}"
                    ));
                    continue;
                }
            };
            if image.starts_with(root) {
                found.push(RootProcess { pid, image });
            }
        }
        (found, errors)
    }

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // Closing handles has no termination semantics. No KILL_ON_JOB_CLOSE flag.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    struct Tracked {
        handle: Handle,
        report: ProcessExit,
        game: bool,
    }

    // Exact ABI of JOBOBJECT_BASIC_PROCESS_ID_LIST with bounded trailing storage.
    #[repr(C)]
    struct ProcessIds {
        assigned: u32,
        listed: u32,
        ids: [usize; MAX_TRACKED],
    }

    fn api_error(error: windows::core::Error) -> Error {
        Error::new("SUPERVISOR_WINDOWS", error.to_string())
    }

    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut value: Vec<_> = path.as_os_str().encode_wide().collect();
        if value.contains(&0) {
            return Err(Error::new("PATH_ESCAPE", "Path contains NUL"));
        }
        value.push(0);
        Ok(value)
    }

    fn child_launch_paths(root: &Path, loader: &Path) -> Result<(Vec<u16>, Vec<u16>)> {
        Ok((
            wide(&util::ordinary_child_path(loader)?)?,
            wide(&util::ordinary_child_path(root)?)?,
        ))
    }

    fn matches_game_image(image: &Path, canonical_game: &Path) -> bool {
        // QueryFullProcessImageNameW usually returns an ordinary path; reports retain canonical paths.
        image.canonicalize().ok().as_deref() == Some(canonical_game)
    }

    fn lock_executable(path: &Path) -> Result<File> {
        // Prevent replacement/deletion/writes between hashing and CreateProcessW.
        let file = OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .custom_flags(0x0020_0000)
            .open(path)?;
        use std::os::windows::fs::MetadataExt;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Executable handle must be a regular non-reparse file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn image(handle: HANDLE) -> Option<PathBuf> {
        let mut buffer = vec![0_u16; 32768];
        let mut length = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
            .ok()?;
        }
        use std::os::windows::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_wide(
            &buffer[..length as usize],
        )))
    }

    fn exit_code(handle: HANDLE) -> Result<Option<u32>> {
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                unsafe {
                    GetExitCodeProcess(handle, &mut code).map_err(api_error)?;
                }
                Ok(Some(code))
            }
            _ => Err(Error::new(
                "SUPERVISOR_WINDOWS",
                "Process handle wait failed",
            )),
        }
    }

    fn accounting(job: HANDLE) -> Result<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION> {
        let mut value = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                job,
                JobObjectBasicAccountingInformation,
                (&mut value as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            )
            .map_err(api_error)?;
        }
        Ok(value)
    }

    fn records(data_dir: &Path, game_root: &Path) -> Result<Vec<(PathBuf, SessionReport)>> {
        reject_ancestors(data_dir)?;
        reject_ancestors(game_root)?;
        let root = game_root.canonicalize()?;
        let sessions = data_dir.join("sessions");
        reject_ancestors(&sessions)?;
        let entries = match fs::read_dir(&sessions) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(error.into()),
        };
        let mut reports = Vec::new();
        for (index, entry) in entries.enumerate() {
            if index >= 10_000 {
                return Err(Error::new(
                    "SESSION_BOUND",
                    "Too many session records to safely check",
                ));
            }
            let path = entry?.path();
            util::reject_link(&path)?;
            if !path.is_dir() {
                continue;
            }
            let record = util::safe_join(&path, "session.json")?;
            if !record.exists() {
                continue;
            } // No loader is resumed before its record exists.
            let metadata = fs::metadata(&record)?;
            if !metadata.is_file() || metadata.len() > 4 * 1024 * 1024 {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "Invalid or oversized session record",
                ));
            }
            let report: SessionReport = util::read_json(&record)?;
            if report.game_root != root {
                continue;
            }
            let id = path
                .file_name()
                .and_then(|id| id.to_str())
                .ok_or_else(|| Error::new("SESSION_RECORD", "Invalid session directory"))?;
            if report.job_name != format!("Local\\nosblox-session-{id}") {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "Job name does not match its owned session directory",
                ));
            }
            if report.session_dir.canonicalize()? != path.canonicalize()? {
                return Err(Error::new(
                    "SESSION_RECORD",
                    "Session directory identity changed",
                ));
            }
            reports.push((path, report));
        }
        Ok(reports)
    }

    fn assess(
        path: &Path,
        report: &SessionReport,
        boot: Option<&BootEvidence>,
        root: &Path,
        inventory: &impl Fn(&Path) -> (Vec<RootProcess>, Vec<String>),
    ) -> Result<SessionInspection> {
        let mut inspection = SessionInspection {
            session_dir: path.to_owned(),
            state: RecoveryState::Finished,
            root_processes: vec![],
            inventory_errors: vec![],
        };
        let name = wide(Path::new(&report.job_name))?;
        match unsafe { OpenJobObjectW(0x0004, false, PCWSTR(name.as_ptr())) } {
            Ok(job) => {
                let job = Handle(job);
                let active = accounting(job.0)?.ActiveProcesses;
                if active != 0 {
                    inspection.state = RecoveryState::ActiveJob { processes: active };
                }
            }
            Err(error)
                if error.code() == windows::core::HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) =>
            {
                if report.status == SessionStatus::Finished
                    || (report.status == SessionStatus::Failed
                        && report.active_job_processes == Some(0))
                    || finished_witness(path, report)?
                {
                    return Ok(inspection);
                }
                if boot.is_some_and(|boot| reboot_proven(report, boot)) {
                    inspection.state = RecoveryState::RebootProven;
                } else {
                    let (processes, errors) = inventory(root);
                    inspection.state = if !processes.is_empty() {
                        RecoveryState::RootProcessesRunning
                    } else if !errors.is_empty() {
                        RecoveryState::InventoryUnavailable
                    } else {
                        RecoveryState::ConfirmationRequired
                    };
                    inspection.root_processes = processes;
                    inspection.inventory_errors = errors;
                }
            }
            Err(error) => return Err(api_error(error)),
        }
        Ok(inspection)
    }

    fn persist_recovery(
        path: &Path,
        report: &mut SessionReport,
        evidence: RecoveryEvidence,
    ) -> Result<()> {
        report.status = SessionStatus::Finished;
        report.active_job_processes = Some(0);
        report.notes.push(match &evidence {
            RecoveryEvidence::Reboot { .. } => "Finished by OS startup-event reboot proof; no process termination; unobserved exits remain unknown.".into(),
            RecoveryEvidence::ConfirmedClosed { .. } => "Finished by explicit caller attestation of user confirmation after complete canonical full-image inventory found no game-root processes; no process termination.".into(),
        });
        report.recovery = Some(evidence);
        util::atomic_write(
            &util::safe_join(path, "session.json")?,
            &serde_json::to_vec_pretty(report)?,
        )?;
        let capture = LogCapture {
            session_dir: path.to_owned(),
            sources: vec![],
            baseline: vec![],
            reports: report.logs.clone(),
        };
        capture.write_log("recovered finished; no process termination", Some(report))
    }

    pub(super) fn recover(
        data_dir: &Path,
        game_root: &Path,
        confirmed: bool,
        persist: bool,
    ) -> Result<Vec<SessionInspection>> {
        recover_using(
            data_dir,
            game_root,
            confirmed,
            persist,
            boot_evidence().ok(),
            &process_inventory,
        )
    }

    // Private fact seam: production callers always use live Windows facts above.
    fn recover_using(
        data_dir: &Path,
        game_root: &Path,
        confirmed: bool,
        persist: bool,
        boot: Option<BootEvidence>,
        inventory: &impl Fn(&Path) -> (Vec<RootProcess>, Vec<String>),
    ) -> Result<Vec<SessionInspection>> {
        let reports = records(data_dir, game_root)?;
        let root = game_root.canonicalize()?;
        let mut inspections = Vec::new();
        for (path, mut report) in reports {
            let mut inspection = assess(&path, &report, boot.as_ref(), &root, inventory)?;
            if persist {
                let evidence = match inspection.state {
                    RecoveryState::RebootProven => Some(RecoveryEvidence::Reboot {
                        previous: report
                            .boot
                            .clone()
                            .expect("reboot proof requires previous boot"),
                        current: boot.clone().expect("reboot proof requires current boot"),
                        session_start_utc: report
                            .session_start_utc
                            .expect("reboot proof requires session time"),
                    }),
                    RecoveryState::ConfirmationRequired if confirmed => {
                        Some(RecoveryEvidence::ConfirmedClosed {
                            inspected_utc: utc_now()?,
                            canonical_root: root.clone(),
                        })
                    }
                    _ => None,
                };
                if let Some(evidence) = evidence {
                    // ConfirmationRequired is based on a fresh inventory, not the earlier display.
                    persist_recovery(&path, &mut report, evidence)?;
                    inspection.state = RecoveryState::Finished;
                }
            }
            inspections.push(inspection);
        }
        Ok(inspections)
    }

    pub(super) fn is_game_active(data_dir: &Path, game_root: &Path) -> Result<bool> {
        let inspections = recover(data_dir, game_root, false, true)?;
        if inspections
            .iter()
            .any(|item| matches!(item.state, RecoveryState::ActiveJob { .. }))
        {
            return Ok(true);
        }
        if let Some(item) = inspections.iter().find(|item| {
            matches!(
                item.state,
                RecoveryState::ConfirmationRequired
                    | RecoveryState::InventoryUnavailable
                    | RecoveryState::RootProcessesRunning
            )
        }) {
            return Err(Error::new(
                "SESSION_UNVERIFIED",
                format!(
                    "Unfinished same-boot/unknown-boot session lost its named Job. Run recover_sessions(data_dir, game_root, false) to inspect; call with true only after actual user confirmation that the game is closed and complete full-image inventory. Inaccessible inventory remains blocked. Session: {:?}; live canonical images: {:?}; inventory errors: {:?}",
                    item.session_dir, item.root_processes, item.inventory_errors
                ),
            ));
        }
        Ok(false)
    }

    fn save_report(capture: &LogCapture, report: &SessionReport, state: &str) -> Result<()> {
        util::atomic_write(
            &util::safe_join(&capture.session_dir, "session.json")?,
            &serde_json::to_vec_pretty(report)?,
        )?;
        capture.write_log(state, Some(report))
    }

    fn finished_witness(session_dir: &Path, report: &SessionReport) -> Result<bool> {
        let path = util::safe_join(session_dir, "keeper.finished")?;
        if !path.exists() {
            return Ok(false);
        }
        let witness: SessionReport = util::read_json(&path)?;
        if witness.job_name != report.job_name
            || witness.game_root != report.game_root
            || witness.status != SessionStatus::Finished
            || witness.active_job_processes != Some(0)
        {
            return Err(Error::new(
                "SESSION_RECORD",
                "Invalid keeper terminal witness",
            ));
        }
        Ok(true)
    }

    pub(crate) fn process_created(handle: HANDLE) -> Result<u64> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)
                .map_err(api_error)?;
        }
        Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    pub(super) fn keep_session_alive(session_dir: &Path) -> Result<()> {
        reject_ancestors(session_dir)?;
        let record = util::safe_join(session_dir, "session.json")?;
        let mut report: SessionReport = util::read_json(&record)?;
        let id = session_dir
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| Error::new("SESSION_RECORD", "Invalid keeper session directory"))?;
        if report.session_dir.canonicalize()? != session_dir.canonicalize()?
            || report.job_name != format!("Local\\nosblox-session-{id}")
            || report.status != SessionStatus::Running
        {
            return Err(Error::new(
                "SESSION_KEEPER",
                "Keeper requires this session's assigned, suspended loader record",
            ));
        }
        validate_sources(&report.log_sources)?;
        if report.log_sources.len() != report.log_baselines.len()
            || report.log_sources.len() != report.logs.len()
            || report
                .log_sources
                .iter()
                .zip(&report.logs)
                .any(|(source, log)| source.label != log.label)
        {
            return Err(Error::new(
                "SESSION_RECORD",
                "Inconsistent persisted log baseline",
            ));
        }
        let name = wide(Path::new(&report.job_name))?;
        let job = Handle(unsafe {
            OpenJobObjectW(0x0004, false, PCWSTR(name.as_ptr())).map_err(api_error)?
        });
        let origin = Handle(unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                report.origin_pid,
            )
            .map_err(api_error)?
        });
        if process_created(origin.0)? != report.origin_created {
            return Err(Error::new(
                "SESSION_KEEPER",
                "Origin process identity changed",
            ));
        }
        if accounting(job.0)?.ActiveProcesses == 0 {
            return Err(Error::new(
                "SESSION_KEEPER",
                "No assigned loader exists to protect",
            ));
        }
        let mut tracked = Vec::new();
        observe(job.0, &report.game_image, &mut tracked, &mut report.notes)?;
        // The retained Job and origin handles exist before the acknowledgement is committed.
        util::atomic_write(
            &util::safe_join(session_dir, "keeper.ready")?,
            report.job_name.as_bytes(),
        )?;
        let mut takeover: Option<LogCapture> = None;
        let mut last_capture = Instant::now() - Duration::from_secs(1);
        loop {
            if let Err(error) = observe(job.0, &report.game_image, &mut tracked, &mut report.notes)
            {
                let note = format!("Keeper process observation unavailable: {error}");
                if !report.notes.contains(&note) {
                    report.notes.push(note);
                }
            }
            let origin_exited = exit_code(origin.0)?.is_some();
            if origin_exited && takeover.is_none() {
                // No originating process can write after its handle becomes signalled.
                let latest: SessionReport = util::read_json(&record)?;
                if latest.job_name != report.job_name
                    || latest.origin_created != report.origin_created
                {
                    return Err(Error::new(
                        "SESSION_RECORD",
                        "Session identity changed during keeper takeover",
                    ));
                }
                report = latest;
                takeover = Some(LogCapture {
                    session_dir: session_dir.to_owned(),
                    sources: report.log_sources.clone(),
                    baseline: report.log_baselines.clone(),
                    reports: report.logs.clone(),
                });
                report.notes.push("Keeper took over after the originating CLI exited; process ownership remains limited to the Job.".into());
            }
            let state = accounting(job.0)?;
            report.active_job_processes = Some(state.ActiveProcesses);
            report.total_job_processes = state.TotalProcesses;
            if let Some(root) = &report.root_exit
                && let Some(process) = tracked
                    .iter()
                    .find(|process| process.report.pid == root.pid)
            {
                report.root_exit = Some(process.report.clone());
            }
            report.game_exits = tracked
                .iter()
                .filter(|process| process.game)
                .map(|process| process.report.clone())
                .collect();
            report.observed_processes = tracked
                .iter()
                .map(|process| process.report.clone())
                .collect();
            if let Some(capture) = &mut takeover
                && (last_capture.elapsed() >= Duration::from_millis(250)
                    || state.ActiveProcesses == 0)
            {
                match capture.capture() {
                    Ok(logs) => report.logs = logs,
                    Err(error) => report
                        .notes
                        .push(format!("Keeper log capture failed: {error}")),
                }
                // Retain the handle even if evidence cannot be written.
                if state.ActiveProcesses != 0 {
                    let _ = save_report(
                        capture,
                        &report,
                        "keeper capturing; originating CLI exited; final exit pending",
                    );
                }
                last_capture = Instant::now();
            }
            if state.ActiveProcesses == 0 {
                // Separate terminal witness prevents concurrent Finished -> Running writes.
                // The origin writes session.json while alive; keeper writes it only after exit.
                let previous_status = report.status.clone();
                report.status = SessionStatus::Finished;
                let witness = serde_json::to_vec_pretty(&report)?;
                if let Some(capture) = &takeover {
                    if previous_status == SessionStatus::Failed {
                        report.status = SessionStatus::Failed;
                    }
                    save_report(capture, &report, "keeper finished; no active Job processes")?;
                }
                // After takeover the original writer is gone: publish its final
                // report before acknowledgement so watchers cannot race that update.
                util::atomic_write(&util::safe_join(session_dir, "keeper.finished")?, &witness)?;
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn observe(
        job: HANDLE,
        game: &Path,
        tracked: &mut Vec<Tracked>,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        let mut list = Box::new(ProcessIds {
            assigned: 0,
            listed: 0,
            ids: [0; MAX_TRACKED],
        });
        unsafe {
            QueryInformationJobObject(
                job,
                JobObjectBasicProcessIdList,
                (&mut *list as *mut ProcessIds).cast(),
                size_of::<ProcessIds>() as u32,
                None,
            )
            .map_err(api_error)?;
        }
        for &pid in list
            .ids
            .iter()
            .take((list.listed as usize).min(MAX_TRACKED))
        {
            let Ok(pid) = u32::try_from(pid) else {
                continue;
            };
            if tracked
                .iter()
                .any(|process| process.report.pid == pid && process.report.exit_code.is_none())
            {
                continue;
            }
            if tracked.len() >= MAX_TRACKED {
                if !notes
                    .iter()
                    .any(|note| note == "Process handle observation limit reached")
                {
                    notes.push("Process handle observation limit reached".into());
                }
                break;
            }
            let Ok(handle) = (unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            }) else {
                continue;
            };
            let handle = Handle(handle);
            let mut member = BOOL(0);
            // The PID snapshot is only a lookup hint. This handle must still belong to our Job.
            if unsafe { IsProcessInJob(handle.0, job, &mut member) }.is_err() || !member.as_bool() {
                continue;
            }
            let path = image(handle.0);
            let is_game = path
                .as_ref()
                .is_some_and(|path| matches_game_image(path, game));
            tracked.push(Tracked {
                handle,
                report: ProcessExit {
                    pid,
                    image: path,
                    exit_code: None,
                    exception_like: false,
                },
                game: is_game,
            });
        }
        for process in tracked {
            if process.report.exit_code.is_none() {
                process.report.exit_code = exit_code(process.handle.0)?;
                process.report.exception_like = process
                    .report
                    .exit_code
                    .is_some_and(|code| code >= 0x8000_0000);
            }
        }
        Ok(())
    }

    fn stop_suspended_root(process: HANDLE, reason: &str, error: impl std::fmt::Display) -> Error {
        // This handle is the just-created suspended root; it has never executed code.
        match unsafe { TerminateProcess(process, 1) } {
            Ok(()) => {
                unsafe {
                    WaitForSingleObject(process, 5000);
                }
                Error::new(
                    "SUPERVISOR_WINDOWS",
                    format!(
                        "{reason}: {error}; terminated only the newly-created suspended loader"
                    ),
                )
            }
            Err(cleanup) => Error::new(
                "SUPERVISOR_WINDOWS",
                format!("{reason}: {error}; suspended loader termination failed: {cleanup}"),
            ),
        }
    }

    pub(super) fn launch(
        request: &LaunchRequest,
        before_resume: impl FnOnce(&Path) -> Result<()>,
        require_keeper: bool,
        fixture: Option<&FixtureEnvironment>,
    ) -> Result<SessionReport> {
        refuse_elevated(is_elevated()?)?;
        let environment = environment_block(fixture)?;
        let session_start_utc = utc_now()?;
        let boot = boot_evidence()?;
        drift_check(request)?;
        let (game, loader) = executable_paths(request)?;
        let game_lock = lock_executable(&game)?;
        let loader_lock = lock_executable(&loader)?;
        drift_check(request)?;
        reject_ancestors(&request.data_dir)?;
        // Session evidence must not be written into the installation.
        let root = request.game_root.canonicalize()?;
        let mut ancestor = request.data_dir.as_path();
        while !ancestor.exists() {
            ancestor = ancestor
                .parent()
                .ok_or_else(|| Error::new("PATH_ESCAPE", "Invalid data directory"))?;
        }
        if ancestor.canonicalize()?.starts_with(&root) {
            return Err(Error::new(
                "PATH_ESCAPE",
                "Session data directory must be outside the game root",
            ));
        }
        let game = game.canonicalize()?;
        let loader = loader.canonicalize()?;
        let (application, cwd) = child_launch_paths(&root, &loader)?;
        let mut capture = LogCapture::begin(&request.data_dir, &request.logs)?;
        let id = capture
            .session_dir
            .file_name()
            .and_then(|id| id.to_str())
            .ok_or_else(|| Error::new("SESSION_RECORD", "Invalid session ID"))?;
        let job_name = format!("Local\\nosblox-session-{id}");
        let name = wide(Path::new(&job_name))?;
        let job =
            Handle(unsafe { CreateJobObjectW(None, PCWSTR(name.as_ptr())).map_err(api_error)? });
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Err(Error::new(
                "SESSION_RECORD",
                "Session Job already exists; refusing to adopt it",
            ));
        }
        let mut report = SessionReport {
            session_dir: capture.session_dir.clone(), game_root: root, job_name, game_image: game.clone(),
            origin_pid: std::process::id(), origin_created: process_created(unsafe { GetCurrentProcess() })?,
            session_start_utc: Some(session_start_utc), boot: Some(boot), recovery: None,
            status: SessionStatus::Prepared, active_job_processes: Some(0), ownership: OWNERSHIP.into(),
            root_exit: None, game_exits: vec![], observed_processes: vec![], total_job_processes: 0,
            logs: capture.reports.clone(), notes: vec!["Process IDs are discovery hints; membership and exits are bound to OS handles. Short-lived descendants may exit before a handle is obtained.".into()],
            log_sources: capture.sources.clone(), log_baselines: capture.baseline.clone(),
        };
        save_report(&capture, &report, "prepared; no active Job processes")?;
        let run = || -> Result<SessionReport> {
            let startup = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                ..Default::default()
            };
            let mut info = PROCESS_INFORMATION::default();
            // Explicit application, null command line, no shell, no inherited supervisor handles.
            unsafe {
                CreateProcessW(
                    PCWSTR(application.as_ptr()),
                    PWSTR::null(),
                    None,
                    None,
                    false,
                    CREATE_SUSPENDED
                        | CREATE_NEW_PROCESS_GROUP
                        | DETACHED_PROCESS
                        | CREATE_UNICODE_ENVIRONMENT,
                    Some(environment.as_ptr().cast()),
                    PCWSTR(cwd.as_ptr()),
                    &startup,
                    &mut info,
                )
                .map_err(api_error)?;
            }
            let process = Handle(info.hProcess);
            let thread = Handle(info.hThread);
            if let Err(error) = unsafe { AssignProcessToJobObject(job.0, process.0) } {
                return Err(stop_suspended_root(
                    process.0,
                    "Job assignment failed",
                    error,
                ));
            }
            report.status = SessionStatus::Running;
            report.active_job_processes = Some(1);
            report.total_job_processes = 1;
            report.root_exit = Some(ProcessExit {
                pid: info.dwProcessId,
                image: Some(loader.clone()),
                exit_code: None,
                exception_like: false,
            });
            if let Err(error) = save_report(
                &capture,
                &report,
                "loader assigned and suspended; exit pending",
            ) {
                return Err(stop_suspended_root(
                    process.0,
                    "Pre-resume session persistence failed",
                    error,
                ));
            }
            if let Err(error) = before_resume(&capture.session_dir) {
                return Err(stop_suspended_root(
                    process.0,
                    "Session keeper startup failed",
                    error,
                ));
            }
            if require_keeper {
                let ready_check = util::safe_join(&capture.session_dir, "keeper.ready")
                    .and_then(|path| Ok(fs::read(path)?))
                    .and_then(|bytes| {
                        if bytes == report.job_name.as_bytes() {
                            Ok(())
                        } else {
                            Err(Error::new(
                                "SESSION_KEEPER",
                                "Keeper acknowledgement does not match this Job",
                            ))
                        }
                    });
                if let Err(error) = ready_check {
                    return Err(stop_suspended_root(
                        process.0,
                        "Session keeper not acknowledged",
                        error,
                    ));
                }
            }
            if unsafe { ResumeThread(thread.0) } == u32::MAX {
                return Err(stop_suspended_root(
                    process.0,
                    "Loader resume failed",
                    windows::core::Error::from_win32(),
                ));
            }
            drop(thread);
            drop(game_lock);
            drop(loader_lock);
            let mut tracked = vec![Tracked {
                handle: process,
                report: ProcessExit {
                    pid: info.dwProcessId,
                    image: Some(loader),
                    exit_code: None,
                    exception_like: false,
                },
                game: false,
            }];
            let mut last_capture = Instant::now() - Duration::from_secs(1);
            let total;
            loop {
                observe(job.0, &game, &mut tracked, &mut report.notes)?;
                if last_capture.elapsed() >= Duration::from_millis(250) {
                    report.logs = capture.capture()?;
                    let state = accounting(job.0)?;
                    report.active_job_processes = Some(state.ActiveProcesses);
                    report.total_job_processes = state.TotalProcesses;
                    report.root_exit = Some(tracked[0].report.clone());
                    report.game_exits = tracked
                        .iter()
                        .filter(|process| process.game)
                        .map(|process| process.report.clone())
                        .collect();
                    save_report(
                        &capture,
                        &report,
                        "capturing; final exit pending (supervisor may have detached)",
                    )?;
                    last_capture = Instant::now();
                }
                let state = accounting(job.0)?;
                if state.ActiveProcesses == 0 {
                    // Reap observed handles again after the authoritative whole-Job empty state.
                    observe(job.0, &game, &mut tracked, &mut report.notes)?;
                    total = state.TotalProcesses;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let logs = capture.capture()?;
            let game_exits: Vec<_> = tracked
                .iter()
                .filter(|process| process.game)
                .map(|process| process.report.clone())
                .collect();
            if game_exits.is_empty() {
                report.notes.push("Actual game exit status unavailable: no matching game image handle was obtained inside the Job.".into());
            }
            if tracked.len() < total as usize {
                report.notes.push(format!(
                    "{} Job processes were not observed with retained handles",
                    total as usize - tracked.len()
                ));
            }
            report.status = SessionStatus::Finished;
            report.active_job_processes = Some(0);
            report.root_exit = Some(tracked[0].report.clone());
            report.game_exits = game_exits;
            report.observed_processes = tracked.into_iter().map(|process| process.report).collect();
            report.total_job_processes = total;
            report.logs = logs;
            save_report(&capture, &report, "finished; no active Job processes")?;
            Ok(report.clone())
        };
        match run() {
            Ok(report) => Ok(report),
            Err(error) => {
                // No post-resume termination, even if evidence writes/supervision fail.
                if let Ok(logs) = capture.capture() {
                    report.logs = logs;
                }
                report.status = SessionStatus::Failed;
                report.active_job_processes =
                    accounting(job.0).ok().map(|state| state.ActiveProcesses);
                report.notes.push(error.to_string());
                let state = if report.active_job_processes == Some(0) {
                    "failed; no active Job processes"
                } else {
                    "failed/detached; Job activity must be rechecked; running members were not terminated"
                };
                let _ = save_report(&capture, &report, state);
                Err(error)
            }
        }
    }
    #[cfg(test)]
    mod launch_path_tests {
        use super::*;

        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).expect("remove owned launch-path fixture");
            }
        }

        #[test]
        fn canonical_fixture_request_builds_ordinary_application_cwd_and_environment() {
            use std::os::windows::ffi::OsStringExt;
            let fixture =
                Fixture(std::env::temp_dir().join(format!("nosblox-paths-{}", util::unique_id())));
            let root = fixture.0.join("synthetic game");
            let local = fixture.0.join("local");
            let temp = fixture.0.join("temp");
            for dir in [&root, &local, &temp] {
                fs::create_dir_all(dir).unwrap();
            }
            fs::write(root.join("game.exe"), b"synthetic game").unwrap();
            fs::write(root.join("loader.exe"), b"synthetic loader").unwrap();
            let request = LaunchRequest {
                game_root: root.canonicalize().unwrap(),
                game_executable: "game.exe".into(),
                planned_game_sha256: util::sha256(b"synthetic game"),
                loader_relative: "loader.exe".into(),
                loader_sha256: util::sha256(b"synthetic loader"),
                logs: vec![],
                data_dir: fixture.0.join("data"),
            };
            assert!(request.game_root.to_str().unwrap().starts_with(r"\\?\"));
            drift_check(&request).unwrap();
            let (game, loader) = executable_paths(&request).unwrap();
            let game = game.canonicalize().unwrap();
            let loader = loader.canonicalize().unwrap();
            let (application, cwd) = child_launch_paths(&request.game_root, &loader).unwrap();
            let application = PathBuf::from(std::ffi::OsString::from_wide(
                &application[..application.len() - 1],
            ));
            let cwd = PathBuf::from(std::ffi::OsString::from_wide(&cwd[..cwd.len() - 1]));
            assert_eq!(
                application.as_os_str(),
                loader.to_str().unwrap().strip_prefix(r"\\?\").unwrap()
            );
            assert_eq!(
                cwd.as_os_str(),
                request
                    .game_root
                    .to_str()
                    .unwrap()
                    .strip_prefix(r"\\?\")
                    .unwrap()
            );
            assert_eq!(application.canonicalize().unwrap(), loader);
            assert_eq!(cwd.canonicalize().unwrap(), request.game_root);
            let ordinary_game = util::ordinary_child_path(&game).unwrap();
            assert!(matches_game_image(&ordinary_game, &game));
            assert!(matches_game_image(&game, &game));
            assert!(!matches_game_image(&application, &game));

            let fixture_environment = FixtureEnvironment {
                local_app_data: local.canonicalize().unwrap(),
                temp: temp.canonicalize().unwrap(),
            };
            let environment = environment(Some(&fixture_environment)).unwrap();
            for (key, value) in &environment {
                assert!(!value.to_string_lossy().contains(r"\\?\"), "{key:?}");
                if key == "LOCALAPPDATA" {
                    assert_eq!(
                        Path::new(value).canonicalize().unwrap(),
                        fixture_environment.local_app_data
                    );
                }
                if key == "TEMP" || key == "TMP" {
                    assert_eq!(
                        Path::new(value).canonicalize().unwrap(),
                        fixture_environment.temp
                    );
                }
            }
            assert!(
                !request.data_dir.exists(),
                "building launch paths must not create session data or launch a process"
            );
        }
    }

    #[cfg(test)]
    mod recovery_tests {
        use super::*;
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        fn stale() -> (Fixture, PathBuf, PathBuf, PathBuf, BootEvidence) {
            let fixture = Fixture(
                std::env::temp_dir().join(format!("nosblox-recovery-{}", util::unique_id())),
            );
            let root = fixture.0.join("synthetic-game");
            let data = fixture.0.join("data");
            let session = data.join("sessions").join(util::unique_id());
            fs::create_dir_all(&root).unwrap();
            fs::create_dir_all(&session).unwrap();
            let root = root.canonicalize().unwrap();
            let boot = BootEvidence {
                identity: util::sha256(b"fixture boot A"),
                boot_utc: 100,
                source: BOOT_SOURCE.into(),
            };
            let report = SessionReport {
                session_dir: session.clone(),
                game_root: root.clone(),
                job_name: format!(
                    "Local\\nosblox-session-{}",
                    session.file_name().unwrap().to_str().unwrap()
                ),
                game_image: root.join("synthetic.exe"),
                origin_pid: 0,
                origin_created: 0,
                session_start_utc: Some(200),
                boot: Some(boot.clone()),
                recovery: None,
                status: SessionStatus::Running,
                active_job_processes: Some(1),
                ownership: OWNERSHIP.into(),
                root_exit: None,
                game_exits: vec![],
                observed_processes: vec![],
                total_job_processes: 1,
                logs: vec![],
                notes: vec![],
                log_sources: vec![],
                log_baselines: vec![],
            };
            fs::write(
                session.join("session.json"),
                serde_json::to_vec(&report).unwrap(),
            )
            .unwrap();
            (fixture, data, root, session, boot)
        }
        #[test]
        fn no_root_process_requires_confirmation_and_rechecks_before_persisting() {
            let (_fixture, data, root, session, boot) = stale();
            let bytes = fs::read(session.join("session.json")).unwrap();
            let calls = std::cell::Cell::new(0);
            let inventory = |_: &Path| {
                calls.set(calls.get() + 1);
                (vec![], vec![])
            };
            let result =
                recover_using(&data, &root, false, false, Some(boot.clone()), &inventory).unwrap();
            assert_eq!(result[0].state, RecoveryState::ConfirmationRequired);
            assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
            let result = recover_using(&data, &root, true, true, Some(boot), &inventory).unwrap();
            assert_eq!(calls.get(), 2);
            assert_eq!(result[0].state, RecoveryState::Finished);
            let report: SessionReport = util::read_json(&session.join("session.json")).unwrap();
            assert!(matches!(
                report.recovery,
                Some(RecoveryEvidence::ConfirmedClosed { .. })
            ));
            assert_eq!(report.active_job_processes, Some(0));
            assert!(report.root_exit.is_none()); // No invented exit code.
        }
        #[test]
        fn confirmed_call_cannot_use_an_earlier_empty_inventory() {
            let (_fixture, data, root, session, boot) = stale();
            let bytes = fs::read(session.join("session.json")).unwrap();
            recover_using(&data, &root, false, false, Some(boot.clone()), &|_| {
                (vec![], vec![])
            })
            .unwrap();
            let process = RootProcess {
                pid: 123,
                image: root.join("synthetic.exe"),
            };
            let result = recover_using(&data, &root, true, true, Some(boot), &|_| {
                (vec![process.clone()], vec![])
            })
            .unwrap();
            assert_eq!(result[0].state, RecoveryState::RootProcessesRunning);
            assert_eq!(result[0].root_processes, vec![process]);
            assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
        }
        #[test]
        fn inaccessible_inventory_blocks_even_explicit_confirmation() {
            let (_fixture, data, root, session, boot) = stale();
            let bytes = fs::read(session.join("session.json")).unwrap();
            let result = recover_using(&data, &root, true, true, Some(boot), &|_| {
                (vec![], vec!["OpenProcess access denied".into()])
            })
            .unwrap();
            assert_eq!(result[0].state, RecoveryState::InventoryUnavailable);
            assert!(!result[0].inventory_errors.is_empty());
            assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
        }
        #[test]
        fn changed_boot_identity_and_later_time_prove_reboot_without_inventory() {
            let (_fixture, data, root, session, mut boot) = stale();
            boot.identity = util::sha256(b"fixture boot B");
            boot.boot_utc = 300;
            let result = recover_using(&data, &root, false, true, Some(boot), &|_| {
                panic!("reboot proof must not inspect or kill processes")
            })
            .unwrap();
            assert_eq!(result[0].state, RecoveryState::Finished);
            let report: SessionReport = util::read_json(&session.join("session.json")).unwrap();
            assert!(matches!(
                report.recovery,
                Some(RecoveryEvidence::Reboot {
                    session_start_utc: 200,
                    ..
                })
            ));
        }
        #[test]
        fn clock_adjustment_alone_and_backwards_new_boot_are_not_reboot_proof() {
            let (_fixture, _data, _root, session, mut boot) = stale();
            let report: SessionReport = util::read_json(&session.join("session.json")).unwrap();
            boot.boot_utc = 300; // Same identity even with a clock moved forward.
            assert!(!reboot_proven(&report, &boot));
            boot.identity = util::sha256(b"fixture boot B");
            boot.boot_utc = 150; // New startup, clock moved back before session.
            assert!(!reboot_proven(&report, &boot));
            let mut legacy = report.clone();
            legacy.boot = None;
            boot.boot_utc = 300;
            assert!(!reboot_proven(&legacy, &boot));
        }
    }
}
