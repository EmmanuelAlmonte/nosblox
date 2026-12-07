//! In-game invites (ports-m4.md SD15; BO2Rust `docs/designs/ingame-invites.md` 2):
//! nosblox mirrors offers into `control/invites.json` and takes the window's
//! `control/answer-<seq>.json`. The control folder exists from the lobby host's start,
//! is never created by this path, and goes with the secrets at the end, covered by the
//! code scan. Fake binaries over real loopback sockets and temp folders only.
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        control::{self, SwitchRequest},
        ingame::{
            self, AnswerKind, FALLBACK_NAME, INVITES_FILE, OfferRequest, OfferState, Written,
        },
        join::JoinRequest,
        secret,
        session::{self, Phase, SessionPlan, SessionRequest, SessionState, Timeouts},
    },
};
use port_fixture::{Setup, wait_until};
use std::{
    fs,
    net::Ipv4Addr,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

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

fn play(setup: &Setup) -> (SessionPlan, session::PortInvite) {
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
    (plan, invite)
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

fn control_dir(plan: &SessionPlan) -> std::path::PathBuf {
    plan.session_dir.join(secret::CONTROL_DIR)
}

fn offer(id: &str, from: &str, server: Option<&str>) -> OfferRequest {
    OfferRequest {
        id: id.into(),
        from: from.into(),
        state: OfferState::Offered,
        error: None,
        server: server.map(str::to_owned),
    }
}

fn answer(plan: &SessionPlan, seq: u32, invite: &str, kind: &str) {
    fs::write(
        control_dir(plan).join(format!("answer-{seq}.json")),
        format!(
            r#"{{"schema":"bo2rust-client-invite-answer/v1","seq":{seq},"invite":"{invite}","answer":"{kind}"}}"#
        ),
    )
    .unwrap();
}

#[test]
fn concurrent_exchanges_publish_once_and_claim_a_window_answer_once() {
    let me = Setup::ready_to_launch("ig-exchange-race");
    let (plan, _) = play(&me);
    let offers = [offer("invite-race", "A friend", None)];
    let exchange = |requested: Option<&[OfferRequest]>| {
        ingame::ingame(&me.package, &me.data, requested).unwrap()
    };
    let race = std::sync::Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let write = || {
            race.wait();
            exchange(Some(&offers))
        };
        let a = scope.spawn(write);
        let b = scope.spawn(write);
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_ne!(first.written, second.written);
    assert_eq!(first.revision, second.revision);
    assert_eq!(
        ingame::read_invites(&plan.session_dir).unwrap().invites[0].id,
        "invite-race"
    );

    let pending = control_dir(&plan).join("answer-1.json.tmp");
    fs::write(&pending, b"partial").unwrap();
    assert!(exchange(None).answers.is_empty());
    assert!(pending.exists());
    fs::remove_file(pending).unwrap();
    fs::write(
        plan.session_dir.join("fixture-invite-press.txt"),
        b"1 invite-race join\n",
    )
    .unwrap();
    let final_answer = control_dir(&plan).join("answer-1.json");
    wait_until("fake window answers the published offer", 5_000, || {
        final_answer.exists()
    });
    let race = std::sync::Barrier::new(2);
    let answers = std::thread::scope(|scope| {
        let read = || {
            race.wait();
            exchange(None).answers
        };
        let a = scope.spawn(read);
        let b = scope.spawn(read);
        [a.join().unwrap(), b.join().unwrap()].concat()
    });
    assert_eq!(answers.len(), 1);
    assert_eq!(
        (answers[0].invite.as_str(), answers[0].answer),
        ("invite-race", AnswerKind::Join)
    );
    assert!(exchange(None).answers.is_empty());
    session::stop(&me.package, &me.data).unwrap();
    assert_eq!(final_state(&plan).code_scan.as_deref(), Some("clean"));
    assert!(!control_dir(&plan).exists());
}

#[test]
fn offers_and_answers_round_trip_while_the_window_runs() {
    let friend = Setup::ready_to_launch("ig-friend");
    let me = Setup::ready_to_launch("ig-me");
    let (_, friend_invite) = play(&friend);
    let (plan, my_invite) = play(&me);
    let own_code = my_invite.invite.code().to_owned();

    // The folder is there before any switch; nothing is offered yet.
    let first = ingame::ingame(&me.package, &me.data, None).unwrap();
    assert!(first.control);
    assert_eq!((first.written, first.revision), (false, None));
    assert!(first.answers.is_empty() && first.offered.is_empty());
    assert_eq!(first.session_id, plan.session_id);

    let friend_server = friend_invite.invite.address().to_string();
    let offers = vec![
        offer("inv-a", "Mac 24GB", Some(&friend_server)),
        offer("inv-b", "Zoë", None),
        // A friend can name themselves after this lobby's own code: never written.
        offer("inv-c", &own_code, None),
    ];
    let wrote = ingame::ingame(&me.package, &me.data, Some(&offers)).unwrap();
    assert!(wrote.written);
    assert_eq!(wrote.offered, ["inv-a", "inv-b", "inv-c"]);
    let doc = ingame::read_invites(&plan.session_dir).unwrap();
    assert_eq!(Some(doc.revision), wrote.revision);
    let names: Vec<&str> = doc.invites.iter().map(|o| o.from.as_str()).collect();
    assert_eq!(names, ["Mac 24GB", FALLBACK_NAME, FALLBACK_NAME]);
    let path = control_dir(&plan).join(INVITES_FILE);
    secret::check_user_only(&path).unwrap();
    assert!(!port_fixture::holds_code(
        &fs::read(&path).unwrap(),
        &own_code
    ));
    assert!(!control_dir(&plan).join("invites.json.tmp").exists());

    // The same offers again: no write, same revision. A change: a higher revision.
    let same = ingame::ingame(&me.package, &me.data, Some(&offers)).unwrap();
    assert_eq!((same.written, same.revision), (false, wrote.revision));
    let fewer = ingame::ingame(&me.package, &me.data, Some(&offers[..1])).unwrap();
    assert!(fewer.written && fewer.revision > wrote.revision);

    // Answers: one valid join, one malformed, one temp file (the window's, ignored)
    // and one link (removed, never followed). Read once, deleted.
    answer(&plan, 1, "inv-a", "join");
    fs::write(control_dir(&plan).join("answer-2.json"), b"{\"seq\":2}").unwrap();
    fs::write(control_dir(&plan).join("answer-3.json.tmp"), b"partial").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path, control_dir(&plan).join("answer-4.json")).unwrap();
    let taken = ingame::ingame(&me.package, &me.data, None).unwrap();
    assert_eq!(taken.answers.len(), 1);
    assert_eq!(taken.answers[0].invite, "inv-a");
    assert_eq!(taken.answers[0].answer, AnswerKind::Join);
    assert_eq!(taken.rejected, if cfg!(unix) { 2 } else { 1 });
    for name in ["answer-1.json", "answer-2.json", "answer-4.json"] {
        assert!(
            fs::symlink_metadata(control_dir(&plan).join(name)).is_err(),
            "{name}"
        );
    }
    assert!(control_dir(&plan).join("answer-3.json.tmp").exists());
    assert!(path.exists(), "the link's target is untouched");
    assert_eq!(taken.offered, ["inv-a"]);
    assert!(
        ingame::ingame(&me.package, &me.data, None)
            .unwrap()
            .answers
            .is_empty()
    );
    // A press from before this app run (older than `answersSince`) is deleted unread.
    answer(&plan, 5, "inv-a", "join");
    answer(&plan, 6, "inv-b", "dismiss");
    let now = SystemTime::now();
    fs::File::options()
        .write(true)
        .open(control_dir(&plan).join("answer-5.json"))
        .unwrap()
        .set_modified(now - Duration::from_secs(600))
        .unwrap();
    let since = (now - Duration::from_secs(60))
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let fresh = ingame::ingame_since(&me.package, &me.data, None, Some(since)).unwrap();
    assert_eq!((fresh.answers.len(), fresh.stale), (1, 1));
    assert_eq!(fresh.answers[0].invite, "inv-b");
    assert!(!control_dir(&plan).join("answer-5.json").exists());

    // The window moves into the friend's lobby through the folder that already
    // existed: an offer for that lobby is left out; the others stay.
    let request = JoinRequest::new(
        &friend_invite.rev,
        &friend_invite.prepared,
        friend_invite.invite.clone(),
    )
    .unwrap();
    let joined = control::switch(&me.package, &me.data, SwitchRequest::Join(&request)).unwrap();
    assert_eq!(joined.code_scan.as_deref(), Some("clean"));
    let away = ingame::ingame(&me.package, &me.data, Some(&offers[..2])).unwrap();
    assert_eq!(away.offered, ["inv-b"]);
    assert_eq!(
        away.connection.and_then(|c| c.server).as_deref(),
        Some(friend_server.as_str())
    );

    // Session end: scanned clean and deleted with the folder.
    session::stop(&me.package, &me.data).unwrap();
    let ended = final_state(&plan);
    assert_eq!(ended.code_scan.as_deref(), Some("clean"));
    assert!(!control_dir(&plan).exists());
    // Nothing recreates it afterwards.
    assert_eq!(
        ingame::ingame(&me.package, &me.data, Some(&offers))
            .unwrap_err()
            .code,
        "SESSION_NOT_RUNNING"
    );
    assert!(!control_dir(&plan).exists());
}

/// The coordinator's check (2026-12-01): with the folder made at the start, a session
/// whose window never switched still has it scanned and deleted at the end; a code in
/// `invites.json` would be found by that scan.
#[test]
fn a_session_that_never_switched_still_cleans_and_scans_its_control_folder() {
    let me = Setup::ready_to_launch("ig-noswitch");
    let (plan, my_invite) = play(&me);
    ingame::ingame(&me.package, &me.data, Some(&[offer("inv-a", "Ann", None)])).unwrap();
    // A window or a bug that put the code into the offers file: the scan says so.
    let path = control_dir(&plan).join(INVITES_FILE);
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(my_invite.invite.code().as_bytes());
    fs::write(&path, bytes).unwrap();
    // The answer files are scanned too.
    fs::write(
        control_dir(&plan).join("answer-9.json"),
        my_invite.invite.code().to_ascii_lowercase(),
    )
    .unwrap();
    session::stop(&me.package, &me.data).unwrap();
    let ended = final_state(&plan);
    assert_eq!(
        ended.code_scan.as_deref(),
        Some("found: control/answer-9.json, control/invites.json")
    );
    assert!(!control_dir(&plan).exists());
}

#[test]
fn nothing_is_written_without_a_control_folder_or_a_lobby_host() {
    let dir = port_fixture::temp_root().join(format!(
        "nosblox-ig-absent-{}",
        nosblox_core::util::unique_id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let offers = ingame::normalize(&[offer("inv-a", "Ann", None)], None, &[]);
    assert_eq!(
        ingame::write_invites(&dir, &offers).unwrap(),
        Written::NoControl
    );
    assert!(ingame::take_answers(&dir, None).answers.is_empty());
    assert!(!dir.join(secret::CONTROL_DIR).exists());
    // A folder that is not user-only is refused, not written to.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let control = dir.join(secret::CONTROL_DIR);
        fs::create_dir(&control).unwrap();
        fs::set_permissions(&control, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            ingame::write_invites(&dir, &offers).unwrap_err().code,
            "SECRET_UNSAFE"
        );
        assert!(!control.join(INVITES_FILE).exists());
    }
    fs::remove_dir_all(&dir).unwrap();

    // A Play session's window cannot switch: refused, and no folder appears.
    let me = Setup::ready_to_launch("ig-play");
    assert_eq!(
        ingame::ingame(&me.package, &me.data, None)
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
        ingame::ingame(&me.package, &me.data, Some(&[offer("inv-a", "Ann", None)]))
            .unwrap_err()
            .code,
        "SWITCH_UNSUPPORTED"
    );
    assert!(!control_dir(&plan).exists());
    session::stop(&me.package, &me.data).unwrap();
    final_state(&plan);
}

#[test]
fn revisions_rise_across_restarts_and_bad_files_are_replaced() {
    let dir = port_fixture::temp_root().join(format!(
        "nosblox-ig-rev-{}",
        nosblox_core::util::unique_id()
    ));
    fs::create_dir_all(&dir).unwrap();
    secret::ensure_user_only_dir(&dir.join(secret::CONTROL_DIR)).unwrap();
    let one = ingame::normalize(&[offer("a", "Ann", None)], None, &[]);
    let two = ingame::normalize(
        &[offer("b", "Bob", None), offer("a", "Ann", None)],
        None,
        &[],
    );
    let Written::Wrote(first) = ingame::write_invites(&dir, &one).unwrap() else {
        panic!("first write")
    };
    // A revision far ahead (an earlier app's clock): the next one is still above it.
    let path = dir.join(secret::CONTROL_DIR).join(INVITES_FILE);
    let ahead = first + 10_000_000;
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace(&first.to_string(), &ahead.to_string());
    fs::write(&path, text).unwrap();
    let Written::Wrote(second) = ingame::write_invites(&dir, &two).unwrap() else {
        panic!("second write")
    };
    assert_eq!(second, ahead + 1);
    assert_eq!(
        ingame::write_invites(&dir, &two).unwrap(),
        Written::Unchanged(second)
    );
    // A malformed file is replaced by a whole one.
    fs::write(&path, b"{not json").unwrap();
    assert!(matches!(
        ingame::write_invites(&dir, &one).unwrap(),
        Written::Wrote(_)
    ));
    assert_eq!(ingame::read_invites(&dir).unwrap().invites, one);
    // A stale temp file from a crash does not block the next write.
    fs::write(path.with_file_name("invites.json.tmp"), b"old").unwrap();
    assert!(matches!(
        ingame::write_invites(&dir, &two).unwrap(),
        Written::Wrote(_)
    ));
    assert!(!path.with_file_name("invites.json.tmp").exists());
    fs::remove_dir_all(&dir).unwrap();
}
