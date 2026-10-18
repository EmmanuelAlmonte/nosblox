//! Native port commands for BO2Rust (docs/design/ports-m4.md, slice 1).
//!
//! The same shell-free CLI transport as the SkyCraft commands, admitted separately:
//! package `bo2rust` only, and only `port-status`, `prepare`, `launch` and `stop`
//! with the exact arguments of the slice 1 contract. The two folders the CLI needs
//! (`--source`, `--game-dir`) never come from the window per call: the player saves
//! them once, they are admitted as absolute, existing local folders, stored in the
//! desktop's own settings file under the data directory, and checked again at use.
//! Native approval stays a separate explicit step: `--approve-native` is added only
//! when the window sends back the exact outputs the player checked, and only if the
//! CLI still reports exactly those outputs.
use crate::{admit, bridge::CliBridge, spawn::Bound};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::ipc::{InvokeBody, InvokeResponseBody, IpcResponse, Response};

/// The only package these commands run.
pub(crate) const PORT_PACKAGES: [&str; 1] = ["bo2rust"];
const SETTINGS_FILE: &str = "port-folders.json";
const MAX_SETTINGS_BYTES: u64 = 16 * 1024;
/// One output the player checked: (path, size, sha256), as `port-status` lists it.
pub(crate) type Output = (String, u64, String);

/// Upper bounds per command. `prepare` builds the runtime and can take many minutes;
/// its whole process tree ends on timeout. `launch` returns once the server is ready
/// and both clients have started; its session keeper must outlive the CLI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub status: Bound,
    pub prepare: Bound,
    pub launch: Bound,
    pub stop: Bound,
}
impl Default for Bounds {
    fn default() -> Self {
        let bound = |minutes: u64, kill_tree: bool| Bound {
            timeout: Duration::from_secs(minutes * 60),
            kill_tree,
        };
        Self {
            status: bound(2, false),
            // A backstop just above the CLI's own 3 h build limit (slice 1A).
            prepare: bound(185, true),
            launch: bound(5, false),
            stop: bound(2, false),
        }
    }
}

pub(crate) fn port_package(package: &str) -> Result<&'static str, String> {
    PORT_PACKAGES
        .into_iter()
        .find(|known| *known == package)
        .ok_or_else(|| "UNSUPPORTED_PACKAGE: only BO2Rust can be built and run here".into())
}

/// A folder the player chose: an admitted absolute local path (see
/// `admit::local_path`) that exists now and is a directory.
pub(crate) fn port_folder(raw: &str) -> Result<PathBuf, String> {
    let path = admit::local_path(raw)?;
    existing_dir(&path)?;
    Ok(path)
}

fn existing_dir(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "FOLDER_REQUIRED: {} is a file. Choose its folder instead",
            path.display()
        )),
        Err(_) => Err(format!(
            "FOLDER_MISSING: {} was not found on this PC. Choose the folder again",
            path.display()
        )),
    }
}

/// `port-status <package> [--game-dir <p>] --json`.
pub(crate) fn status_args(package: &str, game_dir: Option<&Path>) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = vec!["port-status".into(), port_package(package)?.into()];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.push("--json".into());
    Ok(args)
}

/// `prepare <package> --source <path> --yes [--approve-native] --json`.
pub(crate) fn prepare_args(
    package: &str,
    source: &Path,
    confirmed: bool,
    approve_native: bool,
) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm the build first".into());
    }
    existing_dir(source)?;
    let mut args: Vec<OsString> = vec![
        "prepare".into(),
        package.into(),
        "--source".into(),
        source.into(),
        "--yes".into(),
    ];
    if approve_native {
        args.push("--approve-native".into());
    }
    args.push("--json".into());
    Ok(args)
}

/// `launch <package> --yes [--game-dir <p>] --json`.
pub(crate) fn launch_args(
    package: &str,
    game_dir: Option<&Path>,
    confirmed: bool,
) -> Result<Vec<OsString>, String> {
    let package = port_package(package)?;
    if !confirmed {
        return Err("CONFIRMATION_REQUIRED: confirm Play first".into());
    }
    let mut args: Vec<OsString> = vec!["launch".into(), package.into(), "--yes".into()];
    if let Some(dir) = game_dir {
        existing_dir(dir)?;
        args.extend(["--game-dir".into(), dir.into()]);
    }
    args.push("--json".into());
    Ok(args)
}

