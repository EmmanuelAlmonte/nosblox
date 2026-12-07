//! Desktop diagnostics (docs/design/diagnostics.md): the `desktop` component's records.
//!
//! - `app.start` / `app.exit`, with the running executable's size, time and SHA-256.
//! - `cli.call`: every CLI run of the bridge, without secret values (stdin payloads as
//!   their byte count only), and `NOSBLOX_DIAG_OP` in the CLI's environment.
//! - `port.action`, `port.status`, `state.discrepancy` and `proc.inventory`.
//! - `ui.*`: the window's own records, admitted by [`diag_ui`] (`ui.` events only,
//!   bounded, secret-looking fields dropped and secret-looking text redacted).
//!
//! Records never carry private keys, join codes, lobby or shutdown tokens, invoices,
//! wallet URIs or message text. Public keys are shortened (`nosblox_diag::key`).
use nosblox_diag::{fields, Level};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static STARTED: OnceLock<Instant> = OnceLock::new();

/// The data folder the CLI uses (and so the same diagnostics folder): the debug-only
/// `NOSBLOX_DATA_DIR` override, else `<local app data>/nosblox`. Needs no CLI binary.
pub(crate) fn data_dir_with(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    crate::bridge::fixture_override(&var, "NOSBLOX_DATA_DIR")
        .or_else(|| {
            crate::social::local_data_root(&var)
                .ok()
                .map(|root| root.join("nosblox"))
        })
        .filter(|dir| dir.is_absolute())
}

/// Starts this process's sink (`desktop.jsonl`) before anything else logs, then writes
/// `app.start` once the executable is hashed (on its own thread: a debug build hashes
/// slowly) and starts the minute's process inventory.
pub(crate) fn start() {
    STARTED.get_or_init(Instant::now);
    let Some(data) = data_dir_with(|name| std::env::var_os(name)) else {
        return;
    };
    let Some(dir) = nosblox_diag::init("desktop", &data) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("nosblox-diag".into())
        .spawn(move || {
            app_start(&data, &dir);
            loop {
                if nosblox_diag::enabled(Level::Debug) {
                    inventory("timer");
                }
                std::thread::sleep(INVENTORY_EVERY);
            }
        });
}

/// How often `proc.inventory` runs (debug level only).
const INVENTORY_EVERY: Duration = Duration::from_secs(60);

