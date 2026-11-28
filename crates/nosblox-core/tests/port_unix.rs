//! The Unix forms of the Windows-only safeguards (docs/design/macos.md MP1, MP2):
//! user-only secret files by mode, the installation lock, output checks before each
//! start, process groups and the rule that a recorded PID is signalled only while it
//! runs a planned executable.
#![cfg(unix)]
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        secret,
        session::{self, LaunchReport, Phase, SessionPlan, SessionRequest, Timeouts},
    },
    util,
};
use port_fixture::{Setup, wait_until};
use std::{
    fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

fn temp(prefix: &str) -> std::path::PathBuf {
    let dir = port_fixture::temp_root().join(format!("nosblox-{prefix}-{}", util::unique_id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn user_only_files_are_mode_0600_and_anything_wider_is_refused() {
    let dir = temp("unix-secret");
    let path = dir.join("join-code.token");
    secret::create_user_only(&path, b"0123456789ABCDEFGHJK").unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    secret::check_user_only(&path).unwrap();
    let again = secret::create_user_only(&path, b"x").unwrap_err();
    assert_eq!(again.code, "SECRET_FILE");
    assert!(!again.message.contains("0123456789"));

    for mode in [0o640, 0o604, 0o660] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            secret::check_user_only(&path).unwrap_err().code,
            "SECRET_UNSAFE",
            "{mode:o}"
        );
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let link = dir.join("lobby-host.token");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert_eq!(
        secret::check_user_only(&link).unwrap_err().code,
        "SECRET_UNSAFE"
    );
    // A link where a secret file is to be created is never followed.
    assert!(secret::create_user_only(&link, b"x").is_err());
    assert_eq!(fs::read(&path).unwrap(), b"0123456789ABCDEFGHJK");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_holder_of_the_installation_lock_is_refused_until_the_first_ends() {
    let dir = temp("unix-lock");
    let first = util::installation_lock(&dir).unwrap();
    assert_eq!(
        util::installation_lock(&dir).err().unwrap().code,
        "INSTALLATION_BUSY"
    );
    drop(first);
    drop(util::installation_lock(&dir).unwrap());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rv5_the_installation_lock_file_is_removed_when_the_lock_ends() {
    let dir = temp("unix-lock-gone");
    let path = util::installation_lock_path(&dir).unwrap();
    let guard = util::installation_lock(&dir).unwrap();
    assert!(path.exists(), "the held lock has its file");
    drop(guard);
    assert!(!path.exists(), "the released lock left {}", path.display());
    // A refused second taker does not remove the holder's file either.
    let guard = util::installation_lock(&dir).unwrap();
    assert!(util::installation_lock(&dir).is_err());
    assert!(
        path.exists(),
        "a refused taker removed the holder's lock file"
    );
    drop(guard);
    assert!(!path.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rv5_a_file_removed_by_someone_else_is_not_removed_again_from_its_successor() {
    let dir = temp("unix-lock-successor");
    let path = util::installation_lock_path(&dir).unwrap();
    let first = util::installation_lock(&dir).unwrap();
    // The lock file vanishes under the holder (a temp cleaner); a new taker gets
    // a fresh file. The first holder's release must leave the new file alone.
    fs::remove_file(&path).unwrap();
    let second = util::installation_lock(&dir).unwrap();
    drop(first);
    assert!(
        path.exists(),
        "the first holder removed its successor's lock file"
    );
    assert_eq!(
        util::installation_lock(&dir).err().unwrap().code,
        "INSTALLATION_BUSY"
    );
    drop(second);
    assert!(!path.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rv5_a_link_at_the_lock_path_is_refused_and_left_alone() {
    let dir = temp("unix-lock-link");
    let path = util::installation_lock_path(&dir).unwrap();
    let target = dir.join("elsewhere.lock");
    fs::write(&target, b"").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let error = util::installation_lock(&dir).err().unwrap();
    assert_eq!(error.code, "INSTALLATION_BUSY");
    assert!(error.message.contains("symbolic link"), "{}", error.message);
    assert!(
        fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(target.exists());
    fs::remove_file(&path).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rv5_racing_takers_never_hold_one_installation_at_once() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let dir = temp("unix-lock-race");
    let path = util::installation_lock_path(&dir).unwrap();
    let holders = Arc::new(AtomicUsize::new(0));
    let overlaps = Arc::new(AtomicUsize::new(0));
    let taken = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (dir, holders, overlaps, taken) = (
                dir.clone(),
                holders.clone(),
                overlaps.clone(),
                taken.clone(),
            );
            std::thread::spawn(move || {
                for _ in 0..400 {
                    if let Ok(guard) = util::installation_lock(&dir) {
                        if holders.fetch_add(1, Ordering::SeqCst) != 0 {
                            overlaps.fetch_add(1, Ordering::SeqCst);
                        }
                        taken.fetch_add(1, Ordering::SeqCst);
                        std::thread::yield_now();
                        holders.fetch_sub(1, Ordering::SeqCst);
                        drop(guard);
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(
        overlaps.load(Ordering::SeqCst),
        0,
        "two takers held the lock at once"
    );
    assert!(taken.load(Ordering::SeqCst) > 0);
    assert!(!path.exists(), "the race left {}", path.display());
    fs::remove_dir_all(&dir).unwrap();
}

fn play(setup: &Setup) -> SessionPlan {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        Timeouts {
            verify: Duration::from_secs(20),
            probe: Duration::from_secs(10),
            ready: Duration::from_secs(20),
            stop_grace: Duration::from_secs(5),
        },
    )
    .unwrap()
}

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

#[test]
fn an_output_changed_after_the_host_hashed_it_is_refused_before_its_start() {
    let setup = Setup::ready_to_launch("unix-late-output");
    setup.behave("server-changes-client");
    let plan = play(&setup);
    assert_eq!(start(&setup, &plan).unwrap_err().code, "RUNTIME_CHANGED");
    let state = session::read_state(&plan.session_dir).unwrap().unwrap();
    assert!(
        state.processes.iter().all(|process| plan
            .clients
            .iter()
            .all(|client| client.role != process.role)),
        "no window started"
    );
}

/// The review's case: bytes rewritten in place with the size and modification time
/// put back. Only the change time, which a process cannot set, records it.
#[test]
fn an_output_rewritten_in_place_with_its_old_mtime_is_refused() {
    let setup = Setup::ready_to_launch("unix-in-place-output");
    setup.behave("server-rewrites-client-in-place");
    let plan = play(&setup);
    assert_eq!(start(&setup, &plan).unwrap_err().code, "RUNTIME_CHANGED");
}

fn grandchildren(dir: &Path) -> Vec<u32> {
    port_fixture::session_files(dir, ".grandchild")
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok()?.trim().parse().ok())
        .collect()
}

#[test]
fn stop_ends_each_window_with_its_whole_process_group() {
    let setup = Setup::ready_to_launch("unix-group");
    setup.behave("grandchild");
    let plan = play(&setup);
    start(&setup, &plan).unwrap();
    let mode = fs::metadata(&plan.session_dir)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "session folder is user-only");
    wait_until("each window started a child", 10_000, || {
        grandchildren(&plan.session_dir).len() == plan.clients.len()
    });
    let children = grandchildren(&plan.session_dir);
    assert!(children.iter().all(|pid| alive(*pid)));
    session::stop(&setup.package, &setup.data).unwrap();
    wait_until("the windows' children ended with them", 10_000, || {
        children.iter().all(|pid| !alive(*pid))
    });
}

#[test]
fn a_recorded_pid_that_runs_another_program_is_never_signalled() {
    let setup = Setup::ready_to_launch("unix-reused-pid");
    let plan = play(&setup);
    // Its own group leader, as a role process is, so only the image check spares it.
    let mut stranger = Command::new("/bin/sleep")
        .arg("600")
        .process_group(0)
        .spawn()
        .unwrap();
    let client = &plan.clients[0];
    // A session host that recorded a client and then died: its PID now belongs to
    // another program (here `sleep`, not the planned t6-client).
    session::start(&plan, &setup.data, |dir| {
        let state = serde_json::json!({
            "schema": session::STATE_SCHEMA,
            "session_id": plan.session_id,
            "phase": "ready",
            "host_pid": std::process::id(),
            "server": "127.0.0.1:47123",
            "processes": [{
                "role": client.role,
                "instance": client.instance,
                "pid": stranger.id(),
                "exit_code": null,
                "terminated": false,
                "stdout": dir.join("logs/client-1.stdout.log"),
                "stderr": dir.join("logs/client-1.stderr.log"),
            }],
            "stop_requested": false,
            "error": null,
            "notes": [],
        });
        fs::write(dir.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
        Ok(Box::new(|| None))
    })
    .unwrap();
    assert_eq!(
        session::stop(&setup.package, &setup.data).unwrap_err().code,
        "SESSION_NOT_RUNNING"
    );
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(!status.session.running);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        stranger.try_wait().unwrap().is_none(),
        "sleep was signalled"
    );
    stranger.kill().unwrap();
    stranger.wait().unwrap();
    let state = session::read_state(&plan.session_dir).unwrap().unwrap();
    assert_eq!(state.phase, Phase::Ready);
}
