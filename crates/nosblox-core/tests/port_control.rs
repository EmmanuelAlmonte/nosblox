//! One window, several lobbies (`bo2rust-client-control/v1`, ports-m4.md SD13 as
//! amended 2026-11-30): a running lobby host's window joins a friend's lobby, goes
//! home and leaves without any process restarting. Fake binaries over real loopback
//! sockets and temp folders only: this proves nosblox's plumbing, not BO2Rust's.
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        control::{self, ConnectionState, StatusState, SwitchOp, SwitchRequest},
        join::{JoinInvite, JoinRequest},
        secret,
        session::{self, Phase, SessionPlan, SessionRequest, SessionState, Timeouts},
    },
};
use port_fixture::{Setup, wait_until};
use std::{fs, net::Ipv4Addr, path::Path, time::Duration};

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

type Spawn = Box<dyn FnOnce(&Path) -> Result<session::HostProbe>>;

fn in_thread(setup: &Setup) -> Spawn {
    let data = setup.data.clone();
    Box::new(move |dir: &Path| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }) as session::HostProbe)
    })
}

/// Play on this PC: a lobby host on loopback, its invite, and its window's pid.
fn play(setup: &Setup) -> (SessionPlan, session::PortInvite, u32) {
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
    session::start(&plan, &setup.data, in_thread(setup)).unwrap();
    let invite = session::port_invite(&setup.package, &setup.data).unwrap();
    (plan.clone(), invite, window_pid(&plan))
}

fn state(plan: &SessionPlan) -> SessionState {
    session::read_state(&plan.session_dir).unwrap().unwrap()
}

fn window_pid(plan: &SessionPlan) -> u32 {
    state(plan)
        .processes
        .iter()
        .find(|process| process.role == "client-lobby-host")
        .unwrap()
        .pid
}

/// The friend's join request, as the desktop builds it from their descriptor.
fn request(invite: &session::PortInvite) -> JoinRequest {
    JoinRequest::new(&invite.rev, &invite.prepared, invite.invite.clone()).unwrap()
}

fn control_dir(plan: &SessionPlan) -> std::path::PathBuf {
    plan.session_dir.join(secret::CONTROL_DIR)
}

fn code_files(plan: &SessionPlan) -> Vec<String> {
    fs::read_dir(control_dir(plan))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| secret::control_code_seq(name).is_some())
                .collect()
        })
        .unwrap_or_default()
}

fn final_state(plan: &SessionPlan) -> SessionState {
    let mut found = None;
    wait_until("terminal session state", 30_000, || {
        found = session::read_state(&plan.session_dir).ok().flatten();
        found
            .as_ref()
            .is_some_and(|state| matches!(state.phase, Phase::Finished | Phase::Failed))
    });
    found.unwrap()
}

fn connection(setup: &Setup) -> Option<control::Connection> {
    session::port_status(&setup.package, &setup.data, Some(&setup.game))
        .unwrap()
        .session
        .connection
}

