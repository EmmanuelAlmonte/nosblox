//! `launch`, `stop` and `port-status bo2rust` through the real CLI binary with
//! fixture server and client executables (ports-m4.md slice 1).
#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;

use port_fixture::{Setup, wait_until};
use serde_json::Value;
use std::{fs, path::Path, process::Output};

fn run(setup: &Setup, args: &[&str]) -> Output {
    // An empty Steam root keeps the BO2 auto-detect away from this PC's real
    // Steam library, so "no game folder" stays a fixture fact.
    let steam = setup.data.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--data-dir")
        .arg(&setup.data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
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

fn error(output: &Output) -> String {
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn game(setup: &Setup) -> &str {
    setup.game.to_str().unwrap()
}

#[test]
fn port_status_json_matches_the_contract_shape() {
    let setup = Setup::new("cli-port-status");
    let value = json(&run(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        value,
        serde_json::json!({
            "package": "bo2rust",
            "content": {"gameDir": null, "missing": ["zone/all/common_mp.ff", "zone/all/mp_raid.ff"]},
            "runtime": {"rev": setup.rev(), "built": false, "approved": false, "outputs": []},
            "assets": {"profile": false, "transform": false, "bound": false},
            "session": {"running": false, "id": null}
        })
    );
    setup.build();
    setup.approve();
    setup.assets();
    let value = json(&run(
        &setup,
        &[
            "port-status",
            "bo2rust",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert_eq!(value["content"]["gameDir"], game(&setup));
    assert_eq!(value["content"]["missing"], serde_json::json!([]));
    assert_eq!(value["runtime"]["built"], true);
    assert_eq!(value["runtime"]["approved"], true);
    assert_eq!(value["runtime"]["outputs"].as_array().unwrap().len(), 2);
    assert_eq!(value["assets"]["bound"], true);
    assert!(
        error(&run(&setup, &["port-status", "skycraft", "--json"]))
            .starts_with("UNSUPPORTED_PACKAGE:")
    );
}

#[test]
fn launch_requires_confirmation_and_a_game_folder_and_starts_nothing_otherwise() {
    let setup = Setup::ready_to_launch("cli-port-refuse");
    let refused = error(&run(
        &setup,
        &["launch", "bo2rust", "--game-dir", game(&setup), "--json"],
    ));
    assert!(refused.starts_with("CONFIRMATION_REQUIRED:"), "{refused}");
    let missing = error(&run(&setup, &["launch", "bo2rust", "--yes", "--json"]));
    assert!(missing.starts_with("GAME_MISSING:"), "{missing}");
    assert!(!setup.layout().sessions_dir().exists());
    let stop = error(&run(&setup, &["stop", "bo2rust", "--json"]));
    assert!(stop.starts_with("SESSION_NOT_RUNNING:"), "{stop}");
    // SkyCraft keeps its own launch path; the port option is refused there.
    let skycraft = error(&run(
        &setup,
        &[
            "launch",
            "skycraft",
            "--yes",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert!(skycraft.starts_with("UNSUPPORTED_OPTION:"), "{skycraft}");
}

#[test]
fn unapproved_runtime_is_refused_by_launch() {
    let setup = Setup::new("cli-port-unapproved");
    setup.build();
    setup.assets();
    let refused = error(&run(
        &setup,
        &[
            "launch",
            "bo2rust",
            "--yes",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert!(
        refused.starts_with("NATIVE_APPROVAL_REQUIRED:"),
        "{refused}"
    );
}

#[cfg(windows)]
#[test]
fn session_outlives_the_launching_cli_and_stops_from_a_new_cli() {
    let setup = Setup::ready_to_launch("cli-port-session");
    let launched = json(&run(
        &setup,
        &[
            "launch",
            "bo2rust",
            "--yes",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    // `output()` returned, so the launching CLI has exited.
    let id = launched["sessionId"].as_str().unwrap().to_owned();
    assert_eq!(
        launched,
        serde_json::json!({"package": "bo2rust", "sessionId": id, "server": "127.0.0.1:47123", "clients": 2})
    );
    let session = setup.layout().sessions_dir().join(&id);
    let alive = session.join("server-alive");
    let beat = |path: &Path| fs::read_to_string(path).unwrap_or_default();
    wait_until("server heartbeat", 10_000, || alive.exists());
    let first = beat(&alive);
    wait_until("server still running after CLI exit", 10_000, || {
        beat(&alive) != first
    });
    wait_until("both clients running", 10_000, || {
        port_fixture::session_files(&session, ".seen.json").len() == 2
    });

    let status = json(&run(
        &setup,
        &[
            "port-status",
            "bo2rust",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert_eq!(
        status["session"],
        serde_json::json!({"running": true, "id": id})
    );
    let again = error(&run(
        &setup,
        &[
            "launch",
            "bo2rust",
            "--yes",
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert!(again.starts_with("SESSION_RUNNING:"), "{again}");

    let stopped = json(&run(&setup, &["stop", "bo2rust", "--json"]));
    assert_eq!(
        stopped,
        serde_json::json!({
            "package": "bo2rust",
            "stopped": true,
            "exits": [
                {"role": "server", "code": 0},
                {"role": "client", "code": 0},
                {"role": "client", "code": 0}
            ]
        })
    );
    assert_eq!(
        fs::read(session.join("server-stopped")).unwrap(),
        b"orderly"
    );
    let status = json(&run(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        status["session"],
        serde_json::json!({"running": false, "id": null})
    );
    let state: Value =
        serde_json::from_slice(&fs::read(session.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["phase"], "finished");
    assert!(
        fs::read_to_string(session.join("logs/server-1.stdout.log"))
            .unwrap()
            .contains("fixture server stdout")
    );
}
