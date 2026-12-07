//! Two players with no clicks, at CLI level (docs/design/session-lifecycle.md SL6 item
//! 3; rows L1, L2, L3, L5 and L7 for the CLI and session host). Two data folders on
//! `127.0.0.1`, the real CLI and the fake game (`port_fixture`): both Play; B joins A;
//! B goes home; B joins A again with the same join details; B goes home; A joins B; A
//! goes home; both stop, B first and A last. `port-status` is checked for both players
//! after every step, and nobody's game restarts. No relay, no desktop. Two more runs
//! cover lifecycle rows L4 (a friend's lobby ends while joined: the window returns
//! home) and L12 (the player's own lobby server dies while the window is away).
#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;

use port_fixture::{Setup, wait_until};
use serde_json::{Value, json};
use std::{fs, io::Write, path::PathBuf, process::Output};

fn run(setup: &Setup, args: &[&str], stdin: &[u8]) -> Output {
    // An empty Steam root keeps the BO2 auto-detect away from this PC's Steam library.
    let steam = setup.data.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--data-dir")
        .arg(&setup.data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
        .env_remove("NOSBLOX_DIAG_DIR")
        .env_remove("NOSBLOX_DIAG_OP")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(stdin);
    drop(input);
    child.wait_with_output().unwrap()
}

fn json_of(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// One player: its fixture folders, its session and the processes that must not
/// restart.
struct Player {
    name: &'static str,
    setup: Setup,
    id: String,
    address: String,
    session: PathBuf,
    // Read only by the Unix liveness checks.
    #[cfg_attr(not(unix), allow(dead_code))]
    host_pid: u32,
    server: u32,
    window: u32,
    /// The window obeyed a control command at least once (it then writes its pid).
    switched: bool,
}

impl Player {
    /// L1, Play: a lobby host on loopback, until its lobby is open.
    fn play(name: &'static str) -> Self {
        let setup = Setup::ready_to_launch(&format!("cli-2p-{name}"));
        let hosted = json_of(&run(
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
            b"",
        ));
        let id = hosted["sessionId"].as_str().unwrap().to_owned();
        let address = hosted["address"].as_str().unwrap().to_owned();
        assert!(address.starts_with("127.0.0.1:"), "{address}");
        let session = setup.layout().sessions_dir().join(&id);
        wait_until("lobby open", 10_000, || {
            json_of(&run(&setup, &["port-status", "bo2rust", "--json"], b""))["session"]["host"]["lobbyOpen"]
                == true
        });
        let state = state(&session);
        let mut player = Self {
            name,
            setup,
            id,
            address,
            session,
            host_pid: state["host_pid"].as_u64().unwrap() as u32,
            server: 0,
            window: 0,
            switched: false,
        };
        player.server = player.pid_of("server-lobby-host");
        player.window = player.pid_of("client-lobby-host");
        player
    }

    fn pid_of(&self, role: &str) -> u32 {
        let state = state(&self.session);
        let found: Vec<&Value> = state["processes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|process| process["role"] == role)
            .collect();
        assert_eq!(found.len(), 1, "{}: one {role}: {state}", self.name);
        assert!(
            found[0]["exit_code"].is_null(),
            "{}: {role} exited: {state}",
            self.name
        );
        found[0]["pid"].as_u64().unwrap() as u32
    }

    /// The join request for this player's lobby, rebuilt from `port-invite` the way
    /// the desktop backend does (the two formats differ).
    fn join_request(&self) -> Vec<u8> {
        let invited = json_of(&run(
            &self.setup,
            &["port-invite", "bo2rust", "--json"],
            b"",
        ));
        assert_eq!(invited["sessionId"], self.id.as_str());
        assert_eq!(invited["invite"]["address"], self.address.as_str());
        serde_json::to_vec(&json!({
            "schema": "nosblox-port-join/v1",
            "rev": invited["rev"],
            "prepared": invited["prepared"],
            "invite": invited["invite"],
        }))
        .unwrap()
    }

    fn switch(&mut self, args: &[&str], stdin: &[u8]) -> Value {
        let mut all = vec!["port-switch", "bo2rust"];
        all.extend_from_slice(args);
        all.push("--json");
        let answer = json_of(&run(&self.setup, &all, stdin));
        self.switched = true;
        answer
    }

    /// `port-status` says running, lobby open, the same session and `connection`; the
    /// same server and window still run (nobody restarted).
    fn check(&self, step: &str, connection: Value) {
        let status = json_of(&run(
            &self.setup,
            &["port-status", "bo2rust", "--json"],
            b"",
        ));
        assert_eq!(
            status["session"],
            json!({"running": true, "id": self.id, "kind": "host", "address": self.address,
                "host": {"lobbyOpen": true}, "join": null, "codeScan": null,
                "connection": connection, "lobby": null}),
            "{step}: {}",
            self.name
        );
        assert_eq!(self.pid_of("server-lobby-host"), self.server, "{step}");
        assert_eq!(self.pid_of("client-lobby-host"), self.window, "{step}");
        if self.switched {
            assert_eq!(
                fs::read_to_string(self.session.join("fixture-control-pid.txt")).unwrap(),
                self.window.to_string(),
                "{step}: {}: the window that obeyed is the first one",
                self.name
            );
        }
    }

    fn stop(&self) {
        let stopped = json_of(&run(&self.setup, &["stop", "bo2rust", "--json"], b""));
        assert_eq!(stopped["stopped"], true, "{}", self.name);
        let roles: Vec<&str> = stopped["exits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|exit| exit["role"].as_str().unwrap())
            .collect();
        assert_eq!(
            roles,
            [
                "prepare-verify",
                "protocol-probe",
                "server-lobby-host",
                "client-lobby-host"
            ]
        );
    }

    /// After stop: not running, the session ended clean, no secret file anywhere in
    /// the data folder, no control folder, and no process of the session left.
    fn check_stopped(&self) {
        let status = json_of(&run(
            &self.setup,
            &["port-status", "bo2rust", "--json"],
            b"",
        ));
        assert_eq!(status["session"]["running"], false, "{}", self.name);
        assert_eq!(status["session"]["id"], self.id.as_str());
        assert_eq!(status["session"]["codeScan"], "clean", "{}", self.name);
        assert_eq!(status["session"]["connection"], Value::Null);
        assert_eq!(state(&self.session)["phase"], "finished", "{}", self.name);
        for path in port_fixture::all_files(&self.setup.data) {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                !name.ends_with(".token") && name != "join-invite.json",
                "{}: {} left behind",
                self.name,
                path.display()
            );
            assert!(
                !path.components().any(|part| part.as_os_str() == "control"),
                "{}: {} left behind",
                self.name,
                path.display()
            );
        }
        let invite = run(&self.setup, &["port-invite", "bo2rust", "--json"], b"");
        assert!(String::from_utf8_lossy(&invite.stderr).starts_with("SESSION_NOT_RUNNING:"));
        #[cfg(unix)]
        for pid in [self.server, self.window, self.host_pid] {
            wait_until("session process gone", 10_000, || !unix::alive(pid));
        }
    }
}

fn state(session: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(session.join("state.json")).unwrap()).unwrap()
}

/// Kills what a failed run leaves (each recorded process group and session host)
/// before the `Setup`s stop their sessions and remove their folders.
#[cfg(unix)]
struct Reaper(Vec<u32>);

#[cfg(unix)]
impl Drop for Reaper {
    fn drop(&mut self) {
        for pid in &self.0 {
            if unix::alive(*pid) {
                unix::kill(&format!("-{pid}"));
                unix::kill(&pid.to_string());
            }
        }
    }
}

#[cfg(unix)]
mod unix {
    /// Whether `pid` runs (a zombie counts as gone).
    pub fn alive(pid: u32) -> bool {
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let stat = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        !stat.is_empty() && !stat.starts_with('Z')
    }

    pub fn kill(target: &str) {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", target])
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[test]
fn two_players_join_go_home_rejoin_and_swap_hosts_without_restarts() {
    // 1. Both Play (L1).
    let mut a = Player::play("a");
    let mut b = Player::play("b");
    #[cfg(unix)]
    let _reaper = Reaper(vec![
        a.server, a.window, a.host_pid, b.server, b.window, b.host_pid,
    ]);
    a.check("1 play", Value::Null);
    b.check("1 play", Value::Null);

    // 2. B joins A (L2): B's window moves, B's own lobby keeps running.
    let to_a = a.join_request();
    let joined = b.switch(&["--join"], &to_a);
    assert_eq!(
        joined,
        json!({"package": "bo2rust", "sessionId": b.id, "op": "join", "seq": 1,
            "state": "admitted", "server": a.address, "own": false, "player": 1,
            "codeScan": "clean"})
    );
    // A's window has never been switched: it has reported no connection yet.
    a.check("2 B joins A", Value::Null);
    b.check(
        "2 B joins A",
        json!({"state": "remote", "server": a.address, "player": 1, "lastSeq": 1}),
    );

    // 3. B goes home (L3).
    let home = b.switch(&["--home"], b"");
    assert_eq!(
        home,
        json!({"package": "bo2rust", "sessionId": b.id, "op": "home", "seq": 2,
            "state": "admitted", "server": b.address, "own": true, "player": 0,
            "codeScan": null})
    );
    a.check("3 B home", Value::Null);
    b.check(
        "3 B home",
        json!({"state": "own", "server": b.address, "player": 0, "lastSeq": 2}),
    );

    // 4. B joins A again with the same join details (L5, CLI half).
    let again = b.switch(&["--join"], &to_a);
    assert_eq!(
        again,
        json!({"package": "bo2rust", "sessionId": b.id, "op": "join", "seq": 3,
            "state": "admitted", "server": a.address, "own": false, "player": 2,
            "codeScan": "clean"})
    );
    a.check("4 B joins A again", Value::Null);
    b.check(
        "4 B joins A again",
        json!({"state": "remote", "server": a.address, "player": 2, "lastSeq": 3}),
    );

    // 5. B goes home.
    let home = b.switch(&["--home"], b"");
    assert_eq!(
        (home["seq"].clone(), home["own"].clone()),
        (json!(4), json!(true))
    );
    a.check("5 B home", Value::Null);
    let b_home = json!({"state": "own", "server": b.address, "player": 0, "lastSeq": 4});
    b.check("5 B home", b_home.clone());

    // 6. A joins B (L7: the players swap who hosts).
    let to_b = b.join_request();
    let joined = a.switch(&["--join"], &to_b);
    assert_eq!(
        joined,
        json!({"package": "bo2rust", "sessionId": a.id, "op": "join", "seq": 1,
            "state": "admitted", "server": b.address, "own": false, "player": 1,
            "codeScan": "clean"})
    );
    a.check(
        "6 A joins B",
        json!({"state": "remote", "server": b.address, "player": 1, "lastSeq": 1}),
    );
    b.check("6 A joins B", b_home.clone());

    // 7. A goes home.
    let home = a.switch(&["--home"], b"");
    assert_eq!(
        home,
        json!({"package": "bo2rust", "sessionId": a.id, "op": "home", "seq": 2,
            "state": "admitted", "server": a.address, "own": true, "player": 0,
            "codeScan": null})
    );
    a.check(
        "7 A home",
        json!({"state": "own", "server": a.address, "player": 0, "lastSeq": 2}),
    );
    b.check("7 A home", b_home);

    // 8. Both stop, B first and A's lobby last.
    b.stop();
    a.stop();
    b.check_stopped();
    a.check_stopped();
}

fn status_of(player: &Player) -> Value {
    json_of(&run(
        &player.setup,
        &["port-status", "bo2rust", "--json"],
        b"",
    ))
}

/// L4 (session-lifecycle.md section 4), the files half: a friend's lobby ends while
/// this player's window is in it. The game takes the window home by itself (the fake
/// window does as the real one: its connection to the friend's server drops); B's own
/// lobby and window keep running, and B can then join another lobby and go home.
#[test]
fn l4_friends_lobby_ends_while_joined_and_the_window_returns_home() {
    let a = Player::play("l4-a");
    let mut b = Player::play("l4-b");
    let c = Player::play("l4-c");
    #[cfg(unix)]
    let _reaper = Reaper(vec![
        a.server, a.window, a.host_pid, b.server, b.window, b.host_pid, c.server, c.window,
        c.host_pid,
    ]);

    let joined = b.switch(&["--join"], &a.join_request());
    assert_eq!(
        (joined["state"].clone(), joined["server"].clone()),
        (json!("admitted"), json!(a.address))
    );
    b.check(
        "joined A",
        json!({"state": "remote", "server": a.address, "player": 1, "lastSeq": 1}),
    );

    // A's lobby ends. Stop returns once A's lobby server exited.
    a.stop();
    a.check_stopped();
    // Within a bounded wait the window is back in B's own lobby; no command was sent,
    // so lastSeq stays that of the join.
    let home = json!({"state": "own", "server": b.address, "player": 0, "lastSeq": 1});
    wait_until("B's window back home", 10_000, || {
        status_of(&b)["session"]["connection"] == home
    });
    // Same session, lobby still open, same server and window pid.
    b.check("A's lobby ended", home);

    // B goes on normally: it joins another lobby, then goes home.
    let joined = b.switch(&["--join"], &c.join_request());
    assert_eq!(
        joined,
        json!({"package": "bo2rust", "sessionId": b.id, "op": "join", "seq": 2,
            "state": "admitted", "server": c.address, "own": false, "player": 1,
            "codeScan": "clean"})
    );
    b.check(
        "joined C",
        json!({"state": "remote", "server": c.address, "player": 1, "lastSeq": 2}),
    );
    let home = b.switch(&["--home"], b"");
    assert_eq!(
        (home["seq"].clone(), home["own"].clone()),
        (json!(3), json!(true))
    );
    b.check(
        "home again",
        json!({"state": "own", "server": b.address, "player": 0, "lastSeq": 3}),
    );
    b.stop();
    c.stop();
    b.check_stopped();
    c.check_stopped();
}

/// L12, the new case: this player's own lobby server dies while its window is away in
/// a friend's lobby. Required: B's session ends, its secrets are deleted, status says
/// not running and no process of that session is left. A's lobby is unaffected.
#[cfg(unix)]
#[test]
fn l12_own_lobby_server_dies_while_the_window_is_away() {
    let a = Player::play("l12-a");
    let mut b = Player::play("l12-b");
    let _reaper = Reaper(vec![
        a.server, a.window, a.host_pid, b.server, b.window, b.host_pid,
    ]);
    b.switch(&["--join"], &a.join_request());
    b.check(
        "joined A",
        json!({"state": "remote", "server": a.address, "player": 1, "lastSeq": 1}),
    );

    unix::kill(&b.server.to_string());
    wait_until("B's lobby server gone", 10_000, || !unix::alive(b.server));
    // Pinned today (2026-11-30): until the stop grace (15 s) ends the Job, status still
    // says running with the lobby open and the window away; nothing claims an error.
    let during = status_of(&b)["session"].clone();
    assert_eq!(during["running"], true, "{during}");
    assert_eq!(during["host"], json!({"lobbyOpen": true}), "{during}");
    assert_eq!(during["connection"]["state"], "remote", "{during}");
    // Required: the session ends within the grace and its host exits.
    wait_until("B's session ended", 40_000, || {
        status_of(&b)["session"]["running"] == false
    });
    wait_until("B's session host exited", 10_000, || {
        !unix::alive(b.host_pid)
    });
    let after = status_of(&b)["session"].clone();
    assert_eq!(
        after,
        json!({"running": false, "id": b.id, "kind": "host", "address": b.address,
            "host": {"lobbyOpen": true}, "join": null, "codeScan": "clean",
            "connection": null, "lobby": null}),
        "B after its server died"
    );
    let ended = state(&b.session);
    assert_eq!(ended["phase"], "failed", "{ended}");
    assert_eq!(ended["error"]["code"], "SERVER_EXITED", "{ended}");
    let exits: Vec<(String, Value, Value)> = ended["processes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|process| {
            (
                process["role"].as_str().unwrap().to_owned(),
                process["exit_code"].clone(),
                process["terminated"].clone(),
            )
        })
        .collect();
    assert_eq!(
        exits[2],
        ("server-lobby-host".into(), json!(137), json!(false)),
        "{ended}"
    );
    // The window was ended by nosblox (SIGKILL); whether its exit code was collected
    // before the host exited varies (137 or null).
    assert_eq!(exits[3].0, "client-lobby-host", "{ended}");
    assert_eq!(exits[3].2, json!(true), "{ended}");
    assert!(exits[3].1.is_null() || exits[3].1 == json!(137), "{ended}");
    assert_eq!(exits.len(), 4, "{ended}");
    // Secrets and the control folder are gone; no process of B's session is left.
    for path in port_fixture::all_files(&b.setup.data) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.ends_with(".token") && name != "join-invite.json",
            "{} left behind",
            path.display()
        );
        assert!(
            !path.components().any(|part| part.as_os_str() == "control"),
            "{} left behind",
            path.display()
        );
    }
    for pid in [b.server, b.window, b.host_pid] {
        wait_until("B's process gone", 10_000, || !unix::alive(pid));
    }
    let invite = run(&b.setup, &["port-invite", "bo2rust", "--json"], b"");
    assert!(String::from_utf8_lossy(&invite.stderr).starts_with("SESSION_NOT_RUNNING:"));
    // A's lobby is unaffected; its window was never switched.
    a.check("B's server died", Value::Null);
    a.stop();
    a.check_stopped();
}