fn app_start(data: &Path, dir: &Path) {
    let exe = std::env::current_exe().ok();
    let meta = exe.as_ref().and_then(|exe| std::fs::metadata(exe).ok());
    let hashing = Instant::now();
    let sha = exe.as_deref().and_then(sha256_file);
    nosblox_diag::info(
        "app.start",
        None,
        fields!({
            "version": env!("CARGO_PKG_VERSION"),
            "exe": exe.as_ref().map(|exe| exe.display().to_string()),
            "exe_size": meta.as_ref().map(std::fs::Metadata::len),
            "exe_mtime": meta.as_ref().and_then(|meta| meta.modified().ok()).and_then(unix_ms).map(nosblox_diag::rfc3339_ms),
            "exe_sha256": sha,
            "hash_ms": hashing.elapsed().as_millis() as u64,
            "data_dir": data.display().to_string(),
            "diag_dir": dir.display().to_string(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "debug_build": cfg!(debug_assertions),
            "zap_lab": cfg!(feature = "zap-lab"),
        }),
    );
}

/// `app.exit` with the time since [`start`].
pub(crate) fn exit(code: i32) {
    let ms = STARTED
        .get()
        .map_or(0, |started| started.elapsed().as_millis() as u64);
    nosblox_diag::info("app.exit", None, fields!({"code": code, "ms": ms}));
}

/// `app.lifecycle` (SL1): how the player asked the app to end (`close`, `quit`,
/// `stop-and-quit`), what rule 1 answered and what the app did (`exit`, `hide`,
/// `minimize`, `ask`). Fixed words only.
pub(crate) fn lifecycle(trigger: &str, game: &str, step: &str) {
    nosblox_diag::info(
        "app.lifecycle",
        None,
        fields!({"trigger": trigger, "game": game, "step": step}),
    );
}

fn unix_ms(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

// ---- identifiers ----------------------------------------------------------------

/// An op the window or a caller passes: 1 to 96 of `[A-Za-z0-9._:-]` (the BO2Rust
/// control `trace` alphabet), so it is safe in an environment variable and a log.
pub(crate) fn valid_op(op: &str) -> bool {
    (1..=96).contains(&op.len())
        && op
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// A correlation ID from the window (an invite or session ID): 1 to 64 of
/// `[A-Za-z0-9-]`.
pub(crate) fn valid_corr(corr: &str) -> bool {
    (1..=64).contains(&corr.len()) && corr.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The leading `CODE` of an error (`CODE: message`), else `OTHER`.
pub(crate) fn code_of(error: &str) -> &str {
    match crate::ports::error_code(error) {
        "CLI_FAILED" if !error.starts_with("CLI_FAILED") => "OTHER",
        code => code,
    }
}

// ---- redaction -------------------------------------------------------------------

/// Prefixes of values that are secret wherever they appear: Nostr private keys, their
/// encrypted form, signer URIs, wallet connections and Lightning invoices.
const SECRET_PREFIXES: [&str; 7] = [
    "nsec1",
    "ncryptsec1",
    "bunker://",
    "nostrconnect://",
    "nostr+walletconnect://",
    "lnbc",
    "lntb",
];

/// Free text with secret-looking words replaced: anything starting with a
/// [`SECRET_PREFIXES`] entry becomes `[redacted]`, and a run of 64 or more hex digits
/// becomes `[hex]` (a private key looks like a public key or a hash; public keys reach
/// records only through `nosblox_diag::key` fields). Then clipped by
/// `nosblox_diag::text`.
pub(crate) fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(512));
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let lower = word.to_ascii_lowercase();
        if let Some(at) = SECRET_PREFIXES
            .iter()
            .filter_map(|prefix| lower.find(prefix))
            .min()
        {
            out.push_str(&word[..at]);
            out.push_str("[redacted]");
        } else {
            out.push_str(&shorten_hex(word));
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '<' | '>') {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    nosblox_diag::text(&out)
}

/// Every run of 64 or more hex digits replaced by `[hex]`.
fn shorten_hex(word: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let end = |run: &mut String, out: &mut String| {
        if run.len() >= 64 {
            out.push_str("[hex]");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in word.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
        } else {
            end(&mut run, &mut out);
            out.push(c);
        }
    }
    end(&mut run, &mut out);
    out
}

// ---- cli.call --------------------------------------------------------------------

/// Flags whose value is never logged (none of today's desktop calls passes one; the
/// list keeps a future one out of the files).
const SECRET_FLAGS: [&str; 9] = [
    "--secret",
    "--nsec",
    "--password",
    "--code",
    "--join-code",
    "--token",
    "--invoice",
    "--uri",
    "--bunker",
];

/// The arguments a `cli.call` record shows: secret flags keep their name only, every
/// other value passes through [`redact`].
pub(crate) fn cli_args(args: &[OsString]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut hide_next = false;
    for arg in args {
        let arg = arg.to_string_lossy();
        if hide_next {
            out.push("[redacted]".into());
            hide_next = false;
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, _)) if flag.starts_with("--") => (flag, true),
            _ => (arg.as_ref(), false),
        };
        if SECRET_FLAGS
            .iter()
            .any(|secret| flag.eq_ignore_ascii_case(secret))
        {
            if inline {
                out.push(format!("{flag}=[redacted]"));
            } else {
                out.push(flag.to_owned());
                hide_next = true;
            }
            continue;
        }
        out.push(redact(&arg));
    }
    out
}

/// Subcommands the window polls; a successful run of one is a debug record.
const POLLED: [&str; 6] = [
    "port-status",
    "port-ingame",
    "port-invite",
    "catalog",
    "status",
    "components",
];
/// Answers of a polled command that are an expected state, not a failure: no lobby
/// runs, or its window plays in a friend's lobby. Debug records too.
const EXPECTED: [&str; 2] = ["SESSION_NOT_RUNNING", "LOBBY_AWAY"];

/// One `cli.call` record. `stdin` is the payload's byte count; a run that carried one
/// keeps only the error code of its stderr (the payload may hold a join code).
pub(crate) fn cli_call(
    args: &[String],
    stdin: Option<usize>,
    exit: Option<i32>,
    result: &Result<String, String>,
    elapsed: Duration,
    op: &str,
) {
    let cmd = args.first().map(String::as_str).unwrap_or_default();
    let level = match result {
        Err(error) if POLLED.contains(&cmd) && EXPECTED.contains(&code_of(error)) => Level::Debug,
        Err(_) => Level::Warn,
        Ok(_) if POLLED.contains(&cmd) => Level::Debug,
        Ok(_) => Level::Info,
    };
    if !nosblox_diag::enabled(level) {
        return;
    }
    let (code, stderr_head) = match result {
        Ok(_) => (None, None),
        Err(error) => {
            let code = code_of(error).to_owned();
            let head = if stdin.is_some() {
                code.clone()
            } else {
                redact(error.lines().next().unwrap_or_default())
            };
            (Some(code), Some(head))
        }
    };
    nosblox_diag::record(
        level,
        "cli.call",
        None,
        Some(op),
        fields!({
            "cmd": cmd,
            "args": args,
            "stdin_bytes": stdin,
            "exit": exit,
            "ok": result.is_ok(),
            "code": code,
            "ms": elapsed.as_millis() as u64,
            "stderr_head": stderr_head,
        }),
    );
}

/// Runs `future` with the window action's op in nosblox-social's diagnostics context,
/// so the social records it causes (signal.send, invite.*, relay.*) carry the same op.
pub(crate) async fn scoped<F: std::future::Future>(op: Option<&str>, future: F) -> F::Output {
    match op.filter(|op| valid_op(op)) {
        Some(op) => nosblox_social::diag::with_op(op, future).await,
        None => future.await,
    }
}

// ---- port actions and status ----------------------------------------------------

/// `port.action`: one window action (play, stop, test, join, switch-home, …) or a
/// step the backend took for it (details-sent, accept, …), with its result code.
pub(crate) fn port_action(
    action: &str,
    corr: Option<&str>,
    op: Option<&str>,
    result: &Result<String, String>,
    elapsed: Option<Duration>,
) {
    let (level, outcome) = match result {
        Ok(_) => (Level::Info, "ok".to_owned()),
        Err(error) => (Level::Warn, code_of(error).to_owned()),
    };
    nosblox_diag::record(
        level,
        "port.action",
        corr.filter(|corr| valid_corr(corr)),
        op.filter(|op| valid_op(op)),
        fields!({
            "action": action,
            "result": outcome,
            "ms": elapsed.map(|elapsed| elapsed.as_millis() as u64),
        }),
    );
    if nosblox_diag::enabled(Level::Debug) {
        let _ = std::thread::Builder::new()
            .name("nosblox-diag-inventory".into())
            .spawn(|| {
                inventory("after-action");
            });
    }
}

/// What `port-status` said, as the desktop shows it (no join code, no token).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortSeen {
    pub running: bool,
    pub session: Option<String>,
    pub kind: Option<String>,
    pub address: Option<String>,
    /// `session.connection.state`: own, remote or menu.
    pub window: Option<String>,
    pub join: Option<String>,
    pub rev: Option<String>,
}

