use nosblox_core::{
    supervisor::{self, LaunchRequest, LogCapture, LogSource, LogStatus, MAX_LOG_BYTES},
    util,
};
#[cfg(windows)]
use std::time::{Duration, Instant};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The output of a fixture supervisor host, kept so a failure can show why it
/// stopped (RV7: an elevated run refuses the host before it captures anything).
#[cfg(windows)]
fn host_log(root: &std::path::Path) -> std::fs::File {
    std::fs::File::options()
        .create(true)
        .append(true)
        .open(root.join("host-output.log"))
        .unwrap()
}
#[cfg(windows)]
fn read_host_log(root: &std::path::Path) -> String {
    std::fs::read_to_string(root.join("host-output.log"))
        .unwrap_or_else(|error| format!("(no host output: {error})"))
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            test_paths::temp_root().join(format!("nosblox-supervisor-{}", util::unique_id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn request(&self) -> LaunchRequest {
        let game = self.0.join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("game.exe"), b"synthetic game").unwrap();
        fs::write(game.join("loader.exe"), b"synthetic loader").unwrap();
        LaunchRequest {
            game_root: game,
            game_executable: "game.exe".into(),
            planned_game_sha256: util::sha256(b"synthetic game"),
            loader_relative: "loader.exe".into(),
            loader_sha256: util::sha256(b"synthetic loader"),
            logs: vec![],
            data_dir: self.0.join("data"),
        }
    }
    fn log(&self, name: &str) -> LogSource {
        LogSource {
            label: name.trim_end_matches(".log").into(),
            path: self.0.join(name),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Only this explicitly created fixture root is removed; never follow source links.
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn drift_identifies_game_and_loader_with_measured_hashes_and_remedies() {
    let fixture = Fixture::new();
    let request = fixture.request();
    supervisor::drift_check(&request).unwrap();
    fs::write(request.game_root.join("game.exe"), b"updated game").unwrap();
    let error = supervisor::drift_check(&request).unwrap_err();
    assert_eq!(error.code, "VERSION_MISMATCH");
    assert!(error.message.contains(&request.planned_game_sha256));
    assert!(error.message.contains(&util::sha256(b"updated game")));
    assert!(error.message.contains("game executable"));
    assert!(error.message.contains("Re-plan"));
    assert!(error.message.contains("Never downgrade automatically"));
    fs::write(request.game_root.join("game.exe"), b"synthetic game").unwrap();
    fs::write(request.game_root.join("loader.exe"), b"wrong loader").unwrap();
    let error = supervisor::drift_check(&request).unwrap_err();
    assert_eq!(error.code, "VERSION_MISMATCH");
    assert!(error.message.contains(&request.loader_sha256));
    assert!(error.message.contains(&util::sha256(b"wrong loader")));
    assert!(error.message.contains("reinstall the loader"));
}

#[test]
fn missing_loader_and_invalid_pin_cannot_pass_drift_gate() {
    let fixture = Fixture::new();
    let mut request = fixture.request();
    fs::remove_file(request.game_root.join("loader.exe")).unwrap();
    let error = supervisor::drift_check(&request).unwrap_err();
    assert_eq!(error.code, "VERSION_MISMATCH");
    assert!(error.message.contains("current SHA-256 unavailable"));
    request.planned_game_sha256 = "UNRESOLVED".into();
    assert_eq!(
        supervisor::drift_check(&request).unwrap_err().code,
        "INVALID_HASH"
    );
}

#[test]
fn relative_executable_paths_cannot_escape_or_smuggle_arguments() {
    let fixture = Fixture::new();
    let mut request = fixture.request();
    for path in [
        "../loader.exe",
        "C:/loader.exe",
        "loader.exe\0 --anything",
        "loader.exe\" --anything",
    ] {
        request.loader_relative = path.into();
        assert_eq!(
            supervisor::drift_check(&request).unwrap_err().code,
            "PATH_ESCAPE"
        );
    }
}

#[test]
fn capture_skips_stale_logs_copies_new_or_changed_and_retains_missing_evidence() {
    let fixture = Fixture::new();
    let stale = fixture.log("skse64.log");
    let fresh = fixture.log("SkyCraft.log");
    let optional = fixture.log("skse64_steam_loader.log");
    fs::write(&stale.path, b"old session").unwrap();
    let stale_modified = fs::metadata(&stale.path).unwrap().modified().unwrap();
    let mut capture = LogCapture::begin(
        &fixture.0.join("data"),
        &[stale.clone(), fresh.clone(), optional],
    )
    .unwrap();
    let reports = capture.capture().unwrap();
    assert_eq!(reports[0].status, LogStatus::Unchanged);
    assert_eq!(reports[1].status, LogStatus::Missing);
    assert_eq!(reports[2].status, LogStatus::Missing);
    assert!(!capture.session_dir.join("skse64.log").exists());
    fs::write(&fresh.path, b"fresh session").unwrap();
    let reports = capture.capture().unwrap();
    assert_eq!(reports[1].status, LogStatus::Captured);
    assert_eq!(
        fs::read(reports[1].copied_path.as_ref().unwrap()).unwrap(),
        b"fresh session"
    );
    // Same size, different bytes: hash comparison must catch this independently of length.
    fs::write(&stale.path, b"new session").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&stale.path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(stale_modified))
        .unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::Captured);
    fs::remove_file(&fresh.path).unwrap();
    let reports = capture.capture().unwrap();
    assert_eq!(reports[1].status, LogStatus::Missing);
    assert_eq!(reports[1].sha256, Some(util::sha256(b"fresh session")));
    assert!(reports[1].copied_path.as_ref().unwrap().is_file());
    let report_path = capture.session_dir.join("session.log");
    drop(capture);
    let text = fs::read_to_string(report_path).unwrap();
    assert!(text.contains("exit: unavailable"));
    assert!(text.contains("skse64_steam_loader: Missing"));
    assert!(text.contains("Explorer-launched Prism/Minecraft"));
}

#[test]
fn oversized_logs_and_account_files_are_not_copied() {
    let fixture = Fixture::new();
    let source = fixture.log("SkyCraft.log");
    let mut capture =
        LogCapture::begin(&fixture.0.join("data"), std::slice::from_ref(&source)).unwrap();
    fs::File::create(&source.path)
        .unwrap()
        .set_len(MAX_LOG_BYTES + 1)
        .unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::TooLarge);
    assert!(!capture.session_dir.join("SkyCraft.log").exists());
    let accounts = fixture.log("accounts.json");
    fs::write(&accounts.path, b"synthetic secret").unwrap();
    assert_eq!(
        LogCapture::begin(&fixture.0.join("data"), &[accounts])
            .err()
            .unwrap()
            .code,
        "LOG_SOURCE"
    );
    let fake_latest = fixture.log("latest.log");
    assert_eq!(
        LogCapture::begin(&fixture.0.join("data"), &[fake_latest])
            .err()
            .unwrap()
            .code,
        "LOG_SOURCE"
    );
}

#[test]
fn only_explicit_minecraft_log_is_collected_not_adjacent_account_state() {
    let fixture = Fixture::new();
    let source = LogSource {
        label: "minecraft".into(),
        path: fixture
            .0
            .join("SkyCraft/Prism/instances/SkyCraft/.minecraft/logs/latest.log"),
    };
    fs::create_dir_all(source.path.parent().unwrap()).unwrap();
    let mut capture =
        LogCapture::begin(&fixture.0.join("data"), std::slice::from_ref(&source)).unwrap();
    fs::write(
        fixture.0.join("SkyCraft/Prism/accounts.json"),
        b"synthetic private data",
    )
    .unwrap();
    fs::write(source.path, b"new minecraft log").unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::Captured);
    let names: Vec<_> = fs::read_dir(&capture.session_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(
        names
            .iter()
            .all(|name| name == "session.log" || name == "minecraft.log")
    );
}

#[test]
fn directories_and_bad_labels_are_rejected_without_recursive_collection() {
    let fixture = Fixture::new();
    let mut source = fixture.log("SkyCraft.log");
    fs::create_dir(&source.path).unwrap();
    let mut capture = LogCapture::begin(&fixture.0.join("data"), &[source.clone()]).unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::Unsafe);
    source.label = "../accounts".into();
    assert_eq!(
        LogCapture::begin(&fixture.0.join("data"), &[source])
            .err()
            .unwrap()
            .code,
        "LOG_SOURCE"
    );
}

