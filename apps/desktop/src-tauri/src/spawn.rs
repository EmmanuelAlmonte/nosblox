//! Child-process transport for the first-party CLI.
//!
//! Windows: `CreateProcessW` with an explicit application name and a
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, so the child inherits exactly its own
//! stdin (NUL, or the read end of a pipe carrying the one bounded payload),
//! stdout and stderr pipe ends and no other inheritable handle of the
//! Tauri/WebView2 process. Elsewhere: `std::process::Command`.
//! Tests exercise the same spawn path that ships; there is no test-only spawn.
use std::ffi::{OsStr, OsString};

/// Fixture overrides the CLI would otherwise read from its environment. The bridge
/// passes the first two only as explicit CLI flags (debug builds); the Downloads
/// override has no flag and never reaches the CLI from the desktop app.
pub(crate) const STRIPPED_ENV: [&str; 3] = [
    "NOSBLOX_STEAM_ROOT",
    "NOSBLOX_DATA_DIR",
    "NOSBLOX_DOWNLOADS_DIR",
];

/// CreateProcessW's documented command-line limit, in UTF-16 units including NUL.
#[cfg(any(windows, test))]
const MAX_COMMAND_LINE: usize = 32_767;

/// Upper bound for the one stdin payload the bridge may send (`launch --join-stdin`,
/// ports-m4.md SD9). Every other run gets the NUL device as stdin.
pub(crate) const MAX_STDIN_BYTES: usize = 4096;

/// Checks a stdin payload before anything starts. The refusal never quotes it.
pub(crate) fn admit_input(input: Option<&[u8]>) -> Result<(), String> {
    match input {
        Some(bytes) if bytes.len() > MAX_STDIN_BYTES => {
            Err("CLI_INPUT: the request for the CLI is larger than 4 KiB".into())
        }
        _ => Ok(()),
    }
}

/// Writes the payload on its own thread, then closes the pipe so the child sees EOF.
/// A child that exits without reading breaks the pipe, which ends the thread; the
/// child's own exit code reports that.
fn feed(mut pipe: impl std::io::Write + Send + 'static, input: Vec<u8>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("nosblox-cli-stdin".into())
        .spawn(move || {
            let _ = pipe.write_all(&input).and_then(|()| pipe.flush());
            drop(pipe);
        })
        .map(drop)
        .map_err(|e| format!("CLI_INPUT: {e}"))
}

pub(crate) struct Captured {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Upper bound for one CLI run. On timeout the CLI is stopped and the run fails with
/// CLI_TIMEOUT. `kill_tree` starts the CLI inside a Job Object so a timeout also ends
/// the processes it started, such as a cargo build. On Unix the CLI leads its own
/// process group, ended on timeout; the tools it runs in groups of their own stop at
/// the CLI's shorter limits. Never set it for `launch`: its session keeper must
/// outlive the CLI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bound {
    pub timeout: std::time::Duration,
    pub kill_tree: bool,
}

/// After a bounded CLI exits, how long its output pipes may stay open. A process the
/// CLI started that kept them open must not hold the bridge forever.
const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Plain refusal for a run that hit its bound.
pub(crate) fn timeout_message(timeout: std::time::Duration) -> String {
    let seconds = timeout.as_secs();
    let span = if seconds >= 120 {
        format!("{} minutes", seconds / 60)
    } else {
        format!("{seconds} seconds")
    };
    format!("CLI_TIMEOUT: this step took longer than {span}, so nosblox stopped it")
}

/// Unbounded run; the bridge passes `None` for every SkyCraft command.
#[cfg(all(test, windows))]
pub(crate) fn run_captured(
    program: &std::path::Path,
    args: &[OsString],
) -> Result<Captured, String> {
    run_with_input(program, args, None, None, None)
}

type Drained = std::sync::mpsc::Receiver<Result<Vec<u8>, String>>;

/// Reads one pipe to its end on its own thread, so the caller can wait with a bound.
fn drain(name: &str, mut pipe: impl std::io::Read + Send + 'static) -> Result<Drained, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut bytes = Vec::new();
            // std maps the pipe's ERROR_BROKEN_PIPE (writer closed) to end of file.
            let result = pipe
                .read_to_end(&mut bytes)
                .map(|_| bytes)
                .map_err(|e| format!("CLI_OUTPUT: {e}"));
            let _ = sender.send(result);
        })
        .map_err(|e| format!("CLI_OUTPUT: {e}"))?;
    Ok(receiver)
}

