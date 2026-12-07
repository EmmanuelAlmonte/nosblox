//! Diagnostics of a lobby host and a lobby switch (docs/design/diagnostics.md 4.7, 6):
//! the records name the session, the invite and every step, and no join code, lobby
//! host token or shutdown token reaches a diagnostics file. Fake binaries over real
//! loopback sockets and temp folders only (`port_fixture`).
//!
//! `nosblox_diag::init` is process-global, so this binary holds the only test that
//! initialises it.
mod port_fixture;

use nosblox_core::ports::{
    control::{self, SwitchRequest},
    ingame::{self, OfferRequest, OfferState},
    join::JoinRequest,
    session::{self, Phase, SessionPlan, SessionRequest, Timeouts},
};
use port_fixture::{Setup, wait_until};
use serde_json::Value;
use std::{fs, net::Ipv4Addr, path::Path, time::Duration};

const INVITE_ID: &str = "8bbff5a5c0de4e0f9a1b2c3d4e5f6071";
const OP: &str = "op-diag-test-1";

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn host_lobby(setup: &Setup) -> (SessionPlan, session::PortInvite) {
    let plan = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::LobbyHost {
            lan: Ipv4Addr::LOCALHOST,
        },
        quick(),
    )
    .unwrap();
    let data = setup.data.clone();
    session::start(&plan, &setup.data, move |dir: &Path| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }) as session::HostProbe)
    })
    .unwrap();
    let invite = session::port_invite(&setup.package, &setup.data).unwrap();
    (plan, invite)
}

fn ended(plan: &SessionPlan) {
    wait_until("terminal session state", 30_000, || {
        session::read_state(&plan.session_dir)
            .ok()
            .flatten()
            .is_some_and(|state| matches!(state.phase, Phase::Finished | Phase::Failed))
    });
}

/// Every record of every file in the diagnostics folder, and the files' raw bytes.
fn records(dir: &Path) -> (Vec<Value>, Vec<u8>) {
    let mut lines = vec![];
    let mut raw = vec![];
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let bytes = fs::read(entry.path()).unwrap();
        if entry.file_name().to_string_lossy().ends_with(".jsonl") {
            for line in String::from_utf8_lossy(&bytes).lines() {
                lines.push(serde_json::from_str::<Value>(line).unwrap());
            }
        }
        raw.extend_from_slice(&bytes);
        raw.push(b'\n');
    }
    (lines, raw)
}

fn find<'a>(records: &'a [Value], ev: &str, test: impl Fn(&Value) -> bool) -> &'a Value {
    records
        .iter()
        .find(|record| record["ev"] == ev && test(record))
        .unwrap_or_else(|| panic!("no {ev} record matched; records: {records:#?}"))
}

