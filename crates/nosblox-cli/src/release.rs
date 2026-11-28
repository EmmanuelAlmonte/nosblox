//! `release plan|setup|approve|play|status|stop|remove <entry>` for entries whose
//! manifest has `release.execution: pinned-release` (ports-m4.md, "Amendment:
//! pinned releases (HX11, 2026-11-19)"). Every command takes `--json` and prints
//! the core module's shapes (`nosblox_core::ports::release`).
//!
//! Obtaining uses only the existing paths: a local file with the pinned bytes
//! (`--file`, or the Downloads folder) through the cache import, and for a
//! `direct` pin the existing HTTPS fetch of `install`/`fetch` (`crate::acquire`),
//! only with `--approve-download`.

use crate::{confirm_output, print_json};
use clap::Subcommand;
use nosblox_core::{
    Error, Result,
    cache::Cache,
    catalog::{Artifact, Package, PinSize, ReleaseArtifact},
    ports::release::{self, PlayOptions, ReleaseLayout, Stage},
};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum ReleaseAction {
    /// Read-only: what will be obtained, unpacked, approved and run. Its JSON is
    /// everything the one consent screen shows, with the digest `approve` needs.
    Plan {
        package: String,
        #[arg(long)]
        json: bool,
    },
    /// Obtains the pinned files (a local copy, or with --approve-download the
    /// official HTTPS source) and unpacks them into nosblox's own folder.
    Setup {
        package: String,
        /// A local copy of a pinned file; repeatable. Downloads is also searched.
        #[arg(long = "file")]
        files: Vec<PathBuf>,
        #[arg(long)]
        approve_download: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Approves exactly the plan's files to approve (consent, not a safety claim).
    Approve {
        package: String,
        /// The `digest` of the plan the player saw.
        #[arg(long)]
        expect_plan: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Starts the run target under the ports supervisor; returns once it started.
    Play {
        package: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    Status {
        package: String,
        #[arg(long)]
        json: bool,
    },
    Stop {
        package: String,
        #[arg(long)]
        json: bool,
    },
    /// Deletes nosblox's own release folder for the entry; the cache, approvals,
    /// session logs, saves and the player's own files stay.
    Remove {
        package: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// The long-lived owner of one release session's Job Object.
    #[command(name = "__host", hide = true)]
    Host {
        #[arg(long)]
        session_dir: PathBuf,
    },
}

/// The one place a pinned-release manifest is found: `<catalog>/manifests/<id>.json`,
/// which is also where the curated catalog keeps an entry's current pin
/// (`registry/catalog/README.md`).
pub fn load(catalog: &Path, package: &str) -> Result<Package> {
    if package.is_empty()
        || package.len() > 80
        || !package
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::new("INVALID_MANIFEST", "Invalid entry id"));
    }
    let path = catalog.join("manifests").join(format!("{package}.json"));
    if !path.is_file() {
        return Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            format!("No entry {package} in the catalog"),
        ));
    }
    let manifest = Package::load(&path)?;
    if manifest.id != package {
        return Err(Error::new(
            "INVALID_MANIFEST",
            "The manifest's id differs from its file name",
        ));
    }
    release::release_of(&manifest)?;
    Ok(manifest)
}

pub fn run(catalog: &Path, data: &Path, action: &ReleaseAction) -> Result<()> {
    match action {
        ReleaseAction::Plan { package, json } => plan(&load(catalog, package)?, data, *json),
        ReleaseAction::Setup {
            package,
            files,
            approve_download,
            yes,
            json,
        } => setup(
            &load(catalog, package)?,
            data,
            files,
            *approve_download,
            *yes,
            *json,
        ),
        ReleaseAction::Approve {
            package,
            expect_plan,
            yes,
            json,
        } => approve(&load(catalog, package)?, data, expect_plan, *yes, *json),
        ReleaseAction::Play { package, yes, json } => {
            play(&load(catalog, package)?, data, *yes, *json)
        }
        ReleaseAction::Status { package, json } => {
            let status = release::status(&load(catalog, package)?, data)?;
            if *json {
                return print_json(&status);
            }
            println!("{} {}: {:?}", status.package, status.version, status.stage);
            for artifact in &status.artifacts {
                println!(
                    "  {}: cached {}, unpacked {}",
                    artifact.id, artifact.cached, artifact.unpacked
                );
            }
            if let Some(problem) = &status.problem {
                println!("  {problem}");
            }
            for file in &status.user_files {
                match &file.problem {
                    None => println!("  Your file {}: checked", file.id),
                    Some(problem) => println!("  Your file {}: {problem}", file.id),
                }
            }
            match (&status.session.id, status.session.running) {
                (Some(id), true) => println!("Session running: {id}"),
                (Some(id), false) => println!("Session running: no (last: {id})"),
                (None, _) => println!("Session running: no"),
            }
            Ok(())
        }
        ReleaseAction::Stop { package, json } => {
            let report = release::stop(&load(catalog, package)?, data)?;
            if *json {
                return print_json(&report);
            }
            println!(
                "Stopped {} (exit {:?}{}).",
                report.package,
                report.exit_code,
                if report.terminated {
                    ", ended by nosblox"
                } else {
                    ""
                }
            );
            Ok(())
        }
        ReleaseAction::Remove { package, yes, json } => {
            remove(&load(catalog, package)?, data, *yes, *json)
        }
        ReleaseAction::Host { session_dir } => host(data, session_dir),
    }
}