struct Seen {
    port: PortSeen,
    at: Instant,
}
static LAST_PORT: Mutex<Option<Seen>> = Mutex::new(None);
/// The window's last reported port state: (running, window, session, when).
static UI_PORT: Mutex<Option<(PortUi, Instant)>> = Mutex::new(None);
/// The last discrepancy written, so a lasting one is not repeated every poll.
static LAST_DISCREPANCY: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// What the window says it shows for the BO2Rust session (`ui.state` fields
/// `port_running`, `port_window`, `port_session`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortUi {
    pub running: bool,
    pub window: Option<String>,
    pub session: Option<String>,
}

/// How long the backend must have known a state before the window disagreeing with it
/// counts as a discrepancy (the window re-reads port-status on its own schedule).
const UI_GRACE: Duration = Duration::from_secs(3);
/// One record per distinct discrepancy per this period.
const DISCREPANCY_REPEAT: Duration = Duration::from_secs(60);

/// Records `port.status` (debug) when port-status changed since the last look.
pub(crate) fn port_seen(mut seen: PortSeen) {
    let mut last = LAST_PORT.lock().unwrap_or_else(PoisonError::into_inner);
    // Session-only watcher reads carry no runtime readiness fields.
    if seen.rev.is_none() {
        seen.rev = last
            .as_ref()
            .filter(|last| last.port.session == seen.session)
            .and_then(|last| last.port.rev.clone());
    }
    let changed = last.as_ref().is_none_or(|last| last.port != seen);
    if changed {
        nosblox_diag::debug(
            "port.status",
            seen.session.as_deref(),
            fields!({
                "running": seen.running,
                "session": seen.session,
                "kind": seen.kind,
                "address": seen.address,
                "window": seen.window,
                "join": seen.join,
                "rev": seen.rev,
                "previous": last.as_ref().map(|last| last.port.running),
            }),
        );
        *last = Some(Seen {
            port: seen,
            at: Instant::now(),
        });
    }
}

