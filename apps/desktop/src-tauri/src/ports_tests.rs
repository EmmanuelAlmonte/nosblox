use super::*;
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
            println!(r#"{{"package":"bo2rust","rev":"26e88487dbca1979eca1ad046da839a07d8988ef","runtimeDir":"{}","outputs":{outputs},"approved":true}}"#, escape(&data.join("ports\\bo2rust\\runtime").display().to_string()));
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

struct Fake {
    root: PathBuf,
    ports: Ports,
}
impl Fake {
    fn new(label: &str) -> Self {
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
        fs::write(&source, FAKE_CLI).unwrap();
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
    assert_eq!(
        stop_args("bo2rust").unwrap(),
        os(&["stop", "bo2rust", "--json"])
    );
    // SkyCraft keeps its own admission: the SkyCraft commands still refuse BO2Rust.
    assert!(crate::bridge::package_args("launch", "bo2rust".into()).is_err());
    assert!(crate::bridge::package_args("launch", "skycraft".into()).is_ok());
}

#[test]
fn folders_must_be_absolute_existing_local_directories() {
    let f = std::env::temp_dir().join(format!("nosblox-port-folder-{}", std::process::id()));
    fs::create_dir_all(&f).unwrap();
    let file = f.join("t6-session.exe");
    fs::write(&file, b"synthetic").unwrap();
    let dir = f.display().to_string();
    assert_eq!(port_folder(&dir).unwrap(), f);
    let refused = |raw: &str| port_folder(raw).unwrap_err();
    for raw in [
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
    ] {
        assert!(refused(raw).starts_with("PATH_REQUIRED"), "{raw:?}");
    }
    assert!(refused(&format!(
        "{dir}\\..\\{}",
        f.file_name().unwrap().to_string_lossy()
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
    let assets = f.ports.data.join("ports\\bo2rust\\assets");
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
    let error = f.ports.launch("bo2rust", true).unwrap_err();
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
    f.ports
        .set_folder("bo2rust", "gameDir", &f.folder("Black Ops II"))
        .unwrap();
    let launched = f.ports.launch("bo2rust", true).unwrap();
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
        vec!["launch", "bo2rust", "--yes", "--game-dir", &game, "--json"],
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
        "ports::port_prepare,",
        "ports::port_launch,",
        "ports::port_stop",
    ] {
        assert!(main.contains(command), "{command}");
    }
    let bounds = Bounds::default();
    // Never shorter than the CLI's own 3 h build limit.
    assert!(bounds.prepare.kill_tree && bounds.prepare.timeout > Duration::from_secs(3 * 3600));
    // The launch keeper must outlive the CLI, so launch never kills its tree.
    assert!(!bounds.launch.kill_tree);
    assert!(bounds.status.timeout <= Duration::from_secs(120));
}
