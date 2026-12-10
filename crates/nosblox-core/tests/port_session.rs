//! P4.5 session supervisor on fixture executables (ports-m4.md slice 1's Play
//! session, run from the prepared folder since slice 2, JF1; JA6) and the lobby
//! host session (JF2; JA7).
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        active, prepared, secret,
        session::{
            self, AddressRule, LaunchReport, Phase, ReadinessExpectation, ReadyRead, SessionKind,
            SessionPlan, SessionRequest, SessionState, Timeouts,
        },
    },
    util,
};
use port_fixture::{Setup, ready_doc, wait_until};
use std::{fs, net::Ipv4Addr, path::Path, time::Duration};

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn plan(setup: &Setup, timeouts: Timeouts) -> Result<SessionPlan> {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        timeouts,
    )
}

/// The host runs in a thread here; the CLI runs it as its own process.
fn start(setup: &Setup, plan: &SessionPlan) -> Result<LaunchReport> {
    let data = setup.data.clone();
    session::start(plan, &setup.data, move |dir| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }))
    })
}

fn final_state(plan: &SessionPlan) -> SessionState {
    let mut state = None;
    wait_until("terminal session state", 30_000, || {
        state = session::read_state(&plan.session_dir).ok().flatten();
        state
            .as_ref()
            .is_some_and(|state| matches!(state.phase, Phase::Finished | Phase::Failed))
    });
    state.unwrap()
}

fn code(result: Result<impl std::fmt::Debug>) -> &'static str {
    result.unwrap_err().code
}

#[test]
fn file_based_host_rejects_an_internet_marker_before_creating_state_or_starting_roles() {
    let setup = Setup::ready_to_launch("private-controller-required");
    let plan = plan(&setup, quick()).unwrap();
    fs::create_dir_all(&plan.session_dir).unwrap();
    let file = plan.session_dir.join("plan.json");
    for role in 0..3 {
        let mut marked = plan.clone();
        let spec = match role {
            0 => &mut marked.verify,
            1 => &mut marked.server,
            _ => &mut marked.clients[0],
        };
        spec.args.push("--internet-control=private-stdio-v1".into());
        fs::write(&file, serde_json::to_vec(&marked).unwrap()).unwrap();
        assert_eq!(
            code(session::host_session(&setup.data, &plan.session_dir)),
            "INTERNET_CONTROLLER_REQUIRED"
        );
        assert!(!plan.session_dir.join("state.json").exists());
        assert!(!plan.session_dir.join("logs").exists());
    }
}

fn roles(state: &SessionState) -> Vec<(&str, Option<u32>)> {
    state
        .processes
        .iter()
        .map(|process| (process.role.as_str(), process.exit_code))
        .collect()
}

// --- checks before launch -------------------------------------------------

#[test]
fn missing_game_folder_or_verify_file_is_refused_before_anything_starts() {
    let setup = Setup::ready_to_launch("port-content");
    assert_eq!(
        code(session::plan_session(
            &setup.package,
            &setup.data,
            None,
            &SessionRequest::Play,
            quick()
        )),
        "GAME_MISSING"
    );
    let absent = setup.root.join("absent");
    assert_eq!(
        code(session::plan_session(
            &setup.package,
            &setup.data,
            Some(&absent),
            &SessionRequest::Play,
            quick()
        )),
        "GAME_MISSING"
    );
    fs::remove_file(setup.game.join("zone/all/mp_raid.ff")).unwrap();
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "CONTENT_MISSING");
    assert!(error.message.contains("zone/all/mp_raid.ff"));
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn runtime_must_exist_match_its_record_and_pass_revocation_checks() {
    let setup = Setup::new("port-runtime");
    setup.assets();
    assert_eq!(code(plan(&setup, quick())), "RUNTIME_MISSING");
    setup.build();
    plan(&setup, quick()).unwrap();

    // Revocation wins over approval.
    let hash = util::sha256(port_fixture::fixture_bytes());
    let blocklist = serde_json::json!({"schema_version": 1, "revoked": [{"sha256": hash, "reason": "fixture revocation"}]});
    fs::write(
        setup.data.join("blocklist.json"),
        serde_json::to_vec(&blocklist).unwrap(),
    )
    .unwrap();
    assert_eq!(code(plan(&setup, quick())), "REVOKED_HASH");
    fs::remove_file(setup.data.join("blocklist.json")).unwrap();

    // Changed bytes on disk no longer match runtime.json.
    let client = setup.runtime_dir().join(port_fixture::OUTPUTS[1]);
    let mut bytes = fs::read(&client).unwrap();
    bytes.push(0);
    fs::write(&client, &bytes).unwrap();
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "RUNTIME_CHANGED");
    assert!(error.message.contains(port_fixture::OUTPUTS[1]));

    // A record that does not list exactly the manifest's outputs is refused.
    let record = setup.runtime_dir().join("runtime.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["outputs"].as_array_mut().unwrap().pop();
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(code(plan(&setup, quick())), "RUNTIME_INVALID");
}