/// The last port-status look's session ID and whether it ran.
pub(crate) fn last_port() -> Option<PortSeen> {
    LAST_PORT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|seen| seen.port.clone())
}

/// Where the window and port-status disagree, as a short reason; None when they agree.
pub(crate) fn ui_disagrees(ui: &PortUi, port: &PortSeen) -> Option<&'static str> {
    if ui.running != port.running {
        return Some(if ui.running {
            "window shows a running session, port-status none"
        } else {
            "window shows no session, port-status a running one"
        });
    }
    if !port.running {
        return None;
    }
    if ui.session.is_some() && port.session.is_some() && ui.session != port.session {
        return Some("window shows another session than port-status");
    }
    if ui.window.is_some() && port.window.is_some() && ui.window != port.window {
        return Some("window shows another lobby (own/remote/menu) than port-status");
    }
    None
}

/// A `ui.state` with port fields: kept, and compared with the last port-status look
/// once that look is older than [`UI_GRACE`].
fn ui_port_state(ui: PortUi, op: Option<&str>) {
    let now = Instant::now();
    *UI_PORT.lock().unwrap_or_else(PoisonError::into_inner) = Some((ui.clone(), now));
    let last = LAST_PORT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(seen) = last.as_ref() else {
        return;
    };
    if now.duration_since(seen.at) < UI_GRACE {
        return;
    }
    if let Some(reason) = ui_disagrees(&ui, &seen.port) {
        let port = seen.port.clone();
        let age = now.duration_since(seen.at);
        drop(last);
        if found_discrepancy(reason) {
            nosblox_diag::record(
                Level::Warn,
                "state.discrepancy",
                port.session.as_deref(),
                op,
                fields!({
                    "reason": reason,
                    "sources": ["ui", "port-status"],
                    "ui": {"running": ui.running, "window": ui.window, "session": ui.session},
                    "port_status": {"running": port.running, "window": port.window, "session": port.session},
                    "port_status_age_ms": age.as_millis() as u64,
                }),
            );
        }
    }
}

/// Every `state.discrepancy` this file finds goes through here: SL4 rule 3 counts it
/// for the test that runs (before the level gate and [`discrepancy_due`]'s repeat
/// limit, so a record another test wrote first still counts), then the repeat limit.
fn found_discrepancy(reason: &str) -> bool {
    #[cfg(test)]
    discrepancies::found(reason);
    discrepancy_due(reason)
}

