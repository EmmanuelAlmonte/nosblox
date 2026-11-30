//! Stable launch paths for local-dev ports (proposed ports-m4.md amendment,
//! 2026-11-30).
//!
//! Windows Firewall app rules match an executable by its path. Each rev is built
//! into its own `D/ports/<package>/runtime/<rev>/` (the cargo `--target-dir`), so
//! every repin used to be a new path and a new firewall prompt. Sessions therefore
//! launch from one rev-independent folder, `D/ports/<package>/active/`, which holds
//! a copy of the approved outputs of the rev being launched at the same relative
//! paths (`active/release/t6-session.exe`), plus `active.json` naming that rev.
//!
//! [`sync`] makes the folder match: per output it keeps a file whose size and
//! SHA-256 already equal the approved ones, else copies the build output into a
//! create-new temporary file in the same folder, fsyncs it, checks its size and
//! SHA-256 against the approved hash and renames it over the old file. A link or
//! other non-file at an output path is removed first. It refuses while a session
//! runs (the files are in use) and never writes in place. The session host then
//! locks and hashes every active file again before anything starts
//! (`session::sys::lock_outputs`), so a session never runs bytes that are not the
//! approved ones, whatever happened to this folder in between.
use super::session::{self, Layout, RuntimeOutput};
use crate::{Error, Result, catalog::Package, trust::NativeArtifact, util};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const ACTIVE_DIR: &str = "active";
pub const MANIFEST_FILE: &str = "active.json";
pub const SCHEMA: &str = "nosblox-port-active/v1";
/// How long a replace waits for a just-ended session's handles to close.
const REPLACE_WAIT: Duration = Duration::from_secs(5);
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const TEMP_PREFIX: &str = ".nosblox-";
const TEMP_SUFFIX: &str = ".tmp";

/// `active.json`: the rev whose approved outputs the folder holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveManifest {
    pub schema: String,
    pub package: String,
    pub rev: String,
    pub outputs: Vec<RuntimeOutput>,
}

/// What [`sync`] did.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub dir: PathBuf,
    pub rev: String,
    /// Outputs copied from the rev's build folder.
    pub copied: Vec<String>,
    /// Outputs that already had the approved bytes.
    pub kept: Vec<String>,
}

/// The launch folder as `port-status` shows it. Read-only; hashes nothing.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveStatus {
    /// As sessions spell it when they launch (the path a firewall rule names).
    pub dir: PathBuf,
    /// From `active.json`; null before the first sync.
    pub rev: Option<String>,
    /// `active.json` names the pinned rev with exactly its recorded outputs and every
    /// file is there with its recorded size. Launch still hashes every file.
    pub current: bool,
    /// Where each output is launched from.
    pub files: Vec<PathBuf>,
}

/// `D/ports/<package>/active`.
pub fn dir(layout: &Layout) -> PathBuf {
    layout.port_dir().join(ACTIVE_DIR)
}

/// The launch folder spelled like `runtime_dir` (`<port dir>/runtime/<rev>`).
pub fn root_of(runtime_dir: &Path) -> Result<PathBuf> {
    runtime_dir
        .parent()
        .filter(|parent| parent.file_name() == Some("runtime".as_ref()))
        .and_then(Path::parent)
        .map(|port| port.join(ACTIVE_DIR))
        .ok_or_else(|| {
            Error::new(
                "PORT_LAYOUT",
                "The runtime folder is not <port>/runtime/<rev>",
            )
        })
}

/// Reads `active.json`. Absent means never synced.
pub fn read_manifest(layout: &Layout) -> Result<Option<ActiveManifest>> {
    let path = dir(layout).join(MANIFEST_FILE);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    let path = util::safe_join(
        &layout.data_dir,
        &format!("ports/{}/{ACTIVE_DIR}/{MANIFEST_FILE}", layout.package),
    )?;
    util::reject_link(&path)?;
    let file = fs::File::open(&path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_MANIFEST_BYTES {
        return Err(Error::new(
            "ACTIVE_INVALID",
            "active.json is not a small file",
        ));
    }
    let mut bytes = vec![];
    file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes)?;
    let manifest: ActiveManifest = serde_json::from_slice(&bytes)
        .map_err(|error| Error::new("ACTIVE_INVALID", format!("active.json: {error}")))?;
    if manifest.schema != SCHEMA || manifest.package != layout.package {
        return Err(Error::new(
            "ACTIVE_INVALID",
            "active.json names another schema or package",
        ));
    }
    Ok(Some(manifest))
}