#[test]
fn a_matching_new_build_is_accepted() {
    let setup = Setup::ready_to_launch("port-rehash");
    // Simulate a rebuild with different bytes and a matching new record.
    let dir = setup.runtime_dir();
    let mut bytes = port_fixture::fixture_bytes().to_vec();
    bytes.extend_from_slice(b"rebuilt");
    fs::write(dir.join(port_fixture::OUTPUTS[1]), &bytes).unwrap();
    let record = dir.join("runtime.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["outputs"][1] = serde_json::json!({"path": port_fixture::OUTPUTS[1], "size": bytes.len(), "sha256": util::sha256(&bytes)});
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    plan(&setup, quick()).unwrap();
}

#[test]
fn the_prepared_folder_must_be_imported_complete_and_valid() {
    let setup = Setup::new("port-prepared");
    setup.build();
    setup.approve();
    assert_eq!(code(plan(&setup, quick())), "PREPARED_MISSING");
    let assets = setup.assets();
    plan(&setup, quick()).unwrap();

    let receipt_path = assets.join("prepared.json");
    let good = fs::read(&receipt_path).unwrap();
    let mut receipt: serde_json::Value = serde_json::from_slice(&good).unwrap();
    receipt["status"] = "incomplete".into();
    port_fixture::write_receipt(&assets, &receipt);
    assert_eq!(code(plan(&setup, quick())), "PREPARED_INCOMPLETE");
    receipt["status"] = "complete".into();
    receipt["schema"] = "t6-prepared-assets/v2".into();
    port_fixture::write_receipt(&assets, &receipt);
    assert_eq!(code(plan(&setup, quick())), "PREPARED_INVALID");
    // BO2Rust's own 4 MiB receipt bound (coordinator deviation from 1 MiB).
    let mut big = good.clone();
    big.resize(prepared::MAX_RECEIPT_BYTES as usize + 1, b' ');
    fs::write(&receipt_path, &big).unwrap();
    assert_eq!(code(plan(&setup, quick())), "PREPARED_INVALID");
    let mut padded = good.clone();
    padded.resize(prepared::MAX_RECEIPT_BYTES as usize, b' ');
    fs::write(&receipt_path, &padded).unwrap();
    plan(&setup, quick()).unwrap();
    fs::write(&receipt_path, &good).unwrap();

    fs::write(assets.join("t6-prepared-root.json"), b"{}").unwrap();
    assert_eq!(code(plan(&setup, quick())), "PREPARED_INVALID");
    fs::remove_file(assets.join("t6-prepared-root.json")).unwrap();
    assert_eq!(code(plan(&setup, quick())), "PREPARED_MISSING");
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn receipt_role_drift_and_unsafe_world_are_refused_before_anything_starts() {
    let setup = Setup::ready_to_launch("port-drift");
    let assets = setup.layout().assets_dir();
    let good = port_fixture::receipt();
    plan(&setup, quick()).unwrap();

    // One argument of the client recipe differs from the manifest.
    let mut receipt = good.clone();
    receipt["launch"]["roles"]["client_barrier"]["argv"][1] = "{session}/other-launch.json".into();
    port_fixture::write_receipt(&assets, &receipt);
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "PORT_CONTRACT_DRIFT", "{}", error.message);
    assert!(error.message.contains("client"), "{}", error.message);
    // A different executable for the server recipe.
    let mut receipt = good.clone();
    receipt["launch"]["roles"]["server_barrier"]["exe"] = "t6-client".into();
    port_fixture::write_receipt(&assets, &receipt);
    assert_eq!(code(plan(&setup, quick())), "PORT_CONTRACT_DRIFT");
    // A world that sets a flag the manifest role owns.
    let mut receipt = good.clone();
    let world = receipt["launch"]["world"].as_array_mut().unwrap();
    world.push("--wait-clients".into());
    world.push("0".into());
    port_fixture::write_receipt(&assets, &receipt);
    assert_eq!(code(plan(&setup, quick())), "PORT_CONTRACT");
    // A world writing a nosblox session record.
    let mut receipt = good.clone();
    receipt["launch"]["world"][17] = "{session}/plan.json".into();
    port_fixture::write_receipt(&assets, &receipt);
    assert_eq!(code(plan(&setup, quick())), "PORT_CONTRACT");

    port_fixture::write_receipt(&assets, &good);
    plan(&setup, quick()).unwrap();
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn only_local_dev_ports_can_be_planned() {
    let mut setup = Setup::ready_to_launch("port-validate-only");
    setup.package.port.as_mut().unwrap().execution = "validate-only".into();
    assert_eq!(code(plan(&setup, quick())), "PORT_NOT_EXECUTABLE");
    setup.package.port.as_mut().unwrap().execution = "local-dev".into();
}

#[test]
fn plan_is_exact_redacts_the_token_and_writes_nothing() {
    let setup = Setup::ready_to_launch("port-plan");
    let plan = plan(&setup, quick()).unwrap();
    assert_eq!(plan.clients.len(), 2);
    assert_eq!(plan.shutdown_token.len(), 32);
    assert!(
        plan.shutdown_token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let other = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        quick(),
    )
    .unwrap();
    assert_ne!(plan.shutdown_token, other.shutdown_token);
    let text = plan.describe().join("\n");
    assert!(!text.contains(&plan.shutdown_token));
    assert!(text.contains("<per-session token>"));
    assert!(text.contains("--wait-clients 2"));
    assert!(text.contains(&plan.prepared_digest));
    for pair in plan.server.args.windows(2) {
        if pair[0] == "--shutdown" {
            assert_eq!(Path::new(&pair[1]), plan.shutdown_file);
        }
    }
    assert!(plan.server.args.contains(&"{shutdown_token}".to_owned()));
    // The receipt's world is spliced after `server`, with its tokens expanded.
    assert_eq!(plan.server.args[0], "server");
    assert_eq!(plan.server.args[1], "--profile");
    assert_eq!(
        Path::new(&plan.server.args[2]),
        plan.assets_dir.join("mp_raid").join("profile.json")
    );
    let pair = |flag: &str| {
        plan.server
            .args
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
            .unwrap()
    };
    assert_eq!(Path::new(&pair("--bo2-root")), plan.game_dir);
    assert_eq!(
        Path::new(&pair("--script-shadow-report")),
        plan.session_dir.join("script-shadow.json")
    );
    assert_eq!(pair("--secondary"), "fiveseven_mp");
    assert!(
        !plan
            .server
            .args
            .iter()
            .any(|arg| arg.contains('{') && arg != "{shutdown_token}")
    );
    assert!(plan.server.exe.ends_with(port_fixture::OUTPUTS[0]));
    // The windows run the client output; on macOS its copy in the app bundle
    // (`active::client_bundle`), elsewhere the output itself.
    let client_exe = active::client_bundle("bo2rust", setup.package.port.as_ref().unwrap())
        .map_or_else(|| port_fixture::OUTPUTS[1].to_owned(), |b| b.executable);
    assert!(
        plan.clients.iter().all(|c| c.exe.ends_with(&client_exe)),
        "{client_exe}"
    );
    // Seats a and b, each with its own userinfo and connected file.
    for (client, slot) in plan.clients.iter().zip(["a", "b"]) {
        let userinfo = plan
            .session_dir
            .join(format!("client-{slot}-userinfo.json"));
        assert!(client.args.contains(&userinfo.to_str().unwrap().to_owned()));
    }
    assert_eq!(
        plan.userinfo
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>(),
        ["Host", "Guest"]
    );
    assert!(plan.verify.exe.ends_with(port_fixture::OUTPUTS[2]));
    assert_eq!(
        plan.verify.args,
        [
            "verify",
            "--out",
            plan.assets_dir.to_str().unwrap(),
            "--bo2-root",
            plan.game_dir.to_str().unwrap()
        ]
    );
    let receipt = prepared::read_imported(&setup.layout()).unwrap().receipt;
    assert_eq!(plan.prepared_digest, prepared::prepared_digest(&receipt));
    assert!(!plan.session_dir.to_string_lossy().starts_with(r"\\?\"));
    assert!(!plan.session_dir.exists());
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn status_reports_content_runtime_prepared_folder_and_session_without_writing() {
    let setup = Setup::new("port-status");
    let empty = session::port_status(&setup.package, &setup.data, None).unwrap();
    let value = serde_json::to_value(&empty).unwrap();
    assert_eq!(value["package"], "bo2rust");
    assert_eq!(value["content"]["gameDir"], serde_json::Value::Null);
    assert_eq!(
        value["content"]["missing"],
        serde_json::json!(["zone/all/common_mp.ff", "zone/all/mp_raid.ff"])
    );
    assert_eq!(value["runtime"]["built"], false);
    assert_eq!(value["runtime"]["approved"], false);
    assert_eq!(value["runtime"]["outputs"], serde_json::json!([]));
    assert_eq!(
        value["prepared"],
        serde_json::json!({"imported": false, "complete": false, "seeded": false, "digest": null, "dropped": []})
    );
    assert_eq!(
        value["session"],
        serde_json::json!({"running": false, "id": null, "kind": null, "address": null, "host": null, "join": null, "codeScan": null, "connection": null, "lobby": null})
    );
    assert!(value.get("assets").is_none());
    assert!(!setup.data.join("ports").exists());

    setup.build();
    let assets = setup.assets();
    let receipt = fs::read(assets.join("prepared.json")).unwrap();
    let built = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(built.runtime.built && built.runtime.approved);
    assert_eq!(built.runtime.outputs.len(), 3);
    assert!(built.content.missing.is_empty());
    let digest = prepared::prepared_digest(&prepared::Receipt::parse(&receipt).unwrap());
    assert_eq!(
        serde_json::to_value(&built.prepared).unwrap(),
        serde_json::json!({"imported": true, "complete": true, "seeded": true, "digest": digest, "dropped": ["client.skate_board"]})
    );
    setup.approve();
    let approved = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(approved.runtime.approved);
    // Status reads the receipt only: a broken product file is not noticed.
    fs::write(assets.join("mp_raid/scene.json"), b"changed").unwrap();
    let unhashed = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert_eq!(unhashed.prepared.digest.as_deref(), Some(digest.as_str()));
    // An invalid receipt reads as not imported.
    fs::write(assets.join("prepared.json"), b"{").unwrap();
    let broken = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert!(!broken.prepared.imported && broken.prepared.digest.is_none());
}

// --- readiness rules (unit level) ----------------------------------------

#[test]
fn verify_built_runtime_checks_only_the_recorded_outputs() {
    let setup = Setup::new("verify-built-runtime");
    assert!(session::verify_built_runtime(&setup.package, &setup.data).is_err());
    assert!(!setup.data.join("ports").exists());
    setup.build();
    let dir = setup.runtime_dir();
    let receipt = fs::read(dir.join("runtime.json")).unwrap();
    fs::write(dir.join("unrelated.txt"), b"outside the build record").unwrap();
    assert_eq!(session::verify_built_runtime(&setup.package, &setup.data).unwrap(), 3);
    fs::write(dir.join(port_fixture::OUTPUTS[0]), b"changed bytes").unwrap();
    assert_eq!(code(session::verify_built_runtime(&setup.package, &setup.data)), "RUNTIME_CHANGED");
    assert_eq!(fs::read(dir.join("runtime.json")).unwrap(), receipt);
}

fn expectation() -> ReadinessExpectation {
    ReadinessExpectation {
        address: AddressRule::Loopback,
        lobby: false,
        world_schema: "t6-session/world-v4".into(),
        world_kind: "owned_fastfile_clipmap".into(),
        profile_sha256: util::sha256(&port_fixture::profile_bytes()),
        transform_sha256: util::sha256(port_fixture::TRANSFORM),
    }
}

fn check(document: &serde_json::Value) -> Result<std::net::SocketAddr> {
    let dir = port_fixture::temp_root().join(format!("nosblox-ready-{}", util::unique_id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("server-ready.json");
    fs::write(&path, serde_json::to_vec(document).unwrap()).unwrap();
    let result = match session::read_readiness(&path) {
        Ok(ReadyRead::Ready(ready)) => session::check_readiness(&ready, &expectation()),
        Ok(ReadyRead::Pending) => panic!("complete document read as pending"),
        Err(error) => Err(error),
    };
    fs::remove_dir_all(&dir).unwrap();
    result
}

#[test]
fn readiness_is_strict_bounded_and_loopback_only() {
    assert_eq!(
        check(&ready_doc()).unwrap(),
        "127.0.0.1:47123".parse().unwrap()
    );
    let cases: &[(&str, serde_json::Value, &str)] = &[
        ("/address", "192.168.1.20:47123".into(), "READINESS_ADDRESS"),
        ("/address", "0.0.0.0:47123".into(), "READINESS_ADDRESS"),
        ("/address", "127.0.0.1:0".into(), "READINESS_ADDRESS"),
        ("/address", "localhost:1".into(), "READINESS_MALFORMED"),
        (
            "/world/world_kind",
            "owned_collision_export".into(),
            "READINESS_WORLD",
        ),
        (
            "/world/schema",
            "t6-session/world-v3".into(),
            "READINESS_WORLD",
        ),
        ("/baseline/tick_duration_us", 999.into(), "READINESS_TICK"),
        (
            "/baseline/tick_duration_us",
            1_000_001.into(),
            "READINESS_TICK",
        ),
        (
            "/schema",
            "t6-session/ready-v2".into(),
            "READINESS_MALFORMED",
        ),
        (
            "/baseline/profile_sha256",
            util::sha256(b"other").into(),
            "READINESS_IDENTITY",
        ),
        (
            "/world/transform_sha256",
            util::sha256(b"other").into(),
            "READINESS_IDENTITY",
        ),
        (
            "/world/scene_sha256",
            util::sha256(b"other").into(),
            "READINESS_IDENTITY",
        ),
        ("/baseline/world_sha256", "ABC".into(), "READINESS_IDENTITY"),
        (
            "/baseline/tick_duration_us",
            "20000".into(),
            "READINESS_MALFORMED",
        ),
        ("/baseline/secondary", 5.into(), "READINESS_UNSUPPORTED"),
        (
            "/baseline/secondary",
            "five seven".into(),
            "READINESS_UNSUPPORTED",
        ),
    ];
    for (pointer, value, expected) in cases {
        let mut document = ready_doc();
        *document.pointer_mut(pointer).unwrap() = value.clone();
        assert_eq!(code(check(&document)), *expected, "{pointer} = {value}");
    }
    for tick in [1_000, 1_000_000] {
        let mut document = ready_doc();
        document["baseline"]["tick_duration_us"] = tick.into();
        check(&document).unwrap();
    }
    let mut document = ready_doc();
    document["baseline"]
        .as_object_mut()
        .unwrap()
        .remove("secondary");
    check(&document).unwrap();
    let mut document = ready_doc();
    document["unknown"] = 1.into();
    assert_eq!(code(check(&document)), "READINESS_MALFORMED");
    let mut document = ready_doc();
    document["world"]["extra"] = 1.into();
    assert_eq!(code(check(&document)), "READINESS_MALFORMED");
    // A prepared Raid world has no map member (launcher-prepare §5 item 7).
    let mut document = ready_doc();
    document["world"]["map"] = "mp_hijacked".into();
    assert_eq!(code(check(&document)), "READINESS_WORLD");
    for (key, value) in [
        ("weapon", serde_json::json!("an94_mp")),
        ("game_mode", serde_json::json!("dom")),
        ("held", serde_json::json!(["uav"])),
    ] {
        let mut document = ready_doc();
        document["baseline"][key] = value;
        assert_eq!(code(check(&document)), "READINESS_UNSUPPORTED", "{key}");
    }
}

/// A lobby server reports BO2Rust's fixed held kinds; nothing else may hold any (JF7).
#[test]
fn only_a_lobby_server_may_report_the_default_held_kinds() {
    let ready = |held: serde_json::Value| {
        let mut document = ready_doc();
        document["baseline"]["held"] = held;
        serde_json::from_value::<session::Readiness>(document).unwrap()
    };
    let lobby = ReadinessExpectation {
        lobby: true,
        ..expectation()
    };
    let default = serde_json::json!(session::LOBBY_HELD);
    session::check_readiness(&ready(default.clone()), &lobby).unwrap();
    assert_eq!(
        code(session::check_readiness(&ready(default), &expectation())),
        "READINESS_UNSUPPORTED"
    );
    for held in [
        serde_json::json!(["war_machine", "death_machine"]),
        serde_json::json!(["death_machine"]),
        serde_json::json!(["uav"]),
        serde_json::json!([]),
    ] {
        assert_eq!(
            code(session::check_readiness(&ready(held.clone()), &lobby)),
            "READINESS_UNSUPPORTED",
            "{held}"
        );
    }
    let mut document = ready_doc();
    document["baseline"]["held"] = serde_json::json!(session::LOBBY_HELD);
    document["baseline"]["game_mode"] = "dom".into();
    let readiness = serde_json::from_value::<session::Readiness>(document).unwrap();
    assert_eq!(
        code(session::check_readiness(&readiness, &lobby)),
        "READINESS_UNSUPPORTED"
    );
}

#[test]
fn truncated_readiness_is_pending_and_oversize_or_links_are_refused() {
    let dir = port_fixture::temp_root().join(format!("nosblox-ready-{}", util::unique_id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("server-ready.json");
    assert!(matches!(
        session::read_readiness(&path).unwrap(),
        ReadyRead::Pending
    ));
    let bytes = serde_json::to_vec(&ready_doc()).unwrap();
    fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(matches!(
        session::read_readiness(&path).unwrap(),
        ReadyRead::Pending
    ));
    fs::write(&path, b"").unwrap();
    assert!(matches!(
        session::read_readiness(&path).unwrap(),
        ReadyRead::Pending
    ));
    fs::write(&path, b"{\"schema\": 5}").unwrap();
    assert_eq!(code(session::read_readiness(&path)), "READINESS_MALFORMED");
    let mut big = bytes.clone();
    big.resize(session::MAX_READY_BYTES as usize + 1, b' ');
    fs::write(&path, &big).unwrap();
    assert_eq!(code(session::read_readiness(&path)), "READINESS_TOO_LARGE");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(code(session::read_readiness(&path)), "READINESS_UNSAFE");
    fs::remove_dir_all(&dir).unwrap();
}

// --- supervised sessions on fixture processes ------------------------------

#[test]
fn session_verifies_then_starts_server_then_clients_and_stops_in_order() {
    let setup = Setup::ready_to_launch("port-success");
    let plan = plan(&setup, quick()).unwrap();
    let report = start(&setup, &plan).unwrap();
    assert_eq!(report.package, "bo2rust");
    assert_eq!(report.session_id, plan.session_id);
    assert_eq!(report.server, "127.0.0.1:47123");
    assert_eq!(report.clients, 2);

    // Verify ran first, under the session, against the imported folder and BO2.
    let verify = fs::read_to_string(plan.session_dir.join("verify-args.txt")).unwrap();
    assert_eq!(
        verify.lines().collect::<Vec<_>>(),
        plan.verify
            .args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
    );
    // Both clients read their userinfo and the launch file nosblox wrote.
    // Each client writes its userinfo copy after the launch file copy.
    wait_until("both clients read the launch file", 10_000, || {
        let copies = port_fixture::session_files(&plan.session_dir, ".userinfo.txt");
        copies.len() == 2
            && copies
                .iter()
                .all(|path| fs::metadata(path).is_ok_and(|m| m.len() > 0))
    });
    let mut seen: Vec<serde_json::Value> =
        port_fixture::session_files(&plan.session_dir, ".userinfo.txt")
            .iter()
            .map(|path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap())
            .collect();
    seen.sort_by_key(|value| value["name"].as_str().unwrap().to_owned());
    assert_eq!(
        seen,
        [
            serde_json::json!({"schema": "t6-userinfo/v1", "name": "Guest"}),
            serde_json::json!({"schema": "t6-userinfo/v1", "name": "Host"})
        ]
    );
    let launch: serde_json::Value =
        serde_json::from_slice(&fs::read(&plan.launch_file).unwrap()).unwrap();
    let ready = ready_doc();
    assert_eq!(launch["schema"], "t6-mp-client-launch/v1");
    assert_eq!(launch["server"], "127.0.0.1:47123");
    for key in [
        "scene_sha256",
        "world_sha256",
        "profile_sha256",
        "tick_duration_us",
        "secondary",
    ] {
        assert_eq!(launch[key], ready["baseline"][key], "{key}");
    }
    assert_eq!(launch["render_scene_format"], "gfx-textured");
    let under = |key: &str, rel: &str| {
        assert_eq!(
            Path::new(launch.pointer(key).unwrap().as_str().unwrap()),
            plan.assets_dir.join(rel),
            "{key}"
        );
    };
    under("/render_scene_path", "mp_raid/scene.json");
    under("/authority_profile_path", "mp_raid/profile.json");
    under("/coordinate_transform_path", "mp_raid/transform.json");
    under("/weapon_source/cache_root", "cache/zone-install");
    assert_eq!(launch["weapon_source"]["kind"], "zone_install");
    assert_eq!(
        Path::new(launch["prepared_assets"]["root"].as_str().unwrap()),
        plan.assets_dir
    );
    assert_eq!(
        Path::new(launch["prepared_assets"]["bo2_root"].as_str().unwrap()),
        plan.game_dir
    );
    assert_eq!(
        (launch["width"].clone(), launch["height"].clone()),
        (960.into(), 540.into())
    );
    assert_eq!(launch.as_object().unwrap().len(), 18);

    // The server got the per-session token and only allowlisted variables.
    let args = fs::read_to_string(plan.session_dir.join("server-args.txt")).unwrap();
    assert!(args.lines().any(|line| line == plan.shutdown_token));
    assert!(!args.contains("{shutdown_token}"));
    let env = fs::read_to_string(plan.session_dir.join("server-env.txt")).unwrap();
    let allowlist = if cfg!(windows) {
        nosblox_core::supervisor::GAME_ENVIRONMENT_ALLOWLIST.to_vec()
    } else {
        [nosblox_core::supervisor::UNIX_GAME_ENVIRONMENT, &["PATH"]].concat()
    };
    for key in env.lines() {
        assert!(
            allowlist
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(key)),
            "unexpected variable {key}"
        );
    }
    let cwd = fs::read_to_string(plan.session_dir.join("server-cwd.txt")).unwrap();
    assert_eq!(
        Path::new(&cwd).canonicalize().unwrap(),
        plan.session_dir.canonicalize().unwrap()
    );
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(status.session.running);
    assert_eq!(status.session.id.as_deref(), Some(plan.session_id.as_str()));
    assert_eq!(
        serde_json::to_value(&status.session).unwrap(),
        serde_json::json!({"running": true, "id": plan.session_id, "kind": "play", "address": "127.0.0.1:47123", "host": null, "join": null, "codeScan": null, "connection": null, "lobby": null})
    );
    assert_eq!(
        code(start(&setup, &plan)),
        "SESSION_RUNNING",
        "a second launch is refused"
    );

    let stopped = session::stop(&setup.package, &setup.data).unwrap();
    assert!(stopped.stopped);
    let exits: Vec<_> = stopped
        .exits
        .iter()
        .map(|exit| (exit.role.as_str(), exit.code))
        .collect();
    assert_eq!(
        exits,
        [
            ("prepare-verify", Some(0)),
            ("server", Some(0)),
            ("client", Some(port_fixture::stopped_window(0))),
            ("client", Some(port_fixture::stopped_window(0)))
        ]
    );
    assert_eq!(
        fs::read(plan.session_dir.join("server-stopped")).unwrap(),
        b"orderly"
    );
    let shutdown: serde_json::Value =
        serde_json::from_slice(&fs::read(&plan.shutdown_file).unwrap()).unwrap();
    assert_eq!(
        shutdown,
        serde_json::json!({"schema": "t6-session/shutdown-v1", "token": plan.shutdown_token})
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished);
    assert!(state.stop_requested && state.error.is_none());
    assert!(state.processes.iter().all(|process| !process.terminated));
    assert!(
        fs::read_to_string(plan.session_dir.join("logs/prepare-verify-1.stdout.log"))
            .unwrap()
            .contains("t6-prepare-verify/v1")
    );
    assert!(
        fs::read_to_string(plan.session_dir.join("logs/server-1.stdout.log"))
            .unwrap()
            .contains("fixture server stdout")
    );
    assert!(
        fs::read_to_string(plan.session_dir.join("logs/server-1.stderr.log"))
            .unwrap()
            .contains("fixture server stderr")
    );
    for instance in [1, 2] {
        assert!(
            fs::read_to_string(
                plan.session_dir
                    .join(format!("logs/client-{instance}.stdout.log"))
            )
            .unwrap()
            .contains("fixture client stdout")
        );
    }
    assert!(
        fs::read_to_string(plan.session_dir.join("session.log"))
            .unwrap()
            .contains("Finished")
    );
    let after = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    // The ended session stays visible (A2: a joiner's outcome and code scan need it).
    assert!(!after.session.running);
    assert_eq!(after.session.kind, Some(SessionKind::Play));
    assert_eq!(after.session.id.as_deref(), Some(plan.session_id.as_str()));
    assert_eq!(
        code(session::stop(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
}

/// A verify failure in the host starts no server, reports its paths and fails the launch.
fn refused_by_verify(setup: &Setup, plan: &SessionPlan, expected: &str) -> String {
    let error = start(setup, plan).unwrap_err();
    assert_eq!(error.code, expected, "{}", error.message);
    let state = final_state(plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.error.unwrap().code, expected);
    assert_eq!(state.processes.len(), 1, "only verify started");
    assert_eq!(state.processes[0].role, "prepare-verify");
    assert!(!plan.ready_file.exists() && !plan.launch_file.exists());
    assert!(!plan.session_dir.join("client-a-userinfo.json").exists());
    error.message
}

/// JA2/JA6 negative control at launch: one flipped byte in an imported product.
#[test]
fn a_changed_product_fails_verify_before_the_server_starts() {
    let setup = Setup::ready_to_launch("port-verify-fail");
    let plan = plan(&setup, quick()).unwrap();
    let scene = plan.assets_dir.join("mp_raid/scene.json");
    let mut bytes = fs::read(&scene).unwrap();
    bytes[0] ^= 1;
    fs::write(&scene, &bytes).unwrap();
    let message = refused_by_verify(&setup, &plan, "PREPARED_VERIFY_FAILED");
    assert!(message.contains("mp_raid/scene.json"), "{message}");
    assert!(!message.contains(&util::sha256(&bytes)), "paths only");
}

#[test]
fn a_changed_black_ops_2_file_fails_verify() {
    let setup = Setup::ready_to_launch("port-verify-install");
    let plan = plan(&setup, quick()).unwrap();
    fs::write(setup.game.join("zone/all/common_mp.ff"), b"other common").unwrap();
    let message = refused_by_verify(&setup, &plan, "PREPARED_VERIFY_FAILED");
    assert!(message.contains("zone/all/common_mp.ff"), "{message}");
}

#[test]
fn verify_reporting_incomplete_fails_with_prepared_incomplete() {
    let setup = Setup::ready_to_launch("port-verify-incomplete");
    let plan = plan(&setup, quick()).unwrap();
    port_fixture::write_verify_list(&plan.assets_dir, &setup.game, "incomplete");
    let message = refused_by_verify(&setup, &plan, "PREPARED_INCOMPLETE");
    assert!(message.contains("fx.unsupported"), "{message}");
}

#[test]
fn verify_that_does_not_finish_in_time_is_ended_and_fails_the_launch() {
    let setup = Setup::ready_to_launch("port-verify-hang");
    setup.behave("verify-hang");
    let bounded = plan(
        &setup,
        Timeouts {
            verify: Duration::from_millis(1500),
            ..quick()
        },
    )
    .unwrap();
    let message = refused_by_verify(&setup, &bounded, "PREPARED_VERIFY_FAILED");
    assert!(message.contains("did not finish"), "{message}");
    assert!(final_state(&bounded).processes[0].terminated);
}

#[test]
fn verify_output_over_the_bound_or_not_a_report_fails_the_launch() {
    let setup = Setup::ready_to_launch("port-verify-flood");
    setup.behave("verify-flood");
    let flooded = plan(&setup, quick()).unwrap();
    let message = refused_by_verify(&setup, &flooded, "PREPARED_VERIFY_FAILED");
    assert!(message.contains("more than"), "{message}");

    let setup = Setup::ready_to_launch("port-verify-garbage");
    setup.behave("verify-garbage");
    let garbage = plan(&setup, quick()).unwrap();
    refused_by_verify(&setup, &garbage, "PREPARED_VERIFY_FAILED");
}

#[test]
fn a_receipt_changed_after_planning_is_refused_by_the_host() {
    let setup = Setup::ready_to_launch("port-receipt-change");
    let plan = plan(&setup, quick()).unwrap();
    let receipt = plan.assets_dir.join("prepared.json");
    let mut bytes = fs::read(&receipt).unwrap();
    bytes.push(b'\n');
    fs::write(&receipt, &bytes).unwrap();
    assert_eq!(code(start(&setup, &plan)), "PREPARED_CHANGED");
    let state = final_state(&plan);
    assert!(state.processes.is_empty(), "nothing started");
}

#[test]
fn partially_written_readiness_waits_for_the_complete_document() {
    let setup = Setup::ready_to_launch("port-partial");
    setup.behave("partial");
    let plan = plan(&setup, quick()).unwrap();
    let report = start(&setup, &plan).unwrap();
    assert_eq!(report.server, "127.0.0.1:47123");
    session::stop(&setup.package, &setup.data).unwrap();
}

/// A readiness failure starts no client and stops the server through its own
/// shutdown file.
fn refused_readiness(prefix: &str, document: &[u8], expected: &str) {
    let setup = Setup::ready_to_launch(prefix);
    setup.set_ready(document);
    let plan = plan(&setup, quick()).unwrap();
    let error = start(&setup, &plan).unwrap_err();
    assert_eq!(error.code, expected, "{}", error.message);
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.error.as_ref().unwrap().code, expected);
    assert_eq!(
        roles(&state),
        [("prepare-verify", Some(0)), ("server", Some(0))],
        "no client starts"
    );
    assert!(!plan.launch_file.exists());
    assert_eq!(
        fs::read(plan.session_dir.join("server-stopped")).unwrap(),
        b"orderly"
    );
    assert!(!state.processes[1].terminated);
}

#[test]
fn malformed_readiness_fails_the_launch() {
    refused_readiness(
        "port-malformed",
        br#"{"schema":"t6-session/ready-v1","address":"127.0.0.1:1"}"#,
        "READINESS_MALFORMED",
    );
}

#[test]
fn oversized_readiness_fails_the_launch() {
    let mut bytes = serde_json::to_vec(&ready_doc()).unwrap();
    bytes.resize(session::MAX_READY_BYTES as usize + 10, b' ');
    refused_readiness("port-oversize", &bytes, "READINESS_TOO_LARGE");
}

#[test]
fn non_loopback_readiness_fails_the_launch() {
    let mut document = ready_doc();
    document["address"] = "10.0.0.7:47123".into();
    refused_readiness(
        "port-lan",
        &serde_json::to_vec(&document).unwrap(),
        "READINESS_ADDRESS",
    );
}

#[test]
fn wrong_world_kind_fails_the_launch() {
    let mut document = ready_doc();
    document["world"]["world_kind"] = "synthetic_aabb".into();
    refused_readiness(
        "port-world",
        &serde_json::to_vec(&document).unwrap(),
        "READINESS_WORLD",
    );
}

#[test]
fn readiness_timeout_stops_the_server_and_fails_the_launch() {
    let setup = Setup::ready_to_launch("port-timeout");
    setup.behave("timeout");
    // The server must reach its stale-shutdown check before the deadline. macOS
    // assesses each new executable at its first start, which can take more than a
    // second under a parallel test load.
    let ready = if cfg!(target_os = "macos") {
        5000
    } else {
        1500
    };
    let plan = plan(
        &setup,
        Timeouts {
            ready: Duration::from_millis(ready),
            ..quick()
        },
    )
    .unwrap();
    let error = start(&setup, &plan).unwrap_err();
    assert_eq!(error.code, "READINESS_TIMEOUT");
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(
        roles(&state),
        [("prepare-verify", Some(0)), ("server", Some(0))],
        "orderly stop"
    );
    assert!(plan.shutdown_file.is_file());
}

#[test]
fn server_crash_before_readiness_is_reported_with_its_exit_code() {
    let setup = Setup::ready_to_launch("port-crash");
    setup.behave("crash");
    let plan = plan(&setup, quick()).unwrap();
    let error = start(&setup, &plan).unwrap_err();
    assert_eq!(error.code, "SERVER_EXITED");
    assert!(error.message.contains("code 3"), "{}", error.message);
    assert!(
        error.message.contains("server-1.stderr.log"),
        "{}",
        error.message
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(
        roles(&state),
        [("prepare-verify", Some(0)), ("server", Some(3))]
    );
    assert!(!plan.launch_file.exists());
}

#[test]
fn server_crash_after_readiness_ends_the_session_after_the_grace_period() {
    let setup = Setup::ready_to_launch("port-crash-late");
    setup.behave("crash-after-ready");
    let plan = plan(
        &setup,
        Timeouts {
            stop_grace: Duration::from_millis(800),
            ..quick()
        },
    )
    .unwrap();
    start(&setup, &plan).unwrap();
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.error.unwrap().code, "SERVER_EXITED");
    assert_eq!(state.processes[1].role, "server");
    assert_eq!(state.processes[1].exit_code, Some(4));
    let clients: Vec<_> = state.processes[2..].iter().collect();
    assert_eq!(clients.len(), 2);
    assert!(
        clients
            .iter()
            .all(|client| client.terminated
                && client.exit_code == Some(session::TERMINATED_EXIT_CODE))
    );
}

#[test]
fn client_crash_keeps_the_server_running_and_is_reported_at_stop() {
    let setup = Setup::ready_to_launch("port-client-crash");
    setup.behave("client-crash");
    let plan = plan(&setup, quick()).unwrap();
    start(&setup, &plan).unwrap();
    wait_until("both clients exited", 10_000, || {
        session::read_state(&plan.session_dir)
            .ok()
            .flatten()
            .is_some_and(|state| {
                state.processes[2..]
                    .iter()
                    .all(|client| client.exit_code.is_some())
            })
    });
    assert!(
        session::port_status(&setup.package, &setup.data, None)
            .unwrap()
            .session
            .running
    );
    let report = session::stop(&setup.package, &setup.data).unwrap();
    let exits: Vec<_> = report
        .exits
        .iter()
        .map(|exit| (exit.role.as_str(), exit.code))
        .collect();
    assert_eq!(
        exits,
        [
            ("prepare-verify", Some(0)),
            ("server", Some(0)),
            ("client", Some(5)),
            ("client", Some(5))
        ]
    );
}

#[test]
fn stop_ends_the_job_when_the_port_ignores_its_shutdown_file() {
    let setup = Setup::ready_to_launch("port-ignore");
    setup.behave("ignore-shutdown");
    let plan = plan(
        &setup,
        Timeouts {
            stop_grace: Duration::from_millis(800),
            ..quick()
        },
    )
    .unwrap();
    start(&setup, &plan).unwrap();
    let report = session::stop(&setup.package, &setup.data).unwrap();
    assert!(report.stopped);
    assert_eq!(report.exits[0].role, "prepare-verify");
    assert_eq!(report.exits[0].code, Some(0));
    assert!(
        report.exits[1..].iter().all(|exit| exit.code
            == Some(if exit.role == "client" {
                port_fixture::stopped_window(session::TERMINATED_EXIT_CODE)
            } else {
                session::TERMINATED_EXIT_CODE
            })),
        "{:?} {:?}",
        report.exits,
        session::read_state(&plan.session_dir)
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished);
    assert!(!state.processes[0].terminated);
    // On Unix the windows' close request (SIGTERM) ended the clients first.
    assert!(
        state.processes[1..]
            .iter()
            .all(|process| process.terminated || (!cfg!(windows) && process.role == "client"))
    );
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("Ended the Job Object"))
    );
    assert!(!plan.session_dir.join("server-stopped").exists());
}

#[test]
fn outputs_changed_after_planning_are_refused_by_the_host() {
    let setup = Setup::ready_to_launch("port-late-change");
    let plan = plan(&setup, quick()).unwrap();
    let client = setup.runtime_dir().join(port_fixture::OUTPUTS[1]);
    let mut bytes = fs::read(&client).unwrap();
    bytes.push(1);
    fs::write(&client, bytes).unwrap();
    assert_eq!(code(start(&setup, &plan)), "RUNTIME_CHANGED");
    let state = final_state(&plan);
    assert!(state.processes.is_empty(), "nothing started");
}

// --- lobby host (JF2; JA7) ---------------------------------------------------

fn plan_host(setup: &Setup, lan: Ipv4Addr) -> Result<SessionPlan> {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::LobbyHost { lan },
        quick(),
    )
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_playtest_record_from_a_previous_pin_can_be_read_but_not_started() {
    use nosblox_core::ports::playtest::Role;

    let mut setup = Setup::new("previous-playtest-pin");
    setup.package.port.as_mut().unwrap().runtime.rev =
        "b135b2fab0322575ee4f1292534410cbe1982e72".into();
    setup.build();
    setup.approve();
    setup.assets();
    let (role, lan) = if cfg!(windows) {
        (Role::Host, Ipv4Addr::new(192, 168, 1, 10))
    } else {
        (Role::Guest, Ipv4Addr::LOCALHOST)
    };
    let mut plan = plan_host(&setup, lan).unwrap();
    plan.playtest = Some(role);
    fs::create_dir_all(&plan.session_dir).unwrap();
    fs::write(
        plan.session_dir.join("plan.json"),
        serde_json::to_vec(&plan).unwrap(),
    )
    .unwrap();
    let record = session::load_plan(&setup.data, &plan.session_dir).unwrap();
    assert_eq!(record.rev, plan.rev);
    assert_eq!(code(start(&setup, &plan)), "PLAYTEST_CONTRACT");
    assert_eq!(
        code(session::host_session(&setup.data, &plan.session_dir)),
        "PLAYTEST_CONTRACT"
    );
    assert!(!plan.session_dir.join("state.json").exists());
}

#[test]
fn the_lobby_host_plan_binds_the_lan_address_and_holds_no_secret() {
    let setup = Setup::ready_to_launch("host-plan");
    let lan: Ipv4Addr = "192.168.1.10".parse().unwrap();
    let plan = plan_host(&setup, lan).unwrap();
    assert_eq!(plan.kind, SessionKind::LobbyHost);
    assert!(
        plan.server
            .args
            .windows(2)
            .any(|w| w == ["--bind", "192.168.1.10:0"])
    );
    assert!(
        plan.server
            .args
            .windows(2)
            .any(|w| w == ["--wait-clients", "0"])
    );
    let lobby = plan.lobby.as_ref().unwrap();
    assert_eq!(lobby.bind, lan);
    for (file, name) in [
        (&lobby.host_token_file, "lobby-host.token"),
        (&lobby.join_code_file, "join-code.token"),
        (&lobby.invite_file, "join-invite.json"),
        (&lobby.connected_file, "client-a-connected.json"),
    ] {
        assert_eq!(*file, plan.session_dir.join(name));
    }
    let server = |flag: &str| {
        plan.server
            .args
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
            .unwrap()
    };
    assert_eq!(
        Path::new(&server("--join-token-file")),
        lobby.join_code_file
    );
    assert_eq!(
        Path::new(&server("--lobby-host-token-file")),
        lobby.host_token_file
    );
    assert_eq!(plan.clients.len(), 1, "one window");
    assert!(plan.clients[0].args.contains(&"--frontend".to_owned()));
    assert!(!plan.clients[0].args.contains(&"--join-only".to_owned()));
    assert_eq!(plan.userinfo.len(), 1);
    assert_eq!(plan.userinfo[0].name, "Host");
    assert_eq!(
        plan.probe.as_ref().unwrap().args,
        ["--protocol-version"],
        "the probe runs before the server"
    );
    let text = plan.describe().join("\n");
    assert!(text.contains("192.168.1.10"), "{text}");
    assert!(!text.contains(&plan.shutdown_token));
    // A Play plan still carries no lobby, probe or secret file.
    let play = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        quick(),
    )
    .unwrap();
    assert!(play.lobby.is_none() && play.probe.is_none() && play.join.is_none());
    for bad in ["8.8.8.8", "169.254.1.1", "100.64.0.1", "0.0.0.0"] {
        assert_eq!(
            plan_host(&setup, bad.parse().unwrap()).unwrap_err().code,
            "LAN_ADDRESS",
            "{bad}"
        );
    }
    assert!(!setup.layout().sessions_dir().exists());
}

#[test]
fn a_receipt_whose_lobby_recipe_differs_is_drift() {
    let setup = Setup::ready_to_launch("host-drift");
    let mut receipt = port_fixture::receipt();
    let argv = receipt["launch"]["roles"]["server_lobby_host"]["argv"]
        .as_array_mut()
        .unwrap();
    let bind = argv.iter().position(|arg| arg == "{bind}").unwrap();
    argv[bind] = "0.0.0.0:28960".into();
    port_fixture::write_receipt(&setup.layout().assets_dir(), &receipt);
    assert_eq!(
        plan_host(&setup, Ipv4Addr::LOCALHOST).unwrap_err().code,
        "PORT_CONTRACT_DRIFT"
    );
    let mut receipt = port_fixture::receipt();
    receipt["launch"]["roles"]["joiner_preflight"]["argv"] =
        serde_json::json!(["--protocol-version", "--verbose"]);
    port_fixture::write_receipt(&setup.layout().assets_dir(), &receipt);
    assert_eq!(
        plan_host(&setup, Ipv4Addr::LOCALHOST).unwrap_err().code,
        "PORT_CONTRACT_DRIFT"
    );
}

/// The lobby host's session as a thread; returns the plan and its launch report.
fn start_host(setup: &Setup) -> (SessionPlan, LaunchReport) {
    let plan = plan_host(setup, Ipv4Addr::LOCALHOST).unwrap();
    let report = start(setup, &plan).unwrap();
    (plan, report)
}

fn no_secret_files(dir: &Path) {
    for name in secret::SECRET_FILES {
        assert!(!dir.join(name).exists(), "{name} left in {}", dir.display());
    }
}

#[test]
fn the_lobby_host_runs_verify_tokens_probe_server_window_then_invite() {
    let setup = Setup::ready_to_launch("host-run");
    let (plan, report) = start_host(&setup);
    let lobby = plan.lobby.clone().unwrap();
    assert!(report.server.starts_with("127.0.0.1:"), "{}", report.server);
    assert!(!report.server.ends_with(":0"));
    let state = session::read_state(&plan.session_dir).unwrap().unwrap();
    assert_eq!(
        state
            .processes
            .iter()
            .map(|process| process.role.as_str())
            .collect::<Vec<_>>(),
        [
            "prepare-verify",
            "protocol-probe",
            "server-lobby-host",
            "client-lobby-host"
        ]
    );
    // The server found both secret files when it started, and bound <ip>:0.
    assert!(plan.session_dir.join("server-tokens-ok").exists());
    let args = fs::read_to_string(plan.session_dir.join("server-args.txt")).unwrap();
    assert!(args.contains("--bind\n127.0.0.1:0\n"), "{args}");
    for file in [
        &lobby.host_token_file,
        &lobby.join_code_file,
        &lobby.invite_file,
        &plan.userinfo[0].path,
    ] {
        secret::check_user_only(file).unwrap();
    }
    let join_code = fs::read_to_string(&lobby.join_code_file).unwrap();
    assert!(secret::valid_join_code(&join_code));
    let token = fs::read_to_string(&lobby.host_token_file).unwrap();
    assert!(
        token.len() == 32
            && token
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    // port-invite while the server runs.
    let invite = session::port_invite(&setup.package, &setup.data).unwrap();
    let value = serde_json::to_value(&invite).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "schema": "nosblox-port-invite/v1",
            "sessionId": plan.session_id,
            "rev": setup.rev(),
            "prepared": plan.prepared_digest,
            "invite": {"schema": "t6-join-invite/v1", "address": report.server, "code": join_code, "protocol": 43}
        })
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&lobby.invite_file).unwrap())
            .unwrap(),
        value["invite"]
    );
    // The window's marker opens the lobby.
    wait_until("lobby open", 10_000, || {
        session::port_status(&setup.package, &setup.data, None)
            .unwrap()
            .session
            .host
            .is_some_and(|host| host.lobby_open)
    });
    let status = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert_eq!(
        serde_json::to_value(&status.session).unwrap(),
        serde_json::json!({"running": true, "id": plan.session_id, "kind": "host", "address": report.server, "host": {"lobbyOpen": true}, "join": null, "codeScan": null, "connection": null, "lobby": null})
    );
    // The code is nowhere but the three secret files: not in the plan, state, logs,
    // launch file, describe() or the launch report.
    for path in port_fixture::all_files(&plan.session_dir) {
        let name = path.file_name().unwrap().to_str().unwrap();
        if secret::SECRET_FILES.contains(&name) && path.parent() == Some(plan.session_dir.as_path())
        {
            continue;
        }
        // Windows enforces the host's lifetime lock on reads, even at EOF.
        // It can hold no code when the file itself is empty.
        #[cfg(windows)]
        if path == plan.session_dir.join("host.lock") {
            assert_eq!(fs::metadata(&path).unwrap().len(), 0);
            continue;
        }
        assert!(
            !port_fixture::holds_code(&fs::read(&path).unwrap(), &join_code),
            "{} holds the code",
            path.display()
        );
    }
    assert!(!port_fixture::holds_code(
        plan.describe().join("\n").as_bytes(),
        &join_code
    ));
    assert!(!port_fixture::holds_code(
        format!("{report:?}").as_bytes(),
        &join_code
    ));
    assert!(
        !format!("{invite:?}").contains(&join_code),
        "Debug redacts the code"
    );

    let stopped = session::stop(&setup.package, &setup.data).unwrap();
    let exits: Vec<_> = stopped
        .exits
        .iter()
        .map(|exit| (exit.role.as_str(), exit.code))
        .collect();
    assert_eq!(
        exits,
        [
            ("prepare-verify", Some(0)),
            ("protocol-probe", Some(0)),
            ("server-lobby-host", Some(0)),
            ("client-lobby-host", Some(port_fixture::stopped_window(0)))
        ]
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished);
    assert!(state.lobby_open);
    assert_eq!(state.code_scan.as_deref(), Some("clean"));
    no_secret_files(&plan.session_dir);
    let after = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert!(!after.session.running);
    assert_eq!(after.session.code_scan.as_deref(), Some("clean"));
    assert_eq!(
        code(session::port_invite(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
    assert!(
        fs::read_to_string(plan.session_dir.join("session.log"))
            .unwrap()
            .contains("codeScan: clean")
    );
}

/// JA7 negative control: a window that prints the code is found by the scan.
#[test]
fn a_host_window_that_prints_the_code_is_found_by_the_scan() {
    let setup = Setup::ready_to_launch("host-leak");
    setup.behave("client-leak-code");
    let (plan, _) = start_host(&setup);
    // `start` returns once the window is spawned, not once it ran. The fixture prints
    // the code before it writes its connected marker, so wait for the open lobby:
    // stopping earlier can end the window before it printed anything (seen on macOS:
    // empty window log, exit 143 from the stop's SIGTERM), and then there is nothing
    // to find.
    wait_until("lobby open", 10_000, || {
        session::read_state(&plan.session_dir)
            .unwrap()
            .is_some_and(|state| state.lobby_open)
    });
    session::stop(&setup.package, &setup.data).unwrap();
    let state = final_state(&plan);
    assert_eq!(
        state.code_scan.as_deref(),
        Some("found: logs/client-lobby-host-1.stdout.log")
    );
    no_secret_files(&plan.session_dir);
}

#[test]
fn lobby_readiness_on_another_ip_or_port_0_is_refused() {
    for behavior in ["ready-wrong-ip", "ready-port-0"] {
        let setup = Setup::ready_to_launch("host-ready-address");
        setup.behave(behavior);
        let plan = plan_host(&setup, Ipv4Addr::LOCALHOST).unwrap();
        let error = start(&setup, &plan).unwrap_err();
        assert_eq!(
            error.code, "READINESS_ADDRESS",
            "{behavior}: {}",
            error.message
        );
        let state = final_state(&plan);
        assert_eq!(
            roles(&state),
            [
                ("prepare-verify", Some(0)),
                ("protocol-probe", Some(0)),
                ("server-lobby-host", Some(0))
            ],
            "{behavior}: no window; the server stopped in order"
        );
        assert!(!plan.launch_file.exists());
        assert!(!plan.lobby.as_ref().unwrap().invite_file.exists());
        assert_eq!(state.code_scan.as_deref(), Some("clean"));
        no_secret_files(&plan.session_dir);
    }
}

#[test]
fn a_bad_protocol_probe_stops_the_host_before_the_server() {
    let setup = Setup::ready_to_launch("host-probe");
    setup.behave("probe-garbage");
    let plan = plan_host(&setup, Ipv4Addr::LOCALHOST).unwrap();
    assert_eq!(code(start(&setup, &plan)), "PROTOCOL_PROBE_FAILED");
    let state = final_state(&plan);
    assert_eq!(
        roles(&state),
        [("prepare-verify", Some(0)), ("protocol-probe", Some(0))]
    );
    no_secret_files(&plan.session_dir);
}

#[test]
fn closing_the_host_window_ends_the_session() {
    let setup = Setup::ready_to_launch("host-close");
    setup.behave("host-window-close");
    let (plan, _) = start_host(&setup);
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished, "{:?}", state.error);
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("host window closed"))
    );
    assert_eq!(
        fs::read(plan.session_dir.join("server-stopped")).unwrap(),
        b"orderly",
        "nosblox wrote the shutdown file"
    );
    assert!(plan.shutdown_file.is_file());
    assert!(!state.stop_requested);
    assert_eq!(state.code_scan.as_deref(), Some("clean"));
    no_secret_files(&plan.session_dir);
}

/// JF7: a host window left on its main menu never sees its server stop. Stop asks the
/// session's windows to close, so it ends at once with code 0 instead of being ended
/// with the Job after the grace period.
#[test]
fn stop_closes_a_host_window_that_never_saw_its_server_stop() {
    let setup = Setup::ready_to_launch("host-menu-window");
    setup.behave("menu-window");
    let (plan, _) = start_host(&setup);
    // The fixture writes its connected marker once its window exists.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !session::read_state(&plan.session_dir)
        .unwrap()
        .is_some_and(|state| state.lobby_open)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the window never opened"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let started = std::time::Instant::now();
    session::stop(&setup.package, &setup.data).unwrap();
    let elapsed = started.elapsed();
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished, "{:?}", state.error);
    let window = state
        .processes
        .iter()
        .find(|process| process.role == "client-lobby-host")
        .unwrap();
    assert_eq!(
        window.exit_code,
        Some(port_fixture::stopped_window(0)),
        "{:?}",
        state.notes
    );
    assert!(!window.terminated, "{:?}", state.notes);
    assert!(
        elapsed < Duration::from_millis(plan.stop_grace_ms / 2),
        "stop took {elapsed:?}"
    );
    assert!(
        !state.notes.iter().any(|note| note.contains("grace period")),
        "{:?}",
        state.notes
    );
    no_secret_files(&plan.session_dir);
}

#[test]
fn port_invite_needs_a_running_lobby_host() {
    let setup = Setup::ready_to_launch("host-invite-refuse");
    assert_eq!(
        code(session::port_invite(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
    let play = plan(&setup, quick()).unwrap();
    start(&setup, &play).unwrap();
    assert_eq!(
        code(session::port_invite(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING",
        "a Play session has no invite"
    );
    session::stop(&setup.package, &setup.data).unwrap();
}

/// "The next launch or stop deletes these files in any ended session a crash left
/// behind"; a session folder that is still starting (no state) is left alone.
#[test]
fn the_next_launch_or_stop_deletes_secrets_a_crash_left_behind() {
    let setup = Setup::ready_to_launch("host-stale");
    let (ended, _) = start_host(&setup);
    session::stop(&setup.package, &setup.data).unwrap();
    final_state(&ended);
    let starting = setup.layout().sessions_dir().join("1-1-1");
    fs::create_dir_all(&starting).unwrap();
    for dir in [&ended.session_dir, &starting] {
        for name in secret::SECRET_FILES {
            fs::write(dir.join(name), b"left by a crash").unwrap();
        }
    }
    assert_eq!(
        code(session::stop(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
    no_secret_files(&ended.session_dir);
    for name in secret::SECRET_FILES {
        assert!(
            starting.join(name).exists(),
            "a starting folder keeps {name}"
        );
    }
    for name in secret::SECRET_FILES {
        fs::write(ended.session_dir.join(name), b"left by a crash").unwrap();
    }
    let play = plan(&setup, quick()).unwrap();
    start(&setup, &play).unwrap();
    no_secret_files(&ended.session_dir);
    session::stop(&setup.package, &setup.data).unwrap();
}

#[test]
fn secret_files_have_fixed_names_in_the_session_folder() {
    let mut setup = Setup::ready_to_launch("host-fixed-names");
    let roles = &mut setup.package.port.as_mut().unwrap().roles;
    let server = roles
        .iter_mut()
        .find(|role| role.id == "server-lobby-host")
        .unwrap();
    let at = server
        .args
        .iter()
        .position(|arg| arg == "--join-token-file")
        .unwrap();
    server.args[at + 1] = "{session_dir}/other.token".into();
    let error = plan_host(&setup, Ipv4Addr::LOCALHOST).unwrap_err();
    assert_eq!(error.code, "PORT_CONTRACT", "{}", error.message);
    assert!(
        error.message.contains("join-code.token"),
        "{}",
        error.message
    );
}

/// `port-invite` answers only while the lobby server runs, not while its window
/// outlives it.
#[test]
fn port_invite_refuses_once_the_lobby_server_exited() {
    let setup = Setup::ready_to_launch("host-server-gone");
    setup.behave("crash-after-ready");
    let (plan, _) = start_host(&setup);
    wait_until("lobby server exited", 10_000, || {
        session::read_state(&plan.session_dir)
            .ok()
            .flatten()
            .is_some_and(|state| state.processes[2].exit_code.is_some())
    });
    assert!(
        session::port_status(&setup.package, &setup.data, None)
            .unwrap()
            .session
            .running,
        "the window still runs"
    );
    assert_eq!(
        code(session::port_invite(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
    let state = final_state(&plan);
    assert_eq!(state.error.unwrap().code, "SERVER_EXITED");
    no_secret_files(&plan.session_dir);
}

/// The lobby opens only on a connected marker that names this session's server.
#[test]
fn a_host_window_marker_for_another_server_does_not_open_the_lobby() {
    let setup = Setup::ready_to_launch("host-marker-other");
    setup.behave("host-marker-other");
    let (plan, _) = start_host(&setup);
    let marker = plan.lobby.as_ref().unwrap().connected_file.clone();
    wait_until("host window marker", 10_000, || marker.is_file());
    // Several supervisor polls after the marker appeared.
    std::thread::sleep(Duration::from_millis(1500));
    let status = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert!(
        !status.session.host.unwrap().lobby_open,
        "a marker naming another server opened the lobby"
    );
    session::stop(&setup.package, &setup.data).unwrap();
    let state = final_state(&plan);
    assert!(!state.lobby_open);
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("names another server")),
        "{:?}",
        state.notes
    );
    no_secret_files(&plan.session_dir);
}

/// `port-invite` returns the invite file only when it names the running server.
#[test]
fn port_invite_refuses_an_invite_file_that_names_another_server() {
    let setup = Setup::ready_to_launch("host-invite-other");
    let (plan, report) = start_host(&setup);
    let invite = session::port_invite(&setup.package, &setup.data).unwrap();
    assert_eq!(
        invite.invite.address().to_string(),
        report.server,
        "control: the written invite matches"
    );
    let file = plan.lobby.as_ref().unwrap().invite_file.clone();
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let port = invite.invite.address().port();
    doc["address"] = format!("127.0.0.2:{port}").into();
    fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_eq!(
        code(session::port_invite(&setup.package, &setup.data)),
        "SESSION_RECORD"
    );
    session::stop(&setup.package, &setup.data).unwrap();
    final_state(&plan);
    no_secret_files(&plan.session_dir);
}

// --- in-game names (SD12, 2026-11-30) ----------------------------------------

/// The player's nosblox name is untrusted text: printable ASCII only, no `\`, `"` or
/// `^`, whitespace collapsed, trimmed, at most 24 characters; idempotent.
#[test]
fn player_names_are_cleaned_to_printable_ascii_and_bounded() {
    for (raw, expected) in [
        ("PC 1", Some("PC 1")),
        ("  Mac\t\n24GB  ", Some("Mac 24GB")),
        ("Mac   8GB", Some("Mac 8GB")),
        (r#"a"b\c^7d"#, Some("abc7d")),
        ("Zoë 🎮", Some("Zo")),
        ("\u{7}\u{1b}[31mRed", Some("[31mRed")),
        ("   ", None),
        ("^\"\\", None),
        ("", None),
        (
            "abcdefghijklmnopqrstuvwxyz",
            Some("abcdefghijklmnopqrstuvwx"),
        ),
        // The cut lands on a space: no trailing space survives.
        (
            "abcdefghijklmnopqrstuvw xyz",
            Some("abcdefghijklmnopqrstuvw"),
        ),
        ("Host", Some("Host")),
        ("Guest", Some("Guest")),
    ] {
        let cleaned = session::player_name(raw);
        assert_eq!(cleaned.as_deref(), expected, "{raw:?}");
        if let Some(cleaned) = cleaned {
            assert_eq!(session::player_name(&cleaned), Some(cleaned.clone()));
            assert!(cleaned.len() <= session::MAX_PLAYER_NAME_CHARS);
        }
    }
}

/// Seat a takes the player's name and seat b stays Guest; an unusable name keeps
/// the seat name. The clients read the cleaned name from their userinfo files.
#[test]
fn the_player_name_reaches_seat_a_and_an_unusable_one_keeps_the_seat_name() {
    let setup = Setup::ready_to_launch("player-name");
    let names = |plan: &SessionPlan| {
        plan.userinfo
            .iter()
            .map(|file| file.name.clone())
            .collect::<Vec<_>>()
    };
    let unnamed = plan(&setup, quick()).unwrap();
    assert_eq!(
        names(&unnamed.clone().with_player_name(None)),
        ["Host", "Guest"]
    );
    assert_eq!(
        names(&unnamed.with_player_name(Some(r#" ^"\ "#))),
        ["Host", "Guest"]
    );
    let plan = plan(&setup, quick())
        .unwrap()
        .with_player_name(Some(" Mac\t24GB\" "));
    assert_eq!(names(&plan), ["Mac 24GB", "Guest"]);
    start(&setup, &plan).unwrap();
    wait_until("both clients read their userinfo", 10_000, || {
        let copies = port_fixture::session_files(&plan.session_dir, ".userinfo.txt");
        copies.len() == 2
            && copies
                .iter()
                .all(|path| fs::metadata(path).is_ok_and(|m| m.len() > 0))
    });
    let mut seen: Vec<serde_json::Value> =
        port_fixture::session_files(&plan.session_dir, ".userinfo.txt")
            .iter()
            .map(|path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap())
            .collect();
    seen.sort_by_key(|value| value["name"].as_str().unwrap().to_owned());
    assert_eq!(
        seen,
        [
            serde_json::json!({"schema": "t6-userinfo/v1", "name": "Guest"}),
            serde_json::json!({"schema": "t6-userinfo/v1", "name": "Mac 24GB"})
        ]
    );
    session::stop(&setup.package, &setup.data).unwrap();
    final_state(&plan);
}

/// `load_plan` accepts only clean names: an older plan's Host and Guest stay valid; a
/// name the cleaner would change is refused.
#[test]
fn a_plan_with_an_unclean_name_is_refused_and_old_seat_names_stay_valid() {
    let setup = Setup::ready_to_launch("player-name-plan");
    let plan = plan(&setup, quick())
        .unwrap()
        .with_player_name(Some("PC 1"));
    start(&setup, &plan).unwrap();
    let file = plan.session_dir.join("plan.json");
    let original = fs::read(&file).unwrap();
    let with_name = |name: &str| {
        let mut doc: serde_json::Value = serde_json::from_slice(&original).unwrap();
        doc["userinfo"][0]["name"] = name.into();
        fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
        session::load_plan(&setup.data, &plan.session_dir)
    };
    for name in ["PC 1", "Host", "Guest", "Mac 24GB"] {
        assert!(with_name(name).is_ok(), "{name:?}");
    }
    let long = "x".repeat(session::MAX_PLAYER_NAME_CHARS + 1);
    for name in [
        "",
        " Host",
        "Host ",
        "a  b",
        "say \"hi\"",
        r"a\b",
        "^1Red",
        "Zoë",
        "a\tb",
        &long,
    ] {
        assert_eq!(code(with_name(name)), "SESSION_RECORD", "{name:?}");
    }
    fs::write(&file, &original).unwrap();
    session::stop(&setup.package, &setup.data).unwrap();
    final_state(&plan);
}