fn plan(package: &Package, data: &Path, json: bool) -> Result<()> {
    let plan = release::plan(package, data)?;
    let removal = release::removal_plan(package, data)?;
    if json {
        let mut value = serde_json::to_value(&plan)?;
        value["remove"] = serde_json::to_value(&removal)?;
        return print_json(value);
    }
    println!(
        "{} {} for {} (next: {:?})",
        plan.package,
        plan.version,
        plan.platform.as_str(),
        plan.stage
    );
    for item in &plan.obtain {
        println!(
            "Obtain {} | {} bytes | {} | {}{}",
            item.filename,
            item.size,
            item.source_url,
            item.acquisition,
            if item.cached { " (cached)" } else { "" }
        );
    }
    for item in &plan.unpack {
        println!("Unpack into {}", item.into.display());
    }
    println!(
        "Run {} {} in {}",
        plan.run.exe,
        plan.run.args.join(" "),
        plan.run.working_dir.display()
    );
    if !plan.approvals_known {
        println!("Files to approve: known once every file above is obtained");
    }
    for item in &plan.approvals {
        println!(
            "Approve {} ({} bytes, sha256 {}){}",
            item.name,
            item.size,
            item.sha256,
            if item.approved { " approved" } else { "" }
        );
    }
    if let Some(digest) = &plan.digest {
        println!("Plan digest: {digest}");
    }
    Ok(())
}

/// The existing v1 artifact shape the CLI's HTTPS fetch takes, from a release pin.
fn as_fetch_artifact(artifact: &ReleaseArtifact) -> Artifact {
    Artifact {
        id: artifact.id.clone(),
        filename: artifact.filename.clone(),
        size: PinSize::Resolved(artifact.size),
        sha256: artifact.sha256.clone(),
        source_url: artifact.source_url.clone(),
        checked_on: artifact.checked_on.clone(),
        acquisition: artifact.acquisition.clone(),
        format: artifact.format.clone(),
    }
}

fn setup(
    package: &Package,
    data: &Path,
    files: &[PathBuf],
    approve_download: bool,
    yes: bool,
    json: bool,
) -> Result<()> {
    // Admission, the run target, size bounds and the blocklist, before anything.
    let before = release::plan(package, data)?;
    if !json {
        for item in before.obtain.iter().filter(|item| !item.cached) {
            println!(
                "Obtain {} | {} bytes | {} | {}",
                item.filename, item.size, item.source_url, item.acquisition
            );
        }
        for item in before.unpack.iter().filter(|item| !item.unpacked) {
            println!("Unpack into {}", item.into.display());
        }
        for path in &before.setup_replaces {
            println!("Delete (written by the program inside a folder unpacked fresh): {path}");
        }
    }
    confirm_output(
        yes,
        &if before.setup_replaces.is_empty() {
            format!(
                "Set up {}: obtain and unpack its pinned files into nosblox's own folder?",
                package.id
            )
        } else {
            format!(
                "Set up {}: obtain and unpack its pinned files into nosblox's own folder, deleting {} files the program wrote there?",
                package.id,
                before.setup_replaces.len()
            )
        },
        !json,
    )?;
    let downloads: Vec<PathBuf> = nosblox_core::setup::downloads_dir().into_iter().collect();
    let obtained = release::import_files(package, data, files, &downloads)?;
    for file in files {
        if !obtained.iter().any(|item| &item.from == file) {
            eprintln!(
                "{} does not match a pinned file that is still needed (size or SHA-256); it was not used",
                file.display()
            );
        }
    }
    let layout = ReleaseLayout::new(data, &package.id)?;
    let target = release::target(
        package,
        release::this_platform()
            .ok_or_else(|| Error::new("UNSUPPORTED_PLATFORM", "Unknown platform"))?,
    )?;
    let mut downloaded = vec![];
    for artifact in &target.artifacts {
        let unpacked = release::read_record(&layout, artifact)
            .ok()
            .flatten()
            .is_some();
        if unpacked || release::cached(data, artifact)?.is_some() {
            continue;
        }
        if artifact.acquisition != "direct" {
            return Err(Error::new(
                "MANUAL_REQUIRED",
                release::manual_steps(artifact),
            ));
        }
        // The existing download path: refused without --approve-download.
        let path = crate::acquire(
            &as_fetch_artifact(artifact),
            &Cache::new(data)?,
            data,
            approve_download,
            !json,
        )?;
        downloaded.push(json!({"artifact": artifact.id, "cached": path}));
    }
    let report = release::setup(package, data)?;
    let after = release::plan(package, data)?;
    if json {
        return print_json(json!({
            "package": package.id,
            "obtained": obtained,
            "downloaded": downloaded,
            "setup": report,
            "plan": after,
        }));
    }
    for item in &report.unpacked {
        println!(
            "{} {}: {} files in {}",
            if item.reused { "Kept" } else { "Unpacked" },
            item.artifact,
            item.files,
            item.dir.display()
        );
    }
    if after.stage == Stage::Approve
        && let Some(digest) = &after.digest
    {
        println!(
            "Next: review the files to approve with `nosblox release plan {}`, then `nosblox release approve {} --expect-plan {digest} --yes`",
            package.id, package.id
        );
    }
    Ok(())
}

