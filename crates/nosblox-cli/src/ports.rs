//! `launch`, `stop` and `port-status` for local-dev ports (ports-m4.md slice 1).

use crate::{confirm_output, print_json};
use nosblox_core::{
    Error, Result,
    catalog::Package,
    ports::session::{self, HostProbe, Timeouts},
};
use std::path::Path;

/// The only port with `execution: local-dev`.
pub const PORT_PACKAGE: &str = "bo2rust";

fn load(catalog: &Path, package: &str) -> Result<Package> {
    if package != PORT_PACKAGE {
        return Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            format!("Only {PORT_PACKAGE} is a runnable port; other ports validate only"),
        ));
    }
    Package::load(&catalog.join(format!("manifests/{PORT_PACKAGE}.json")))
}

pub fn status(
    catalog: &Path,
    data: &Path,
    package: &str,
    game_dir: Option<&Path>,
    json: bool,
) -> Result<()> {
    let status = session::port_status(&load(catalog, package)?, data, game_dir)?;
    if json {
        return print_json(&status);
    }
    let yes_no = |value: bool| if value { "yes" } else { "no" };
    match &status.content.game_dir {
        Some(dir) => println!("Black Ops 2 folder: {}", dir.display()),
        None => println!("Black Ops 2 folder: not given (pass --game-dir)"),
    }
    for file in &status.content.missing {
        println!("  missing: {file}");
    }
    println!(
        "Runtime {}: built {}, approved {}",
        status.runtime.rev,
        yes_no(status.runtime.built),
        yes_no(status.runtime.approved)
    );
    println!(
        "Assets: profile.json {}, transform.json {}, bound {}",
        yes_no(status.assets.profile),
        yes_no(status.assets.transform),
        yes_no(status.assets.bound)
    );
    match &status.session.id {
        Some(id) => println!("Session running: {id}"),
        None => println!("Session running: no"),
    }
    Ok(())
}

pub fn launch(
    catalog: &Path,
    data: &Path,
    game_dir: Option<&Path>,
    yes: bool,
    json: bool,
) -> Result<()> {
    let package = load(catalog, PORT_PACKAGE)?;
    let plan = session::plan_launch(&package, data, game_dir, Timeouts::default())?;
    if !json {
        for line in plan.describe() {
            println!("{line}");
        }
    }
    confirm_output(
        yes,
        &format!(
            "Start this {} session: 1 server and {} clients on loopback? Black Ops 2 is only read.",
            plan.package,
            plan.clients.len()
        ),
        !json,
    )?;
    let report = session::start(&plan, data, |session_dir| spawn_host(data, session_dir))?;
    if json {
        return print_json(&report);
    }
    println!(
        "Session {} running: server {}, {} clients. Stop it with `nosblox stop {}`.",
        report.session_id, report.server, report.clients, report.package
    );
    Ok(())
}

pub fn stop(catalog: &Path, data: &Path, package: &str, json: bool) -> Result<()> {
    let report = session::stop(&load(catalog, package)?, data)?;
    if json {
        return print_json(&report);
    }
    for exit in &report.exits {
        match exit.code {
            Some(code) => println!("{} exited with code {code}", exit.role),
            None => println!("{} exit unknown", exit.role),
        }
    }
    println!("Stopped {}.", report.package);
    Ok(())
}

/// Hidden `__port-host`: the long-lived owner of one session's Job Object.
pub fn host(data: &Path, session_dir: &Path) -> Result<()> {
    let sessions = data
        .join("ports")
        .join(PORT_PACKAGE)
        .join("sessions")
        .canonicalize()?;
    let actual = session_dir.canonicalize()?;
    if actual.parent() != Some(sessions.as_path()) {
        return Err(Error::new(
            "PATH_ESCAPE",
            "The session host must use a declared session folder",
        ));
    }
    session::host_session(data, &actual)
}

/// Starts this binary as the session host: no inherited handles, the explicit
/// environment allowlist, no console window. It outlives this CLI process.
fn spawn_host(data: &Path, session_dir: &Path) -> Result<HostProbe> {
    #[cfg(windows)]
    {
        use nosblox_core::util;
        let child = util::spawn_no_handles(
            &std::env::current_exe()?,
            &[
                "--data-dir".into(),
                util::ordinary_child_path(data)?.into_os_string(),
                "__port-host".into(),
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
            "UnsupportedWindows",
            "Port sessions require Windows Job Objects",
        ))
    }
}
