//! `launch`, `stop`, `port-status`, `port-assets` and `port-invite bo2rust` through
//! the real CLI binary with fixture executables (ports-m4.md slice 1 and slice 2,
//! JF1-JF3; JA11). The JSON shapes are the desktop's (`apps/desktop/src/api/types.ts`).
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

fn digest_of(dir: &Path) -> String {
    let folder = nosblox_core::ports::prepared::read_folder(dir).unwrap();
    nosblox_core::ports::prepared::prepared_digest(&folder.receipt)
}

#[test]
fn port_assets_requires_confirmation_and_refuses_unknown_packages() {
    let setup = Setup::new("cli-port-assets-refuse");
    setup.build();
    setup.approve();
    let source = setup.source("prepared");
    let source = source.to_str().unwrap();
    let refused = error(&run(
        &setup,
        &[
            "port-assets",
            "bo2rust",
            "--import",
            source,
            "--game-dir",
            game(&setup),
            "--json",
        ],
    ));
    assert!(refused.starts_with("CONFIRMATION_REQUIRED:"), "{refused}");
    let skycraft = error(&run(
        &setup,
        &[
            "port-assets",
            "skycraft",
            "--import",
            source,
            "--yes",
            "--json",
        ],
    ));
    assert!(skycraft.starts_with("UNSUPPORTED_PACKAGE:"), "{skycraft}");
    // No Black Ops 2 folder given and none detected (empty Steam root).
    let missing = error(&run(
        &setup,
        &[
            "port-assets",
            "bo2rust",
            "--import",
            source,
            "--yes",
            "--json",
        ],
    ));
    assert!(missing.starts_with("GAME_MISSING:"), "{missing}");
    let absent = setup.root.join("absent");
    let absent = error(&run(
        &setup,
        &[
            "port-assets",
            "bo2rust",
            "--import",
            absent.to_str().unwrap(),
            "--game-dir",
            game(&setup),
            "--yes",
            "--json",
        ],
    ));
    assert!(absent.starts_with("PREPARED_SOURCE:"), "{absent}");
    assert!(!setup.layout().assets_dir().exists());
}