/// `stop <package> --json`.
pub(crate) fn stop_args(package: &str) -> Result<Vec<OsString>, String> {
    Ok(vec![
        "stop".into(),
        port_package(package)?.into(),
        "--json".into(),
    ])
}

fn parse(text: String) -> Result<InvokeBody, String> {
    Ok(InvokeBody::Json(
        InvokeResponseBody::Json(text)
            .deserialize()
            .map_err(|e| format!("CLI_JSON: {e}"))?,
    ))
}

/// The outputs listed at `pointer` (`/runtime/outputs` in port-status, `/outputs` in
/// prepare), sorted by path.
pub(crate) fn outputs_at(json: &str, pointer: &str) -> Result<Vec<Output>, String> {
    let InvokeBody::Json(value) = parse(json.into())? else {
        return Err("CLI_JSON: missing result".into());
    };
    let refused = || "CLI_JSON: the CLI listed no valid runtime outputs".to_string();
    let mut outputs = value
        .pointer(pointer)
        .and_then(|list| list.as_array())
        .ok_or_else(refused)?
        .iter()
        .map(|entry| {
            match (
                entry["path"].as_str(),
                entry["size"].as_u64(),
                entry["sha256"].as_str(),
            ) {
                (Some(path), Some(size), Some(sha256)) => {
                    Ok((path.to_owned(), size, sha256.to_owned()))
                }
                _ => Err(refused()),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    outputs.sort();
    Ok(outputs)
}

fn sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The outputs the player approved, sorted. At least one, each with a non-empty path
/// and a lowercase SHA-256.
pub(crate) fn approved_outputs(approved: Option<Vec<Output>>) -> Result<Vec<Output>, String> {
    let mut approved = approved.unwrap_or_default();
    if approved.is_empty()
        || approved.len() > 16
        || approved
            .iter()
            .any(|(path, _, sha256)| path.is_empty() || path.len() > 260 || !sha256_hex(sha256))
    {
        return Err(
            "APPROVAL_REQUIRED: check the built files, then approve exactly those files".into(),
        );
    }
    approved.sort();
    Ok(approved)
}

fn approval_changed() -> String {
    "APPROVAL_CHANGED: the built files are not the ones you checked. Check the files again before approving".into()
}

/// Folders saved for one port. Stored as
/// `{"version":1,"bo2rust":{"source":string|null,"gameDir":string|null}}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    pub source: Option<PathBuf>,
    pub game_dir: Option<PathBuf>,
}

fn settings_error() -> String {
    "PORT_SETTINGS: your saved BO2Rust folders could not be read. Choose them again".into()
}
fn io_error() -> String {
    "IO: your BO2Rust folders could not be saved".into()
}
fn json_string(value: Option<&Path>) -> Result<String, String> {
    let InvokeResponseBody::Json(text) = value
        .map(|path| path.to_string_lossy().into_owned())
        .body()
        .map_err(|_| io_error())?
    else {
        return Err(io_error());
    };
    Ok(text)
}

impl Folders {
    /// A missing file is no folders. Saved paths are admitted again; a saved path that
    /// no longer passes admission is dropped, so the player chooses it again.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(_) => return Err(settings_error()),
        };
        let metadata = file.metadata().map_err(|_| settings_error())?;
        if !metadata.is_file() || metadata.len() > MAX_SETTINGS_BYTES {
            return Err(settings_error());
        }
        let mut text = String::new();
        (&mut file)
            .take(MAX_SETTINGS_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|_| settings_error())?;
        let InvokeBody::Json(value) = parse(text).map_err(|_| settings_error())? else {
            return Err(settings_error());
        };
        if value["version"].as_u64() != Some(1) {
            return Err(settings_error());
        }
        let folder = |key: &str| -> Result<Option<PathBuf>, String> {
            let entry = &value["bo2rust"][key];
            if entry.is_null() {
                return Ok(None);
            }
            entry
                .as_str()
                .map(|raw| admit::local_path(raw).ok())
                .ok_or_else(settings_error)
        };
        Ok(Self {
            source: folder("source")?,
            game_dir: folder("gameDir")?,
        })
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .filter(|parent| parent.is_absolute())
            .ok_or_else(io_error)?;
        fs::create_dir_all(parent).map_err(|_| io_error())?;
        let text = format!(
            r#"{{"version":1,"bo2rust":{{"source":{},"gameDir":{}}}}}"#,
            json_string(self.source.as_deref())?,
            json_string(self.game_dir.as_deref())?
        );
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let temp = parent.join(format!(".port-folders-{}-{nanos}.tmp", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|_| io_error())?;
            file.write_all(text.as_bytes()).map_err(|_| io_error())?;
            file.sync_all().map_err(|_| io_error())?;
            drop(file);
            // Windows readers may briefly hold the destination open.
            for attempt in 0..5 {
                match fs::rename(&temp, path) {
                    Ok(()) => return Ok(()),
                    Err(error)
                        if cfg!(windows)
                            && error.kind() == std::io::ErrorKind::PermissionDenied
                            && attempt < 4 =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => return Err(io_error()),
                }
            }
            Err(io_error())
        })();
        let _ = fs::remove_file(temp);
        result
    }
}

