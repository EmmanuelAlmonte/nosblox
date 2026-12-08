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
//!
//! macOS: the windowed client also runs from an app bundle in the same folder,
//! `active/<Name>.app/Contents/MacOS/<client>` with its `Info.plist` ([`AppBundle`]).
//! The system treats a process as an app only when its executable sits in a bundle,
//! and computer-use agents list apps only, so a bare `t6-client` window could not be
//! seen or clicked. The bundle's executable is one more verified copy of the same
//! approved output; the original stays at its output path for the other roles. The
//! bundle path is fixed per package, like every other launch path. Nothing is
//! code-signed: the copy keeps the build's own embedded signature.
use super::session::{self, Layout, RuntimeOutput};
use crate::{
    Error, Result,
    catalog::{self, Package, Port},
    trust::NativeArtifact,
    util,
};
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
/// How long a replace waits for a just-ended session's handles to close (Windows).
#[cfg(windows)]
const REPLACE_WAIT: Duration = Duration::from_secs(5);
/// How long one create, rename or removal inside the launch folder waits while macOS
/// assesses a just-launched app bundle ([`while_assessed`]). Measured on macOS 26
/// with the test fixture: each refusal ended within 125 ms (17 refusals, 12 to 125
/// ms, also under full-workspace test load). The real client is far larger than the
/// fixture and syspolicyd assesses launches one after another, so the bound allows
/// several long assessments in a row and still ends a stuck sync quickly.
const ASSESS_WAIT: Duration = Duration::from_secs(10);
const ASSESS_POLL: Duration = Duration::from_millis(20);
/// `EPERM` (macOS).
const EPERM: i32 = 1;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const TEMP_PREFIX: &str = ".nosblox-";
const TEMP_SUFFIX: &str = ".tmp";
/// Whether this build runs the windowed client from an app bundle (macOS only).
pub const APP_BUNDLES: bool = cfg!(target_os = "macos");
/// `CFBundleIdentifier` is this prefix plus the package id.
pub const BUNDLE_ID_PREFIX: &str = "dev.nosblox.port.";
/// Apple Silicon Macs start at macOS 11.
const MIN_MACOS: &str = "11.0";
const MAX_PLIST_BYTES: u64 = 64 * 1024;

/// The app bundle the windowed client runs from on macOS. Every path is relative to
/// the launch folder and fixed by the package id and the output, never by a rev.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBundle {
    /// The runtime output the bundle runs (`release/t6-client`).
    pub output: String,
    /// `BO2Rust.app`.
    pub dir: String,
    /// `BO2Rust.app/Contents/MacOS/t6-client`.
    pub executable: String,
    /// `BO2Rust.app/Contents/Info.plist`.
    pub info_plist: String,
    /// `dev.nosblox.port.bo2rust`.
    pub identifier: String,
    /// `BO2Rust`: `CFBundleName`, `CFBundleDisplayName` and the folder's stem.
    pub name: String,
}

impl AppBundle {
    /// The bundle of `package` that runs `output`. Portable: tests build it anywhere.
    pub fn new(package: &str, output: &str) -> Result<Self> {
        util::validate_rel(output)?;
        if package.is_empty()
            || !package
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(Error::new(
                "PORT_LAYOUT",
                format!("{package:?} cannot name an app bundle"),
            ));
        }
        let file = output.rsplit('/').next().unwrap_or(output);
        let name = bundle_name(package);
        let dir = format!("{name}.app");
        let bundle = Self {
            output: output.to_owned(),
            executable: format!("{dir}/Contents/MacOS/{file}"),
            info_plist: format!("{dir}/Contents/Info.plist"),
            identifier: format!("{BUNDLE_ID_PREFIX}{package}"),
            name,
            dir,
        };
        util::validate_rel(&bundle.executable)?;
        Ok(bundle)
    }

    /// The executable's file name (`CFBundleExecutable`).
    pub fn file_name(&self) -> &str {
        self.executable.rsplit('/').next().unwrap_or_default()
    }

    /// `Contents/Info.plist`: a regular app (no `LSUIElement` or `LSBackgroundOnly`),
    /// so the system lists its window like any other app's.
    pub fn plist(&self) -> String {
        let string = |key: &str, value: &str| {
            format!(
                "\t<key>{key}</key>\n\t<string>{}</string>\n",
                xml_escape(value)
            )
        };
        let mut text = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n<dict>\n",
        ));
        text += &string("CFBundleDisplayName", &self.name);
        text += &string("CFBundleExecutable", self.file_name());
        text += &string("CFBundleIdentifier", &self.identifier);
        text += &string("CFBundleInfoDictionaryVersion", "6.0");
        text += &string("CFBundleName", &self.name);
        text += &string("CFBundlePackageType", "APPL");
        text += &string("LSMinimumSystemVersion", MIN_MACOS);
        text += "\t<key>NSHighResolutionCapable</key>\n\t<true/>\n";
        text += "</dict>\n</plist>\n";
        text
    }
}

