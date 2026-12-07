//! CLI diagnostics through the real binary (docs/design/diagnostics.md 4.1, 4.7, 6, 7):
//! `app.start`/`app.exit` of each run, the session host's records under the op that
//! started it, a lobby switch traced by its invite ID, no secret in any record, and
//! `diag export` merging, filtering and sorting this machine's files with BO2Rust
//! `DIAG` lines. Fake binaries on loopback and temp folders only (`port_fixture`).
#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;

use nosblox_core::ports::session;
use port_fixture::Setup;
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const INVITE_ID: &str = "c0ffee00c0ffee00c0ffee00c0ffee00";

fn nosblox(data: &Path, op: Option<&str>, args: &[&str], stdin: &[u8]) -> Output {
    let steam = data.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_nosblox"));
    command
        .arg("--data-dir")
        .arg(data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
        .env_remove("NOSBLOX_DIAG_DIR")
        .env("NOSBLOX_DIAG", "debug")
        .env("NOSBLOX_DIAG_HOST", "PC-T")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match op {
        Some(op) => command.env("NOSBLOX_DIAG_OP", op),
        None => command.env_remove("NOSBLOX_DIAG_OP"),
    };
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(stdin);
    drop(input);
    child.wait_with_output().unwrap()
}

fn ok(output: &Output) -> &[u8] {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    &output.stdout
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(ok(output)).unwrap()
}

fn lines(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn host(setup: &Setup, op: &str) -> Value {
    json(&nosblox(
        &setup.data,
        Some(op),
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
    ))
}

#[test]
fn a_switch_is_traced_across_the_cli_and_the_session_host_without_secrets() {
    let friend = Setup::ready_to_launch("diag-cli-friend");
    let me = Setup::ready_to_launch("diag-cli-me");
    host(&friend, "op-friend-play");
    let mine = host(&me, "op-ui-play");
    let id = mine["sessionId"].as_str().unwrap().to_owned();
    let plan =
        session::load_plan(&me.data, &me.data.join("ports/bo2rust/sessions").join(&id)).unwrap();
    let lobby = plan.lobby.clone().unwrap();
    let invited = json(&nosblox(
        &friend.data,
        None,
        &["port-invite", "bo2rust", "--json"],
        b"",
    ));
    let own = json(&nosblox(
        &me.data,
        None,
        &["port-invite", "bo2rust", "--json"],
        b"",
    ));
    let secrets = [
        invited["invite"]["code"].as_str().unwrap().to_owned(),
        own["invite"]["code"].as_str().unwrap().to_owned(),
        fs::read_to_string(&lobby.host_token_file).unwrap(),
        plan.shutdown_token.clone(),
    ];
    let request = serde_json::json!({
        "schema": "nosblox-port-join/v1",
        "rev": invited["rev"],
        "prepared": invited["prepared"],
        "invite": invited["invite"],
        "inviteId": INVITE_ID,
    });
    let payload = serde_json::to_vec(&request).unwrap();
    let joined = json(&nosblox(
        &me.data,
        Some("op-ui-join"),
        &["port-switch", "bo2rust", "--join", "--json"],
        &payload,
    ));
    assert_eq!(joined["state"], "admitted");
    // The session host looks at `current.json` about every 250 ms. Wait until it has
    // logged the window in the friend's lobby before switching home: otherwise a fast
    // machine (seen on macOS: about 120 ms from admitted to home) switches back before
    // the host looks, and the host never sees `remote` at all.
    let host_log = me.data.join("diagnostics").join("session-host.jsonl");
    port_fixture::wait_until("the session host logs remote", 10_000, || {
        fs::read_to_string(&host_log).is_ok_and(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|r| {
                    r["ev"] == "switch.current"
                        && r["state"] == "remote"
                        && r["seen_by"] == "session-host"
                })
        })
    });
    // An invalid inviteId is refused like any other malformed request.
    let mut bad = request.clone();
    bad["inviteId"] = "not an id".into();
    let refused = nosblox(
        &me.data,
        None,
        &["port-switch", "bo2rust", "--join"],
        &serde_json::to_vec(&bad).unwrap(),
    );
    assert!(String::from_utf8_lossy(&refused.stderr).starts_with("INVITE_INVALID:"));
    ok(&nosblox(
        &me.data,
        Some("op-ui-home"),
        &["port-switch", "bo2rust", "--home"],
        b"",
    ));
    ok(&nosblox(
        &me.data,
        Some("op-ui-stop"),
        &["stop", "bo2rust", "--json"],
        b"",
    ));
    ok(&nosblox(
        &friend.data,
        None,
        &["stop", "bo2rust", "--json"],
        b"",
    ));

    let diag = me.data.join("diagnostics");
    let cli = lines(&fs::read(diag.join("cli.jsonl")).unwrap());
    let host_records = lines(&fs::read(diag.join("session-host.jsonl")).unwrap());
    // Each CLI run: app.start with names only, app.exit with its code.
    let switch_start = cli
        .iter()
        .find(|r| r["ev"] == "app.start" && r["op"] == "op-ui-join")
        .unwrap();
    assert_eq!(switch_start["host"], "PC-T");
    assert_eq!(switch_start["comp"], "cli");
    assert_eq!(switch_start["args"]["cmd"], "port-switch");
    assert_eq!(switch_start["args"]["package"], "bo2rust");
    let flags = switch_start["args"]["flags"].as_array().unwrap();
    for flag in ["join", "json", "data_dir"] {
        assert!(flags.iter().any(|f| f == flag), "{flag}: {flags:?}");
    }
    assert!(
        cli.iter()
            .any(|r| r["ev"] == "app.exit" && r["op"] == "op-ui-join" && r["code"] == 0)
    );
    assert!(
        cli.iter().any(|r| r["ev"] == "app.exit"
            && r["code"] == 1
            && r["error_code"] == "INVITE_INVALID")
    );
    // A run without NOSBLOX_DIAG_OP gets its own cli-… op.
    assert!(cli.iter().any(
        |r| r["ev"] == "app.start" && r["op"].as_str().is_some_and(|op| op.starts_with("cli-"))
    ));
    let stdin = cli
        .iter()
        .find(|r| r["ev"] == "cli.stdin" && r["op"] == "op-ui-join")
        .unwrap();
    assert_eq!(stdin["bytes"], payload.len());
    assert_eq!(stdin["corr"], INVITE_ID);
    let cmd = cli
        .iter()
        .find(|r| r["ev"] == "switch.cmd" && r["op"] == "op-ui-join")
        .unwrap();
    assert_eq!(
        (&cmd["corr"], &cmd["trace"]),
        (&INVITE_ID.into(), &INVITE_ID.into())
    );
    let home = cli
        .iter()
        .find(|r| r["ev"] == "switch.cmd" && r["op"] == "op-ui-home")
        .unwrap();
    assert_eq!(home["trace"], "op-ui-home");
    // The session host logs under its own component with the launch's op.
    let host_start = host_records
        .iter()
        .find(|r| r["ev"] == "app.start")
        .unwrap();
    assert_eq!(host_start["op"], "op-ui-play");
    assert_eq!(host_start["args"]["cmd"], "__port-host");
    assert_eq!(host_start["exe_sha256"].as_str().unwrap().len(), 64);
    for ev in ["session.phase", "session.process", "details.generate"] {
        assert!(
            host_records
                .iter()
                .any(|r| r["ev"] == ev && r["session"] == id.as_str() && r["op"] == "op-ui-play"),
            "{ev}"
        );
    }
    assert!(host_records.iter().any(|r| r["ev"] == "switch.current"
        && r["state"] == "remote"
        && r["seen_by"] == "session-host"));

    // Section 6: no secret in any diagnostics file.
    for entry in fs::read_dir(&diag).unwrap().flatten() {
        let bytes = fs::read(entry.path()).unwrap();
        for secret in &secrets {
            assert!(
                !port_fixture::holds_code(&bytes, secret.trim()),
                "a secret reached {}",
                entry.path().display()
            );
        }
    }

    // Section 7: the export by invite ID and by session.
    let by_invite = lines(ok(&nosblox(
        &me.data,
        None,
        &["diag", "export", "--corr", INVITE_ID],
        b"",
    )));
    let events: Vec<&str> = by_invite
        .iter()
        .map(|r| r["ev"].as_str().unwrap())
        .collect();
    for ev in ["cli.stdin", "switch.cmd", "switch.status", "switch.result"] {
        assert!(events.contains(&ev), "{ev}: {events:?}");
    }
    let by_session = lines(ok(&nosblox(
        &me.data,
        None,
        &[
            "diag",
            "export",
            "--corr",
            &id,
            "--grep",
            "session.,switch.current",
        ],
        b"",
    )));
    assert!(by_session.iter().any(|r| r["comp"] == "session-host"));
    assert!(by_session.iter().any(|r| r["comp"] == "cli"));
    assert!(by_session.iter().all(|r| {
        let ev = r["ev"].as_str().unwrap();
        ev.starts_with("session.") || ev.starts_with("switch.current")
    }));
    let stamps: Vec<&str> = by_session
        .iter()
        .map(|r| r["ts"].as_str().unwrap())
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] <= pair[1]),
        "{stamps:?}"
    );
}