/// One pipe's bytes once the CLI has exited. A bounded run waits at most OUTPUT_GRACE.
fn collect(reader: Drained, bounded: bool) -> Result<Vec<u8>, String> {
    let open = || {
        "CLI_OUTPUT: the CLI exited, but a process it started still holds its output open"
            .to_string()
    };
    if bounded {
        reader.recv_timeout(OUTPUT_GRACE).map_err(|_| open())?
    } else {
        reader.recv().map_err(|_| open())?
    }
}

/// The diagnostics operation of one CLI run (docs/design/diagnostics.md section 3). The
/// bridge sets it per run; a value inherited by the desktop is never passed on. The
/// other diagnostics settings (`NOSBLOX_DIAG`, `NOSBLOX_DIAG_DIR`, `NOSBLOX_DIAG_HOST`)
/// pass through unchanged, so the CLI logs at the same level, into the same folder,
/// under the same machine label as the desktop.
pub(crate) const DIAG_OP_ENV: &str = "NOSBLOX_DIAG_OP";

/// Windows environment names are case-insensitive, so `nosblox_data_dir` is stripped too.
pub(crate) fn is_stripped(key: &OsStr) -> bool {
    STRIPPED_ENV
        .iter()
        .chain(Some(&DIAG_OP_ENV))
        .any(|name| key.eq_ignore_ascii_case(name))
}

/// The child's environment: the host's own environment minus the fixture overrides
/// and any inherited diagnostics operation.
pub(crate) fn child_environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.into_iter()
        .filter(|(key, _)| !is_stripped(key))
        .collect()
}

/// [`child_environment`] plus this run's `NOSBLOX_DIAG_OP` when the bridge gives one.
pub(crate) fn cli_environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    op: Option<&str>,
) -> Vec<(OsString, OsString)> {
    let mut environment = child_environment(vars);
    if let Some(op) = op.filter(|op| crate::diag::valid_op(op)) {
        environment.push((DIAG_OP_ENV.into(), op.into()));
    }
    environment
}

#[cfg(any(windows, test))]
const QUOTE: u16 = b'"' as u16;
#[cfg(any(windows, test))]
const BACKSLASH: u16 = b'\\' as u16;

/// Appends one argument quoted for the parsing rules shared by
/// `CommandLineToArgvW` and the MSVC/Rust runtimes: always wrap in quotes,
/// emit `2n+1` backslashes for `n` backslashes before a literal quote, and
/// `2n` for `n` trailing backslashes before the closing quote. Backslashes
/// elsewhere are literal. Empty arguments become `""`.
#[cfg(any(windows, test))]
pub(crate) fn quote_arg(arg: &[u16], out: &mut Vec<u16>) -> Result<(), String> {
    if arg.contains(&0) {
        return Err("CLI_ARGUMENT: arguments cannot contain NUL".into());
    }
    out.push(QUOTE);
    let mut backslashes = 0;
    for &unit in arg {
        if unit == BACKSLASH {
            backslashes += 1;
            continue;
        }
        let escaped = if unit == QUOTE {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        out.extend(std::iter::repeat_n(BACKSLASH, escaped));
        backslashes = 0;
        out.push(unit);
    }
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2));
    out.push(QUOTE);
    Ok(())
}

/// NUL-terminated command line: the program in quotes (argv[0] is read up to the
/// next quote, with no backslash escapes), then each quoted argument.
#[cfg(any(windows, test))]
pub(crate) fn command_line(program: &[u16], args: &[Vec<u16>]) -> Result<Vec<u16>, String> {
    if program.is_empty() || program.contains(&0) || program.contains(&QUOTE) {
        return Err("CLI_BINARY: the CLI path cannot be empty or contain quotes or NUL".into());
    }
    let mut line = Vec::with_capacity(program.len() + 3);
    line.push(QUOTE);
    line.extend_from_slice(program);
    line.push(QUOTE);
    for arg in args {
        line.push(b' ' as u16);
        quote_arg(arg, &mut line)?;
    }
    line.push(0);
    if line.len() > MAX_COMMAND_LINE {
        return Err("CLI_ARGUMENT: command line exceeds the Windows limit".into());
    }
    Ok(line)
}