/// The bundle's display name: the game's own spelling where nosblox knows it, else
/// the package id. Fixed per package so the bundle path never changes.
pub fn bundle_name(package: &str) -> String {
    match package {
        "bo2rust" => "BO2Rust".to_owned(),
        other => other.to_owned(),
    }
}

/// The client window's bundle when `macos`: the output the manifest's client role
/// (`catalog::SLOT_ROLE`) runs. The lobby host and joiner windows run the same one.
pub fn bundle_for(package: &str, port: &Port, macos: bool) -> Option<AppBundle> {
    if !macos {
        return None;
    }
    let role = port
        .roles
        .iter()
        .find(|role| role.id == catalog::SLOT_ROLE)?;
    AppBundle::new(package, &role.exe.path).ok()
}

/// [`bundle_for`] on this OS: `Some` on macOS only.
pub fn client_bundle(package: &str, port: &Port) -> Option<AppBundle> {
    bundle_for(package, port, APP_BUNDLES)
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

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
    /// macOS: the client window's app bundle (its executable is listed in `copied`
    /// or `kept` by its path in the launch folder). Absent elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_bundle: Option<AppBundle>,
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
    /// macOS: where the client window is launched from, inside its app bundle.
    /// Absent elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<PathBuf>,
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
        client_bundle(&package.id, port).as_ref(),
    )
}

