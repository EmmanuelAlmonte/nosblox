//! L11 through the real CLI and supervised fake game on loopback.
//! Kill the supervisor alone, then stop its remaining processes safely.
#![cfg(any(unix, windows))]
#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;

use port_fixture::{Setup, wait_until};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

fn run(setup: &Setup, args: &[&str]) -> Output {
    let steam = setup.data.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--data-dir")
        .arg(&setup.data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
        .env_remove("NOSBLOX_DIAG_DIR")
        .env_remove("NOSBLOX_DIAG_OP")
        .output()
        .unwrap()
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// `ps`'s view of `pid`: `None` when it is gone or a zombie, else its command line.
#[cfg(unix)]
fn command_of(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=,command=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let line = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!line.is_empty() && !line.starts_with('Z')).then_some(line)
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    command_of(pid).is_some()
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    let result = std::process::Command::new("tasklist.exe")
        .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&result.stdout).contains(&format!(",\"{pid}\","))
}

#[cfg(unix)]
fn kill_pid(pid: i64) -> bool {
    std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[cfg(windows)]
fn kill_pid(pid: i64) -> bool {
    std::process::Command::new("taskkill.exe")
        .args(["/F", "/PID", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Kills every recorded process group (and the host) at the end, whatever the
/// outcome, so a failed assertion leaves nothing running. Declared after the
/// `Setup`, so it runs before `Setup`'s own stop and folder removal.
struct Reaper(Vec<u32>);

impl Drop for Reaper {
    fn drop(&mut self) {
        for pid in &self.0 {
            if alive(*pid) {
                #[cfg(unix)]
                kill_pid(-i64::from(*pid));
                kill_pid(i64::from(*pid));
            }
        }
    }
}

struct Started {
    setup: Setup,
    session: PathBuf,
    server: u32,
    window: u32,
    before: Value,
}

/// Play as a lobby host on loopback, wait until its lobby is open, record the status,
/// then SIGKILL the session host and wait until it is gone.
fn host_then_kill_the_session_host(prefix: &str) -> (Started, Reaper) {
    let setup = Setup::ready_to_launch(prefix);
    let hosted = json(&run(
        &setup,
        &[
            "launch",
            "bo2rust",
            "--host",
            "--lan-address",
            "127.0.0.1",
            "--yes",
            "--game-dir",
            setup.game.to_str().unwrap(),
            "--json",
        ],
    ));
    let id = hosted["sessionId"].as_str().unwrap().to_owned();
    let session = setup.layout().sessions_dir().join(&id);
    wait_until("lobby open", 10_000, || {
        json(&run(&setup, &["port-status", "bo2rust", "--json"]))["session"]["host"]["lobbyOpen"]
            == true
    });
    let state: Value =
        serde_json::from_slice(&fs::read(session.join("state.json")).unwrap()).unwrap();
    let pid_of = |role: &str| {
        state["processes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|process| process["role"] == role && process["exit_code"].is_null())
            .unwrap()["pid"]
            .as_u64()
            .unwrap() as u32
    };
    let host_pid = state["host_pid"].as_u64().unwrap() as u32;
    let (server, window) = (pid_of("server-lobby-host"), pid_of("client-lobby-host"));
    let reaper = Reaper(vec![server, window, host_pid]);
    let before = json(&run(&setup, &["port-status", "bo2rust", "--json"]))["session"].clone();
    assert_eq!(before["running"], true);
    assert_eq!(before["host"]["lobbyOpen"], true);
    assert!(alive(host_pid));
    #[cfg(unix)]
    assert!(command_of(host_pid).unwrap().contains("__port-host"));
    assert!(kill_pid(i64::from(host_pid)));
    wait_until("session host gone", 5_000, || !alive(host_pid));
    // The game does not notice its host's death: both processes keep running.
    assert!(alive(server) && alive(window));
    let beat = |path: &PathBuf| fs::read_to_string(path).unwrap_or_default();
    let alive_file = session.join("server-alive");
    let first = beat(&alive_file);
    wait_until("server heartbeat after the host died", 10_000, || {
        beat(&alive_file) != first
    });
    (
        Started {
            setup,
            session,
            server,
            window,
            before,
        },
        reaper,
    )
}

fn secrets_left(session: &Path) -> Vec<String> {
    let mut left: Vec<String> = nosblox_core::ports::secret::SECRET_FILES
        .iter()
        .filter(|name| session.join(name).exists())
        .map(|name| (*name).to_owned())
        .collect();
    left.sort();
    left
}

#[test]
fn l11_host_death_refuses_invites_and_stop_cleans_the_orphan() {
    let (started, _reaper) = host_then_kill_the_session_host("cli-l11");
    let Started {
        setup,
        session,
        server,
        window,
        before,
        ..
    } = &started;
    let after = json(&run(setup, &["port-status", "bo2rust", "--json"]))["session"].clone();
    assert_eq!(after["id"], before["id"]);
    assert_eq!(
        after["running"], true,
        "the remaining game still needs Stop"
    );
    assert_eq!(after["hostLost"], true);
    assert!(after["host"].is_null());
    assert!(after["lobby"].is_null());
    assert!(after["connection"].is_null());

    for args in [
        &["port-invite", "bo2rust", "--json"][..],
        &["port-switch", "bo2rust", "--home", "--json"][..],
    ] {
        let refused = run(setup, args);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).starts_with("SESSION_HOST:"));
        assert!(refused.stdout.is_empty());
    }

    let stopped = json(&run(setup, &["stop", "bo2rust", "--json"]));
    assert_eq!(stopped["stopped"], true);
    wait_until("game processes ended", 5000, || {
        !alive(*server) && !alive(*window)
    });
    assert!(secrets_left(session).is_empty());
    assert!(!session.join("control").exists());
    let status = json(&run(setup, &["port-status", "bo2rust", "--json"]))["session"].clone();
    assert_eq!(status["running"], false);
    assert_eq!(status["codeScan"], "clean");
    let again = run(setup, &["stop", "bo2rust", "--json"]);
    assert!(String::from_utf8_lossy(&again.stderr).starts_with("SESSION_NOT_RUNNING:"));
}