#[test]
fn export_merges_rotated_files_and_bo2rust_lines_in_time_order() {
    let root = std::env::temp_dir().join(nosblox_diag::new_id("nosblox-diag-export"));
    let data = root.join("data");
    let diag = data.join("diagnostics");
    let logs = data.join("ports/bo2rust/sessions/S1/logs");
    fs::create_dir_all(&diag).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::write(diag.join("config.json"), r#"{"host":"Mac-T"}"#).unwrap();
    let record = |ts: &str, comp: &str, seq: u32, ev: &str, corr: &str| {
        format!(
            r#"{{"ts":"{ts}","host":"PC-1","comp":"{comp}","pid":7,"seq":{seq},"lvl":"info","ev":"{ev}","corr":"{corr}"}}"#
        )
    };
    fs::write(
        diag.join("desktop.jsonl"),
        [
            record(
                "2026-11-30T10:00:02.000Z",
                "desktop",
                2,
                "invite.send",
                "inv1",
            ),
            "not json".into(),
            record(
                "2026-11-30T10:00:05.000Z",
                "desktop",
                3,
                "port.action",
                "inv1",
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    fs::write(
        diag.join("desktop.1.jsonl"),
        record("2026-11-30T09:00:00.000Z", "desktop", 1, "app.start", "old") + "\n",
    )
    .unwrap();
    fs::write(
        logs.join("client-lobby-host-1.stderr.log"),
        concat!(
            "plain log line\n",
            r#"DIAG {"ts":"2026-11-30T10:00:03.500Z","comp":"bo2rust-client","ev":"client.control.cmd","seq":1,"trace":"inv1"}"#,
            "\n",
            r#"[t6] DIAG {"ts":"2026-11-30T10:00:04.000Z","comp":"bo2rust-client","ev":"client.connect","step":"ok"}"#,
            "\nDIAG {broken\n",
        ),
    )
    .unwrap();
    let export = |args: &[&str]| -> Vec<Value> {
        let mut all = vec!["diag", "export"];
        all.extend_from_slice(args);
        lines(ok(&nosblox(&data, None, &all, b"")))
    };
    let all = export(&[]);
    let evs: Vec<&str> = all.iter().map(|r| r["ev"].as_str().unwrap()).collect();
    assert_eq!(
        evs,
        [
            "app.start",
            "invite.send",
            "client.control.cmd",
            "client.connect",
            "port.action"
        ]
    );
    // BO2Rust lines get this machine's label, their session and corr from trace.
    // NOSBLOX_DIAG_HOST (PC-T here) wins over config.json's "host".
    assert_eq!(all[2]["host"], "PC-T");
    assert_eq!(all[2]["session"], "S1");
    assert_eq!(all[2]["corr"], "inv1");
    assert_eq!(all[3]["corr"], Value::Null);
    // The export itself writes no records.
    assert!(!diag.join("cli.jsonl").exists());

    let traced = export(&["--corr", "inv1"]);
    assert_eq!(traced.len(), 3);
    let grep = export(&["--grep", "client.,invite"]);
    assert_eq!(grep.len(), 3);
    let since = export(&["--since", "2026-11-30T10:00:03.600Z"]);
    assert_eq!(since.len(), 2);
    let since = export(&["--since", "2026-11-30T11:00:03.600+01:00"]);
    assert_eq!(since.len(), 2);
    let refused = nosblox(&data, None, &["diag", "export", "--since", "soon"], b"");
    assert!(String::from_utf8_lossy(&refused.stderr).starts_with("UNSUPPORTED_OPTION:"));
    fs::remove_dir_all(&root).unwrap();
}