#[test]
fn join_home_and_leave_move_the_same_window_between_lobbies() {
    let friend = Setup::ready_to_launch("ctl-friend");
    let me = Setup::ready_to_launch("ctl-me");
    let (_, friend_invite, _) = play(&friend);
    let (plan, my_invite, pid) = play(&me);
    // Before any switch the window has reported nothing through the control folder,
    // which exists from the start (SD15), user-only and empty.
    assert_eq!(connection(&me), None);
    secret::check_user_only_dir(&control_dir(&plan)).unwrap();
    assert_eq!(fs::read_dir(control_dir(&plan)).unwrap().count(), 0);

    let joined = control::switch(
        &me.package,
        &me.data,
        SwitchRequest::Join(&request(&friend_invite)),
    )
    .unwrap();
    assert_eq!(joined.op, SwitchOp::Join);
    assert_eq!(joined.seq, 1);
    assert_eq!(joined.state, "admitted");
    assert_eq!(joined.own, Some(false));
    assert_eq!(joined.player, Some(1));
    assert_eq!(
        joined.server.as_deref(),
        Some(friend_invite.invite.address().to_string().as_str())
    );
    assert_eq!(joined.code_scan.as_deref(), Some("clean"));
    // Same window, same session: nothing restarted, and the own server still runs.
    assert_eq!(window_pid(&plan), pid);
    assert_eq!(
        fs::read_to_string(plan.session_dir.join("fixture-control-pid.txt")).unwrap(),
        pid.to_string()
    );
    assert!(
        state(&plan)
            .processes
            .iter()
            .filter(|process| matches!(
                process.role.as_str(),
                "server-lobby-host" | "client-lobby-host"
            ))
            .all(|process| process.exit_code.is_none())
    );
    // The friend's code file is gone once its status is final; the command names
    // only the file, never the code.
    assert!(code_files(&plan).is_empty());
    let command = fs::read_to_string(control_dir(&plan).join("cmd-1.json")).unwrap();
    assert!(!port_fixture::holds_code(
        command.as_bytes(),
        friend_invite.invite.code()
    ));
    assert!(
        command.contains(r#""code_file":"join-1.token""#),
        "{command}"
    );
    assert!(!control_dir(&plan).join("cmd-1.json.tmp").exists());
    let away = connection(&me).unwrap();
    assert_eq!(away.state, ConnectionState::Remote);
    assert_eq!(away.server, joined.server);
    assert_eq!(away.last_seq, 1);
    // Away: this PC's own lobby's join details wait (its invite stays valid).
    assert_eq!(
        session::port_invite(&me.package, &me.data)
            .unwrap_err()
            .code,
        "LOBBY_AWAY"
    );

    let home = control::switch(&me.package, &me.data, SwitchRequest::Home).unwrap();
    assert_eq!((home.seq, home.state.as_str()), (2, "admitted"));
    assert_eq!(home.own, Some(true));
    assert_eq!(
        home.server.as_deref(),
        Some(my_invite.invite.address().to_string().as_str())
    );
    assert_eq!(home.code_scan, None);
    assert_eq!(connection(&me).unwrap().state, ConnectionState::Own);
    assert_eq!(
        session::port_invite(&me.package, &me.data)
            .unwrap()
            .invite
            .code(),
        my_invite.invite.code()
    );

    let left = control::switch(&me.package, &me.data, SwitchRequest::Leave).unwrap();
    assert_eq!((left.seq, left.state.as_str()), (3, "left"));
    let menu = connection(&me).unwrap();
    assert_eq!((menu.state, menu.server), (ConnectionState::Menu, None));
    // Join the friend again from the menu: still the same window.
    let again = control::switch(
        &me.package,
        &me.data,
        SwitchRequest::Join(&request(&friend_invite)),
    )
    .unwrap();
    assert_eq!((again.seq, again.player), (4, Some(2)));
    assert_eq!(window_pid(&plan), pid);

    // Session end: the control folder goes with the other secrets, after the scan.
    session::stop(&me.package, &me.data).unwrap();
    let ended = final_state(&plan);
    assert_eq!(ended.code_scan.as_deref(), Some("clean"));
    assert!(!control_dir(&plan).exists());
    for name in secret::SECRET_FILES {
        assert!(!plan.session_dir.join(name).exists(), "{name}");
    }
}

#[test]
fn an_incompatible_or_own_invite_is_refused_before_any_command() {
    let friend = Setup::ready_to_launch("ctl-bad-friend");
    let me = Setup::ready_to_launch("ctl-bad-me");
    let (_, friend_invite, _) = play(&friend);
    let (plan, my_invite, _) = play(&me);
    let invite = &friend_invite.invite;
    let refused = |request: JoinRequest| {
        control::switch(&me.package, &me.data, SwitchRequest::Join(&request)).unwrap_err()
    };
    let error = refused(
        JoinRequest::new(&"0".repeat(40), &friend_invite.prepared, invite.clone()).unwrap(),
    );
    assert_eq!(error.code, "REV_MISMATCH");
    let error =
        refused(JoinRequest::new(&friend_invite.rev, &"0".repeat(64), invite.clone()).unwrap());
    assert_eq!(error.code, "PREPARED_MISMATCH");
    let other = JoinInvite::new(invite.address(), invite.code(), invite.protocol() + 1).unwrap();
    let error =
        refused(JoinRequest::new(&friend_invite.rev, &friend_invite.prepared, other).unwrap());
    assert_eq!(error.code, "DIFFERENT_BUILD");
    assert_eq!(
        error.message,
        format!(
            "protocol host={} local={}",
            invite.protocol() + 1,
            invite.protocol()
        )
    );
    let error = refused(request(&my_invite));
    assert_eq!(error.code, "OWN_LOBBY");
    // No refusal quotes the code, and none wrote a command or a code file.
    assert!(!port_fixture::holds_code(
        format!("{error}").as_bytes(),
        friend_invite.invite.code()
    ));
    assert_eq!(fs::read_dir(control_dir(&plan)).unwrap().count(), 0);
}

#[test]
fn a_failed_join_keeps_only_its_closed_code_and_deletes_the_code_file() {
    let friend = Setup::ready_to_launch("ctl-fail-friend");
    let me = Setup::ready_to_launch("ctl-fail-me");
    let (_, friend_invite, _) = play(&friend);
    let (plan, _, pid) = play(&me);
    let invite = &friend_invite.invite;
    // A wrong code: the friend's lobby refuses it.
    let mut wrong = secret::new_join_code().unwrap();
    while wrong == invite.code() {
        wrong = secret::new_join_code().unwrap();
    }
    let bad = JoinInvite::new(invite.address(), &wrong, invite.protocol()).unwrap();
    let request_bad = JoinRequest::new(&friend_invite.rev, &friend_invite.prepared, bad).unwrap();
    let error =
        control::switch(&me.package, &me.data, SwitchRequest::Join(&request_bad)).unwrap_err();
    assert_eq!(error.code, "JOIN_CODE_REJECTED");
    assert!(code_files(&plan).is_empty());
    // The friend's lobby is gone: the fixture window's status text quotes the code;
    // nosblox keeps only the code ID and its own fixed text.

    session::stop(&friend.package, &friend.data).unwrap();
    let gone = request(&friend_invite);
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&gone)).unwrap_err();
    assert_eq!(error.code, "HOST_UNREACHABLE");
    assert!(!port_fixture::holds_code(
        error.to_string().as_bytes(),
        invite.code()
    ));
    let status = control::read_status(&plan.session_dir, 2).unwrap();
    assert_eq!(status.state, StatusState::Failed);
    assert_eq!(status.failure, Some("HOST_UNREACHABLE"));
    assert!(code_files(&plan).is_empty());
    // The window is still home-able and never restarted.
    control::switch(&me.package, &me.data, SwitchRequest::Home).unwrap();
    assert_eq!(window_pid(&plan), pid);
}