/// Double-NUL-terminated `CREATE_UNICODE_ENVIRONMENT` block, sorted
/// case-insensitively as Windows expects. Hidden `=C:`-style entries keep their
/// leading `=`; any other `=` in a name, or NUL anywhere, is refused.
#[cfg(any(windows, test))]
pub(crate) fn environment_block(vars: Vec<(Vec<u16>, Vec<u16>)>) -> Result<Vec<u16>, String> {
    const EQUALS: u16 = b'=' as u16;
    for (key, value) in &vars {
        if key.is_empty() || key[1..].contains(&EQUALS) || key.contains(&0) || value.contains(&0) {
            return Err("CLI_ENVIRONMENT: invalid environment entry".into());
        }
    }
    let mut vars = vars;
    vars.sort_by_cached_key(|(key, _)| {
        key.iter()
            .map(|&unit| match u8::try_from(unit) {
                Ok(byte) => u16::from(byte.to_ascii_uppercase()),
                Err(_) => unit,
            })
            .collect::<Vec<u16>>()
    });
    let mut block = Vec::new();
    for (key, value) in vars {
        block.extend(key);
        block.push(EQUALS);
        block.extend(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

#[cfg(not(windows))]
pub(crate) fn run_with_input(
    program: &std::path::Path,
    args: &[OsString],
    bound: Option<Bound>,
    input: Option<&[u8]>,
    op: Option<&str>,
) -> Result<Captured, String> {
    use std::process::{Command, Stdio};
    admit_input(input)?;
    let kill_tree = bound.is_some_and(|bound| bound.kill_tree);
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(cli_environment(std::env::vars_os(), op))
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Unix stand-in for the Job Object: a `kill_tree` run leads its own process
    // group, ended as a whole on timeout. The tools the CLI starts in groups of their
    // own (git, cargo, t6-prepare) are outside that group: the CLI's own limits end
    // them, but a CLI killed here leaves a running one behind (docs/design/macos.md,
    // "Open review findings").
    #[cfg(unix)]
    if kill_tree {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("CLI_START: {}: {e}", program.display()))?;
    if let (Some(input), Some(pipe)) = (input, child.stdin.take()) {
        feed(pipe, input.to_vec())?;
    }
    let stdout = drain(
        "nosblox-cli-stdout",
        child.stdout.take().expect("piped stdout"),
    )?;
    let stderr = drain(
        "nosblox-cli-stderr",
        child.stderr.take().expect("piped stderr"),
    )?;
    let status = match bound {
        None => child.wait().map_err(|e| format!("CLI_WAIT: {e}"))?,
        Some(bound) => {
            let start = std::time::Instant::now();
            loop {
                if let Some(status) = child.try_wait().map_err(|e| format!("CLI_WAIT: {e}"))? {
                    break status;
                }
                if start.elapsed() >= bound.timeout {
                    #[cfg(unix)]
                    if kill_tree {
                        extern "C" {
                            fn kill(pid: i32, signal: i32) -> i32;
                        }
                        // SAFETY: kill has no memory preconditions. The child leads its
                        // own group and is not yet reaped, so the group id is still its.
                        unsafe { kill(-(child.id() as i32), 9) };
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(timeout_message(bound.timeout));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    };
    Ok(Captured {
        code: status.code(),
        stdout: collect(stdout, bound.is_some())?,
        stderr: collect(stderr, bound.is_some())?,
    })
}

#[cfg(windows)]
pub(crate) use windows_transport::run_with_input;

#[cfg(windows)]
mod windows_transport {
    use super::{
        admit_input, cli_environment, collect, command_line, drain, environment_block, feed,
        timeout_message, Bound, Captured,
    };
    use std::{
        ffi::OsString,
        fs::File,
        io,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::Path,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{
            SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            },
            Pipes::CreatePipe,
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
                InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
                UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
                CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
                STARTUPINFOW,
            },
        },
    };

    fn os_error(code: &str, what: &str) -> String {
        format!("{code}: {what}: {}", io::Error::last_os_error())
    }

    /// A one-entry attribute list naming exactly the handles the child may inherit.
    /// The list stores a pointer to `handles`, so both live and die together.
    /// `handles` is a raw pointer from `Box::into_raw`, not a `Box`: moving a `Box`
    /// retags it, which could invalidate the pointer held inside the list.
    struct HandleList {
        buffer: Vec<usize>,
        handles: *mut [HANDLE; 3],
    }
    impl HandleList {
        fn new(handles: [HANDLE; 3]) -> Result<Self, String> {
            let mut size = 0;
            // Sizing call: fails with ERROR_INSUFFICIENT_BUFFER and reports the size.
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
            if size == 0 {
                return Err(os_error("CLI_START", "attribute list size"));
            }
            let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
            if unsafe {
                InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), 1, 0, &mut size)
            } == 0
            {
                return Err(os_error("CLI_START", "attribute list"));
            }
            // Initialized: from here Drop deletes the list and frees `handles` on every path.
            let mut list = Self {
                buffer,
                handles: Box::into_raw(Box::new(handles)),
            };
            let ok = unsafe {
                UpdateProcThreadAttribute(
                    list.as_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    list.handles.cast_const().cast(),
                    std::mem::size_of::<[HANDLE; 3]>(),
                    null_mut(),
                    null(),
                )
            };
            if ok == 0 {
                return Err(os_error("CLI_START", "handle list"));
            }
            Ok(list)
        }
        fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.buffer.as_mut_ptr().cast()
        }
    }
    impl Drop for HandleList {
        fn drop(&mut self) {
            unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
            // SAFETY: `handles` came from `Box::into_raw` in `new` and is freed only
            // here, after the list that points to it has been deleted.
            drop(unsafe { Box::from_raw(self.handles) });
        }
    }

    /// Anonymous pipe; both ends start non-inheritable.
    fn pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
        let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
        if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
            return Err(os_error("CLI_START", "pipe"));
        }
        // SAFETY: CreatePipe succeeded and returned two new handles we now own.
        Ok(unsafe {
            (
                OwnedHandle::from_raw_handle(read),
                OwnedHandle::from_raw_handle(write),
            )
        })
    }

    /// Only handles named in the attribute list are inherited, and those must be inheritable.
    fn make_inheritable(handle: &OwnedHandle) -> Result<(), String> {
        let raw = handle.as_raw_handle();
        if unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(os_error("CLI_START", "inheritable child handle"));
        }
        Ok(())
    }

    /// A Job Object for a `kill_tree` run. Children may break away only if they ask;
    /// closing the handle ends nothing (no KILL_ON_JOB_CLOSE).
    fn job() -> Result<OwnedHandle, String> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(os_error("CLI_START", "job object"));
        }
        // SAFETY: CreateJobObjectW succeeded and returned a new handle we now own.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(os_error("CLI_START", "job limits"));
        }
        Ok(job)
    }

    /// `input`: an optional stdin payload (at most MAX_STDIN_BYTES), written through
    /// an anonymous pipe and then closed; without it the child's stdin is NUL.
    pub(crate) fn run_with_input(
        program: &Path,
        args: &[OsString],
        bound: Option<Bound>,
        input: Option<&[u8]>,
        op: Option<&str>,
    ) -> Result<Captured, String> {
        admit_input(input)?;
        let kill_tree = bound.is_some_and(|bound| bound.kill_tree);
        // Created before the child, so a failure here starts nothing.
        let job = kill_tree.then(job).transpose()?;
        let application: Vec<u16> = program.as_os_str().encode_wide().collect();
        let wide_args: Vec<Vec<u16>> = args.iter().map(|arg| arg.encode_wide().collect()).collect();
        let mut line = command_line(&application, &wide_args)?;
        let application: Vec<u16> = application.into_iter().chain(Some(0)).collect();
        let environment = environment_block(
            cli_environment(std::env::vars_os(), op)
                .into_iter()
                .map(|(key, value)| (key.encode_wide().collect(), value.encode_wide().collect()))
                .collect(),
        )?;

        // The child's stdin: the NUL device, or the read end of a pipe whose write
        // end stays with this process (never inheritable) until the payload is written.
        let (stdin, stdin_write): (OwnedHandle, Option<OwnedHandle>) = match input {
            None => (
                File::open(r"\\.\NUL")
                    .map_err(|e| format!("CLI_START: NUL stdin: {e}"))?
                    .into(),
                None,
            ),
            Some(_) => {
                let (read, write) = pipe()?;
                (read, Some(write))
            }
        };
        let (stdout_read, stdout_write) = pipe()?;
        let (stderr_read, stderr_write) = pipe()?;
        let child_ends = [
            stdin.as_raw_handle(),
            stdout_write.as_raw_handle(),
            stderr_write.as_raw_handle(),
        ];
        let process = {
            let mut list = HandleList::new(child_ends)?;
            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = child_ends[0];
            startup.StartupInfo.hStdOutput = child_ends[1];
            startup.StartupInfo.hStdError = child_ends[2];
            startup.lpAttributeList = list.as_ptr();
            let mut info = PROCESS_INFORMATION::default();
            // Listed handles must be inheritable. Flag them only now and close them
            // right after the spawn: another spawner in this process that passes
            // bInheritHandles=TRUE without a list could otherwise capture them,
            // which would delay EOF (this crate has no such spawner).
            for child_end in [&stdin, &stdout_write, &stderr_write] {
                make_inheritable(child_end)?;
            }
            // Explicit application name: no PATH search and no implicit extension.
            // bInheritHandles=TRUE is limited to the attribute list above.
            let ok = unsafe {
                CreateProcessW(
                    application.as_ptr(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    EXTENDED_STARTUPINFO_PRESENT
                        | CREATE_NO_WINDOW
                        | CREATE_UNICODE_ENVIRONMENT
                        | if kill_tree { CREATE_SUSPENDED } else { 0 },
                    environment.as_ptr().cast(),
                    null(),
                    // Derive the pointer from the whole STARTUPINFOEXW, as std does:
                    // CreateProcessW reads lpAttributeList past the inner STARTUPINFOW,
                    // so a pointer to that field alone would not cover it.
                    (&raw const startup).cast::<STARTUPINFOW>(),
                    &mut info,
                )
            };
            if ok == 0 {
                return Err(format!(
                    "CLI_START: {}: {}",
                    program.display(),
                    io::Error::last_os_error()
                ));
            }
            // SAFETY: CreateProcessW succeeded and returned new handles we now own.
            let (process, thread) = unsafe {
                (
                    OwnedHandle::from_raw_handle(info.hProcess),
                    OwnedHandle::from_raw_handle(info.hThread),
                )
            };
            // A kill_tree child starts suspended and joins the job before it can run,
            // so every process it creates is in the job too.
            if let Some(job) = &job {
                if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) }
                    == 0
                {
                    let error = os_error("CLI_START", "job assignment");
                    unsafe { TerminateProcess(process.as_raw_handle(), 1) };
                    return Err(error);
                }
                if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                    let error = os_error("CLI_START", "resume");
                    unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
                    return Err(error);
                }
            }
            drop(thread);
            process
            // The attribute list is deleted here; it is no longer needed.
        };
        // Close the parent's copies of the child's ends so EOF arrives when the child exits.
        drop((stdin, stdout_write, stderr_write));
        if let (Some(input), Some(write)) = (input, stdin_write) {
            feed(File::from(write), input.to_vec())?;
        }

        // Drain both pipes concurrently so a full stderr pipe cannot stall stdout,
        // while this thread waits for the process within the run's bound.
        let stdout = drain("nosblox-cli-stdout", File::from(stdout_read))?;
        let stderr = drain("nosblox-cli-stderr", File::from(stderr_read))?;

        let raw = process.as_raw_handle();
        let wait = bound.map_or(INFINITE, |bound| {
            u32::try_from(bound.timeout.as_millis()).map_or(INFINITE - 1, |ms| ms.min(INFINITE - 1))
        });
        match unsafe { WaitForSingleObject(raw, wait) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => {
                match &job {
                    Some(job) => unsafe { TerminateJobObject(job.as_raw_handle(), 1) },
                    None => unsafe { TerminateProcess(raw, 1) },
                };
                unsafe { WaitForSingleObject(raw, 10_000) };
                return Err(timeout_message(
                    bound.map(|b| b.timeout).unwrap_or_default(),
                ));
            }
            _ => return Err(os_error("CLI_WAIT", "process")),
        }
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
            return Err(os_error("CLI_WAIT", "exit code"));
        }
        Ok(Captured {
            // Same reinterpretation as std's ExitStatus::code on Windows.
            code: Some(code as i32),
            stdout: collect(stdout, bound.is_some())?,
            stderr: collect(stderr, bound.is_some())?,
        })
    }
}

#[cfg(test)]
#[path = "spawn_tests.rs"]
mod tests;
