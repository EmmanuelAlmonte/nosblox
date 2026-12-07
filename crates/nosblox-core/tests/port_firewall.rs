//! One firewall path per port (ports-m4.md P4.3, `ports::firewall`): a lobby other
//! PCs can reach starts only when its server resolves to
//! `%LOCALAPPDATA%\nosblox\ports\<package>\active\…`, the one path Windows Firewall
//! already allows. Any other path (a test data folder, a folder redirected into
//! another app's sandbox, a rev's build folder) is refused before anything binds.
//! Fixture executables and temp folders only; nothing here binds a LAN address.
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        firewall,
        session::{self, SessionPlan, SessionRequest, Timeouts},
    },
};
use port_fixture::Setup;
use std::{
    net::Ipv4Addr,
    path::{Path, PathBuf},
    time::Duration,
};

const LAN: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 10);
/// The server output as this platform spells it (`release/t6-session.exe` on
/// Windows): the plan's recorded output, so the check below finds it.
const SERVER: &str = port_fixture::OUTPUTS[0];

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn host_plan(setup: &Setup, lan: Ipv4Addr) -> SessionPlan {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::LobbyHost { lan },
        quick(),
    )
    .unwrap()
}

fn local() -> PathBuf {
    PathBuf::from(r"C:\Users\player\AppData\Local")
}

/// `rel` below `local()` in Windows spelling, whatever the host's separator.
fn windows_path(rel: &str) -> String {
    format!(r"C:\Users\player\AppData\Local\{}", rel.replace('/', "\\"))
}

fn known() -> PathBuf {
    firewall::stable_path(&local(), "bo2rust", SERVER)
}

fn code(result: Result<()>) -> &'static str {
    result.unwrap_err().code
}

#[test]
fn the_known_path_is_the_default_data_folders_launch_folder() {
    // `PathBuf::join` uses the host's separator; the firewall check runs on Windows
    // only (`check_here`), so the layout is compared in Windows spelling.
    assert_eq!(
        known().to_string_lossy().replace('/', "\\"),
        windows_path(&format!("nosblox/ports/bo2rust/active/{SERVER}"))
    );
    if cfg!(windows) {
        assert_eq!(
            known(),
            PathBuf::from(
                r"C:\Users\player\AppData\Local\nosblox\ports\bo2rust\active\release\t6-session.exe"
            )
        );
    }
}

#[test]
fn spelling_differences_are_the_same_path() {
    let real = format!(
        r"\\?\{}",
        windows_path(&format!(
            "Nosblox/ports/BO2RUST/active/{}",
            SERVER.to_ascii_uppercase()
        ))
    );
    assert!(firewall::same_path(Path::new(&real), &known()));
    assert!(firewall::same_path(
        Path::new(&format!(
            "C:/Users/player/AppData/Local/nosblox/ports/bo2rust/active/{SERVER}"
        )),
        &known()
    ));
}

#[test]
fn a_reachable_lobby_from_the_known_path_is_allowed() {
    let setup = Setup::ready_to_launch("firewall-known");
    let plan = host_plan(&setup, LAN);
    firewall::check(&plan, &known(), &local()).unwrap();
}

#[test]
fn a_reachable_lobby_from_any_other_path_is_refused() {
    let setup = Setup::ready_to_launch("firewall-other");
    let plan = host_plan(&setup, LAN);
    let elsewhere = [
        // A test or dev data folder (NOSBLOX_DATA_DIR).
        plan.server.exe.clone(),
        // A new %LOCALAPPDATA% folder created inside another app's sandbox.
        PathBuf::from(windows_path(&format!(
            "Packages/Claude_x/LocalCache/Local/nosblox/ports/bo2rust/active/{SERVER}"
        ))),
        // A rev's build folder (before the launch folder existed).
        PathBuf::from(windows_path(&format!(
            "nosblox/ports/bo2rust/runtime/a99fe320a51676b4a553f67fa3f274c73ef93c6d/{SERVER}"
        ))),
        // Another port's launch folder.
        PathBuf::from(windows_path(&format!(
            "nosblox/ports/other/active/{SERVER}"
        ))),
    ];
    for real in elsewhere {
        assert_eq!(
            code(firewall::check(&plan, &real, &local())),
            "FIREWALL_PATH",
            "{}",
            real.display()
        );
    }
}

#[test]
fn loopback_lobbies_and_solo_play_bind_nothing_reachable() {
    let setup = Setup::ready_to_launch("firewall-loopback");
    let anywhere = Path::new(r"D:\tmp\data\ports\bo2rust\active\release\t6-session.exe");
    firewall::check(&host_plan(&setup, Ipv4Addr::LOCALHOST), anywhere, &local()).unwrap();
    let play = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        quick(),
    )
    .unwrap();
    firewall::check(&play, anywhere, &local()).unwrap();
}

/// `start` refuses a reachable lobby from a test data folder before any process
/// runs or anything binds: no prompt can appear for that folder's path.
#[cfg(windows)]
#[test]
fn start_refuses_a_reachable_lobby_outside_the_known_path() {
    let setup = Setup::ready_to_launch("firewall-start");
    let plan = host_plan(&setup, LAN);
    let mut spawned = false;
    let error = session::start(&plan, &setup.data, |_| {
        spawned = true;
        Err(nosblox_core::Error::new("TEST", "the host must not start"))
    })
    .unwrap_err();
    assert_eq!(error.code, "FIREWALL_PATH", "{}", error.message);
    assert!(!spawned, "no host process was started");
    assert!(!plan.session_dir.join("plan.json").exists());
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(!status.session.running);
}
