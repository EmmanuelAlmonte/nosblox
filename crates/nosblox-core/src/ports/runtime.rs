//! Port runtime build and native approval (ports-m4.md P4.3).
//!
//! The manifest's pinned commit is exported from a local git checkout with
//! `git archive` (read-only on the checkout), built with the manifest's cargo recipe
//! plus `--offline` (on Windows inside the Visual Studio x64 environment; on macOS
//! with the Xcode tools on the system path), measured into
//! `runtime.json` and approved through the local [`TrustStore`]. The build runs the
//! port's build scripts as the current user: approval is consent, not a sandbox.
//!
//! Layout (slice 1 contract): `D/ports/<package>/runtime/<rev>/` is the cargo
//! `--target-dir`; `runtime.json` there is written atomically after a good build.
use crate::catalog::Package;
use crate::trust::{NativeArtifact, TrustStore};
use crate::util::{self, valid_hash, validate_rel};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = "nosblox-port-runtime/v1";
pub const RECORD_FILE: &str = "runtime.json";
pub const BUILD_LOG: &str = "build.log";
/// BO2Rust's own developer shell selects this toolchain (p40-pin.md G8).
#[cfg(windows)]
pub const RUSTUP_TOOLCHAIN: &str = "stable-x86_64-pc-windows-msvc";
/// Apple Silicon Macs (docs/design/macos.md).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RUSTUP_TOOLCHAIN: &str = "stable-aarch64-apple-darwin";
#[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
pub const RUSTUP_TOOLCHAIN: &str = "stable";
const MAX_EXPORT_ENTRIES: usize = 200_000;
const MAX_EXPORT_BYTES: u64 = 8 << 30;
const MAX_CAPTURE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOutput {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeRecord {
    pub schema: String,
    pub package: String,
    pub rev: String,
    pub outputs: Vec<RuntimeOutput>,
}

/// The validated build recipe of a `local-dev` source port.
#[derive(Clone, Debug)]
pub struct Recipe {
    pub package: String,
    pub git: String,
    pub rev: String,
    pub args: Vec<String>,
    pub outputs: Vec<String>,
}

fn refused(message: impl Into<String>) -> Error {
    Error::new("RUNTIME_RECIPE", message)
}

/// Only `execution: local-dev` source ports with a cargo recipe may be built. The
/// only placeholder a build argument may carry is `{runtime_dir}`.
pub fn recipe(package: &Package) -> Result<Recipe> {
    let port = package
        .port
        .as_ref()
        .ok_or_else(|| Error::new("NOT_A_PORT", format!("{} is not a port", package.id)))?;
    if port.execution != "local-dev" {
        return Err(Error::new(
            "EXECUTION_REFUSED",
            format!(
                "{} is validate-only; only execution local-dev ports are built",
                package.id
            ),
        ));
    }
    if package.id.is_empty()
        || package.id.len() > 64
        || !package
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(refused("Invalid package id"));
    }
    let runtime = &port.runtime;
    if runtime.kind != "source"
        || runtime.build.tool != "cargo"
        || runtime.rev.len() != 40
        || !runtime
            .rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || !runtime.git.starts_with("https://")
    {
        return Err(refused(
            "Expected a source runtime, an https git URL, a 40-hex rev and a cargo build",
        ));
    }
    for arg in &runtime.build.args {
        if arg.contains(['{', '}']) && arg != "{runtime_dir}" {
            return Err(refused(format!("Unknown build placeholder in {arg:?}")));
        }
        if arg.chars().any(char::is_control) {
            return Err(refused("Control character in a build argument"));
        }
    }
    if !runtime
        .build
        .args
        .windows(2)
        .any(|pair| pair[0] == "--target-dir" && pair[1] == "{runtime_dir}")
    {
        return Err(refused("The build must use --target-dir {runtime_dir}"));
    }
    if runtime.build.outputs.is_empty() {
        return Err(refused("The build declares no outputs"));
    }
    let mut outputs = Vec::new();
    for output in &runtime.build.outputs {
        validate_rel(&output.path)?;
        if output.root != "runtime" || outputs.contains(&output.path) {
            return Err(refused(
                "Outputs must be distinct paths under the runtime root",
            ));
        }
        outputs.push(output.path.clone());
    }
    Ok(Recipe {
        package: package.id.clone(),
        git: runtime.git.clone(),
        rev: runtime.rev.clone(),
        args: runtime.build.args.clone(),
        outputs,
    })
}

fn absolute_data_dir(data_dir: &Path) -> Result<()> {
    if !data_dir.is_absolute()
        || data_dir
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Error::new(
            "DATA_DIR",
            "Data directory must be absolute without traversal",
        ));
    }
    Ok(())
}

/// `D/ports/<package>`.
pub fn port_dir(data_dir: &Path, package: &Package) -> Result<PathBuf> {
    absolute_data_dir(data_dir)?;
    let recipe = recipe(package)?;
    Ok(data_dir.join("ports").join(recipe.package))
}

/// `D/ports/<package>/runtime/<rev>`, the cargo `--target-dir` (`{runtime_dir}`).
pub fn runtime_dir(data_dir: &Path, package: &Package) -> Result<PathBuf> {
    let recipe = recipe(package)?;
    Ok(port_dir(data_dir, package)?
        .join("runtime")
        .join(recipe.rev))
}

fn record_path(data_dir: &Path, package: &Package) -> Result<PathBuf> {
    Ok(runtime_dir(data_dir, package)?.join(RECORD_FILE))
}

/// Reads `runtime.json` for the manifest's pinned rev. Absent means not built.
pub fn load_record(data_dir: &Path, package: &Package) -> Result<Option<RuntimeRecord>> {
    let recipe = recipe(package)?;
    let path = record_path(data_dir, package)?;
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    let record: RuntimeRecord =
        util::read_json(&path).map_err(|error| Error::new("INVALID_RUNTIME", error.to_string()))?;
    let paths: Vec<_> = record.outputs.iter().map(|o| &o.path).collect();
    if record.schema != SCHEMA
        || record.package != recipe.package
        || record.rev != recipe.rev
        || paths != recipe.outputs.iter().collect::<Vec<_>>()
        || record
            .outputs
            .iter()
            .any(|o| o.size == 0 || !valid_hash(&o.sha256))
    {
        return Err(Error::new(
            "INVALID_RUNTIME",
            format!("{} does not match the manifest's recipe", path.display()),
        ));
    }
    Ok(Some(record))
}