/// Only the current command's fast, typed macOS errno becomes a privacy denial.
#[test]
fn a_join_macos_blocked_names_local_network_and_nothing_else_does() {
    let friend = Setup::ready_to_launch("ctl-route-friend");
    let me = Setup::ready_to_launch("ctl-route-me");
    let (_, friend_invite, _) = play(&friend);
    let (plan, _, pid) = play(&me);
    let join = request(&friend_invite);
    let blocked = if cfg!(target_os = "macos") {
        "LOCAL_NETWORK_BLOCKED"
    } else {
        "INTERNAL"
    };

    me.behave("control-route-typed");
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&join)).unwrap_err();
    assert_eq!(error.code, blocked);
    assert_eq!(
        error.message.contains("Privacy & Security > Local Network"),
        cfg!(target_os = "macos")
    );
    assert!(!port_fixture::holds_code(
        error.to_string().as_bytes(),
        friend_invite.invite.code()
    ));
    // The window's own status keeps its closed code; only nosblox's result is renamed.
    let status = control::read_status(&plan.session_dir, 1).unwrap();
    assert_eq!(status.failure, Some("INTERNAL"));
    assert_eq!((status.os_error, status.ms), (Some(65), Some(999)));
    assert!(code_files(&plan).is_empty());

    // The same errno at or above a second keeps the game's failure code.
    me.behave("control-route-typed-slow");
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&join)).unwrap_err();
    assert_eq!(error.code, "INTERNAL");

    // An English log entry without typed fields cannot classify a denial.
    me.behave("control-no-route");
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&join)).unwrap_err();
    assert_eq!(error.code, "INTERNAL");

    me.behave("control-full-lobby");
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&join)).unwrap_err();
    assert_eq!(error.code, "LOBBY_FULL");
    assert_eq!(error.message, "The friend's lobby is full");

    me.behave("");
    session::stop(&friend.package, &friend.data).unwrap();
    let error = control::switch(&me.package, &me.data, SwitchRequest::Join(&join)).unwrap_err();
    assert_eq!(error.code, "HOST_UNREACHABLE");

    // The window never restarted and can still go home.
    control::switch(&me.package, &me.data, SwitchRequest::Home).unwrap();
    assert_eq!(window_pid(&plan), pid);
}

