//! Shell-free transport only. The CLI owns all game admission and transactions.
//! The child process is started by `crate::spawn`, which on Windows lets the CLI
//! inherit only its own stdio handles.
use crate::{admit, spawn};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody, Response};

#[derive(Clone)]
pub(crate) struct CliBridge {
    pub binary: PathBuf,
    pub catalog: PathBuf,
    pub steam: Option<PathBuf>,
    pub data: Option<PathBuf>,
    /// The diagnostics operation of the window action this bridge serves (a `ui-…` op);
    /// None mints a `cli-…` op per run. It reaches the CLI as `NOSBLOX_DIAG_OP`.
    pub op: Option<String>,
}
#[cfg(test)]
pub(crate) fn fixture_cli(repository: &Path) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || repository.join("target"),
        |target| repository.join(target),
    );
    target.join("debug").join(if cfg!(windows) {
        "nosblox.exe"
    } else {
        "nosblox"
    })
}

fn infer_json<T>(_: T, parsed: T) -> T {
    parsed
}
/// `NOSBLOX_STEAM_ROOT` / `NOSBLOX_DATA_DIR` point the CLI at fixture trees. Only
/// debug builds honour them; release builds ignore them, and the transport strips
/// them from the CLI's environment in every build (see `spawn::STRIPPED_ENV`).
pub(crate) fn fixture_override(
    var: &impl Fn(&str) -> Option<OsString>,
    name: &str,
) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        var(name).map(PathBuf::from)
    } else {
        None
    }
}
impl CliBridge {
    pub fn locate() -> Result<Self, String> {
        Self::locate_with(|name| std::env::var_os(name))
    }
    fn locate_with(var: impl Fn(&str) -> Option<OsString>) -> Result<Self, String> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let adjacent = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(if cfg!(windows) {
                "nosblox.exe"
            } else {
                "nosblox"
            });
        let binary = var("NOSBLOX_CLI").map(PathBuf::from).unwrap_or_else(|| {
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
        let catalog = match var("NOSBLOX_CATALOG_DIR") {
            Some(path) => PathBuf::from(path),
            None if cfg!(debug_assertions) => root,
            None => return Err("CATALOG_REQUIRED: release bundles must set NOSBLOX_CATALOG_DIR; catalog packaging remains an open question".into()),
        };
        Ok(Self {
            binary,
            catalog,
            steam: fixture_override(&var, "NOSBLOX_STEAM_ROOT"),
            data: fixture_override(&var, "NOSBLOX_DATA_DIR"),
            op: None,
        })
    }
    /// This bridge with the window action's diagnostics op (ignored unless well formed).
    pub fn with_op(mut self, op: Option<&str>) -> Self {
        self.op = op.filter(|op| crate::diag::valid_op(op)).map(str::to_owned);
        self
    }
    pub fn run(&self, args: Vec<OsString>) -> Result<String, String> {
        self.run_bounded(args, None)
    }
    /// `run` with an upper bound on the CLI's run time (see `spawn::Bound`).
    pub fn run_bounded(
        &self,
        args: Vec<OsString>,
        bound: Option<spawn::Bound>,
    ) -> Result<String, String> {
        self.run_with_input(args, bound, None)
    }
    /// `run_bounded` plus an optional stdin payload of at most 4 KiB, written and then
    /// closed (`launch --join-stdin`, ports-m4.md SD9). The payload never enters an
    /// argument; callers keep it out of their own errors (see `ports::scrub`).
    ///
    /// Every run is one `cli.call` diagnostics record: subcommand, arguments without
    /// secret values, the stdin payload as its byte count only, exit, error code, time
    /// and the first stderr line (only its error code for a run that carried stdin).
    pub fn run_with_input(
        &self,
        args: Vec<OsString>,
        bound: Option<spawn::Bound>,
        input: Option<&[u8]>,
    ) -> Result<String, String> {
        let started = std::time::Instant::now();
        let op = self
            .op
            .clone()
            .unwrap_or_else(|| nosblox_diag::new_id("cli"));
        let logged = crate::diag::cli_args(&args);
        let mut exit = None;
        let result = self.execute(args, bound, input, &op, &mut exit);
        crate::diag::cli_call(
            &logged,
            input.map(<[u8]>::len),
            exit,
            &result,
            started.elapsed(),
            &op,
        );
        result
    }
    fn execute(
        &self,
        args: Vec<OsString>,
        bound: Option<spawn::Bound>,
        input: Option<&[u8]>,
        op: &str,
        exit: &mut Option<i32>,
    ) -> Result<String, String> {
        // Tests only: the repository's own CLI build never runs with this PC's Steam
        // library or data folder as its default. A test names a fixture for both.
        #[cfg(test)]
        if self
            .binary
            .parent()
            .is_some_and(|dir| dir.ends_with("target/debug"))
            && (self.steam.is_none() || self.data.is_none())
        {
            return Err(
                "TEST_FIXTURE_REQUIRED: a test gives the real CLI a Steam root and a data folder"
                    .into(),
            );
        }
        refuse_elevated()?;
        spawn::admit_input(input)?;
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
        let mut argv: Vec<OsString> = vec!["--catalog-dir".into(), self.catalog.clone().into()];
        if let Some(root) = &self.steam {
            argv.extend(["--steam-root".into(), root.clone().into()]);
        }
        if let Some(data) = &self.data {
            argv.extend(["--data-dir".into(), data.clone().into()]);
        }
        argv.extend(args);
        // Explicit argv, no shell, NUL stdin (or the one payload), no window; on
        // Windows the child inherits only its stdio handles (PROC_THREAD_ATTRIBUTE_HANDLE_LIST).
        let output = spawn::run_with_input(&self.binary, &argv, bound, input, Some(op))?;
        *exit = output.code;
        if output.code != Some(0) {
            let message = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "{} (CLI exit {})",
                message.trim(),
                output
                    .code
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
#[cfg(unix)]
fn refuse_elevated() -> Result<(), String> {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: geteuid has no preconditions and cannot fail.
    if unsafe { geteuid() } == 0 {
        return Err(
            "ELEVATED_PROCESS: Run nosblox as your own user, not root; never elevate deployment or launch"
                .into(),
        );
    }
    Ok(())
}
#[cfg(not(any(windows, unix)))]
fn refuse_elevated() -> Result<(), String> {
    Ok(())
}

pub(crate) fn package_args(command: &str, package: String) -> Result<Vec<OsString>, String> {
    nosblox_core::deploy::require_managed_passthrough_package(&package)
        .map_err(|error| format!("{}: Milestone 1 executes only skycraft", error.code))?;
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
    tauri::async_runtime::spawn_blocking(|| {
        let bridge = CliBridge::locate()?;
        let listing = bridge.run(vec!["catalog".into()])?;
        let mut manifests: Vec<serde_json::Value> = serde_json::from_str(&listing)
            .map_err(|_| "CLI_JSON: invalid catalog listing".to_owned())?;
        let catalog = nosblox_core::hub::Catalog::load(&bridge.catalog).ok().flatten();
        attach_listed_platforms(&mut manifests, catalog.as_ref());
        serde_json::to_string(&manifests)
            .map(Response::new)
            .map_err(|_| "CLI_JSON: invalid catalog listing".to_owned())
    })
    .await
    .map_err(|e| format!("CLI_TASK: {e}"))?
}

fn attach_listed_platforms(manifests: &mut [serde_json::Value], catalog: Option<&nosblox_core::hub::Catalog>) {
    for manifest in manifests.iter_mut().filter_map(serde_json::Value::as_object_mut) {
        // Never trust an incidental legacy field. Only the matching current listing is authority.
        manifest.remove("listedPlatforms");
        let Some(entry) = manifest.get("id").and_then(|id| catalog?.entry(id.as_str()?)) else { continue; };
        let Some(current) = entry.current() else { continue; };
        if manifest.get("version").and_then(serde_json::Value::as_str) != Some(current.version.as_str()) { continue; }
        let Some(pin) = entry.manifests.get(&current.version) else { continue; };
        let platforms = if pin.schema_version == 2 { &pin.platforms } else { &entry.record.platforms };
        if !platforms.is_empty() {
            manifest.insert("listedPlatforms".into(), serde_json::json!(platforms));
        }
    }
}
#[tauri::command]
pub(crate) async fn package_get(package: String) -> Result<Response, String> {
    execute(package_args("catalog", package)?, None).await
}
#[tauri::command]
pub(crate) async fn package_open_release_page(package: String) -> Result<(), String> {
    let args = package_args("catalog", package.clone())?;
    tauri::async_runtime::spawn_blocking(move || {
        let manifest = CliBridge::locate()?.run(args)?;
        let manifest: nosblox_core::catalog::Package = serde_json::from_str(&manifest)
            .map_err(|_| "CLI_JSON: invalid package manifest".to_string())?;
        if manifest.id != package {
            return Err(
                "PAGE_UNKNOWN: package metadata did not match the requested package".into(),
            );
        }
        admit::open_recorded_release(&manifest)
    })
    .await
    .map_err(|e| format!("CLI_TASK: {e}"))?
}
fn list_args() -> Vec<OsString> {
    vec!["components".into(), "list".into(), "--json".into()]
}
/// `components import --file <path> [<id>] --json`. Without an id the CLI identifies
/// the component by the file's SHA-256; either way only pinned bytes are accepted.
pub(crate) fn import_args(path: &str, component: Option<&str>) -> Result<Vec<OsString>, String> {
    let file = admit::local_path(path)?;
    let mut args: Vec<OsString> = vec![
        "components".into(),
        "import".into(),
        "--file".into(),
        file.into(),
    ];
    if let Some(id) = component {
        args.push(admit::component_id(id)?.into());
    }
    args.push("--json".into());
    Ok(args)
}
/// Folders the player adds to a scan (for example a dropped portable Mod Organizer 2
/// downloads folder). The CLI already searches the known download folders itself.
const MAX_SCAN_DIRS: usize = 8;
/// `components scan --json [--import] [--dir <path>]...`.
pub(crate) fn scan_args(import: bool, dirs: &[String]) -> Result<Vec<OsString>, String> {
    if dirs.len() > MAX_SCAN_DIRS {
        return Err(format!(
            "SCAN_DIRS: add at most {MAX_SCAN_DIRS} folders at a time"
        ));
    }
    let mut args: Vec<OsString> = vec!["components".into(), "scan".into(), "--json".into()];
    if import {
        args.push("--import".into());
    }
    for dir in dirs {
        args.extend(["--dir".into(), admit::local_path(dir)?.into()]);
    }
    Ok(args)
}
/// The official page `components list --json` records for exactly one component
/// `id`, admitted by the Nexus allowlist. The window never supplies the address.
pub(crate) fn source_page(listing: &str, id: &str) -> Result<String, String> {
    let InvokeBody::Json(value) = InvokeBody::default() else {
        return Err("CLI_JSON: missing result".into());
    };
    let listing = infer_json(
        value,
        InvokeResponseBody::Json(listing.into())
            .deserialize()
            .map_err(|e| format!("CLI_JSON: {e}"))?,
    );
    let pages: Vec<_> = listing["components"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|record| record["id"].as_str() == Some(id))
        .map(|record| record["source_page"].as_str())
        .collect();
    match pages.as_slice() {
        [Some(page)] => admit::official_page(page).map(str::to_owned),
        _ => Err("PAGE_UNKNOWN: the CLI lists no single source page for this component".into()),
    }
}
#[tauri::command]
pub(crate) async fn components_list() -> Result<Response, String> {
    execute(list_args(), None).await
}
/// Import arguments for a file the player chose or dropped. A folder is refused
/// here (FOLDER_DROPPED) so the window can search it with a scan instead.
pub(crate) fn file_import_args(
    path: &str,
    component: Option<&str>,
) -> Result<Vec<OsString>, String> {
    let args = import_args(path, component)?;
    if Path::new(path).is_dir() {
        return Err(
            "FOLDER_DROPPED: that is a folder; drop the downloaded .7z or .zip file itself".into(),
        );
    }
    Ok(args)
}
/// Checks one file against the recorded pins; without `component` the CLI
/// identifies it by hash.
#[tauri::command]
pub(crate) async fn component_import_any(
    path: String,
    component: Option<String>,
) -> Result<Response, String> {
    let args =
        tauri::async_runtime::spawn_blocking(move || file_import_args(&path, component.as_deref()))
            .await
            .map_err(|e| format!("CLI_TASK: {e}"))??;
    execute(args, None).await
}
#[tauri::command]
pub(crate) async fn components_scan(
    import: bool,
    dirs: Option<Vec<String>>,
) -> Result<Response, String> {
    execute(scan_args(import, &dirs.unwrap_or_default())?, None).await
}
/// Opens the official page for a listed component, read fresh from the CLI.
#[tauri::command]
pub(crate) async fn component_open_page(component: String) -> Result<(), String> {
    let id = admit::component_id(&component)?;
    tauri::async_runtime::spawn_blocking(move || {
        let listing = CliBridge::locate()?.run(list_args())?;
        admit::open_in_browser(&source_page(&listing, id)?)
    })
    .await
    .map_err(|e| format!("CLI_TASK: {e}"))?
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
/// A plan digest as `plan --json` prints it: 64 lower-case hex characters.
pub(crate) fn reviewed_digest(expect_plan: String) -> Result<OsString, String> {
    if expect_plan.len() != 64
        || !expect_plan
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("PLAN_CHANGED: review a complete plan first".into());
    }
    Ok(expect_plan.into())
}
/// The download step alone (verification-and-tips.md 2.5, 2.7): exactly
/// `fetch <package> --expect-plan <digest> --approve-download --json`. It needs the
/// player's download consent and always sends the reviewed digest. It never sends
/// `--yes` or `--approve-native`: `fetch` writes the cache only, never the game
/// folder, and records no approval.
pub(crate) fn fetch_args(
    package: String,
    expect_plan: String,
    approve_download: bool,
) -> Result<Vec<OsString>, String> {
    let mut args = package_args("fetch", package)?;
    if !approve_download {
        return Err("DOWNLOAD_APPROVAL_REQUIRED: approve the download first".into());
    }
    args.extend([
        "--expect-plan".into(),
        reviewed_digest(expect_plan)?,
        "--approve-download".into(),
        "--json".into(),
    ]);
    Ok(args)
}
#[tauri::command]
pub(crate) async fn fetch(
    package: String,
    expect_plan: String,
    approve_download: bool,
) -> Result<Response, String> {
    execute(fetch_args(package, expect_plan, approve_download)?, None).await
}
#[tauri::command]
pub(crate) async fn install(
    package: String,
    expect_plan: String,
    expect_approvals: String,
    confirmed: bool,
    approve_download: bool,
    approve_native: bool,
    progress: Channel,
) -> Result<Response, String> {
    execute(
        install_args(
            package,
            expect_plan,
            expect_approvals,
            confirmed,
            approve_download,
            approve_native,
        )?,
        Some(progress),
    )
    .await
}
pub(crate) fn install_args(
    package: String,
    expect_plan: String,
    expect_approvals: String,
    confirmed: bool,
    approve_download: bool,
    approve_native: bool,
) -> Result<Vec<OsString>, String> {
    let mut args = confirmed_args("install", package, confirmed)?;
    args.extend([
        "--expect-plan".into(),
        reviewed_digest(expect_plan)?,
        "--expect-approvals".into(),
        reviewed_digest(expect_approvals)?,
    ]);
    if approve_download {
        args.push("--approve-download".into());
    }
    if approve_native {
        args.push("--approve-native".into());
    }
    Ok(args)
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
/// `updates --json` (HX14): each installed entry against the catalog's listed pin,
/// with its steps as data. Read-only: it writes nothing and asks no upstream.
pub(crate) fn updates_args() -> Vec<OsString> {
    vec!["updates".into(), "--json".into()]
}
#[tauri::command]
pub(crate) async fn updates_list() -> Result<Response, String> {
    execute(updates_args(), None).await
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

pub(crate) fn catalog_show_args(id: &str) -> Result<Vec<OsString>, String> {
    if id.is_empty()
        || id.starts_with('-')
        || id.len() > 80
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("CATALOG_ID: invalid catalog id".into());
    }
    Ok(vec![
        "catalog".into(),
        "show".into(),
        id.into(),
        "--json".into(),
    ])
}
pub(crate) fn catalog_show_response(text: String) -> Result<Response, String> {
    if text.len() > 256 * 1024 {
        return Err("CATALOG_RECORDS_BOUND: response exceeds 256 KiB".into());
    }
    Ok(Response::new(text))
}
/// Read only. All projection into check facts happens in the bounded window reader.
#[tauri::command]
pub(crate) async fn catalog_show(id: String) -> Result<Response, String> {
    let args = catalog_show_args(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        catalog_show_response(CliBridge::locate()?.run(args)?)
    })
    .await
    .map_err(|e| format!("CLI_TASK: {e}"))?
}