/// Makes `active/` hold exactly the approved `outputs` of `rev`, copied from
/// `runtime_dir`. Every output must have its approval in `artifacts` (same size
/// and SHA-256), approved and not revoked. With `bundle` (macOS, [`client_bundle`])
/// its output gets one more verified copy as the bundle's executable, and the
/// bundle's `Info.plist` is written when its bytes differ.
pub fn sync(
    layout: &Layout,
    rev: &str,
    runtime_dir: &Path,
    outputs: &[RuntimeOutput],
    artifacts: &[NativeArtifact],
    bundle: Option<&AppBundle>,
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
    // Rebuilt from the package and output, so only the fixed bundle path is written.
    let bundle = match bundle {
        Some(bundle) => {
            let bundle = AppBundle::new(&layout.package, &bundle.output)?;
            let output = outputs
                .iter()
                .find(|output| output.path == bundle.output)
                .ok_or_else(|| {
                    Error::new(
                        "ACTIVE_INVALID",
                        format!(
                            "The app bundle's {} is not a recorded output",
                            bundle.output
                        ),
                    )
                })?;
            Some((bundle, output))
        }
        None => None,
    };
    // Revocation is checked for every hash before approvals (trust.rs).
    session::check_runtime_blocklist(&layout.data_dir, artifacts)?;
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
        app_bundle: bundle.as_ref().map(|(bundle, _)| bundle.clone()),
    };
    // Each launch file: its path in the launch folder and the output it holds.
    let mut files: Vec<(&str, &RuntimeOutput)> = outputs
        .iter()
        .map(|output| (output.path.as_str(), output))
        .collect();
    if let Some((bundle, output)) = &bundle {
        files.push((bundle.executable.as_str(), *output));
    }
    let mut todo = vec![];
    for (rel, output) in &files {
        let dest = output_path(layout, rel)?;
        if holds(&dest, output)? {
            report.kept.push((*rel).to_owned());
        } else {
            todo.push((*rel, *output, dest));
        }
    }
    let plist = match &bundle {
        Some((bundle, _)) => {
            let path = output_path(layout, &bundle.info_plist)?;
            let text = bundle.plist();
            let current = holds_text(&path, &text)?;
            Some((path, text, current))
        }
        None => None,
    };
    let wanted = ActiveManifest {
        schema: SCHEMA.into(),
        package: layout.package.clone(),
        rev: rev.to_owned(),
        outputs: outputs.to_vec(),
    };
    if !todo.is_empty() || plist.as_ref().is_some_and(|(_, _, current)| !current) {
        // Until every file is in place the folder names no rev.
        match fs::remove_file(&manifest_path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    for (rel, output, dest) in todo {
        let source = util::safe_join(runtime_dir, &output.path)?;
        copy_verified(&source, &dest, output)?;
        report.copied.push(rel.to_owned());
    }
    if let Some((path, text, false)) = &plist {
        write_in_bundle(path, text.as_bytes())?;
    }
    let mut rels: Vec<&str> = files.iter().map(|(rel, _)| *rel).collect();
    if let Some((bundle, _)) = &bundle {
        rels.push(&bundle.info_plist);
    }
    remove_temps(&root, &rels);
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

/// The host's check of a bundle's `Info.plist` at `path` (below the launch folder):
/// a regular file holding exactly [`AppBundle::plist`].
pub fn check_plist(path: &Path, bundle: &AppBundle) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    let wanted = bundle.plist();
    if !meta.is_file() || meta.len() != wanted.len() as u64 || fs::read(path)? != wanted.as_bytes()
    {
        return Err(Error::new(
            "RUNTIME_CHANGED",
            format!(
                "{} changed after the launch folder was updated; launch again to update it",
                bundle.info_plist
            ),
        ));
    }
    Ok(())
}

/// `port-status`: read-only, hashes nothing. `bundle`: [`client_bundle`].
pub fn status(
    layout: &Layout,
    pinned_rev: &str,
    recorded: Option<&[RuntimeOutput]>,
    bundle: Option<&AppBundle>,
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
    let sized = |path: &Path, size: u64| {
        fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == size)
    };
    let app = bundle.and_then(|bundle| super::prepared::join_rel(&root, &bundle.executable).ok());
    let current = match (&manifest, recorded) {
        (Some(manifest), Some(outputs)) => {
            manifest.rev == pinned_rev
                && manifest.outputs == outputs
                && outputs
                    .iter()
                    .zip(&files)
                    .all(|(output, path)| sized(path, output.size))
                && bundle.is_none_or(|bundle| {
                    outputs
                        .iter()
                        .find(|output| output.path == bundle.output)
                        .zip(app.as_ref())
                        .is_some_and(|(output, app)| sized(app, output.size))
                        && super::prepared::join_rel(&root, &bundle.info_plist)
                            .is_ok_and(|plist| sized(&plist, bundle.plist().len() as u64))
                })
        }
        _ => false,
    };
    ActiveStatus {
        dir: root,
        rev: manifest.map(|manifest| manifest.rev),
        current,
        files,
        app,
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
        remove_non_file(dest)?;
        return Ok(false);
    }
    Ok(meta.len() == output.size && util::sha256_file(dest)? == output.sha256)
}

/// True when `dest` is a regular file holding exactly `text`. A link or other
/// non-file there is removed (a folder is refused), like [`holds`].
fn holds_text(dest: &Path, text: &str) -> Result<bool> {
    let meta = match fs::symlink_metadata(dest) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if util::reject_link(dest).is_err() || !meta.is_file() {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            return Err(Error::new(
                "PORT_LAYOUT",
                format!("{} is a folder, not a file", dest.display()),
            ));
        }
        remove_non_file(dest)?;
        return Ok(false);
    }
    if meta.len() != text.len() as u64 || meta.len() > MAX_PLIST_BYTES {
        return Ok(false);
    }
    Ok(fs::read(dest)? == text.as_bytes())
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
        let mut to = while_assessed(dest, APP_BUNDLES, ASSESS_WAIT, || options.open(&temp))?;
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
#[cfg(windows)]
fn replace(temp: &Path, dest: &Path) -> Result<()> {
    let deadline = Instant::now() + REPLACE_WAIT;
    loop {
        match util::atomic_replace(temp, dest) {
            Ok(()) => return Ok(()),
            Err(error) if error.code == "ATOMIC_REPLACE" && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(in_use(dest, error)),
        }
    }
}