#[test]
fn a_late_window_runs_only_the_newest_command_and_seqs_keep_rising() {
    let me = Setup::ready_to_launch("ctl-seq");
    let (plan, _, _) = play(&me);
    me.behave("control-ignore");
    for expected in [1, 2] {
        let error = control::switch_within(
            &me.package,
            &me.data,
            SwitchRequest::Leave,
            Duration::from_millis(600),
        )
        .unwrap_err();
        assert_eq!(error.code, "SWITCH_TIMEOUT", "seq {expected}");
        assert!(
            control_dir(&plan)
                .join(format!("cmd-{expected}.json"))
                .exists()
        );
    }
    // The window looks again: it runs seq 2 only and marks seq 1 superseded.
    me.behave("");
    wait_until("seq 2 answered", 10_000, || {
        control::read_status(&plan.session_dir, 2).is_some_and(|status| status.state.is_final())
    });
    assert_eq!(
        control::read_status(&plan.session_dir, 1).unwrap().state,
        StatusState::Superseded
    );
    wait_until("host published seq 2", 2_000, || {
        connection(&me).is_some_and(|view| view.last_seq == 2)
    });
    // A leftover status from an earlier switch still counts: the next seq is above it.
    fs::write(control_dir(&plan).join("status-7.json"), b"{}").unwrap();
    let home = control::switch(&me.package, &me.data, SwitchRequest::Home).unwrap();
    assert_eq!(home.seq, 8);
}

#[test]
fn only_a_running_lobby_host_can_switch() {
    let me = Setup::ready_to_launch("ctl-kind");
    assert_eq!(
        control::switch(&me.package, &me.data, SwitchRequest::Home)
            .unwrap_err()
            .code,
        "SESSION_NOT_RUNNING"
    );
    let plan = session::plan_session(
        &me.package,
        &me.data,
        Some(&me.game),
        &SessionRequest::Play,
        quick(),
    )
    .unwrap();
    session::start(&plan, &me.data, in_thread(&me)).unwrap();
    assert_eq!(
        control::switch(&me.package, &me.data, SwitchRequest::Leave)
            .unwrap_err()
            .code,
        "SWITCH_UNSUPPORTED"
    );
    assert!(!control_dir(&plan).exists());
}

#[test]
fn the_codes_scans_find_a_window_that_wrote_a_friends_code() {
    let friend = Setup::ready_to_launch("ctl-leak-friend");
    let me = Setup::ready_to_launch("ctl-leak-me");
    let (_, friend_invite, _) = play(&friend);
    let (plan, _, _) = play(&me);
    me.behave("control-leak-code");
    let joined = control::switch(
        &me.package,
        &me.data,
        SwitchRequest::Join(&request(&friend_invite)),
    )
    .unwrap();
    assert_eq!(joined.code_scan.as_deref(), Some("found: client-leak.txt"));
    // The control folder is user-only, like the secret files.
    secret::check_user_only_dir(&control_dir(&plan)).unwrap();
    // A friend's code file left by a switch that never finished is scanned for at
    // the session end too, then deleted with the folder. A friend's code whose file
    // is already gone is not known any more: the switch's own scan covered it.
    let left = secret::new_join_code().unwrap();
    secret::create_user_only(&control_dir(&plan).join("join-99.token"), left.as_bytes()).unwrap();
    fs::write(plan.session_dir.join("left-behind.txt"), &left).unwrap();
    session::stop(&me.package, &me.data).unwrap();
    let ended = final_state(&plan);
    assert_eq!(ended.code_scan.as_deref(), Some("found: left-behind.txt"));
    assert!(!control_dir(&plan).exists());
}

#[test]
fn crash_cleanup_removes_a_control_folder_left_alone() {
    let me = Setup::ready_to_launch("ctl-crash");
    let (plan, _, _) = play(&me);
    session::stop(&me.package, &me.data).unwrap();
    final_state(&plan);
    // A control folder that a crash left behind (with a code file in it).
    secret::ensure_user_only_dir(&control_dir(&plan)).unwrap();
    secret::create_user_only(
        &control_dir(&plan).join("join-3.token"),
        secret::new_join_code().unwrap().as_bytes(),
    )
    .unwrap();
    fs::write(control_dir(&plan).join("status-3.json"), b"{}").unwrap();
    assert!(session::remove_ended_secrets(&me.layout()).is_empty());
    assert!(!control_dir(&plan).exists());
}