/// Settings writes are read-modify-write; one at a time.
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());
/// `prepare` and `launch` run one at a time; `port-status` and `stop` stay free.
static PORT_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub(crate) struct Busy;
impl Busy {
    pub(crate) fn take() -> Result<Self, String> {
        if PORT_BUSY.swap(true, Ordering::SeqCst) {
            return Err(
                "PORT_BUSY: BO2Rust is still building or starting. Wait for it to finish".into(),
            );
        }
        Ok(Self)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        PORT_BUSY.store(false, Ordering::SeqCst);
    }
}

/// The CLI bridge plus where this desktop keeps port folders and where the CLI keeps
/// port assets (`D/ports/<id>/assets`, D = the CLI's data directory).
pub(crate) struct Ports {
    pub bridge: CliBridge,
    pub data: PathBuf,
    pub bounds: Bounds,
}

impl Ports {
    pub(crate) fn locate() -> Result<Self, String> {
        let bridge = CliBridge::locate()?;
        // Same rule as the CLI: the debug fixture override, else LOCALAPPDATA/nosblox.
        let data = match &bridge.data {
            Some(data) => data.clone(),
            None => PathBuf::from(
                std::env::var_os("LOCALAPPDATA")
                    .ok_or_else(|| "IO: the local app data folder is unavailable".to_string())?,
            )
            .join("nosblox"),
        };
        if !data.is_absolute() {
            return Err("PATH_REQUIRED: the data directory must be absolute".into());
        }
        Ok(Self {
            bridge,
            data,
            bounds: Bounds::default(),
        })
    }
    fn settings_path(&self) -> PathBuf {
        self.data.join("desktop").join(SETTINGS_FILE)
    }
    fn saved(&self) -> Result<Folders, String> {
        Folders::load(&self.settings_path())
    }

    /// `{"source","gameDir","assetsDir"}`: the saved folders (null when not chosen)
    /// and where the player copies `profile.json` and `transform.json`.
    pub(crate) fn folders(&self, package: &str) -> Result<String, String> {
        let package = port_package(package)?;
        let folders = self.saved()?;
        let assets = self.data.join("ports").join(package).join("assets");
        Ok(format!(
            r#"{{"source":{},"gameDir":{},"assetsDir":{}}}"#,
            json_string(folders.source.as_deref())?,
            json_string(folders.game_dir.as_deref())?,
            json_string(Some(&assets))?
        ))
    }

    /// Saves one folder (`source` or `gameDir`) after admitting it.
    pub(crate) fn set_folder(
        &self,
        package: &str,
        kind: &str,
        raw: &str,
    ) -> Result<String, String> {
        port_package(package)?;
        let path = port_folder(raw)?;
        let _lock = SETTINGS_LOCK.lock().map_err(|_| io_error())?;
        // An unreadable settings file is replaced rather than blocking the fix.
        let mut folders = self.saved().unwrap_or_default();
        match kind {
            "source" => folders.source = Some(path),
            "gameDir" => folders.game_dir = Some(path),
            _ => {
                return Err(
                    "UNKNOWN_FOLDER: choose the BO2Rust folder or the Black Ops 2 folder".into(),
                )
            }
        }
        folders.save(&self.settings_path())?;
        self.folders(package)
    }

