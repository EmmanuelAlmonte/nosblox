//! Child-process transport for the first-party CLI.
//!
//! Windows: `CreateProcessW` with an explicit application name and a
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, so the child inherits exactly its own
//! stdin (NUL), stdout and stderr pipe ends and no other inheritable handle of
//! the Tauri/WebView2 process. Elsewhere: `std::process::Command`.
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

pub(crate) struct Captured {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Windows environment names are case-insensitive, so `nosblox_data_dir` is stripped too.
pub(crate) fn is_stripped(key: &OsStr) -> bool {
    STRIPPED_ENV
        .iter()
        .any(|name| key.eq_ignore_ascii_case(name))
}

/// The child's environment: the host's own environment minus the fixture overrides.
pub(crate) fn child_environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.into_iter()
        .filter(|(key, _)| !is_stripped(key))
        .collect()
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
pub(crate) fn run_captured(
    program: &std::path::Path,
    args: &[OsString],
) -> Result<Captured, String> {
    use std::process::{Command, Stdio};
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(child_environment(std::env::vars_os()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("CLI_START: {}: {e}", program.display()))?;
    Ok(Captured {
        code: output.status.code(),
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

#[cfg(windows)]
pub(crate) use windows_transport::run_captured;

#[cfg(windows)]
mod windows_transport {
    use super::{child_environment, command_line, environment_block, Captured};
    use std::{
        ffi::OsString,
        fs::File,
        io::{self, Read},
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::Path,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0},
        System::{
            Pipes::CreatePipe,
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
                InitializeProcThreadAttributeList, UpdateProcThreadAttribute, WaitForSingleObject,
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
                INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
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

    fn read_all(handle: OwnedHandle) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        // std maps the pipe's ERROR_BROKEN_PIPE (writer closed) to end of file.
        File::from(handle)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("CLI_OUTPUT: {e}"))?;
        Ok(bytes)
    }

    pub(crate) fn run_captured(program: &Path, args: &[OsString]) -> Result<Captured, String> {
        let application: Vec<u16> = program.as_os_str().encode_wide().collect();
        let wide_args: Vec<Vec<u16>> = args.iter().map(|arg| arg.encode_wide().collect()).collect();
        let mut line = command_line(&application, &wide_args)?;
        let application: Vec<u16> = application.into_iter().chain(Some(0)).collect();
        let environment = environment_block(
            child_environment(std::env::vars_os())
                .into_iter()
                .map(|(key, value)| (key.encode_wide().collect(), value.encode_wide().collect()))
                .collect(),
        )?;

        let stdin: OwnedHandle = File::open(r"\\.\NUL")
            .map_err(|e| format!("CLI_START: NUL stdin: {e}"))?
            .into();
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
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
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
            drop(thread);
            process
            // The attribute list is deleted here; it is no longer needed.
        };
        // Close the parent's copies of the child's ends so EOF arrives when the child exits.
        drop((stdin, stdout_write, stderr_write));

        // Drain both pipes concurrently so a full stderr pipe cannot stall stdout.
        let (stdout, stderr) = std::thread::scope(|scope| {
            let stderr = std::thread::Builder::new()
                .name("nosblox-cli-stderr".into())
                .spawn_scoped(scope, move || read_all(stderr_read))
                .map_err(|e| format!("CLI_OUTPUT: {e}"))?;
            let stdout = read_all(stdout_read);
            let stderr = stderr
                .join()
                .map_err(|_| "CLI_OUTPUT: stderr reader failed".to_string())?;
            Ok::<_, String>((stdout?, stderr?))
        })?;

        let raw = process.as_raw_handle();
        if unsafe { WaitForSingleObject(raw, INFINITE) } != WAIT_OBJECT_0 {
            return Err(os_error("CLI_WAIT", "process"));
        }
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
            return Err(os_error("CLI_WAIT", "exit code"));
        }
        Ok(Captured {
            // Same reinterpretation as std's ExitStatus::code on Windows.
            code: Some(code as i32),
            stdout,
            stderr,
        })
    }
}

#[cfg(test)]
#[path = "spawn_tests.rs"]
mod tests;
