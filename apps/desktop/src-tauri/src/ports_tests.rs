use super::view::{MAX_EVIDENCE_JSON, MAX_REPORT_JSON, MAX_UNAVAILABLE_NAME, UNAVAILABLE_REASONS};
use super::watcher::WATCH_FAILURES;
use super::*;
use crate::diag::discrepancies::DiscrepancyGuard;
use std::process::Command;

/// A stand-in `nosblox` that answers the four slice 1 commands with the contract's
/// JSON. It records each argument list (after the bridge's own flags) one per line,
/// joined by U+001F. Control files in its root: `drift` changes one output hash,
/// `approved` is written by an approving prepare, `slow` makes prepare start a
/// grandchild and then hang (the grandchild writes `survived` after 3 s).
const FAKE_CLI: &str = r##"
use std::io::Write;
use std::path::PathBuf;
fn escape(text: &str) -> String { text.replace('\\', "\\\\").replace('"', "\\\"") }
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("grandchild") {
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::fs::write(PathBuf::from(&args[1]).join("survived"), b"yes").unwrap();
        return;
    }
    let data = args.iter().position(|a| a == "--data-dir").map(|at| PathBuf::from(&args[at + 1])).unwrap();
    let root = data.parent().unwrap().to_path_buf();
    let command: Vec<String> = args.iter().skip(4).cloned().collect();
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(root.join("calls.log")).unwrap();
    writeln!(log, "{}", command.join("\u{1f}")).unwrap();
    let session = if root.join("drift").exists() { "c".repeat(64) } else { "a".repeat(64) };
    let outputs = format!(r#"[{{"path":"release/t6-client.exe","size":20,"sha256":"{}"}},{{"path":"release/t6-session.exe","size":10,"sha256":"{session}"}}]"#, "b".repeat(64));
    let approved = root.join("approved").exists();
    let flag = |name: &str| command.iter().any(|a| a == name);
    let value = |name: &str| command.iter().position(|a| a == name).map(|at| command[at + 1].clone());
    match command.first().map(String::as_str) {
        Some("port-status") => {
            let game = value("--game-dir").map_or("null".to_string(), |dir| format!("\"{}\"", escape(&dir)));
            println!(r#"{{"package":"bo2rust","content":{{"gameDir":{game},"missing":[]}},"runtime":{{"rev":"26e88487dbca1979eca1ad046da839a07d8988ef","built":true,"approved":{approved},"outputs":{outputs}}},"assets":{{"profile":false,"transform":false,"bound":false}},"session":{{"running":false,"id":null}}}}"#);
        }
        Some("prepare") => {
            if root.join("slow").exists() {
                std::process::Command::new(std::env::current_exe().unwrap()).arg("grandchild").arg(&root)
                    .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                    .spawn().unwrap();
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
            if !flag("--approve-native") && !approved {
                eprintln!("NATIVE_APPROVAL_REQUIRED: approve these outputs first: release/t6-client.exe, release/t6-session.exe");
                std::process::exit(1);
            }
            std::fs::write(root.join("approved"), b"yes").unwrap();
            // As the real CLI: reports, diffs and evidence in the success output only.
            let report = format!(r#"{{"{0}":{{"sha256":"{0}","analysis":"full","format":"pe","reason":null,"capabilities":[],"notes":[]}}}}"#, "b".repeat(64));
            println!(r#"{{"package":"bo2rust","rev":"26e88487dbca1979eca1ad046da839a07d8988ef","runtimeDir":"{}","outputs":{outputs},"approved":true,"reports":{report},"diffs":{{}},"evidence":{{"level":"unverified","checks":[]}}}}"#, escape(&data.join("ports\\bo2rust\\runtime").display().to_string()));
        }
        Some("launch") => {
            if value("--game-dir").is_none() {
                eprintln!("GAME_MISSING: choose the Black Ops 2 folder");
                std::process::exit(1);
            }
            println!(r#"{{"package":"bo2rust","sessionId":"s-1","server":"127.0.0.1:28960","clients":2}}"#);
        }
        Some("stop") => println!(r#"{{"package":"bo2rust","stopped":true,"exits":[{{"role":"server","code":0}}]}}"#),
        _ => { eprintln!("UNKNOWN_COMMAND: {}", command.join(" ")); std::process::exit(2); }
    }
}
"##;

/// The join code the slice 2 stand-in prints in `port-invite` (20 Crockford characters).
const FAKE_CODE: &str = "7K3M9PQRSTVWXYZ0ABCD";
const FAKE_REV: &str = "1111111111111111111111111111111111111111";
const FAKE_DIGEST: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// A stand-in `nosblox` for the slice 2 contract (MODLOG lanes A1 and A2): `catalog`,
/// `port-status`, `launch --host`, `launch --join-stdin`, `port-invite`, `stop` and
/// `port-assets --import`. Arguments are logged as in FAKE_CLI. Control files in its
/// root: `leak` adds the join code to every JSON result except `port-invite` (as an
/// extra member the desktop must drop), `other-rev` / `other-digest` change the
/// runtime rev / prepared digest, `not-ready` reports an unapproved runtime and an
/// incomplete folder, `admit` admits the joiner, `echo` makes the join fail with its
/// stdin quoted in stderr, `host-gone` makes it fail with HOST_NOT_RUNNING (a
/// `port-switch --join`: HOST_UNREACHABLE). `playing` is a running Test session.
/// `slow-status` makes `port-status` take 5 s; `stop-fails` makes `stop` fail. The
/// join's stdin is saved as `stdin.json`; `hosting` / `joining` hold the address and
/// `remote` the friend's address while the lobby host's window is in their lobby.
/// `port-ingame` (SD15) is described at its arm.
const FAKE_PORT_CLI: &str = r##"
use std::io::{Read, Write};
use std::path::PathBuf;
const REV: &str = "1111111111111111111111111111111111111111";
const DIGEST: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const CODE: &str = "7K3M9PQRSTVWXYZ0ABCD";
fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = args.iter().position(|a| a == "--data-dir").map(|at| PathBuf::from(&args[at + 1])).unwrap();
    let root = data.parent().unwrap().to_path_buf();
    let command: Vec<String> = args.iter().skip(4).cloned().collect();
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(root.join("calls.log")).unwrap();
    writeln!(log, "{}", command.join("\u{1f}")).unwrap();
    let on = |name: &str| root.join(name).exists();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
    let flag = |name: &str| command.iter().any(|a| a == name);
    let value = |name: &str| command.iter().position(|a| a == name).map(|at| command[at + 1].clone());
    let leak = if on("leak") { format!(r#","code":"{CODE}""#) } else { String::new() };
    let rev = if on("other-rev") { "3".repeat(40) } else { REV.to_string() };
    let digest = if on("other-digest") { "4".repeat(64) } else { DIGEST.to_string() };
    match command.first().map(String::as_str) {
        Some("catalog") => println!(r#"{{"id":"bo2rust","version":"0.2.0","repo":"https://github.com/MarniBands/BO2Rust.git","artifacts":[]{leak}}}"#),
        Some("port-status") => {
            if on("slow-status") { std::thread::sleep(std::time::Duration::from_secs(5)) }
            let ready = !on("not-ready");
            let connection = match read("remote") {
                Some(remote) => format!(r#"{{"state":"remote","server":"{remote}","player":1,"lastSeq":1{leak}}}"#),
                None => "null".to_string(),
            };
            let session = match (read("hosting"), read("joining")) {
                _ if on("playing") => r#"{"running":true,"id":"test-session","kind":"play","address":"127.0.0.1:47123","host":null,"join":null,"codeScan":null,"connection":null}"#.to_string(),
                (Some(address), _) => format!(r#"{{"running":true,"id":"host-session","kind":"host","address":"{address}","host":{{"lobbyOpen":true{leak}}},"join":null,"codeScan":null,"connection":{connection}}}"#),
                (_, Some(address)) => format!(r#"{{"running":true,"id":"join-session","kind":"join","address":"{address}","host":null,"join":{{"state":"{}"}},"codeScan":null}}"#, if on("admit") { "admitted" } else { "joining" }),
                _ => r#"{"running":false,"id":null,"kind":null,"address":null,"host":null,"join":null,"codeScan":"clean"}"#.to_string(),
            };
            println!(r#"{{"package":"bo2rust","content":{{"gameDir":null,"missing":[]}},"runtime":{{"rev":"{rev}","built":{ready},"approved":{ready},"outputs":[]}},"prepared":{{"imported":true,"complete":{ready},"seeded":true,"digest":"{digest}","dropped":[]}},"session":{session}{leak}}}"#);
        }
        Some("launch") if flag("--host") => {
            let address = format!("{}:4567", value("--lan-address").unwrap());
            std::fs::write(root.join("hosting"), &address).unwrap();
            println!(r#"{{"package":"bo2rust","sessionId":"host-session","address":"{address}"{leak}}}"#);
        }
        Some("launch") if flag("--join-stdin") => {
            let mut input = Vec::new();
            std::io::stdin().read_to_end(&mut input).unwrap();
            std::fs::write(root.join("stdin.json"), &input).unwrap();
            let text = String::from_utf8_lossy(&input).into_owned();
            // As the real CLI: one session per PC (session.rs start_session).
            if on("hosting") || on("joining") { fail("SESSION_RUNNING: Session host-session is still running; stop it with `nosblox stop bo2rust`") }
            if on("echo") { fail(&format!("INVITE_INVALID: refused {text}")) }
            if on("host-gone") { fail("HOST_NOT_RUNNING: the host is not running") }
            let address = text.split(r#""address":""#).nth(1).and_then(|rest| rest.split('"').next()).unwrap().to_string();
            std::fs::write(root.join("joining"), &address).unwrap();
            println!(r#"{{"package":"bo2rust","sessionId":"join-session","address":"{address}"{leak}}}"#);
        }
        Some("port-invite") if on("remote") => fail("LOBBY_AWAY: This PC's game window is in a friend's lobby"),
        Some("port-switch") => {
            if on("playing") { fail("SWITCH_UNSUPPORTED: Session test-session is not a lobby host") }
            let Some(own) = read("hosting") else { fail("SESSION_NOT_RUNNING: No bo2rust game is running") };
            let (op, state, server, mine, player) = if flag("--join") {
                let mut input = Vec::new();
                std::io::stdin().read_to_end(&mut input).unwrap();
                std::fs::write(root.join("stdin.json"), &input).unwrap();
                let text = String::from_utf8_lossy(&input).into_owned();
                if on("echo") { fail(&format!("INVITE_INVALID: refused {text}")) }
                if on("host-gone") { fail("HOST_UNREACHABLE: The friend's lobby could not be reached") }
                let address = text.split(r#""address":""#).nth(1).and_then(|rest| rest.split('"').next()).unwrap().to_string();
                std::fs::write(root.join("remote"), &address).unwrap();
                ("join", "admitted", format!("\"{address}\""), "false", "1")
            } else if flag("--home") {
                let _ = std::fs::remove_file(root.join("remote"));
                ("home", "admitted", format!("\"{own}\""), "true", "0")
            } else {
                let _ = std::fs::remove_file(root.join("remote"));
                ("leave", "left", "null".to_string(), "null", "null")
            };
            let scan = if op != "join" { "null" } else if on("scan-found") { r#""found: client-a.log""# } else { r#""clean""# };
            println!(r#"{{"package":"bo2rust","sessionId":"host-session","op":"{op}","seq":1,"state":"{state}","server":{server},"own":{mine},"player":{player},"codeScan":{scan}{leak}}}"#);
        }
        Some("port-invite") => match read("hosting") {
            Some(address) => println!(r#"{{"schema":"nosblox-port-invite/v1","sessionId":"host-session","rev":"{rev}","prepared":"{digest}","invite":{{"schema":"t6-join-invite/v1","address":"{address}","code":"{CODE}","protocol":7}}}}"#),
            None => fail("SESSION_NOT_RUNNING: No bo2rust lobby-host session is running"),
        },
        Some("stop") => {
            if on("stop-fails") { fail("STOP_FAILED: the session host did not answer") }
            let role = if on("hosting") { "server-lobby-host" } else if on("joining") { "client-joiner" } else { fail("SESSION_NOT_RUNNING: No bo2rust session is running") };
            let _ = std::fs::remove_file(root.join("hosting"));
            let _ = std::fs::remove_file(root.join("joining"));
            let _ = std::fs::remove_file(root.join("remote"));
            println!(r#"{{"package":"bo2rust","stopped":true,"exits":[{{"role":"{role}","code":0}}]{leak}}}"#);
        }
        // SD15: offers on stdin are saved as `invites.json` (and one line of `offers.log`
        // per write); `answers.json` is returned once and deleted; `no-control` is a
        // session started before SD15; `session-id` names another session; `starting`
        // is a lobby still starting (SESSION_NOT_RUNNING); `ingame-fails` fails every
        // call but one that writes no offers. `connection` follows `remote`.
        Some("port-ingame") => {
            if on("playing") { fail("SWITCH_UNSUPPORTED: Session test-session is not a lobby host") }
            let Some(own) = read("hosting") else { fail("SESSION_NOT_RUNNING: No bo2rust game is running") };
            if on("starting") { fail("SESSION_NOT_RUNNING: Session host-session is still starting") }
            let mut input = Vec::new();
            std::io::stdin().read_to_end(&mut input).unwrap();
            let text = String::from_utf8_lossy(&input).into_owned();
            if on("ingame-fails") && !text.contains(r#""offers":[]"#) { fail("INTERNAL: the stand-in fails") }
            let connection = match read("remote") {
                Some(remote) => format!(r#"{{"state":"remote","server":"{remote}","player":1,"lastSeq":1}}"#),
                None => format!(r#"{{"state":"own","server":"{own}","player":0,"lastSeq":0}}"#),
            };
            let control = !on("no-control");
            let write = control && !text.contains(r#""offers":null"#);
            if write {
                // As the real CLI: replaced by rename, never seen half written.
                std::fs::write(root.join("invites.json.tmp"), &input).unwrap();
                std::fs::rename(root.join("invites.json.tmp"), root.join("invites.json")).unwrap();
                let mut offers = std::fs::OpenOptions::new().create(true).append(true).open(root.join("offers.log")).unwrap();
                writeln!(offers, "{text}").unwrap();
            }
            let answers = if control { read("answers.json").unwrap_or_else(|| "[]".into()) } else { "[]".into() };
            let _ = std::fs::remove_file(root.join("answers.json"));
            let session = read("session-id").unwrap_or_else(|| "host-session".into());
            println!(r#"{{"package":"bo2rust","sessionId":"{session}","control":{control},"written":{write},"revision":1,"offered":0,"answers":{answers},"rejected":0,"stale":0,"connection":{connection}}}"#);
        }
        Some("port-assets") => println!(r#"{{"package":"bo2rust","prepared":{{"imported":true,"complete":true,"seeded":true,"digest":"{digest}","dropped":["client.skate_board"]}}{leak}}}"#),
        _ => fail(&format!("UNKNOWN_COMMAND: {}", command.join(" "))),
    }
}
"##;

struct Fake {
    root: PathBuf,
    ports: Ports,
}
impl Fake {
    fn new(label: &str) -> Self {
        Self::compile(label, FAKE_CLI)
    }
    fn port(label: &str) -> Self {
        Self::compile(label, FAKE_PORT_CLI)
    }
    fn set(&self, marker: &str) {
        fs::write(self.root.join(marker), b"on").unwrap();
    }
    fn unset(&self, marker: &str) {
        fs::remove_file(self.root.join(marker)).unwrap();
    }
    fn compile(label: &str, program: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "nosblox-desktop-ports-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = root.join("data");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(root.join("BO2Rust")).unwrap();
        fs::create_dir_all(root.join("Black Ops II")).unwrap();
        let source = root.join("fake-cli.rs");
        fs::write(&source, program).unwrap();
        let binary = root.join(if cfg!(windows) {
            "nosblox.exe"
        } else {
            "nosblox"
        });
        let output = Command::new("rustc")
            .args(["--edition=2021", "--crate-name=desktop_fake_cli"])
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bridge = CliBridge {
            binary,
            catalog: root.clone(),
            steam: None,
            data: Some(data.clone()),
            op: None,
        };
        Self {
            ports: Ports {
                bridge,
                data,
                bounds: Bounds::default(),
            },
            root,
        }
    }
    fn folder(&self, name: &str) -> String {
        self.root.join(name).display().to_string()
    }
    fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.root.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.split('\u{1f}').map(str::to_owned).collect())
            .collect()
    }
    fn outputs(&self) -> Vec<Output> {
        outputs_at(&self.ports.status("bo2rust").unwrap(), "/runtime/outputs").unwrap()
    }
}
impl Drop for Fake {
    fn drop(&mut self) {
        // A grandchild of the timeout test may still be exiting; retry briefly.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.root).is_ok() || !self.root.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("Fake CLI cleanup failed: {}", self.root.display());
    }
}

/// Entries the CLI wrote in a data folder, besides its own diagnostics
/// (`diagnostics/cli.jsonl`, written by every run; docs/design/diagnostics.md).
pub(crate) fn written(data: &Path) -> usize {
    fs::read_dir(data)
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().file_name() != "diagnostics")
        .count()
}

fn os(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

#[test]
fn only_bo2rust_and_only_the_four_contract_commands_are_admitted() {
    let dir = std::env::temp_dir();
    for package in ["skycraft", "BO2Rust", "bo2rust ", "", "../bo2rust"] {
        assert!(port_package(package)
            .unwrap_err()
            .starts_with("UNSUPPORTED_PACKAGE"));
        assert!(status_args(package, None).is_err());
        assert!(prepare_args(package, &dir, true, false).is_err());
        assert!(launch_args(package, None, true).is_err());
        assert!(stop_args(package).is_err());
    }
    assert_eq!(
        status_args("bo2rust", None).unwrap(),
        os(&["port-status", "bo2rust", "--json"])
    );
    let mut with_dir = os(&["port-status", "bo2rust", "--game-dir"]);
    with_dir.extend([dir.clone().into(), "--json".into()]);
    assert_eq!(status_args("bo2rust", Some(&dir)).unwrap(), with_dir);
    let mut build = os(&["prepare", "bo2rust", "--source"]);
    build.extend([dir.clone().into(), "--yes".into(), "--json".into()]);
    assert_eq!(prepare_args("bo2rust", &dir, true, false).unwrap(), build);
    let approve = prepare_args("bo2rust", &dir, true, true).unwrap();
    assert_eq!(approve[5], "--approve-native");
    assert_eq!(approve.len(), 7);
    assert!(prepare_args("bo2rust", &dir, false, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert_eq!(
        launch_args("bo2rust", None, true).unwrap(),
        os(&["launch", "bo2rust", "--yes", "--json"])
    );
    let mut launch = os(&["launch", "bo2rust", "--yes", "--game-dir"]);
    launch.extend([dir.clone().into(), "--json".into()]);
    assert_eq!(launch_args("bo2rust", Some(&dir), true).unwrap(), launch);
    assert!(launch_args("bo2rust", None, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    // SD12: the player's name is one `--player-name=` argument before `--json`, so a
    // name starting with `-` is never a flag; a blank or missing name is left out.
    let base = launch_args("bo2rust", None, true).unwrap();
    assert_eq!(
        with_player_name(base.clone(), Some("  --yes \"x\"  ")),
        os(&[
            "launch",
            "bo2rust",
            "--yes",
            "--player-name=--yes \"x\"",
            "--json"
        ])
    );
    assert_eq!(with_player_name(base.clone(), Some(" \t ")), base);
    assert_eq!(with_player_name(base.clone(), None), base);
    let lan: Ipv4Addr = "192.168.1.10".parse().unwrap();
    assert_eq!(
        with_player_name(host_args("bo2rust", lan, None, true).unwrap(), Some("PC 1")),
        os(&[
            "launch",
            "bo2rust",
            "--host",
            "--lan-address",
            "192.168.1.10",
            "--yes",
            "--player-name=PC 1",
            "--json"
        ])
    );
    assert_eq!(
        stop_args("bo2rust").unwrap(),
        os(&["stop", "bo2rust", "--json"])
    );
    // SkyCraft keeps its own admission: the SkyCraft commands still refuse BO2Rust.
    assert!(crate::bridge::package_args("launch", "bo2rust".into()).is_err());
    assert!(crate::bridge::package_args("launch", "skycraft".into()).is_ok());
}

/// Removes a test's temporary folder even when the test fails part way (RV8);
/// the tests' own removals at the end still check that nothing was left behind.
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn folders_must_be_absolute_existing_local_directories() {
    let f = std::env::temp_dir().join(format!("nosblox-port-folder-{}", std::process::id()));
    fs::create_dir_all(&f).unwrap();
    let _cleanup = RemoveOnDrop(f.clone());
    let file = f.join("t6-session.exe");
    fs::write(&file, b"synthetic").unwrap();
    let dir = f.display().to_string();
    assert_eq!(port_folder(&dir).unwrap(), f);
    let refused = |raw: &str| port_folder(raw).unwrap_err();
    #[cfg(not(windows))]
    let malformed = [
        "",
        "BO2Rust",
        "./BO2Rust",
        "../BO2Rust",
        "/Games/../etc",
        "/Games/BO2\nRust",
    ];
    #[cfg(windows)]
    let malformed = [
        "",
        "BO2Rust",
        ".\\BO2Rust",
        "..\\BO2Rust",
        "C:BO2Rust",
        "\\BO2Rust",
        "\\\\server\\share\\BO2Rust",
        "\\\\?\\C:\\BO2Rust",
        "\\\\.\\C:\\BO2Rust",
        "C:\\Games\\..\\Windows",
        "C:\\Games\\CON",
        "C:\\Games\\BO2:stream",
        "C:\\Games\\BO2\nRust",
    ];
    for raw in malformed {
        assert!(refused(raw).starts_with("PATH_REQUIRED"), "{raw:?}");
    }
    assert!(refused(&format!(
        "{dir}{sep}..{sep}{}",
        f.file_name().unwrap().to_string_lossy(),
        sep = std::path::MAIN_SEPARATOR
    ))
    .starts_with("PATH_REQUIRED"));
    assert!(refused(&file.display().to_string()).starts_with("FOLDER_REQUIRED"));
    assert!(refused(&f.join("missing").display().to_string()).starts_with("FOLDER_MISSING"));
    // A folder admitted earlier is checked again when it is used.
    let gone = f.join("gone");
    fs::create_dir(&gone).unwrap();
    let admitted = port_folder(&gone.display().to_string()).unwrap();
    fs::remove_dir(&gone).unwrap();
    assert!(status_args("bo2rust", Some(&admitted))
        .unwrap_err()
        .starts_with("FOLDER_MISSING"));
    assert!(prepare_args("bo2rust", &admitted, true, false)
        .unwrap_err()
        .starts_with("FOLDER_MISSING"));
    assert!(launch_args("bo2rust", Some(&admitted), true)
        .unwrap_err()
        .starts_with("FOLDER_MISSING"));
    fs::remove_dir_all(&f).unwrap();
}

#[test]
fn saved_folders_round_trip_and_bad_files_never_reach_the_cli() {
    let f = Fake::new("settings");
    let empty = f.ports.folders("bo2rust").unwrap();
    let assets = f.ports.data.join("ports").join("bo2rust").join("assets");
    assert!(
        empty.starts_with(r#"{"source":null,"gameDir":null,"assetsDir":""#),
        "{empty}"
    );
    assert!(
        empty.contains(&assets.display().to_string().replace('\\', "\\\\")),
        "{empty}"
    );
    let saved = f
        .ports
        .set_folder("bo2rust", "source", &f.folder("BO2Rust"))
        .unwrap();
    assert!(saved.contains("BO2Rust"), "{saved}");
    f.ports
        .set_folder("bo2rust", "gameDir", &f.folder("Black Ops II"))
        .unwrap();
    let path = f.ports.settings_path();
    assert_eq!(
        Folders::load(&path).unwrap(),
        Folders {
            source: Some(f.root.join("BO2Rust")),
            game_dir: Some(f.root.join("Black Ops II")),
        }
    );
    // The file lives in the data directory, never in the repository.
    assert!(path.starts_with(&f.ports.data));
    for (kind, raw) in [
        ("source", "relative\\BO2Rust".to_string()),
        ("gameDir", f.folder("missing")),
        ("other", f.folder("BO2Rust")),
    ] {
        assert!(f.ports.set_folder("bo2rust", kind, &raw).is_err(), "{kind}");
    }
    assert!(f
        .ports
        .set_folder("skycraft", "source", &f.folder("BO2Rust"))
        .unwrap_err()
        .starts_with("UNSUPPORTED_PACKAGE"));
    // Refused values did not replace the saved ones.
    assert_eq!(
        Folders::load(&path).unwrap().source,
        Some(f.root.join("BO2Rust"))
    );
    // A saved path that no longer passes admission is dropped; a corrupt file is refused.
    fs::write(
        &path,
        r#"{"version":1,"bo2rust":{"source":"\\\\server\\share","gameDir":null}}"#,
    )
    .unwrap();
    assert_eq!(Folders::load(&path).unwrap(), Folders::default());
    for text in [
        "not json",
        r#"{"version":2}"#,
        r#"{"version":1,"bo2rust":{"source":7}}"#,
    ] {
        fs::write(&path, text).unwrap();
        assert!(Folders::load(&path)
            .unwrap_err()
            .starts_with("PORT_SETTINGS"));
        assert!(f.ports.status("bo2rust").is_err());
    }
    assert!(f.calls().is_empty(), "{:?}", f.calls());
    // Choosing a folder again replaces an unreadable file.
    f.ports
        .set_folder("bo2rust", "source", &f.folder("BO2Rust"))
        .unwrap();
    assert!(Folders::load(&path).unwrap().source.is_some());
}

#[test]
fn approved_outputs_need_exact_valid_entries() {
    let good = || ("release/t6-session.exe".to_string(), 10, "a".repeat(64));
    assert!(approved_outputs(None).is_err());
    assert!(approved_outputs(Some(vec![])).is_err());
    assert!(approved_outputs(Some(vec![(String::new(), 1, "a".repeat(64))])).is_err());
    assert!(approved_outputs(Some(vec![(good().0, 1, "A".repeat(64))])).is_err());
    assert!(approved_outputs(Some(vec![(good().0, 1, "a".repeat(63))])).is_err());
    assert!(approved_outputs(Some(vec![good(); 17])).is_err());
    assert_eq!(approved_outputs(Some(vec![good()])).unwrap(), vec![good()]);
    assert!(outputs_at(
        r#"{"outputs":[{"path":"x","size":"1","sha256":"y"}]}"#,
        "/outputs"
    )
    .is_err());
    assert!(outputs_at(r#"{"runtime":{}}"#, "/runtime/outputs").is_err());
}

#[test]
fn fixture_cli_build_then_explicit_approval_then_play_and_stop() {
    let f = Fake::new("flow");
    // Nothing runs before the BO2Rust folder is chosen.
    assert!(f
        .ports
        .prepare("bo2rust", true, false, None)
        .unwrap_err()
        .starts_with("SOURCE_REQUIRED"));
    assert!(f.calls().is_empty());
    f.ports
        .set_folder("bo2rust", "source", &f.folder("BO2Rust"))
        .unwrap();
    // port-status without a game folder sends no --game-dir.
    let status = f.ports.status("bo2rust").unwrap();
    assert!(status.contains(r#""gameDir":null"#), "{status}");
    // Launch without the game folder is the CLI's GAME_MISSING, verbatim.
    let error = f.ports.launch("bo2rust", true, None).unwrap_err();
    assert!(error.starts_with("GAME_MISSING:"), "{error}");
    // First build: the CLI asks for native approval; the host never adds the flag.
    let error = f.ports.prepare("bo2rust", true, false, None).unwrap_err();
    assert!(error.starts_with("NATIVE_APPROVAL_REQUIRED:"), "{error}");
    assert!(error.ends_with("(CLI exit 1)"), "{error}");
    // Approval needs the checked outputs, and refuses when they differ from the CLI's.
    assert!(f
        .ports
        .prepare("bo2rust", true, true, None)
        .unwrap_err()
        .starts_with("APPROVAL_REQUIRED"));
    let checked = f.outputs();
    fs::write(f.root.join("drift"), b"yes").unwrap();
    assert!(f
        .ports
        .prepare("bo2rust", true, true, Some(checked.clone()))
        .unwrap_err()
        .starts_with("APPROVAL_CHANGED"));
    fs::remove_file(f.root.join("drift")).unwrap();
    assert!(f
        .calls()
        .iter()
        .all(|call| !call.iter().any(|arg| arg == "--approve-native")));
    let approved = f
        .ports
        .prepare("bo2rust", true, true, Some(checked))
        .unwrap();
    assert!(approved.contains(r#""approved":true"#), "{approved}");
    // The window gets exactly the five members of `PortPrepareResult`: the reports,
    // diffs and evidence the CLI printed with them stop here (audit gap G20).
    let runtime_dir = f.ports.data.join("ports\\bo2rust\\runtime");
    same_json(
        &approved,
        &format!(
            r#"{{"package":"bo2rust","rev":"26e88487dbca1979eca1ad046da839a07d8988ef","runtimeDir":{},"outputs":[{{"path":"release/t6-client.exe","size":20,"sha256":"{}"}},{{"path":"release/t6-session.exe","size":10,"sha256":"{}"}}],"approved":true}}"#,
            json_string(Some(&runtime_dir)).unwrap(),
            "b".repeat(64),
            "a".repeat(64)
        ),
    );
    for member in ["reports", "diffs", "evidence", "analysis"] {
        assert!(!approved.contains(member), "{member}: {approved}");
    }
    f.ports
        .set_folder("bo2rust", "gameDir", &f.folder("Black Ops II"))
        .unwrap();
    let launched = f.ports.launch("bo2rust", true, Some(" Mac 24GB ")).unwrap();
    assert!(launched.contains(r#""clients":2"#), "{launched}");
    assert!(f
        .ports
        .stop("bo2rust")
        .unwrap()
        .contains(r#""stopped":true"#));
    let (source, game) = (f.folder("BO2Rust"), f.folder("Black Ops II"));
    let calls = f.calls();
    let expected: Vec<Vec<&str>> = vec![
        vec!["port-status", "bo2rust", "--json"],
        vec!["launch", "bo2rust", "--yes", "--json"],
        vec!["prepare", "bo2rust", "--source", &source, "--yes", "--json"],
        vec!["port-status", "bo2rust", "--json"],
        vec!["port-status", "bo2rust", "--json"],
        vec!["port-status", "bo2rust", "--json"],
        vec![
            "prepare",
            "bo2rust",
            "--source",
            &source,
            "--yes",
            "--approve-native",
            "--json",
        ],
        vec![
            "launch",
            "bo2rust",
            "--yes",
            "--game-dir",
            &game,
            "--player-name=Mac 24GB",
            "--json",
        ],
        vec!["stop", "bo2rust", "--json"],
    ];
    assert_eq!(calls, expected);
}

#[cfg(windows)]
#[test]
fn a_build_past_its_bound_is_stopped_with_every_process_it_started() {
    let mut f = Fake::new("timeout");
    f.ports
        .set_folder("bo2rust", "source", &f.folder("BO2Rust"))
        .unwrap();
    f.ports.bounds.prepare = Bound {
        timeout: Duration::from_secs(1),
        kill_tree: true,
    };
    fs::write(f.root.join("slow"), b"yes").unwrap();
    let started = std::time::Instant::now();
    let error = f.ports.prepare("bo2rust", true, false, None).unwrap_err();
    assert_eq!(
        error,
        "CLI_TIMEOUT: this step took longer than 1 seconds, so nosblox stopped it"
    );
    assert!(started.elapsed() < Duration::from_secs(20));
    // The grandchild would write `survived` after 3 s; the job ended it first.
    std::thread::sleep(Duration::from_secs(5));
    assert!(!f.root.join("survived").exists());
    // Other commands still run after a timeout.
    assert!(f.ports.status("bo2rust").is_ok());
    // Positive control: without the job the CLI alone is stopped and the grandchild
    // lives on, so the result above is not vacuous.
    f.ports.bounds.prepare.kill_tree = false;
    let error = f.ports.prepare("bo2rust", true, false, None).unwrap_err();
    assert!(error.starts_with("CLI_TIMEOUT:"), "{error}");
    std::thread::sleep(Duration::from_secs(5));
    assert!(f.root.join("survived").exists());
}

#[test]
fn folder_picker_prompts_are_fixed_and_cancel_is_null() {
    assert_eq!(
        pick_prompt("gameDir").unwrap(),
        "Choose your Black Ops II folder"
    );
    assert_eq!(pick_prompt("source").unwrap(), "Choose your BO2Rust folder");
    assert!(pick_prompt("assets")
        .unwrap_err()
        .starts_with("UNKNOWN_FOLDER"));
    assert_eq!(picked_json(None).unwrap(), r#"{"path":null}"#);
    assert_eq!(picked_json(Some("\n")).unwrap(), r#"{"path":null}"#);
    // osascript prints a POSIX path with a trailing slash and a newline.
    assert_eq!(
        picked_json(Some("/Users/you/Games/BO2 \"copy\"/\n")).unwrap(),
        r#"{"path":"/Users/you/Games/BO2 \"copy\""}"#
    );
    assert_eq!(picked_json(Some("/\n")).unwrap(), r#"{"path":"/"}"#);
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn folder_picker_is_unavailable_off_macos_and_windows() {
    assert!(pick_folder("x")
        .unwrap_err()
        .starts_with("PICKER_UNAVAILABLE"));
}

#[test]
fn prepare_and_launch_run_one_at_a_time() {
    let first = Busy::take().unwrap();
    assert!(Busy::take().unwrap_err().starts_with("PORT_BUSY"));
    drop(first);
    drop(Busy::take().unwrap());
}

#[test]
fn port_commands_are_registered_with_bounds() {
    let main = include_str!("main.rs");
    for command in [
        "ports::port_status,",
        "ports::port_folders_get,",
        "ports::port_folder_set,",
        "ports::port_folder_pick,",
        "ports::port_prepare,",
        "ports::port_launch,",
        "ports::port_stop,",
        "ports::port_assets_import,",
        "ports::port_host,",
        "ports::port_join,",
        ".manage(ports::PortRuntime::default())",
    ] {
        assert!(main.contains(command), "{command}");
    }
    let bounds = Bounds::default();
    // Never shorter than the CLI's own 3 h build limit.
    assert!(bounds.prepare.kill_tree && bounds.prepare.timeout > Duration::from_secs(3 * 3600));
    // The launch keeper must outlive the CLI, so launch never kills its tree.
    assert!(!bounds.launch.kill_tree);
    // Host and join: verify (300 s) plus the identity build (180 s) fit (P4.6).
    assert_eq!(bounds.launch.timeout, Duration::from_secs(10 * 60));
    // Import copies, then verifies for at most 300 s; nothing it starts survives.
    assert!(bounds.import.kill_tree && bounds.import.timeout > Duration::from_secs(300));
    assert!(bounds.status.timeout <= Duration::from_secs(120));
}

// ---- Slice 2 (ports-m4.md P4.6, JA13): host, invite, join, stop ----------------

use crate::signal::{catalog_package, with_ports, Lookup, PackageLookup};
use nosblox_social::signal::{
    new_id, Compat, HostedInviteState, ReceivedInviteState, SignalMessage, SIGNAL_STATE_FILE,
};
use nosblox_social::{ContactPresenceState, LoadedIdentity, RelayEntry, SocialConfig};
use nostr_sdk::{
    local_relay::LocalRelay,
    prelude::{Keys, ToBech32},
};
use std::net::SocketAddr;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// The code in each form the CLI's code scan knows, written out independently of
/// `holds_code`: canonical, grouped in fives, lower case, grouped lower case.
fn code_forms() -> [String; 4] {
    let grouped = "7K3M9-PQRST-VWXYZ-0ABCD";
    [
        FAKE_CODE.into(),
        grouped.into(),
        FAKE_CODE.to_ascii_lowercase(),
        grouped.to_ascii_lowercase(),
    ]
}
fn assert_no_code(text: &str, what: &str) {
    for form in code_forms() {
        assert!(!text.contains(&form), "{what} holds the join code: {text}");
    }
}

fn body(response: impl IpcResponse) -> String {
    match response.body().unwrap() {
        InvokeResponseBody::Json(text) => text,
        InvokeResponseBody::Raw(_) => panic!("JSON body expected"),
    }
}
/// Both texts parse to the same JSON value (member order ignored).
fn same_json(actual: &str, expected: &str) {
    let (InvokeBody::Json(actual_value), InvokeBody::Json(expected_value)) = (
        parse(actual.into()).unwrap(),
        parse(expected.into()).unwrap(),
    ) else {
        panic!("JSON expected")
    };
    assert_eq!(actual_value, expected_value, "{actual}");
}

fn port_lobby() -> Join {
    Join::PortLobby {
        host: "10.0.0.197".into(),
        port: 4567,
        code: FAKE_CODE.into(),
        protocol: 7,
        rev: FAKE_REV.into(),
        prepared: FAKE_DIGEST.into(),
    }
}
fn expected_request() -> String {
    format!(
        r#"{{"schema":"nosblox-port-join/v1","rev":"{FAKE_REV}","prepared":"{FAKE_DIGEST}","invite":{{"schema":"t6-join-invite/v1","address":"10.0.0.197:4567","code":"{FAKE_CODE}","protocol":7}}}}"#
    )
}
/// The request a join sends: as [`expected_request`] plus the invite (`"inviteId"`,
/// diagnostics.md section 3).
fn expected_request_for(invite: &str) -> String {
    format!(
        r#"{{"schema":"nosblox-port-join/v1","rev":"{FAKE_REV}","prepared":"{FAKE_DIGEST}","invite":{{"schema":"t6-join-invite/v1","address":"10.0.0.197:4567","code":"{FAKE_CODE}","protocol":7}},"inviteId":"{invite}"}}"#
    )
}

fn routed(ip: &str) -> Candidate {
    let ip: IpAddr = ip.parse().unwrap();
    Candidate {
        addr: SocketAddr::new(ip, 9),
        scope: classify(ip),
        source: CandidateSource::RoutingLookup,
    }
}

#[test]
fn slice2_arguments_are_exact_and_admitted() {
    let dir = std::env::temp_dir();
    let lan: Ipv4Addr = "10.0.0.197".parse().unwrap();
    for package in ["skycraft", "BO2Rust", "", "../bo2rust"] {
        assert!(import_args(package, &dir, None, true).is_err());
        assert!(host_args(package, lan, None, true).is_err());
        assert!(invite_args(package).is_err());
        assert!(catalog_args(package).is_err());
    }
    let mut import = os(&["port-assets", "bo2rust", "--import"]);
    import.extend([dir.clone().into(), "--yes".into(), "--json".into()]);
    assert_eq!(import_args("bo2rust", &dir, None, true).unwrap(), import);
    let mut with_game = os(&["port-assets", "bo2rust", "--import"]);
    with_game.extend([
        dir.clone().into(),
        "--game-dir".into(),
        dir.clone().into(),
        "--yes".into(),
        "--json".into(),
    ]);
    assert_eq!(
        import_args("bo2rust", &dir, Some(&dir), true).unwrap(),
        with_game
    );
    assert!(import_args("bo2rust", &dir, None, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert_eq!(
        host_args("bo2rust", lan, None, true).unwrap(),
        os(&[
            "launch",
            "bo2rust",
            "--host",
            "--lan-address",
            "10.0.0.197",
            "--yes",
            "--json"
        ])
    );
    assert!(host_args("bo2rust", lan, None, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    // The normal desktop host is LAN-only (SD5); CGNAT and link-local never.
    for other in ["127.0.0.1", "100.64.0.1", "169.254.1.1", "8.8.8.8"] {
        assert!(host_args("bo2rust", other.parse().unwrap(), None, true)
            .unwrap_err()
            .starts_with("NO_LAN_ADDRESS"));
    }
    // The join request never becomes an argument (SD9): it goes on stdin.
    for (op, flag) in [("join", "--join"), ("home", "--home"), ("leave", "--leave")] {
        assert_eq!(
            switch_args(op).unwrap(),
            os(&["port-switch", "bo2rust", flag, "--json"])
        );
    }
    assert!(switch_args("stop")
        .unwrap_err()
        .starts_with("UNKNOWN_SWITCH"));
    assert_eq!(
        invite_args("bo2rust").unwrap(),
        os(&["port-invite", "bo2rust", "--json"])
    );
    assert_eq!(
        catalog_args("bo2rust").unwrap(),
        os(&["catalog", "bo2rust"])
    );
}

#[test]
fn live_playtest_guest_uses_only_its_loopback_lobby() {
    use nosblox_core::ports::playtest::Role;
    use std::net::Ipv4Addr;

    let guest = host_args_for(
        "bo2rust",
        Ipv4Addr::LOCALHOST,
        None,
        true,
        Some(Role::Guest),
    )
    .expect("guest needs a loopback lobby for the existing switch command");
    assert!(guest.iter().any(|argument| argument == "--playtest=guest"));
    assert!(host_args_for("bo2rust", Ipv4Addr::LOCALHOST, None, true, Some(Role::Host)).is_err());
    assert!(host_args_for(
        "bo2rust",
        Ipv4Addr::new(192, 168, 1, 8),
        None,
        true,
        Some(Role::Guest),
    )
    .is_err());
}

#[test]
fn hosting_binds_only_the_routed_rfc1918_ipv4_candidate() {
    for refused in [
        vec![],
        vec![routed("127.0.0.1")],
        vec![routed("100.64.0.1")],
        vec![routed("100.127.255.254")],
        vec![routed("169.254.10.1")],
        vec![routed("8.8.8.8")],
        vec![routed("fd00::1")],
        vec![routed("fe80::1")],
        vec![routed("::ffff:10.0.0.197")],
        vec![Candidate {
            source: CandidateSource::UserEntered,
            ..routed("10.0.0.197")
        }],
    ] {
        assert_eq!(
            lan_address(&refused).unwrap_err(),
            no_lan_address(),
            "{refused:?}"
        );
    }
    for (candidates, chosen) in [
        (
            vec![routed("169.254.1.1"), routed("10.0.0.197")],
            "10.0.0.197",
        ),
        (
            vec![routed("fd00::1"), routed("192.168.1.20")],
            "192.168.1.20",
        ),
        (vec![routed("172.16.0.1")], "172.16.0.1"),
        (vec![routed("172.31.255.254")], "172.31.255.254"),
    ] {
        assert_eq!(lan_address(&candidates).unwrap().to_string(), chosen);
    }
    assert!(lan_address(&[routed("172.32.0.1")]).is_err());
    assert!(lan_address(&[routed("172.15.255.255")]).is_err());
}

#[test]
fn the_join_request_is_exact_bounded_and_never_shown() {
    // With the invite it answers; an ID outside `[A-Za-z0-9._:-]{1,96}` is left out.
    let invite = "8b".repeat(16);
    let named = join_request_for(&port_lobby(), Some(&invite)).unwrap();
    assert_eq!(
        String::from_utf8(named.payload().to_vec()).unwrap(),
        expected_request_for(&invite)
    );
    for bad in ["has space", "q\"uote", ""] {
        let request = join_request_for(&port_lobby(), Some(bad)).unwrap();
        assert_eq!(
            String::from_utf8(request.payload().to_vec()).unwrap(),
            expected_request()
        );
    }
    let request = join_request(&port_lobby()).unwrap();
    assert_eq!(
        String::from_utf8(request.payload().to_vec()).unwrap(),
        expected_request()
    );
    assert!(request.payload().len() <= spawn::MAX_STDIN_BYTES);
    assert_eq!(request.code(), FAKE_CODE);
    assert_eq!(format!("{request:?}"), "JoinRequest { .. }");
    let with = |change: &dyn Fn(&mut Join)| {
        let mut join = port_lobby();
        change(&mut join);
        join
    };
    for damaged in [
        Join::Address {
            host: "10.0.0.197".into(),
            port: 4567,
        },
        with(&|join| {
            if let Join::PortLobby { code, .. } = join {
                *code = FAKE_CODE.to_ascii_lowercase();
            }
        }),
        with(&|join| {
            if let Join::PortLobby { host, .. } = join {
                *host = "127.0.0.1".into();
            }
        }),
        with(&|join| {
            if let Join::PortLobby { port, .. } = join {
                *port = 0;
            }
        }),
        with(&|join| {
            if let Join::PortLobby { rev, .. } = join {
                *rev = "1".repeat(39);
            }
        }),
    ] {
        let error = join_request(&damaged).unwrap_err();
        assert_eq!(
            error,
            "INVITE_INVALID: This invite's join details are damaged"
        );
    }
}

#[test]
fn errors_of_the_join_run_never_hold_the_code() {
    let grouped = "7K3M9-PQRST-VWXYZ-0ABCD";
    for form in [
        FAKE_CODE.to_string(),
        grouped.into(),
        FAKE_CODE.to_ascii_lowercase(),
        grouped.to_ascii_lowercase(),
        "7k3M9pqRSTvwxyz0aBCD".into(),
    ] {
        let error = format!("INVITE_INVALID: refused {{\"code\":\"{form}\"}} (CLI exit 1)");
        assert!(holds_code(&error, FAKE_CODE), "{form}");
        assert_eq!(
            scrub(&error, FAKE_CODE),
            "INVITE_INVALID: Joining failed. The session log has the details"
        );
    }
    // Errors without the code pass verbatim, so api/ports.ts still reads their codes.
    for plain in [
        "DIFFERENT_BUILD: protocol host=7 local=8 (CLI exit 1)",
        "REV_MISMATCH: the host runs another rev (CLI exit 1)",
        "HOST_NOT_RUNNING: the host is not running (CLI exit 1)",
    ] {
        assert_eq!(scrub(plain, FAKE_CODE), plain);
    }
    assert_eq!(
        scrub(&format!("panicked at {FAKE_CODE}"), FAKE_CODE),
        "CLI_FAILED: Joining failed. The session log has the details"
    );
    assert!(!holds_code("anything", ""));
}

#[test]
fn port_invite_output_becomes_a_port_lobby_join_without_quoting_it() {
    let good = format!(
        r#"{{"schema":"nosblox-port-invite/v1","sessionId":"host-session","rev":"{FAKE_REV}","prepared":"{FAKE_DIGEST}","invite":{{"schema":"t6-join-invite/v1","address":"10.0.0.197:4567","code":"{FAKE_CODE}","protocol":7}}}}"#
    );
    assert_eq!(lobby_join(&good).unwrap(), port_lobby());
    for bad in [
        // A loopback lobby (CLI fixtures) never enters a descriptor (SD5).
        good.replace("10.0.0.197", "127.0.0.1"),
        good.replace("10.0.0.197", "100.64.0.7"),
        good.replace("10.0.0.197:4567", "10.0.0.197"),
        good.replace(":4567", ":0"),
        good.replace(FAKE_CODE, &FAKE_CODE.to_ascii_lowercase()),
        good.replace(FAKE_CODE, "7K3M9-PQRST-VWXYZ-0ABCD"),
        good.replace("nosblox-port-invite/v1", "nosblox-port-invite/v2"),
        good.replace("t6-join-invite/v1", "t6-join-invite/v2"),
        good.replace("\"protocol\":7", "\"protocol\":70000"),
        good.replace("\"protocol\":7", "\"protocol\":0"),
        good.replace(FAKE_REV, "short"),
        good.replace(FAKE_DIGEST, "short"),
        good[..good.len() - 1].to_string(),
        "not json".into(),
    ] {
        assert_eq!(
            lobby_join(&bad).unwrap_err(),
            "PORT_INVITE: the running lobby's join details could not be read"
        );
    }
}

#[test]
fn port_status_maps_into_the_desktop_types_only() {
    let cli = format!(
        r#"{{"package":"bo2rust","content":{{"gameDir":"C:\\BO2","missing":["zone/all/mp_raid.ff"]}},"runtime":{{"rev":"{FAKE_REV}","built":true,"approved":false,"outputs":[{{"path":"release/t6-client.exe","size":1,"sha256":"{FAKE_DIGEST}"}}]}},"prepared":{{"imported":true,"complete":true,"seeded":true,"digest":"{FAKE_DIGEST}","dropped":["client.skate_board"]}},"session":{{"running":false,"id":"s-1","kind":"join","address":"10.0.0.197:4567","host":{{"lobbyOpen":true}},"join":{{"state":"failed","failure":"BAD_CODE:19"}},"codeScan":"found: client-a.log"}},"extra":"{FAKE_CODE}"}}"#
    );
    let (view, facts) = status_view(&cli).unwrap();
    same_json(
        &view,
        &format!(
            r#"{{"package":"bo2rust","content":{{"gameDir":"C:\\BO2","missing":["zone/all/mp_raid.ff"]}},"runtime":{{"rev":"{FAKE_REV}","built":true,"approved":false,"outputs":[{{"path":"release/t6-client.exe","size":1,"sha256":"{FAKE_DIGEST}"}}]}},"prepared":{{"imported":true,"complete":true,"seeded":true,"digest":"{FAKE_DIGEST}","dropped":["client.skate_board"]}},"session":{{"running":false,"id":"s-1","kind":"join","address":"10.0.0.197:4567","join":{{"state":"failed","failure":"BAD_CODE:19"}},"connection":null}},"evidence":null}}"#
        )
        .replace(r#""connection":null"#, r#""connection":null,"lobby":null"#)
        // Absent verification members keep their defaults (verification-and-tips.md 2.7).
        .replace(
            r#""approved":false,"outputs":"#,
            r#""approved":false,"reports":{},"diffs":{},"unavailable":[],"outputs":"#,
        )
        .replace(r#"}]},"prepared""#, r#"}],"sourceSignature":[]},"prepared""#),
    );
    assert_eq!(
        facts,
        SessionFacts {
            running: false,
            host_lost: false,
            id: Some("s-1".into()),
            kind: Some("join".into()),
            address: Some("10.0.0.197:4567".into()),
            hosting: false,
            away: false,
            window: None,
            server: None,
            // The CLI's lobbyOpen counts only for a running session.
            lobby_open: false,
            lobby: None,
            player: None,
            join: Some("failed".into()),
        }
    );
    // Only a running lobby host is hosting.
    let host = cli.replace(r#""kind":"join""#, r#""kind":"host""#);
    assert!(!status_view(&host).unwrap().1.hosting);
    let running = host.replace(r#""running":false"#, r#""running":true"#);
    assert!(status_view(&running).unwrap().1.hosting);
    assert!(status_view(&running).unwrap().1.lobby_open);
    // Its window's connection (SD13): three closed states, a canonical address, a
    // small player number; anything else (or a session that is not a running lobby
    // host) reads as null, and extra members never pass.
    let connected = |connection: &str| {
        running.replace(
            r#""codeScan":"found: client-a.log""#,
            &format!(r#""codeScan":null,"connection":{connection}"#),
        )
    };
    let (view, facts) = status_view(&connected(&format!(
        r#"{{"state":"remote","server":"10.0.0.118:4567","player":2,"lastSeq":3,"code":"{FAKE_CODE}"}}"#
    )))
    .unwrap();
    assert!(
        view.contains(r#""connection":{"player":2,"server":"10.0.0.118:4567","state":"remote"}"#)
            || view.contains(
                r#""connection":{"state":"remote","server":"10.0.0.118:4567","player":2}"#
            ),
        "{view}"
    );
    assert!(!view.contains(FAKE_CODE), "{view}");
    assert!(facts.away && facts.hosting);
    let (view, facts) = status_view(&connected(
        r#"{"state":"menu","server":null,"player":null,"lastSeq":4}"#,
    ))
    .unwrap();
    assert!(view.contains(r#""state":"menu""#), "{view}");
    assert!(!facts.away);
    for dropped in [
        r#"{"state":"away","server":"10.0.0.118:4567","player":2}"#,
        r#"{"state":"remote","server":null,"player":2}"#,
        r#"{"state":"remote","server":"10.0.0.118:4567 ","player":2}"#,
        r#"{"state":"own","server":"host:1","player":0}"#,
        r#"{"state":"own","server":"10.0.0.118:4567","player":-1}"#,
        r#""remote""#,
    ] {
        let (view, facts) = status_view(&connected(dropped)).unwrap();
        assert!(view.contains(r#""connection":null"#), "{dropped}: {view}");
        assert!(!facts.away);
    }
    let stopped = connected(r#"{"state":"remote","server":"10.0.0.118:4567","player":2}"#)
        .replace(r#""running":true"#, r#""running":false"#);
    assert!(status_view(&stopped)
        .unwrap()
        .0
        .contains(r#""connection":null"#));
    let session = |join: &str| cli.replace(r#"{"state":"failed","failure":"BAD_CODE:19"}"#, join);
    let (view, _) = status_view(&session(r#"{"state":"admitted","extra":1}"#)).unwrap();
    assert!(view.contains(r#""join":{"state":"admitted"}"#), "{view}");
    for dropped in [
        r#"{"state":"failed","failure":"BAD\u0007CODE"}"#.to_string(),
        format!(r#"{{"state":"failed","failure":"{}"}}"#, "A".repeat(257)),
        r#"{"state":"failed"}"#.to_string(),
        r#"{"state":"lost"}"#.to_string(),
        "7".to_string(),
    ] {
        let (view, _) = status_view(&session(&dropped)).unwrap();
        assert!(view.contains(r#""join":null"#), "{view}");
    }
    assert!(status_view(&cli.replace(r#""prepared""#, r#""other""#))
        .unwrap_err()
        .starts_with("CLI_JSON"));
}

/// A `port-status` result with `outputs` and the given text for the four optional
/// verification members (`None` leaves a member out).
fn status_with(
    outputs: &[String],
    reports: Option<&str>,
    diffs: Option<&str>,
    unavailable: Option<&str>,
    evidence: Option<&str>,
) -> String {
    let outputs: Vec<String> = outputs
        .iter()
        .enumerate()
        .map(|(index, hash)| {
            format!(r#"{{"path":"release/out-{index}.exe","size":1,"sha256":"{hash}"}}"#)
        })
        .collect();
    let member = |name: &str, value: Option<&str>| {
        value.map_or(String::new(), |value| format!(r#","{name}":{value}"#))
    };
    format!(
        r#"{{"package":"bo2rust","content":{{"gameDir":null,"missing":[]}},"runtime":{{"rev":"{FAKE_REV}","built":true,"approved":false,"outputs":[{}]{}{}{}}},"prepared":{{"imported":false,"complete":false,"seeded":false,"digest":null,"dropped":[]}},"session":{{"running":false,"id":null,"kind":null,"address":null,"host":null,"join":null,"codeScan":null}}{}}}"#,
        outputs.join(","),
        member("reports", reports),
        member("diffs", diffs),
        member("unavailable", unavailable),
        member("evidence", evidence),
    )
}
fn hash(index: usize) -> String {
    format!("{index:064x}")
}
/// A report as the CLI writes one, with `evidence` as its one evidence entry.
fn report(hash: &str, evidence: &str) -> String {
    format!(
        r#"{{"schema_version":1,"analyzer":1,"sha256":"{hash}","size":1,"format":"pe","analysis":"full","reason":null,"pe":null,"capabilities":[{{"id":"network","count":1,"evidence":["{evidence}"]}}],"notes":["no-imports"],"members":null}}"#
    )
}
fn view_of(cli: &str) -> String {
    status_view(cli).unwrap().0
}
/// One member of a view, as JSON text.
fn member(view: &str, pointer: &str) -> String {
    let InvokeBody::Json(value) = parse(view.into()).unwrap() else {
        panic!("JSON")
    };
    value.pointer(pointer).unwrap().to_string()
}

/// HX16, backend part: the CLI's source signature sentences reach the window only as
/// at most two bounded printable lines; a malformed list gives none.
#[test]
fn hx16_source_signature_lines_reach_the_window_within_bounds() {
    let base = status_with(&[hash(1)], None, None, None, None);
    let with = |lines: &str| {
        format!(
            r#"{},"sourceSignatureLines":{lines}}}"#,
            &base[..base.len() - 1]
        )
    };
    let commit = "The pinned commit carries a signature (OpenPGP). nosblox did not check it.";
    let tag = "The manifest names no tag, so no tag signature was looked for.";
    let shown = |cli: &str| member(&view_of(cli), "/runtime/sourceSignature");
    assert_eq!(shown(&base), "[]");
    assert_eq!(
        shown(&with(&format!(r#"["{commit}","{tag}"]"#))),
        format!(r#"["{commit}","{tag}"]"#)
    );
    // Non-strings, empty lines, control, bidi and other non-ASCII characters and
    // over-long lines are dropped one by one.
    let long = "A".repeat(301);
    assert_eq!(
        shown(&with(&format!(r#"["{commit}",7]"#))),
        format!(r#"["{commit}"]"#)
    );
    for bad in [
        r#"["", "x\u0007y"]"#.to_string(),
        r#"["The pinned commit \u202e carries a signature."]"#.to_string(),
        r#"["Signatur gepr\u00fcft"]"#.to_string(),
        "[\"Signatur gepr\u{fc}ft\"]".to_string(),
        format!(r#"["{long}"]"#),
        r#"[null,{}]"#.into(),
    ] {
        assert_eq!(shown(&with(&bad)), "[]", "{bad}");
    }
    // Exactly 300 bytes passes; a third line drops the whole list; a non-list gives none.
    let edge = "A".repeat(300);
    assert_eq!(
        shown(&with(&format!(r#"["{edge}"]"#))),
        format!(r#"["{edge}"]"#)
    );
    assert_eq!(
        shown(&with(&format!(r#"["{commit}","{tag}","third"]"#))),
        "[]"
    );
    assert_eq!(shown(&with(r#""a line""#)), "[]");
    // The fact object itself never reaches the window.
    assert!(!view_of(&with(&format!(r#"["{commit}"]"#))).contains("sourceSignatureLines"));
}

/// VA10, backend part: the BO2Rust report, diff, reasons and evidence reach the
/// window through `status_view` only, inside its bounds.
#[test]
fn va10_reports_diffs_and_evidence_survive_status_view_within_bounds() {
    let (first, second) = (hash(1), hash(2));
    let outputs = [first.clone(), second.clone()];
    // A DLL name with a bidi override and a control character, as the CLI escapes
    // file text: it passes as data; the window bounds and renders it.
    let name = r"ws2_32\u202egnp.dll!connect\u0007";
    let reports = format!(
        r#"{{"{first}":{},"{second}":{}}}"#,
        report(&first, name),
        report(&second, "kernel32.dll!CreateProcessW")
    );
    let diffs = format!(
        r#"{{"{first}":{{"baseline_sha256":"{second}","reason":null,"added":["network"],"removed":[],"notes_added":[],"notes_removed":[]}}}}"#
    );
    let unavailable =
        r#"[{"name":"release/t6-prepare.exe","sha256":null,"reason":"runtime-not-built"}]"#;
    let evidence = r#"{"level":"unverified","checks":[{"id":"hash-pin","outcome":"matches"},{"id":"capability-report","outcome":"ran"}]}"#;
    let view = view_of(&status_with(
        &outputs,
        Some(&reports),
        Some(&diffs),
        Some(unavailable),
        Some(evidence),
    ));
    // The three members (and the reasons) survive, unchanged.
    same_json(&member(&view, "/runtime/reports"), &reports);
    same_json(&member(&view, "/runtime/diffs"), &diffs);
    same_json(&member(&view, "/runtime/unavailable"), unavailable);
    same_json(&member(&view, "/evidence"), evidence);
    assert!(
        view.contains("ws2_32\u{202e}gnp.dll!connect\\u0007"),
        "{view}"
    );

    // Absent or malformed members keep the defaults and are never an error.
    let defaults = view_of(&status_with(&outputs, None, None, None, None));
    for (pointer, default) in [
        ("/runtime/reports", "{}"),
        ("/runtime/diffs", "{}"),
        ("/runtime/unavailable", "[]"),
        ("/evidence", "null"),
    ] {
        assert_eq!(member(&defaults, pointer), default);
    }
    for malformed in ["[]", "7", "null", r#""text""#, "true"] {
        let view = view_of(&status_with(
            &outputs,
            Some(malformed),
            Some(malformed),
            Some(if malformed == "[]" { "{}" } else { malformed }),
            Some(malformed),
        ));
        same_json(&view, &defaults);
    }
    // A value that is no object under an output's hash is dropped too.
    let view = view_of(&status_with(
        &outputs,
        Some(&format!(r#"{{"{first}":"text","{second}":[1]}}"#)),
        Some(&format!(r#"{{"{first}":null}}"#)),
        None,
        None,
    ));
    same_json(&view, &defaults);

    // A report whose key matches no output is dropped; so is one filed under an
    // output's hash that names other bytes. The report beside them stays.
    let stray = hash(99);
    let view = view_of(&status_with(
        &outputs,
        Some(&format!(
            r#"{{"{stray}":{},"{first}":{},"{second}":{},"not-a-hash":{{}}}}"#,
            report(&stray, "x"),
            report(&stray, "x"),
            report(&second, "y")
        )),
        Some(&format!(
            r#"{{"{stray}":{{"reason":null}},"{second}":{{"reason":"no-baseline"}}}}"#
        )),
        None,
        None,
    ));
    same_json(
        &member(&view, "/runtime/reports"),
        &format!(r#"{{"{second}":{}}}"#, report(&second, "y")),
    );
    same_json(
        &member(&view, "/runtime/diffs"),
        &format!(r#"{{"{second}":{{"reason":"no-baseline"}}}}"#),
    );

    // A report over 64 KiB is dropped. Control: one just under the bound passes.
    let sized = |length: usize| {
        let base = report(&first, "").len();
        report(&first, &"a".repeat(length - base))
    };
    let (fits, over) = (sized(MAX_REPORT_JSON), sized(MAX_REPORT_JSON + 1));
    assert_eq!((fits.len(), over.len()), (64 * 1024, 64 * 1024 + 1));
    let kept = view_of(&status_with(
        &outputs,
        Some(&format!(r#"{{"{first}":{fits}}}"#)),
        None,
        None,
        None,
    ));
    same_json(
        &member(&kept, "/runtime/reports"),
        &format!(r#"{{"{first}":{fits}}}"#),
    );
    let dropped = view_of(&status_with(
        &outputs,
        Some(&format!(
            r#"{{"{first}":{over},"{second}":{}}}"#,
            report(&second, "y")
        )),
        None,
        None,
        None,
    ));
    same_json(
        &member(&dropped, "/runtime/reports"),
        &format!(r#"{{"{second}":{}}}"#, report(&second, "y")),
    );

    // A 17th report is dropped: only the first 16 outputs are looked up.
    let many: Vec<String> = (1..=17).map(hash).collect();
    let all: Vec<String> = many
        .iter()
        .map(|hash| format!(r#""{hash}":{}"#, report(hash, "x")))
        .collect();
    let view = view_of(&status_with(
        &many,
        Some(&format!("{{{}}}", all.join(","))),
        Some(&format!("{{{}}}", all.join(","))),
        None,
        None,
    ));
    same_json(
        &member(&view, "/runtime/reports"),
        &format!("{{{}}}", all[..16].join(",")),
    );
    same_json(
        &member(&view, "/runtime/diffs"),
        &format!("{{{}}}", all[..16].join(",")),
    );
    assert!(!member(&view, "/runtime/reports").contains(&many[16]));

    // Evidence over 16 KiB is dropped. Control: a smaller object passes whole.
    let big = format!(
        r#"{{"level":"unverified","checks":[],"pad":"{}"}}"#,
        "a".repeat(MAX_EVIDENCE_JSON)
    );
    let view = view_of(&status_with(&outputs, None, None, None, Some(&big)));
    assert_eq!(member(&view, "/evidence"), "null");
    let level = r#"{"level":"blocked","checks":[{"id":"blocklist","outcome":"listed"}]}"#;
    let view = view_of(&status_with(&outputs, None, None, None, Some(level)));
    same_json(&member(&view, "/evidence"), level);

    // Reasons: each entry is rebuilt from its three members; one that is not a
    // known reason, a bad hash or a bad name is left out; at most 16 are listed.
    let listed = format!(
        r#"[{{"name":"a.exe","sha256":"{first}","reason":"hash-mismatch","extra":"{FAKE_CODE}"}},{{"name":"b.exe","sha256":null,"reason":"file-missing"}},{{"name":"c.exe","sha256":null,"reason":"cleared"}},{{"name":"d.exe","sha256":"{}","reason":"unreadable"}},{{"name":"e\u0007.exe","sha256":null,"reason":"unreadable"}},{{"name":"","sha256":null,"reason":"unreadable"}},{{"name":"{}","sha256":null,"reason":"unreadable"}},{{"name":7,"sha256":null,"reason":"unreadable"}},{{"name":"f.exe","sha256":7,"reason":"unreadable"}},"text",{{"name":"g.exe","sha256":null,"reason":"too-large"}}]"#,
        // Upper-case hex is no hash here.
        "A".repeat(64),
        "n".repeat(MAX_UNAVAILABLE_NAME + 1),
    );
    let view = view_of(&status_with(&outputs, None, None, Some(&listed), None));
    same_json(
        &member(&view, "/runtime/unavailable"),
        &format!(
            r#"[{{"name":"a.exe","sha256":"{first}","reason":"hash-mismatch"}},{{"name":"b.exe","sha256":null,"reason":"file-missing"}},{{"name":"g.exe","sha256":null,"reason":"too-large"}}]"#
        ),
    );
    assert_no_code(&view, "the reasons list");
    let twenty: Vec<String> = (0..20)
        .map(|index| {
            format!(r#"{{"name":"out-{index}.exe","sha256":null,"reason":"runtime-not-built"}}"#)
        })
        .collect();
    let view = view_of(&status_with(
        &outputs,
        None,
        None,
        Some(&format!("[{}]", twenty.join(","))),
        None,
    ));
    same_json(
        &member(&view, "/runtime/unavailable"),
        &format!("[{}]", twenty[..16].join(",")),
    );
    for reason in UNAVAILABLE_REASONS {
        let entry = format!(r#"[{{"name":"x","sha256":null,"reason":"{reason}"}}]"#);
        let view = view_of(&status_with(&outputs, None, None, Some(&entry), None));
        same_json(&member(&view, "/runtime/unavailable"), &entry);
    }
}

/// `evidence` as the real CLI prints it for a port with nothing built on this PC yet.
/// `apps/desktop/tests/capability-reports.test.ts` holds the same literal.
const FRESH_EVIDENCE: &str = r#"{"checks":[{"id":"hash-pin","outcome":"not-checked"},{"id":"local-approval","outcome":"missing"},{"id":"blocklist","outcome":"not-listed"},{"id":"capability-report","outcome":"not-available"},{"id":"built-from-pinned-source","outcome":"not-applicable"},{"id":"antivirus","outcome":"not-run"},{"id":"dependency-scan","outcome":"not-run"},{"id":"reproducible-build","outcome":"not-run"},{"id":"curator-attestation","outcome":"none"}],"level":"unverified"}"#;

/// VA10 on the real backend path: `port-status bo2rust --json` of the real CLI,
/// through the bridge and `status_view`. Nothing is built in the temporary data
/// folder, so every declared output has a reason and no report, and the evidence is
/// the CLI's own. `port-status` writes nothing. The CLI gets an empty Steam root of
/// its own, so its game detection never looks at this PC's library or a real game.
#[test]
fn va10_real_cli_port_status_reaches_the_window_with_reasons_and_evidence() {
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let binary = crate::bridge::fixture_cli(&repository);
    assert!(binary.is_file(), "Build the root CLI offline first");
    let root = std::env::temp_dir().join(format!(
        "nosblox-desktop-ports-real-{}-{}",
        std::process::id(),
        new_id()
    ));
    let _cleanup = RemoveOnDrop(root.clone());
    let (data, steam) = (root.join("data"), root.join("steam"));
    fs::create_dir_all(&data).unwrap();
    fs::create_dir(&steam).unwrap();
    let ports = Ports {
        bridge: CliBridge {
            binary,
            catalog: repository,
            steam: Some(steam.clone()),
            data: Some(data.clone()),
            op: None,
        },
        data: data.clone(),
        bounds: Bounds::default(),
    };
    let cli = ports.status(PORT_PACKAGE).unwrap();
    let (view, facts) = status_view(&cli).unwrap();
    assert_eq!(facts, SessionFacts::default());
    let InvokeBody::Json(value) = parse(view.clone()).unwrap() else {
        panic!("JSON")
    };
    assert_eq!(value["package"], PORT_PACKAGE);
    assert_eq!(value["runtime"]["built"], false);
    assert_eq!(member(&view, "/runtime/outputs"), "[]");
    assert_eq!(member(&view, "/runtime/reports"), "{}");
    assert_eq!(member(&view, "/runtime/diffs"), "{}");
    // HX16: the real CLI's key and the backend's key agree; before `prepare` the one
    // line says no fact is recorded.
    assert_eq!(
        member(&view, "/runtime/sourceSignature"),
        r#"["No source signature fact recorded yet: prepare records it from the checkout."]"#
    );
    // Every declared output is listed with its reason, exactly as the CLI sent it.
    let unavailable = value["runtime"]["unavailable"].as_array().unwrap();
    assert!(!unavailable.is_empty());
    for entry in unavailable {
        assert!(entry["name"].as_str().unwrap().starts_with("release/t6-"));
        assert!(entry["sha256"].is_null());
        assert_eq!(entry["reason"], "runtime-not-built");
    }
    let InvokeBody::Json(sent) = parse(cli).unwrap() else {
        panic!("JSON")
    };
    assert_eq!(
        value["runtime"]["unavailable"],
        sent["runtime"]["unavailable"]
    );
    assert_eq!(value["evidence"], sent["evidence"]);
    // The empty Steam root is the only place the CLI looked: it found no game.
    let game_dir = sent["content"].get("gameDir");
    assert!(game_dir.is_some_and(|dir| dir.is_null()), "{game_dir:?}");
    // Pinned on both sides: the window test reads this same literal.
    same_json(&member(&view, "/evidence"), FRESH_EVIDENCE);
    let window = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/capability-reports.test.ts"),
    )
    .unwrap();
    assert!(window.contains(&format!("'{FRESH_EVIDENCE}'")));
    // The lobby host's members still stay in the CLI.
    assert!(sent["session"].get("codeScan").is_some());
    assert!(value["session"].get("codeScan").is_none());
    assert_eq!(written(&data), 0, "port-status wrote");
    assert_eq!(
        fs::read_dir(&steam).unwrap().count(),
        0,
        "port-status wrote"
    );
    // The CLI's own diagnostics go first; then, not recursive: each removal fails if
    // anything else was left behind.
    let diagnostics = data.join("diagnostics");
    if diagnostics.exists() {
        fs::remove_dir_all(&diagnostics).unwrap();
    }
    for dir in [&data, &steam, &root] {
        fs::remove_dir(dir).unwrap();
    }
}

#[test]
fn port_install_needs_a_built_approved_runtime_and_a_complete_folder() {
    let status = |built: bool, approved: bool, complete: bool, rev: &str, digest: &str| {
        format!(
            r#"{{"package":"bo2rust","runtime":{{"rev":"{rev}","built":{built},"approved":{approved}}},"prepared":{{"imported":true,"complete":{complete},"digest":"{digest}"}}}}"#
        )
    };
    let ready = port_install(&status(true, true, true, FAKE_REV, FAKE_DIGEST), "0.2.0")
        .unwrap()
        .unwrap();
    assert_eq!(
        ready.package,
        InstalledPackage {
            package_id: "bo2rust".into(),
            version: "0.2.0".into(),
            sha256: None,
        }
    );
    assert_eq!(
        (ready.rev.as_str(), ready.digest.as_str()),
        (FAKE_REV, FAKE_DIGEST)
    );
    let upper = FAKE_DIGEST.replace('2', "A");
    for not_ready in [
        status(false, true, true, FAKE_REV, FAKE_DIGEST),
        status(true, false, true, FAKE_REV, FAKE_DIGEST),
        status(true, true, false, FAKE_REV, FAKE_DIGEST),
        status(true, true, true, "short", FAKE_DIGEST),
        status(true, true, true, FAKE_REV, &upper),
        status(true, true, true, FAKE_REV, FAKE_DIGEST)
            .replace(r#""imported":true"#, r#""imported":false"#),
    ] {
        assert_eq!(
            port_install(&not_ready, "0.2.0").unwrap(),
            None,
            "{not_ready}"
        );
    }
}

#[test]
fn the_runtime_tracks_running_changes_and_one_watcher() {
    let runtime = PortRuntime::default();
    // A first look at an idle port announces nothing; every change after does.
    assert!(!runtime.running_changed(false));
    assert!(runtime.running_changed(true));
    assert!(!runtime.running_changed(true));
    assert!(runtime.running_changed(false));
    assert!(PortRuntime::default().running_changed(true));
    // One watcher at a time; it looks again only while the last look saw a session.
    let runtime = PortRuntime::default();
    assert!(runtime.start_watch());
    assert!(!runtime.start_watch());
    assert!(!runtime.keep_watching(false));
    assert!(runtime.start_watch());
    runtime.set_running(true);
    assert!(runtime.keep_watching(false));
    assert!(!runtime.start_watch());
    assert!(!runtime.keep_watching(true));
    assert!(runtime.start_watch());
}

/// SL1, the Dock's Quit: memory's "running" never waits. No look yet is "not running";
/// a look or Play sets it; while the lock is held, the mirror of the last value answers.
#[test]
fn sl1_seen_running_now_reads_memory_without_waiting() {
    let runtime = PortRuntime::default();
    assert!(!runtime.seen_running_now());
    runtime.set_running(true);
    assert!(runtime.seen_running_now());
    {
        let _held = runtime.0.lock().unwrap();
        assert!(runtime.seen_running_now());
    }
    assert!(!runtime.running_changed(true));
    assert!(runtime.running_changed(false));
    assert!(!runtime.seen_running_now());
    {
        let _held = runtime.0.lock().unwrap();
        assert!(!runtime.seen_running_now());
    }
}

#[test]
fn fixture_import_install_lobby_and_title_through_the_cli() {
    let f = Fake::port("slice2-cli");
    f.set("leak");
    fs::create_dir_all(f.root.join("prepared raid")).unwrap();
    let source = f.folder("prepared raid");
    assert!(f
        .ports
        .import("bo2rust", &source, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert!(f
        .ports
        .import("bo2rust", "prepared raid", true)
        .unwrap_err()
        .starts_with("PATH_REQUIRED"));
    assert!(f
        .ports
        .import("skycraft", &source, true)
        .unwrap_err()
        .starts_with("UNSUPPORTED_PACKAGE"));
    assert!(f.calls().is_empty());
    let view = f.ports.import("bo2rust", &source, true).unwrap();
    same_json(
        &view,
        &format!(
            r#"{{"package":"bo2rust","prepared":{{"imported":true,"complete":true,"seeded":true,"digest":"{FAKE_DIGEST}","dropped":["client.skate_board"]}}}}"#
        ),
    );
    assert_eq!(
        f.calls(),
        vec![strings(&[
            "port-assets",
            "bo2rust",
            "--import",
            &source,
            "--yes",
            "--json"
        ])]
    );
    // This PC's BO2Rust for the port check: manifest version, rev and digest.
    let install = f.ports.install().unwrap().unwrap();
    assert_eq!(install.package.version, "0.2.0");
    assert_eq!(install.package.sha256, None);
    assert_eq!(install.digest, FAKE_DIGEST);
    f.set("not-ready");
    assert_eq!(f.ports.install().unwrap(), None);
    f.unset("not-ready");
    // No lobby host: no join details and no error.
    assert_eq!(f.ports.lobby().unwrap(), None);
    fs::write(f.root.join("hosting"), "10.0.0.197:4567").unwrap();
    assert_eq!(f.ports.lobby().unwrap(), Some(port_lobby()));
    // The window is in a friend's lobby: no join details for this one meanwhile.
    fs::write(f.root.join("remote"), "10.0.0.118:4567").unwrap();
    assert_eq!(f.ports.lobby().unwrap(), None);
    fs::remove_file(f.root.join("remote")).unwrap();
}

/// The hub's CLI seam pointed at a stand-in CLI: the same `Ports` methods and the
/// same catalog parsing as `CliPackages`, without `Ports::locate()`.
struct PortLookup(Ports);
impl PackageLookup for PortLookup {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage> {
        let ports = self.0.clone();
        Box::pin(async move {
            let manifest = with_ports(Ok(ports), |ports| ports.manifest(PORT_PACKAGE)).await?;
            catalog_package(id, &manifest)
        })
    }
    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async move {
            if id != PORT_PACKAGE {
                return Ok(None);
            }
            Ok(self.port_install().await?.map(|port| port.package))
        })
    }
    fn port_install(&self) -> Lookup<'_, Option<PortInstall>> {
        Box::pin(with_ports(Ok(self.0.clone()), Ports::install))
    }
    fn port_lobby(&self) -> Lookup<'_, Option<Join>> {
        Box::pin(with_ports(Ok(self.0.clone()), Ports::lobby))
    }
}

struct SocialDir(PathBuf);
impl SocialDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-desktop-ports-social-{}-{}",
            std::process::id(),
            new_id()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn config(&self, url: &str) -> SocialConfig {
        let mut config = SocialConfig::production(self.0.clone());
        config.default_relays = vec![RelayEntry::public(url, true, true)];
        config.discovery_relays.clear();
        config.allow_loopback_ws = true;
        config.timeout = Duration::from_secs(3);
        config
    }
}
impl Drop for SocialDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove synthetic social fixture");
    }
}

async fn local_relay() -> (LocalRelay, String) {
    // Reserve a loopback port first so a restricted sandbox fails promptly. Another
    // test can take the port between the probe and the bind; that race (AddrInUse)
    // is retried with a fresh port.
    let mut started = None;
    for _ in 0..16 {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("LocalRelay fixtures require permission to bind a loopback socket");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let relay = LocalRelay::builder().port(port).build();
        match relay.run().await {
            Ok(_) => {
                started = Some(relay);
                break;
            }
            Err(error) if format!("{error:?}").contains("AddrInUse") => continue,
            Err(error) => panic!("LocalRelay did not start: {error}"),
        }
    }
    let relay = started.expect("no free loopback port for LocalRelay after 16 tries");
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

/// A host (A) and a friend (B) who follow each other, each with its own stand-in
/// CLI and data folder.
struct Friends {
    a: Arc<SocialHub>,
    b: Arc<SocialHub>,
    a_pk: String,
    b_pk: String,
    b_dir: SocialDir,
    _a_dir: SocialDir,
    /// Both players' private keys, hex and nsec, for the diagnostics privacy scan.
    secrets: Vec<String>,
}
impl Friends {
    async fn new(url: &str, host_cli: &Fake, guest_cli: &Fake) -> Self {
        let (a_dir, b_dir) = (SocialDir::new(), SocialDir::new());
        let (a_keys, b_keys) = (Keys::generate(), Keys::generate());
        let (a_pk, b_pk) = (a_keys.public_key().to_hex(), b_keys.public_key().to_hex());
        let secrets = [&a_keys, &b_keys]
            .iter()
            .flat_map(|keys| {
                let secret = keys.secret_key();
                [secret.to_secret_hex(), secret.to_bech32().unwrap()]
            })
            .collect();
        let a = SocialHub::from_loaded(
            a_dir.config(url),
            LoadedIdentity::Local(a_keys),
            Arc::new(PortLookup(host_cli.ports.clone())),
        );
        let b = SocialHub::from_loaded(
            b_dir.config(url),
            LoadedIdentity::Local(b_keys),
            Arc::new(PortLookup(guest_cli.ports.clone())),
        );
        a.social_follow(b_pk.clone(), None).await.unwrap();
        b.social_follow(a_pk.clone(), None).await.unwrap();
        // Each learns the other follows back: a friend is a mutual follow.
        a.social_sync().await.unwrap();
        b.social_sync().await.unwrap();
        Self {
            a,
            b,
            a_pk,
            b_pk,
            b_dir,
            _a_dir: a_dir,
            secrets,
        }
    }
    /// A invites B to BO2Rust and B accepts; returns the invite id.
    async fn accepted_invite(&self) -> String {
        let sent = self
            .a
            .invite_send(self.b_pk.clone(), PORT_PACKAGE.into(), None)
            .await
            .unwrap();
        let id = sent.invite.0.invite_id;
        self.b.invites_sync().await.unwrap();
        self.b.invite_respond(id.clone(), true).await.unwrap();
        id
    }
    async fn shutdown(self) {
        self.a.shutdown().await;
        self.b.shutdown().await;
    }
}

/// Every IPC body and error the window could see, each scanned for the code the
/// moment it arrives (before any other check on it).
#[derive(Default)]
struct Seen(usize);
impl Seen {
    fn push(&mut self, (what, text): (&str, String)) {
        self.scan(what, text);
    }
    fn scan(&mut self, what: &str, text: String) -> String {
        assert_no_code(&text, what);
        self.0 += 1;
        text
    }
}

async fn sessions_sent(hub: &Arc<SocialHub>) -> usize {
    hub.signal
        .lock()
        .await
        .clone()
        .unwrap()
        .sent()
        .iter()
        .filter(|record| matches!(record.message, SignalMessage::Session { .. }))
        .count()
}

#[tokio::test]
async fn ja13_host_invite_join_admit_and_stop_through_the_backend() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("ja13-host"), Fake::port("ja13-guest"));
    // A stand-in that also puts the code into every other result: only the members
    // the desktop types name may pass.
    host_cli.set("leak");
    guest_cli.set("leak");
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    // Every IPC body and error the window could see in this journey.
    let mut seen = Seen::default();

    let sent = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap();
    // P4.7: packageVersion is the manifest version, with no packageSha256.
    assert_eq!(sent.invite.0.package_version, "0.2.0");
    assert_eq!(sent.invite.0.package_sha256, None);
    let id = sent.invite.0.invite_id.clone();
    seen.push(("invite_send", body(sent)));
    seen.push(("guest invites_sync", body(b.invites_sync().await.unwrap())));
    seen.push((
        "invite_respond",
        body(b.invite_respond(id.clone(), true).await.unwrap()),
    ));

    // Not hosting: the accept arrives, the backend asks the CLI, and nothing is sent.
    let sync = a.invites_sync().await.unwrap();
    assert_eq!(sync.invites.hosted[0].0.state, HostedInviteState::Accepted);
    seen.push(("host invites_sync", body(sync)));
    assert_eq!(sessions_sent(a).await, 0);
    assert!(host_cli
        .calls()
        .contains(&strings(&["port-invite", "bo2rust", "--json"])));

    // The window cannot send BO2Rust join details, even complete ones.
    let error = a
        .invite_send_session(id.clone(), port_lobby())
        .await
        .err()
        .unwrap();
    assert!(error.starts_with("SIGNAL_INVALID:"), "{error}");
    seen.push(("invite_send_session", error));
    assert_eq!(sessions_sent(a).await, 0);

    // No RFC1918 candidate: refused before any CLI call.
    let before = host_cli.calls().len();
    let error = host(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![
            routed("100.64.0.7"),
            routed("169.254.1.2"),
            routed("fd00::1"),
        ],
    )
    .await
    .unwrap_err();
    assert!(error.starts_with("NO_LAN_ADDRESS:"), "{error}");
    seen.push(("port_host refused", error));
    assert_eq!(host_cli.calls().len(), before);

    // Hosting on the routed 10.0.0.197 sends exactly one session to the accepted invite.
    let hosted = host(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("169.254.1.2"), routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let hosted = seen.scan("port_host", hosted);
    same_json(
        &hosted,
        r#"{"package":"bo2rust","sessionId":"host-session","address":"10.0.0.197:4567"}"#,
    );
    assert!(host_cli.calls().contains(&strings(&[
        "launch",
        "bo2rust",
        "--host",
        "--lan-address",
        "10.0.0.197",
        "--yes",
        "--json"
    ])));
    assert_eq!(sessions_sent(a).await, 1);
    // Later syncs and sweeps send no second session.
    let sync = a.invites_sync().await.unwrap();
    assert_eq!(
        sync.invites.hosted[0].0.state,
        HostedInviteState::SessionSent
    );
    seen.push(("host invites_sync hosting", body(sync)));
    assert!(a.send_port_sessions().await.is_empty());
    assert_eq!(sessions_sent(a).await, 1);
    let view = status(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    let view = seen.scan("host port_status", view);
    assert!(view.contains(r#""kind":"host""#), "{view}");
    assert!(
        !view.contains("codeScan") && !view.contains("lobbyOpen"),
        "{view}"
    );

    // Friend: joinable and ready; the window sees only where to join.
    let sync = b.invites_sync().await.unwrap();
    assert_eq!(sync.invites.received[0].compat, Some(Compat::Ready));
    let ReceivedInviteState::Joinable { descriptor, .. } = &sync.invites.received[0].invite.state
    else {
        panic!("the accepted BO2Rust invite must be joinable")
    };
    // Positive control: the backend holds the full join, code included.
    assert_eq!(descriptor.join, port_lobby());
    let text = seen.scan("guest invites_sync joinable", body(sync));
    let InvokeBody::Json(value) = parse(text).unwrap() else {
        panic!("JSON")
    };
    same_json(
        &value["received"][0]["state"]["descriptor"]["join"].to_string(),
        r#"{"kind":"port-lobby","host":"10.0.0.197","port":4567}"#,
    );
    seen.push(("guest invites_get", body(b.invites_get().await.unwrap())));

    // Join with no game running (SD13): Play opens B's own lobby, then its window
    // moves into A's lobby. The request reaches the CLI on stdin only.
    let joined = join(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        id.clone(),
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap();
    let joined = seen.scan("port_join", joined);
    same_json(
        &joined,
        &format!(
            r#"{{"package":"bo2rust","sessionId":"host-session","op":"join","state":"admitted","server":"10.0.0.197:4567","inviteId":"{id}"}}"#
        ),
    );
    let stdin = fs::read_to_string(guest_cli.root.join("stdin.json")).unwrap();
    assert_eq!(stdin, expected_request_for(&id));
    let calls = guest_cli.calls();
    let opened = calls
        .iter()
        .position(|call| {
            *call
                == strings(&[
                    "launch",
                    "bo2rust",
                    "--host",
                    "--lan-address",
                    "10.0.0.118",
                    "--yes",
                    "--json",
                ])
        })
        .expect("Join opens the guest's own lobby first");
    let switched = calls
        .iter()
        .position(|call| *call == strings(&["port-switch", "bo2rust", "--join", "--json"]))
        .expect("then moves its window");
    assert!(opened < switched);
    for call in host_cli.calls().iter().chain(guest_cli.calls().iter()) {
        assert_no_code(&call.join(" "), "a CLI argument");
    }

    // The window was admitted, so the invite reads joined at once.
    let lists = b.invites_get().await.unwrap();
    assert!(matches!(
        lists.received[0].invite.state,
        ReceivedInviteState::Joined { .. }
    ));
    seen.push(("guest invites_get joined", body(lists)));
    // The guest's page reads where its window is.
    let view = status(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    let view = seen.scan("guest port_status remote", view);
    assert!(view.contains(r#""kind":"host""#), "{view}");
    assert!(view.contains(r#""state":"remote""#), "{view}");
    assert!(view.contains(r#""server":"10.0.0.197:4567""#), "{view}");

    // Stop: the host's session-sent invite is revoked.
    let stopped = stop(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    let stopped = seen.scan("port_stop", stopped);
    same_json(
        &stopped,
        r#"{"package":"bo2rust","stopped":true,"exits":[{"role":"server-lobby-host","code":0}]}"#,
    );
    assert_eq!(
        a.invites_get().await.unwrap().hosted[0].0.state,
        HostedInviteState::Revoked
    );
    seen.push((
        "guest port_stop",
        stop(
            b,
            &guest_runtime,
            guest_cli.ports.clone(),
            PORT_PACKAGE.into(),
        )
        .await
        .unwrap(),
    ));

    // The scan above covered every IPC body and error of this journey.
    assert_eq!(seen.0, 16);
    // Positive controls: the code is where it belongs, so the scan is not vacuous.
    assert!(stdin.contains(FAKE_CODE));
    let state = fs::read_to_string(friends.b_dir.0.join("signal").join(SIGNAL_STATE_FILE)).unwrap();
    assert!(state.contains(FAKE_CODE));
    friends.shutdown().await;
}

#[tokio::test]
async fn ja13_port_join_refuses_a_revoked_invite_before_the_cli() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("revoke-host"), Fake::port("revoke-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let host_runtime = PortRuntime::default();
    let guest_runtime = &PortRuntime::default();
    // Hosting first: the accept then arrives while the lobby runs, and the host's
    // next invite sync sends the join details by itself (SD10).
    host(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = friends.accepted_invite().await;
    assert_eq!(sessions_sent(a).await, 0);
    let sync = a.invites_sync().await.unwrap();
    assert_eq!(
        sync.invites.hosted[0].0.state,
        HostedInviteState::SessionSent
    );
    assert_eq!(sessions_sent(a).await, 1);
    let sync = b.invites_sync().await.unwrap();
    assert_eq!(sync.invites.received[0].compat, Some(Compat::Ready));
    let switches = |cli: &Fake| {
        cli.calls()
            .iter()
            .filter(|call| call.first().map(String::as_str) == Some("port-switch"))
            .count()
    };
    let run = || {
        join(
            b,
            guest_runtime,
            guest_cli.ports.clone(),
            id.clone(),
            true,
            vec![routed("10.0.0.118")],
        )
    };

    // Negative control: the same invite before the revoke reaches the CLI. A CLI
    // error without the code passes verbatim, so the window can read its code.
    guest_cli.set("host-gone");
    let error = run().await.unwrap_err();
    assert_eq!(
        error,
        "HOST_UNREACHABLE: The friend's lobby could not be reached (CLI exit 1)"
    );
    // The guest's own lobby, opened for that join, keeps running.
    assert!(guest_cli.root.join("hosting").exists());
    guest_cli.unset("host-gone");
    // A CLI that quoted its stdin: the window's error still has no code.
    guest_cli.set("echo");
    let before = switches(&guest_cli);
    let error = run().await.unwrap_err();
    assert_no_code(&error, "the join error");
    assert_eq!(switches(&guest_cli), before + 1);
    assert_eq!(
        error,
        "INVITE_INVALID: Joining failed. The session log has the details"
    );
    // Positive control: that CLI did receive the code on stdin.
    assert!(fs::read_to_string(guest_cli.root.join("stdin.json"))
        .unwrap()
        .contains(FAKE_CODE));
    guest_cli.unset("echo");

    // The port check refuses before any launch (SD7).
    guest_cli.set("other-digest");
    let error = run().await.unwrap_err();
    assert!(error.starts_with("PREPARED_MISMATCH:"), "{error}");
    guest_cli.unset("other-digest");
    guest_cli.set("other-rev");
    let error = run().await.unwrap_err();
    assert_eq!(
        error,
        "REV_MISMATCH: Your friend runs BO2Rust 11111111; you have 33333333. Use the same BO2Rust version."
    );
    guest_cli.unset("other-rev");
    guest_cli.set("not-ready");
    assert!(run().await.unwrap_err().starts_with("INSTALL_REQUIRED:"));
    guest_cli.unset("not-ready");
    assert_eq!(switches(&guest_cli), before + 1);

    // The host stops: its session-sent invite is revoked, and port_join refuses the
    // friend's copy before any CLI call.
    stop(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    b.invites_sync().await.unwrap();
    assert_eq!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Revoked
    );
    let calls = guest_cli.calls().len();
    let error = run().await.unwrap_err();
    assert_eq!(error, "SIGNAL_FLOW: Your friend cancelled this invite.");
    assert_eq!(guest_cli.calls().len(), calls);
    // Unknown invites and unconfirmed joins are refused before any CLI call too.
    assert!(join(
        b,
        guest_runtime,
        guest_cli.ports.clone(),
        "f".repeat(32),
        true,
        vec![routed("10.0.0.118")]
    )
    .await
    .unwrap_err()
    .starts_with("SIGNAL_FLOW:"));
    assert!(join(
        b,
        guest_runtime,
        guest_cli.ports.clone(),
        id.clone(),
        false,
        vec![routed("10.0.0.118")]
    )
    .await
    .unwrap_err()
    .starts_with("CONFIRMATION_REQUIRED"));
    assert_eq!(guest_cli.calls().len(), calls);
    friends.shutdown().await;
}

/// SD13 (Emma, 2026-11-30: any player hosts, invites go out while the game runs, and a
/// Join moves the running game). Both players pressed Play, so both host. B's Join of
/// A's lobby moves B's window into it: nothing stops or launches, B's own lobby keeps
/// running and the invite it sent A stays valid. While B is away its lobby's join
/// details wait; Back to my lobby sends them. Every step lands in
/// `desktop/port-actions.log` by code only.
#[tokio::test]
async fn sd13_join_while_hosting_moves_the_window_and_keeps_the_players_lobby() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd13-host"), Fake::port("sd13-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    // Both press Play before anyone invites.
    for (hub, runtime, cli, lan) in [
        (a, &host_runtime, &host_cli, "10.0.0.197"),
        (b, &guest_runtime, &guest_cli, "10.0.0.118"),
    ] {
        host(
            hub,
            runtime,
            cli.ports.clone(),
            PORT_PACKAGE.into(),
            true,
            vec![routed(lan)],
        )
        .await
        .unwrap();
    }
    // B invited A too, and A accepted: B's lobby sent A its join details.
    let back = b
        .invite_send(friends.a_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    a.invites_sync().await.unwrap();
    a.invite_respond(back.clone(), true).await.unwrap();
    b.invites_sync().await.unwrap();
    assert_eq!(sessions_sent(b).await, 1);
    // A invites B; B accepts; A's lobby sends the join details.
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    let sync = b.invites_sync().await.unwrap();
    let mine = sync
        .invites
        .received
        .iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap();
    assert_eq!(mine.compat, Some(Compat::Ready));
    let count = |name: &str| {
        guest_cli
            .calls()
            .iter()
            .filter(|call| call.first().map(String::as_str) == Some(name))
            .count()
    };
    let before = (count("launch"), count("stop"));

    let joined = join(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        id.clone(),
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap();
    same_json(
        &joined,
        &format!(
            r#"{{"package":"bo2rust","sessionId":"host-session","op":"join","state":"admitted","server":"10.0.0.197:4567","inviteId":"{id}"}}"#
        ),
    );
    // Nothing stopped or launched; the same session's window switched.
    assert_eq!((count("launch"), count("stop")), before);
    assert_eq!(count("port-switch"), 1);
    assert!(guest_cli.root.join("hosting").exists());
    assert_eq!(
        fs::read_to_string(guest_cli.root.join("remote")).unwrap(),
        "10.0.0.197:4567"
    );
    // B's invite to A is not revoked: B's lobby still runs.
    a.invites_sync().await.unwrap();
    let kept = a
        .invites_get()
        .await
        .unwrap()
        .received
        .into_iter()
        .find(|entry| entry.invite.invite_id == back)
        .unwrap();
    assert!(
        matches!(kept.invite.state, ReceivedInviteState::Joinable { .. }),
        "{:?}",
        kept.invite.state
    );
    // Away: B's own lobby gives no join details meanwhile.
    assert_eq!(guest_cli.ports.lobby().unwrap(), None);
    let (_, facts) = status_view(&guest_cli.ports.status(PORT_PACKAGE).unwrap()).unwrap();
    assert!(facts.running && facts.hosting && facts.away);

    // Back to my lobby: the window goes home and join details resume.
    let home = switch(
        b,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
        "home".into(),
    )
    .await
    .unwrap();
    same_json(
        &home,
        r#"{"package":"bo2rust","sessionId":"host-session","op":"home","state":"admitted","server":"10.0.0.118:4567"}"#,
    );
    assert_eq!(
        guest_cli
            .ports
            .lobby()
            .unwrap()
            .map(|join| join.validate().is_ok()),
        Some(true)
    );
    let left = switch(
        b,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
        "leave".into(),
    )
    .await
    .unwrap();
    assert!(left.contains(r#""state":"left""#), "{left}");
    assert!(switch(
        b,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
        "stop".into()
    )
    .await
    .unwrap_err()
    .starts_with("UNKNOWN_SWITCH"));
    assert_eq!((count("launch"), count("stop")), before);

    // The action log: codes only, never the join code or an address.
    let log = fs::read_to_string(guest_cli.ports.actions_log()).unwrap();
    let lines: Vec<&str> = log
        .lines()
        .map(|line| line.split_once(' ').unwrap().1)
        .collect();
    assert_eq!(
        lines,
        [
            "play ok".to_string(),
            format!("switch-join invite={id} ok"),
            "switch-home ok".to_string(),
            "switch-leave ok".to_string(),
        ]
    );
    assert_no_code(&log, "the action log");
    assert!(!log.contains("10.0.0."), "{log}");
    friends.shutdown().await;
}

/// SD13: a join that fails leaves the player's own lobby running and says why; a Test
/// session (two windows) cannot change lobbies and keeps running too.
#[tokio::test]
async fn sd13_a_failed_join_keeps_the_players_own_lobby() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd13f-host"), Fake::port("sd13f-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    for (hub, runtime, cli, lan) in [
        (a, &host_runtime, &host_cli, "10.0.0.197"),
        (b, &guest_runtime, &guest_cli, "10.0.0.118"),
    ] {
        host(
            hub,
            runtime,
            cli.ports.clone(),
            PORT_PACKAGE.into(),
            true,
            vec![routed(lan)],
        )
        .await
        .unwrap();
    }
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    let run = || {
        join(
            b,
            &guest_runtime,
            guest_cli.ports.clone(),
            id.clone(),
            true,
            vec![routed("10.0.0.118")],
        )
    };
    guest_cli.set("host-gone");
    let error = run().await.unwrap_err();
    assert_eq!(
        error,
        "HOST_UNREACHABLE: The friend's lobby could not be reached (CLI exit 1)"
    );
    assert!(guest_cli.root.join("hosting").exists());
    assert!(!guest_cli.root.join("remote").exists());
    guest_cli.unset("host-gone");
    // A Test session: refused by the CLI; nothing is stopped.
    guest_cli.set("playing");
    let error = run().await.unwrap_err();
    assert!(error.starts_with("SWITCH_UNSUPPORTED:"), "{error}");
    guest_cli.unset("playing");

    assert!(!guest_cli
        .calls()
        .iter()
        .any(|call| call.first().map(String::as_str) == Some("stop")));
    let log = fs::read_to_string(guest_cli.ports.actions_log()).unwrap();
    assert!(
        log.lines().any(|line| line.ends_with(&format!(
            " switch-join invite={id} error=HOST_UNREACHABLE"
        ))),
        "{log}"
    );
    // A switch whose code scan found the friend's code is admitted, and the action log
    // says so by code only.
    guest_cli.set("scan-found");
    run().await.unwrap();
    guest_cli.unset("scan-found");
    let log = fs::read_to_string(guest_cli.ports.actions_log()).unwrap();
    assert!(
        log.lines()
            .any(|line| line.ends_with(&format!(" switch-code-scan invite={id} error=CODE_FOUND"))),
        "{log}"
    );
    assert!(!log.contains("client-a.log"), "{log}");
    friends.shutdown().await;
}

/// Polls B's presence view until A shows `state` (and the package, when given).
async fn sees(
    hub: &Arc<SocialHub>,
    npub: &str,
    state: ContactPresenceState,
    package: Option<(&str, &str)>,
) {
    for _ in 0..300 {
        let found = hub
            .presence_get()
            .await
            .unwrap()
            .contacts
            .into_iter()
            .find(|entry| entry.npub == npub);
        if let Some(entry) = found {
            if entry.state == state
                && entry.package_id.as_deref() == package.map(|(id, _)| id)
                && entry.package_title.as_deref() == package.map(|(_, title)| title)
            {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("expected {state:?} {package:?} presence");
}

/// JF7: while a lobby runs, `watch` sends join details to a friend who just accepted,
/// with no Invites panel check on the host (that one runs every 90 s).
#[tokio::test]
async fn watch_sends_join_details_soon_after_a_friend_accepts() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("prompt-host"), Fake::port("prompt-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let runtime = PortRuntime::default();
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id
        .clone();
    assert!(runtime.start_watch());
    let friend = async {
        b.invites_sync().await.unwrap();
        b.invite_respond(id.clone(), true).await.unwrap();
        while sessions_sent(a).await == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The friend looks while the lobby runs; ending it revokes the invite.
        b.invites_sync().await.unwrap();
        let state = b.invites_get().await.unwrap().received[0]
            .invite
            .state
            .clone();
        host_cli.unset("hosting");
        state
    };
    let (_, state) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(
            watch(
                a,
                &runtime,
                || Ok(host_cli.ports.clone()),
                Duration::from_millis(50),
            ),
            friend,
        )
    })
    .await
    .expect("join details were not sent while the lobby ran");
    assert_eq!(sessions_sent(a).await, 1);
    assert!(
        matches!(state, ReceivedInviteState::Joinable { .. }),
        "{state:?}"
    );
    friends.shutdown().await;
}

/// LX5: after Accept, `details_watch` on the friend's PC fetches the join details by
/// itself (no Invites panel check, which runs every 90 s while Play together is
/// closed), writes one diagnostics line, and ends once nothing waits. The host's
/// look returns the invite it sent, which `Ports::sent` records.
#[tokio::test]
async fn details_watch_fetches_join_details_soon_after_accept() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("lx5-host"), Fake::port("lx5-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let runtime = PortRuntime::default();
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id
        .clone();
    b.invites_sync().await.unwrap();
    b.invite_respond(id.clone(), true).await.unwrap();
    // Nothing reached the friend yet: one look finds the invite still waiting.
    let look = b.look_for_details().await;
    assert!(look.waiting && look.arrived.is_empty(), "{look:?}");
    let sent = a.sync_port_invites().await;
    assert_eq!(sent, vec![id.clone()]);
    host_cli.ports.sent(a, sent);
    let lines = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&lines);
    tokio::time::timeout(
        Duration::from_secs(30),
        crate::signal::details_watch(
            b,
            Duration::from_millis(50),
            move |action, invite, result| {
                log.lock().unwrap().push(format!(
                    "{action} {} {}",
                    invite.unwrap_or("-"),
                    result.is_ok()
                ));
            },
        ),
    )
    .await
    .expect("the details watch did not end after the details arrived");
    assert!(matches!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Joinable { .. }
    ));
    assert_eq!(
        *lines.lock().unwrap(),
        vec![format!("details-received {id} true")]
    );
    assert!(!b.details_watch.load(std::sync::atomic::Ordering::SeqCst));
    let host_log = std::fs::read_to_string(host_cli.ports.actions_log()).unwrap();
    assert!(
        host_log
            .lines()
            .any(|line| line.ends_with(&format!(" details-sent invite={id} ok"))),
        "{host_log}"
    );
    // With nothing awaited, a look fetches nothing and a watch ends at once.
    let look = b.look_for_details().await;
    assert!(
        !look.waiting && !look.changed && look.error.is_none(),
        "{look:?}"
    );
    friends.shutdown().await;
}

/// LX5, the Mac on 2026-11-29: an app that just started still read an old invite as
/// joinable, because the host's revoke (its Stop) was on the relay but not yet fetched.
/// Join now fetches first: it is refused as cancelled and the CLI never starts.
#[tokio::test]
async fn join_fetches_a_revoke_before_joining_a_lobby_that_is_gone() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("lx5-stale-host"), Fake::port("lx5-stale-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    host(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    assert!(matches!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Joinable { .. }
    ));
    // The host stops: the invite is revoked on the relay; B has not looked since.
    stop(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    let error = join(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        id,
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap_err();
    assert!(error.contains("cancelled this invite"), "{error}");
    assert!(
        !guest_cli.calls().iter().any(|call| matches!(
            call.first().map(String::as_str),
            Some("launch" | "port-switch")
        )),
        "the CLI was started for a revoked invite"
    );
    friends.shutdown().await;
}

/// JF7: a lobby that ends by itself (the stand-in stops reporting it, as when the
/// host window closes) is noticed by `watch` with no page asking: the sent invite is
/// revoked and presence returns to Online. Failed looks end the watcher.
#[tokio::test]
async fn watch_follows_a_session_that_ends_by_itself() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("watch-host"), Fake::port("watch-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let runtime = PortRuntime::default();
    let a_npub = nosblox_social::npub(&nosblox_social::parse_public_key(&friends.a_pk).unwrap());
    // Friends see each other's status with no setting (D6).
    a.presence_set(false).await.unwrap();
    sees(b, &a_npub, ContactPresenceState::Online, None).await;
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id
        .clone();
    b.invites_sync().await.unwrap();
    b.invite_respond(id, true).await.unwrap();
    a.invites_sync().await.unwrap();
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    assert_eq!(sessions_sent(a).await, 1);
    // Online or Offline only: hosting does not change what friends see.
    sees(b, &a_npub, ContactPresenceState::Online, None).await;
    assert!(runtime.start_watch());
    host_cli.unset("hosting");
    let looks = std::sync::atomic::AtomicUsize::new(0);
    tokio::time::timeout(
        Duration::from_secs(30),
        watch(
            a,
            &runtime,
            || {
                looks.fetch_add(1, Ordering::Relaxed);
                Ok(host_cli.ports.clone())
            },
            Duration::from_millis(50),
        ),
    )
    .await
    .unwrap();
    assert_eq!(looks.load(Ordering::Relaxed), 1);
    assert_eq!(
        a.invites_get().await.unwrap().hosted[0].0.state,
        HostedInviteState::Revoked
    );
    sees(b, &a_npub, ContactPresenceState::Online, None).await;

    // A watcher whose looks keep failing gives up after WATCH_FAILURES of them.
    assert!(runtime.start_watch());
    runtime.set_running(true);
    let looks = std::sync::atomic::AtomicUsize::new(0);
    tokio::time::timeout(
        Duration::from_secs(30),
        watch(
            a,
            &runtime,
            || {
                looks.fetch_add(1, Ordering::Relaxed);
                Err("CLI_MISSING: stand-in".into())
            },
            Duration::from_millis(1),
        ),
    )
    .await
    .unwrap();
    assert_eq!(looks.load(Ordering::Relaxed), WATCH_FAILURES as usize);
    assert!(runtime.start_watch());
    friends.shutdown().await;
}

// ---- HX14: port remove and the pinned-release steps ---------------------------

/// A stand-in `nosblox` for `remove` and `release plan|setup|approve|remove`, with the
/// members the real CLI prints plus a `leak` member the window must never get.
/// Arguments are logged as in FAKE_CLI. Control files in its root: `replaces` (one
/// name per line) is the plan's `setupReplaces`; `unlisted` makes every writing
/// release command fail with NOT_LISTED.
const FAKE_RELEASE_CLI: &str = r##"
use std::io::Write;
use std::path::PathBuf;
const DIGEST: &str = "5555555555555555555555555555555555555555555555555555555555555555";
fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}
fn plan(id: &str, stage: &str, replaces: &str) -> String {
    let digest = if stage == "obtain" { "null".to_string() } else { format!("\"{DIGEST}\"") };
    format!(r#"{{"schema":"nosblox-release-plan/v1","package":"{id}","version":"1.0.0","title":"Fixture Release","entryKind":"source-port","licenceSpdx":"MIT","repo":"https://example.test/fixture","platform":"windows","stage":"{stage}","obtain":[{{"id":"win","filename":"fixture-win.zip","size":3,"sha256":"{d}","sourceUrl":"https://example.test/fixture-win.zip","checkedOn":"2026-11-19","acquiredBy":"Fixture reviewer","acquisition":"manual","format":"zip","cached":false,"steps":"Put the file in Downloads."}}],"unpack":[],"run":{{"artifact":"win","exe":"bin/game.exe","exePath":"C:/leak/bin/game.exe","workingDir":"C:/leak","args":["--level","one"],"userFiles":[]}},"approvalsKnown":{known},"approvals":[],"writes":["C:/data/ports/{id}/release"],"keeps":["The cache"],"runtimeDownloads":{{"declared":false,"description":"","sources":[]}},"setupReplaces":[{replaces}],"digest":{digest},"remove":{{"package":"{id}","remove":null,"keep":["Session logs"]}},"leak":"C:/leak"}}"#, d = "d".repeat(64), known = stage != "obtain")
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = args.iter().position(|a| a == "--data-dir").map(|at| PathBuf::from(&args[at + 1])).unwrap();
    let root = data.parent().unwrap().to_path_buf();
    let command: Vec<String> = args.iter().skip(4).cloned().collect();
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(root.join("calls.log")).unwrap();
    writeln!(log, "{}", command.join("\u{1f}")).unwrap();
    let flag = |name: &str| command.iter().any(|a| a == name);
    let value = |name: &str| command.iter().position(|a| a == name).map(|at| command[at + 1].clone());
    let replaces = std::fs::read_to_string(root.join("replaces")).unwrap_or_default().lines().map(|line| format!("\"{line}\"")).collect::<Vec<_>>().join(",");
    let writing = matches!(command.get(1).map(String::as_str), Some("setup" | "approve"));
    if command.first().map(String::as_str) == Some("release") && writing && root.join("unlisted").exists() {
        fail("NOT_LISTED: fixture-release is not in the nosblox catalog");
    }
    match (command.first().map(String::as_str), command.get(1).map(String::as_str)) {
        (Some("remove"), _) => {
            let saves = if flag("--remove-saves") { r#",{"name":"saves","path":"C:/data/ports/bo2rust/saves","files":1,"bytes":2}"# } else { "" };
            let kept = if flag("--remove-saves") { r#"["C:/data/ports/bo2rust/sessions"]"# } else { r#"["C:/data/ports/bo2rust/saves","C:/data/ports/bo2rust/sessions"]"# };
            println!(r#"{{"package":"bo2rust","removed":[{{"name":"runtime","path":"C:/data/ports/bo2rust/runtime","files":3,"bytes":30}}{saves}],"kept":{kept},"leftovers":[],"leak":"x"}}"#);
        }
        (Some("release"), Some("plan")) => println!("{}", plan(&command[2], "obtain", &replaces)),
        (Some("release"), Some("setup")) => println!(r#"{{"package":"{}","obtained":[{{"artifact":"win","filename":"fixture-win.zip","from":"C:/Users/leak/Downloads/fixture-win.zip","cached":"C:/data/cache/d"}}],"downloaded":[],"setup":{{"package":"{0}","version":"1.0.0","platform":"windows","unpacked":[{{"artifact":"win","sha256":"{d}","dir":"C:/data/ports/{0}/release/{d}","files":4,"bytes":40,"reused":false}}],"replaced":[{replaces}],"leftovers":[]}},"plan":{}}}"#, command[2], plan(&command[2], "approve", ""), d = "d".repeat(64)),
        (Some("release"), Some("approve")) => {
            if value("--expect-plan").as_deref() != Some(DIGEST) { fail("PLAN_CHANGED: the plan changed; review it again") }
            println!(r#"{{"package":"{}","digest":"{DIGEST}","approved":[{{"name":"win/bin/game.exe","size":3,"sha256":"{}"}}],"leak":"x"}}"#, command[2], "e".repeat(64));
        }
        (Some("release"), Some("remove")) => println!(r#"{{"package":"{}","removed":{{"path":"C:/data/ports/{0}/release","files":4,"bytes":40,"unrecorded":["win/fixture-run.txt"]}},"keep":["Session logs"],"leftovers":[],"leak":"x"}}"#, command[2]),
        _ => fail(&format!("UNKNOWN_COMMAND: {}", command.join(" "))),
    }
}
"##;
const FAKE_RELEASE_DIGEST: &str =
    "5555555555555555555555555555555555555555555555555555555555555555";

/// The JSON value of a view, for member checks (the type stays Tauri's).
macro_rules! json_of {
    ($text:expr) => {{
        let InvokeBody::Json(value) = parse(String::from($text)).unwrap() else {
            panic!("JSON expected")
        };
        value
    }};
}

#[test]
fn remove_and_release_arguments_are_exact_admitted_and_need_confirmation() {
    // Port remove: BO2Rust only, saves only when chosen.
    assert_eq!(
        remove_args("bo2rust", true, false).unwrap(),
        os(&["remove", "bo2rust", "--yes", "--json"])
    );
    assert_eq!(
        remove_args("bo2rust", true, true).unwrap(),
        os(&["remove", "bo2rust", "--yes", "--remove-saves", "--json"])
    );
    for saves in [false, true] {
        assert!(remove_args("bo2rust", false, saves)
            .unwrap_err()
            .starts_with("CONFIRMATION_REQUIRED"));
    }
    for package in ["skycraft", "BO2Rust", "", "../bo2rust", "fixture-release"] {
        assert!(remove_args(package, true, false)
            .unwrap_err()
            .starts_with("UNSUPPORTED_PACKAGE"));
    }
    // Release ids: the CLI's rule, never a flag, never a path.
    for package in [
        "", "-x", "--yes", "Fixture", "a b", "../x", "x/y", "x\\y", "ünï",
    ] {
        assert!(
            release_package(package)
                .unwrap_err()
                .starts_with("UNSUPPORTED_PACKAGE"),
            "{package}"
        );
        assert!(release_plan_args(package).is_err());
        assert!(release_setup_args(package, true, false).is_err());
        assert!(release_approve_args(package, FAKE_RELEASE_DIGEST, true).is_err());
        assert!(release_remove_args(package, true).is_err());
    }
    assert!(release_package(&"a".repeat(81)).is_err());
    assert_eq!(release_package(&"a".repeat(80)).unwrap().len(), 80);
    assert_eq!(
        release_plan_args("fixture-release").unwrap(),
        os(&["release", "plan", "fixture-release", "--json"])
    );
    assert_eq!(
        release_setup_args("fixture-release", true, false).unwrap(),
        os(&["release", "setup", "fixture-release", "--yes", "--json"])
    );
    assert_eq!(
        release_setup_args("fixture-release", true, true).unwrap(),
        os(&[
            "release",
            "setup",
            "fixture-release",
            "--yes",
            "--approve-download",
            "--json"
        ])
    );
    assert_eq!(
        release_approve_args("fixture-release", FAKE_RELEASE_DIGEST, true).unwrap(),
        os(&[
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            FAKE_RELEASE_DIGEST,
            "--yes",
            "--json"
        ])
    );
    assert_eq!(
        release_remove_args("fixture-release", true).unwrap(),
        os(&["release", "remove", "fixture-release", "--yes", "--json"])
    );
    // Every write needs the explicit confirmation.
    assert!(release_setup_args("fixture-release", false, true)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert!(
        release_approve_args("fixture-release", FAKE_RELEASE_DIGEST, false)
            .unwrap_err()
            .starts_with("CONFIRMATION_REQUIRED")
    );
    assert!(release_remove_args("fixture-release", false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    // Approval needs a complete reviewed digest.
    for digest in [
        String::new(),
        "5555".into(),
        "5".repeat(63),
        "A".repeat(64),
        "g".repeat(64),
    ] {
        assert!(release_approve_args("fixture-release", &digest, true)
            .unwrap_err()
            .starts_with("PLAN_CHANGED"));
    }
}

#[test]
fn remove_and_release_commands_are_registered_with_bounds() {
    let main = include_str!("main.rs");
    for command in [
        "ports::port_remove,",
        "ports::release_plan,",
        "ports::release_setup,",
        "ports::release_approve,",
        "ports::release_remove,",
    ] {
        assert!(main.contains(command), "{command}");
    }
    let bounds = Bounds::default();
    assert!(bounds.remove.kill_tree && bounds.remove.timeout >= Duration::from_secs(10 * 60));
    // Above the fetch's own 60 s limit plus a 512 MiB unpack; nothing it starts survives.
    assert!(bounds.release.kill_tree && bounds.release.timeout >= Duration::from_secs(10 * 60));
    // Release writes wait for each other.
    let release = ReleaseBusy::take().unwrap();
    assert!(ReleaseBusy::take().unwrap_err().starts_with("RELEASE_BUSY"));
    drop(release);
    assert!(ReleaseBusy::take().is_ok());
}

#[test]
fn port_remove_through_a_fixture_cli_needs_confirmation_and_shows_only_its_members() {
    let f = Fake::compile("remove", FAKE_RELEASE_CLI);
    assert!(f
        .ports
        .remove("bo2rust", false, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert!(f.calls().is_empty(), "the CLI ran without confirmation");
    let kept = f.ports.remove("bo2rust", true, false).unwrap();
    let value = json_of!(kept.clone());
    assert_eq!(value["removed"][0]["name"], "runtime");
    assert_eq!(value["removed"].as_array().unwrap().len(), 1);
    assert!(value["kept"][0].as_str().unwrap().ends_with("saves"));
    assert!(!kept.contains("leak"), "{kept}");
    let all = json_of!(f.ports.remove("bo2rust", true, true).unwrap());
    assert_eq!(all["removed"][1]["name"], "saves");
    assert_eq!(
        f.calls(),
        vec![
            vec!["remove", "bo2rust", "--yes", "--json"],
            vec!["remove", "bo2rust", "--yes", "--remove-saves", "--json"],
        ]
    );
}

#[test]
fn release_steps_through_a_fixture_cli_bind_what_the_player_saw() {
    let f = Fake::compile("release", FAKE_RELEASE_CLI);
    let id = "fixture-release";
    // Plan: the consent screen's members only; the run target's paths stay in the CLI.
    let plan = f.ports.release_plan(id).unwrap();
    let value = json_of!(plan.clone());
    assert_eq!(value["stage"], "obtain");
    assert_eq!(value["title"], "Fixture Release");
    assert_eq!(value["obtain"][0]["filename"], "fixture-win.zip");
    assert_eq!(value["run"]["exe"], "bin/game.exe");
    assert!(value["digest"].is_null());
    assert!(value["remove"]["remove"].is_null());
    for member in ["leak", "exePath", "workingDir", "schema", "platform"] {
        assert!(!plan.contains(member), "{member}: {plan}");
    }
    // Setup: refused before any CLI call without confirmation.
    assert!(f
        .ports
        .release_setup(id, false, false, vec![])
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    assert_eq!(f.calls().len(), 1);
    // Setup deletes what the program wrote in a folder unpacked fresh: only the exact
    // list the player saw, else nothing runs but the plan.
    fs::write(
        f.root.join("replaces"),
        "win/saves/slot1.sav\nwin/settings.cfg\n",
    )
    .unwrap();
    assert!(f
        .ports
        .release_setup(id, true, false, vec!["win/settings.cfg".into()])
        .unwrap_err()
        .starts_with("PLAN_CHANGED"));
    assert!(f
        .ports
        .release_setup(id, true, false, vec![])
        .unwrap_err()
        .starts_with("PLAN_CHANGED"));
    let done = f
        .ports
        .release_setup(
            id,
            true,
            true,
            vec!["win/settings.cfg".into(), "win/saves/slot1.sav".into()],
        )
        .unwrap();
    let value = json_of!(done.clone());
    assert_eq!(value["setup"]["unpacked"][0]["files"], 4);
    assert_eq!(value["setup"]["replaced"][1], "win/settings.cfg");
    assert_eq!(value["plan"]["stage"], "approve");
    assert_eq!(value["plan"]["digest"], FAKE_RELEASE_DIGEST);
    // The imported file's path (the player's Downloads) never reaches the window.
    for member in ["leak", "obtained", "downloaded", "exePath"] {
        assert!(!done.contains(member), "{member}: {done}");
    }
    // Approve: the digest the player saw; any other is the CLI's PLAN_CHANGED.
    assert!(f
        .ports
        .release_approve(id, FAKE_RELEASE_DIGEST, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    let other = "6".repeat(64);
    let wrong = f.ports.release_approve(id, &other, true).unwrap_err();
    assert!(wrong.starts_with("PLAN_CHANGED:"), "{wrong}");
    let approved = f
        .ports
        .release_approve(id, FAKE_RELEASE_DIGEST, true)
        .unwrap();
    same_json(
        &approved,
        &format!(
            r#"{{"package":"fixture-release","digest":"{FAKE_RELEASE_DIGEST}","approved":[{{"name":"win/bin/game.exe","size":3,"sha256":"{}"}}]}}"#,
            "e".repeat(64)
        ),
    );
    // Remove: its own confirmation; the files the program wrote there are named.
    assert!(f
        .ports
        .release_remove(id, false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED"));
    let removed = json_of!(f.ports.release_remove(id, true).unwrap());
    assert_eq!(removed["removed"]["unrecorded"][0], "win/fixture-run.txt");
    assert_eq!(removed["keep"][0], "Session logs");
    assert!(removed.get("leak").is_none());
    let expected: Vec<Vec<&str>> = vec![
        vec!["release", "plan", id, "--json"],
        vec!["release", "plan", id, "--json"],
        vec!["release", "plan", id, "--json"],
        vec!["release", "plan", id, "--json"],
        vec![
            "release",
            "setup",
            id,
            "--yes",
            "--approve-download",
            "--json",
        ],
        vec![
            "release",
            "approve",
            id,
            "--expect-plan",
            &other,
            "--yes",
            "--json",
        ],
        vec![
            "release",
            "approve",
            id,
            "--expect-plan",
            FAKE_RELEASE_DIGEST,
            "--yes",
            "--json",
        ],
        vec!["release", "remove", id, "--yes", "--json"],
    ];
    assert_eq!(f.calls(), expected);
}

#[test]
fn release_plan_views_are_bounded_and_need_every_member() {
    assert!(release_plan_view(&" ".repeat(MAX_RELEASE_PLAN_JSON + 1))
        .unwrap_err()
        .starts_with("RELEASE_PLAN_BOUND"));
    let missing = release_plan_view(r#"{"package":"x"}"#).unwrap_err();
    assert!(missing.starts_with("CLI_JSON"), "{missing}");
    assert!(setup_replaces(r#"{"setupReplaces":[1]}"#).is_err());
    assert!(setup_replaces(r#"{}"#).is_err());
    assert_eq!(
        setup_replaces(r#"{"setupReplaces":["b","a"]}"#).unwrap(),
        vec!["a".to_string(), "b".to_string()]
    );
}

/// The repository's own CLI build, with a fresh data folder and an empty Steam root,
/// against `catalog` (the repository, or a hand-written one).
fn real_ports(label: &str, catalog: Option<&Path>) -> (Ports, PathBuf) {
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let binary = crate::bridge::fixture_cli(&repository);
    assert!(binary.is_file(), "Build the root CLI offline first");
    let root = std::env::temp_dir().join(format!(
        "nosblox-desktop-hx14-{label}-{}-{}",
        std::process::id(),
        new_id()
    ));
    fs::create_dir_all(&root).unwrap();
    // macOS: the temp folder is under /var, a symbolic link the CLI refuses.
    let root = if cfg!(windows) {
        root
    } else {
        root.canonicalize().unwrap()
    };
    let (data, steam) = (root.join("data"), root.join("steam"));
    fs::create_dir_all(&data).unwrap();
    fs::create_dir(&steam).unwrap();
    let ports = Ports {
        bridge: CliBridge {
            binary,
            catalog: catalog.map_or(repository, Path::to_path_buf),
            steam: Some(steam),
            data: Some(data.clone()),
            op: None,
        },
        data,
        bounds: Bounds::default(),
    };
    (ports, root)
}

#[test]
fn port_reads_work_without_a_cli_executable() {
    let (mut ports, root) = real_ports("direct-reads", None);
    let _cleanup = RemoveOnDrop(root.clone());
    ports.bounds.core_reads = true;
    ports.bridge.binary = root.join("missing-cli");

    assert_eq!(
        ports.session_facts(PORT_PACKAGE).unwrap(),
        SessionFacts::default()
    );
    let (view, facts) = status_view(&ports.status(PORT_PACKAGE).unwrap()).unwrap();
    assert_eq!(facts, SessionFacts::default());
    let json = json_of!(view);
    assert_eq!(json["package"], PORT_PACKAGE);
    assert_eq!(json["evidence"], json_of!(FRESH_EVIDENCE));
    assert!(ports.lobby().unwrap().is_none());
    assert_eq!(
        error_code(&ports.ingame(b"").unwrap_err()),
        "SESSION_NOT_RUNNING"
    );
    assert_eq!(
        json_of!(ports.manifest(PORT_PACKAGE).unwrap())["id"],
        PORT_PACKAGE
    );
}

#[test]
fn direct_port_status_finds_steam_content_without_a_saved_folder() {
    let (mut ports, root) = real_ports("direct-steam-content", None);
    let _cleanup = RemoveOnDrop(root.clone());
    ports.bounds.core_reads = true;
    ports.bridge.binary = root.join("missing-cli");
    let steamapps = ports.bridge.steam.as_ref().unwrap().join("steamapps");
    let game = steamapps.join("common").join("Call of Duty Black Ops II");
    let zone = game.join("zone/all");
    fs::create_dir_all(&zone).unwrap();
    fs::write(zone.join("common_mp.ff"), b"common").unwrap();
    fs::write(zone.join("mp_raid.ff"), b"raid").unwrap();
    fs::write(
        steamapps.join("appmanifest_202990.acf"),
        r#""AppState" { "appid" "202990" "name" "Fixture" "installdir" "Call of Duty Black Ops II" "buildid" "1" }"#,
    )
    .unwrap();

    let status = json_of!(ports.status(PORT_PACKAGE).unwrap());
    let game_dir = Path::new(status["content"]["gameDir"].as_str().unwrap());
    assert_eq!(
        game_dir.canonicalize().unwrap(),
        game.canonicalize().unwrap()
    );
    assert_eq!(status["content"]["missing"], serde_json::json!([]));

    let chosen = root.join("chosen");
    fs::create_dir(&chosen).unwrap();
    ports
        .set_folder(PORT_PACKAGE, "gameDir", chosen.to_str().unwrap())
        .unwrap();
    let status = json_of!(ports.status(PORT_PACKAGE).unwrap());
    let game_dir = Path::new(status["content"]["gameDir"].as_str().unwrap());
    assert_eq!(
        game_dir.canonicalize().unwrap(),
        chosen.canonicalize().unwrap()
    );
    assert_eq!(status["content"]["missing"].as_array().unwrap().len(), 2);
}

#[test]
fn real_cli_port_remove_deletes_runtime_and_prepared_folder_and_keeps_saves() {
    let (ports, root) = real_ports("remove", None);
    let _cleanup = RemoveOnDrop(root.clone());
    // Nothing set up: nothing removed, nothing created.
    let empty = json_of!(ports.remove(PORT_PACKAGE, true, false).unwrap());
    assert_eq!(empty["removed"].as_array().unwrap().len(), 0);
    assert_eq!(written(&ports.data), 0);
    // Synthetic folders in the port's own data folder.
    let port = ports.data.join("ports").join(PORT_PACKAGE);
    for (folder, file) in [
        ("runtime", "t6.bin"),
        ("assets", "a.bin"),
        ("saves", "slot.sav"),
    ] {
        fs::create_dir_all(port.join(folder)).unwrap();
        fs::write(port.join(folder).join(file), b"synthetic").unwrap();
    }
    let kept = json_of!(ports.remove(PORT_PACKAGE, true, false).unwrap());
    let names: Vec<&str> = kept["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["runtime", "assets"]);
    assert!(kept["kept"][0].as_str().unwrap().ends_with("saves"));
    assert!(!port.join("runtime").exists() && !port.join("assets").exists());
    assert_eq!(fs::read(port.join("saves/slot.sav")).unwrap(), b"synthetic");
    // Saves go only when the player chose it.
    let all = json_of!(ports.remove(PORT_PACKAGE, true, true).unwrap());
    assert_eq!(all["removed"][0]["name"], "saves");
    assert!(!port.join("saves").exists());
    fs::remove_dir_all(&root).unwrap();
}

/// A synthetic pinned-release manifest for this platform, no real project.
fn release_manifest(platform: &str) -> String {
    format!(
        r#"{{"schema_version":2,"id":"fixture-release","version":"1.0.0","kind":"port","entry_kind":"source-port","title":"Fixture Release","summary":"A synthetic entry built at test time.","licence_spdx":"MIT","platforms":["{platform}"],"creator":"Fixture author","repo":"https://example.test/fixture/project","license":"MIT","notices":["Synthetic test entry."],"provenance":[{{"source_repo":"https://example.test/fixture/project","commit":"{commit}","licence_identifier":"MIT","notices_path":"LICENSE","source_url":"https://example.test/fixture/project/releases","checked_on":"2026-11-19","note":"Synthetic test record."}}],"status":{{"works":[],"missing":[]}},"requires":{{"games":[],"components":[],"accounts":[]}},"artifacts":[],"runtimeDownloads":false,"release":{{"execution":"pinned-release","artifacts":[{{"id":"win","filename":"fixture-win.zip","size":17,"sha256":"{sha}","source_url":"https://example.test/fixture/releases/fixture-win.zip","checked_on":"2026-11-19","acquired_by":"Fixture reviewer","acquisition":"manual","format":"zip","platform":"{platform}"}}],"run":[{{"platform":"{platform}","artifact":"win","exe":"{exe}","args":["--level","one"]}}]}}}}"#,
        exe = if platform == "windows" {
            "bin/game.exe"
        } else {
            "bin/game"
        },
        commit = "a".repeat(40),
        sha = "1".repeat(64),
    )
}

#[test]
fn real_cli_release_plan_setup_approve_and_remove_answer_the_window() {
    let catalog = std::env::temp_dir().join(format!(
        "nosblox-desktop-hx14-catalog-{}-{}",
        std::process::id(),
        new_id()
    ));
    fs::create_dir_all(catalog.join("manifests")).unwrap();
    let _cleanup_catalog = RemoveOnDrop(catalog.clone());
    // macOS: the temp folder is under /var, a symbolic link the CLI refuses.
    let catalog = if cfg!(windows) {
        catalog
    } else {
        catalog.canonicalize().unwrap()
    };
    let platform = if cfg!(windows) { "windows" } else { "macos" };
    fs::write(
        catalog.join("manifests/fixture-release.json"),
        release_manifest(platform),
    )
    .unwrap();
    let (ports, root) = real_ports("release", Some(&catalog));
    let _cleanup = RemoveOnDrop(root.clone());
    let id = "fixture-release";
    // Plan: read-only, nothing cached yet, so no digest and no files to approve.
    let plan = ports.release_plan(id).unwrap();
    let value = json_of!(plan.clone());
    assert_eq!(value["package"], id);
    assert_eq!(value["title"], "Fixture Release");
    assert_eq!(value["stage"], "obtain");
    assert_eq!(value["approvalsKnown"], false);
    assert!(value["digest"].is_null());
    assert_eq!(value["obtain"][0]["filename"], "fixture-win.zip");
    assert_eq!(value["obtain"][0]["acquisition"], "manual");
    assert_eq!(value["run"]["args"][1], "one");
    assert_eq!(value["runtimeDownloads"]["declared"], false);
    assert!(value["remove"]["remove"].is_null());
    assert!(!plan.contains("exePath"), "{plan}");
    // This catalog lists nothing: set-up and approval are refused by the CLI's own
    // gate before anything is read, cached or unpacked (never the real Downloads).
    let setup = ports.release_setup(id, true, false, vec![]).unwrap_err();
    assert!(setup.starts_with("NOT_LISTED:"), "{setup}");
    let approve = ports
        .release_approve(id, FAKE_RELEASE_DIGEST, true)
        .unwrap_err();
    assert!(approve.starts_with("NOT_LISTED:"), "{approve}");
    // Remove is never gated: nothing set up, nothing removed.
    let removed = json_of!(ports.release_remove(id, true).unwrap());
    assert!(removed["removed"].is_null());
    assert_eq!(removed["package"], id);
    // A source build is not a pinned release.
    let (repo_ports, repo_root) = real_ports("release-bo2rust", None);
    let _cleanup_repo = RemoveOnDrop(repo_root.clone());
    let not_release = repo_ports.release_plan(PORT_PACKAGE).unwrap_err();
    assert!(
        not_release.starts_with("NOT_A_PINNED_RELEASE:"),
        "{not_release}"
    );
    for dir in [&root, &repo_root] {
        assert!(!dir.join("data/ports").exists(), "a refused step wrote");
        assert!(!dir.join("data/cache").exists(), "a refused step cached");
        fs::remove_dir_all(dir).unwrap();
    }
    fs::remove_dir_all(&catalog).unwrap();
}

/// docs/design/diagnostics.md section 6: a full host / invite / accept / details / failed
/// join / join / switch / stop journey with diagnostics at `trace` writes the records the
/// spec names, and none of the files holds the join code (any form), either player's
/// private key (hex or nsec) or a lobby-host token. The stand-in CLIs leak the code
/// into every result and echo the join request (code included) on stderr when told to.
/// This is the only test that starts the process-wide sink; it turns it off again.
#[tokio::test]
async fn diag_files_never_hold_secrets_through_a_full_journey() {
    let _guard = DiscrepancyGuard::new();
    let root = std::env::temp_dir().join(nosblox_diag::new_id("nosblox-desktop-diag"));
    let data = root.join("data");
    fs::create_dir_all(data.join("diagnostics")).unwrap();
    let config = data.join("diagnostics").join("config.json");
    fs::write(&config, r#"{"level":"trace","host":"diag-test"}"#).unwrap();
    let dir = nosblox_diag::init("desktop", &data).expect("diagnostics on for this test");
    assert!(
        dir.starts_with(&root),
        "NOSBLOX_DIAG_DIR redirects the test's records: {}",
        dir.display()
    );

    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("diag-host"), Fake::port("diag-guest"));
    host_cli.set("leak");
    guest_cli.set("leak");
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let secrets = friends.secrets.clone();
    assert_eq!(secrets.len(), 4);
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    let id = friends.accepted_invite().await;
    let guest_op = "ui-diag-test-guest";
    let guest_ports = guest_cli.ports.clone().with_op(Some(guest_op));
    // Nothing reached the friend yet: one look finds the invite still waiting.
    let look = b.look_for_details().await;
    assert!(look.waiting && look.arrived.is_empty(), "{look:?}");

    // The host reads the accept, then its lobby opens and sends join details
    // (details.generate / details.send).
    a.invites_sync().await.unwrap();
    host(
        a,
        &host_runtime,
        host_cli.ports.clone().with_op(Some("ui-diag-test-host")),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    // The guest's watch look sees them arrive (details.received, details.watch).
    assert_eq!(sessions_sent(a).await, 1);
    tokio::time::timeout(
        Duration::from_secs(30),
        crate::signal::details_watch(b, Duration::from_millis(50), |_, _, _| {}),
    )
    .await
    .expect("the details watch did not end after the details arrived");
    assert!(matches!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Joinable { .. }
    ));
    status(b, &guest_runtime, guest_ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    // A join whose window move fails and echoes the request (code included) on stderr.
    guest_cli.set("echo");
    let error = join(
        b,
        &guest_runtime,
        guest_ports.clone(),
        id.clone(),
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap_err();
    assert_no_code(&error, "the failed join's error");
    guest_cli.unset("echo");
    // Then the join that works (in the window op's social context, as port_join runs
    // it), back home, and stop on both sides.
    crate::diag::scoped(
        Some(guest_op),
        join(
            b,
            &guest_runtime,
            guest_ports.clone(),
            id.clone(),
            true,
            vec![routed("10.0.0.118")],
        ),
    )
    .await
    .unwrap();
    switch(b, guest_ports.clone(), PORT_PACKAGE.into(), "home".into())
        .await
        .unwrap();
    stop(b, &guest_runtime, guest_ports, PORT_PACKAGE.into())
        .await
        .unwrap();
    stop(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    // The window's own records, with secrets where a careless caller might put them.
    let ui = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let pasted = format!("pasted {} and {}", secrets[0], secrets[1]);
    let admitted = crate::diag::ui_records(vec![
        ui(&[
            ("ev", "ui.action"),
            ("op", guest_op),
            ("corr", &id),
            ("name", "Join"),
        ]),
        ui(&[
            ("ev", "ui.toast"),
            ("kind", "error"),
            ("code", FAKE_CODE),
            ("text", &pasted),
            ("token", "lobby-host-token-value"),
        ]),
        ui(&[
            ("ev", "ui.state"),
            ("phase", "playing"),
            ("port_running", "true"),
        ]),
        ui(&[("ev", "secret.event"), ("x", FAKE_CODE)]),
    ]);
    assert_eq!(admitted, 3);
    friends.shutdown().await;
    // Off again before the folder is read and deleted.
    fs::write(&config, r#"{"level":"off"}"#).unwrap();
    assert_eq!(nosblox_diag::init("desktop", &data), None);

    let mut text = String::new();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "jsonl") {
            text.push_str(&fs::read_to_string(&path).unwrap());
        }
    }
    // Every line is one JSON record with the envelope.
    let mut events = std::collections::BTreeSet::new();
    for line in text.lines() {
        let InvokeBody::Json(record) = parse(line.to_owned()).unwrap() else {
            panic!("JSON line expected: {line}")
        };
        assert_eq!(record["host"], "diag-test", "{line}");
        events.insert(record["ev"].as_str().unwrap().to_owned());
    }
    // Positive controls: the journey wrote what the spec names, so the scan is not vacuous.
    for event in [
        "cli.call",
        "port.action",
        "port.status",
        "port.join",
        "details.generate",
        "details.send",
        "details.received",
        "details.watch",
        "ui.action",
        "ui.toast",
        "ui.state",
    ] {
        assert!(events.contains(event), "{event} missing: {events:?}");
    }
    assert!(
        text.contains(&format!(r#""op":"{guest_op}""#)),
        "the window op"
    );
    // nosblox-social's records land in the same file, and the join's inbox fetch
    // carries the window's op and its purpose.
    assert!(
        text.lines()
            .any(|line| line.contains(r#""ev":"signal.sync.start""#)
                && line.contains(&format!(r#""op":"{guest_op}""#))
                && line.contains("before-join")),
        "the join's sync with the window op"
    );
    assert!(
        text.contains(&format!(r#""corr":"{id}""#)),
        "the invite as corr"
    );
    assert!(
        text.contains(r#""stdin_bytes":"#),
        "the stdin run's byte count"
    );
    // The secrets.
    assert_no_code(&text, "the diagnostics files");
    for secret in &secrets {
        assert!(
            !text.contains(secret.as_str()),
            "a private key in the files"
        );
    }
    assert!(!text.contains("lobby-host-token-value"));
    assert!(!text.contains("secret.event"));
    // The failed stdin run kept only its error code.
    assert!(text.contains(r#""stderr_head":"INVITE_INVALID""#), "{text}");
    fs::remove_dir_all(&root).unwrap();
}

/// Invites `b` to BO2Rust, `b` accepts, and `a` hosts with `runtime`: join details go out.
async fn hosted_lobby(friends: &Friends, host_cli: &Fake, runtime: &PortRuntime) -> String {
    let (a, b) = (&friends.a, &friends.b);
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id
        .clone();
    b.invites_sync().await.unwrap();
    b.invite_respond(id.clone(), true).await.unwrap();
    a.invites_sync().await.unwrap();
    host(
        a,
        runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    id
}

async fn hosted_state(hub: &Arc<SocialHub>, id: &str) -> HostedInviteState {
    hub.invites_get()
        .await
        .unwrap()
        .hosted
        .iter()
        .find(|entry| entry.0.invite_id == id)
        .unwrap()
        .0
        .state
}

// Emma, 2026-11-30: friends kept seeing "Mac 24GB is hosting a lobby" for lobbies that had
// ended without Stop (the host app restarted). The host now revokes what it sent for them.
#[tokio::test]
async fn a_lobby_that_ended_without_stop_is_revoked_on_the_next_look_or_play() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("leftover-host"), Fake::port("leftover-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let first = hosted_lobby(&friends, &host_cli, &PortRuntime::default()).await;
    assert_eq!(sessions_sent(a).await, 1);
    assert_eq!(
        hosted_state(a, &first).await,
        HostedInviteState::SessionSent
    );
    // Negative control: the first look of a restarted app at a lobby that still runs
    // revokes nothing.
    status(
        a,
        &PortRuntime::default(),
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    assert_eq!(
        hosted_state(a, &first).await,
        HostedInviteState::SessionSent
    );
    // The lobby ended while no app watched it; the restarted app's first look revokes.
    host_cli.unset("hosting");
    status(
        a,
        &PortRuntime::default(),
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    assert_eq!(hosted_state(a, &first).await, HostedInviteState::Revoked);
    b.invites_sync().await.unwrap();
    assert_eq!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Revoked
    );
    // Play after a lobby that ended unseen (no look at all) revokes its sent details
    // before the new lobby's go out.
    let runtime = PortRuntime::default();
    let second = hosted_lobby(&friends, &host_cli, &runtime).await;
    assert_eq!(
        hosted_state(a, &second).await,
        HostedInviteState::SessionSent
    );
    host_cli.unset("hosting");
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    assert_eq!(hosted_state(a, &second).await, HostedInviteState::Revoked);
    friends.shutdown().await;
}

// Polling, PC 1 2026-11-30: `port-status` ran 2-4 times a second, each caller its own CLI.
#[test]
fn port_status_and_the_manifest_are_shared_until_a_port_change() {
    let mut f = Fake::port("shared-reads");
    f.ports.bounds.status_reuse = Duration::from_secs(60);
    f.ports.bounds.manifest_reuse = Duration::from_secs(60);
    f.set("hosting");
    let count = |command: &str| f.calls().iter().filter(|call| call[0] == command).count();
    // The page and the invite lists' port check: one port-status, one catalog.
    for _ in 0..3 {
        f.ports.status(PORT_PACKAGE).unwrap();
    }
    assert!(f.ports.install().unwrap().is_some());
    assert_eq!((count("port-status"), count("catalog")), (1, 1));
    // A caller that needs it fresh, and any read after a port change (Stop), ask the CLI.
    f.ports.status_within(PORT_PACKAGE, Duration::ZERO).unwrap();
    assert_eq!(count("port-status"), 2);
    f.ports.stop(PORT_PACKAGE).unwrap();
    f.ports.status(PORT_PACKAGE).unwrap();
    f.ports.install().unwrap();
    assert_eq!((count("port-status"), count("catalog")), (3, 2));
}

// ---- SL1 (session-lifecycle.md section 5): nosblox stays open while a game runs ----

use crate::lifecycle::{game_state, stop_and_quit, GameState, GAME_CHECK};

/// Rule 1: the exit path asks the CLI fresh (never the shared result), and a failed or
/// late read answers "may be running" within the bound. A Play or Join in flight needs
/// no read at all.
#[test]
fn sl1_rule1_game_check_reads_status_fresh_and_bounded() {
    let mut f = Fake::port("sl1-game-check");
    f.ports.bounds.status_reuse = Duration::from_secs(60);
    let reads = |f: &Fake| {
        f.calls()
            .iter()
            .filter(|call| call[0] == "port-status")
            .count()
    };
    // A page read primes the shared result; the game check still asks the CLI.
    f.ports.status(PORT_PACKAGE).unwrap();
    assert_eq!(reads(&f), 1);
    assert_eq!(
        game_state(false, Ok(f.ports.clone()), GAME_CHECK),
        GameState::Idle
    );
    assert_eq!(reads(&f), 2);
    // No game.
    f.set("hosting");
    // A running session (the shared result still says idle).
    assert_eq!(
        game_state(false, Ok(f.ports.clone()), GAME_CHECK),
        GameState::Running
    );
    assert_eq!(reads(&f), 3);
    // Play or Join in flight: no read.
    f.unset("hosting");
    assert_eq!(
        game_state(true, Ok(f.ports.clone()), GAME_CHECK),
        GameState::InFlight
    );
    assert_eq!(reads(&f), 3);
    // The read fails.
    let mut broken = f.ports.clone();
    broken.bridge.binary = f.root.join("missing-cli");
    assert_eq!(
        game_state(false, Ok(broken), GAME_CHECK),
        GameState::Unknown
    );
    // The read takes longer than its bound: answered within it, the CLI is ended.
    f.set("slow-status");
    let started = std::time::Instant::now();
    assert_eq!(
        game_state(false, Ok(f.ports.clone()), Duration::from_millis(300)),
        GameState::Unknown
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    // A Stop in flight counts too (Stop never takes PORT_BUSY).
    let stopping = Stopping::new();
    assert!(action_in_flight());
    drop(stopping);
    // Let the bounded CLI run end before the folder goes.
    std::thread::sleep(Duration::from_millis(500));
}

/// Rule 3, "Stop the game and quit": Stop succeeding or finding nothing running exits;
/// a failed Stop, a Play or Join in flight, or no CLI keeps the app open and returns
/// the error for the dialog.
#[tokio::test]
async fn sl1_stop_and_quit_exits_only_after_stop_ends_the_game() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl1-quit-host"), Fake::port("sl1-quit-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let a = &friends.a;
    let runtime = PortRuntime::default();
    let exited = std::sync::atomic::AtomicUsize::new(0);
    let exit = || {
        exited.fetch_add(1, Ordering::SeqCst);
    };
    let stops = || {
        host_cli
            .calls()
            .iter()
            .filter(|call| call[0] == "stop")
            .count()
    };

    // Stop succeeds: the lobby's sent invite is revoked, then the app exits.
    let id = hosted_lobby(&friends, &host_cli, &runtime).await;
    assert_eq!(hosted_state(a, &id).await, HostedInviteState::SessionSent);
    stop_and_quit(a, &runtime, Ok(host_cli.ports.clone()), || false, exit)
        .await
        .unwrap();
    assert_eq!((stops(), exited.load(Ordering::SeqCst)), (1, 1));
    assert_eq!(hosted_state(a, &id).await, HostedInviteState::Revoked);
    assert!(!host_cli.root.join("hosting").exists());

    // Stop reports nothing running: the app exits too.
    stop_and_quit(a, &runtime, Ok(host_cli.ports.clone()), || false, exit)
        .await
        .unwrap();
    assert_eq!((stops(), exited.load(Ordering::SeqCst)), (2, 2));

    // Stop fails: the error comes back and the app stays open.
    host_cli.set("hosting");
    host_cli.set("stop-fails");
    let error = stop_and_quit(a, &runtime, Ok(host_cli.ports.clone()), || false, exit)
        .await
        .unwrap_err();
    assert!(error.starts_with("STOP_FAILED:"), "{error}");
    assert_eq!((stops(), exited.load(Ordering::SeqCst)), (3, 2));

    // A Play or Join in flight: nothing is stopped and the app stays open.
    host_cli.unset("stop-fails");
    let error = stop_and_quit(a, &runtime, Ok(host_cli.ports.clone()), || true, exit)
        .await
        .unwrap_err();
    assert!(error.starts_with("PORT_BUSY:"), "{error}");
    assert_eq!((stops(), exited.load(Ordering::SeqCst)), (3, 2));

    // No CLI: the app stays open.
    let error = stop_and_quit(
        a,
        &runtime,
        Err("CLI_MISSING: stand-in".into()),
        || false,
        exit,
    )
    .await
    .unwrap_err();
    assert!(error.starts_with("CLI_MISSING:"), "{error}");
    assert_eq!(exited.load(Ordering::SeqCst), 2);
    assert!(host_cli.root.join("hosting").exists());
    friends.shutdown().await;
}

/// Rule 5 (L9): the app's look at start finds a lobby an earlier app started, claims
/// the watcher and sends the join details a friend's accept waits for, with no page
/// asking. A watcher that gave up starts again at the next look. With nothing running,
/// the first look revokes what the last lobby sent, as before.
#[tokio::test]
async fn sl1_start_look_follows_a_running_lobby_and_revokes_an_ended_one() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl1-start-host"), Fake::port("sl1-start-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);

    // A lobby runs that this app did not start; a friend accepted meanwhile.
    fs::write(host_cli.root.join("hosting"), "10.0.0.197:4567").unwrap();
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id
        .clone();
    b.invites_sync().await.unwrap();
    b.invite_respond(id.clone(), true).await.unwrap();
    let runtime = PortRuntime::default();
    let looked = start_look(a, &runtime, host_cli.ports.clone())
        .await
        .unwrap();
    assert!(looked.facts.running && looked.facts.hosting, "{looked:?}");
    assert!(looked.watch, "the start look must claim the watcher");
    assert!(!runtime.start_watch(), "the watcher is claimed once");
    assert_eq!(looked.sent, vec![id.clone()]);
    assert_eq!(hosted_state(a, &id).await, HostedInviteState::SessionSent);
    let log = fs::read_to_string(host_cli.ports.actions_log()).unwrap();
    assert!(
        log.contains(&format!(" details-sent invite={id} ok")),
        "{log}"
    );
    // A second look claims nothing while that watcher runs.
    let (_, _, claimed) = look_and_follow(a, &runtime, host_cli.ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    assert!(!claimed);

    // The watcher gives up after repeated failed looks; the next look starts a new one.
    tokio::time::timeout(
        Duration::from_secs(30),
        watch(
            a,
            &runtime,
            || Err("CLI_MISSING: stand-in".into()),
            Duration::from_millis(1),
        ),
    )
    .await
    .unwrap();
    let (_, facts, claimed) =
        look_and_follow(a, &runtime, host_cli.ports.clone(), PORT_PACKAGE.into())
            .await
            .unwrap();
    assert!(facts.running && claimed, "the watcher must start again");

    // The lobby ended while no app ran: a restarted app's start look revokes its invite
    // and starts no watcher.
    host_cli.unset("hosting");
    let looked = start_look(a, &PortRuntime::default(), host_cli.ports.clone())
        .await
        .unwrap();
    assert!(!looked.facts.running && !looked.watch && looked.sent.is_empty());
    assert_eq!(hosted_state(a, &id).await, HostedInviteState::Revoked);
    friends.shutdown().await;
}

// ---- Step 3 of session-lifecycle.md: SL2 (rejoin, revoke retry) and SL4 ---------

/// A write policy for the in-process relay: while `down` is set it accepts no event,
/// as a relay that is unreachable or refuses (SL2 rule 7's retry).
#[derive(Debug, Default)]
struct Refusing(Arc<std::sync::atomic::AtomicBool>);
impl nostr_sdk::local_relay::WritePolicy for Refusing {
    fn admit_event<'a>(
        &'a self,
        _event: &'a nostr_sdk::prelude::Event,
        _addr: &'a SocketAddr,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = nostr_sdk::local_relay::WritePolicyResult> + Send + 'a,
        >,
    > {
        let down = self.0.load(Ordering::SeqCst);
        Box::pin(async move {
            if down {
                nostr_sdk::local_relay::WritePolicyResult::reject(
                    nostr_sdk::prelude::MachineReadablePrefix::Error,
                    "down for this test",
                )
            } else {
                nostr_sdk::local_relay::WritePolicyResult::Accept
            }
        })
    }
}

/// [`local_relay`] with a switch that makes it refuse every event.
async fn refusing_relay() -> (LocalRelay, String, Arc<std::sync::atomic::AtomicBool>) {
    let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut started = None;
    for _ in 0..16 {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("LocalRelay fixtures require permission to bind a loopback socket");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let relay = LocalRelay::builder()
            .port(port)
            .write_policy(Refusing(down.clone()))
            .build();
        match relay.run().await {
            Ok(_) => {
                started = Some(relay);
                break;
            }
            Err(error) if format!("{error:?}").contains("AddrInUse") => continue,
            Err(error) => panic!("LocalRelay did not start: {error}"),
        }
    }
    let relay = started.expect("no free loopback port for LocalRelay after 16 tries");
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url, down)
}

/// The received invite `id` on `hub`.
async fn received_state(hub: &Arc<SocialHub>, id: &str) -> ReceivedInviteState {
    hub.invites_get()
        .await
        .unwrap()
        .received
        .into_iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap()
        .invite
        .state
}

/// SL2 rules 2 and 3 (L5, A6): B joins A's lobby, goes back to its own lobby, and
/// joins again from the same invite. Both joins succeed and move the window; the
/// invite stays live Joined (marking it joined again changes nothing). A newer
/// invite from A replaces it: Join is refused before any CLI call. A's revoke of
/// the lobby (Stop) then ends B's live Joined invite (guest side of L4).
#[tokio::test]
async fn sl2_join_go_home_and_join_again_from_the_same_invite() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl2-host"), Fake::port("sl2-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    for (hub, runtime, cli, lan) in [
        (a, &host_runtime, &host_cli, "10.0.0.197"),
        (b, &guest_runtime, &guest_cli, "10.0.0.118"),
    ] {
        host(
            hub,
            runtime,
            cli.ports.clone(),
            PORT_PACKAGE.into(),
            true,
            vec![routed(lan)],
        )
        .await
        .unwrap();
    }
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    let switches = || {
        guest_cli
            .calls()
            .iter()
            .filter(|call| *call == &strings(&["port-switch", "bo2rust", "--join", "--json"]))
            .count()
    };
    let run = || {
        join(
            b,
            &guest_runtime,
            guest_cli.ports.clone(),
            id.clone(),
            true,
            vec![routed("10.0.0.118")],
        )
    };

    run().await.unwrap();
    let first = received_state(b, &id).await;
    let ReceivedInviteState::Joined {
        session_expires_at, ..
    } = first
    else {
        panic!("the joined invite must read Joined: {first:?}")
    };
    assert!(
        session_expires_at > nosblox_social::util::unix_now(),
        "live"
    );
    // The live Joined lobby keeps its port check, so its row can offer Join (SL2 rule 3).
    let lists = b.invites_get().await.unwrap();
    let row = lists
        .received
        .iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap();
    assert_eq!(row.compat, Some(Compat::Ready));
    assert_eq!(
        fs::read_to_string(guest_cli.root.join("remote")).unwrap(),
        "10.0.0.197:4567"
    );
    switch(
        b,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
        "home".into(),
    )
    .await
    .unwrap();
    assert!(!guest_cli.root.join("remote").exists());

    // Joined again from the same invite: the window moves again; nothing else changes.
    let again = run().await.unwrap();
    assert!(again.contains(r#""state":"admitted""#), "{again}");
    assert_eq!(switches(), 2);
    assert_eq!(
        fs::read_to_string(guest_cli.root.join("remote")).unwrap(),
        "10.0.0.197:4567"
    );
    assert_eq!(received_state(b, &id).await, first);
    // Marking it joined again is idempotent.
    assert_eq!(
        b.invite_mark_joined(id.clone()).await.unwrap().invite.state,
        first
    );
    // Neither join failed its mark-joined step.
    let log = fs::read_to_string(guest_cli.ports.actions_log()).unwrap();
    assert!(!log.contains("mark-joined"), "{log}");

    // A's revoke (its Stop) reaches B: the live Joined invite ends, and Join is refused
    // before the CLI.
    stop(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
    )
    .await
    .unwrap();
    b.invites_sync().await.unwrap();
    assert_eq!(received_state(b, &id).await, ReceivedInviteState::Revoked);
    let calls = guest_cli.calls().len();
    assert_eq!(
        run().await.unwrap_err(),
        "SIGNAL_FLOW: Your friend cancelled this invite."
    );
    assert_eq!(guest_cli.calls().len(), calls);
    friends.shutdown().await;
}

/// SL2 rule 2: a live Joined invite that its host replaced with a newer invite is
/// refused before any CLI call, like a replaced Joinable one.
#[tokio::test]
async fn sl2_a_replaced_live_joined_invite_is_refused_before_the_cli() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl2r-host"), Fake::port("sl2r-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let (host_runtime, guest_runtime) = (PortRuntime::default(), PortRuntime::default());
    host(
        a,
        &host_runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    join(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        id.clone(),
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap();
    switch(
        b,
        guest_cli.ports.clone(),
        PORT_PACKAGE.into(),
        "home".into(),
    )
    .await
    .unwrap();
    // One second later (expiry order), A invites again.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    a.invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap();
    b.invites_sync().await.unwrap();
    let calls = guest_cli.calls().len();
    let error = join(
        b,
        &guest_runtime,
        guest_cli.ports.clone(),
        id,
        true,
        vec![routed("10.0.0.118")],
    )
    .await
    .unwrap_err();
    assert_eq!(
        error,
        "SIGNAL_FLOW: This lobby has ended: your friend sent you a newer invite. Use that one."
    );
    assert_eq!(guest_cli.calls().len(), calls);
    friends.shutdown().await;
}

#[tokio::test]
async fn l15_waiting_join_details_are_delivered_once_after_the_relay_recovers() {
    let (_relay, url, down) = refusing_relay().await;
    let (host_cli, guest_cli) = (Fake::port("l15-host"), Fake::port("l15-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let runtime = PortRuntime::default();
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = friends.accepted_invite().await;
    down.store(true, Ordering::SeqCst);
    a.invites_sync().await.unwrap();
    assert_eq!(sessions_sent(a).await, 0);
    assert_eq!(received_state(b, &id).await, ReceivedInviteState::Accepted);

    down.store(false, Ordering::SeqCst);
    a.invites_sync().await.unwrap();
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    assert_eq!(sessions_sent(a).await, 1);
    assert!(matches!(
        received_state(b, &id).await,
        ReceivedInviteState::Joinable { .. }
    ));
    friends.shutdown().await;
}

/// SL2 rule 7 and L12: the lobby ends by itself (its window closed) while no relay
/// accepts the revoke. The watcher's look tries once and fails; each later look
/// tries again, until one succeeds; after that no look sends anything.
#[tokio::test]
async fn sl2_the_end_of_lobby_revoke_is_retried_until_a_relay_accepts_it() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url, down) = refusing_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl2v-host"), Fake::port("sl2v-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let runtime = PortRuntime::default();
    host(
        a,
        &runtime,
        host_cli.ports.clone(),
        PORT_PACKAGE.into(),
        true,
        vec![routed("10.0.0.197")],
    )
    .await
    .unwrap();
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    let hosted_state = || async {
        a.invites_get()
            .await
            .unwrap()
            .hosted
            .into_iter()
            .find(|entry| entry.0.invite_id == id)
            .unwrap()
            .0
            .state
    };
    assert_eq!(hosted_state().await, HostedInviteState::SessionSent);

    // The window closes (L12) while no relay accepts anything: the watcher's look
    // notices, tries the revoke once, and ends; the details stay marked sent.
    down.store(true, Ordering::SeqCst);
    assert!(runtime.start_watch());
    host_cli.unset("hosting");
    tokio::time::timeout(
        Duration::from_secs(30),
        watch(
            a,
            &runtime,
            || Ok(host_cli.ports.clone()),
            Duration::from_millis(50),
        ),
    )
    .await
    .unwrap();
    assert_eq!(hosted_state().await, HostedInviteState::SessionSent);
    assert!(runtime.revoke_pending());
    let retried = || async {
        // The retry runs in the background: the look does not wait for it.
        for _ in 0..600 {
            if !runtime.revoke_retrying() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the background revoke retry did not end");
    };
    // A later look (a page, the app's start look) tries again; still refused.
    status(a, &runtime, host_cli.ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    retried().await;
    assert_eq!(hosted_state().await, HostedInviteState::SessionSent);
    assert!(runtime.revoke_pending());
    // The relay is back: the next look's retry is accepted.
    down.store(false, Ordering::SeqCst);
    status(a, &runtime, host_cli.ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    retried().await;
    assert_eq!(hosted_state().await, HostedInviteState::Revoked);
    assert!(!runtime.revoke_pending());
    // Nothing is left to revoke: later looks send nothing and never touch the invite
    // book (they finish while another task holds it).
    let sent = a.signal.lock().await.clone().unwrap().sent().len();
    {
        let _held = a.identity_mutation.lock().await;
        for _ in 0..3 {
            tokio::time::timeout(
                Duration::from_secs(10),
                status(a, &runtime, host_cli.ports.clone(), PORT_PACKAGE.into()),
            )
            .await
            .expect("an idle look waited for the invite book")
            .unwrap();
        }
    }
    assert!(!runtime.revoke_retrying());
    assert_eq!(a.signal.lock().await.clone().unwrap().sent().len(), sent);
    // The guest sees the lobby end.
    b.invites_sync().await.unwrap();
    assert_eq!(received_state(b, &id).await, ReceivedInviteState::Revoked);
    friends.shutdown().await;
}

/// SL2 rule 7's guard: a look whose status read may predate a lobby this app is
/// opening never revokes that lobby's join details.
#[test]
fn a_look_during_a_lobby_opening_never_revokes() {
    let runtime = PortRuntime::default();
    let before = runtime.lobby_epoch();
    assert!(before.is_some());
    {
        let _opening = Opening::new(&runtime);
        assert_eq!(runtime.lobby_epoch(), None);
    }
    // A look that started before the opening sees another epoch afterwards.
    assert!(runtime.lobby_epoch().is_some());
    assert_ne!(runtime.lobby_epoch(), before);
}

/// SL4 rule 2 (L4): the watcher emits one change event when the window comes home
/// from a friend's lobby with nothing else changing, none while nothing changes, and
/// one when the session ends.
#[tokio::test]
async fn sl4_the_watcher_emits_one_change_event_per_change() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sl4-host"), Fake::port("sl4-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    let b = &friends.b;
    let runtime = PortRuntime::default();
    let events = Arc::new(AtomicUsize::new(0));
    let counted = events.clone();
    runtime.set_on_change(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    // B hosts, and its window is in a friend's lobby.
    fs::write(guest_cli.root.join("hosting"), "10.0.0.118:4567").unwrap();
    fs::write(guest_cli.root.join("remote"), "10.0.0.197:4567").unwrap();
    status(b, &runtime, guest_cli.ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    assert_eq!(
        events.load(Ordering::SeqCst),
        0,
        "a first look compares with nothing"
    );
    assert!(runtime.start_watch());
    let looks = AtomicUsize::new(0);
    let wait_looks = |n: usize| {
        let looks = &looks;
        async move {
            let start = looks.load(Ordering::SeqCst);
            while looks.load(Ordering::SeqCst) < start + n {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    let script = async {
        wait_looks(3).await;
        let quiet = events.load(Ordering::SeqCst);
        // remote -> own, nothing else changes.
        fs::remove_file(guest_cli.root.join("remote")).unwrap();
        wait_looks(3).await;
        let home = events.load(Ordering::SeqCst);
        // The session ends.
        guest_cli.unset("hosting");
        (quiet, home)
    };
    let (_, (quiet, home)) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(
            watch(
                b,
                &runtime,
                || {
                    looks.fetch_add(1, Ordering::SeqCst);
                    Ok(guest_cli.ports.clone())
                },
                Duration::from_millis(30),
            ),
            script,
        )
    })
    .await
    .expect("the watcher did not end with the session");
    assert_eq!(quiet, 0, "no event while nothing changed");
    assert_eq!(home, 1, "exactly one event for remote -> own");
    assert_eq!(
        events.load(Ordering::SeqCst),
        2,
        "one more when the session ended"
    );
    friends.shutdown().await;
}

/// SL4 rule 3: a `state.discrepancy` found during a test fails it. Positive control:
/// a lobby switch that changed the session is found (and here only disarmed).
#[test]
fn sl4_a_discrepancy_fails_the_test_it_appears_in() {
    let guard = DiscrepancyGuard::new();
    crate::diag::check_switch(
        "join",
        None,
        None,
        (Some("session-before"), &[]),
        (Some("session-after"), &[]),
    );
    assert_eq!(
        guard.disarm(),
        vec!["session changed during a lobby switch".to_string()]
    );
    // An armed guard panics on drop.
    let armed = std::panic::catch_unwind(|| {
        let _guard = DiscrepancyGuard::new();
        crate::diag::check_switch("home", None, None, (Some("x"), &[]), (Some("y"), &[]));
    });
    assert!(
        armed.is_err(),
        "the guard must fail a test with a discrepancy"
    );
}

// ---- SD15: the in-game invite bridge -------------------------------------------------

fn sd15_timing() -> crate::ingame::Timing {
    crate::ingame::Timing {
        tick: Duration::from_millis(100),
        inbox_every: Duration::from_millis(300),
        details_wait: Duration::from_secs(20),
        failed_for: Duration::from_millis(800),
        max_failures: 60,
    }
}

/// No details watch (the test's host syncs) and no global Busy (tests run in parallel):
/// `busy` set makes the guard refuse.
fn sd15_hooks(busy: Arc<AtomicBool>) -> crate::ingame::Hooks {
    crate::ingame::Hooks {
        accepted: Arc::new(|_| {}),
        busy: Arc::new(move || {
            if busy.load(Ordering::SeqCst) {
                Err(
                    "PORT_BUSY: BO2Rust is still building or starting. Wait for it to finish"
                        .into(),
                )
            } else {
                Ok(None)
            }
        }),
    }
}

/// The offers in one request the bridge sent, as (id, state, error).
fn sd15_parse(text: &str) -> Vec<(String, String, Option<String>)> {
    let InvokeBody::Json(value) = parse(text.to_owned()).unwrap() else {
        panic!("not JSON: {text}")
    };
    value["offers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|offer| {
            (
                offer["id"].as_str().unwrap().to_owned(),
                offer["state"].as_str().unwrap().to_owned(),
                offer["error"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

/// What the stand-in's `invites.json` holds now (None before the first write).
fn sd15_offers(cli: &Fake) -> Option<Vec<(String, String, Option<String>)>> {
    fs::read_to_string(cli.root.join("invites.json"))
        .ok()
        .map(|text| sd15_parse(&text))
}

fn sd15_answer(cli: &Fake, seq: u64, invite: &str, answer: &str) {
    fs::write(
        cli.root.join("answers.json"),
        format!(r#"[{{"seq":{seq},"invite":"{invite}","answer":"{answer}"}}]"#),
    )
    .unwrap();
}

async fn sd15_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The action log's lines without their time stamps.
fn sd15_actions(cli: &Fake) -> Vec<String> {
    fs::read_to_string(cli.ports.actions_log())
        .unwrap_or_default()
        .lines()
        .map(|line| line.split_once(' ').unwrap().1.to_owned())
        .collect()
}

/// Both players host a lobby (the guest's window can switch); A invites B.
/// Each has its own runtime; the bridge under test gets a fresh one.
async fn sd15_lobbies(friends: &Friends, host_cli: &Fake, guest_cli: &Fake) {
    for (hub, cli, lan) in [
        (&friends.a, host_cli, "10.0.0.197"),
        (&friends.b, guest_cli, "10.0.0.118"),
    ] {
        host(
            hub,
            &PortRuntime::default(),
            cli.ports.clone(),
            PORT_PACKAGE.into(),
            true,
            vec![routed(lan)],
        )
        .await
        .unwrap();
    }
}

/// SD15 acceptance (launcher half): a pending invite is offered in the game within a
/// tick; the game's Join accepts it, waits for the host's join details and switches the
/// window, showing `joining` meanwhile; then the offer goes. Records by ID only.
#[tokio::test]
async fn sd15_an_in_game_join_accepts_waits_for_details_and_switches() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15j-host"), Fake::port("sd15j-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    // B's name for A, as the Invites page shows it (a petname is set by following).
    b.social_unfollow(friends.a_pk.clone()).await.unwrap();
    b.social_follow(friends.a_pk.clone(), Some("Mac 24GB".into()))
        .await
        .unwrap();
    b.social_sync().await.unwrap();
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    let runtime = Arc::new(PortRuntime::default());
    // An earlier session of this app run ended (Stop), then Play: the bridge runs.
    runtime.set_running(false);
    runtime.set_running(true);
    assert!(runtime.start_ingame());
    let ports = guest_cli.ports.clone();
    let bridge = crate::ingame::bridge(
        b,
        Arc::clone(&runtime),
        move || Ok(ports.clone()),
        sd15_timing(),
        sd15_hooks(Arc::default()),
    );
    let driver = async {
        // Found by the bridge's own inbox check: B never synced.
        sd15_until("the invite is offered", || {
            sd15_offers(&guest_cli) == Some(vec![(id.clone(), "offered".into(), None)])
        })
        .await;
        let written = fs::read_to_string(guest_cli.root.join("invites.json")).unwrap();
        assert!(written.contains(r#""from":"Mac 24GB""#), "{written}");
        assert!(written.contains(r#""server":null"#), "{written}");
        sd15_answer(&guest_cli, 1, &id, "join");
        // The host's app sends the join details once B accepted (its sync does).
        while !guest_cli.root.join("remote").exists() {
            a.invites_sync().await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        sd15_until("the joined offer goes", || {
            sd15_offers(&guest_cli) == Some(vec![])
        })
        .await;
        runtime.set_running(false);
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(bridge, driver)
    })
    .await
    .expect("the bridge ends with the session");
    // The bridge freed its claim: the next session starts a new one.
    assert!(runtime.start_ingame());

    let writes: Vec<Vec<(String, String, Option<String>)>> =
        fs::read_to_string(guest_cli.root.join("offers.log"))
            .unwrap()
            .lines()
            .map(sd15_parse)
            .collect();
    assert_eq!(writes.first().unwrap()[0].1, "offered");
    assert!(
        writes
            .iter()
            .any(|w| w == &[(id.clone(), "joining".into(), None)]),
        "{writes:?}"
    );
    assert_eq!(writes.last().unwrap(), &Vec::new());
    // The switch, with the confirmed Join's own steps.
    let switches = guest_cli
        .calls()
        .iter()
        .filter(|call| **call == strings(&["port-switch", "bo2rust", "--join", "--json"]))
        .count();
    assert_eq!(switches, 1);
    let state = b
        .invites_get()
        .await
        .unwrap()
        .received
        .into_iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap()
        .invite
        .state;
    assert!(
        matches!(state, ReceivedInviteState::Joined { .. }),
        "{state:?}"
    );
    let actions = sd15_actions(&guest_cli);
    for step in ["accept", "switch-join", "ingame-answer"] {
        assert!(
            actions
                .iter()
                .any(|line| line.starts_with(&format!("{step} invite={id} ok"))),
            "{step}: {actions:?}"
        );
    }
    for file in ["offers.log", "calls.log"] {
        assert_no_code(
            &fs::read_to_string(guest_cli.root.join(file)).unwrap(),
            file,
        );
    }
    assert_no_code(&actions.join("\n"), "the action log");
    // Never a name in a log.
    assert!(!actions.join("\n").contains("Mac 24GB"), "{actions:?}");
    assert!(!fs::read_to_string(guest_cli.root.join("calls.log"))
        .unwrap()
        .contains("Mac 24GB"));
    friends.shutdown().await;
}

/// SD15: a session that replaced the one the bridge started with (Stop, then Play
/// within a tick) gets the offers in its own control folder; an in-game Join whose
/// window closed while it waited for details ends with ENDED and never starts a game.
#[tokio::test]
async fn sd15_a_new_session_gets_the_offers_and_a_join_never_starts_a_game() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15n-host"), Fake::port("sd15n-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    let runtime = Arc::new(PortRuntime::default());
    let ports = guest_cli.ports.clone();
    let bridge = crate::ingame::bridge(
        b,
        Arc::clone(&runtime),
        move || Ok(ports.clone()),
        sd15_timing(),
        sd15_hooks(Arc::default()),
    );
    let offered = || Some(vec![(id.clone(), "offered".to_string(), None)]);
    let driver = async {
        sd15_until("the invite is offered", || {
            sd15_offers(&guest_cli) == offered()
        })
        .await;
        // A new session with an empty control folder; the offers did not change.
        fs::remove_file(guest_cli.root.join("invites.json")).unwrap();
        fs::write(guest_cli.root.join("session-id"), "host-session-2").unwrap();
        sd15_until("the new session gets the offers", || {
            sd15_offers(&guest_cli) == offered()
        })
        .await;
        sd15_answer(&guest_cli, 1, &id, "join");
        sd15_until("the in-game Join accepted", || {
            sd15_actions(&guest_cli)
                .iter()
                .any(|line| line.starts_with(&format!("accept invite={id} ok")))
        })
        .await;
        // The window closes before the host's join details arrive.
        fs::remove_file(guest_cli.root.join("hosting")).unwrap();
        let ended = format!("ingame-answer invite={id} error=ENDED");
        while !sd15_actions(&guest_cli).contains(&ended) {
            a.invites_sync().await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(bridge, driver)
    })
    .await
    .expect("the bridge ends when the session is gone");
    // Only the Play of `sd15_lobbies` launched; nothing switched.
    let count = |command: &str| {
        guest_cli
            .calls()
            .iter()
            .filter(|call| call.first().map(String::as_str) == Some(command))
            .count()
    };
    assert_eq!((count("launch"), count("port-switch")), (1, 0));
    let state = b
        .invites_get()
        .await
        .unwrap()
        .received
        .into_iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap()
        .invite
        .state;
    assert!(
        matches!(state, ReceivedInviteState::Joinable { .. }),
        "{state:?}"
    );
    friends.shutdown().await;
}

/// SD15: a busy app fails the Join with BUSY, which shows for `failed_for` and then the
/// invite is offered again; an answer for an invite not offered changes nothing;
/// Dismiss hides it in the game only (nothing sent; Play together keeps it).
#[tokio::test]
async fn sd15_busy_fails_then_offers_again_and_dismiss_hides_in_the_game_only() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15d-host"), Fake::port("sd15d-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let id = friends.accepted_invite().await;
    a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    let sent_before = b.signal.lock().await.clone().unwrap().sent().len();
    let runtime = Arc::new(PortRuntime::default());
    let busy = Arc::new(AtomicBool::new(true));
    let ports = guest_cli.ports.clone();
    let bridge = crate::ingame::bridge(
        b,
        Arc::clone(&runtime),
        move || Ok(ports.clone()),
        sd15_timing(),
        sd15_hooks(Arc::clone(&busy)),
    );
    let unknown = "f".repeat(32);
    let driver = async {
        sd15_until("the joinable invite is offered", || {
            sd15_offers(&guest_cli) == Some(vec![(id.clone(), "offered".into(), None)])
        })
        .await;
        let written = fs::read_to_string(guest_cli.root.join("invites.json")).unwrap();
        assert!(
            written.contains(r#""server":"10.0.0.197:4567""#),
            "{written}"
        );
        sd15_answer(&guest_cli, 1, &id, "join");
        sd15_until("BUSY shows", || {
            sd15_offers(&guest_cli)
                == Some(vec![(id.clone(), "failed".into(), Some("BUSY".into()))])
        })
        .await;
        sd15_until("offered again", || {
            sd15_offers(&guest_cli) == Some(vec![(id.clone(), "offered".into(), None)])
        })
        .await;
        sd15_answer(&guest_cli, 2, &unknown, "join");
        sd15_until("the unknown answer is read", || {
            !guest_cli.root.join("answers.json").exists()
        })
        .await;
        sd15_until("the unknown answer is logged", || {
            sd15_actions(&guest_cli)
                .iter()
                .any(|line| line.contains(&format!("invite={unknown}")))
        })
        .await;
        sd15_answer(&guest_cli, 3, &id, "dismiss");
        sd15_until("the dismissed offer goes", || {
            sd15_offers(&guest_cli) == Some(vec![])
        })
        .await;
        runtime.set_running(false);
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(bridge, driver)
    })
    .await
    .expect("the bridge ends with the session");

    assert!(!guest_cli
        .calls()
        .iter()
        .any(|call| call.first().map(String::as_str) == Some("port-switch")));
    assert_eq!(
        b.signal.lock().await.clone().unwrap().sent().len(),
        sent_before,
        "nothing is sent for an in-game failure or Dismiss"
    );
    let state = b
        .invites_get()
        .await
        .unwrap()
        .received
        .into_iter()
        .find(|entry| entry.invite.invite_id == id)
        .unwrap()
        .invite
        .state;
    assert!(
        matches!(state, ReceivedInviteState::Joinable { .. }),
        "{state:?}"
    );
    let actions = sd15_actions(&guest_cli);
    let answers: Vec<&String> = actions
        .iter()
        .filter(|line| line.starts_with("ingame-answer"))
        .collect();
    assert_eq!(
        answers,
        [
            &format!("ingame-answer invite={id} error=BUSY"),
            &format!("ingame-answer invite={unknown} error=NOT_OFFERED"),
            &format!("ingame-answer invite={id} ok"),
        ],
        "{actions:?}"
    );
    friends.shutdown().await;
}

/// SD15: a window that cannot switch (a Test session) and a session without a control
/// folder (started before SD15) end the bridge without writing; its claim is freed.
#[tokio::test]
async fn sd15_the_bridge_ends_without_a_switchable_window_or_control_folder() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15e-host"), Fake::port("sd15e-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    friends
        .a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap();
    friends.b.invites_sync().await.unwrap();
    for marker in ["no-control", "playing"] {
        guest_cli.set(marker);
        let runtime = Arc::new(PortRuntime::default());
        assert!(runtime.start_ingame());
        let ports = guest_cli.ports.clone();
        tokio::time::timeout(
            Duration::from_secs(30),
            crate::ingame::bridge(
                &friends.b,
                Arc::clone(&runtime),
                move || Ok(ports.clone()),
                sd15_timing(),
                sd15_hooks(Arc::default()),
            ),
        )
        .await
        .unwrap_or_else(|_| panic!("{marker}: the bridge ends"));
        assert!(runtime.start_ingame(), "{marker}: the claim is freed");
        assert!(!guest_cli.root.join("invites.json").exists(), "{marker}");
        guest_cli.unset(marker);
    }
    assert_eq!(
        guest_cli
            .calls()
            .iter()
            .filter(|call| call.first().map(String::as_str) == Some("port-ingame"))
            .count(),
        2
    );
    friends.shutdown().await;
}

/// SD15 review must-fix 1: a bridge that ended while Play was still starting (the CLI
/// refuses `port-ingame` then) starts again at the watcher's next look; and a move of
/// the window writes the offers again (the one left out for its lobby may come back).
#[tokio::test]
async fn sd15_a_bridge_that_ended_during_start_up_starts_again_at_the_next_look() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15s-host"), Fake::port("sd15s-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let (a, b) = (&friends.a, &friends.b);
    let id = a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    let runtime = Arc::new(PortRuntime::default());
    let located = {
        let ports = guest_cli.ports.clone();
        move || Ok(ports.clone())
    };
    // A page's look while the lobby is still starting: status says running.
    guest_cli.set("starting");
    let (_, facts, _) = look_and_follow(b, &runtime, guest_cli.ports.clone(), PORT_PACKAGE.into())
        .await
        .unwrap();
    assert!(claim_ingame(&runtime, &facts));
    assert!(!claim_ingame(&runtime, &facts), "one bridge at a time");
    tokio::time::timeout(
        Duration::from_secs(30),
        crate::ingame::bridge(
            b,
            Arc::clone(&runtime),
            located.clone(),
            sd15_timing(),
            sd15_hooks(Arc::default()),
        ),
    )
    .await
    .expect("the bridge ends on SESSION_NOT_RUNNING");
    assert!(!guest_cli.root.join("invites.json").exists());
    guest_cli.unset("starting");

    // The watcher's next look starts it again.
    let claimed = AtomicBool::new(false);
    let watched = watch_with(
        b,
        &runtime,
        located.clone(),
        Duration::from_millis(50),
        || {
            claimed.store(true, Ordering::SeqCst);
        },
    );
    let driver = async {
        sd15_until("a look claims the bridge", || {
            claimed.load(Ordering::SeqCst)
        })
        .await;
        let bridge = crate::ingame::bridge(
            b,
            Arc::clone(&runtime),
            located.clone(),
            sd15_timing(),
            sd15_hooks(Arc::default()),
        );
        let offered = || Some(vec![(id.clone(), "offered".to_string(), None)]);
        let inner = async {
            sd15_until("the invite is offered", || {
                sd15_offers(&guest_cli) == offered()
            })
            .await;
            let writes = || {
                fs::read_to_string(guest_cli.root.join("offers.log"))
                    .unwrap()
                    .lines()
                    .count()
            };
            let before = writes();
            // The window moves into a friend's lobby: the same offers go out again.
            fs::write(guest_cli.root.join("remote"), "10.0.0.50:4567").unwrap();
            sd15_until("the offers are written again", || writes() > before).await;
            assert_eq!(sd15_offers(&guest_cli), offered());
            // The session ends: the watcher and the bridge end.
            fs::remove_file(guest_cli.root.join("hosting")).unwrap();
        };
        tokio::join!(bridge, inner);
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(watched, driver)
    })
    .await
    .expect("the watcher and the bridge end with the session");
    friends.shutdown().await;
}

/// SD15 review must-fix 2: an in-game Join moves only the window it was pressed in. A
/// session that ended, or another session, refuses with GAME_ENDED (ENDED in the
/// game); no lobby is opened and nothing switches.
#[tokio::test]
async fn sd15_an_in_game_join_never_opens_a_lobby_or_moves_another_session() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15g-host"), Fake::port("sd15g-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let id = friends.accepted_invite().await;
    friends.a.invites_sync().await.unwrap();
    friends.b.invites_sync().await.unwrap();
    let runtime = PortRuntime::default();
    let game = |session: &str| {
        join_action(
            &friends.b,
            &runtime,
            guest_cli.ports.clone(),
            id.clone(),
            true,
            JoinFrom::Game(session.into()),
        )
    };
    let error = game("an-older-session").await.unwrap_err();
    assert!(error.starts_with("GAME_ENDED:"), "{error}");
    assert_eq!(crate::ingame::failure_code(&error), "ENDED");
    // The window closed: the app's Join would open a lobby; the game's never does.
    fs::remove_file(guest_cli.root.join("hosting")).unwrap();
    let error = game("host-session").await.unwrap_err();
    assert!(error.starts_with("GAME_ENDED:"), "{error}");
    let count = |command: &str| {
        guest_cli
            .calls()
            .iter()
            .filter(|call| call.first().map(String::as_str) == Some(command))
            .count()
    };
    assert_eq!((count("launch"), count("port-switch")), (1, 0));
    assert!(!guest_cli.root.join("hosting").exists());
    friends.shutdown().await;
}

/// SD15 review should-fix 8: the app's Join of the same invite holds Busy; the
/// in-game Join waits for it and its success is the game's success, not BUSY.
#[tokio::test]
async fn sd15_an_in_game_join_of_the_invite_the_app_is_joining_waits_for_it() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15w-host"), Fake::port("sd15w-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let b = &friends.b;
    let id = friends.accepted_invite().await;
    friends.a.invites_sync().await.unwrap();
    b.invites_sync().await.unwrap();
    let runtime = Arc::new(PortRuntime::default());
    let hooks = sd15_hooks(Arc::new(AtomicBool::new(true)));
    let offer = || {
        crate::ingame::join_offer(
            b,
            Arc::clone(&runtime),
            guest_cli.ports.clone(),
            &id,
            "host-session",
            sd15_timing(),
            &hooks,
        )
    };
    // Busy for another reason: BUSY at once.
    assert_eq!(offer().await, Err("BUSY"));
    // Busy with the app's Join of this invite, which then succeeds.
    let app_join = Joining::new(&id);
    let app = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.invite_mark_joined(id.clone()).await.unwrap();
        drop(app_join);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(offer(), app)
    })
    .await
    .unwrap();
    assert_eq!(result, Ok(()));
    assert!(!joining(&id));
    assert!(!guest_cli
        .calls()
        .iter()
        .any(|call| call.first().map(String::as_str) == Some("port-switch")));
    friends.shutdown().await;
}

/// SD15 review should-fix 5: a bridge that gives up (failed calls) while offers show
/// replaces them with an empty list (the window would otherwise keep them for good).
#[tokio::test]
async fn sd15_a_bridge_that_gives_up_leaves_the_window_no_offers() {
    let _guard = DiscrepancyGuard::new();
    let (_relay, url) = local_relay().await;
    let (host_cli, guest_cli) = (Fake::port("sd15f-host"), Fake::port("sd15f-guest"));
    let friends = Friends::new(&url, &host_cli, &guest_cli).await;
    sd15_lobbies(&friends, &host_cli, &guest_cli).await;
    let id = friends
        .a
        .invite_send(friends.b_pk.clone(), PORT_PACKAGE.into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    let runtime = Arc::new(PortRuntime::default());
    assert!(runtime.start_ingame());
    let ports = guest_cli.ports.clone();
    let bridge = crate::ingame::bridge(
        &friends.b,
        Arc::clone(&runtime),
        move || Ok(ports.clone()),
        crate::ingame::Timing {
            max_failures: 3,
            ..sd15_timing()
        },
        sd15_hooks(Arc::default()),
    );
    let driver = async {
        sd15_until("the invite is offered", || {
            sd15_offers(&guest_cli) == Some(vec![(id.clone(), "offered".into(), None)])
        })
        .await;
        guest_cli.set("ingame-fails");
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(bridge, driver)
    })
    .await
    .expect("the bridge gives up");
    assert_eq!(sd15_offers(&guest_cli), Some(vec![]));
    assert!(runtime.start_ingame(), "the claim is freed");
    friends.shutdown().await;
}