/// Builds the launch folder from the manifest's pinned, built and approved rev
/// (after `prepare`). Refused while a session runs.
pub fn activate(package: &Package, data_dir: &Path) -> Result<SyncReport> {
    let port = session::port_of(package)?;
    let layout = Layout::new(data_dir, &package.id)?;
    let record = session::read_runtime(&layout, port)?;
    let runtime_dir = session::verify_outputs(&layout, &record)?;
    let artifacts: Vec<_> = record
        .outputs
        .iter()
        .map(|output| session::output_artifact(port, output))
        .collect();
    sync(
        &layout,
        &record.rev,
        &runtime_dir,
        &record.outputs,
        &artifacts,
    )
}

/// Makes `active/` hold exactly the approved `outputs` of `rev`, copied from
/// `runtime_dir`. Every output must have its approval in `artifacts` (same size
/// and SHA-256), approved and not revoked.
pub fn sync(
    layout: &Layout,
    rev: &str,
    runtime_dir: &Path,
    outputs: &[RuntimeOutput],
    artifacts: &[NativeArtifact],
) -> Result<SyncReport> {
    if outputs.is_empty()
        || outputs.len() != artifacts.len()
        || outputs.iter().zip(artifacts).any(|(output, artifact)| {
            output.size != artifact.size || output.sha256 != artifact.sha256
        })
    {
        return Err(Error::new(
            "ACTIVE_INVALID",
            "The outputs to launch do not match their approvals",
        ));
    }
    // Revocation is checked for every hash before approvals (trust.rs).
    session::check_approved(&layout.data_dir, artifacts)?;
    let port_dir = layout.port_dir();
    crate::cache::reject_link_chain(&port_dir)?;
    let _lock = util::installation_lock(&port_dir)?;
    if let Some(id) = session::running_session(layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is running from the launch folder; stop it with `nosblox stop {}` first",
                layout.package
            ),
        ));
    }
    let root = make_dir(layout, ACTIVE_DIR)?;
    let manifest_path = root.join(MANIFEST_FILE);
    let mut report = SyncReport {
        dir: dir(layout),
        rev: rev.to_owned(),
        copied: vec![],
        kept: vec![],
    };
    let mut todo = vec![];
    for output in outputs {
        let dest = output_path(layout, &output.path)?;
        if holds(&dest, output)? {
            report.kept.push(output.path.clone());
        } else {
            todo.push((output, dest));
        }
    }
    let wanted = ActiveManifest {
        schema: SCHEMA.into(),
        package: layout.package.clone(),
        rev: rev.to_owned(),
        outputs: outputs.to_vec(),
    };
    if !todo.is_empty() {
        // Until every file is in place the folder names no rev.
        match fs::remove_file(&manifest_path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    for (output, dest) in todo {
        let source = util::safe_join(runtime_dir, &output.path)?;
        copy_verified(&source, &dest, output)?;
        report.copied.push(output.path.clone());
    }
    remove_temps(&root, outputs);
    if read_manifest(layout).ok().flatten().as_ref() != Some(&wanted) {
        util::atomic_write(&manifest_path, &serde_json::to_vec_pretty(&wanted)?)?;
    }
    Ok(report)
}

/// The host's check after it locked and hashed the active files: `active.json`
/// names the planned rev and outputs.
pub fn check_manifest(layout: &Layout, rev: &str, outputs: &[RuntimeOutput]) -> Result<()> {
    match read_manifest(layout)? {
        Some(manifest) if manifest.rev == rev && manifest.outputs == outputs => Ok(()),
        _ => Err(Error::new(
            "RUNTIME_CHANGED",
            format!("The launch folder does not hold rev {rev}; launch again to update it"),
        )),
    }
}

/// `port-status`: read-only, hashes nothing.
pub fn status(
    layout: &Layout,
    pinned_rev: &str,
    recorded: Option<&[RuntimeOutput]>,
) -> ActiveStatus {
    // Spelled as sessions launch it (session.rs `child_path`), the path a firewall
    // rule names: canonical, without a verbatim prefix.
    let root = layout
        .port_dir()
        .canonicalize()
        .ok()
        .and_then(|port| util::ordinary_child_path(&port).ok())
        .map_or_else(|| dir(layout), |port| port.join(ACTIVE_DIR));
    let manifest = read_manifest(layout).ok().flatten();
    let paths: Vec<&str> = match (recorded, &manifest) {
        (Some(outputs), _) => outputs.iter().map(|o| o.path.as_str()).collect(),
        (None, Some(manifest)) => manifest.outputs.iter().map(|o| o.path.as_str()).collect(),
        (None, None) => vec![],
    };
    let files: Vec<PathBuf> = paths
        .iter()
        .filter_map(|path| super::prepared::join_rel(&root, path).ok())
        .collect();
    let current = match (&manifest, recorded) {
        (Some(manifest), Some(outputs)) => {
            manifest.rev == pinned_rev
                && manifest.outputs == outputs
                && outputs.iter().zip(&files).all(|(output, path)| {
                    fs::symlink_metadata(path)
                        .is_ok_and(|meta| meta.is_file() && meta.len() == output.size)
                })
        }
        _ => false,
    };
    ActiveStatus {
        dir: root,
        rev: manifest.map(|manifest| manifest.rev),
        current,
        files,
    }
}

/// `D/ports/<package>/<rel>` as a folder (user-only on Unix), links refused.
fn make_dir(layout: &Layout, rel: &str) -> Result<PathBuf> {
    let path = util::safe_join(&layout.port_dir(), rel)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(Error::new(
                "PORT_LAYOUT",
                format!("{} is not a folder", path.display()),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&path)?;
            }
            #[cfg(not(unix))]
            fs::create_dir(&path)?;
        }
        Err(error) => return Err(error.into()),
    }
    util::safe_join(&layout.port_dir(), rel)
}