/// SL4 rule 3: the discrepancies found on this thread, for [`DiscrepancyGuard`]. A
/// `#[tokio::test]` runs its future on its own thread, and the desktop finds
/// discrepancies on that future (a switch's check, a window record), never inside a
/// blocking task, so a thread-local list belongs to one test.
#[cfg(test)]
pub(crate) mod discrepancies {
    use std::cell::RefCell;
    thread_local! {
        static FOUND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    pub(crate) fn found(reason: &str) {
        FOUND.with(|found| found.borrow_mut().push(reason.to_owned()));
    }
    fn seen() -> Vec<String> {
        FOUND.with(|found| found.borrow().clone())
    }
    /// Fails the test it lives in when a `state.discrepancy` was found on its thread
    /// while it lived. Hold it for the whole test: `let _guard = DiscrepancyGuard::new();`.
    pub(crate) struct DiscrepancyGuard(usize);
    impl DiscrepancyGuard {
        pub(crate) fn new() -> Self {
            Self(seen().len())
        }
        /// The discrepancies found since [`Self::new`].
        pub(crate) fn found(&self) -> Vec<String> {
            seen().split_off(self.0)
        }
        /// Ends the guard without the check (its own positive control only).
        pub(crate) fn disarm(mut self) -> Vec<String> {
            let found = self.found();
            self.0 = usize::MAX;
            found
        }
    }
    impl Drop for DiscrepancyGuard {
        fn drop(&mut self) {
            if self.0 == usize::MAX || std::thread::panicking() {
                return;
            }
            let found = self.found();
            assert!(
                found.is_empty(),
                "state.discrepancy during this test (SL4 rule 3): {found:?}"
            );
        }
    }
}

/// Whether a `state.discrepancy` (warn) for `reason` is due: at most once per reason
/// and [`DISCREPANCY_REPEAT`], so a lasting one is not repeated every poll.
pub(crate) fn discrepancy_due(reason: &str) -> bool {
    let now = Instant::now();
    let mut last = LAST_DISCREPANCY
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if last
        .as_ref()
        .is_some_and(|(seen, at)| seen == reason && now.duration_since(*at) < DISCREPANCY_REPEAT)
    {
        return false;
    }
    *last = Some((reason.to_owned(), now));
    true
}

/// The running game processes (`t6-*`), compared before and after a lobby switch.
/// Empty (and nothing listed) while warnings are not logged.
pub(crate) fn game_pids() -> Vec<u32> {
    if !nosblox_diag::enabled(Level::Warn) {
        return vec![];
    }
    processes()
        .into_iter()
        .filter(|proc| proc.name.starts_with("t6-"))
        .map(|proc| proc.pid)
        .collect()
}

/// After a switch that should keep the window: the session must be the same and every
/// game process that ran before still run.
pub(crate) fn check_switch(
    op_name: &str,
    corr: Option<&str>,
    op: Option<&str>,
    before: (Option<&str>, &[u32]),
    after: (Option<&str>, &[u32]),
) {
    let (session_before, pids_before) = before;
    let (session_after, pids_after) = after;
    let ended: Vec<u32> = pids_before
        .iter()
        .copied()
        .filter(|pid| !pids_after.contains(pid))
        .collect();
    let changed = "session changed during a lobby switch";
    if session_before.is_some()
        && session_after.is_some()
        && session_before != session_after
        && found_discrepancy(changed)
    {
        nosblox_diag::record(
            Level::Warn,
            "state.discrepancy",
            corr,
            op,
            fields!({"reason": changed, "switch": op_name, "session_before": session_before, "session_after": session_after}),
        );
    }
    let gone = "a game process ended during a lobby switch that should keep it";
    if !ended.is_empty() && found_discrepancy(gone) {
        nosblox_diag::record(
            Level::Warn,
            "state.discrepancy",
            corr,
            op,
            fields!({"reason": gone, "switch": op_name, "pids_before": pids_before, "pids_after": pids_after, "ended": ended}),
        );
    }
}

// ---- process inventory -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proc {
    pub pid: u32,
    /// The file name without `.exe`, lower case.
    pub name: String,
    pub exe: String,
    /// Process start, Unix ms, when known.
    pub started: Option<u64>,
}

/// The processes `proc.inventory` lists: BO2Rust's `t6-*`, the CLI and the desktop.
pub(crate) fn tracked(exe: &str) -> Option<String> {
    let file = exe
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(exe)
        .to_ascii_lowercase();
    let name = file.strip_suffix(".exe").unwrap_or(&file).to_owned();
    (name.starts_with("t6-") || name == "nosblox" || name == "nosblox-desktop").then_some(name)
}

/// One `proc.inventory` record (debug).
pub(crate) fn inventory(reason: &str) {
    if !nosblox_diag::enabled(Level::Debug) {
        return;
    }
    let procs = processes();
    let list: Vec<_> = procs
        .iter()
        .map(|proc| {
            fields!({
                "pid": proc.pid,
                "name": proc.name,
                "exe": proc.exe,
                "started": proc.started.map(nosblox_diag::rfc3339_ms),
            })
        })
        .collect();
    nosblox_diag::debug(
        "proc.inventory",
        None,
        fields!({"reason": reason, "count": procs.len(), "procs": list}),
    );
}

/// The tracked processes now running (empty when they cannot be listed).
pub(crate) fn processes() -> Vec<Proc> {
    let mut procs = list_processes();
    procs.sort_by_key(|proc| proc.pid);
    procs
}