/// Renames over the old file. `util::atomic_replace` is a plain rename here; it is
/// called directly to keep the errno that [`while_assessed`] retries on.
#[cfg(not(windows))]
fn replace(temp: &Path, dest: &Path) -> Result<()> {
    while_assessed(dest, APP_BUNDLES, ASSESS_WAIT, || fs::rename(temp, dest))
        .map_err(|error| in_use(dest, error))
}

fn in_use(dest: &Path, error: Error) -> Error {
    if error.code == "ACTIVE_IN_USE" {
        return error;
    }
    Error::new(
        "ACTIVE_IN_USE",
        format!(
            "Cannot replace {}; a program may still be running it ({error})",
            dest.display()
        ),
    )
}

/// Runs `op`, one create, rename or removal of `path`, again while macOS refuses it.
///
/// When a program starts from an app bundle, syspolicyd registers the bundle for
/// protection and assesses the executable (Gatekeeper and XProtect). Until that
/// assessment ends, creating, renaming or removing a file inside the bundle fails
/// with `EPERM`, even for its owner. Measured on macOS 26: the refusal ends by
/// itself within about 125 ms, right when syspolicyd logs the bundle's
/// `evaluateScanResult`, and no permission prompt appears. Only `EPERM` and only on
/// macOS (`macos`) is retried, up to `wait`; then the sync stops with
/// `ACTIVE_IN_USE`. Every other error returns at once.
fn while_assessed<T>(
    path: &Path,
    macos: bool,
    wait: Duration,
    mut op: impl FnMut() -> io::Result<T>,
) -> Result<T> {
    let deadline = Instant::now() + wait;
    loop {
        match op() {
            Err(error) if macos && error.raw_os_error() == Some(EPERM) => {
                if Instant::now() >= deadline {
                    return Err(Error::new(
                        "ACTIVE_IN_USE",
                        format!(
                            "macOS refused to change {} for {} ms; it may still be checking the app this file belongs to ({error}). Nothing was launched; try again in a moment.",
                            path.display(),
                            wait.as_millis()
                        ),
                    ));
                }
                std::thread::sleep(ASSESS_POLL);
            }
            result => return result.map_err(Error::from),
        }
    }
}

/// Removes the link or other non-file at a launch path ([`holds`], [`holds_text`]).
fn remove_non_file(dest: &Path) -> Result<()> {
    while_assessed(dest, APP_BUNDLES, ASSESS_WAIT, || {
        fs::remove_file(dest).or_else(|_| fs::remove_dir(dest))
    })
}