fn approve(package: &Package, data: &Path, digest: &str, yes: bool, json: bool) -> Result<()> {
    let plan = release::plan(package, data)?;
    if !json {
        for item in plan.approvals.iter().filter(|item| !item.approved) {
            println!(
                "Approve {} ({} bytes, sha256 {}, from {})",
                item.name, item.size, item.sha256, item.source
            );
        }
    }
    confirm_output(
        yes,
        &format!(
            "Approve these files of {} to run on this PC? Approval is consent, not a safety claim.",
            package.id
        ),
        !json,
    )?;
    let report = release::approve(package, data, digest, true)?;
    if json {
        return print_json(&report);
    }
    println!("Approved {} files.", report.approved.len());
    Ok(())
}

fn play(package: &Package, data: &Path, yes: bool, json: bool) -> Result<()> {
    let plan = release::plan_play(package, data, PlayOptions::default())?;
    if !json {
        for line in plan.describe() {
            println!("{line}");
        }
    }
    confirm_output(yes, &format!("Start {}?", package.id), !json)?;
    let report = release::start(&plan, data, |dir| spawn_host(data, dir))?;
    if json {
        return print_json(&report);
    }
    println!(
        "Session {} running (pid {}). Stop it with `nosblox release stop {}`.",
        report.session_id, report.pid, report.package
    );
    Ok(())
}

fn remove(package: &Package, data: &Path, yes: bool, json: bool) -> Result<()> {
    let plan = release::removal_plan(package, data)?;
    if !json {
        match &plan.remove {
            Some(target) => {
                println!(
                    "Delete {} ({} files, {} bytes)",
                    target.path.display(),
                    target.files,
                    target.bytes
                );
                for path in &target.unrecorded {
                    println!("  written there by the program: {path}");
                }
            }
            None => println!("Nothing to remove for {}", package.id),
        }
        for line in &plan.keep {
            println!("Keep: {line}");
        }
    }
    confirm_output(
        yes,
        &format!(
            "Delete {}'s release folder? Saves and your own files stay.",
            package.id
        ),
        !json,
    )?;
    let report = release::remove(package, data)?;
    if json {
        print_json(&report)?;
    } else {
        println!("Removed {}.", package.id);
    }
    if !report.leftovers.is_empty() {
        return Err(Error::new(
            "CLEANUP_FAILED",
            format!(
                "A moved folder could not be deleted; run `nosblox release remove {} --yes` again",
                package.id
            ),
        ));
    }
    Ok(())
}

/// Hidden `release __host`: checks its folder is a release session folder.
fn host(data: &Path, session_dir: &Path) -> Result<()> {
    let actual = session_dir.canonicalize()?;
    let sessions = actual
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == "sessions"))
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|ports| ports.file_name().is_some_and(|name| name == "ports"))
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    if sessions != Some(data.canonicalize()?) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "The session host must use a declared session folder",
        ));
    }
    release::host_session(data, &actual)
}

/// Starts this binary as the session host: no inherited handles, the explicit
/// environment allowlist, no console window. It outlives this CLI process.
fn spawn_host(data: &Path, session_dir: &Path) -> Result<nosblox_core::ports::session::HostProbe> {
    #[cfg(windows)]
    {
        use nosblox_core::util;
        let child = util::spawn_no_handles(
            &std::env::current_exe()?,
            &[
                "--data-dir".into(),
                util::ordinary_child_path(data)?.into_os_string(),
                "release".into(),
                "__host".into(),
                "--session-dir".into(),
                util::ordinary_child_path(&session_dir.canonicalize()?)?.into_os_string(),
            ],
            &nosblox_core::supervisor::game_environment()?,
        )?;
        Ok(Box::new(move || match child.try_wait() {
            Ok(Some(code)) => Some(format!("exit code {code}")),
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        }))
    }
    #[cfg(not(windows))]
    {
        let _ = (data, session_dir);
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Running a pinned release is built for Windows only so far",
        ))
    }
}