/// Measures each declared output inside the runtime root (links refused).
pub fn measure(runtime_dir: &Path, outputs: &[String]) -> Result<Vec<RuntimeOutput>> {
    let mut measured = Vec::new();
    for relative in outputs {
        let path = util::safe_join(runtime_dir, relative)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(
                    "RUNTIME_OUTPUT_MISSING",
                    format!("Build output {relative} is missing"),
                ));
            }
            Err(error) => return Err(error.into()),
        };
        util::reject_link(&path)?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(Error::new(
                "RUNTIME_OUTPUT_MISSING",
                format!("Build output {relative} is not a non-empty regular file"),
            ));
        }
        let sha256 = util::sha256_file(&path)?;
        let size = fs::symlink_metadata(&path)?.len();
        measured.push(RuntimeOutput {
            path: relative.clone(),
            size,
            sha256,
        });
    }
    Ok(measured)
}

/// The recorded runtime, provided the bytes on disk still match `runtime.json`.
pub fn verify_record(data_dir: &Path, package: &Package) -> Result<RuntimeRecord> {
    let recipe = recipe(package)?;
    let record = load_record(data_dir, package)?.ok_or_else(|| {
        Error::new(
            "RUNTIME_MISSING",
            format!(
                "{} rev {} is not built; run nosblox prepare {} --source <checkout>",
                recipe.package, recipe.rev, recipe.package
            ),
        )
    })?;
    let measured = measure(&runtime_dir(data_dir, package)?, &recipe.outputs).map_err(|error| {
        Error::new(
            "RUNTIME_DRIFT",
            format!("{}; prepare again to rebuild", error.message),
        )
    })?;
    if measured != record.outputs {
        return Err(Error::new(
            "RUNTIME_DRIFT",
            "Build outputs on disk differ from runtime.json; prepare again to rebuild and approve",
        ));
    }
    Ok(record)
}

/// One native artifact per output: file name, size, SHA-256, source `<git>#<rev>`.
pub fn native_artifacts(package: &Package, record: &RuntimeRecord) -> Result<Vec<NativeArtifact>> {
    let recipe = recipe(package)?;
    record
        .outputs
        .iter()
        .map(|output| {
            let artifact = NativeArtifact {
                name: output
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&output.path)
                    .to_owned(),
                size: output.size,
                sha256: output.sha256.clone(),
                source: format!("{}#{}", recipe.git, record.rev),
            };
            artifact.validate()?;
            Ok(artifact)
        })
        .collect()
}

/// Outputs whose hash is not approved yet. Revoked hashes fail here.
pub fn missing_approvals(
    data_dir: &Path,
    package: &Package,
    record: &RuntimeRecord,
) -> Result<Vec<NativeArtifact>> {
    TrustStore::new(data_dir)?.missing_approvals(&native_artifacts(package, record)?)
}

/// Records explicit local consent for every output. The caller has shown the exact
/// metadata and obtained consent; `confirmed` false approves nothing.
pub fn approve(
    data_dir: &Path,
    package: &Package,
    record: &RuntimeRecord,
    confirmed: bool,
) -> Result<()> {
    let store = TrustStore::new(data_dir)?;
    for artifact in store.missing_approvals(&native_artifacts(package, record)?)? {
        store.approve(&artifact, confirmed)?;
    }
    Ok(())
}

/// Launch gate: the runtime is built, its bytes still match `runtime.json`, and
/// every output is approved and not blocklisted.
pub fn check_launch(data_dir: &Path, package: &Package) -> Result<RuntimeRecord> {
    let record = verify_record(data_dir, package)?;
    let missing = missing_approvals(data_dir, package, &record)?;
    if !missing.is_empty() {
        return Err(Error::new(
            "NATIVE_APPROVAL_REQUIRED",
            format!(
                "{}; run nosblox prepare {} --source <checkout> --approve-native",
                describe(&missing),
                record.package
            ),
        ));
    }
    TrustStore::new(data_dir)?.check_artifacts(&native_artifacts(package, &record)?)?;
    Ok(record)
}