#[cfg(windows)]
fn list_processes() -> Vec<Proc> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    #[link(name = "kernel32")]
    extern "system" {
        fn K32EnumProcesses(pids: *mut u32, bytes: u32, needed: *mut u32) -> i32;
    }
    let mut pids = vec![0u32; 4096];
    let mut needed = 0u32;
    // SAFETY: the buffer is `pids.len() * 4` bytes and lives through the call.
    let ok = unsafe {
        K32EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return vec![];
    }
    pids.truncate(needed as usize / std::mem::size_of::<u32>());
    let mut out = vec![];
    for pid in pids.into_iter().filter(|pid| *pid != 0) {
        // SAFETY: OpenProcess has no memory preconditions; a null handle is checked.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            continue;
        }
        let mut buffer = vec![0u16; 1024];
        let mut size = buffer.len() as u32;
        // SAFETY: `size` holds the buffer's length in UTF-16 units.
        let named =
            unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
        let exe = (named != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]));
        let started = exe.as_ref().and_then(|_| {
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            // SAFETY: four valid FILETIME out-pointers.
            let ok = unsafe {
                GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)
            };
            (ok != 0).then(|| {
                let ticks =
                    (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
                ticks.saturating_sub(116_444_736_000_000_000) / 10_000
            })
        });
        // SAFETY: the handle came from OpenProcess and is closed once.
        unsafe { CloseHandle(handle) };
        if let Some(exe) = exe {
            if let Some(name) = tracked(&exe) {
                out.push(Proc {
                    pid,
                    name,
                    exe,
                    started,
                });
            }
        }
    }
    out
}

#[cfg(unix)]
fn list_processes() -> Vec<Proc> {
    use std::process::{Command, Stdio};
    let output = Command::new("/bin/ps")
        .env_clear()
        .env("LC_ALL", "C")
        .args(["-axww", "-o", "pid=,etime=,comm="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(output) if output.status.success() => parse_ps(
            &String::from_utf8_lossy(&output.stdout),
            unix_ms(SystemTime::now()).unwrap_or(0),
        ),
        _ => vec![],
    }
}

#[cfg(not(any(windows, unix)))]
fn list_processes() -> Vec<Proc> {
    vec![]
}

/// `ps -o pid=,etime=,comm=` lines: pid, the time since the process started
/// (`[[dd-]hh:]mm:ss`), then the executable. The start is `now_ms` minus that, so it is
/// UTC on every machine (to the second), unlike `lstart`, which is local time.
#[cfg(any(unix, test))]
pub(crate) fn parse_ps(text: &str, now_ms: u64) -> Vec<Proc> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse().ok()?;
            let elapsed = words.next().and_then(etime_secs);
            let exe = words.collect::<Vec<_>>().join(" ");
            let name = tracked(&exe)?;
            Some(Proc {
                pid,
                name,
                exe,
                started: elapsed.and_then(|secs| now_ms.checked_sub(secs * 1000)),
            })
        })
        .collect()
}

/// `ps` elapsed time `[[dd-]hh:]mm:ss` in seconds.
#[cfg(any(unix, test))]
fn etime_secs(text: &str) -> Option<u64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, text),
    };
    let parts: Vec<u64> = clock
        .split(':')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let (h, m, s) = match parts[..] {
        [m, s] => (0, m, s),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    Some(((days * 24 + h) * 60 + m) * 60 + s)
}

// ---- ui.* from the window --------------------------------------------------------

/// The window's events; anything else is refused.
const UI_EVENTS: [&str; 5] = ["ui.nav", "ui.action", "ui.toast", "ui.state", "ui.error"];
/// Records per `diag_ui` call, fields per record and characters per key.
const MAX_UI_RECORDS: usize = 64;
const MAX_UI_FIELDS: usize = 24;
const MAX_UI_KEY: usize = 32;
/// Field names that never reach a file, whatever their value.
const SECRET_KEYS: [&str; 12] = [
    "secret",
    "nsec",
    "password",
    "passphrase",
    "token",
    "invoice",
    "preimage",
    "mnemonic",
    "seed",
    "bunker",
    "ncryptsec",
    "private",
];

/// One admitted window record: event, level, op, corr and its other fields.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct UiRecord {
    pub event: String,
    pub level: Level,
    pub op: Option<String>,
    pub corr: Option<String>,
    pub fields: BTreeMap<String, String>,
}