#[test]
fn control_files_from_the_game_are_read_strictly() {
    let dir = port_fixture::temp_root().join(format!(
        "nosblox-ctl-read-{}",
        nosblox_core::util::unique_id()
    ));
    let control = dir.join(secret::CONTROL_DIR);
    fs::create_dir_all(&control).unwrap();
    let current = |text: &str| {
        fs::write(control.join("current.json"), text).unwrap();
        control::read_current(&dir)
    };
    assert_eq!(
        current(r#"{"schema":"bo2rust-client-control-current/v1","state":"remote","server":"192.168.1.20:5000","player":2,"last_seq":4}"#)
            .unwrap()
            .state,
        ConnectionState::Remote
    );
    for bad in [
        r#"{"schema":"bo2rust-client-control-current/v1","state":"remote","server":"192.168.1.20:5000","player":2,"last_seq":4,"code":"x"}"#,
        r#"{"schema":"bo2rust-client-control-current/v2","state":"own","server":"192.168.1.20:5000","player":0,"last_seq":1}"#,
        r#"{"schema":"bo2rust-client-control-current/v1","state":"away","server":null,"player":null,"last_seq":1}"#,
        r#"{"schema":"bo2rust-client-control-current/v1","state":"own","server":null,"player":0,"last_seq":1}"#,
        r#"{"schema":"bo2rust-client-control-current/v1","state":"own","server":"host:1","player":0,"last_seq":1}"#,
        r#"{"schema":"bo2rust-client-control-current/v1","state":"own""#,
    ] {
        assert_eq!(current(bad), None, "{bad}");
    }
    let status = |text: &str| {
        fs::write(control.join("status-4.json"), text).unwrap();
        control::read_status(&dir, 4)
    };
    let failed = status(r#"{"schema":"bo2rust-client-control-status/v1","seq":4,"state":"failed","server":null,"own":null,"player":null,"error":"LOBBY_FULL: 8 of 8 seats"}"#).unwrap();
    assert_eq!(failed.failure, Some("LOBBY_FULL"));
    let unknown = status(r#"{"schema":"bo2rust-client-control-status/v1","seq":4,"state":"failed","server":null,"own":null,"player":null,"error":"NEW_THING: x"}"#).unwrap();
    assert_eq!(unknown.failure, Some("INTERNAL"));
    assert_eq!(
        status(
            r#"{"schema":"bo2rust-client-control-status/v1","seq":5,"state":"left","server":null,"own":null,"player":null,"error":null}"#
        ),
        None
    );
    assert_eq!(
        status(&format!("{{\"pad\":\"{}\"}}", "x".repeat(5000))),
        None
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_host_publishes_only_valid_lobby_observations() {
    let me = Setup::ready_to_launch("ctl-lobby-view");
    let (plan, _, _) = play(&me);
    let source = plan.session_dir.join("lobby-state.json");
    let lobby = || {
        session::session_presence(&me.package, &me.data)
            .unwrap()
            .lobby
    };
    assert!(lobby().is_none());
    nosblox_core::util::atomic_write(&source,
        br#"{"schema":"t6-lobby-state/v1","phase":"lobby","max":8,"host":1,"players":[{"seat":1,"name":"Host"},{"seat":20,"name":"Guest"}]}"#,
    ).unwrap();
    wait_until("host view contains both seats", 2_000, || {
        lobby().is_some_and(|lobby| lobby.players.len() == 2 && lobby.players[1].seat == 20)
    });
    assert!(plan.session_dir.join("session-view.json").is_file());
    nosblox_core::util::atomic_write(&source,
        br#"{"schema":"t6-lobby-state/v1","phase":"lobby","max":8,"host":1,"players":[{"seat":1,"name":"^9Host"}]}"#,
    ).unwrap();
    wait_until("invalid game roster is unknown", 2_000, || {
        lobby().is_none()
    });
    session::stop(&me.package, &me.data).unwrap();
    assert!(lobby().is_none());
}