/// `name | size bytes | sha256 … | source …` per artifact, joined by `; `.
pub fn describe(artifacts: &[NativeArtifact]) -> String {
    artifacts
        .iter()
        .map(|a| {
            format!(
                "{} | {} bytes | sha256 {} | source {}",
                a.name, a.size, a.sha256, a.source
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Picks `LIBCLANG_PATH`: the existing environment value, else Visual Studio's
/// bundled LLVM, else the official LLVM installer's folder (`llvm_install`,
/// `%ProgramFiles%\LLVM`), else a remedy that says where to get it. Nothing is
/// installed.
pub fn resolve_libclang(
    env_value: Option<&OsStr>,
    vs_install: Option<&Path>,
    llvm_install: Option<&Path>,
) -> Result<PathBuf> {
    let usable = |dir: &Path| dir.is_absolute() && dir.join("libclang.dll").is_file();
    if let Some(value) = env_value.filter(|value| !value.is_empty()) {
        let dir = PathBuf::from(value);
        if usable(&dir) {
            return Ok(dir);
        }
        return Err(Error::new(
            "LIBCLANG_MISSING",
            format!(
                "LIBCLANG_PATH={} has no libclang.dll. Point LIBCLANG_PATH at an LLVM bin folder that contains libclang.dll; nosblox installs nothing",
                dir.display()
            ),
        ));
    }
    if let Some(install) = vs_install {
        let bundled = install
            .join("VC")
            .join("Tools")
            .join("Llvm")
            .join("x64")
            .join("bin");
        if usable(&bundled) {
            return Ok(bundled);
        }
    }
    if let Some(bin) = llvm_install.map(|install| install.join("bin"))
        && usable(&bin)
    {
        return Ok(bin);
    }
    Err(Error::new(
        "LIBCLANG_MISSING",
        "No libclang.dll found; the BO2Rust build needs it. Get it one of these ways, then build again: install LLVM for Windows from https://github.com/llvm/llvm-project/releases (the LLVM-<version>-win64.exe installer puts it in C:\\Program Files\\LLVM\\bin, where nosblox finds it); or add 'C++ Clang Compiler for Windows' in the Visual Studio Installer; or set LIBCLANG_PATH to a folder that contains libclang.dll. nosblox installs nothing",
    ))
}

/// Tools the build uses. Discovery only reads; nothing is installed or changed.
#[derive(Clone, Debug)]
pub struct BuildTools {
    pub git: PathBuf,
    pub cargo: PathBuf,
    pub cargo_home: PathBuf,
    pub rustup_home: Option<PathBuf>,
    #[cfg(windows)]
    pub vs_install: PathBuf,
    #[cfg(windows)]
    pub vcvars: PathBuf,
    #[cfg(windows)]
    pub libclang: PathBuf,
}

/// Finds an executable on the CLI's own PATH. The PATH only locates the tool;
/// it is never passed on to the build.
pub fn find_on_path(name: &str) -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    find_in(std::env::split_paths(&path), name).ok_or_else(|| {
        Error::new(
            "TOOL_MISSING",
            format!("{name} was not found on PATH; install it yourself, nosblox installs nothing"),
        )
    })
}

fn find_in(dirs: impl IntoIterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    dirs.into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_absolute() && is_tool(candidate))
}

/// On Windows a tool must be a regular file, not a link. On Unix rustup's tools are
/// links to `rustup` that select the tool by name, so a link to a regular file is
/// accepted and its own path (not the target) is run.
fn is_tool(candidate: &Path) -> bool {
    if cfg!(windows) {
        fs::symlink_metadata(candidate).is_ok_and(|m| m.is_file())
            && util::reject_link(candidate).is_ok()
    } else {
        fs::metadata(candidate).is_ok_and(|m| m.is_file())
    }
}

impl BuildTools {
    #[cfg(windows)]
    pub fn discover(work: &Path) -> Result<Self> {
        Self::discover_with(work, std::env::var_os("LIBCLANG_PATH").as_deref())
    }

    /// git and cargo from PATH; cargo also from rustup's usual folder, because an app
    /// started from the Dock or Finder has only the system PATH. No MSVC and no
    /// libclang: BO2Rust's macOS build needs neither (docs/design/macos.md).
    #[cfg(not(windows))]
    pub fn discover(_work: &Path) -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let cargo_home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".cargo")))
            .filter(|p| p.is_absolute() && p.is_dir())
            .ok_or_else(|| Error::new("TOOL_MISSING", "CARGO_HOME was not found"))?;
        let git = find_on_path("git")?;
        let cargo = find_on_path("cargo")
            .or_else(|error| find_in([cargo_home.join("bin")], "cargo").ok_or(error))?;
        let rustup_home = std::env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".rustup")))
            .filter(|p| p.is_absolute() && p.is_dir());
        Ok(Self {
            git,
            cargo,
            cargo_home,
            rustup_home,
        })
    }

    /// `work` is a nosblox-owned scratch folder for captured tool output.
    #[cfg(windows)]
    pub fn discover_with(work: &Path, libclang_env: Option<&OsStr>) -> Result<Self> {
        let git = find_on_path("git.exe")?;
        let cargo = find_on_path("cargo.exe")?;
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let cargo_home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".cargo")))
            .filter(|p| p.is_absolute() && p.is_dir())
            .ok_or_else(|| Error::new("TOOL_MISSING", "CARGO_HOME was not found"))?;
        let rustup_home = std::env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".rustup")))
            .filter(|p| p.is_absolute() && p.is_dir());
        let vs_install = platform::visual_studio(work)?;
        let vcvars = vs_install
            .join("VC")
            .join("Auxiliary")
            .join("Build")
            .join("vcvars64.bat");
        if !vcvars.is_file() {
            return Err(Error::new(
                "MSVC_MISSING",
                format!(
                    "{} is missing; add the MSVC x64 build tools in the Visual Studio Installer yourself",
                    vcvars.display()
                ),
            ));
        }
        let llvm_install = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("LLVM"));
        let libclang = resolve_libclang(libclang_env, Some(&vs_install), llvm_install.as_deref())?;
        Ok(Self {
            git,
            cargo,
            cargo_home,
            rustup_home,
            vs_install,
            vcvars,
            libclang,
        })
    }
}

/// A nosblox-owned scratch folder under `D/ports/<package>/tmp/`, removed on drop.
pub struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    pub fn new(data_dir: &Path, package: &Package) -> Result<Self> {
        let parent = port_dir(data_dir, package)?.join("tmp");
        fs::create_dir_all(&parent)?;
        crate::cache::reject_link_chain(&parent)?;
        let path = parent.join(format!("work-{}", util::unique_id()));
        fs::create_dir(&path)?;
        Ok(Self { path })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Removes the folder now and reports a failure instead of hiding it.
    pub fn remove(self) -> Result<()> {
        let path = self.path.clone();
        std::mem::forget(self);
        remove_work(&path)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = remove_work(&self.path);
    }
}

fn remove_work(path: &Path) -> Result<()> {
    remove_tree(path)?;
    // Leave no empty nosblox folders behind (tmp, ports/<package>, ports).
    for parent in path.ancestors().skip(1).take(3) {
        if fs::remove_dir(parent).is_err() {
            break;
        }
    }
    Ok(())
}

fn remove_tree(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::new(
            "CLEANUP_FAILED",
            format!("Could not remove {}: {error}", path.display()),
        )),
    }
}

fn git_environment(source: &Path) -> Result<Vec<(OsString, OsString)>> {
    let mut env = base_environment()?;
    // Read-only use of the checkout: no system config, no prompts, no optional locks,
    // and no discovery of a repository above the checkout.
    env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    env.push(("GIT_TERMINAL_PROMPT".into(), "0".into()));
    env.push(("GIT_OPTIONAL_LOCKS".into(), "0".into()));
    env.push(("GIT_NO_LAZY_FETCH".into(), "1".into()));
    if let Some(parent) = source.parent() {
        env.push((
            "GIT_CEILING_DIRECTORIES".into(),
            util::ordinary_child_path(parent)?.into_os_string(),
        ));
    }
    Ok(env)
}

fn base_environment() -> Result<Vec<(OsString, OsString)>> {
    crate::supervisor::game_environment()
}

fn git(git: &Path, source: &Path, args: &[&str], work: &Path) -> Result<(u32, String)> {
    let mut full: Vec<OsString> = vec![
        "-C".into(),
        util::ordinary_child_path(source)?.into_os_string(),
        "-c".into(),
        "core.autocrlf=false".into(),
    ];
    full.extend(args.iter().map(OsString::from));
    platform::run_captured(git, &full, &git_environment(source)?, work)
}

/// Canonical checkout root, refusing anything that is not the top of a git work tree.
pub fn check_source(tools_git: &Path, source: &Path, rev: &str, work: &Path) -> Result<PathBuf> {
    let not_checkout = || {
        Error::new(
            "NOT_GIT_CHECKOUT",
            format!("{} is not a git checkout", source.display()),
        )
    };
    let canonical = source.canonicalize().map_err(|_| not_checkout())?;
    if !canonical.is_dir() {
        return Err(not_checkout());
    }
    let (code, top) = git(
        tools_git,
        &canonical,
        &["rev-parse", "--show-toplevel"],
        work,
    )?;
    let top = top.lines().next().unwrap_or("").trim();
    if code != 0
        || top.is_empty()
        || PathBuf::from(top)
            .canonicalize()
            .map_or(true, |top| top != canonical)
    {
        return Err(not_checkout());
    }
    let (code, found) = git(
        tools_git,
        &canonical,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
        work,
    )?;
    if code != 0 || found.trim() != rev {
        return Err(Error::new(
            "REV_MISSING",
            format!(
                "Commit {rev} is not in {}; fetch it there yourself, nosblox does not fetch",
                canonical.display()
            ),
        ));
    }
    Ok(canonical)
}