#[test]
fn a_lobby_host_and_a_switch_are_traced_without_any_secret() {
    let friend = Setup::ready_to_launch("diag-friend");
    let me = Setup::ready_to_launch("diag-me");
    let diag_dir = me.data.join("diagnostics");
    fs::create_dir_all(&diag_dir).unwrap();
    fs::write(
        diag_dir.join("config.json"),
        r#"{"level":"debug","host":"TEST-PC"}"#,
    )
    .unwrap();
    let used = nosblox_diag::init("test", &me.data).expect("diagnostics are on");
    assert!(
        used.starts_with(&me.data),
        "NOSBLOX_DIAG_DIR moved the diagnostics out of the test folder: {}",
        used.display()
    );
    nosblox_diag::set_op(Some(OP));

    let (friend_plan, friend_invite) = host_lobby(&friend);
    let (plan, my_invite) = host_lobby(&me);
    // Every secret of both sessions, read while they still exist.
    let mut secrets = vec![
        friend_invite.invite.code().to_owned(),
        my_invite.invite.code().to_owned(),
        friend_plan.shutdown_token.clone(),
        plan.shutdown_token.clone(),
    ];
    for lobby_plan in [&friend_plan, &plan] {
        let lobby = lobby_plan.lobby.as_ref().unwrap();
        secrets.push(fs::read_to_string(&lobby.host_token_file).unwrap());
        secrets.push(fs::read_to_string(&lobby.join_code_file).unwrap());
    }
    for secret in &secrets {
        assert!(
            secret.trim().len() >= 16,
            "fixture secret too short to test"
        );
    }

    let request = JoinRequest::new(
        &friend_invite.rev,
        &friend_invite.prepared,
        friend_invite.invite.clone(),
    )
    .unwrap()
    .with_invite_id(INVITE_ID)
    .unwrap();
    let joined = control::switch(&me.package, &me.data, SwitchRequest::Join(&request)).unwrap();
    assert_eq!((joined.seq, joined.state.as_str()), (1, "admitted"));
    let home = control::switch(&me.package, &me.data, SwitchRequest::Home).unwrap();
    assert_eq!(home.seq, 2);
    // A refused switch is recorded with its code.
    let own = JoinRequest::new(
        &my_invite.rev,
        &my_invite.prepared,
        my_invite.invite.clone(),
    )
    .unwrap();
    assert_eq!(
        control::switch(&me.package, &me.data, SwitchRequest::Join(&own))
            .unwrap_err()
            .code,
        "OWN_LOBBY"
    );

    // The trace field of the control commands (spec section 5).
    let command = |seq: u32| -> Value {
        serde_json::from_slice(
            &fs::read(
                plan.session_dir
                    .join("control")
                    .join(format!("cmd-{seq}.json")),
            )
            .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(command(1)["trace"], INVITE_ID);
    assert_eq!(command(2)["trace"], OP);

    // SD15: offers named after every secret of both sessions (a friend picks their own
    // name). `invite.offer` names the offers by ID only; no file or record holds a code.
    let offers: Vec<OfferRequest> = secrets
        .iter()
        .enumerate()
        .map(|(index, secret)| OfferRequest {
            id: format!("offer-{index}"),
            from: secret.trim().chars().take(32).collect(),
            state: OfferState::Offered,
            error: None,
            server: None,
        })
        .collect();
    let report = ingame::ingame(&me.package, &me.data, Some(&offers)).unwrap();
    assert!(report.written && report.control);
    let invites = fs::read(plan.session_dir.join("control").join("invites.json")).unwrap();
    for code in [friend_invite.invite.code(), my_invite.invite.code()] {
        assert!(
            !port_fixture::holds_code(&invites, code),
            "a code reached invites.json"
        );
    }

    session::stop(&me.package, &me.data).unwrap();
    session::stop(&friend.package, &friend.data).unwrap();
    ended(&plan);
    ended(&friend_plan);
    // The host threads publish their last record just before the terminal state.
    std::thread::sleep(Duration::from_millis(200));
    nosblox_diag::close();

    let (records, raw) = records(&used);
    let id = plan.session_id.as_str();
    for record in &records {
        for key in ["ts", "host", "comp", "pid", "seq", "lvl", "ev"] {
            assert!(!record[key].is_null(), "{key} missing: {record}");
        }
        assert_eq!(record["host"], "TEST-PC");
        assert_eq!(record["op"], OP, "{record}");
    }
    let mine = |record: &Value| record["session"] == id;
    find(&records, "session.plan", |r| mine(r) && r["ok"] == true);
    find(&records, "session.start", |r| mine(r) && r["step"] == "up");
    find(&records, "session.phase", |r| {
        mine(r) && r["phase"] == "starting"
    });
    find(&records, "session.phase", |r| {
        mine(r) && r["phase"] == "ready"
    });
    find(&records, "session.step", |r| {
        mine(r) && r["step"] == "verify" && r["ok"] == true
    });
    find(&records, "session.step", |r| {
        mine(r) && r["step"] == "probe" && r["ok"] == true
    });
    find(&records, "session.process", |r| {
        mine(r) && r["role"] == "server-lobby-host" && r["step"] == "ready"
    });
    let window = find(&records, "session.process", |r| {
        mine(r) && r["role"] == "client-lobby-host" && r["step"] == "spawned"
    });
    // `proc_pid` is the window's pid; `pid` is the writer's (the envelope).
    assert_ne!(window["proc_pid"].as_u64(), None);
    assert_ne!(window["proc_pid"], window["pid"]);
    assert!(window["exe"].as_str().unwrap().contains("t6-client"));
    let details = find(&records, "details.generate", mine);
    assert_eq!(
        details["address"],
        my_invite.invite.address().to_string().as_str()
    );
    assert_eq!(details["protocol"], my_invite.invite.protocol());
    assert_eq!(details["corr"], id);
    find(&records, "session.lobby", |r| mine(r) && r["open"] == true);
    find(&records, "session.invite", |r| mine(r) && r["ok"] == true);

    let cmd = find(&records, "switch.cmd", |r| r["switch_seq"] == 1);
    assert_eq!(cmd["corr"], INVITE_ID);
    assert_eq!(cmd["trace"], INVITE_ID);
    assert_eq!(cmd["session"], id);
    assert_eq!(cmd["op"], OP);
    // The switch kind is `switch`: a field named `op` would lose to the envelope's.
    assert_eq!(cmd["switch"], "join");
    find(&records, "switch.status", |r| {
        r["corr"] == INVITE_ID && r["switch_seq"] == 1 && r["state"] == "admitted"
    });
    find(&records, "switch.current", |r| {
        r["session"] == id && r["state"] == "remote"
    });
    let joined = find(&records, "switch.result", |r| {
        r["corr"] == INVITE_ID && r["ok"] == true && r["switch_seq"] == 1
    });
    assert_eq!(
        (&joined["op"], &joined["switch"]),
        (&OP.into(), &"join".into())
    );
    let home_cmd = find(&records, "switch.cmd", |r| r["switch_seq"] == 2);
    assert_eq!(
        (&home_cmd["corr"], &home_cmd["trace"]),
        (&id.into(), &OP.into())
    );
    assert_eq!(home_cmd["switch"], "home");
    let home_result = find(&records, "switch.result", |r| {
        r["ok"] == true && r["switch_seq"] == 2
    });
    assert_eq!(home_result["switch"], "home");
    // The refusal is a join (of my own lobby); its error fields keep the kind too.
    let refused = find(&records, "switch.result", |r| {
        r["ok"] == false && r["code"] == "OWN_LOBBY"
    });
    assert_eq!(
        (&refused["op"], &refused["switch"]),
        (&OP.into(), &"join".into())
    );
    let offered = find(&records, "invite.offer", mine);
    assert_eq!(offered["count"], secrets.len());
    assert_eq!(offered["corr"], id);
    assert!(offered.get("from").is_none() && offered.get("names").is_none());
    find(&records, "session.stop", |r| {
        r["step"] == "requested" && mine(r)
    });
    find(&records, "session.stop", |r| {
        r["step"] == "done" && r["ok"] == true && r["corr"] == id
    });
    find(&records, "session.process", |r| {
        mine(r) && r["role"] == "client-lobby-host" && r["step"] == "exited"
    });
    let last = find(&records, "session.phase", |r| {
        mine(r) && r["phase"] == "finished"
    });
    assert_eq!(last["code_scan"], "clean");
    #[cfg(windows)]
    find(&records, "firewall.check", |r| {
        r["session"] == id && r["ok"] == true && r["loopback"] == true
    });

    // Section 6: none of the secrets, in any form, in any diagnostics file.
    for secret in &secrets {
        let secret = secret.trim();
        assert!(
            !port_fixture::holds_code(&raw, secret)
                && !raw.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "a secret reached the diagnostics"
        );
    }
}
