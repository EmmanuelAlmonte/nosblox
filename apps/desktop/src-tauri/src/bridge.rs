//! Shell-free transport only. The CLI owns all game admission and transactions.
use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody, Response};

#[derive(Clone)]
pub(crate) struct CliBridge {
    pub binary: PathBuf,
    pub catalog: PathBuf,
    pub steam: Option<PathBuf>,
    pub data: Option<PathBuf>,
}
fn infer_json<T>(_: T, parsed: T) -> T {
    parsed
}
impl CliBridge {
    pub fn locate() -> Result<Self, String> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let adjacent = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(if cfg!(windows) {
                "nosblox.exe"
            } else {
                "nosblox"
            });
        let binary = std::env::var_os("NOSBLOX_CLI")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if adjacent.is_file() || !cfg!(debug_assertions) {
                    adjacent
                } else {
                    root.join(if cfg!(windows) {
                        "target/debug/nosblox.exe"
                    } else {
                        "target/debug/nosblox"
                    })
                }
            });
        let catalog = match std::env::var_os("NOSBLOX_CATALOG_DIR") {
            Some(path) => PathBuf::from(path),
            None if cfg!(debug_assertions) => root,
            None => return Err("CATALOG_REQUIRED: release bundles must set NOSBLOX_CATALOG_DIR; catalog packaging remains an open question".into()),
        };
        Ok(Self {
            binary,
            catalog,
            steam: std::env::var_os("NOSBLOX_STEAM_ROOT").map(PathBuf::from),
            data: std::env::var_os("NOSBLOX_DATA_DIR").map(PathBuf::from),
        })
    }
    pub fn run(&self, args: Vec<OsString>) -> Result<String, String> {
        refuse_elevated()?;
        handle_isolation_gate()?;
        for path in [&self.binary, &self.catalog]
            .into_iter()
            .chain(self.steam.iter())
            .chain(self.data.iter())
        {
            if !path.is_absolute() {
                return Err("PATH_REQUIRED: bridge paths must be absolute".into());
            }
        }
        if cfg!(windows)
            && !self
                .binary
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err("CLI_BINARY: Windows transport requires an .exe; scripts and batch files are refused".into());
        }
        let mut command = Command::new(&self.binary);
        command.arg("--catalog-dir").arg(&self.catalog);
        if let Some(root) = &self.steam {
            command.arg("--steam-root").arg(root);
        }
        if let Some(data) = &self.data {
            command.arg("--data-dir").arg(data);
        }
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Stable Rust 1.99 passes bInheritHandles=true without a handle allowlist.
        // Only fixture tests reach this spawn on Windows until the coordinator
        // approves a transport exception; live calls fail closed above.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let output = command
            .output()
            .map_err(|e| format!("CLI_START: {}: {e}", self.binary.display()))?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "{} (CLI exit {})",
                message.trim(),
                output
                    .status
                    .code()
                    .map_or_else(|| "unknown".into(), |code| code.to_string())
            ));
        }
        let json = String::from_utf8(output.stdout).map_err(|e| format!("CLI_JSON: {e}"))?;
        // Use Tauri's existing serde_json type via inference; no new dependencies.
        if let InvokeBody::Json(value) = InvokeBody::default() {
            let value = infer_json(
                value,
                InvokeResponseBody::Json(json.clone())
                    .deserialize()
                    .map_err(|e| format!("CLI_JSON: {e}"))?,
            );
            if value.is_null() {
                return Err("CLI_JSON: missing result".into());
            }
        }
        Ok(json)
    }
}

fn handle_isolation_gate() -> Result<(), String> {
    #[cfg(all(windows, not(test)))]
    {
        Err("CLI_HANDLE_ISOLATION_UNAVAILABLE: Stable std::process::Command inherits unrelated inheritable Windows handles. Live transport is disabled until the coordinator resolves the std::Command versus stdio-only constraint; no CLI process was started.".into())
    }
    #[cfg(any(not(windows), test))]
    {
        Ok(())
    }
}

#[cfg(windows)]
fn refuse_elevated() -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(
            token: *mut c_void,
            class: u32,
            data: *mut c_void,
            size: u32,
            returned: *mut u32,
        ) -> i32;
    }
    let mut token = std::ptr::null_mut();
    let mut elevation: u32 = 0;
    let mut returned = 0;
    // TOKEN_QUERY / TokenElevation. Close the token on every successful open.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return Err(format!(
                "ELEVATION_CHECK: {}",
                std::io::Error::last_os_error()
            ));
        }
        let ok = GetTokenInformation(
            token,
            20,
            (&mut elevation as *mut u32).cast(),
            4,
            &mut returned,
        );
        let error = std::io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(format!("ELEVATION_CHECK: {error}"));
        }
    }
    if elevation != 0 {
        return Err(
            "ELEVATED_PROCESS: Run nosblox unelevated; never elevate deployment or launch".into(),
        );
    }
    Ok(())
}
#[cfg(not(windows))]
fn refuse_elevated() -> Result<(), String> {
    Ok(())
}