/// The raw commit object of `rev` (`git cat-file commit`), read-only from the
/// checkout's own objects, for the source signature fact (HX16). The same
/// isolation as every other git call here, plus `GIT_NO_LAZY_FETCH=1` so a
/// partial clone never fetches a missing object. Standard output only, at most
/// [`crate::signature::MAX_COMMIT_BYTES`]. No hook, signing program or key
/// store is involved: `cat-file` only prints the stored object.
pub fn read_commit_object(
    tools_git: &Path,
    source: &Path,
    rev: &str,
    work: &Path,
) -> Result<Vec<u8>> {
    if rev.len() != 40
        || !rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(refused("Expected a 40-hex rev"));
    }
    read_git_object(tools_git, source, "commit", rev, work)
}

fn read_git_object(
    tools_git: &Path,
    source: &Path,
    kind: &str,
    name: &str,
    work: &Path,
) -> Result<Vec<u8>> {
    let mut args: Vec<OsString> = vec![
        "-C".into(),
        util::ordinary_child_path(source)?.into_os_string(),
        "-c".into(),
        "core.autocrlf=false".into(),
    ];
    args.extend(["cat-file", kind, name].map(OsString::from));
    let run = run_tool(
        tools_git,
        &args,
        &git_environment(source)?,
        work,
        std::time::Duration::from_secs(120),
        crate::signature::MAX_COMMIT_BYTES,
    )?;
    if run.code != 0 {
        return Err(Error::new(
            if kind == "tag" {
                "TAG_UNREADABLE"
            } else {
                "COMMIT_UNREADABLE"
            },
            format!("git cat-file {kind} {name} exited with {}", run.code),
        ));
    }
    Ok(run.stdout)
}

fn tag_target(tools_git: &Path, source: &Path, name: &str, rev: &str, work: &Path) -> Result<()> {
    let (code, target) = git(
        tools_git,
        source,
        &["rev-parse", "--verify", "--quiet", &format!("{name}^{{}}")],
        work,
    )?;
    if code != 0 {
        return Err(Error::new(
            "TAG_UNREADABLE",
            "The named tag is not available locally",
        ));
    }
    if target.trim() != rev {
        return Err(Error::new(
            "TAG_REV_MISMATCH",
            "The peeled source tag does not equal the pinned rev",
        ));
    }
    Ok(())
}

/// Read a named tag locally, with lazy fetching disabled for every lookup.
/// The peeled object must equal the pinned commit. Lightweight tags return empty
/// bytes (no tag object, hence no tag signature); missing tags are unreadable.
pub fn read_tag_object(
    tools_git: &Path,
    source: &Path,
    name: &str,
    rev: &str,
    work: &Path,
) -> Result<Vec<u8>> {
    crate::catalog::validate_source_tag(name)?;
    tag_target(tools_git, source, name, rev, work)?;
    let (code, kind) = git(tools_git, source, &["cat-file", "-t", name], work)?;
    if code != 0 {
        return Err(Error::new(
            "TAG_UNREADABLE",
            "The named tag could not be read",
        ));
    }
    let object = if kind.trim() == "commit" {
        Vec::new()
    } else {
        let object = read_git_object(tools_git, source, "tag", name, work)?;
        // Bind the fact to the actual tag bytes too, even if the ref moved
        // between the first peel and cat-file. Nested annotated tags may peel.
        let target = object
            .split(|&b| b == b'\n')
            .next()
            .and_then(|line| line.strip_prefix(b"object "))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .filter(|id| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| Error::new("TAG_UNREADABLE", "Invalid tag object target"))?;
        tag_target(tools_git, source, target, rev, work)?;
        object
    };
    tag_target(tools_git, source, name, rev, work)?;
    Ok(object)
}

/// Source-tag pin enforcement for both prepare paths and direct builds. A
/// missing/unreadable tag records not-read later; a different target refuses.
pub fn check_source_tag(
    tools_git: &Path,
    source: &Path,
    package: &Package,
    work: &Path,
) -> Result<()> {
    if let Some(runtime) = package.port.as_ref().map(|port| &port.runtime)
        && let Some(tag) = &runtime.tag
    {
        match read_tag_object(tools_git, source, tag, &runtime.rev, work) {
            Err(error) if error.code == "TAG_UNREADABLE" => {}
            result => {
                result?;
            }
        }
    }
    Ok(())
}

/// Exports exactly `rev` into `dest` with `git archive`, read-only on the checkout.
/// Skips `private/` and `.git/`; refuses links, traversal and oversized archives.
pub fn export(
    tools_git: &Path,
    source: &Path,
    rev: &str,
    work: &Path,
    dest: &Path,
) -> Result<usize> {
    let zip = work.join("export.zip");
    let zip_arg = util::ordinary_child_path(work)?.join("export.zip");
    let zip_arg = zip_arg.to_string_lossy().into_owned();
    let (code, output) = git(
        tools_git,
        source,
        &["archive", "--format=zip", "-o", &zip_arg, rev],
        work,
    )?;
    if code != 0 {
        return Err(Error::new(
            "EXPORT_FAILED",
            format!("git archive {rev} failed: {}", output.trim()),
        ));
    }
    let extracted = extract(&zip, dest);
    let removed = fs::remove_file(&zip);
    let count = extracted?;
    removed?;
    Ok(count)
}

fn extract(zip_path: &Path, dest: &Path) -> Result<usize> {
    let refuse = |message: String| Error::new("EXPORT_REFUSED", message);
    let file = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|error| refuse(error.to_string()))?;
    if archive.len() > MAX_EXPORT_ENTRIES {
        return Err(refuse("Export has too many entries".into()));
    }
    fs::create_dir_all(dest)?;
    let mut total = 0_u64;
    let mut files = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| refuse(error.to_string()))?;
        if entry.encrypted() || entry.is_symlink() {
            return Err(refuse(format!("Link or encrypted entry {}", entry.name())));
        }
        let name = entry.name().to_owned();
        let relative = name.trim_end_matches('/');
        if relative.is_empty() {
            continue;
        }
        validate_rel(relative)?;
        let first = relative.split('/').next().unwrap_or("");
        if first.eq_ignore_ascii_case("private") || first.eq_ignore_ascii_case(".git") {
            continue;
        }
        let target = relative
            .split('/')
            .fold(dest.to_path_buf(), |p, s| p.join(s));
        if name.ends_with('/') {
            fs::create_dir_all(&target)?;
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_EXPORT_BYTES {
            return Err(refuse("Export exceeds the size bound".into()));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let size = entry.size();
        let written = std::io::copy(&mut (&mut entry).take(size + 1), &mut out)?;
        if written != size {
            return Err(refuse(format!("{relative} changed size during export")));
        }
        files += 1;
    }
    Ok(files)
}