/// Admits one window record (a flat map of strings): `ev` must be a `ui.` event of
/// [`UI_EVENTS`]; `lvl` one of the levels (else the event's default); `op` and `corr`
/// well formed or dropped; other keys lower-case `[a-z0-9_]`, never a [`SECRET_KEYS`]
/// word; `code` only as an error code; every value through [`redact`].
pub(crate) fn admit_ui(mut record: BTreeMap<String, String>) -> Option<UiRecord> {
    let event = record.remove("ev")?;
    if !UI_EVENTS.contains(&event.as_str()) {
        return None;
    }
    let default = match event.as_str() {
        "ui.error" => Level::Error,
        "ui.state" => Level::Debug,
        _ => Level::Info,
    };
    let level = record
        .remove("lvl")
        .and_then(|lvl| Level::parse(&lvl).flatten())
        .unwrap_or(default);
    let op = record.remove("op").filter(|op| valid_op(op));
    let corr = record.remove("corr").filter(|corr| valid_corr(corr));
    let fields = record
        .into_iter()
        .filter(|(key, _)| {
            (1..=MAX_UI_KEY).contains(&key.len())
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                && !SECRET_KEYS.iter().any(|secret| key.contains(secret))
                && ![
                    "ts", "host", "comp", "pid", "seq", "lvl", "ev", "corr", "op",
                ]
                .contains(&key.as_str())
        })
        .filter(|(key, value)| key != "code" || code_of(&format!("{value}:")) == value)
        .take(MAX_UI_FIELDS)
        .map(|(key, value)| (key, redact(&value)))
        .collect();
    Some(UiRecord {
        event,
        level,
        op,
        corr,
        fields,
    })
}

/// Writes the window's records into `desktop.jsonl` (docs/design/diagnostics.md 4.8).
/// Returns how many were admitted. A `ui.state` with port fields is also compared
/// with port-status (`state.discrepancy`).
pub(crate) fn ui_records(records: Vec<BTreeMap<String, String>>) -> usize {
    let mut admitted = 0;
    for record in records.into_iter().take(MAX_UI_RECORDS) {
        let Some(record) = admit_ui(record) else {
            continue;
        };
        admitted += 1;
        if record.event == "ui.state" {
            if let Some(running) = record.fields.get("port_running") {
                ui_port_state(
                    PortUi {
                        running: running == "true",
                        window: record.fields.get("port_window").cloned(),
                        session: record.fields.get("port_session").cloned(),
                    },
                    record.op.as_deref(),
                );
            }
        }
        nosblox_diag::record(
            record.level,
            &record.event,
            record.corr.as_deref(),
            record.op.as_deref(),
            fields!(record.fields),
        );
    }
    admitted
}

/// `diag_ui`: the window's batched `ui.*` records (at most 64 a call). Never fails the
/// window: a refused record is dropped.
#[tauri::command]
pub(crate) fn diag_ui(records: Vec<BTreeMap<String, String>>) -> usize {
    ui_records(records)
}

// ---- SHA-256 ---------------------------------------------------------------------

/// The lower-case hex SHA-256 of a file, or None when it cannot be read. FIPS 180-4,
/// written out here because the desktop crate keeps its direct dependencies to the
/// list of ADR 0007.
pub(crate) fn sha256_file(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hasher.hex())
}

pub(crate) struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    length: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    pub(crate) fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0; 64],
            filled: 0,
            length: 0,
        }
    }
    pub(crate) fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let take = (64 - self.filled).min(data.len());
            self.block[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == 64 {
                let block = self.block;
                self.compress(&block);
                self.filled = 0;
            }
        }
    }
    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (state, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *state = state.wrapping_add(value);
        }
    }
    pub(crate) fn hex(mut self) -> String {
        let bits = self.length.wrapping_mul(8);
        self.update(&[0x80]);
        while self.filled != 56 {
            self.update(&[0]);
        }
        let block = {
            let mut block = self.block;
            block[56..].copy_from_slice(&bits.to_be_bytes());
            block
        };
        self.compress(&block);
        self.state
            .iter()
            .map(|word| format!("{word:08x}"))
            .collect()
    }
}

#[cfg(test)]
#[path = "diag_tests.rs"]
mod tests;