fn symlink_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }
    #[cfg(windows)]
    {
        match std::os::windows::fs::symlink_file(target, link) {
            Ok(()) => true,
            Err(error) if error.raw_os_error() == Some(1314) => {
                eprintln!(
                    "SKIPPED file-symlink assertion: Windows symlink privilege unavailable (directory junction test still runs)"
                );
                false
            }
            Err(error) => panic!("fixture symlink: {error}"),
        }
    }
}

#[test]
fn log_and_executable_symlinks_are_never_followed() {
    let fixture = Fixture::new();
    let source = fixture.log("SkyCraft.log");
    let target = fixture.0.join("private.json");
    fs::write(&target, b"synthetic secret").unwrap();
    if !symlink_file(&target, &source.path) {
        return;
    }
    let mut capture = LogCapture::begin(&fixture.0.join("data"), &[source]).unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::Unsafe);
    assert!(!capture.session_dir.join("SkyCraft.log").exists());
    let request = fixture.request();
    fs::remove_file(request.game_root.join("loader.exe")).unwrap();
    assert!(symlink_file(&target, &request.game_root.join("loader.exe")));
    assert_eq!(
        supervisor::drift_check(&request).unwrap_err().code,
        "PATH_ESCAPE"
    );
}

#[cfg(windows)]
#[test]
fn log_parent_junction_is_rejected_even_without_symlink_privilege() {
    let fixture = Fixture::new();
    let target = fixture.0.join("outside");
    let link = fixture.0.join("junction");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("SkyCraft.log"), b"outside log").unwrap();
    // Shell use is fixture setup only, never the supervisor launch path.
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let source = LogSource {
        label: "SkyCraft".into(),
        path: link.join("SkyCraft.log"),
    };
    let mut capture = LogCapture::begin(&fixture.0.join("data"), &[source]).unwrap();
    assert_eq!(capture.capture().unwrap()[0].status, LogStatus::Unsafe);
    assert!(!capture.session_dir.join("SkyCraft.log").exists());
    // Unlink the explicitly known junction with native filesystem APIs before cleanup.
    fs::remove_dir(link).unwrap();
    assert_eq!(
        fs::read(target.join("SkyCraft.log")).unwrap(),
        b"outside log"
    );
}