#[test]
fn port_assets_imports_verifies_and_prints_the_desktop_shape() {
    let setup = Setup::new("cli-port-assets");
    setup.build();
    setup.approve();
    let source = setup.source("prepared");
    let imported = json(&run(
        &setup,
        &[
            "port-assets",
            "bo2rust",
            "--import",
            source.to_str().unwrap(),
            "--game-dir",
            game(&setup),
            "--yes",
            "--json",
        ],
    ));
    let digest = digest_of(&source);
    assert_eq!(
        imported,
        serde_json::json!({
            "package": "bo2rust",
            "prepared": {"imported": true, "complete": true, "seeded": true, "digest": digest, "dropped": ["client.skate_board"]}
        })
    );
    let status = json(&run(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(status["prepared"], imported["prepared"]);
    // A verify failure reaches the caller as its code with the paths.
    fs::write(setup.game.join("zone/all/mp_raid.ff"), b"another build").unwrap();
    let failed = error(&run(
        &setup,
        &[
            "port-assets",
            "bo2rust",
            "--import",
            source.to_str().unwrap(),
            "--game-dir",
            game(&setup),
            "--yes",
            "--json",
        ],
    ));
    assert!(failed.starts_with("PREPARED_VERIFY_FAILED:"), "{failed}");
    assert!(failed.contains("zone/all/mp_raid.ff"), "{failed}");
    assert_eq!(
        digest_of(&setup.layout().assets_dir()),
        digest,
        "old folder kept"
    );
}

#[test]
fn port_status_json_matches_the_contract_shape() {
    let setup = Setup::new("cli-port-status");
    let mut value = json(&run(&setup, &["port-status", "bo2rust", "--json"]));
    // The members added for capability reports (verification-and-tips.md 2.5) are
    // checked in reports_cli.rs. Without them the contract shape is what it was.
    assert!(
        value
            .as_object_mut()
            .unwrap()
            .remove("evidence")
            .is_some_and(|evidence| evidence.is_object())
    );
    // HX16's source signature members are checked in source_tags_cli.rs.
    for member in ["sourceSignature", "sourceSignatureLines"] {
        assert!(
            value.as_object_mut().unwrap().remove(member).is_some(),
            "{member}"
        );
    }
    for member in ["reports", "diffs", "unavailable"] {
        assert!(
            value["runtime"]
                .as_object_mut()
                .unwrap()
                .remove(member)
                .is_some(),
            "{member}"
        );
    }
    assert_eq!(
        value,
        serde_json::json!({
            "package": "bo2rust",
            "content": {"gameDir": null, "missing": ["zone/all/common_mp.ff", "zone/all/mp_raid.ff"]},
            "runtime": {"rev": setup.rev(), "built": false, "approved": false, "outputs": []},
            "prepared": {"imported": false, "complete": false, "seeded": false, "digest": null, "dropped": []},
            "session": {"running": false, "id": null, "kind": null, "address": null, "host": null, "join": null, "codeScan": null}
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
    assert_eq!(value["runtime"]["outputs"].as_array().unwrap().len(), 3);
    let digest = digest_of(&setup.layout().assets_dir());
    assert_eq!(
        value["prepared"],
        serde_json::json!({"imported": true, "complete": true, "seeded": true, "digest": digest, "dropped": ["client.skate_board"]})
    );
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
        serde_json::json!({"running": true, "id": id, "kind": "play", "address": "127.0.0.1:47123", "host": null, "join": null, "codeScan": null})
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
                {"role": "prepare-verify", "code": 0},
                {"role": "server", "code": 0},
                {"role": "client", "code": port_fixture::stopped_window(0)},
                {"role": "client", "code": port_fixture::stopped_window(0)}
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
        serde_json::json!({"running": false, "id": id, "kind": "play", "address": "127.0.0.1:47123", "host": null, "join": null, "codeScan": null})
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

// --- lobby host, port-invite and --join-stdin (slice 2, JF2/JF3; JA11) ----------

fn run_stdin(setup: &Setup, args: &[&str], stdin: &[u8]) -> Output {
    use std::io::Write;
    let steam = setup.data.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--data-dir")
        .arg(&setup.data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    // The CLI may refuse before it reads everything; a closed pipe is fine.
    let _ = input.write_all(stdin);
    drop(input);
    child.wait_with_output().unwrap()
}

const CODE: &str = "0123456789ABCDEFGHJK";

fn join_request(rev: &str, prepared: &str, address: &str, code: &str) -> Value {
    serde_json::json!({
        "schema": "nosblox-port-join/v1",
        "rev": rev,
        "prepared": prepared,
        "invite": {"schema": "t6-join-invite/v1", "address": address, "code": code, "protocol": 43}
    })
}

#[test]
fn join_stdin_refuses_over_4_kib_non_json_and_bad_invites_before_anything() {
    let setup = Setup::ready_to_launch("cli-join-refuse");
    let digest = digest_of(&setup.layout().assets_dir());
    let join = |stdin: &[u8]| {
        error(&run_stdin(
            &setup,
            &[
                "launch",
                "bo2rust",
                "--join-stdin",
                "--yes",
                "--game-dir",
                game(&setup),
                "--json",
            ],
            stdin,
        ))
    };
    let good =
        serde_json::to_vec(&join_request(&setup.rev(), &digest, "127.0.0.1:9", CODE)).unwrap();
    let mut big = good.clone();
    big.resize(4097, b' ');
    let mut public = join_request(&setup.rev(), &digest, "8.8.8.8:28960", CODE);
    let grouped = join_request(
        &setup.rev(),
        &digest,
        "127.0.0.1:9",
        "01234-56789-ABCDE-FGHJK",
    );
    public["invite"]["note"] = "x".into();
    for (what, stdin) in [
        ("over 4 KiB", big),
        ("not JSON", b"code 0123456789ABCDEFGHJK".to_vec()),
        ("empty", vec![]),
        (
            "bad address and extra key",
            serde_json::to_vec(&public).unwrap(),
        ),
        ("grouped code", serde_json::to_vec(&grouped).unwrap()),
    ] {
        let refused = join(&stdin);
        assert!(refused.starts_with("INVITE_INVALID:"), "{what}: {refused}");
        assert!(!refused.contains(CODE), "{what}: the code is never echoed");
    }
    let wrong_rev = join_request(&"c".repeat(40), &digest, "127.0.0.1:9", CODE);
    let refused = join(&serde_json::to_vec(&wrong_rev).unwrap());
    assert!(refused.starts_with("REV_MISMATCH:"), "{refused}");
    let wrong_digest = join_request(&setup.rev(), &"d".repeat(64), "127.0.0.1:9", CODE);
    let refused = join(&serde_json::to_vec(&wrong_digest).unwrap());
    assert!(refused.starts_with("PREPARED_MISMATCH:"), "{refused}");
    // Without --yes nothing starts, and stdin never answers a prompt.
    let unconfirmed = error(&run_stdin(
        &setup,
        &[
            "launch",
            "bo2rust",
            "--join-stdin",
            "--game-dir",
            game(&setup),
        ],
        &good,
    ));
    assert!(
        unconfirmed.starts_with("CONFIRMATION_REQUIRED:"),
        "{unconfirmed}"
    );
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn launch_options_and_port_invite_are_refused_without_a_lobby_host() {
    let setup = Setup::ready_to_launch("cli-host-refuse");
    let launch = |args: &[&str]| {
        let mut all = vec![
            "launch",
            "bo2rust",
            "--yes",
            "--game-dir",
            game(&setup),
            "--json",
        ];
        all.extend_from_slice(args);
        error(&run(&setup, &all))
    };
    assert!(launch(&["--host"]).starts_with("LAN_ADDRESS:"));
    assert!(launch(&["--host", "--lan-address", "8.8.8.8"]).starts_with("LAN_ADDRESS:"));
    assert!(launch(&["--host", "--lan-address", "fe80::1"]).starts_with("LAN_ADDRESS:"));
    assert!(launch(&["--lan-address", "127.0.0.1"]).starts_with("UNSUPPORTED_OPTION:"));
    assert!(
        launch(&["--host", "--lan-address", "127.0.0.1", "--join-stdin"])
            .starts_with("UNSUPPORTED_OPTION:")
    );
    let skycraft = error(&run(
        &setup,
        &[
            "launch",
            "skycraft",
            "--yes",
            "--host",
            "--lan-address",
            "127.0.0.1",
        ],
    ));
    assert!(skycraft.starts_with("UNSUPPORTED_OPTION:"), "{skycraft}");
    let invite = error(&run(&setup, &["port-invite", "bo2rust", "--json"]));
    assert!(invite.starts_with("SESSION_NOT_RUNNING:"), "{invite}");
    let text = error(&run(&setup, &["port-invite", "bo2rust"]));
    assert!(text.starts_with("UNSUPPORTED_OPTION:"), "{text}");
    let other = error(&run(&setup, &["port-invite", "skycraft", "--json"]));
    assert!(other.starts_with("UNSUPPORTED_PACKAGE:"), "{other}");
    assert!(!setup.layout().sessions_dir().exists());
}

/// No `*.token` or `join-invite.json` anywhere below a data folder.
fn no_secret_files_below(dir: &Path) {
    for path in port_fixture::all_files(dir) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.ends_with(".token") && name != "join-invite.json",
            "{} left behind",
            path.display()
        );
    }
}

/// JA11 goldens and the JF2/JF3 journey through two CLI data folders on loopback.
#[test]
fn host_invite_and_join_through_the_cli_over_loopback() {
    let host = Setup::ready_to_launch("cli-ja-host");
    let friend = Setup::ready_to_launch("cli-ja-friend");
    let launched = run(
        &host,
        &[
            "launch",
            "bo2rust",
            "--host",
            "--lan-address",
            "127.0.0.1",
            "--yes",
            "--game-dir",
            game(&host),
            "--json",
        ],
    );
    let hosted = json(&launched);
    let id = hosted["sessionId"].as_str().unwrap().to_owned();
    let address = hosted["address"].as_str().unwrap().to_owned();
    assert!(address.starts_with("127.0.0.1:"), "{address}");
    assert_eq!(
        hosted,
        serde_json::json!({"package": "bo2rust", "sessionId": id, "address": address})
    );
    let session = host.layout().sessions_dir().join(&id);
    let code = fs::read_to_string(session.join("join-code.token")).unwrap();
    assert!(!port_fixture::holds_code(&launched.stdout, &code));
    assert!(!port_fixture::holds_code(&launched.stderr, &code));

    let invited = json(&run(&host, &["port-invite", "bo2rust", "--json"]));
    let digest = digest_of(&host.layout().assets_dir());
    assert_eq!(
        invited,
        serde_json::json!({
            "schema": "nosblox-port-invite/v1",
            "sessionId": id,
            "rev": host.rev(),
            "prepared": digest,
            "invite": {"schema": "t6-join-invite/v1", "address": address, "code": code, "protocol": 43}
        })
    );
    wait_until("lobby open", 10_000, || {
        json(&run(&host, &["port-status", "bo2rust", "--json"]))["session"]["host"]["lobbyOpen"]
            == true
    });
    let status = json(&run(&host, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        status["session"],
        serde_json::json!({"running": true, "id": id, "kind": "host", "address": address, "host": {"lobbyOpen": true}, "join": null, "codeScan": null})
    );
    assert!(!port_fixture::holds_code(
        &serde_json::to_vec(&status).unwrap(),
        &code
    ));

    // The friend's request, as the desktop backend builds it from the descriptor.
    let request = serde_json::json!({
        "schema": "nosblox-port-join/v1",
        "rev": invited["rev"],
        "prepared": invited["prepared"],
        "invite": invited["invite"],
    });
    let joining = run_stdin(
        &friend,
        &[
            "launch",
            "bo2rust",
            "--join-stdin",
            "--yes",
            "--game-dir",
            game(&friend),
            "--json",
        ],
        &serde_json::to_vec(&request).unwrap(),
    );
    let joined = json(&joining);
    let join_id = joined["sessionId"].as_str().unwrap().to_owned();
    assert_eq!(
        joined,
        serde_json::json!({"package": "bo2rust", "sessionId": join_id, "address": address})
    );
    assert!(!port_fixture::holds_code(&joining.stdout, &code));
    assert!(!port_fixture::holds_code(&joining.stderr, &code));
    wait_until("friend admitted", 15_000, || {
        json(&run(&friend, &["port-status", "bo2rust", "--json"]))["session"]["join"]
            == serde_json::json!({"state": "admitted"})
    });
    let status = json(&run(&friend, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        status["session"],
        serde_json::json!({"running": true, "id": join_id, "kind": "join", "address": address, "host": null, "join": {"state": "admitted"}, "codeScan": null})
    );

    let stopped = json(&run(&friend, &["stop", "bo2rust", "--json"]));
    assert_eq!(
        stopped,
        serde_json::json!({
            "package": "bo2rust",
            "stopped": true,
            "exits": [
                {"role": "prepare-verify", "code": 0},
                {"role": "protocol-probe", "code": 0},
                {"role": "server-identity-only", "code": 0},
                {"role": "client-joiner", "code": port_fixture::stopped_window(1)}
            ]
        })
    );
    let stopped = json(&run(&host, &["stop", "bo2rust", "--json"]));
    assert_eq!(
        stopped,
        serde_json::json!({
            "package": "bo2rust",
            "stopped": true,
            "exits": [
                {"role": "prepare-verify", "code": 0},
                {"role": "protocol-probe", "code": 0},
                {"role": "server-lobby-host", "code": 0},
                {"role": "client-lobby-host", "code": port_fixture::stopped_window(0)}
            ]
        })
    );
    for (setup, kind, join) in [
        (&host, "host", Value::Null),
        (&friend, "join", serde_json::json!({"state": "admitted"})),
    ] {
        let status = json(&run(setup, &["port-status", "bo2rust", "--json"]));
        assert_eq!(status["session"]["running"], false);
        assert_eq!(status["session"]["kind"], kind);
        assert_eq!(status["session"]["join"], join);
        assert_eq!(status["session"]["codeScan"], "clean");
        no_secret_files_below(&setup.data);
    }
    let invite = error(&run(&host, &["port-invite", "bo2rust", "--json"]));
    assert!(invite.starts_with("SESSION_NOT_RUNNING:"), "{invite}");
}

/// The CLI prints its canonical data folder (`\\?\C:\...`); compare spellings only.
fn spelled_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    text.strip_prefix("\\\\?\\")
        .unwrap_or(&text)
        .to_ascii_lowercase()
}

fn spelled(value: &Value) -> String {
    spelled_path(Path::new(value.as_str().unwrap()))
}

#[test]
fn remove_needs_confirmation_deletes_runtime_and_assets_and_keeps_saves() {
    let setup = Setup::ready_to_launch("cli-port-remove");
    let layout = setup.layout();
    fs::create_dir_all(layout.saves_dir()).unwrap();
    fs::write(layout.saves_dir().join("profile.bin"), b"save").unwrap();
    let refused = error(&run(&setup, &["remove", "bo2rust", "--json"]));
    assert!(refused.starts_with("CONFIRMATION_REQUIRED:"), "{refused}");
    assert!(setup.runtime_dir().exists() && layout.assets_dir().exists());
    let report = json(&run(&setup, &["remove", "bo2rust", "--yes", "--json"]));
    let removed: Vec<&str> = report["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["name"].as_str().unwrap())
        .collect();
    assert_eq!(removed, ["runtime", "assets"]);
    assert_eq!(
        spelled(&report["kept"][0]),
        spelled_path(&layout.saves_dir())
    );
    assert_eq!(report["leftovers"], serde_json::json!([]));
    assert!(!setup.runtime_dir().exists() && !layout.assets_dir().exists());
    assert_eq!(
        fs::read(layout.saves_dir().join("profile.bin")).unwrap(),
        b"save"
    );
    // Ports have no game-folder deployment; other packages are not ports.
    let uninstall = error(&run(&setup, &["uninstall", "bo2rust", "--yes", "--json"]));
    assert!(uninstall.starts_with("UNSUPPORTED_PACKAGE:"), "{uninstall}");
    assert!(uninstall.contains("nosblox remove bo2rust"), "{uninstall}");
    let skycraft = error(&run(&setup, &["remove", "skycraft", "--yes", "--json"]));
    assert!(skycraft.starts_with("UNSUPPORTED_PACKAGE:"), "{skycraft}");
}

#[test]
fn plan_names_each_step_its_folders_and_the_next_one() {
    let setup = Setup::new("cli-port-plan");
    let next = |args: &[&str]| json(&run(&setup, args))["next"].clone();
    assert_eq!(next(&["plan", "bo2rust", "--json"]), "game");
    let with_game = ["plan", "bo2rust", "--game-dir", game(&setup), "--json"];
    assert_eq!(next(&with_game), "prepare");
    setup.build();
    assert_eq!(next(&with_game), "prepare", "built but not approved");
    setup.approve();
    assert_eq!(next(&with_game), "import");
    setup.assets();
    let plan = json(&run(&setup, &with_game));
    assert_eq!(plan["next"], "launch");
    let layout = setup.layout();
    assert_eq!(plan["steps"][1]["step"], "prepare");
    assert_eq!(
        spelled(&plan["steps"][1]["writes"][0]),
        spelled_path(&setup.runtime_dir())
    );
    assert_eq!(
        spelled(&plan["steps"][2]["writes"][0]),
        spelled_path(&layout.assets_dir())
    );
    let removal: Vec<&str> = plan["remove"]["remove"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["name"].as_str().unwrap())
        .collect();
    assert_eq!(removal, ["runtime", "assets"]);
    // Read-only: planning changed nothing.
    assert!(setup.runtime_dir().exists() && layout.assets_dir().exists());
    let text = run(&setup, &["plan", "bo2rust", "--game-dir", game(&setup)]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("Next: launch"), "{text}");
}
