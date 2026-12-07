//! `launch`, `stop`, `port-status`, `port-assets`, `port-invite`, `port-switch`,
//! `port-ingame`, `plan` and `remove` for local-dev ports (ports-m4.md P4.4, P4.6,
//! slice 1 and slice 2, JF1-JF3, SD13, SD15).

use crate::{confirm_output, print_json};
use nosblox_core::{
    Error, Result,
    ports::{
        active,
        control::{self, ConnectionState, SwitchRequest},
        ingame,
        join::{self, JoinRequest},
        prepared,
        queries::{exchange_invites, load},
        remove,
        session::{self, HostProbe, Layout, SessionKind, SessionRequest, Timeouts},
    },
};
use std::{io::Read, net::Ipv4Addr, path::Path};

pub use nosblox_core::ports::queries::PORT_PACKAGE;

pub fn status(
    catalog: &Path,
    data: &Path,
    package: &str,
    game_dir: Option<&Path>,
    json: bool,
) -> Result<()> {
    let package_record = load(catalog, package)?;
    let status = session::port_status(&package_record, data, game_dir)?;
    if json {
        // The existing members, plus reports, diffs and evidence. Reads only.
        return crate::reports::print_port_status(
            data,
            &package_record,
            &status,
            &mut std::io::stderr(),
        );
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
    let active = &status.active;
    match &active.rev {
        Some(rev) => println!(
            "Launch folder: {} (rev {rev}, current {})",
            active.dir.display(),
            yes_no(active.current)
        ),
        None => println!(
            "Launch folder: {} (empty; the next launch fills it)",
            active.dir.display()
        ),
    }
    for file in &active.files {
        println!("  runs {}", file.display());
    }
    let prepared = &status.prepared;
    match &prepared.digest {
        Some(digest) => println!(
            "Prepared folder: imported, complete {}, seeded {}, digest {digest}{}",
            yes_no(prepared.complete),
            yes_no(prepared.seeded),
            if prepared.dropped.is_empty() {
                String::new()
            } else {
                format!(", left out: {}", prepared.dropped.join(", "))
            }
        ),
        None => println!(
            "Prepared folder: not imported (nosblox port-assets {package} --import <folder>)"
        ),
    }
    let session = &status.session;
    let kind = match session.kind {
        Some(SessionKind::Play) => "Play",
        Some(SessionKind::LobbyHost) => "lobby host",
        Some(SessionKind::Joiner) => "joiner",
        None => "",
    };
    let at = session
        .address
        .as_deref()
        .map(|address| format!(" at {address}"))
        .unwrap_or_default();
    match (&session.id, session.running) {
        (Some(id), true) => println!("Session running: {id} ({kind}){at}"),
        (Some(id), false) => println!("Session running: no (last: {id}, {kind}{at}, ended)"),
        (None, _) => println!("Session running: no"),
    }
    if session.host_lost {
        println!("  Session host ended. Stop the remaining game before playing again.");
    }
    if let Some(host) = &session.host {
        println!("  lobby open: {}", yes_no(host.lobby_open));
    }
    if let Some(connection) = &session.connection {
        let server = connection.server.as_deref().unwrap_or("?");
        match connection.state {
            ConnectionState::Own => println!("  window: in its own lobby"),
            ConnectionState::Remote => println!("  window: joined the lobby at {server}"),
            ConnectionState::Menu => println!("  window: on the menu, in no lobby"),
        }
    }
    if let Some(outcome) = &session.join {
        println!("  join: {}", serde_json::json!(outcome));
    }
    if let Some(scan) = &session.code_scan {
        println!("  codeScan: {scan}");
    }
    Ok(())
}

/// `plan <port> [--game-dir <BO2>] [--json]`: read-only. What each port command
/// writes, which steps are done, the next one, and what `remove` would delete
/// (ports-m4.md P4.6).
pub fn plan(
    catalog: &Path,
    data: &Path,
    package: &str,
    game_dir: Option<&Path>,
    json: bool,
) -> Result<()> {
    let package = load(catalog, package)?;
    let status = session::port_status(&package, data, game_dir)?;
    let removal = remove::plan(&package, data, false)?;
    let layout = Layout::new(data, &package.id)?;
    let id = &package.id;
    let built = status.runtime.built && status.runtime.approved;
    let imported = status.prepared.imported && status.prepared.complete;
    let content = status.content.game_dir.is_some() && status.content.missing.is_empty();
    let next = if status.session.running {
        "stop"
    } else if !content {
        "game"
    } else if !built {
        "prepare"
    } else if !imported {
        "import"
    } else {
        "launch"
    };
    let steps = serde_json::json!([
        {"step": "game", "command": format!("nosblox plan {id} --game-dir <Black Ops 2 folder>"),
         "writes": [], "done": content},
        {"step": "prepare", "command": format!("nosblox prepare {id} --source <BO2Rust checkout> --yes --approve-native"),
         "writes": [layout.runtime_dir(&status.runtime.rev), active::dir(&layout)], "done": built},
        {"step": "import", "command": format!("nosblox port-assets {id} --import <prepared folder> --yes"),
         "writes": [layout.assets_dir()], "done": imported},
        {"step": "launch", "command": format!("nosblox launch {id} --yes"),
         "writes": [active::dir(&layout), layout.sessions_dir(), layout.saves_dir()], "done": false},
    ]);
    if json {
        return print_json(serde_json::json!({
            "package": id, "next": next, "steps": steps, "remove": removal,
        }));
    }
    for step in steps.as_array().into_iter().flatten() {
        let done = if step["done"] == true {
            "done"
        } else {
            "to do"
        };
        println!("[{done}] {}", step["command"].as_str().unwrap_or_default());
        for path in step["writes"].as_array().into_iter().flatten() {
            println!("    writes {}", path.as_str().unwrap_or_default());
        }
    }
    println!("Next: {next}");
    println!("`nosblox remove {id} --yes` would delete:");
    if removal.remove.is_empty() {
        println!("    nothing");
    }
    for target in &removal.remove {
        println!("    {} ({} files)", target.path.display(), target.files);
    }
    for path in &removal.keep {
        println!("  and keep {}", path.display());
    }
    Ok(())
}

/// `remove <port> [--remove-saves] --yes [--json]` (ports-m4.md P4.4, P4.6): deletes
/// the runtime and the prepared folder; saves stay unless `--remove-saves`.
pub fn remove(
    catalog: &Path,
    data: &Path,
    package: &str,
    yes: bool,
    remove_saves: bool,
    json: bool,
) -> Result<()> {
    let package = load(catalog, package)?;
    let plan = remove::plan(&package, data, remove_saves)?;
    if !json {
        if plan.remove.is_empty() {
            println!("Nothing to remove for {}", package.id);
        }
        for target in &plan.remove {
            println!(
                "Delete {} ({} files, {} bytes): {}",
                target.name,
                target.files,
                target.bytes,
                target.path.display()
            );
        }
        for path in &plan.keep {
            println!("Keep: {}", path.display());
        }
        println!("Native approvals stay; a rebuild with the same hashes needs no new approval.");
    }
    confirm_output(
        yes,
        if remove_saves {
            "Delete the runtime, the prepared folder and the saves?"
        } else {
            "Delete the runtime and the prepared folder? Saves stay."
        },
        !json,
    )?;
    let report = remove::remove(&package, data, remove_saves)?;
    if json {
        print_json(&report)?;
    } else {
        println!("Removed {} folders.", report.removed.len());
        for path in &report.leftovers {
            println!("Could not delete: {}", path.display());
        }
    }
    if !report.leftovers.is_empty() {
        return Err(Error::new(
            "CLEANUP_FAILED",
            format!(
                "{} moved folders could not be deleted; run `nosblox remove {}` again",
                report.leftovers.len(),
                package.id
            ),
        ));
    }
    Ok(())
}

/// `port-assets <package> --import <folder> [--game-dir <BO2>] --yes [--json]`.
pub fn import(
    catalog: &Path,
    data: &Path,
    package: &str,
    source: &Path,
    game_dir: Option<&Path>,
    yes: bool,
    json: bool,
) -> Result<()> {
    let package = load(catalog, package)?;
    let assets = Layout::new(data, &package.id)?.assets_dir();
    if !json {
        println!(
            "Prepared folder to import (only read): {}",
            source.display()
        );
        match game_dir {
            Some(dir) => println!("Black Ops 2 folder (only read): {}", dir.display()),
            None => println!("Black Ops 2 folder: not found (pass --game-dir)"),
        }
        println!("Copy into a new folder next to {}", assets.display());
        println!(
            "Run t6-prepare verify on the copy (at most {} s); keep it only if verify exits 0",
            prepared::DEFAULT_VERIFY_TIMEOUT.as_secs()
        );
        println!("Then replace {} with the copy", assets.display());
    }
    confirm_output(
        yes,
        &format!(
            "Import this prepared folder for {}, replacing the current one? Black Ops 2 is only read.",
            package.id
        ),
        !json,
    )?;
    let report = prepared::import(
        &package,
        data,
        source,
        game_dir,
        &prepared::ImportOptions::default(),
    )?;
    for path in &report.leftovers {
        eprintln!(
            "Could not remove {} yet; the next import removes it",
            path.display()
        );
    }
    if json {
        return print_json(&report);
    }
    println!(
        "Imported and verified: digest {}",
        report.prepared.digest.as_deref().unwrap_or("unknown")
    );
    Ok(())
}

/// What `launch bo2rust` starts (ports-m4.md slice 1, JF2, JF3).
pub enum LaunchMode {
    Play,
    Host(Ipv4Addr),
    Playtest {
        lan: Ipv4Addr,
        role: nosblox_core::ports::playtest::Role,
    },
    /// The friend's request from stdin; its code stays in memory.
    Join(Box<JoinRequest>),
}

/// Checks the launch options and, for `--join-stdin`, reads and checks the
/// request (at most 4 KiB) before anything else happens.
pub fn launch_mode(host: bool, lan_address: Option<&str>, join_stdin: bool) -> Result<LaunchMode> {
    match (host, lan_address, join_stdin) {
        (false, None, false) => Ok(LaunchMode::Play),
        (true, Some(address), false) => Ok(LaunchMode::Host(join::lan_address(address)?)),
        (true, None, false) => Err(Error::new(
            "LAN_ADDRESS",
            "--host needs --lan-address <this PC's private IPv4>",
        )),
        (false, None, true) => Ok(LaunchMode::Join(Box::new(read_join_stdin("launch")?))),
        _ => Err(Error::new(
            "UNSUPPORTED_OPTION",
            "Use --host with --lan-address, or --join-stdin, or neither (Play)",
        )),
    }
}

/// The friend's `nosblox-port-join/v1` from stdin: at most 4 KiB, checked strictly.
/// Its code stays in memory; no refusal quotes it. Diagnostics get its byte count
/// and the invite ID it names (`cli.stdin`), never its contents.
fn read_join_stdin(purpose: &str) -> Result<JoinRequest> {
    let mut bytes = Vec::with_capacity(join::MAX_REQUEST_BYTES + 1);
    std::io::stdin()
        .lock()
        .take(join::MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| {
            Error::new(
                "INVITE_INVALID",
                "The join request could not be read from stdin",
            )
        })?;
    let request = JoinRequest::parse(&bytes);
    crate::diag::stdin_request(
        purpose,
        bytes.len(),
        request.as_ref().ok().and_then(JoinRequest::invite_id),
    );
    request
}

/// What `port-switch` asks the window to do.
pub enum SwitchMode {
    /// The friend's request from stdin; its code stays in memory.
    Join(Box<JoinRequest>),
    Home,
    Leave,
}

/// Exactly one of `--join`, `--home` and `--leave`; `--join` reads its request first.
pub fn switch_mode(join: bool, home: bool, leave: bool) -> Result<SwitchMode> {
    match (join, home, leave) {
        (true, false, false) => Ok(SwitchMode::Join(Box::new(read_join_stdin("switch")?))),
        (false, true, false) => Ok(SwitchMode::Home),
        (false, false, true) => Ok(SwitchMode::Leave),
        _ => Err(Error::new(
            "UNSUPPORTED_OPTION",
            "Use exactly one of --join (request on stdin), --home or --leave",
        )),
    }
}

/// `port-switch <package> --join|--home|--leave [--json]` (SD13): the running lobby
/// host's window changes lobbies; its own lobby server keeps running. Nothing here
/// prints the friend's code (SD8): the report holds addresses, seq and state only.
pub fn switch(
    catalog: &Path,
    data: &Path,
    package: &str,
    mode: SwitchMode,
    json: bool,
) -> Result<()> {
    let package = load(catalog, package)?;
    let request = match &mode {
        SwitchMode::Join(request) => SwitchRequest::Join(request),
        SwitchMode::Home => SwitchRequest::Home,
        SwitchMode::Leave => SwitchRequest::Leave,
    };
    let report = control::switch(&package, data, request)?;
    if json {
        return print_json(&report);
    }
    let server = report.server.as_deref().unwrap_or("?");
    match mode {
        SwitchMode::Join(_) => println!(
            "Joined the lobby at {server} (player {}).",
            report.player.map_or("?".to_string(), |p| p.to_string())
        ),
        SwitchMode::Home => println!("Back in your own lobby at {server}."),
        SwitchMode::Leave => println!("Left to the menu; your own lobby keeps running."),
    }
    if let Some(scan) = &report.code_scan {
        println!("codeScan: {scan}");
    }
    Ok(())
}

/// `player_name` (`--player-name`) is this PC's in-game name; it is cleaned
/// (`session::player_name`) and an unusable one keeps the seat name (SD12).
pub fn launch(
    catalog: &Path,
    data: &Path,
    game_dir: Option<&Path>,
    mode: LaunchMode,
    player_name: Option<&str>,
    yes: bool,
    json: bool,
) -> Result<()> {
    let package = load(catalog, PORT_PACKAGE)?;
    let request = match &mode {
        LaunchMode::Play => SessionRequest::Play,
        LaunchMode::Host(lan) | LaunchMode::Playtest { lan, .. } => {
            SessionRequest::LobbyHost { lan: *lan }
        }
        LaunchMode::Join(request) => SessionRequest::Joiner { request },
    };
    let mut plan = session::plan_session(&package, data, game_dir, &request, Timeouts::default())?
        .with_player_name(player_name);
    if let LaunchMode::Playtest { role, .. } = mode {
        plan.playtest = Some(role);
    }
    if !json {
        for line in plan.describe() {
            println!("{line}");
        }
    }
    let question = match (&plan.lobby, &plan.join) {
        (Some(lobby), _) => format!(
            "Host {} for friends on {}: 1 lobby server and 1 window? Black Ops 2 is only read.",
            plan.package, lobby.bind
        ),
        (_, Some(join)) => format!(
            "Join the {} host at {}: verify, protocol check, world build (about 1-2 minutes), 1 window? Black Ops 2 is only read.",
            plan.package, join.address
        ),
        _ => format!(
            "Start this {} session: 1 server and {} clients on loopback? Black Ops 2 is only read.",
            plan.package,
            plan.clients.len()
        ),
    };
    // The joiner's stdin is the request, so it never answers a prompt.
    let interactive = !json && !matches!(mode, LaunchMode::Join(_));
    confirm_output(yes, &question, interactive)?;
    let spawn = |session_dir: &Path| spawn_host(catalog, data, session_dir);
    let report = match &mode {
        LaunchMode::Join(request) => session::start_joiner(&plan, data, request.invite(), spawn)?,
        _ => session::start(&plan, data, spawn)?,
    };
    let joined = |what: &str| -> Result<()> {
        if json {
            return print_json(serde_json::json!({
                "package": report.package,
                "sessionId": report.session_id,
                "address": report.server,
            }));
        }
        println!(
            "Session {} {what} {}. Stop it with `nosblox stop {}`.",
            report.session_id, report.server, report.package
        );
        Ok(())
    };
    match report.kind {
        Some(SessionKind::LobbyHost) => joined("hosting on"),
        Some(SessionKind::Joiner) => joined("joining the host at"),
        _ => {
            if json {
                return print_json(&report);
            }
            println!(
                "Session {} running: server {}, {} clients. Stop it with `nosblox stop {}`.",
                report.session_id, report.server, report.clients, report.package
            );
            Ok(())
        }
    }
}

/// `port-invite <package> --json`: only while a lobby host's server runs. It is
/// the only command that prints the join code (ports-m4.md SD8).
pub fn invite(catalog: &Path, data: &Path, package: &str, json: bool) -> Result<()> {
    let package = load(catalog, package)?;
    if !json {
        return Err(Error::new(
            "UNSUPPORTED_OPTION",
            "port-invite prints only JSON for the desktop backend; pass --json",
        ));
    }
    print_json(session::port_invite(&package, data)?)
}

/// `port-ingame <package> --json` (SD15): the request is read from stdin first (at
/// most 4 KiB; empty means answers only). The report holds IDs, seqs and the window's
/// connection: never a display name or a code.
pub fn ingame(catalog: &Path, data: &Path, package: &str, json: bool) -> Result<()> {
    let mut bytes = Vec::with_capacity(ingame::MAX_FILE + 1);
    std::io::stdin()
        .lock()
        .take(ingame::MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| {
            Error::new(
                "INGAME_REQUEST",
                "The in-game invite request could not be read from stdin",
            )
        })?;
    let package = load(catalog, package)?;
    if !json {
        return Err(Error::new(
            "UNSUPPORTED_OPTION",
            "port-ingame prints only JSON for the desktop backend; pass --json",
        ));
    }
    print_json(exchange_invites(&package, data, &bytes)?)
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

/// The session host's environment: the game allowlist plus this run's diagnostics
/// settings (`NOSBLOX_DIAG`, `_DIR`, `_HOST`) and its op (`NOSBLOX_DIAG_OP`), so the
/// host's records carry the op that started it. None of these hold a secret, and the
/// host builds each game's environment from the allowlist again, so they stop there.
fn host_environment() -> Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    let mut environment = nosblox_core::supervisor::game_environment()?;
    for key in ["NOSBLOX_DIAG", "NOSBLOX_DIAG_DIR", "NOSBLOX_DIAG_HOST"] {
        if let Some(value) = std::env::var_os(key) {
            environment.push((key.into(), value));
        }
    }
    if let Some(op) = nosblox_diag::op() {
        environment.push(("NOSBLOX_DIAG_OP".into(), op.into()));
    }
    Ok(environment)
}

/// Starts this binary as the session host: no inherited handles, the explicit
/// environment allowlist, no console window. It outlives this CLI process. It
/// gets this process's catalog directory, so its revocation check reads the same
/// bundled records (`crate::host_args`).
fn spawn_host(catalog: &Path, data: &Path, session_dir: &Path) -> Result<HostProbe> {
    #[cfg(windows)]
    {
        use nosblox_core::util;
        let child = util::spawn_no_handles(
            &std::env::current_exe()?,
            &crate::host_args(catalog, data, &["__port-host"], session_dir)?,
            &host_environment()?,
        )?;
        Ok(Box::new(move || match child.try_wait() {
            Ok(Some(code)) => Some(format!("exit code {code}")),
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        }))
    }
    // Its own process group: no terminal signal reaches it when the CLI's terminal
    // closes, and it outlives the CLI and the desktop.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe()?)
            .args(crate::host_args(
                catalog,
                data,
                &["__port-host"],
                session_dir,
            )?)
            .env_clear()
            .envs(host_environment()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        Ok(Box::new(move || match child.try_wait() {
            Ok(Some(status)) => Some(status.to_string()),
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        }))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (data, session_dir);
        Err(Error::new(
            "UNSUPPORTED_PLATFORM",
            "Port sessions require Windows or Unix",
        ))
    }
}
