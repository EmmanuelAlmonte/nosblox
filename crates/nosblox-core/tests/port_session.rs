//! P4.5 session supervisor on fixture executables (ports-m4.md slice 1's Play
//! session, run from the prepared folder since slice 2, JF1; JA6).
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        prepared,
        session::{
            self, LaunchReport, Phase, ReadinessExpectation, ReadyRead, SessionPlan, SessionState,
            Timeouts,
        },
    },
    util,
};
use port_fixture::{Setup, ready_doc, wait_until};
use std::{fs, path::Path, time::Duration};

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn plan(setup: &Setup, timeouts: Timeouts) -> Result<SessionPlan> {
    session::plan_launch(&setup.package, &setup.data, Some(&setup.game), timeouts)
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
        code(session::plan_launch(
            &setup.package,
            &setup.data,
            None,
            quick()
        )),
        "GAME_MISSING"
    );
    let absent = setup.root.join("absent");
    assert_eq!(
        code(session::plan_launch(
            &setup.package,
            &setup.data,
            Some(&absent),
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
fn runtime_must_exist_match_its_record_and_be_approved_and_not_revoked() {
    let setup = Setup::new("port-runtime");
    setup.assets();
    assert_eq!(code(plan(&setup, quick())), "RUNTIME_MISSING");
    setup.build();
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "NATIVE_APPROVAL_REQUIRED");
    assert!(error.message.contains("t6-session.exe"));
    setup.approve();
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
    let client = setup.runtime_dir().join("release/t6-client.exe");
    let mut bytes = fs::read(&client).unwrap();
    bytes.push(0);
    fs::write(&client, &bytes).unwrap();
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "RUNTIME_CHANGED");
    assert!(error.message.contains("release/t6-client.exe"));

    // A record that does not list exactly the manifest's outputs is refused.
    let record = setup.runtime_dir().join("runtime.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["outputs"].as_array_mut().unwrap().pop();
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(code(plan(&setup, quick())), "RUNTIME_INVALID");
}

#[test]
fn a_new_unapproved_hash_after_rebuild_needs_approval_again() {
    let setup = Setup::ready_to_launch("port-rehash");
    // Simulate a rebuild with different bytes and a matching new record.
    let dir = setup.runtime_dir();
    let mut bytes = port_fixture::fixture_bytes().to_vec();
    bytes.extend_from_slice(b"rebuilt");
    fs::write(dir.join("release/t6-client.exe"), &bytes).unwrap();
    let record = dir.join("runtime.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["outputs"][1] = serde_json::json!({"path": "release/t6-client.exe", "size": bytes.len(), "sha256": util::sha256(&bytes)});
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    let error = plan(&setup, quick()).unwrap_err();
    assert_eq!(error.code, "NATIVE_APPROVAL_REQUIRED");
    assert!(error.message.contains("t6-client.exe"));
    assert!(!error.message.contains("t6-session.exe"));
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
    let other =
        session::plan_launch(&setup.package, &setup.data, Some(&setup.game), quick()).unwrap();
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
    assert!(plan.server.exe.ends_with("release/t6-session.exe"));
    assert!(
        plan.clients
            .iter()
            .all(|c| c.exe.ends_with("release/t6-client.exe"))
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
    assert!(plan.verify.exe.ends_with("release/t6-prepare.exe"));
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
        serde_json::json!({"running": false, "id": null, "kind": null, "address": null, "join": null})
    );
    assert!(value.get("assets").is_none());
    assert!(!setup.data.join("ports").exists());

    setup.build();
    let assets = setup.assets();
    let receipt = fs::read(assets.join("prepared.json")).unwrap();
    let built = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(built.runtime.built && !built.runtime.approved);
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

fn expectation() -> ReadinessExpectation {
    ReadinessExpectation {
        world_schema: "t6-session/world-v4".into(),
        world_kind: "owned_fastfile_clipmap".into(),
        profile_sha256: util::sha256(&port_fixture::profile_bytes()),
        transform_sha256: util::sha256(port_fixture::TRANSFORM),
    }
}

fn check(document: &serde_json::Value) -> Result<std::net::SocketAddr> {
    let dir = std::env::temp_dir().join(format!("nosblox-ready-{}", util::unique_id()));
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

#[test]
fn truncated_readiness_is_pending_and_oversize_or_links_are_refused() {
    let dir = std::env::temp_dir().join(format!("nosblox-ready-{}", util::unique_id()));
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

#[cfg(windows)]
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
    wait_until("both clients read the launch file", 10_000, || {
        port_fixture::session_files(&plan.session_dir, ".seen.json").len() == 2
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
    under("/render_scene_path", "mp_raid\\scene.json");
    under("/authority_profile_path", "mp_raid\\profile.json");
    under("/coordinate_transform_path", "mp_raid\\transform.json");
    under("/weapon_source/cache_root", "cache\\zone-install");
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
    for key in env.lines() {
        assert!(
            nosblox_core::supervisor::GAME_ENVIRONMENT_ALLOWLIST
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
        serde_json::json!({"running": true, "id": plan.session_id, "kind": "play", "address": "127.0.0.1:47123", "join": null})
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
            ("client", Some(0)),
            ("client", Some(0))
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
    assert!(!after.session.running && after.session.kind.is_none());
    assert_eq!(
        code(session::stop(&setup.package, &setup.data)),
        "SESSION_NOT_RUNNING"
    );
}

/// A verify failure in the host starts no server, reports its paths and fails the launch.
#[cfg(windows)]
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
#[cfg(windows)]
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

#[cfg(windows)]
#[test]
fn a_changed_black_ops_2_file_fails_verify() {
    let setup = Setup::ready_to_launch("port-verify-install");
    let plan = plan(&setup, quick()).unwrap();
    fs::write(setup.game.join("zone/all/common_mp.ff"), b"other common").unwrap();
    let message = refused_by_verify(&setup, &plan, "PREPARED_VERIFY_FAILED");
    assert!(message.contains("zone/all/common_mp.ff"), "{message}");
}

#[cfg(windows)]
#[test]
fn verify_reporting_incomplete_fails_with_prepared_incomplete() {
    let setup = Setup::ready_to_launch("port-verify-incomplete");
    let plan = plan(&setup, quick()).unwrap();
    port_fixture::write_verify_list(&plan.assets_dir, &setup.game, "incomplete");
    let message = refused_by_verify(&setup, &plan, "PREPARED_INCOMPLETE");
    assert!(message.contains("fx.unsupported"), "{message}");
}

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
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
#[cfg(windows)]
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

#[cfg(windows)]
#[test]
fn malformed_readiness_fails_the_launch() {
    refused_readiness(
        "port-malformed",
        br#"{"schema":"t6-session/ready-v1","address":"127.0.0.1:1"}"#,
        "READINESS_MALFORMED",
    );
}

#[cfg(windows)]
#[test]
fn oversized_readiness_fails_the_launch() {
    let mut bytes = serde_json::to_vec(&ready_doc()).unwrap();
    bytes.resize(session::MAX_READY_BYTES as usize + 10, b' ');
    refused_readiness("port-oversize", &bytes, "READINESS_TOO_LARGE");
}

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
#[test]
fn readiness_timeout_stops_the_server_and_fails_the_launch() {
    let setup = Setup::ready_to_launch("port-timeout");
    setup.behave("timeout");
    let plan = plan(
        &setup,
        Timeouts {
            ready: Duration::from_millis(1500),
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

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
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

#[cfg(windows)]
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
        report.exits[1..]
            .iter()
            .all(|exit| exit.code == Some(session::TERMINATED_EXIT_CODE)),
        "{:?} {:?}",
        report.exits,
        session::read_state(&plan.session_dir)
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished);
    assert!(!state.processes[0].terminated);
    assert!(
        state.processes[1..]
            .iter()
            .all(|process| process.terminated)
    );
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("Ended the Job Object"))
    );
    assert!(!plan.session_dir.join("server-stopped").exists());
}

#[cfg(windows)]
#[test]
fn outputs_changed_after_planning_are_refused_by_the_host() {
    let setup = Setup::ready_to_launch("port-late-change");
    let plan = plan(&setup, quick()).unwrap();
    let client = setup.runtime_dir().join("release/t6-client.exe");
    let mut bytes = fs::read(&client).unwrap();
    bytes.push(1);
    fs::write(&client, bytes).unwrap();
    assert_eq!(code(start(&setup, &plan)), "RUNTIME_CHANGED");
    let state = final_state(&plan);
    assert!(state.processes.is_empty(), "nothing started");
}