#[cfg(not(windows))]
#[test]
fn portable_launch_returns_explicit_unsupported_without_writes() {
    let fixture = Fixture::new();
    let request = fixture.request();
    assert_eq!(
        supervisor::launch(&request).unwrap_err().code,
        "UnsupportedWindows"
    );
    assert!(!request.data_dir.exists());
}

#[cfg(windows)]
fn synthetic_request(fixture: &Fixture) -> LaunchRequest {
    synthetic_request_with_handle(fixture, 0)
}

#[cfg(windows)]
fn synthetic_request_with_handle(fixture: &Fixture, probe_handle: usize) -> LaunchRequest {
    let mut request = fixture.request();
    let source = fixture.0.join("owned_helper.rs");
    fs::write(&source, r#"
use std::{fs, process::Command, thread, time::Duration};
use std::os::windows::process::CommandExt;
fn main() {
    unsafe extern "system" {
        fn GetConsoleWindow() -> *mut std::ffi::c_void;
        fn GetFinalPathNameByHandleW(handle: *mut std::ffi::c_void, buffer: *mut u16, size: u32, flags: u32) -> u32;
    }
    assert!(unsafe { GetConsoleWindow() }.is_null(), "fixture inherited the CLI console");
    let me = std::env::current_exe().unwrap();
    let root = me.parent().unwrap();
    let allowed = ["SYSTEMROOT", "WINDIR", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "PATH"];
    for (key, value) in std::env::vars_os() {
        assert!(allowed.contains(&key.to_string_lossy().to_ascii_uppercase().as_str()), "unexpected environment key {key:?}");
        assert!(!value.to_string_lossy().contains("SYNTHETIC_SECRET_SENTINEL"));
        assert!(!value.to_string_lossy().contains(r"\\?\"), "verbatim environment path: {key:?}");
    }
    if me.file_name().unwrap() == "loader.exe" {
        let mut contents = String::new();
        for (key,value) in std::env::vars_os() { contents.push_str(&format!("{}={}\n", key.to_string_lossy(), value.to_string_lossy())); }
        fs::write(root.join("environment-proof"), contents).unwrap();
        const PROBE_HANDLE: usize = __PROBE_HANDLE__;
        if PROBE_HANDLE != 0 {
            let mut path = vec![0u16;32768];
            let size = unsafe { GetFinalPathNameByHandleW(PROBE_HANDLE as *mut _,path.as_mut_ptr(),path.len() as u32,0) } as usize;
            if size > 0 && size < path.len() {
                use std::os::windows::ffi::OsStringExt;
                let actual = std::path::PathBuf::from(std::ffi::OsString::from_wide(&path[..size]));
                assert_ne!(actual.canonicalize().unwrap(), root.parent().unwrap().join("private-handle").canonicalize().unwrap(), "inherited parent handle");
            }
            fs::write(root.join("no-inherited-handle"), b"checked").unwrap();
        }
    }
    assert_eq!(std::env::args_os().count(), 1, "supervisor added arguments");
    assert!(!std::env::current_dir().unwrap().to_string_lossy().starts_with(r"\\?\"), "verbatim child cwd");
    assert_eq!(std::env::current_dir().unwrap().canonicalize().unwrap(), root.canonicalize().unwrap());
    match me.file_name().unwrap().to_str().unwrap() {
        "loader.exe" => {
            let _child = Command::new(root.join("game.exe")).creation_flags(0x08000000).spawn().unwrap();
            fs::write(root.join("skse64_loader.log"), b"owned loader launched").unwrap();
            fs::write(root.join("root-started"), b"yes").unwrap();
            thread::sleep(Duration::from_millis(150));
            std::process::exit(7);
        },
        "game.exe" => {
            let _child = Command::new(root.join("grandchild.exe")).creation_flags(0x08000000).spawn().unwrap();
            fs::write(root.join("SkyCraft.log"), b"owned game running").unwrap();
            thread::sleep(Duration::from_millis(1100));
            fs::write(root.join("SkyCraft.log"), b"owned game finished").unwrap();
            fs::write(root.join("game-finished"), b"yes").unwrap();
            std::process::exit(23);
        },
        "grandchild.exe" => {
            thread::sleep(Duration::from_millis(1700));
            fs::write(root.join("grandchild-finished"), b"yes").unwrap();
        },
        "live.exe" => {
            fs::write(root.join("live-started"), b"yes").unwrap();
            for _ in 0..1000 {
                if root.join("release-live").exists() { return; }
                thread::sleep(Duration::from_millis(20));
            }
        },
        _ => panic!("unexpected fixture image"),
    }
}
"#.replace("__PROBE_HANDLE__", &probe_handle.to_string())).unwrap();
    let compiler_temp = fixture.0.join("compiler-temp");
    fs::create_dir_all(&compiler_temp).unwrap();
    let output = std::process::Command::new("rustc")
        .args(["--edition=2024", "--crate-name=owned_supervisor_fixture"])
        .arg(&source)
        .arg("-o")
        .arg(request.game_root.join("loader.exe"))
        .current_dir(&fixture.0)
        .env("TEMP", &compiler_temp)
        .env("TMP", &compiler_temp)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::copy(
        request.game_root.join("loader.exe"),
        request.game_root.join("game.exe"),
    )
    .unwrap();
    fs::copy(
        request.game_root.join("loader.exe"),
        request.game_root.join("grandchild.exe"),
    )
    .unwrap();
    request.planned_game_sha256 = util::sha256_file(&request.game_root.join("game.exe")).unwrap();
    request.loader_sha256 = util::sha256_file(&request.game_root.join("loader.exe")).unwrap();
    request.logs = vec![
        LogSource {
            label: "loader".into(),
            path: request.game_root.join("skse64_loader.log"),
        },
        LogSource {
            label: "SkyCraft".into(),
            path: request.game_root.join("SkyCraft.log"),
        },
    ];
    request
}

#[cfg(windows)]
#[test]
fn job_waits_for_grandchild_and_records_distinct_loader_and_game_exits() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    let started = Instant::now();
    let report = supervisor::launch(&request).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(1600));
    assert!(request.game_root.join("grandchild-finished").is_file());
    // Windows may add headless console-host descendants to the three owned helpers.
    assert!(report.total_job_processes >= 3);
    assert_eq!(report.status, supervisor::SessionStatus::Finished);
    assert_eq!(report.active_job_processes, Some(0));
    assert_eq!(report.game_root, request.game_root.canonicalize().unwrap());
    assert!(report.job_name.starts_with("Local\\nosblox-session-"));
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    assert_eq!(report.root_exit.as_ref().unwrap().exit_code, Some(7));
    assert_eq!(report.game_exits.len(), 1);
    assert_eq!(report.game_exits[0].exit_code, Some(23));
    assert!(report.observed_processes.len() >= 3);
    assert!(report.observed_processes.iter().any(|process| {
        process
            .image
            .as_ref()
            .is_some_and(|image| image.ends_with("grandchild.exe"))
    }));
    assert!(
        report
            .logs
            .iter()
            .all(|log| log.status == LogStatus::Captured)
    );
    let text = fs::read_to_string(report.session_dir.join("session.log")).unwrap();
    assert!(text.contains("no active Job processes"));
    assert!(text.contains("Some(7)"));
    assert!(text.contains("Some(23)"));
}

#[cfg(windows)]
#[test]
fn loader_hash_blocks_launch_before_execution_or_session_writes() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    fs::write(
        request.game_root.join("loader.exe"),
        b"unapproved changed loader",
    )
    .unwrap();
    assert_eq!(
        supervisor::launch(&request).unwrap_err().code,
        "VERSION_MISMATCH"
    );
    assert!(!request.game_root.join("root-started").exists());
    assert!(!request.data_dir.exists());
}

#[cfg(windows)]
#[test]
fn session_data_inside_game_installation_is_rejected() {
    let fixture = Fixture::new();
    let mut request = synthetic_request(&fixture);
    request.data_dir = request.game_root.join("nosblox-data");
    assert_eq!(
        supervisor::launch(&request).unwrap_err().code,
        "PATH_ESCAPE"
    );
    assert!(!request.game_root.join("root-started").exists());
    assert!(!request.data_dir.exists());
}

#[cfg(windows)]
#[test]
#[ignore = "child harness: invoked only by supervisor_exit_leaves_owned_descendants_alive"]
fn fixture_supervisor_host() {
    let root =
        PathBuf::from(std::env::var_os("NOSBLOX_SUPERVISOR_FIXTURE_ROOT").expect("fixture root"));
    if std::env::var_os("NOSBLOX_SUPERVISOR_FIXTURE_PRIVACY").is_some() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
        let fixture = std::mem::ManuallyDrop::new(Fixture(root.clone()));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(root.join("private-handle"))
            .unwrap();
        unsafe {
            SetHandleInformation(
                HANDLE(file.as_raw_handle()),
                HANDLE_FLAG_INHERIT.0,
                HANDLE_FLAG_INHERIT,
            )
            .unwrap();
        }
        let request = synthetic_request_with_handle(&fixture, file.as_raw_handle() as usize);
        let environment = supervisor::FixtureEnvironment {
            local_app_data: root.join("isolated-local"),
            temp: root.join("isolated-temp"),
        };
        fs::create_dir(&environment.local_app_data).unwrap();
        fs::create_dir(&environment.temp).unwrap();
        let report = supervisor::launch_with_fixture_environment(&request, &environment).unwrap();
        assert_eq!(report.root_exit.unwrap().exit_code, Some(7));
        return;
    }
    // This harness borrows the caller-owned fixture; it must not remove it on exit.
    let game_root = root.join("game");
    let request = LaunchRequest {
        planned_game_sha256: util::sha256_file(&game_root.join("game.exe")).unwrap(),
        loader_sha256: util::sha256_file(&game_root.join("loader.exe")).unwrap(),
        game_executable: "game.exe".into(),
        loader_relative: "loader.exe".into(),
        logs: vec![LogSource {
            label: "SkyCraft".into(),
            path: game_root.join("SkyCraft.log"),
        }],
        game_root,
        data_dir: root.join("data"),
    };
    if std::env::var_os("NOSBLOX_SUPERVISOR_FIXTURE_KEEPER").is_some() {
        let mut keeper = None;
        supervisor::launch_with_keeper(&request, |session_dir| {
            keeper = Some(start_fixture_keeper(session_dir)?);
            assert!(
                !request.game_root.join("root-started").exists(),
                "loader ran before keeper acknowledgement"
            );
            Ok(())
        })
        .unwrap();
        assert!(keeper.as_mut().unwrap().wait().unwrap().success());
    } else {
        supervisor::launch(&request).unwrap();
    }
}

#[cfg(windows)]
#[test]
fn supervisor_exit_leaves_owned_descendants_alive_and_partial_logs_on_disk() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "fixture_supervisor_host",
            "--nocapture",
        ])
        .env("NOSBLOX_SUPERVISOR_FIXTURE_ROOT", &fixture.0)
        .stdout(host_log(&fixture.0))
        .stderr(host_log(&fixture.0))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut partial = None;
    while Instant::now() < deadline {
        if let Ok(entries) = fs::read_dir(request.data_dir.join("sessions")) {
            for entry in entries.flatten() {
                if entry.path().join("SkyCraft.log").is_file() {
                    partial = Some(entry.path());
                    break;
                }
            }
        }
        if partial.is_some() {
            break;
        }
        assert!(
            host.try_wait().unwrap().is_none(),
            "synthetic supervisor exited before capture\n{}",
            read_host_log(&fixture.0)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // Terminate only the test-created supervisor handle. Its separate Job has no kill-on-close.
    host.kill().unwrap();
    host.wait().unwrap();
    assert_eq!(
        supervisor::is_game_active(&request.data_dir, &request.game_root)
            .unwrap_err()
            .code,
        "SESSION_UNVERIFIED"
    );
    let partial = partial.expect("periodic capture before fixture supervisor termination");
    let persisted: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(partial.join("session.json")).unwrap()).unwrap();
    assert_eq!(persisted.status, supervisor::SessionStatus::Running);
    assert_eq!(
        persisted.game_root,
        request.game_root.canonicalize().unwrap()
    );
    let different_game = fixture.0.join("different-game");
    fs::create_dir(&different_game).unwrap();
    assert!(!supervisor::is_game_active(&request.data_dir, &different_game).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !request.game_root.join("grandchild-finished").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(request.game_root.join("game-finished").is_file());
    assert!(request.game_root.join("grandchild-finished").is_file());
    assert_eq!(
        supervisor::is_game_active(&request.data_dir, &request.game_root)
            .unwrap_err()
            .code,
        "SESSION_UNVERIFIED"
    );
    assert_eq!(
        fs::read(partial.join("SkyCraft.log")).unwrap(),
        b"owned game running"
    );
    let text = fs::read_to_string(partial.join("session.log")).unwrap();
    assert!(text.contains("pending"));
    assert!(text.contains("Explorer-launched Prism/Minecraft"));
    // Let the helper return after its final marker, before fixture cleanup.
    std::thread::sleep(Duration::from_millis(100));
}

#[cfg(windows)]
#[test]
#[ignore = "child harness: invoked by keeper fixtures"]
fn fixture_keeper_host() {
    let session = PathBuf::from(
        std::env::var_os("NOSBLOX_SUPERVISOR_FIXTURE_SESSION").expect("fixture session"),
    );
    supervisor::keep_session_alive(&session).unwrap();
}

#[cfg(windows)]
fn start_fixture_keeper(session: &Path) -> nosblox_core::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", "fixture_keeper_host", "--nocapture"])
        .env("NOSBLOX_SUPERVISOR_FIXTURE_SESSION", session)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW for this temporary fixture keeper.
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.join("keeper.ready").is_file() {
        if child.try_wait()?.is_some() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(nosblox_core::Error::new(
                "SESSION_KEEPER",
                "Synthetic keeper startup failed/timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(child)
}

#[cfg(windows)]
#[test]
fn named_job_keeper_survives_cli_exit_and_finishes_logs_without_state_regression() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "fixture_supervisor_host",
            "--nocapture",
        ])
        .env("NOSBLOX_SUPERVISOR_FIXTURE_ROOT", &fixture.0)
        .env("NOSBLOX_SUPERVISOR_FIXTURE_KEEPER", "1")
        .stdout(host_log(&fixture.0))
        .stderr(host_log(&fixture.0))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let session = loop {
        let found = fs::read_dir(request.data_dir.join("sessions"))
            .ok()
            .and_then(|entries| {
                entries.flatten().map(|entry| entry.path()).find(|path| {
                    path.join("SkyCraft.log").is_file() && path.join("keeper.ready").is_file()
                })
            });
        if let Some(session) = found {
            break session;
        }
        assert!(
            Instant::now() < deadline,
            "keeper fixture never captured initial log"
        );
        assert!(
            host.try_wait().unwrap().is_none(),
            "{}",
            read_host_log(&fixture.0)
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    host.kill().unwrap();
    host.wait().unwrap();
    assert!(supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.join("keeper.finished").exists() {
        assert!(
            Instant::now() < deadline,
            "keeper did not witness whole Job exit"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // Witness precedes the final shared report; wait for the documented takeover write.
    loop {
        let report: supervisor::SessionReport =
            serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
        if report.status == supervisor::SessionStatus::Finished {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let report: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    assert_eq!(report.active_job_processes, Some(0));
    assert_eq!(report.root_exit.as_ref().unwrap().exit_code, Some(7));
    assert_eq!(report.game_exits[0].exit_code, Some(23));
    assert_eq!(
        fs::read(session.join("SkyCraft.log")).unwrap(),
        b"owned game finished"
    );
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    std::thread::sleep(Duration::from_millis(100));
    let reread: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    assert_eq!(reread.status, supervisor::SessionStatus::Finished);
}

#[cfg(windows)]
#[test]
fn callback_failure_only_terminates_suspended_root_and_records_failed_empty_job() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    let error = supervisor::launch_with_keeper(&request, |session| {
        let report: supervisor::SessionReport =
            serde_json::from_slice(&fs::read(session.join("session.json"))?)?;
        assert_eq!(report.status, supervisor::SessionStatus::Running);
        assert_eq!(report.active_job_processes, Some(1));
        assert_eq!(report.game_root, request.game_root.canonicalize()?);
        assert!(supervisor::is_game_active(
            &request.data_dir,
            &request.game_root
        )?);
        Err(nosblox_core::Error::new(
            "FIXTURE",
            "deliberate callback failure",
        ))
    })
    .unwrap_err();
    assert!(
        error
            .message
            .contains("terminated only the newly-created suspended loader"),
        "{}: {}",
        error.code,
        error.message
    );
    assert!(!request.game_root.join("root-started").exists());
    assert!(!request.game_root.join("game-finished").exists());
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    let session = fs::read_dir(request.data_dir.join("sessions"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let report: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    assert_eq!(report.status, supervisor::SessionStatus::Failed);
    assert_eq!(report.active_job_processes, Some(0));
}

#[cfg(windows)]
#[test]
fn callback_return_without_keeper_acknowledgement_cannot_run_loader() {
    let fixture = Fixture::new();
    let request = synthetic_request(&fixture);
    assert!(supervisor::launch_with_keeper(&request, |_| Ok(())).is_err());
    assert!(!request.game_root.join("root-started").exists());
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
}

#[cfg(windows)]
#[test]
fn failed_process_creation_retains_failed_state_and_proves_no_active_job() {
    let fixture = Fixture::new();
    let request = fixture.request(); // Approved hash, but intentionally not a PE executable.
    let error = supervisor::launch(&request).unwrap_err();
    let session = fs::read_dir(request.data_dir.join("sessions"))
        .unwrap_or_else(|e| {
            panic!(
                "no session folder ({e}); launch said {}: {}",
                error.code, error.message
            )
        })
        .next()
        .unwrap()
        .unwrap()
        .path();
    let report: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    assert_eq!(report.status, supervisor::SessionStatus::Failed);
    assert_eq!(report.active_job_processes, Some(0));
    assert!(report.root_exit.is_none());
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    assert!(
        fs::read_to_string(session.join("session.log"))
            .unwrap()
            .contains("failed; no active Job processes")
    );
}

#[cfg(windows)]
#[test]
fn active_check_fails_closed_on_corrupt_session_records() {
    let fixture = Fixture::new();
    let request = fixture.request();
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    let session = request.data_dir.join("sessions/owned-fixture");
    fs::create_dir_all(&session).unwrap();
    fs::write(session.join("session.json"), b"corrupt record").unwrap();
    assert!(supervisor::is_game_active(&request.data_dir, &request.game_root).is_err());
}

#[test]
fn injected_elevation_refuses_before_any_session_write() {
    let fixture = Fixture::new();
    let request = fixture.request();
    let error = supervisor::launch_with_elevation_check(&request, || Ok(true)).unwrap_err();
    assert_eq!(error.code, "ELEVATED_LAUNCH");
    assert!(error.message.contains("unelevated"));
    assert!(!request.data_dir.exists());
    assert!(!request.game_root.join("root-started").exists());
    let error = supervisor::launch_with_elevation_check(&request, || {
        Err(nosblox_core::Error::new(
            "TOKEN_FIXTURE",
            "token unavailable",
        ))
    })
    .unwrap_err();
    assert_eq!(error.code, "TOKEN_FIXTURE");
    assert!(!request.data_dir.exists());
}

#[cfg(windows)]
fn stale_record(fixture: &Fixture) -> (LaunchRequest, PathBuf, serde_json::Value) {
    let request = fixture.request();
    // Synthetic non-PE bytes: creation fails without ever running a child.
    let error = supervisor::launch(&request).unwrap_err();
    let session = fs::read_dir(request.data_dir.join("sessions"))
        .unwrap_or_else(|e| {
            panic!(
                "no session folder ({e}); launch said {}: {}",
                error.code, error.message
            )
        })
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut record: serde_json::Value =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    record["status"] = "Running".into();
    record["active_job_processes"] = 1.into();
    fs::write(
        session.join("session.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    (request, session, record)
}

#[cfg(windows)]
#[test]
fn automatic_reboot_clears_simulated_stale_record_and_retains_both_boot_identities() {
    let fixture = Fixture::new();
    let (request, session, mut record) = stale_record(&fixture);
    let current = record["boot"].clone();
    let current_time = current["boot_utc"].as_u64().unwrap();
    record["session_start_utc"] = (current_time - 1).into();
    record["boot"]["boot_utc"] = (current_time - 100).into();
    record["boot"]["identity"] = util::sha256(b"synthetic previous startup event").into();
    fs::write(
        session.join("session.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let bytes = fs::read(session.join("session.json")).unwrap();
    assert_eq!(
        supervisor::inspect_stale_sessions(&request.data_dir, &request.game_root).unwrap()[0].state,
        supervisor::RecoveryState::RebootProven
    );
    assert_eq!(
        supervisor::recover_sessions(&request.data_dir, &request.game_root, false).unwrap()[0]
            .state,
        supervisor::RecoveryState::RebootProven
    );
    assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes); // Inspection is observation only.
    assert!(!supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap());
    let report: supervisor::SessionReport =
        serde_json::from_slice(&fs::read(session.join("session.json")).unwrap()).unwrap();
    assert_eq!(report.status, supervisor::SessionStatus::Finished);
    assert_eq!(report.active_job_processes, Some(0));
    match report.recovery.unwrap() {
        supervisor::RecoveryEvidence::Reboot {
            previous,
            current: observed,
            session_start_utc,
        } => {
            assert_ne!(previous.identity, observed.identity);
            assert_eq!(serde_json::to_value(observed).unwrap(), current);
            assert!(current_time > session_start_utc);
        }
        other => panic!("wrong recovery proof: {other:?}"),
    }
    assert!(report.root_exit.is_none());
    assert!(!request.game_root.join("root-started").exists());
    assert!(
        fs::read_to_string(session.join("session.log"))
            .unwrap()
            .contains("reboot proof")
    );
}

#[cfg(windows)]
#[test]
fn same_boot_lost_keeper_stays_unverified_and_inaccessible_inventory_fails_closed() {
    let fixture = Fixture::new();
    let (request, session, _) = stale_record(&fixture);
    let bytes = fs::read(session.join("session.json")).unwrap();
    let inspection =
        supervisor::inspect_stale_sessions(&request.data_dir, &request.game_root).unwrap();
    assert!(matches!(
        inspection[0].state,
        supervisor::RecoveryState::ConfirmationRequired
            | supervisor::RecoveryState::InventoryUnavailable
    ));
    assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
    let error = supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap_err();
    assert_eq!(error.code, "SESSION_UNVERIFIED");
    assert!(error.message.contains("recover_sessions"));
    assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
    // On hosts with protected processes, confirmation cannot override missing facts.
    if inspection[0].state == supervisor::RecoveryState::InventoryUnavailable {
        assert!(!inspection[0].inventory_errors.is_empty());
        let result =
            supervisor::recover_sessions(&request.data_dir, &request.game_root, true).unwrap();
        assert_eq!(
            result[0].state,
            supervisor::RecoveryState::InventoryUnavailable
        );
        assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
    }
}

#[cfg(windows)]
#[test]
fn full_canonical_image_inventory_blocks_live_fixture_and_never_terminates_it() {
    use std::os::windows::process::CommandExt;
    struct OwnedChild {
        child: std::process::Child,
        release: PathBuf,
    }
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = fs::write(&self.release, b"fixture done");
            let _ = self.child.wait();
        }
    }
    let fixture = Fixture::new();
    let (_, session, _) = stale_record(&fixture);
    let request = synthetic_request(&fixture);
    let live = request.game_root.join("live.exe");
    fs::copy(request.game_root.join("loader.exe"), &live).unwrap();
    let child = std::process::Command::new(&live)
        .creation_flags(0x0800_0000)
        .env_clear()
        .envs(supervisor::game_environment().unwrap())
        .current_dir(&request.game_root)
        .spawn()
        .unwrap();
    let mut owned = OwnedChild {
        child,
        release: request.game_root.join("release-live"),
    };
    // Same basename in a sibling sharing the root's string prefix is not a match.
    let sibling = fixture.0.join("game-sibling");
    fs::create_dir(&sibling).unwrap();
    fs::copy(&live, sibling.join("live.exe")).unwrap();
    let mut foreign = OwnedChild {
        child: std::process::Command::new(sibling.join("live.exe"))
            .creation_flags(0x0800_0000)
            .env_clear()
            .envs(supervisor::game_environment().unwrap())
            .current_dir(&sibling)
            .spawn()
            .unwrap(),
        release: sibling.join("release-live"),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !request.game_root.join("live-started").exists() {
        assert!(Instant::now() < deadline && owned.child.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    while !sibling.join("live-started").exists() {
        assert!(Instant::now() < deadline && foreign.child.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    let bytes = fs::read(session.join("session.json")).unwrap();
    for confirmed in [false, true] {
        let inspections =
            supervisor::recover_sessions(&request.data_dir, &request.game_root, confirmed).unwrap();
        assert_eq!(
            inspections[0].state,
            supervisor::RecoveryState::RootProcessesRunning
        );
        assert!(
            inspections[0]
                .root_processes
                .iter()
                .any(|process| process.pid == owned.child.id()
                    && process.image == live.canonicalize().unwrap())
        );
        assert!(
            inspections[0]
                .root_processes
                .iter()
                .all(|process| process.pid != foreign.child.id())
        );
        assert_eq!(fs::read(session.join("session.json")).unwrap(), bytes);
        assert!(owned.child.try_wait().unwrap().is_none());
    }
    let error = supervisor::is_game_active(&request.data_dir, &request.game_root).unwrap_err();
    assert_eq!(error.code, "SESSION_UNVERIFIED");
    assert!(error.message.contains("live.exe"));
    assert!(owned.child.try_wait().unwrap().is_none());
    assert!(foreign.child.try_wait().unwrap().is_none());
}

#[cfg(windows)]
#[test]
fn game_child_has_only_allowlisted_environment_and_no_inheritable_parent_file_handle() {
    let fixture = Fixture::new();
    let malicious_path = fixture.0.join("injected-cli-path");
    let path = format!(
        "{};{}",
        malicious_path.display(),
        std::env::var("PATH").unwrap()
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "fixture_supervisor_host",
            "--nocapture",
        ])
        .env("NOSBLOX_SUPERVISOR_FIXTURE_ROOT", &fixture.0)
        .env("NOSBLOX_SUPERVISOR_FIXTURE_PRIVACY", "1")
        .env("SUPERVISOR_SENTINEL", "SYNTHETIC_SECRET_SENTINEL")
        .env("NOSBLOX_NWC_SECRET", "SYNTHETIC_SECRET_SENTINEL")
        .env("AWS_SECRET_ACCESS_KEY", "SYNTHETIC_SECRET_SENTINEL")
        .env("NOSTR_SECRET", "SYNTHETIC_SECRET_SENTINEL")
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let game = fixture.0.join("game");
    assert!(game.join("no-inherited-handle").exists());
    let environment = fs::read_to_string(game.join("environment-proof")).unwrap();
    assert!(!environment.contains("SENTINEL"));
    assert!(!environment.contains("NOSBLOX_"));
    assert!(!environment.contains("SECRET"));
    assert!(!environment.contains("injected-cli-path"));
    assert!(environment.contains(fixture.0.join("isolated-local").to_str().unwrap()));
    assert!(environment.contains(fixture.0.join("isolated-temp").to_str().unwrap()));
}

#[path = "test_paths.rs"]
mod test_paths;