fn package_args(command: &str, package: String) -> Result<Vec<OsString>, String> {
    if package != "skycraft" {
        return Err("UNSUPPORTED_PACKAGE: Milestone 1 executes only skycraft".into());
    }
    Ok(vec![command.into(), package.into()])
}
async fn execute(args: Vec<OsString>, progress: Option<Channel>) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bridge = CliBridge::locate()?;
        if let Some(channel) = &progress {
            channel
                .send(InvokeResponseBody::Json("{\"event\":\"start\"}".into()))
                .map_err(|e| e.to_string())?;
        }
        let result = bridge.run(args);
        // Completion of IPC progress cannot conceal the CLI's failure or result.
        if let Some(channel) = &progress {
            let _ = channel.send(InvokeResponseBody::Json(
                if result.is_ok() {
                    "{\"event\":\"finished\"}"
                } else {
                    "{\"event\":\"failed\"}"
                }
                .into(),
            ));
        }
        result.map(Response::new)
    })
    .await
    .map_err(|e| format!("CLI_TASK: {e}"))?
}
#[tauri::command]
pub(crate) async fn games_detect() -> Result<Response, String> {
    execute(vec!["games".into()], None).await
}
#[tauri::command]
pub(crate) async fn catalog_list() -> Result<Response, String> {
    execute(vec!["catalog".into()], None).await
}
#[tauri::command]
pub(crate) async fn package_get(package: String) -> Result<Response, String> {
    execute(package_args("catalog", package)?, None).await
}
#[tauri::command]
pub(crate) async fn components_list() -> Result<Response, String> {
    execute(
        vec!["components".into(), "list".into(), "--json".into()],
        None,
    )
    .await
}
#[tauri::command]
pub(crate) async fn component_import(
    component: String,
    path: String,
    progress: Channel,
) -> Result<Response, String> {
    if !["skse64", "address-library"].contains(&component.as_str()) {
        return Err("UNKNOWN_COMPONENT: choose a listed component".into());
    }
    if !PathBuf::from(&path).is_absolute() {
        return Err("PATH_REQUIRED: enter the absolute downloaded file path".into());
    }
    execute(
        vec![
            "components".into(),
            "import".into(),
            component.into(),
            "--file".into(),
            path.into(),
        ],
        Some(progress),
    )
    .await
}
#[tauri::command]
pub(crate) async fn install_plan(package: String) -> Result<Response, String> {
    let mut args = package_args("plan", package)?;
    args.push("--json".into());
    execute(args, None).await
}
fn confirmed_args(
    command: &str,
    package: String,
    confirmed: bool,
) -> Result<Vec<OsString>, String> {
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: explicitly confirm this action".into());
    }
    let mut args = package_args(command, package)?;
    args.extend(["--yes".into(), "--json".into()]);
    Ok(args)
}
#[tauri::command]
pub(crate) async fn install(
    package: String,
    expect_plan: String,
    confirmed: bool,
    approve_download: bool,
    approve_native: bool,
    progress: Channel,
) -> Result<Response, String> {
    let mut args = confirmed_args("install", package, confirmed)?;
    if expect_plan.len() != 64
        || !expect_plan
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("PLAN_CHANGED: review a complete plan first".into());
    }
    args.extend(["--expect-plan".into(), expect_plan.into()]);
    if approve_download {
        args.push("--approve-download".into());
    }
    if approve_native {
        args.push("--approve-native".into());
    }
    execute(args, Some(progress)).await
}
#[tauri::command]
pub(crate) async fn launch(
    package: String,
    confirmed: bool,
    progress: Channel,
) -> Result<Response, String> {
    execute(
        confirmed_args("launch", package, confirmed)?,
        Some(progress),
    )
    .await
}
#[tauri::command]
pub(crate) async fn uninstall(
    package: String,
    confirmed: bool,
    remove_external_state: bool,
    progress: Channel,
) -> Result<Response, String> {
    let mut args = confirmed_args("uninstall", package, confirmed)?;
    if remove_external_state {
        args.push("--remove-external-state".into());
    }
    execute(args, Some(progress)).await
}
#[tauri::command]
pub(crate) async fn status() -> Result<Response, String> {
    execute(vec!["status".into(), "--json".into()], None).await
}
#[tauri::command]
pub(crate) async fn repair(
    package: String,
    confirmed: bool,
    rollback: bool,
    progress: Channel,
) -> Result<Response, String> {
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm repair".into());
    }
    let mut args = package_args("repair", package)?;
    if rollback {
        args.push("--rollback".into());
    }
    execute(args, Some(progress)).await
}
#[tauri::command]
pub(crate) async fn verify(package: String) -> Result<Response, String> {
    execute(package_args("verify", package)?, None).await
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