/// `util::atomic_write` for a file inside the app bundle (`Info.plist`): the same
/// create-new temporary file, fsync, rename and folder fsync, each create and rename
/// retried by [`while_assessed`].
fn write_in_bundle(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::new("PATH_ESCAPE", "Missing parent"))?;
    util::reject_link(parent)?;
    let temp = parent.join(format!("{TEMP_PREFIX}{}{TEMP_SUFFIX}", util::unique_id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let result = (|| -> Result<()> {
        let mut file = while_assessed(path, APP_BUNDLES, ASSESS_WAIT, || options.open(&temp))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace(&temp, path)?;
        #[cfg(unix)]
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Leftover temporary files of an interrupted sync, in the folders of `files`
/// (paths in the launch folder).
fn remove_temps(root: &Path, files: &[&str]) {
    let mut folders = vec![root.to_owned()];
    for rel in files {
        if let Ok(path) = super::prepared::join_rel(root, rel)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_layout_is_fixed_by_package_and_output() {
        let bundle = AppBundle::new("bo2rust", "release/t6-client").unwrap();
        assert_eq!(bundle.dir, "BO2Rust.app");
        assert_eq!(bundle.executable, "BO2Rust.app/Contents/MacOS/t6-client");
        assert_eq!(bundle.info_plist, "BO2Rust.app/Contents/Info.plist");
        assert_eq!(bundle.identifier, "dev.nosblox.port.bo2rust");
        assert_eq!(bundle.name, "BO2Rust");
        assert_eq!(bundle.file_name(), "t6-client");
        let other = AppBundle::new("open-ttd", "bin/openttd").unwrap();
        assert_eq!(other.executable, "open-ttd.app/Contents/MacOS/openttd");
        assert_eq!(other.identifier, "dev.nosblox.port.open-ttd");
        for (package, output) in [
            ("", "release/t6-client"),
            ("BO2Rust", "release/t6-client"),
            ("bo2_rust", "release/t6-client"),
            ("bo2rust", "../t6-client"),
            ("bo2rust", "/release/t6-client"),
        ] {
            assert!(
                AppBundle::new(package, output).is_err(),
                "{package} {output}"
            );
        }
    }

    #[test]
    fn the_plist_is_a_regular_app_with_escaped_values() {
        let text = AppBundle::new("bo2rust", "release/t6-client")
            .unwrap()
            .plist();
        assert_eq!(
            text,
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                "<plist version=\"1.0\">\n<dict>\n",
                "\t<key>CFBundleDisplayName</key>\n\t<string>BO2Rust</string>\n",
                "\t<key>CFBundleExecutable</key>\n\t<string>t6-client</string>\n",
                "\t<key>CFBundleIdentifier</key>\n\t<string>dev.nosblox.port.bo2rust</string>\n",
                "\t<key>CFBundleInfoDictionaryVersion</key>\n\t<string>6.0</string>\n",
                "\t<key>CFBundleName</key>\n\t<string>BO2Rust</string>\n",
                "\t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n",
                "\t<key>LSMinimumSystemVersion</key>\n\t<string>11.0</string>\n",
                "\t<key>NSHighResolutionCapable</key>\n\t<true/>\n",
                "</dict>\n</plist>\n",
            )
        );
        let odd = AppBundle::new("bo2rust", "release/a&b'c").unwrap();
        assert!(odd.plist().contains("<string>a&amp;b&apos;c</string>"));
        assert_eq!(xml_escape("<\"x\">"), "&lt;&quot;x&quot;&gt;");
    }

    /// An operation that answers `errno` its first `refusals` times, then succeeds.
    fn refused(errno: i32, refusals: usize, calls: &mut usize) -> io::Result<()> {
        *calls += 1;
        if *calls <= refusals {
            Err(io::Error::from_raw_os_error(errno))
        } else {
            Ok(())
        }
    }

    #[test]
    fn a_refusal_while_macos_assesses_the_bundle_is_retried_within_the_bound() {
        let path = Path::new("/x/BO2Rust.app/Contents/MacOS/t6-client");
        let wait = Duration::from_secs(5);
        // EPERM a few times, then the assessment ends: the write goes through.
        let mut calls = 0;
        while_assessed(path, true, wait, || refused(EPERM, 3, &mut calls)).unwrap();
        assert_eq!(calls, 4);

        // Off macOS, and for any other error, nothing is retried.
        let mut calls = 0;
        let error =
            while_assessed(path, false, wait, || refused(EPERM, 3, &mut calls)).unwrap_err();
        assert_eq!((error.code, calls), ("IO", 1));
        let mut calls = 0;
        let error = while_assessed(path, true, wait, || refused(2, 3, &mut calls)).unwrap_err();
        assert_eq!((error.code, calls), ("IO", 1));

        // A refusal that outlasts the bound is a typed error that names macOS.
        let mut calls = 0;
        let started = Instant::now();
        let wait = Duration::from_millis(100);
        let error = while_assessed(path, true, wait, || refused(EPERM, usize::MAX, &mut calls))
            .unwrap_err();
        assert!(started.elapsed() >= wait);
        assert!(calls > 1);
        assert_eq!(error.code, "ACTIVE_IN_USE");
        assert!(
            error.message.contains("macOS") && error.message.contains("t6-client"),
            "{}",
            error.message
        );
        // replace keeps that message instead of blaming a running program.
        let message = error.message.clone();
        assert_eq!(in_use(path, error).message, message);
        assert!(
            in_use(path, Error::new("IO", "x"))
                .message
                .contains("a program may still be running it")
        );
    }
}