/// The active path of one output; its folders are created, the file is not checked.
fn output_path(layout: &Layout, rel: &str) -> Result<PathBuf> {
    util::validate_rel(rel)?;
    let mut folder = ACTIVE_DIR.to_owned();
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    for part in parts {
        folder = format!("{folder}/{part}");
        make_dir(layout, &folder)?;
    }
    Ok(make_dir(layout, &folder)?.join(name))
}

/// True when `dest` is a regular file with the output's size and SHA-256. A link
/// or other non-file there is removed (a folder is refused).
fn holds(dest: &Path, output: &RuntimeOutput) -> Result<bool> {
    let meta = match fs::symlink_metadata(dest) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if util::reject_link(dest).is_err() || !meta.is_file() {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            return Err(Error::new(
                "PORT_LAYOUT",
                format!("{} is a folder, not a launch file", dest.display()),
            ));
        }
        fs::remove_file(dest).or_else(|_| fs::remove_dir(dest))?;
        return Ok(false);
    }
    Ok(meta.len() == output.size && util::sha256_file(dest)? == output.sha256)
}

fn copy_verified(source: &Path, dest: &Path, output: &RuntimeOutput) -> Result<()> {
    util::reject_link(source)?;
    let mut from = fs::File::open(source)?;
    if !from.metadata()?.is_file() {
        return Err(Error::new(
            "RUNTIME_CHANGED",
            format!("{} is not a regular file", output.path),
        ));
    }
    let parent = dest
        .parent()
        .ok_or_else(|| Error::new("PATH_ESCAPE", "Missing parent"))?;
    let temp = parent.join(format!("{TEMP_PREFIX}{}{TEMP_SUFFIX}", util::unique_id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // Executable and user-only, like the rest of the data folder (macos.md). A byte
    // copy keeps the embedded (ad-hoc) code signature; the new inode avoids the
    // kernel's cached signature of the file it replaces.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o700);
    }
    let result = (|| -> Result<()> {
        let mut to = options.open(&temp)?;
        io::copy(&mut from, &mut to)?;
        to.flush()?;
        to.sync_all()?;
        drop(to);
        let size = fs::symlink_metadata(&temp)?.len();
        let sha256 = util::sha256_file(&temp)?;
        if size != output.size || sha256 != output.sha256 {
            return Err(Error::new(
                "RUNTIME_CHANGED",
                format!(
                    "{} is not the approved build (approved {} bytes, sha256 {}; copied {size} bytes, sha256 {sha256}). Nothing was launched; rebuild and approve again with `nosblox prepare`.",
                    output.path, output.size, output.sha256
                ),
            ));
        }
        replace(&temp, dest)?;
        #[cfg(unix)]
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Renames over the old file; a just-ended session may hold it for a moment.
fn replace(temp: &Path, dest: &Path) -> Result<()> {
    let deadline = Instant::now() + REPLACE_WAIT;
    loop {
        match util::atomic_replace(temp, dest) {
            Ok(()) => return Ok(()),
            Err(error) if error.code == "ATOMIC_REPLACE" && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => {
                return Err(Error::new(
                    "ACTIVE_IN_USE",
                    format!(
                        "Cannot replace {}; a program may still be running it ({error})",
                        dest.display()
                    ),
                ));
            }
        }
    }
}

/// Leftover temporary files of an interrupted sync, in the folders of `outputs`.
fn remove_temps(root: &Path, outputs: &[RuntimeOutput]) {
    let mut folders = vec![root.to_owned()];
    for output in outputs {
        if let Ok(path) = super::prepared::join_rel(root, &output.path)
            && let Some(parent) = path.parent()
            && !folders.iter().any(|folder| folder == parent)
        {
            folders.push(parent.to_owned());
        }
    }
    for folder in folders {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let temp = name
                .to_str()
                .is_some_and(|name| name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX));
            if temp && entry.file_type().is_ok_and(|kind| kind.is_file()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}