fn substitute(args: &[String], runtime_dir: &Path) -> Result<Vec<OsString>> {
    let dir = util::ordinary_child_path(runtime_dir)?.into_os_string();
    let mut out: Vec<OsString> = args
        .iter()
        .map(|arg| {
            if arg == "{runtime_dir}" {
                dir.clone()
            } else {
                OsString::from(arg)
            }
        })
        .collect();
    if !args.iter().any(|arg| arg == "--offline") {
        out.push("--offline".into());
    }
    Ok(out)
}

/// The exact cargo argument list the build runs (for display before consent).
pub fn build_command(data_dir: &Path, package: &Package) -> Result<Vec<OsString>> {
    let recipe = recipe(package)?;
    substitute(&recipe.args, &runtime_dir(data_dir, package)?)
}

/// Exports the pinned rev, builds it, writes `runtime.json` and removes the export.
/// The caller has checked the source and obtained consent. Progress goes to
/// `progress` one line at a time.
pub fn build(
    data_dir: &Path,
    package: &Package,
    source: &Path,
    tools: &BuildTools,
    progress: &mut dyn FnMut(&str),
) -> Result<RuntimeRecord> {
    let recipe = recipe(package)?;
    if crate::supervisor::is_elevated()? {
        return Err(Error::new(
            "ELEVATED_BUILD",
            "Build refused: nosblox is elevated. Run it from a normal, unelevated terminal",
        ));
    }
    let runtime = runtime_dir(data_dir, package)?;
    let work = WorkDir::new(data_dir, package)?;
    let source = check_source(&tools.git, source, &recipe.rev, work.path())?;
    check_source_tag(&tools.git, &source, package, work.path())?;
    // A stale record must never describe new bytes.
    let record_file = runtime.join(RECORD_FILE);
    if fs::symlink_metadata(&record_file).is_ok() {
        fs::remove_file(&record_file)?;
    }
    progress(&format!("Exporting {} rev {}", recipe.package, recipe.rev));
    let export_dir = work.path().join("export");
    let files = export(&tools.git, &source, &recipe.rev, work.path(), &export_dir)?;
    progress(&format!("Exported {files} files"));
    #[cfg(windows)]
    let mut env = {
        progress("Loading the Visual Studio x64 build environment");
        platform::msvc_environment(&tools.vcvars, work.path())?
    };
    #[cfg(not(windows))]
    let mut env = base_environment()?;
    set_var(&mut env, "CARGO_HOME", tools.cargo_home.as_os_str())?;
    if let Some(rustup) = &tools.rustup_home {
        set_var(&mut env, "RUSTUP_HOME", rustup.as_os_str())?;
    }
    set_var(&mut env, "RUSTUP_TOOLCHAIN", OsStr::new(RUSTUP_TOOLCHAIN))?;
    set_var(&mut env, "RUSTUP_AUTO_INSTALL", OsStr::new("0"))?;
    set_var(&mut env, "CARGO_NET_OFFLINE", OsStr::new("true"))?;
    set_var(&mut env, "CARGO_TERM_COLOR", OsStr::new("never"))?;
    set_var(&mut env, "CARGO_TERM_PROGRESS_WHEN", OsStr::new("never"))?;
    #[cfg(windows)]
    set_var(&mut env, "LIBCLANG_PATH", tools.libclang.as_os_str())?;
    let mut path = tools
        .cargo
        .parent()
        .map(|dir| dir.as_os_str().to_owned())
        .unwrap_or_default();
    if let Some((_, existing)) = env.iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")) {
        path.push(if cfg!(windows) { ";" } else { ":" });
        path.push(existing);
    }
    set_var(&mut env, "PATH", &path)?;
    fs::create_dir_all(&runtime)?;
    crate::cache::reject_link_chain(&runtime)?;
    let args = substitute(&recipe.args, &runtime)?;
    // Cargo may reuse its build cache. Require it to produce the declared
    // binaries again so a rebuild cannot adopt a replaced top-level output.
    for relative in &recipe.outputs {
        let output = util::safe_join(&runtime, relative)?;
        match fs::symlink_metadata(&output) {
            Ok(metadata) if metadata.is_file() => {
                util::reject_link(&output)?;
                fs::remove_file(output)?;
            }
            Ok(_) => {
                return Err(Error::new(
                    "RUNTIME_OUTPUT",
                    "Build output must be a regular file",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    progress(&format!(
        "Building: cargo {}",
        args.iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let log = runtime.join(BUILD_LOG);
    let code = platform::run_logged(&tools.cargo, &args, &env, &export_dir, &log, progress)?;
    if code != 0 {
        return Err(Error::new(
            "BUILD_FAILED",
            format!(
                "cargo exited with {code}; full log {}. Last lines:\n{}",
                log.display(),
                tail(&log, 20)
            ),
        ));
    }
    progress("Hashing build outputs");
    let record = RuntimeRecord {
        schema: SCHEMA.into(),
        package: recipe.package.clone(),
        rev: recipe.rev.clone(),
        outputs: measure(&runtime, &recipe.outputs)?,
    };
    util::atomic_write(&record_file, &serde_json::to_vec_pretty(&record)?)?;
    progress("Removing the temporary export");
    work.remove()?;
    Ok(record)
}

fn set_var(env: &mut Vec<(OsString, OsString)>, key: &str, value: &OsStr) -> Result<()> {
    if value.is_empty() || value.to_string_lossy().contains(['\0', '\r', '\n']) {
        return Err(Error::new(
            "BUILD_ENVIRONMENT",
            format!("Invalid value for {key}"),
        ));
    }
    env.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    env.push((key.into(), value.to_owned()));
    Ok(())
}

/// Last `lines` lines of a log, lossily decoded.
pub fn tail(path: &Path, lines: usize) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(64 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let all: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// One finished run of a short port tool (`t6-prepare verify`, the protocol probe).
#[derive(Clone, Debug)]
pub struct ToolRun {
    pub code: u32,
    /// Standard output, at most the caller's bound. Standard error is discarded.
    pub stdout: Vec<u8>,
}

/// Runs a port tool to completion in a kill-on-close Job Object with the given
/// environment and `work` as its working folder. A run longer than `timeout` is
/// ended (`TOOL_TIMEOUT`); more than `max_stdout` bytes of output is refused
/// (`TOOL_OUTPUT`). The caller has checked the executable's hash and approval.
pub fn run_tool(
    exe: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
    work: &Path,
    timeout: std::time::Duration,
    max_stdout: u64,
) -> Result<ToolRun> {
    platform::run_tool(exe, args, environment, work, timeout, max_stdout)
}

fn read_capture(path: &Path) -> Result<String> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_CAPTURE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CAPTURE_BYTES {
        return Err(Error::new("TOOL_OUTPUT", "Tool output exceeds 1 MiB"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(windows)]
mod platform {
    use super::read_capture;
    use crate::util;
    use crate::{Error, Result};
    use std::ffi::{OsStr, OsString};
    use std::fs::{self, File, OpenOptions};
    use std::io::Read as _;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    const BUILD_TIMEOUT: Duration = Duration::from_secs(3 * 3600);
    const TOOL_TIMEOUT: Duration = Duration::from_secs(120);
    const PROGRESS_EVERY: Duration = Duration::from_secs(15);

    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    /// A process tree in a kill-on-close Job Object. Dropping it ends the tree.
    struct JobChild {
        job: Owned,
        process: Owned,
    }

    impl JobChild {
        fn try_wait(&self) -> Result<Option<u32>> {
            let result = unsafe { WaitForSingleObject(self.process.0, 0) };
            if result == WAIT_TIMEOUT {
                return Ok(None);
            }
            if result != WAIT_OBJECT_0 {
                return Err(Error::new("PROCESS_WAIT", "Cannot inspect build process"));
            }
            let mut code = 0;
            unsafe { GetExitCodeProcess(self.process.0, &mut code) }
                .map_err(|e| Error::new("PROCESS_WAIT", e.to_string()))?;
            Ok(Some(code))
        }
        fn kill(&self) {
            unsafe {
                let _ = TerminateJobObject(self.job.0, 1);
            }
        }
    }

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(Some(0)).collect()
    }

    fn inheritable(handle: HANDLE) -> Result<Owned> {
        let mut duplicate = HANDLE::default();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                handle,
                GetCurrentProcess(),
                &mut duplicate,
                0,
                true,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
        Ok(Owned(duplicate))
    }

    /// Starts `image` with exactly `command_line`, the explicit `environment`, stdout
    /// into `stdout` and stderr into `stderr` (often the same log). Only those and a
    /// NUL stdin are inherited.
    fn spawn(
        image: &Path,
        mut command_line: Vec<u16>,
        environment: &[(OsString, OsString)],
        cwd: &Path,
        stdout: &File,
        stderr: &File,
    ) -> Result<JobChild> {
        if !image.is_absolute() {
            return Err(Error::new(
                "PROCESS_ARGUMENT",
                "Executable must be absolute",
            ));
        }
        util::reject_link(image)?;
        let image = util::ordinary_child_path(image)?;
        let cwd = util::ordinary_child_path(cwd)?;
        let mut env = Vec::new();
        let mut sorted = environment.iter().collect::<Vec<_>>();
        sorted.sort_by_key(|(key, _)| key.to_string_lossy().to_ascii_uppercase());
        for (key, value) in sorted {
            let k: Vec<u16> = key.encode_wide().collect();
            let v: Vec<u16> = value.encode_wide().collect();
            if k.is_empty() || k.contains(&0) || k.contains(&(b'=' as u16)) || v.contains(&0) {
                return Err(Error::new(
                    "PROCESS_ENVIRONMENT",
                    "Invalid build environment",
                ));
            }
            env.extend(k);
            env.push(b'=' as u16);
            env.extend(v);
            env.push(0);
        }
        env.push(0);
        if env.len() == 1 {
            env.push(0);
        }
        command_line.push(0);
        let null = File::open("NUL")?;
        let stdin = inheritable(HANDLE(null.as_raw_handle()))?;
        let output = inheritable(HANDLE(stdout.as_raw_handle()))?;
        // One inherited handle when both streams share a file.
        let error = if std::ptr::eq(stdout, stderr) {
            None
        } else {
            Some(inheritable(HANDLE(stderr.as_raw_handle()))?)
        };
        let error_handle = error.as_ref().map_or(output.0, |error| error.0);
        let mut handles = vec![stdin.0, output.0];
        if let Some(error) = &error {
            handles.push(error.0);
        }
        let mut size = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST(std::ptr::null_mut()),
                1,
                0,
                &mut size,
            );
        }
        let mut storage = vec![0_u64; size.div_ceil(8)];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) }
            .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
        struct List(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for List {
            fn drop(&mut self) {
                unsafe { DeleteProcThreadAttributeList(self.0) }
            }
        }
        let list = List(list);
        unsafe {
            UpdateProcThreadAttribute(
                list.0,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast()),
                std::mem::size_of_val(handles.as_slice()),
                None,
                None,
            )
        }
        .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: stdin.0,
                hStdOutput: output.0,
                hStdError: error_handle,
                ..Default::default()
            },
            lpAttributeList: list.0,
        };
        let job = Owned(
            unsafe { CreateJobObjectW(None, PCWSTR::null()) }
                .map_err(|e| Error::new("PROCESS_START", e.to_string()))?,
        );
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
        let image_w = wide(image.as_os_str());
        let cwd_w = wide(cwd.as_os_str());
        let mut info = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(image_w.as_ptr()),
                PWSTR(command_line.as_mut_ptr()),
                None,
                None,
                true,
                CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | CREATE_SUSPENDED
                    | EXTENDED_STARTUPINFO_PRESENT,
                Some(env.as_ptr().cast()),
                PCWSTR(cwd_w.as_ptr()),
                &startup.StartupInfo,
                &mut info,
            )
        }
        .map_err(|e| Error::new("PROCESS_START", e.to_string()))?;
        let process = Owned(info.hProcess);
        let thread = Owned(info.hThread);
        let child = JobChild { job, process };
        if let Err(error) = unsafe { AssignProcessToJobObject(child.job.0, child.process.0) } {
            child.kill();
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(child.process.0, 1);
            }
            return Err(Error::new("PROCESS_START", error.to_string()));
        }
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            child.kill();
            return Err(Error::new("PROCESS_START", "Cannot resume build process"));
        }
        drop(thread);
        drop(list);
        Ok(child)
    }

    fn command_line(exe: &Path, args: &[OsString]) -> Result<Vec<u16>> {
        let exe = util::ordinary_child_path(exe)?;
        let mut line = util::quote_windows(exe.as_os_str())?;
        for arg in args {
            line.push(b' ' as u16);
            line.extend(util::quote_windows(arg)?);
        }
        Ok(line)
    }

    fn wait(
        child: &JobChild,
        timeout: Duration,
        timeout_code: &'static str,
        mut tick: impl FnMut(Duration),
    ) -> Result<u32> {
        let start = Instant::now();
        let mut last = Instant::now();
        loop {
            if let Some(code) = child.try_wait()? {
                return Ok(code);
            }
            if start.elapsed() > timeout {
                child.kill();
                return Err(Error::new(
                    timeout_code,
                    format!("Stopped after {} seconds", timeout.as_secs()),
                ));
            }
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                tick(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn capture_file(work: &Path) -> Result<(PathBuf, File)> {
        let path = work.join(format!("capture-{}.txt", util::unique_id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((path, file))
    }

    /// Runs a short tool to completion and returns its exit code and output.
    pub fn run_captured(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        work: &Path,
    ) -> Result<(u32, String)> {
        let (path, file) = capture_file(work)?;
        let child = spawn(
            exe,
            command_line(exe, args)?,
            environment,
            work,
            &file,
            &file,
        )?;
        let code = wait(&child, TOOL_TIMEOUT, "TOOL_TIMEOUT", |_| {});
        drop(child);
        drop(file);
        let output = read_capture(&path);
        let _ = fs::remove_file(&path);
        Ok((code?, output?))
    }

    /// See [`super::run_tool`].
    pub fn run_tool(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        work: &Path,
        timeout: Duration,
        max_stdout: u64,
    ) -> Result<super::ToolRun> {
        let (out_path, out_file) = capture_file(work)?;
        let (err_path, err_file) = capture_file(work)?;
        let run = spawn(
            exe,
            command_line(exe, args)?,
            environment,
            work,
            &out_file,
            &err_file,
        )
        .and_then(|child| wait(&child, timeout, "TOOL_TIMEOUT", |_| {}));
        drop(out_file);
        drop(err_file);
        let stdout = (|| {
            let mut bytes = Vec::new();
            File::open(&out_path)?
                .take(max_stdout + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > max_stdout {
                return Err(Error::new(
                    "TOOL_OUTPUT",
                    format!("Tool output exceeds {max_stdout} bytes"),
                ));
            }
            Ok(bytes)
        })();
        let _ = fs::remove_file(&out_path);
        let _ = fs::remove_file(&err_path);
        Ok(super::ToolRun {
            code: run?,
            stdout: stdout?,
        })
    }

    /// Runs the build with output into `log`, reporting progress periodically.
    pub fn run_logged(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        cwd: &Path,
        log: &Path,
        progress: &mut dyn FnMut(&str),
    ) -> Result<u32> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(log)?;
        let child = spawn(
            exe,
            command_line(exe, args)?,
            environment,
            cwd,
            &file,
            &file,
        )?;
        let code = wait(&child, BUILD_TIMEOUT, "BUILD_TIMEOUT", |elapsed| {
            let last = super::tail(log, 1);
            progress(&format!(
                "Still building ({}s): {}",
                elapsed.as_secs(),
                last.trim()
            ));
        });
        drop(child);
        code
    }

    /// Installation path of the latest Visual Studio with the MSVC x64 tools.
    pub fn visual_studio(work: &Path) -> Result<PathBuf> {
        let missing = || {
            Error::new(
                "MSVC_MISSING",
                "Visual Studio with the MSVC x64 build tools was not found. Install Visual Studio Build Tools with 'Desktop development with C++' yourself; nosblox installs nothing",
            )
        };
        let root = std::env::var_os("ProgramFiles(x86)")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(missing)?;
        let vswhere = root
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if !vswhere.is_file() {
            return Err(missing());
        }
        let args: Vec<OsString> = [
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
            "-utf8",
            "-nologo",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let (code, output) = run_captured(&vswhere, &args, &super::base_environment()?, work)?;
        let path = output.lines().next().map(str::trim).unwrap_or("");
        if code != 0 || path.is_empty() {
            return Err(missing());
        }
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.is_dir() {
            return Err(missing());
        }
        Ok(path)
    }

    /// Environment produced by vcvars64.bat from an explicit minimal base, so no
    /// secret from the CLI's environment reaches the build.
    pub fn msvc_environment(vcvars: &Path, work: &Path) -> Result<Vec<(OsString, OsString)>> {
        let vcvars = util::ordinary_child_path(vcvars)?;
        let text = vcvars.to_string_lossy();
        if text.contains(['"', '%', '!', '^', '\r', '\n']) {
            return Err(Error::new(
                "MSVC_MISSING",
                "The Visual Studio path has characters cmd cannot quote safely",
            ));
        }
        let mut base = super::base_environment()?;
        let system = base
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("SystemRoot"))
            .map(|(_, v)| PathBuf::from(v))
            .ok_or_else(|| Error::new("BUILD_ENVIRONMENT", "SystemRoot unavailable"))?;
        let cmd = system.join("System32").join("cmd.exe");
        base.push(("ComSpec".into(), cmd.as_os_str().to_owned()));
        base.push(("VSCMD_SKIP_SENDTELEMETRY".into(), "1".into()));
        for key in [
            "PROCESSOR_ARCHITECTURE",
            "NUMBER_OF_PROCESSORS",
            "OS",
            "ProgramW6432",
            "CommonProgramFiles",
            "CommonProgramFiles(x86)",
            "CommonProgramW6432",
        ] {
            if let Some(value) = std::env::var_os(key)
                && !value.to_string_lossy().contains(['\0', '\r', '\n'])
            {
                base.push((key.into(), value));
            }
        }
        let line = format!(
            "\"{}\" /d /s /c \"\"{}\" >nul 2>&1 && set\"",
            cmd.display(),
            text
        );
        let line: Vec<u16> = OsStr::new(&line).encode_wide().collect();
        let (path, file) = capture_file(work)?;
        let child = spawn(&cmd, line, &base, work, &file, &file)?;
        let code = wait(&child, TOOL_TIMEOUT, "TOOL_TIMEOUT", |_| {});
        drop(child);
        drop(file);
        let output = read_capture(&path);
        let _ = fs::remove_file(&path);
        let (code, output) = (code?, output?);
        let mut env: Vec<(OsString, OsString)> = Vec::new();
        for line in output.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.is_empty() || key.starts_with('=') || key.contains(char::is_whitespace) {
                continue;
            }
            env.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
            env.push((key.into(), value.into()));
        }
        let has = |name: &str| env.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
        if code != 0 || !has("VCToolsInstallDir") || !has("INCLUDE") || !has("LIB") {
            return Err(Error::new(
                "MSVC_ENVIRONMENT",
                format!(
                    "{} did not produce an MSVC x64 environment (exit {code})",
                    vcvars.display()
                ),
            ));
        }
        Ok(env)
    }
}

/// The Windows module's contract with a process group in place of the kill-on-close
/// Job: each tool runs in its own group, which is ended if the tool is still running
/// when its run is abandoned (timeout, error, drop).
#[cfg(unix)]
mod platform {
    use super::read_capture;
    use crate::util;
    use crate::{Error, Result};
    use std::ffi::OsString;
    use std::fs::{self, File, OpenOptions};
    use std::io::Read as _;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    const BUILD_TIMEOUT: Duration = Duration::from_secs(3 * 3600);
    const TOOL_TIMEOUT: Duration = Duration::from_secs(120);
    const PROGRESS_EVERY: Duration = Duration::from_secs(15);

    /// A signal death reads as `128 + signal`, as a shell reports it.
    pub(crate) fn exit_code(status: ExitStatus) -> u32 {
        match (status.code(), status.signal()) {
            (Some(code), _) => code as u32,
            (None, Some(signal)) => 128 + signal as u32,
            (None, None) => u32::MAX,
        }
    }

    /// A child that leads its own process group.
    struct GroupChild {
        child: Child,
        exited: bool,
    }

    impl GroupChild {
        fn try_wait(&mut self) -> Result<Option<u32>> {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.exited = true;
                    Ok(Some(exit_code(status)))
                }
                Ok(None) => Ok(None),
                Err(error) => Err(Error::new("PROCESS_WAIT", error.to_string())),
            }
        }
        /// Ends the whole group while its leader is unreaped, so the group ID cannot
        /// name another program's group.
        fn kill(&mut self) {
            if !self.exited {
                // SAFETY: kill has no memory preconditions; the group is this child's.
                unsafe {
                    libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL);
                }
                let _ = self.child.wait();
                self.exited = true;
            }
        }
    }

    impl Drop for GroupChild {
        fn drop(&mut self) {
            self.kill();
        }
    }

    /// Starts `image` with `args`, exactly `environment`, stdin from /dev/null and the
    /// two outputs. Rust opens every other descriptor close-on-exec, so nothing else
    /// is inherited.
    fn spawn(
        image: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        cwd: &Path,
        stdout: &File,
        stderr: &File,
    ) -> Result<GroupChild> {
        if !image.is_absolute() {
            return Err(Error::new(
                "PROCESS_ARGUMENT",
                "Executable must be absolute",
            ));
        }
        for (key, value) in environment {
            let (key, value) = (key.as_bytes(), value.as_bytes());
            if key.is_empty() || key.contains(&0) || key.contains(&b'=') || value.contains(&0) {
                return Err(Error::new(
                    "PROCESS_ENVIRONMENT",
                    "Invalid build environment",
                ));
            }
        }
        let child = Command::new(image)
            .args(args)
            .env_clear()
            .envs(environment.iter().map(|(key, value)| (key, value)))
            .current_dir(util::ordinary_child_path(cwd)?)
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .process_group(0)
            .spawn()
            .map_err(|error| {
                Error::new(
                    "PROCESS_START",
                    format!("Cannot start {}: {error}", image.display()),
                )
            })?;
        Ok(GroupChild {
            child,
            exited: false,
        })
    }

    fn wait(
        child: &mut GroupChild,
        timeout: Duration,
        timeout_code: &'static str,
        mut tick: impl FnMut(Duration),
    ) -> Result<u32> {
        let start = Instant::now();
        let mut last = Instant::now();
        loop {
            if let Some(code) = child.try_wait()? {
                return Ok(code);
            }
            if start.elapsed() > timeout {
                child.kill();
                return Err(Error::new(
                    timeout_code,
                    format!("Stopped after {} seconds", timeout.as_secs()),
                ));
            }
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                tick(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn capture_file(work: &Path) -> Result<(PathBuf, File)> {
        let path = work.join(format!("capture-{}.txt", util::unique_id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((path, file))
    }

    /// Runs a short tool to completion and returns its exit code and output.
    pub fn run_captured(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        work: &Path,
    ) -> Result<(u32, String)> {
        let (path, file) = capture_file(work)?;
        let code = spawn(exe, args, environment, work, &file, &file)
            .and_then(|mut child| wait(&mut child, TOOL_TIMEOUT, "TOOL_TIMEOUT", |_| {}));
        drop(file);
        let output = read_capture(&path);
        let _ = fs::remove_file(&path);
        Ok((code?, output?))
    }

    /// See [`super::run_tool`].
    pub fn run_tool(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        work: &Path,
        timeout: Duration,
        max_stdout: u64,
    ) -> Result<super::ToolRun> {
        let (out_path, out_file) = capture_file(work)?;
        let (err_path, err_file) = capture_file(work)?;
        let run = spawn(exe, args, environment, work, &out_file, &err_file)
            .and_then(|mut child| wait(&mut child, timeout, "TOOL_TIMEOUT", |_| {}));
        drop(out_file);
        drop(err_file);
        let stdout = (|| {
            let mut bytes = Vec::new();
            File::open(&out_path)?
                .take(max_stdout + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > max_stdout {
                return Err(Error::new(
                    "TOOL_OUTPUT",
                    format!("Tool output exceeds {max_stdout} bytes"),
                ));
            }
            Ok(bytes)
        })();
        let _ = fs::remove_file(&out_path);
        let _ = fs::remove_file(&err_path);
        Ok(super::ToolRun {
            code: run?,
            stdout: stdout?,
        })
    }

    /// Runs the build with output into `log`, reporting progress periodically.
    pub fn run_logged(
        exe: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        cwd: &Path,
        log: &Path,
        progress: &mut dyn FnMut(&str),
    ) -> Result<u32> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(log)?;
        let mut child = spawn(exe, args, environment, cwd, &file, &file)?;
        wait(&mut child, BUILD_TIMEOUT, "BUILD_TIMEOUT", |elapsed| {
            let last = super::tail(log, 1);
            progress(&format!(
                "Still building ({}s): {}",
                elapsed.as_secs(),
                last.trim()
            ));
        })
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    use crate::{Error, Result};
    use std::ffi::OsString;
    use std::path::Path;

    fn unsupported() -> Error {
        Error::new(
            "UNSUPPORTED_PLATFORM",
            "Port runtime builds require Windows or Unix",
        )
    }
    pub fn run_captured(
        _exe: &Path,
        _args: &[OsString],
        _environment: &[(OsString, OsString)],
        _work: &Path,
    ) -> Result<(u32, String)> {
        Err(unsupported())
    }
    pub fn run_logged(
        _exe: &Path,
        _args: &[OsString],
        _environment: &[(OsString, OsString)],
        _cwd: &Path,
        _log: &Path,
        _progress: &mut dyn FnMut(&str),
    ) -> Result<u32> {
        Err(unsupported())
    }
    pub fn run_tool(
        _exe: &Path,
        _args: &[OsString],
        _environment: &[(OsString, OsString)],
        _work: &Path,
        _timeout: std::time::Duration,
        _max_stdout: u64,
    ) -> Result<super::ToolRun> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod source_tag_tests {
    #[test]
    fn va45_source_lookups_disable_lazy_fetch() {
        let source = std::env::current_dir().unwrap();
        let env = super::git_environment(&source).unwrap();
        for (key, value) in [
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ] {
            assert!(env.iter().any(|(k, v)| k == key && v == value), "{key}");
        }
    }
}