    /// The saved Black Ops 2 folder while it still exists. A folder that is gone is
    /// left out, so port-status reports the files as not found.
    fn game_dir(&self) -> Result<Option<PathBuf>, String> {
        Ok(self
            .saved()?
            .game_dir
            .filter(|dir| existing_dir(dir).is_ok()))
    }

    pub(crate) fn status(&self, package: &str) -> Result<String, String> {
        let args = status_args(package, self.game_dir()?.as_deref())?;
        self.bridge.run_bounded(args, Some(self.bounds.status))
    }

    /// Builds (first call) or approves (second call, with the checked outputs).
    pub(crate) fn prepare(
        &self,
        package: &str,
        confirmed: bool,
        approve_native: bool,
        approved: Option<Vec<Output>>,
    ) -> Result<String, String> {
        port_package(package)?;
        let source = self.saved()?.source.ok_or_else(|| {
            "SOURCE_REQUIRED: choose your BO2Rust folder before building".to_string()
        })?;
        let args = prepare_args(package, &source, confirmed, approve_native)?;
        let checked = if approve_native {
            // The approval is for the files the player saw: refuse if the CLI now
            // reports any other outputs (the contract has no expected-hash flag).
            let checked = approved_outputs(approved)?;
            let status = self.status(package)?;
            if outputs_at(&status, "/runtime/outputs")? != checked {
                return Err(approval_changed());
            }
            Some(checked)
        } else {
            None
        };
        let result = self.bridge.run_bounded(args, Some(self.bounds.prepare))?;
        if let Some(checked) = checked {
            if outputs_at(&result, "/outputs")? != checked {
                return Err(approval_changed());
            }
        }
        Ok(result)
    }

    pub(crate) fn launch(&self, package: &str, confirmed: bool) -> Result<String, String> {
        port_package(package)?;
        let game_dir = self.saved()?.game_dir;
        let args = launch_args(package, game_dir.as_deref(), confirmed)?;
        self.bridge.run_bounded(args, Some(self.bounds.launch))
    }

    pub(crate) fn stop(&self, package: &str) -> Result<String, String> {
        self.bridge
            .run_bounded(stop_args(package)?, Some(self.bounds.stop))
    }
}

/// Runs off the async runtime, so a long build never blocks other commands.
async fn blocking(
    task: impl FnOnce() -> Result<String, String> + Send + 'static,
) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| format!("CLI_TASK: {e}"))?
        .map(Response::new)
}

#[tauri::command]
pub(crate) async fn port_status(package: String) -> Result<Response, String> {
    blocking(move || Ports::locate()?.status(&package)).await
}
#[tauri::command]
pub(crate) async fn port_folders_get(package: String) -> Result<Response, String> {
    blocking(move || Ports::locate()?.folders(&package)).await
}
#[tauri::command]
pub(crate) async fn port_folder_set(
    package: String,
    kind: String,
    path: String,
) -> Result<Response, String> {
    blocking(move || Ports::locate()?.set_folder(&package, &kind, &path)).await
}
#[tauri::command]
pub(crate) async fn port_prepare(
    package: String,
    confirmed: bool,
    approve_native: bool,
    approved: Option<Vec<Output>>,
) -> Result<Response, String> {
    blocking(move || {
        let _busy = Busy::take()?;
        Ports::locate()?.prepare(&package, confirmed, approve_native, approved)
    })
    .await
}
#[tauri::command]
pub(crate) async fn port_launch(package: String, confirmed: bool) -> Result<Response, String> {
    blocking(move || {
        let _busy = Busy::take()?;
        Ports::locate()?.launch(&package, confirmed)
    })
    .await
}
#[tauri::command]
pub(crate) async fn port_stop(package: String) -> Result<Response, String> {
    blocking(move || Ports::locate()?.stop(&package)).await
}

#[cfg(test)]
#[path = "ports_tests.rs"]
mod tests;
