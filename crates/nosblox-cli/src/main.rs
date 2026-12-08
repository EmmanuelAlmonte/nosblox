use clap::{Parser, Subcommand};
use nosblox_core::{
    Error, Result,
    cache::{ArtifactPin, Cache, Provenance},
    catalog::{Artifact, Operation, Package, Registry},
    components::{self, ArchiveFormat, ArchiveMember, ManualCheck, ManualSpec},
    deploy::{self, Change, Engine, Plan, PlanRequest, State},
    detect,
    ports::runtime,
    supervisor, util,
};
use serde_json::{Value, json};
mod blocklist;
mod bridge;
mod diag;
mod fetch;
mod hub;
mod ports;
mod release;
mod reports;
#[cfg(test)]
mod reports_tests;
mod setup;
mod user_files;
use bridge::{cached_pin, check_digest, plan_digest, preview};
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "nosblox",
    version,
    about = "Local hash-pinned game package deployment and restoration"
)]
struct Cli {
    #[arg(long, global = true)]
    steam_root: Vec<PathBuf>,
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    catalog_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    Games,
    #[command(args_conflicts_with_subcommands = true)]
    Catalog {
        #[command(subcommand)]
        view: Option<hub::CatalogView>,
        package: Option<String>,
    },
    /// Installed entries against the catalog's current listed pins (reads only).
    Updates {
        #[arg(long)]
        json: bool,
    },
    Validate {
        file: PathBuf,
    },
    Components {
        #[command(subcommand)]
        command: ComponentAction,
    },
    Plan {
        package: String,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        full_baseline: bool,
        #[arg(long)]
        json: bool,
    },
    Install {
        package: String,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        full_baseline: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        approve_download: bool,
        #[arg(long)]
        approve_native: bool,
        #[arg(long)]
        expect_plan: Option<String>,
        #[arg(long)]
        expect_approvals: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Launch {
        package: String,
        #[arg(long)]
        yes: bool,
        /// Black Ops 2 folder for `launch bo2rust` (until detection is wired in).
        #[arg(long)]
        game_dir: Option<PathBuf>,
        /// `launch bo2rust --host --lan-address <ipv4>`: host a lobby for friends
        /// (ports-m4.md JF2).
        #[arg(long)]
        host: bool,
        /// This PC's private IPv4 (RFC1918), or loopback for local tests only.
        #[arg(long)]
        lan_address: Option<String>,
        /// `launch bo2rust --join-stdin --yes`: join from a `nosblox-port-join/v1`
        /// request on stdin, at most 4 KiB (ports-m4.md JF3, SD9).
        #[arg(long)]
        join_stdin: bool,
        /// `launch bo2rust --player-name=<name>`: this PC's in-game name (the
        /// player's nosblox name); cleaned to printable ASCII, at most 24 characters
        /// (ports-m4.md SD12). Without it the seat name stays.
        #[arg(long)]
        player_name: Option<String>,
        /// Drives the approved native BO2Rust frontend until the player spawns.
        #[arg(long, hide = true, requires_all = ["host", "yes"])]
        playtest: Option<nosblox_core::ports::playtest::Role>,
        #[arg(long)]
        json: bool,
    },
    /// The running lobby host's invite (`port-invite bo2rust --json`). It holds the
    /// join code; only the desktop backend reads it (ports-m4.md JF2, SD8).
    PortInvite {
        package: String,
        #[arg(long)]
        json: bool,
    },
    /// In-game invites of the running lobby host's window (ports-m4.md SD15): mirrors
    /// the `nosblox-port-ingame/v1` offers on stdin (at most 4 KiB; empty stdin reads
    /// answers only) into `control/invites.json` and takes the window's answers.
    /// Prints only JSON, for the desktop backend.
    PortIngame {
        package: String,
        #[arg(long)]
        json: bool,
    },
    /// Moves the running lobby host's game window to a friend's lobby (`--join`, the
    /// `nosblox-port-join/v1` request on stdin, at most 4 KiB), back to its own lobby
    /// (`--home`) or to the menu (`--leave`), without restarting anything
    /// (`bo2rust-client-control/v1`, ports-m4.md SD13).
    PortSwitch {
        package: String,
        #[arg(long)]
        join: bool,
        #[arg(long)]
        home: bool,
        #[arg(long)]
        leave: bool,
        #[arg(long)]
        json: bool,
    },
    /// Orderly stop of a running port session (`stop bo2rust`).
    Stop {
        package: String,
        #[arg(long)]
        json: bool,
    },
    /// Content, runtime, approval, prepared folder and session state of a port.
    PortStatus {
        package: String,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Imports a prepared folder made by the port's own tool (`port-assets bo2rust
    /// --import <folder>`): copied, verified against the Black Ops 2 folder, then
    /// swapped in for the current one (ports-m4.md JF1).
    PortAssets {
        package: String,
        #[arg(long)]
        import: PathBuf,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Deletes a port's runtime and prepared folder; saves stay unless
    /// `--remove-saves` (ports-m4.md P4.4, P4.6).
    Remove {
        package: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        remove_saves: bool,
        #[arg(long)]
        json: bool,
    },
    Uninstall {
        package: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        remove_external_state: bool,
        /// Also remove game-created additions that still match the restore inventory.
        #[arg(long)]
        remove_game_additions: bool,
        #[arg(long)]
        json: bool,
    },
    Repair {
        package: Option<String>,
        #[arg(long)]
        rollback: bool,
        /// Also remove game-created additions when repairing a restore.
        #[arg(long)]
        remove_game_additions: bool,
        #[arg(long)]
        json: bool,
    },
    RecoverSessions {
        package: String,
        #[arg(long)]
        confirm_closed: bool,
    },
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Builds a local-dev port's pinned runtime from a git checkout and approves
    /// its native outputs (ports-m4.md P4.3).
    Prepare {
        package: String,
        /// The port's local git checkout; only read (`git archive`).
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        approve_native: bool,
        #[arg(long)]
        json: bool,
    },
    Verify {
        package: Option<String>,
        #[arg(long)]
        full: bool,
        #[arg(long)]
        json: bool,
    },
    /// Capability reports of a package's files: what their code can do. Never
    /// downloads or approves; writes only the report store.
    Inspect {
        package: String,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// The download step, apart from install: caches the pinned archives of the
    /// reviewed plan and installs nothing.
    Fetch {
        package: String,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        full_baseline: bool,
        #[arg(long)]
        expect_plan: String,
        #[arg(long)]
        approve_download: bool,
        #[arg(long)]
        json: bool,
    },
    /// Your own list of revoked hashes: a listed hash stops install and launch.
    Blocklist {
        #[command(subcommand)]
        command: BlocklistAction,
    },
    /// Your own game file for an entry: checked on this PC only (hub-redesign.md D6).
    UserFile {
        #[command(subcommand)]
        command: user_files::UserFileAction,
    },
    /// Entries with `execution: pinned-release` (ports-m4.md amendment HX11).
    Release {
        #[command(subcommand)]
        command: release::ReleaseAction,
    },
    /// This machine's diagnostics (docs/design/diagnostics.md): `diag export`.
    Diag {
        #[command(subcommand)]
        command: diag::DiagAction,
    },
    #[command(name = "__session-keeper", hide = true)]
    SessionKeeper {
        #[arg(long)]
        session_dir: PathBuf,
    },
    #[command(name = "__port-host", hide = true)]
    PortHost {
        #[arg(long)]
        session_dir: PathBuf,
    },
}
#[derive(Subcommand)]
enum BlocklistAction {
    Add {
        sha256: String,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        yes: bool,
    },
    Remove {
        sha256: String,
        #[arg(long)]
        yes: bool,
    },
    List {
        #[arg(long)]
        json: bool,
    },
}
#[derive(Subcommand)]
enum ComponentAction {
    List {
        #[arg(long)]
        json: bool,
    },
    /// Checks a downloaded archive against its recorded pin and caches it. Without
    /// a component id the file is identified by its pinned size and SHA-256.
    Import {
        component: Option<String>,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        establish_pin: bool,
        #[arg(long)]
        acquired_on: Option<String>,
        #[arg(long)]
        game_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Looks for verified downloads in Downloads, Vortex, Mod Organizer 2 and any
    /// --dir folder; read-only unless --import caches the matches.
    Scan {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        import: bool,
        #[arg(long = "dir")]
        dirs: Vec<PathBuf>,
    },
}
fn main() {
    // First: a panic anywhere below (also in the session host) leaves an `app.panic`
    // record once `diag::start` has set up the sink (docs/design/diagnostics.md 4.1).
    nosblox_diag::install_panic_hook();
    use clap::{CommandFactory, FromArgMatches};
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches)
        .unwrap_or_else(|error| error.format(&mut Cli::command()).exit());
    let diagnostics = diag::start(&matches, diag_data_dir(&cli).as_deref());
    let result = run(cli);
    diag::exit(&diagnostics, &result);
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

/// The data folder this run's diagnostics go to: the one `run` uses. Commands that
/// use no data folder (and `diag export`, which only reads) write no records.
fn diag_data_dir(cli: &Cli) -> Option<PathBuf> {
    match &cli.command {
        Action::Games
        | Action::Validate { .. }
        | Action::Diag { .. }
        | Action::Catalog { view: None, .. }
        | Action::Components {
            command: ComponentAction::List { json: false },
        } => None,
        _ => cli.data_dir.clone().or_else(|| util::data_dir().ok()),
    }
}
fn print_json(value: impl serde::Serialize) -> Result<()> {
    #[cfg(test)]
    if reports_tests::capture_run_json(&value)? {
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

// Status, repair and verify keep their existing JSON-by-default contract.
/// RV2: the `status --json` item of a deployment whose game folder is not there. Same
/// members as any item; nothing in the folder is read, so the game counts as missing,
/// kept component files as changed, and there is no approval, session or evidence.
fn folder_missing_status(
    ledger: &deploy::Ledger,
    error: &nosblox_core::Error,
    component_ids: &[String],
) -> Result<Value> {
    let components: Vec<_> = component_ids
        .iter()
        .map(|id| {
            let kept: Vec<_> = ledger
                .plan
                .verified_present
                .iter()
                .filter(|p| p.component == *id)
                .map(|p| p.path.clone())
                .collect();
            json!({"id":id,"satisfied_in_place":!kept.is_empty(),"kept_files":kept.len(),"kept_changed":kept})
        })
        .collect();
    let mut item = json!({"package":ledger.plan.package_id,"version":ledger.plan.package_version,"package_sha256":ledger.plan.source_artifacts.iter().find(|artifact| artifact.id == ledger.plan.package_id).map(|artifact| &artifact.sha256),"game_root":ledger.plan.game_root,"state":ledger.state,"sequence":ledger.sequence,"last_step":ledger.last_step,"external_state":ledger.plan.external_state,"native_approved":false,"approval_error":null,"game_drift":true,"game_missing":true,"drift_error":error.to_string(),"session_active":false,"session_error":null,"components":components,"evidence":null});
    add_game_additions_report(&mut item, ledger)?;
    Ok(item)
}

fn add_game_additions_report(value: &mut Value, ledger: &deploy::Ledger) -> Result<()> {
    if !ledger.unowned_additions.is_empty() {
        value["unowned_additions"] = serde_json::to_value(&ledger.unowned_additions)?;
    }
    if !ledger.retained_owned_directories.is_empty() {
        value["retained_owned_directories"] =
            serde_json::to_value(&ledger.retained_owned_directories)?;
    }
    if let Some(message) = ledger.game_additions_message() {
        value["game_additions_message"] = json!(message);
    }
    Ok(())
}

fn print_kept_game_additions(ledger: &deploy::Ledger) {
    if let Some(message) = ledger.game_additions_message() {
        println!("{message}");
    }
    for addition in &ledger.unowned_additions {
        println!(
            "Kept game addition: {}{}",
            addition.path,
            addition
                .kept_reason
                .as_deref()
                .map(|reason| format!(" ({reason})"))
                .unwrap_or_default()
        );
    }
    for directory in &ledger.retained_owned_directories {
        println!(
            "Kept nosblox-created directory: {}{}",
            directory.path,
            directory
                .kept_reason
                .as_deref()
                .map(|reason| format!(" ({reason})"))
                .unwrap_or_default()
        );
    }
}

fn run(cli: Cli) -> Result<()> {
    // Reads files only; needs no catalog, so it runs from any build on any machine.
    if let Action::Diag {
        command: diag::DiagAction::Export { since, corr, grep },
    } = &cli.command
    {
        let data = match &cli.data_dir {
            Some(path) => path.clone(),
            None => util::data_dir()?,
        };
        return diag::export(&data, since.as_deref(), corr.as_deref(), grep.as_deref());
    }
    let catalog = cli
        .catalog_dir
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .canonicalize()?;
    hub::bind(&catalog, &cli.command)?;
    match &cli.command {
        Action::Games => return games(&cli.steam_root),
        Action::Catalog {
            package,
            view: None,
        } => {
            // SkyCraft plus the one runnable port (ports-m4.md slice 1). The
            // desktop library is built from this listing.
            let read = |id: &str| -> Result<Value> {
                util::read_json(&catalog.join(format!("manifests/{id}.json")))
            };
            return print_json(match package.as_deref() {
                Some(ports::PORT_PACKAGE) => read(ports::PORT_PACKAGE)?,
                Some(id) => {
                    require_skycraft(id)?;
                    read("skycraft")?
                }
                None => json!([read("skycraft")?, read(ports::PORT_PACKAGE)?]),
            });
        }
        Action::Validate { file } => {
            let package = Package::load(file)?;
            let mut report = json!({"valid":true,"package":package.id,"kind":package.kind,"execution":package.execution().unwrap_or("not launched")});
            // Schema v2 only, so v1 output stays as it was (ADR 0014).
            if let Some(entry_kind) = package.entry_kind {
                report["entry_kind"] = entry_kind.as_str().into();
            }
            return print_json(report);
        }
        Action::Components {
            command: ComponentAction::List { json: false },
        } => return print_json(component_records(&catalog)?),
        _ => {}
    }
    let data = match cli.data_dir {
        Some(path) => path,
        None => util::data_dir()?,
    };
    if let Action::Catalog {
        view: Some(view), ..
    } = &cli.command
    {
        return hub::view(&catalog, &data, view);
    }
    if let Action::UserFile { command } = &cli.command {
        return user_files::run(&catalog, &data, command);
    }
    if let Action::Release { command } = &cli.command {
        return release::run(&catalog, &data, command);
    }
    if let Action::Prepare {
        package,
        source,
        yes,
        approve_native,
        json,
    } = &cli.command
    {
        return prepare_port(
            &catalog,
            &data,
            package,
            source,
            *yes,
            *approve_native,
            *json,
        );
    }
    let roots = if cli.steam_root.is_empty() {
        detect::default_steam_roots()
    } else {
        cli.steam_root
    };
    let engine = Engine::with_steam_roots(&data, roots)?;
    match cli.command {
        Action::Components {
            command:
                ComponentAction::Import {
                    component,
                    file,
                    establish_pin,
                    acquired_on,
                    game_dir,
                    json: _,
                },
        } => {
            // A component without a recorded pin keeps the first-acquisition path.
            let first_pin = component.as_ref().is_some_and(|id| {
                setup::manual_specs(&catalog)
                    .is_ok_and(|specs| specs.iter().any(|s| s.id == *id && s.pin.is_none()))
            });
            match component {
                Some(id) if first_pin => import_component(
                    &catalog,
                    &engine,
                    &id,
                    &file,
                    establish_pin,
                    acquired_on.as_deref(),
                    game_dir.as_deref(),
                ),
                component => print_json(setup::import(
                    &catalog,
                    &engine,
                    component.as_deref(),
                    &file,
                )?),
            }
        }
        Action::Components {
            command:
                ComponentAction::Scan {
                    json: _,
                    import,
                    dirs,
                },
        } => print_json(setup::scan(&catalog, &engine, &dirs, import)?),
        Action::Plan {
            package,
            game_dir,
            json,
            ..
        } if package == ports::PORT_PACKAGE => {
            let game_dir = port_game_dir(game_dir, engine.steam_roots())?;
            ports::plan(
                &catalog,
                &engine.data_dir,
                &package,
                game_dir.as_deref(),
                json,
            )
        }
        Action::Remove {
            package,
            yes,
            remove_saves,
            json,
        } => ports::remove(
            &catalog,
            &engine.data_dir,
            &package,
            yes,
            remove_saves,
            json,
        ),
        Action::Plan {
            package,
            game_dir,
            full_baseline,
            json,
        } => {
            if json {
                let (mut view, plan) = preview(
                    &catalog,
                    &engine,
                    &package,
                    game_dir.as_deref(),
                    full_baseline,
                )?;
                // Outside `plan` and the digest; computed after the preview and
                // never written (verification-and-tips.md 2.2, 2.5). The
                // blocklist outcome covers every hash `install` would check.
                let blocklist = reports::install_blocklist(&catalog, &engine, &plan);
                reports::add_plan_members(
                    &mut view,
                    &engine.data_dir,
                    &plan,
                    blocklist,
                    &mut io::stderr(),
                )?;
                return print_json(view);
            }
            let (plan, changes) = prepare(
                &catalog,
                &engine,
                &package,
                game_dir.as_deref(),
                full_baseline,
                false,
                true,
            )?;
            display_plan(&plan);
            let view = reports::plan_view(
                &engine.data_dir,
                &plan,
                Some(&changes),
                reports::runtime_downloads(&catalog),
                reports::Mode::Read,
                &mut io::stderr(),
            );
            view.print(false, &mut io::stdout())?;
            for required in
                nosblox_core::approval::missing(&engine.data_dir, &plan, &view.collected.memo)?
            {
                println!(
                    "NATIVE APPROVAL: {} | {} bytes | sha256 {} | source {} | approval {}",
                    required.artifact.name,
                    required.artifact.size,
                    required.artifact.sha256,
                    required.artifact.source,
                    required.approval.join(", ")
                );
            }
            Ok(())
        }
        Action::Install {
            package,
            game_dir,
            full_baseline,
            yes,
            approve_download,
            approve_native,
            expect_plan,
            expect_approvals,
            json,
        } => {
            if expect_plan.is_some() && approve_native && expect_approvals.is_none() {
                check_digest("", None)?;
            }
            // Compare before acquisition or approval writes, then compare the actual byte plan.
            if let Some(expected) = &expect_plan {
                let (view, _) = preview(
                    &catalog,
                    &engine,
                    &package,
                    game_dir.as_deref(),
                    full_baseline,
                )
                .map_err(|e| consent_error(e, expect_approvals.is_some()))?;
                check_digest(expected, view["digest"].as_str())?;
            }
            let (plan, changes) = prepare(
                &catalog,
                &engine,
                &package,
                game_dir.as_deref(),
                full_baseline,
                approve_download,
                !json,
            )
            .map_err(|e| consent_error(e, expect_approvals.is_some()))?;
            if let Some(expected) = &expect_plan {
                check_digest(expected, Some(&plan_digest(&plan)?))?;
            }
            if !json {
                display_plan(&plan);
            }
            let mut memo = install_approval_checked(
                &engine,
                &plan,
                &changes,
                reports::runtime_downloads(&catalog),
                approve_native,
                !json,
                expect_approvals.as_deref(),
                &mut io::stdout(),
                &mut io::stderr(),
            )?;
            confirm_output(
                yes,
                "Apply exactly this plan to the displayed game folder?",
                !json,
            )?;
            let ledger = install_with_rollback_memo(&engine, plan, &changes, json, &mut memo)?;
            print_json(
                json!({"package":ledger.plan.package_id,"state":ledger.state,"files":ledger.plan.writes.len(),"kept_in_place":ledger.plan.verified_present.len(),"data_dir":engine.data_dir}),
            )
        }
        Action::Launch {
            package,
            yes,
            game_dir,
            host,
            lan_address,
            join_stdin,
            player_name,
            playtest,
            json,
        } => {
            if package == ports::PORT_PACKAGE {
                // The joiner's request is read and checked before anything else.
                let mode = ports::launch_mode(host, lan_address.as_deref(), join_stdin)?;
                let mode = match (mode, playtest) {
                    (ports::LaunchMode::Host(lan), Some(role)) => {
                        ports::LaunchMode::Playtest { lan, role }
                    }
                    (mode, None) => mode,
                    _ => return Err(Error::new("PLAYTEST_ROLE", "A playtest needs --host")),
                };
                let game_dir = port_game_dir(game_dir, engine.steam_roots())?;
                return ports::launch(
                    &catalog,
                    &engine.data_dir,
                    game_dir.as_deref(),
                    mode,
                    player_name.as_deref(),
                    yes,
                    json,
                );
            }
            if host
                || lan_address.is_some()
                || join_stdin
                || player_name.is_some()
                || playtest.is_some()
            {
                return Err(Error::new(
                    "UNSUPPORTED_OPTION",
                    "--host, --lan-address, --join-stdin and --player-name apply only to launch bo2rust",
                ));
            }
            require_skycraft(&package)?;
            if game_dir.is_some() {
                return Err(Error::new(
                    "UNSUPPORTED_OPTION",
                    "--game-dir applies only to launch bo2rust; skycraft launches its deployed installation",
                ));
            }
            let _lock = engine.lock()?;
            let ledger = engine.load(&package)?;
            engine.require_installation_authority(&ledger)?;
            if ledger.state != State::Deployed {
                return Err(Error::new(
                    "NEEDS_REPAIR",
                    "Package is not deployed; install or repair first",
                ));
            }
            // RV2: a removed game is not an update; say so before the session and
            // drift checks (metadata only).
            deploy::refuse_missing_game(&ledger)?;
            if supervisor::is_game_active(&engine.data_dir, &ledger.plan.game_root)? {
                return Err(Error::new(
                    "GAME_ACTIVE",
                    "A verified game session already runs",
                ));
            }
            // The loader was either deployed or verified present (kept in place, not
            // owned); both carry the pinned hash that launch checks.
            let kept_loader = ledger
                .plan
                .verified_present
                .iter()
                .find(|entry| entry.path == "skse64_loader.exe");
            let (loader_path, loader_sha256) = ledger
                .plan
                .writes
                .iter()
                .find(|entry| entry.path == "skse64_loader.exe")
                .map(|entry| (&entry.path, &entry.post_sha256))
                .or(kept_loader.map(|entry| (&entry.path, &entry.sha256)))
                .ok_or_else(|| {
                    Error::new(
                        "LOADER_MISSING",
                        "Deployment does not contain the verified loader",
                    )
                })?;
            let request = supervisor::LaunchRequest {
                game_root: ledger.plan.game_root.clone(),
                game_executable: ledger.plan.game_executable.clone(),
                planned_game_sha256: ledger.plan.game_sha256.clone(),
                loader_relative: loader_path.clone(),
                loader_sha256: loader_sha256.clone(),
                logs: supervisor::declared_logs()?,
                data_dir: engine.data_dir.clone(),
            };
            // Drift is checked before deployed-file verification so game updates get the remedy.
            supervisor::drift_check(&request).map_err(|error| match kept_loader {
                Some(entry)
                    if error.code == "VERSION_MISMATCH" && error.message.starts_with("loader:") =>
                {
                    Error::new(
                        error.code,
                        format!("{} {}", error.message, deploy::present_drift_message(entry)),
                    )
                }
                _ => error,
            })?;
            // No report, state sentence or lineage on launch.
            approve_native_hashes_output(
                &engine,
                &ledger.plan,
                false,
                !json,
                None,
                &mut io::stdout(),
            )?;
            engine.check_execution_approval(&ledger.plan)?;
            engine.verify(&package, false)?;
            if !json {
                println!(
                    "Command: {}",
                    util::safe_join(&request.game_root, &request.loader_relative)?.display()
                );
                println!("Working directory: {}", request.game_root.display());
                println!("Ownership: {}", supervisor::OWNERSHIP);
            }
            confirm_output(
                yes,
                "Launch this exact verified SKSE loader? Prism may ask Emma to sign in and download Minecraft/Java.",
                !json,
            )?;
            // Consent/revocation may change while the confirmation prompt is open.
            engine.check_execution_approval(&ledger.plan)?;
            let report = supervisor::launch_with_keeper(&request, |session_dir| {
                spawn_keeper(&engine.data_dir, session_dir)?;
                // The assigned root is still suspended; recheck after keeper readiness.
                engine.check_execution_approval(&ledger.plan)?;
                engine.verify(&package, false)?;
                Ok(())
            })?;
            print_json(&report)?;
            if report
                .game_exits
                .iter()
                .any(|exit| exit.exit_code.is_some_and(|code| code != 0))
                || report
                    .root_exit
                    .as_ref()
                    .is_some_and(|exit| exit.exit_code.is_some_and(|code| code != 0))
            {
                return Err(Error::new(
                    "PROCESS_EXIT",
                    "A supervised process exited with a nonzero status; inspect the collected session logs",
                ));
            }
            Ok(())
        }
        Action::Uninstall {
            package,
            yes,
            remove_external_state,
            remove_game_additions,
            json,
        } => {
            if package == ports::PORT_PACKAGE {
                return Err(Error::new(
                    "UNSUPPORTED_PACKAGE",
                    "A port has no game-folder deployment to restore; use `nosblox remove bo2rust`",
                ));
            }
            require_skycraft(&package)?;
            let ledger = engine.load(&package)?;
            if !json {
                println!(
                    "Restore {} touched paths in {}",
                    ledger.plan.writes.len(),
                    ledger.plan.game_root.display()
                );
                for state in &ledger.plan.external_state {
                    println!("External state (preserved by default): {state}");
                }
                if !ledger.plan.verified_present.is_empty() {
                    println!(
                        "Kept as they were (installed before nosblox, not owned, never removed): {} files",
                        ledger.plan.verified_present.len()
                    );
                }
            }
            confirm_output(
                yes,
                if remove_game_additions {
                    "Restore the original files and remove unchanged game-created additions?"
                } else {
                    "Restore the original files exactly using this deployment ledger?"
                },
                !json,
            )?;
            let ledger = engine.uninstall_confirmed_with_game_additions(
                &package,
                &ledger.plan.transaction_id,
                remove_game_additions,
            )?;
            let verified = engine.verify(&package, false)?;
            if !json {
                print_kept_game_additions(&ledger);
            }
            print_json(verified)?;
            if remove_external_state {
                remove_skycraft_state(&engine, &ledger.plan.game_root, json && yes, !json)?;
            }
            Ok(())
        }
        Action::Repair {
            package,
            rollback,
            remove_game_additions,
            json: _,
        } => {
            let single = package.is_some();
            let ids = if let Some(id) = package {
                vec![id]
            } else {
                // RV3: list from the display entries, so one gone game folder does not
                // hide the others; its own repair still refuses below.
                engine
                    .status_entries()?
                    .iter()
                    .map(deploy::StatusEntry::ledger)
                    .filter(|l| !matches!(l.state, State::Deployed | State::Restored))
                    .map(|l| l.plan.package_id.clone())
                    .collect()
            };
            let (total, mut failed, mut first_code) = (ids.len(), 0, None);
            for id in ids {
                match engine.repair_with_game_additions(&id, rollback, remove_game_additions) {
                    Ok(ledger) => {
                        let mut result = json!({"package":id,"state":ledger.state});
                        add_game_additions_report(&mut result, &ledger)?;
                        print_json(result)?;
                    }
                    Err(error) if single => return Err(error),
                    Err(error) => {
                        eprintln!("{id}: {error}");
                        failed += 1;
                        first_code.get_or_insert(error.code);
                    }
                }
            }
            match first_code {
                None => Ok(()),
                Some(code) => Err(Error::new(
                    code,
                    format!("{failed} of {total} packages failed; each is listed above"),
                )),
            }
        }
        Action::RecoverSessions {
            package,
            confirm_closed,
        } => {
            require_skycraft(&package)?;
            let _lock = engine.lock()?;
            let ledger = engine.load(&package)?;
            engine.require_installation_authority(&ledger)?;
            let inspections =
                supervisor::inspect_stale_sessions(&engine.data_dir, &ledger.plan.game_root)?;
            print_json(&inspections)?;
            if inspections.iter().any(|i| {
                matches!(
                    i.state,
                    supervisor::RecoveryState::ActiveJob { .. }
                        | supervisor::RecoveryState::RootProcessesRunning
                        | supervisor::RecoveryState::InventoryUnavailable
                )
            }) {
                return Err(Error::new(
                    "SESSION_UNVERIFIED",
                    "A game-root process is running or the process inventory is incomplete; recovery remains blocked. No process was killed.",
                ));
            }
            if inspections
                .iter()
                .any(|i| matches!(i.state, supervisor::RecoveryState::ConfirmationRequired))
            {
                confirm(
                    confirm_closed,
                    "The complete image-path inventory found no game-root process. Confirm Skyrim is closed to record this session override?",
                )?;
            }
            let result =
                supervisor::recover_sessions(&engine.data_dir, &ledger.plan.game_root, true)?;
            print_json(&result)?;
            if result.iter().any(|i| {
                !matches!(
                    i.state,
                    supervisor::RecoveryState::Finished | supervisor::RecoveryState::RebootProven
                )
            }) {
                return Err(Error::new(
                    "SESSION_UNVERIFIED",
                    "Fresh process inspection did not clear every session; install and restore remain blocked",
                ));
            }
            Ok(())
        }
        Action::Status { json: false } => {
            let mut items = Vec::new();
            for entry in engine.status_entries()? {
                let ledger = entry.ledger();
                let mut item = json!({"package":ledger.plan.package_id,"version":ledger.plan.package_version,"package_sha256":ledger.plan.source_artifacts.iter().find(|artifact| artifact.id == ledger.plan.package_id).map(|artifact| &artifact.sha256),"game_root":ledger.plan.game_root,"state":ledger.state,"sequence":ledger.sequence,"last_step":ledger.last_step,"external_state":ledger.plan.external_state});
                if let deploy::StatusEntry::FolderMissing { error, .. } = &entry {
                    item["error"] = json!(error.to_string());
                }
                add_game_additions_report(&mut item, ledger)?;
                items.push(item);
            }
            print_json(items)
        }
        Action::Status { json: true } => {
            let mut items = Vec::new();
            let component_ids: Vec<String> = setup::manual_specs(&catalog)?
                .into_iter()
                .map(|spec| spec.id)
                .collect();
            let lineage = reports::status_lineage(&engine.data_dir);
            for entry in engine.status_entries()? {
                let ledger = match entry {
                    deploy::StatusEntry::Ready(ledger) => ledger,
                    deploy::StatusEntry::FolderMissing { ledger, error } => {
                        items.push(folder_missing_status(&ledger, &error, &component_ids)?);
                        continue;
                    }
                };
                let active = supervisor::is_game_active(&engine.data_dir, &ledger.plan.game_root);
                let approval = engine.check_execution_approval(&ledger.plan);
                // An unreadable or missing executable reports drift instead of failing status.
                let observed =
                    util::safe_join(&ledger.plan.game_root, &ledger.plan.game_executable)
                        .and_then(|path| util::sha256_file(&path));
                let drift = observed
                    .as_ref()
                    .map_or(true, |hash| *hash != ledger.plan.game_sha256);
                // RV2: a game executable that is not there at all is a missing game,
                // not an update; say so in plain words instead of the raw I/O error.
                let game_missing = observed.is_err()
                    && util::safe_join(&ledger.plan.game_root, &ledger.plan.game_executable)
                        .is_ok_and(|path| {
                            fs::symlink_metadata(path)
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                        });
                let drift_error = observed.err().map(|e| {
                    if game_missing {
                        format!(
                            "GAME_MISSING: {} is missing from the game folder. {}",
                            ledger.plan.game_executable,
                            deploy::GAME_MISSING_REMEDY
                        )
                    } else {
                        e.to_string()
                    }
                });
                let mut kept_changed = false;
                // Per component: kept in place (verified present, not owned) and
                // whether those kept files still have their verified bytes.
                let components: Vec<_> = component_ids
                    .iter()
                    .map(|id| {
                        let kept: Vec<_> = ledger
                            .plan
                            .verified_present
                            .iter()
                            .filter(|p| p.component == *id)
                            .collect();
                        let changed: Vec<_> = kept
                            .iter()
                            .filter(|p| {
                                util::safe_join(&ledger.plan.game_root, &p.path)
                                    .and_then(|path| util::sha256_file(&path))
                                    .map_or(true, |hash| hash != p.sha256)
                            })
                            .map(|p| p.path.clone())
                            .collect();
                        kept_changed |= !changed.is_empty();
                        json!({"id":id,"satisfied_in_place":!kept.is_empty(),"kept_files":kept.len(),"kept_changed":changed})
                    })
                    .collect();
                let evidence = reports::ledger_evidence(
                    &engine,
                    &ledger,
                    &approval,
                    kept_changed,
                    lineage.as_ref(),
                );
                let mut item = json!({"package":ledger.plan.package_id,"version":ledger.plan.package_version,"package_sha256":ledger.plan.source_artifacts.iter().find(|artifact| artifact.id == ledger.plan.package_id).map(|artifact| &artifact.sha256),"game_root":ledger.plan.game_root,"state":ledger.state,"sequence":ledger.sequence,"last_step":ledger.last_step,"external_state":ledger.plan.external_state,"native_approved":approval.is_ok(),"approval_error":approval.err().map(|e|e.to_string()),"game_drift":drift,"game_missing":game_missing,"drift_error":drift_error,"session_active":active.as_ref().is_ok_and(|v|*v),"session_error":active.err().map(|e|e.to_string()),"components":components,"evidence":evidence});
                add_game_additions_report(&mut item, &ledger)?;
                items.push(item);
            }
            print_json(items)
        }
        Action::Components {
            command: ComponentAction::List { json: true },
        } => print_json(setup::list_json(&catalog, &engine)?),
        Action::Verify {
            package,
            full,
            json: _,
        } => {
            let single = package.is_some();
            let ids = if let Some(id) = package {
                vec![id]
            } else {
                // RV3: every package is checked; one that fails does not hide the others.
                engine
                    .status_entries()?
                    .iter()
                    .map(|entry| entry.ledger().plan.package_id.clone())
                    .collect()
            };
            let (total, mut failed, mut first_code) = (ids.len(), 0, None);
            for id in ids {
                match engine.verify_command(&id, full) {
                    Ok(verified) => print_json(verified)?,
                    Err(error) if single => return Err(error),
                    Err(error) => {
                        eprintln!("{id}: {error}");
                        failed += 1;
                        first_code.get_or_insert(error.code);
                    }
                }
            }
            match first_code {
                None => Ok(()),
                Some(code) => Err(Error::new(
                    code,
                    format!("{failed} of {total} packages failed; each is listed above"),
                )),
            }
        }
        Action::Inspect {
            package,
            game_dir,
            json,
        } => reports::inspect(&catalog, &engine, &package, game_dir.as_deref(), json),
        Action::Fetch {
            package,
            game_dir,
            full_baseline,
            expect_plan,
            approve_download,
            json,
        } => fetch::run(
            &catalog,
            &engine,
            &package,
            game_dir.as_deref(),
            full_baseline,
            &expect_plan,
            approve_download,
            json,
        ),
        Action::Blocklist { command } => match command {
            BlocklistAction::Add {
                sha256,
                reason,
                yes,
            } => blocklist::add(&engine, &sha256, &reason, yes),
            BlocklistAction::Remove { sha256, yes } => blocklist::remove(&engine, &sha256, yes),
            BlocklistAction::List { json } => blocklist::list(&engine, json),
        },
        Action::Updates { json } => hub::updates(&catalog, &engine, json),
        Action::Stop { package, json } => ports::stop(&catalog, &engine.data_dir, &package, json),
        Action::PortSwitch {
            package,
            join,
            home,
            leave,
            json,
        } => {
            // The friend's request is read and checked before anything else.
            let request = ports::switch_mode(join, home, leave)?;
            ports::switch(&catalog, &engine.data_dir, &package, request, json)
        }
        Action::PortInvite { package, json } => {
            ports::invite(&catalog, &engine.data_dir, &package, json)
        }
        Action::PortIngame { package, json } => {
            ports::ingame(&catalog, &engine.data_dir, &package, json)
        }
        Action::PortStatus {
            package,
            game_dir,
            json,
        } => {
            let game_dir = if package == ports::PORT_PACKAGE {
                port_game_dir(game_dir, engine.steam_roots())?
            } else {
                game_dir
            };
            ports::status(
                &catalog,
                &engine.data_dir,
                &package,
                game_dir.as_deref(),
                json,
            )
        }
        Action::PortAssets {
            package,
            import,
            game_dir,
            yes,
            json,
        } => {
            let game_dir = if package == ports::PORT_PACKAGE {
                port_game_dir(game_dir, engine.steam_roots())?
            } else {
                game_dir
            };
            ports::import(
                &catalog,
                &engine.data_dir,
                &package,
                &import,
                game_dir.as_deref(),
                yes,
                json,
            )
        }
        Action::PortHost { session_dir } => ports::host(&engine.data_dir, &session_dir),
        Action::SessionKeeper { session_dir } => {
            let expected = engine.data_dir.join("sessions").canonicalize()?;
            let actual = session_dir.canonicalize()?;
            if !actual.starts_with(&expected) || actual == expected {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Session keeper must use a declared session directory",
                ));
            }
            supervisor::keep_session_alive(&actual)
        }
        Action::Games
        | Action::Catalog { .. }
        | Action::Validate { .. }
        | Action::Diag { .. }
        | Action::Prepare { .. }
        | Action::UserFile { .. }
        | Action::Release { .. }
        | Action::Components {
            command: ComponentAction::List { json: false },
        } => unreachable!(),
    }
}
fn confirm(yes: bool, message: &str) -> Result<()> {
    confirm_output(yes, message, true)
}
// JSON mode is non-interactive: stdout stays one JSON document and a missing
// explicit confirmation flag is a refusal instead of a stdin prompt.
fn confirm_output(yes: bool, message: &str, interactive: bool) -> Result<()> {
    if yes {
        return Ok(());
    }
    if !interactive {
        return Err(Error::new(
            "CONFIRMATION_REQUIRED",
            format!(
                "{message} Pass the explicit confirmation flag; nothing was changed by this step"
            ),
        ));
    }
    print!("{message} Type YES: ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.trim() != "YES" {
        return Err(Error::new(
            "CONFIRMATION_REQUIRED",
            "No file mutation or launch approved",
        ));
    }
    Ok(())
}
/// The approval step of `install`, around the unchanged native approval gate.
/// The reports are stored before the consent prompt, also when every hash is
/// already approved; lineage is appended only after the gate returned success.
/// A report or lineage problem is one warning on `err` and changes nothing
/// else: not the approval decision, the plan, the ledger or the exit code.
fn consent_error(error: Error, bound: bool) -> Error {
    if bound && error.code == "REVOKED_HASH" {
        check_digest("", None).unwrap_err()
    } else {
        error
    }
}
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn install_approval(
    engine: &Engine,
    plan: &Plan,
    changes: &[Change],
    runtime_downloads: bool,
    approve_native: bool,
    display: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<()> {
    install_approval_checked(
        engine,
        plan,
        changes,
        runtime_downloads,
        approve_native,
        display,
        None,
        out,
        err,
    )
    .map(|_| ())
}
#[allow(clippy::too_many_arguments)]
fn install_approval_checked(
    engine: &Engine,
    plan: &Plan,
    changes: &[Change],
    runtime_downloads: bool,
    approve_native: bool,
    display: bool,
    expect_approvals: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<nosblox_core::approval::Memo> {
    engine
        .check_blocklist(plan)
        .map_err(|e| consent_error(e, expect_approvals.is_some()))?;
    let view = reports::plan_view(
        &engine.data_dir,
        plan,
        Some(changes),
        runtime_downloads,
        reports::Mode::Read,
        err,
    );
    let missing = nosblox_core::approval::missing(&engine.data_dir, plan, &view.collected.memo)?;
    if let Some(expected) = expect_approvals {
        check_digest(expected, Some(&nosblox_core::approval::digest(&missing)?))?;
    }
    if let Ok(store) = nosblox_core::reports::ReportStore::new(&engine.data_dir) {
        for warning in view.collected.store(&store) {
            let _ = writeln!(err, "warning: {warning}");
        }
    }
    approve_missing_output(
        engine,
        plan,
        approve_native,
        display,
        Some(&view),
        missing.into_iter().map(|r| r.artifact).collect(),
        out,
    )?;
    reports::append_lineage(
        &engine.data_dir,
        &plan.package_id,
        &view.collected.slots,
        err,
    );
    Ok(view.collected.memo)
}
/// The native approval step of `install` and `launch`. `reports` is given only
/// by `install`: with it, the state of each artifact's report and its diff text
/// are written before that artifact's `NATIVE APPROVAL:` line. It never decides
/// anything here. `launch` passes none and prints the lines as before.
fn approve_native_hashes_output(
    engine: &Engine,
    plan: &Plan,
    approved: bool,
    display: bool,
    reports: Option<&reports::View>,
    out: &mut dyn Write,
) -> Result<()> {
    engine.check_blocklist(plan)?;
    let store = nosblox_core::trust::TrustStore::new(&engine.data_dir)?;
    let missing = if let Some(view) = reports {
        nosblox_core::approval::missing(&engine.data_dir, plan, &view.collected.memo)?
            .into_iter()
            .map(|r| r.artifact)
            .collect()
    } else {
        store.missing_approvals(&deploy::native_artifacts(plan)?)?
    };
    approve_missing_output(engine, plan, approved, display, reports, missing, out)
}
#[allow(clippy::too_many_arguments)]
fn approve_missing_output(
    engine: &Engine,
    plan: &Plan,
    approved: bool,
    display: bool,
    reports: Option<&reports::View>,
    missing: Vec<nosblox_core::trust::NativeArtifact>,
    out: &mut dyn Write,
) -> Result<()> {
    engine.check_blocklist(plan)?;
    let store = nosblox_core::trust::TrustStore::new(&engine.data_dir)?;
    if missing.is_empty() {
        return Ok(());
    }
    if display && reports.is_some_and(|view| view.runtime_downloads) {
        writeln!(out, "{}", reports::RUNTIME_DOWNLOADS)?;
    }
    for artifact in &missing {
        if display {
            for line in reports
                .map(|view| view.lines_for(&artifact.sha256))
                .unwrap_or_default()
            {
                writeln!(out, "{line}")?;
            }
            let suffix = if let Some(view) = reports {
                let set = nosblox_core::approval::set(plan, &view.collected.memo)?;
                let reasons = nosblox_core::approval::REASONS
                    .iter()
                    .filter(|reason| {
                        set.iter().any(|r| {
                            r.artifact.sha256 == artifact.sha256
                                && r.approval.iter().any(|r| r == **reason)
                        })
                    })
                    .copied()
                    .collect::<Vec<_>>();
                format!(" | approval {}", reasons.join(", "))
            } else {
                String::new()
            };
            writeln!(
                out,
                "NATIVE APPROVAL: {} | {} bytes | sha256 {} | source {}{}",
                artifact.name, artifact.size, artifact.sha256, artifact.source, suffix
            )?;
        }
    }
    out.flush()?;
    let listed: Vec<_> = missing
        .iter()
        .map(|a| format!("{} sha256 {}", a.name, a.sha256))
        .collect();
    confirm_output(
        approved,
        &if display {
            "Approve only these displayed native artifact hashes? Approval is consent, not a safety claim.".to_owned()
        } else {
            format!(
                "Native artifact approval required ({}). Approval is consent, not a safety claim.",
                listed.join("; ")
            )
        },
        display,
    )?;
    for artifact in missing {
        store.approve(&artifact, true)?;
    }
    engine.check_execution_approval(plan)?;
    if let Some(view) = reports {
        nosblox_core::approval::require(&engine.data_dir, plan, &view.collected.memo)?;
    }
    Ok(())
}
/// Confirmed BO2Rust builds include consent for their new outputs. A kept
/// build with unapproved outputs still requires explicit hash consent.
fn prepare_port(
    catalog: &Path,
    data: &Path,
    id: &str,
    source: &Path,
    yes: bool,
    approve_native: bool,
    json: bool,
) -> Result<()> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::new("UNKNOWN_PACKAGE", format!("{id:?}")));
    }
    let manifest = catalog.join("manifests").join(format!("{id}.json"));
    if !manifest.is_file() {
        return Err(Error::new("UNKNOWN_PACKAGE", id.to_owned()));
    }
    let package = Package::load(&manifest)?;
    let recipe = runtime::recipe(&package)?;
    let confirm_build_outputs = id == ports::PORT_PACKAGE
        && recipe.package == ports::PORT_PACKAGE
        && recipe.git == "https://github.com/MarniBands/BO2Rust.git";
    let runtime_dir = runtime::runtime_dir(data, &package)?;
    if package
        .port
        .as_ref()
        .is_some_and(|port| port.runtime.tag.is_some())
    {
        let work = runtime::WorkDir::new(data, &package)?;
        let git = runtime::find_on_path(if cfg!(windows) { "git.exe" } else { "git" })?;
        let checkout = runtime::check_source(&git, source, &recipe.rev, work.path())?;
        runtime::check_source_tag(&git, &checkout, &package, work.path())?;
        work.remove()?;
    }
    let mut progress = |line: &str| eprintln!("prepare: {line}");
    let (record, freshly_built) = match runtime::verify_record(data, &package) {
        Ok(record) => {
            // The source is still checked, so the command means the same thing each time.
            let work = runtime::WorkDir::new(data, &package)?;
            runtime::check_source(
                &runtime::find_on_path(if cfg!(windows) { "git.exe" } else { "git" })?,
                source,
                &recipe.rev,
                work.path(),
            )?;
            work.remove()?;
            progress("Runtime already built; outputs match runtime.json, no rebuild");
            (record, false)
        }
        Err(error) if matches!(error.code, "RUNTIME_MISSING" | "RUNTIME_DRIFT") => {
            if error.code == "RUNTIME_DRIFT" {
                progress(&error.message);
            }
            let work = runtime::WorkDir::new(data, &package)?;
            let tools = runtime::BuildTools::discover(work.path())?;
            let checkout = runtime::check_source(&tools.git, source, &recipe.rev, work.path())?;
            work.remove()?;
            let command = runtime::build_command(data, &package)?
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            eprintln!("Package: {} ({})", recipe.package, recipe.git);
            eprintln!(
                "Source checkout (read-only, git archive): {}",
                checkout.display()
            );
            eprintln!("Rev: {}", recipe.rev);
            eprintln!("Runtime folder: {}", runtime_dir.display());
            eprintln!("Command: cargo {command}");
            #[cfg(windows)]
            {
                eprintln!("Visual Studio: {}", tools.vs_install.display());
                eprintln!("LIBCLANG_PATH: {}", tools.libclang.display());
            }
            #[cfg(not(windows))]
            eprintln!(
                "Toolchain: {} ({})",
                tools.cargo.display(),
                runtime::RUSTUP_TOOLCHAIN
            );
            eprintln!(
                "The build runs the port's build scripts and proc macros as your user. This is consent, not a sandbox."
            );
            let question = if confirm_build_outputs {
                "Export and build exactly this BO2Rust commit and approve the native outputs of this build?"
            } else {
                "Export and build exactly this commit?"
            };
            confirm_output(yes, question, !json)?;
            (
                runtime::build(data, &package, &checkout, &tools, &mut progress)?,
                true,
            )
        }
        Err(error) => return Err(error),
    };
    let missing = runtime::missing_approvals(data, &package, &record)?;
    // HX16: source signature facts after the blocklist and approval-store read,
    // so a revoked hash stores nothing. A moved tag remains a pin mismatch.
    reports::record_source_signature(data, &package, source, &recipe.rev, &mut io::stderr())?;
    // The reports are stored before the consent prompt, also when every hash is
    // already approved. A report problem is a warning only.
    let view = reports::port_view(
        data,
        &package,
        Some(&record),
        reports::Mode::Write,
        &mut io::stderr(),
    );
    if !missing.is_empty() {
        if view.runtime_downloads {
            eprintln!("{}", reports::RUNTIME_DOWNLOADS);
        }
        for artifact in &missing {
            for line in view.lines_for(&artifact.sha256) {
                eprintln!("{line}");
            }
            eprintln!(
                "NATIVE APPROVAL: {} | {} bytes | sha256 {} | source {}",
                artifact.name, artifact.size, artifact.sha256, artifact.source
            );
        }
        if confirm_build_outputs && freshly_built {
            if runtime::verify_record(data, &package)? != record {
                return Err(Error::new(
                    "RUNTIME_DRIFT",
                    "The completed build changed before approval. Prepare again.",
                ));
            }
            progress("Recording consent from the confirmed BO2Rust build");
        } else {
            confirm_output(
                approve_native,
                "Approve only these displayed native artifact hashes? Approval is consent, not a safety claim.",
                !json,
            )
            .map_err(|_| {
                Error::new(
                    "NATIVE_APPROVAL_REQUIRED",
                    format!(
                        "{}. The build is kept; run again with --approve-native to approve these hashes. Approval is consent, not a safety claim.",
                        runtime::describe(&missing)
                    ),
                )
            })?;
        }
        runtime::approve(data, &package, &record, true)?;
    }
    let record = runtime::check_launch(data, &package)?;
    // The native approval gate returned success.
    reports::append_lineage(data, &package.id, &view.collected.slots, &mut io::stderr());
    // The rev-independent launch folder gets the approved outputs now; while a
    // session runs it keeps the old ones and the next launch updates it. The
    // output is the same on every run (no list of copied files).
    let active = match nosblox_core::ports::active::activate(&package, data) {
        Ok(report) => {
            json!({"updated":true,"dir":report.dir,"rev":report.rev})
        }
        Err(error) => {
            eprintln!(
                "Launch folder not updated ({}: {}); the next launch updates it.",
                error.code, error.message
            );
            json!({"updated":false,"code":error.code})
        }
    };
    print_json(
        json!({"package":record.package,"rev":record.rev,"runtimeDir":runtime_dir,"outputs":record.outputs,"approved":true,"active":active,"reports":view.reports_json(),"diffs":view.diffs_json(),"evidence":reports::prepared_evidence(&view)}),
    )
}
fn require_skycraft(id: &str) -> Result<()> {
    if id != "skycraft" {
        return Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            "Milestone 1 executes only skycraft; ports validate only",
        ));
    }
    Ok(())
}
fn games(roots: &[PathBuf]) -> Result<()> {
    let roots = if roots.is_empty() {
        detect::default_steam_roots()
    } else {
        roots.to_vec()
    };
    let report = detect::discover_steam(&roots)?;
    let registry = Registry::bundled()?;
    let mut games = Vec::new();
    for installation in &report.installations {
        let entry = registry.games.iter().find(|g| {
            g.steam_app_id.map(|id| id.to_string()).as_deref() == Some(installation.app_id.as_str())
        });
        // Content sources are listed separately and never fingerprinted or admitted.
        let Some(entry) = entry.filter(|entry| entry.content_source.is_none()) else {
            continue;
        };
        let mut item = json!({"game_id":entry.id,"store":"steam","path":installation.install_path,"build_hint":installation.build_id,"policy":entry.policy,"ownership_evidence":"store-manifest; not proof"});
        if let Some(exe) = &entry.executable {
            let fingerprint =
                detect::fingerprint(&util::safe_join(&installation.install_path, exe)?)?;
            let supported = entry.versions.iter().any(|v| {
                Some(v.file_version.as_str()) == fingerprint.file_version.as_deref()
                    && v.sha256.contains(&fingerprint.sha256)
            });
            item["fingerprint"] = serde_json::to_value(&fingerprint)?;
            item["supported"] = supported.into();
        }
        games.push(item);
    }
    let mut content_sources = Vec::new();
    for (entry, spec) in registry
        .games
        .iter()
        .filter_map(|game| game.content_source.as_ref().map(|spec| (game, spec)))
    {
        for installation in detect::content_candidates(&report, spec) {
            let app_ids: Vec<_> = report
                .installations
                .iter()
                .filter(|other| other.install_path == installation.install_path)
                .map(|other| other.app_id.clone())
                .collect();
            let mut item = json!({"game_id":entry.id,"role":spec.role,"store":"steam","app_ids":app_ids,"path":installation.install_path,"build_hint":installation.build_id,"policy":entry.policy,"deploy":false,"launch_retail":false,"ownership_evidence":"store-manifest; not proof"});
            match detect::content_check(&installation.install_path, spec) {
                Ok(check) => {
                    item["content_complete"] = check.complete().into();
                    item["present"] = serde_json::to_value(&check.present)?;
                    item["missing"] = serde_json::to_value(&check.missing)?;
                }
                Err(error) => item["error"] = error.to_string().into(),
            }
            content_sources.push(item);
        }
    }
    print_json(
        json!({"games":games,"content_sources":content_sources,"minecraft_java":detect::detect_minecraft()?,"diagnostics":report.diagnostics,"inspected_roots":report.inspected_roots}),
    )
}
fn component_records(catalog: &Path) -> Result<Value> {
    util::read_json(&catalog.join("manifests/components.json"))
}
fn manual_spec(value: &Value) -> Result<ManualSpec> {
    let mut value = value.clone();
    let pin = &value["pin"];
    if pin.is_null()
        || pin["filename"] == "UNRESOLVED"
        || pin["sha256"] == "UNRESOLVED"
        || pin["size"] == "UNRESOLVED"
    {
        value["pin"] = Value::Null;
    }
    Ok(serde_json::from_value(value)?)
}
fn date_valid(date: &str) -> bool {
    let p: Vec<_> = date.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || p[1].len() != 2 || p[2].len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        p[0].parse::<u32>(),
        p[1].parse::<u32>(),
        p[2].parse::<u32>(),
    ) else {
        return false;
    };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    y >= 2000 && d > 0 && d <= days
}
fn archive_format(path: &Path) -> Result<ArchiveFormat> {
    match path
        .extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("zip") => Ok(ArchiveFormat::Zip),
        Some("7z") => Ok(ArchiveFormat::SevenZip),
        _ => Err(Error::new(
            "ARCHIVE_FORMAT",
            "Use the original ZIP or .7z file",
        )),
    }
}
fn import_component(
    catalog: &Path,
    engine: &Engine,
    id: &str,
    file: &Path,
    establish: bool,
    date: Option<&str>,
    game_dir: Option<&Path>,
) -> Result<()> {
    let _lock = engine.lock()?;
    // Re-detect the actual installation before trusting a first manual pin.
    let detected_root = select_game(game_dir, engine.steam_roots())?;
    let detected = detect::fingerprint(&util::safe_join(&detected_root, "SkyrimSE.exe")?)?;
    let mut records = component_records(catalog)?;
    let list = records["components"]
        .as_array_mut()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing component registry"))?;
    let record = list
        .iter_mut()
        .find(|v| v["id"] == id)
        .ok_or_else(|| Error::new("UNKNOWN_COMPONENT", id))?;
    let mut spec = manual_spec(record)?;
    if detected.file_version.as_deref() != Some(spec.game_version.as_str()) {
        return Err(Error::new(
            "UNSUPPORTED_RUNTIME",
            "Manual component record does not match the detected game executable version",
        ));
    }
    let establishing = spec.pin.is_none();
    let pin = if establishing {
        if !establish {
            return Err(Error::new(
                "UNRESOLVED",
                format!(
                    "First acquisition needs --establish-pin --acquired-on YYYY-MM-DD. {}",
                    spec.user_steps()
                ),
            ));
        }
        let date = date.filter(|d| date_valid(d)).ok_or_else(|| {
            Error::new(
                "MANUAL_PROVENANCE",
                "Supply the real acquisition date in --acquired-on YYYY-MM-DD",
            )
        })?;
        components::establish_manual_pin(&spec, file, date, "Emma")?
    } else {
        components::verify_manual(&spec, file)?;
        spec.pin.clone().unwrap()
    };
    spec.pin = Some(pin.clone());
    let members = components::verify_manual(&spec, file)?;
    let selected = component_operations(&spec, &members)?;
    let format = archive_format(file)?;
    let cached = Cache::new(&engine.data_dir)?.import(file, &pin)?;
    record["pin"] = serde_json::to_value(&pin)?;
    let recorded = record_pin(catalog, &records, id, &pin, format, &selected, establishing)?;
    let note = if recorded {
        "Pin recorded in source manifest; review and locally commit the manifest changes. Other unresolved components still block installation."
    } else {
        "File matches the recorded pin and is in the cache. Source manifests were not changed."
    };
    print_json(
        json!({"component":id,"pin":pin,"cache":cached,"sanity":"passed","planned_members":selected,"manifests_changed":recorded,"note":note}),
    )
}
/// Writes a pin into the source manifests. A check against an existing pin is
/// read-only for the catalog: it writes only when the package record does not
/// yet carry this pin (a first pin, or an interrupted two-file update).
fn record_pin(
    catalog: &Path,
    records: &Value,
    id: &str,
    pin: &ArtifactPin,
    format: ArchiveFormat,
    selected: &[Operation],
    establishing: bool,
) -> Result<bool> {
    let mut package: Value = util::read_json(&catalog.join("manifests/skycraft.json"))?;
    let artifact = package["artifacts"]
        .as_array_mut()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing artifact records"))?
        .iter_mut()
        .find(|v| v["id"] == id)
        .ok_or_else(|| Error::new("UNKNOWN_COMPONENT", "Component absent from package"))?;
    let already_recorded = artifact["filename"] == pin.filename.as_str()
        && artifact["size"] == pin.size
        && artifact["sha256"] == pin.sha256.as_str();
    if !establishing && already_recorded {
        return Ok(false);
    }
    artifact["filename"] = pin.filename.clone().into();
    artifact["size"] = pin.size.into();
    artifact["sha256"] = pin.sha256.clone().into();
    artifact["checked_on"] = pin.provenance.acquired_on.clone().into();
    artifact["format"] = match format {
        ArchiveFormat::Zip => "zip",
        ArchiveFormat::SevenZip => "7z",
    }
    .into();
    let operations = package["passthrough"]["operations"]
        .as_array_mut()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing operations"))?;
    operations.retain(|operation| operation["artifact"] != id);
    operations.extend(
        selected
            .iter()
            .map(|operation| serde_json::to_value(operation).unwrap()),
    );
    let mut provenance = package["provenance"][0].clone();
    provenance["source_url"] = pin.provenance.source_url.clone().into();
    provenance["checked_on"] = pin.provenance.acquired_on.clone().into();
    provenance["note"]=format!("Package source reference retained; this manual acquisition does not assert a component source/build match. Acquired by Emma; component {}, filename={}, bytes={}, sha256={}; archive/runtime sanity checked before first pin.",id,pin.filename,pin.size,pin.sha256).into();
    package["provenance"]
        .as_array_mut()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing provenance"))?
        .push(provenance);
    // Component registry is authority; a partial two-file update stays non-installable.
    util::atomic_write(
        &catalog.join("manifests/components.json"),
        &serde_json::to_vec_pretty(records)?,
    )?;
    util::atomic_write(
        &catalog.join("manifests/skycraft.json"),
        &serde_json::to_vec_pretty(&package)?,
    )?;
    Ok(true)
}
fn component_operations(spec: &ManualSpec, members: &[ArchiveMember]) -> Result<Vec<Operation>> {
    let mut operations = Vec::new();
    match spec.check {
        ManualCheck::Skse => {
            let loader = members
                .iter()
                .find(|m| {
                    m.path
                        .rsplit('/')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case("skse64_loader.exe"))
                })
                .ok_or_else(|| Error::new("MANUAL_CONTENT", "Observed loader missing"))?;
            let prefix = loader
                .path
                .strip_suffix(loader.path.rsplit('/').next().unwrap())
                .unwrap();
            for member in members {
                let Some(relative) = member.path.strip_prefix(prefix) else {
                    continue;
                };
                let lower = relative.to_ascii_lowercase();
                let allowed = lower == "skse64_loader.exe"
                    || (lower.starts_with("skse64_")
                        && lower.ends_with(".dll")
                        && !lower.contains('/'))
                    || lower.starts_with("data/");
                if !allowed {
                    continue;
                }
                operations.push(Operation::Copy {
                    artifact: spec.id.clone(),
                    member: member.path.clone(),
                    root: "game".into(),
                    destination: relative.to_owned(),
                    sha256: member.sha256.clone(),
                });
            }
        }
        ManualCheck::AddressLibrary => {
            for member in members {
                let basename = member.path.rsplit('/').next().unwrap_or("");
                let lower = basename.to_ascii_lowercase();
                if lower.ends_with(".bin")
                    && (lower.starts_with("versionlib-") || lower.starts_with("version-"))
                {
                    operations.push(Operation::Copy {
                        artifact: spec.id.clone(),
                        member: member.path.clone(),
                        root: "game".into(),
                        destination: format!("Data/SKSE/Plugins/{basename}"),
                        sha256: member.sha256.clone(),
                    });
                }
            }
        }
    }
    if operations.is_empty() {
        return Err(Error::new(
            "MANUAL_CONTENT",
            "No supported component files found",
        ));
    }
    Ok(operations)
}
fn resolved_package(catalog: &Path) -> Result<Package> {
    let records = component_records(catalog)?;
    for record in records["components"]
        .as_array()
        .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing components"))?
    {
        let spec = manual_spec(record)?;
        if spec.pin.is_none() {
            return Err(Error::new("UNRESOLVED", spec.user_steps()));
        }
        spec.validate()?;
    }
    let package = Package::load(&catalog.join("manifests/skycraft.json"))?;
    for record in records["components"].as_array().unwrap() {
        let spec = manual_spec(record)?;
        let pin = spec.pin.unwrap();
        let artifact = package
            .artifacts
            .iter()
            .find(|a| a.id == spec.id)
            .ok_or_else(|| Error::new("INVALID_MANIFEST", "Missing resolved component artifact"))?;
        if artifact.filename != pin.filename
            || artifact.size.resolved()? != pin.size
            || artifact.sha256 != pin.sha256
            || artifact.source_url != pin.provenance.source_url
        {
            return Err(Error::new(
                "PIN_MISMATCH",
                "Package and manual component registry disagree; import the original verified file again",
            ));
        }
    }
    Ok(package)
}
fn select_game(path: Option<&Path>, roots: &[PathBuf]) -> Result<PathBuf> {
    let path = if let Some(path) = path {
        path.to_path_buf()
    } else {
        let report = detect::discover_steam(roots)?;
        let copies: Vec<_> = report
            .installations
            .into_iter()
            .filter(|i| i.app_id == "489830")
            .collect();
        if copies.len() != 1 {
            return Err(Error::new(
                "GAME_PATH",
                "Select exactly one Skyrim copy with --game-dir",
            ));
        }
        copies[0].install_path.clone()
    };
    let path = path.canonicalize()?;
    let registry = Registry::bundled()?;
    registry.admit("skyrim-se")?;
    let game = registry.game("skyrim-se")?;
    let exe = game.executable.as_ref().unwrap();
    // Unit tests admit only a scoped synthetic fixture. No runtime/environment switch ships.
    #[cfg(test)]
    if reports_tests::run_fixture_admits(&path) {
        return Ok(path);
    }
    let fingerprint = detect::fingerprint(&util::safe_join(&path, exe)?)?;
    if !game.versions.iter().any(|v| {
        Some(v.file_version.as_str()) == fingerprint.file_version.as_deref()
            && v.sha256.contains(&fingerprint.sha256)
    }) {
        return Err(Error::new(
            "UNSUPPORTED_RUNTIME",
            format!(
                "Skyrim executable version {:?}, SHA-256 {} is unsupported; only measured 1.7.104.0 is admitted. Resolve the exact matching game/component record; never substitute a different SKSE build.",
                fingerprint.file_version, fingerprint.sha256
            ),
        ));
    }
    Ok(path)
}
fn prepare(
    catalog: &Path,
    engine: &Engine,
    id: &str,
    path: Option<&Path>,
    full: bool,
    approve_download: bool,
    display: bool,
) -> Result<(Plan, Vec<Change>)> {
    require_skycraft(id)?;
    let package = resolved_package(catalog)?;
    let root = select_game(path, engine.steam_roots())?;
    let cache = Cache::new(&engine.data_dir)?;
    nosblox_core::trust::TrustStore::new(&engine.data_dir)?
        .check_hashes(&known_hashes(&package))?;
    // A component already installed with exactly its pinned files is kept in place:
    // no archive, no writes, never removed. Partial or different files are replaced
    // with pre-images like any other overwrite.
    let presence = setup::component_presence(&package, &root)?;
    let kept = setup::kept_components(&presence);
    let mut archives = BTreeMap::new();
    for artifact in &package.artifacts {
        if kept.contains(&artifact.id) {
            continue;
        }
        let file = acquire(
            artifact,
            &cache,
            &engine.data_dir,
            approve_download,
            display,
        )?;
        let format = match artifact.format.as_str() {
            "zip" => ArchiveFormat::Zip,
            "7z" => ArchiveFormat::SevenZip,
            _ => return Err(Error::new("ARCHIVE_FORMAT", "Unknown artifact archive")),
        };
        let members = components::read_archive(&file, format)?;
        archives.insert(artifact.id.clone(), members);
    }
    let spec = package.passthrough.as_ref().unwrap();
    let mut changes = Vec::new();
    let mut native_sources = BTreeMap::new();
    for operation in &spec.operations {
        match operation {
            Operation::RequireFile { path, sha256, .. } => {
                let file = util::safe_join(&root, path)?;
                let hash = util::sha256_file(&file)?;
                if sha256.as_ref().is_some_and(|expected| expected != &hash) {
                    return Err(Error::new(
                        "VERSION_MISMATCH",
                        format!("Required file {path} does not match its fingerprint"),
                    ));
                }
            }
            Operation::ExtractTo {
                artifact,
                destination,
                members,
                ..
            } => {
                let observed = archives.get(artifact).unwrap();
                if observed.len() != members.len() {
                    return Err(Error::new(
                        "ARTIFACT_LAYOUT",
                        "Archive file set differs from the reviewed complete member plan",
                    ));
                }
                for member in members {
                    let file = observed
                        .iter()
                        .find(|m| m.path == member.source)
                        .ok_or_else(|| Error::new("ARTIFACT_LAYOUT", "Missing declared member"))?;
                    if file.sha256 != member.sha256 || file.bytes.len() as u64 != member.size {
                        return Err(Error::new(
                            "PIN_MISMATCH",
                            "Archive member differs from pinned bytes",
                        ));
                    }
                    changes.push(Change {
                        path: format!("{destination}/{}", member.destination),
                        bytes: file.bytes.clone(),
                    });
                    native_sources.insert(
                        format!("{destination}/{}", member.destination),
                        package
                            .artifacts
                            .iter()
                            .find(|a| a.id == *artifact)
                            .unwrap()
                            .source_url
                            .clone(),
                    );
                }
            }
            Operation::Copy { artifact, .. } if kept.contains(artifact) => {}
            Operation::Copy {
                artifact,
                member,
                destination,
                sha256,
                ..
            } => {
                let file = archives
                    .get(artifact)
                    .unwrap()
                    .iter()
                    .find(|m| m.path == *member)
                    .ok_or_else(|| Error::new("ARTIFACT_LAYOUT", "Missing component member"))?;
                if file.sha256 != *sha256 {
                    return Err(Error::new(
                        "PIN_MISMATCH",
                        "Component member differs from reviewed hash",
                    ));
                }
                changes.push(Change {
                    path: destination.clone(),
                    bytes: file.bytes.clone(),
                });
                native_sources.insert(
                    destination.clone(),
                    package
                        .artifacts
                        .iter()
                        .find(|a| a.id == *artifact)
                        .unwrap()
                        .source_url
                        .clone(),
                );
            }
        }
    }
    let external = spec
        .external_state
        .iter()
        .map(|s| format!("{}\\{}: {}", s.root, s.path, s.purpose))
        .collect();
    let mut plan = deploy::plan_with_present(
        PlanRequest {
            package_id: &package.id,
            package_version: &package.version,
            game_id: "skyrim-se",
            root: &root,
            game_executable: "SkyrimSE.exe",
            external_state: external,
            full_baseline: full,
        },
        &changes,
        &setup::kept_requirements(&presence),
    )?;
    plan.source_artifacts = used_artifacts(&package, &kept);
    plan.native_sources = native_sources;
    add_kept_sources(&mut plan, &package);
    Ok((plan, changes))
}
/// Every hash the package pins: its archives and the files its operations name.
/// `install` and `fetch` check all of them against the blocklist before any
/// acquisition.
fn known_hashes(package: &Package) -> Vec<String> {
    let mut known_hashes: Vec<String> =
        package.artifacts.iter().map(|a| a.sha256.clone()).collect();
    for operation in package
        .passthrough
        .iter()
        .flat_map(|spec| spec.operations.iter())
    {
        match operation {
            Operation::Copy { sha256, .. } => known_hashes.push(sha256.clone()),
            Operation::ExtractTo { members, .. } => {
                known_hashes.extend(members.iter().map(|m| m.sha256.clone()))
            }
            Operation::RequireFile {
                sha256: Some(hash), ..
            } => known_hashes.push(hash.clone()),
            _ => {}
        }
    }
    known_hashes
}
/// Source archives this plan reads; a component kept in place reads none.
fn used_artifacts(package: &Package, kept: &BTreeSet<String>) -> Vec<Artifact> {
    package
        .artifacts
        .iter()
        .filter(|a| !kept.contains(&a.id))
        .cloned()
        .collect()
}
/// Kept-in-place native files are attributed to their component's official page.
fn add_kept_sources(plan: &mut Plan, package: &Package) {
    for entry in &plan.verified_present {
        if let Some(artifact) = package.artifacts.iter().find(|a| a.id == entry.component) {
            plan.native_sources
                .insert(entry.path.clone(), artifact.source_url.clone());
        }
    }
}
const DOWNLOAD_REFUSAL: &str = "Artifact is not cached. Explicitly approve its filename/source/size with --approve-download, or import a verified local copy.";
/// The filename, size and source of an artifact that is about to be requested.
fn announce_artifact(artifact: &Artifact, size: u64, display: bool) {
    if display {
        println!(
            "Artifact: {} | {} bytes | {}",
            artifact.filename, size, artifact.source_url
        );
    } else {
        eprintln!(
            "Artifact: {} | {} bytes | {}",
            artifact.filename, size, artifact.source_url
        );
    }
}
fn acquire(
    artifact: &Artifact,
    cache: &Cache,
    data: &Path,
    approve: bool,
    display: bool,
) -> Result<PathBuf> {
    let size = artifact.size.resolved()?;
    let cached = util::safe_join(&data.join("cache"), &artifact.sha256)?;
    if cached.exists() {
        if fs::metadata(&cached)?.len() != size || util::sha256_file(&cached)? != artifact.sha256 {
            return Err(Error::new(
                "CACHE_CORRUPT",
                "Content-addressed cache entry differs from its pin",
            ));
        }
        return Ok(cached);
    }
    if artifact.acquisition == "manual" {
        return Err(Error::new(
            "MANUAL_REQUIRED",
            format!(
                "Supply your original {} with nosblox components import {} --file <path>. Official source: {}",
                artifact.filename, artifact.id, artifact.source_url
            ),
        ));
    }
    announce_artifact(artifact, size, display);
    if !approve {
        return Err(Error::new("DOWNLOAD_APPROVAL_REQUIRED", DOWNLOAD_REFUSAL));
    }
    let downloads = data.join("downloads");
    fs::create_dir_all(&downloads)?;
    let directory = downloads.join(util::unique_id());
    fs::create_dir(&directory)?;
    let file = util::safe_join(&directory, &artifact.filename)?;
    #[cfg(windows)]
    let curl = PathBuf::from(
        supervisor::game_environment()?
            .into_iter()
            .find_map(|(key, value)| (key == "SystemRoot").then_some(value))
            .ok_or_else(|| Error::new("DOWNLOAD_TOOL", "SystemRoot missing"))?,
    )
    .join("System32/curl.exe");
    #[cfg(not(windows))]
    let curl = PathBuf::from("curl");
    #[cfg(windows)]
    let status = {
        let args: Vec<std::ffi::OsString> = vec![
            "--silent".into(),
            "--show-error".into(),
            "--fail".into(),
            "--location".into(),
            "--proto".into(),
            "=https".into(),
            "--proto-redir".into(),
            "=https".into(),
            "--max-time".into(),
            "60".into(),
            "--max-filesize".into(),
            size.to_string().into(),
            "--output".into(),
            file.as_os_str().to_owned(),
            artifact.source_url.clone().into(),
        ];
        util::spawn_no_handles(&curl, &args, &supervisor::game_environment()?)?.wait()? == 0
    };
    #[cfg(not(windows))]
    let status = Command::new(curl)
        .args([
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "60",
            "--max-filesize",
        ])
        .arg(size.to_string())
        .arg("--output")
        .arg(&file)
        .arg(&artifact.source_url)
        .env_clear()
        .stdin(Stdio::null())
        .status()?
        .success();
    if !status {
        return Err(Error::new(
            "DOWNLOAD_FAILED",
            "Approved HTTPS acquisition failed; no game files changed",
        ));
    }
    let pin = ArtifactPin {
        filename: artifact.filename.clone(),
        size,
        sha256: artifact.sha256.clone(),
        provenance: Provenance {
            acquired_by: "explicitly approved direct acquisition".into(),
            source_url: artifact.source_url.clone(),
            acquired_on: artifact.checked_on.clone(),
        },
    };
    let cached = cache.import(&file, &pin)?;
    fs::remove_file(&file)?;
    fs::remove_dir(&directory)?;
    Ok(cached)
}
fn display_plan(plan: &Plan) {
    println!(
        "Package {} {} -> {}",
        plan.package_id,
        plan.package_version,
        plan.game_root.display()
    );
    println!("Game fingerprint: {}", plan.game_sha256);
    println!(
        "WRITE {} | internal installation ownership record; removed after verified restore",
        deploy::OWNER_MARKER
    );
    println!(
        "Baseline: {} tree entries; deep baseline: {}",
        plan.baseline.len(),
        plan.full_baseline
    );
    for entry in &plan.writes {
        println!(
            "{} {} | {} bytes | sha256 {}",
            if entry.pre_sha256.is_some() {
                "OVERWRITE"
            } else {
                "WRITE"
            },
            entry.path,
            entry.size,
            entry.post_sha256
        );
    }
    for path in &plan.created_directories {
        println!("CREATE DIRECTORY {path}");
    }
    let mut kept = BTreeMap::<&str, usize>::new();
    for entry in &plan.verified_present {
        *kept.entry(entry.component.as_str()).or_default() += 1;
    }
    for (component, count) in kept {
        println!(
            "KEEP {component} | {count} files already installed with the verified bytes; not written, not owned, never removed"
        );
    }
    for state in &plan.external_state {
        println!("EXTERNAL STATE (preserve): {state}");
    }
}
/// The argument vector of a session host child (`__port-host`, `release __host`):
/// this process's data directory and catalog directory, the hidden host command
/// and the session folder. The host so binds the same catalog as its parent, and
/// its blocklist check reads the same bundled revocations. On Windows no verbatim
/// path crosses the process boundary.
pub(crate) fn host_args(
    catalog: &Path,
    data: &Path,
    host: &[&str],
    session_dir: &Path,
) -> Result<Vec<std::ffi::OsString>> {
    let session_dir = session_dir.canonicalize()?;
    #[cfg(windows)]
    let (catalog, data, session_dir) = (
        util::ordinary_child_path(catalog)?,
        util::ordinary_child_path(data)?,
        util::ordinary_child_path(&session_dir)?,
    );
    let mut args: Vec<std::ffi::OsString> = vec![
        "--data-dir".into(),
        data.as_os_str().to_owned(),
        "--catalog-dir".into(),
        catalog.as_os_str().to_owned(),
    ];
    args.extend(host.iter().map(std::ffi::OsString::from));
    args.push("--session-dir".into());
    args.push(session_dir.as_os_str().to_owned());
    Ok(args)
}
fn spawn_keeper(data: &Path, session: &Path) -> Result<()> {
    #[cfg(windows)]
    let child = util::spawn_no_handles(
        &std::env::current_exe()?,
        &[
            "--data-dir".into(),
            util::ordinary_child_path(data)?.into_os_string(),
            "__session-keeper".into(),
            "--session-dir".into(),
            util::ordinary_child_path(session)?.into_os_string(),
        ],
        &supervisor::game_environment()?,
    )?;
    #[cfg(not(windows))]
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--data-dir")
        .arg(data)
        .arg("__session-keeper")
        .arg("--session-dir")
        .arg(session)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    let ready = session.join("keeper.ready");
    loop {
        if ready.exists() {
            util::reject_link(&ready)?;
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            return Err(Error::new(
                "KEEPER_FAILED",
                format!("Session keeper exited before readiness: {status}"),
            ));
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(Error::new(
                "KEEPER_FAILED",
                "Session keeper did not acquire Job handle before the resume deadline",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn remove_skycraft_state(
    engine: &Engine,
    game: &Path,
    confirmed: bool,
    display: bool,
) -> Result<()> {
    let _lock = engine.lock()?;
    if supervisor::is_game_active(&engine.data_dir, game)? {
        return Err(Error::new(
            "GAME_ACTIVE",
            "Close the owned game before deleting external worlds",
        ));
    }
    let local = PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| Error::new("EXTERNAL_STATE", "LOCALAPPDATA missing"))?,
    );
    let path = util::safe_join(&local, "SkyCraft")?;
    if !path.exists() {
        if display {
            println!("External SkyCraft state is absent.");
        }
        return Ok(());
    }
    let canonical = path.canonicalize()?;
    let expected = local.canonicalize()?.join("SkyCraft");
    if canonical != expected {
        return Err(Error::new(
            "PATH_ESCAPE",
            "External-state target escaped LOCALAPPDATA/SkyCraft",
        ));
    }
    if display {
        println!(
            "REMOVE {} — this may contain Minecraft worlds and Prism account data.",
            canonical.display()
        );
    }
    confirm_output(
        confirmed,
        "Explicit external-state opt-in: permanently delete this exact SkyCraft directory and its worlds?",
        display,
    )?;
    // Refuse linked descendants; removal is confined to the explicitly selected root.
    deploy::snapshot(&canonical, false)?;
    fs::remove_dir_all(canonical)?;
    Ok(())
}

#[cfg(test)]
fn install_with_rollback(
    engine: &Engine,
    plan: Plan,
    changes: &[Change],
    rollback_on_error: bool,
) -> Result<deploy::Ledger> {
    install_with_rollback_memo(
        engine,
        plan,
        changes,
        rollback_on_error,
        &mut nosblox_core::approval::Memo::default(),
    )
}
fn install_with_rollback_memo(
    engine: &Engine,
    plan: Plan,
    changes: &[Change],
    rollback_on_error: bool,
    memo: &mut nosblox_core::approval::Memo,
) -> Result<deploy::Ledger> {
    let id = plan.package_id.clone();
    let transaction = plan.transaction_id.clone();
    match engine.install_with_memo(plan, changes, memo) {
        Ok(ledger) => Ok(ledger),
        Err(error) => {
            if rollback_on_error
                && engine.load(&id).is_ok_and(|ledger| {
                    ledger.plan.transaction_id == transaction
                        && !matches!(ledger.state, State::Deployed | State::Restored)
                })
            {
                return match engine.repair(&id, true) {
                    Ok(_) => Err(Error::new(
                        error.code,
                        format!("{}; rolled back and restore verified", error.message),
                    )),
                    Err(rollback) => Err(Error::new(
                        error.code,
                        format!(
                            "{}; rollback failed: {rollback}. Preserve backups and use repair.",
                            error.message
                        ),
                    )),
                };
            }
            Err(error)
        }
    }
}

/// The BO2 folder for a port: an explicit --game-dir wins; otherwise the
/// read-only Steam content-source scan (ports-m4.md P4.1).
fn port_game_dir(explicit: Option<PathBuf>, roots: &[PathBuf]) -> Result<Option<PathBuf>> {
    match explicit {
        Some(path) => Ok(Some(path)),
        None => detect::content_source(roots, "black-ops-2"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct FixtureCleanup(PathBuf);
    impl Drop for FixtureCleanup {
        fn drop(&mut self) {
            if self.0.exists()
                && let Err(error) = fs::remove_dir_all(&self.0)
            {
                eprintln!("Fixture cleanup failed: {}: {error}", self.0.display());
                assert!(std::thread::panicking(), "Fixture cleanup failed");
            }
        }
    }
    #[test]
    fn session_hosts_start_with_the_parents_data_and_catalog_directories() {
        let root = test_paths::temp_root().join(format!("nosblox-host-args-{}", util::unique_id()));
        let _cleanup = FixtureCleanup(root.clone());
        for dir in ["data", "catalog", "session"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        // As `run` holds them: canonical (a verbatim path on Windows).
        let canonical = |dir: &str| root.join(dir).canonicalize().unwrap();
        let (data, catalog, session) = (
            canonical("data"),
            canonical("catalog"),
            canonical("session"),
        );
        for host in [&["__port-host"][..], &["release", "__host"][..]] {
            let mut argv = vec![std::ffi::OsString::from("nosblox")];
            argv.extend(host_args(&catalog, &data, host, &session).unwrap());
            #[cfg(windows)]
            assert!(
                argv.iter()
                    .all(|arg| !arg.to_string_lossy().starts_with(r"\\?\")),
                "{argv:?}"
            );
            // The host's own argument parser reads both directories back.
            let cli = Cli::try_parse_from(&argv).unwrap();
            assert_eq!(cli.catalog_dir.unwrap().canonicalize().unwrap(), catalog);
            assert_eq!(cli.data_dir.unwrap().canonicalize().unwrap(), data);
            let session_dir = match cli.command {
                Action::PortHost { session_dir } => session_dir,
                Action::Release {
                    command: release::ReleaseAction::Host { session_dir },
                } => session_dir,
                _ => panic!("{host:?} did not parse as a session host"),
            };
            assert_eq!(session_dir.canonicalize().unwrap(), session);
        }
    }
    #[test]
    fn checking_a_file_against_an_existing_pin_leaves_source_manifests_byte_identical() {
        let root = test_paths::temp_root().join(format!("nosblox-pin-check-{}", util::unique_id()));
        let _cleanup = FixtureCleanup(root.clone());
        let manifests = root.join("manifests");
        fs::create_dir_all(&manifests).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let records = component_records(&repo).unwrap();
        let mut package: Value = util::read_json(&repo.join("manifests/skycraft.json")).unwrap();
        let pin = ArtifactPin {
            filename: "synthetic-skse.7z".into(),
            size: 42,
            sha256: "ab".repeat(32),
            provenance: Provenance {
                acquired_by: "Emma".into(),
                source_url: "https://skse.silverlock.org/".into(),
                acquired_on: "2026-10-05".into(),
            },
        };
        let artifact = package["artifacts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["id"] == "skse64")
            .unwrap();
        artifact["filename"] = pin.filename.clone().into();
        artifact["size"] = pin.size.into();
        artifact["sha256"] = pin.sha256.clone().into();
        let components_bytes = serde_json::to_vec_pretty(&records).unwrap();
        let package_bytes = serde_json::to_vec_pretty(&package).unwrap();
        fs::write(manifests.join("components.json"), &components_bytes).unwrap();
        fs::write(manifests.join("skycraft.json"), &package_bytes).unwrap();
        for _ in 0..2 {
            let wrote = record_pin(
                &root,
                &records,
                "skse64",
                &pin,
                ArchiveFormat::SevenZip,
                &[],
                false,
            )
            .unwrap();
            assert!(!wrote);
            assert_eq!(
                fs::read(manifests.join("components.json")).unwrap(),
                components_bytes
            );
            assert_eq!(
                fs::read(manifests.join("skycraft.json")).unwrap(),
                package_bytes
            );
        }
        // A package record that does not yet carry the pin is completed once.
        let other = ArtifactPin {
            sha256: "cd".repeat(32),
            ..pin.clone()
        };
        assert!(
            record_pin(
                &root,
                &records,
                "skse64",
                &other,
                ArchiveFormat::SevenZip,
                &[],
                false
            )
            .unwrap()
        );
        assert_ne!(
            fs::read(manifests.join("skycraft.json")).unwrap(),
            package_bytes
        );
    }
    #[test]
    fn provenance_dates_are_real_dates() {
        assert!(date_valid("2026-10-05"));
        for date in [
            "UNRESOLVED",
            "2026-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-10-00",
            "2026-1-01",
        ] {
            assert!(!date_valid(date));
        }
    }
    #[test]
    fn recorded_pins_resolve_and_acquisition_stops_without_network() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let catalog = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        // Registry/package agreement (PIN_MISMATCH) is checked inside resolution.
        let package = resolved_package(&catalog).unwrap();
        let data =
            Temp(test_paths::temp_root().join(format!("nosblox-cli-unit-{}", util::unique_id())));
        let cache = Cache::new(&data.0).unwrap();
        // prepare() acquires in artifact order; the uncached release ZIP needs approval first.
        let first = &package.artifacts[0];
        assert_eq!(
            (first.id.as_str(), first.acquisition.as_str()),
            ("skycraft", "direct")
        );
        let error = acquire(first, &cache, &data.0, false, true).unwrap_err();
        assert_eq!(error.code, "DOWNLOAD_APPROVAL_REQUIRED");
        let manual: Vec<_> = package
            .artifacts
            .iter()
            .filter(|a| a.acquisition == "manual")
            .collect();
        assert_eq!(manual.len(), 2);
        for artifact in manual {
            let error = acquire(artifact, &cache, &data.0, false, true).unwrap_err();
            assert_eq!(error.code, "MANUAL_REQUIRED", "{}", artifact.id);
            assert!(error.message.contains(&artifact.filename));
        }
        assert!(!data.0.join("downloads").exists());
        assert_eq!(fs::read_dir(data.0.join("cache")).unwrap().count(), 0);
    }
    #[test]
    fn no_execution_for_ports_or_unknown_packages() {
        assert!(require_skycraft("bo2rust").is_err());
        assert!(require_skycraft("other").is_err());
    }
    #[test]
    fn confirmation_digest_binds_stable_intent_and_excludes_random_names() {
        let root =
            test_paths::temp_root().join(format!("nosblox-plan-digest-{}", util::unique_id()));
        let _cleanup = FixtureCleanup(root.clone());
        fs::create_dir(&root).unwrap();
        fs::write(root.join("SkyrimSE.exe"), b"synthetic executable").unwrap();
        fs::write(root.join("original.ini"), b"original").unwrap();
        let changes = vec![Change {
            path: "original.ini".into(),
            bytes: b"replacement".to_vec(),
        }];
        let make = || {
            deploy::plan(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &root,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec!["worlds preserved".into()],
                    full_baseline: false,
                },
                &changes,
            )
            .unwrap()
        };
        let plan = make();
        let digest = plan_digest(&plan).unwrap();
        assert_eq!(digest, plan_digest(&make()).unwrap());
        let mut changed = plan.clone();
        changed.transaction_started_ns = Some(1);
        assert_eq!(digest, plan_digest(&changed).unwrap());
        let mut changed = plan.clone();
        changed.writes[0].post_sha256 = util::sha256(b"different");
        assert_ne!(digest, plan_digest(&changed).unwrap());
        let mut changed = plan.clone();
        changed.external_state.push("new state".into());
        assert_ne!(digest, plan_digest(&changed).unwrap());
        fs::write(root.join("original.ini"), b"changed original").unwrap();
        assert_ne!(digest, plan_digest(&make()).unwrap());
        assert!(check_digest(&digest, Some(&digest)).is_ok());
        assert!(check_digest(&digest, None).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn confirmed_byte_plan_uses_cli_install_wrapper_and_restores_fixture() {
        let fixture = test_paths::temp_root()
            .join(format!("nosblox-confirmed-install-{}", util::unique_id()));
        let _cleanup = FixtureCleanup(fixture.clone());
        let steam = fixture.join("steam");
        let root = steam.join("steamapps/common/FixtureSkyrim");
        let data = fixture.join("data");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            steam.join("steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(
            root.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        fs::write(root.join("original.ini"), b"original settings").unwrap();
        let changes = vec![Change {
            path: "original.ini".into(),
            bytes: b"modified settings".to_vec(),
        }];
        let make = || {
            deploy::plan(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &root,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec!["preserve worlds".into()],
                    full_baseline: false,
                },
                &changes,
            )
            .unwrap()
        };
        let confirmed = plan_digest(&make()).unwrap();
        let actual = make();
        check_digest(&confirmed, Some(&plan_digest(&actual).unwrap())).unwrap();
        let engine = Engine::with_steam_roots(&data, vec![steam]).unwrap();
        let ledger = install_with_rollback(&engine, actual, &changes, true).unwrap();
        assert_eq!(ledger.state, State::Deployed);
        engine.verify("skycraft", false).unwrap();
        // A failure in a different transaction must never roll back this install.
        let mut other_plan = ledger.plan.clone();
        other_plan.transaction_id = util::unique_id();
        assert!(install_with_rollback(&engine, other_plan, &changes, true).is_err());
        assert_eq!(engine.load("skycraft").unwrap().state, State::Deployed);
        // Model an interrupted applying ledger using this test-owned synthetic tree.
        // The error path delegates rollback and verification to the existing engine.
        let mut interrupted = ledger.clone();
        interrupted.state = State::Applying;
        util::atomic_write(
            &data.join("ledgers/skycraft.json"),
            &serde_json::to_vec_pretty(&interrupted).unwrap(),
        )
        .unwrap();
        let error = install_with_rollback(&engine, ledger.plan, &changes, true).unwrap_err();
        assert!(error.message.contains("rolled back and restore verified"));
        assert_eq!(
            engine.verify("skycraft", false).unwrap().state,
            State::Restored
        );
        assert_eq!(
            fs::read(root.join("original.ini")).unwrap(),
            b"original settings"
        );
        fs::remove_dir_all(&fixture).unwrap();
    }
    /// A permission refusal through the JSON install path leaves no ledger, so the
    /// automatic rollback never runs and never writes into the refused game folder.
    #[cfg(windows)]
    #[test]
    fn refused_install_through_cli_wrapper_writes_nothing_and_stays_installable() {
        let fixture =
            test_paths::temp_root().join(format!("nosblox-refused-install-{}", util::unique_id()));
        let _cleanup = FixtureCleanup(fixture.clone());
        let steam = fixture.join("steam");
        let root = steam.join("steamapps/common/FixtureSkyrim");
        let data = fixture.join("data");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            steam.join("steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(
            root.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        let target = root.join("original.ini");
        fs::write(&target, b"original settings").unwrap();
        let system32 = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let icacls = |args: &[&str]| {
            assert!(target.starts_with(test_paths::temp_root()));
            std::process::Command::new(system32.join("icacls.exe"))
                .arg(&target)
                .args(args)
                .output()
                .unwrap()
        };
        /// Restores inherited permissions before the fixture is deleted, also after a
        /// failed assertion.
        struct Reset<F: Fn(&[&str]) -> std::process::Output>(F);
        impl<F: Fn(&[&str]) -> std::process::Output> Drop for Reset<F> {
            fn drop(&mut self) {
                let output = (self.0)(&["/reset", "/Q"]);
                if !output.status.success() {
                    eprintln!("could not reset fixture ACL: {output:?}");
                }
            }
        }
        let reset = Reset(icacls);
        let whoami = std::process::Command::new(system32.join("whoami.exe"))
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&whoami.stdout);
        let sid = text.trim().rsplit(',').next().unwrap().trim_matches('"');
        assert!(sid.starts_with("S-1-5-"), "{text}");
        // The folder keeps the %TEMP% ACL; only the overwrite target forbids writes.
        let user = format!("*{sid}:(R)");
        let output = (reset.0)(&["/inheritance:r", "/grant:r", &user, "*S-1-5-18:F"]);
        assert!(output.status.success(), "{output:?}");
        let mtime = fs::metadata(&target).unwrap().modified().unwrap();
        let listing = || {
            let mut names: Vec<_> = fs::read_dir(&root)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let names = listing();
        let changes = vec![Change {
            path: "original.ini".into(),
            bytes: b"modified settings".to_vec(),
        }];
        let make = || {
            deploy::plan(
                PlanRequest {
                    package_id: "skycraft",
                    package_version: "fixture",
                    game_id: "skyrim-se",
                    root: &root,
                    game_executable: "SkyrimSE.exe",
                    external_state: vec!["preserve worlds".into()],
                    full_baseline: false,
                },
                &changes,
            )
            .unwrap()
        };
        let engine = Engine::with_steam_roots(&data, vec![steam]).unwrap();
        let error = install_with_rollback(&engine, make(), &changes, true).unwrap_err();
        assert_eq!(error.code, "INSTALLATION_NOT_WRITABLE", "{error}");
        assert!(!error.message.contains("rolled back"), "{error}");
        assert!(!error.message.contains("rollback failed"), "{error}");
        assert!(engine.load("skycraft").is_err());
        assert_eq!(listing(), names);
        assert!(!root.join(deploy::OWNER_MARKER).exists());
        assert_eq!(fs::read(&target).unwrap(), b"original settings");
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), mtime);
        // Once the permissions are fixed nothing blocks a fresh install.
        let output = (reset.0)(&["/reset", "/Q"]);
        assert!(output.status.success(), "{output:?}");
        let ledger = install_with_rollback(&engine, make(), &changes, true).unwrap();
        assert_eq!(ledger.state, State::Deployed);
        assert_eq!(engine.uninstall("skycraft").unwrap().state, State::Restored);
        assert_eq!(fs::read(&target).unwrap(), b"original settings");
        assert_eq!(listing(), names);
        drop(reset);
        fs::remove_dir_all(&fixture).unwrap();
    }
}

#[cfg(test)]
#[path = "../../nosblox-core/tests/test_paths.rs"]
mod test_paths;
