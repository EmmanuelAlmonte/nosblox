//! `remove bo2rust` (ports-m4.md P4.4, P4.6): the runtime and the prepared folder
//! go, saves stay unless asked, session logs always stay. Fixture folders only.
mod port_fixture;

use nosblox_core::ports::{remove, session};
use port_fixture::Setup;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn names(targets: &[remove::RemovalTarget]) -> Vec<&str> {
    targets.iter().map(|target| target.name.as_str()).collect()
}

/// Every file below `dir` with its bytes, sorted.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = vec![];
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path.strip_prefix(dir).unwrap().to_owned(), bytes));
            }
        }
    }
    found.sort();
    found
}

/// A save and an ended session's log, as play leaves them.
fn played(setup: &Setup) -> (PathBuf, PathBuf) {
    let layout = setup.layout();
    let save = layout.saves_dir().join("profile.bin");
    fs::create_dir_all(layout.saves_dir()).unwrap();
    fs::write(&save, b"player save").unwrap();
    let log = layout.sessions_dir().join("123").join("server.log");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, b"ended session log").unwrap();
    (save, log)
}

#[test]
fn removal_deletes_runtime_and_prepared_folder_and_keeps_saves_and_logs() {
    let setup = Setup::ready_to_launch("remove-keep");
    let (save, log) = played(&setup);
    let layout = setup.layout();
    let plan = remove::plan(&setup.package, &setup.data, false).unwrap();
    assert_eq!(names(&plan.remove), ["runtime", "assets"]);
    assert!(plan.remove.iter().all(|target| target.files > 0));
    assert_eq!(plan.keep, [layout.saves_dir(), layout.sessions_dir()]);

    let report = remove::remove(&setup.package, &setup.data, false).unwrap();
    assert_eq!(names(&report.removed), ["runtime", "assets"]);
    assert!(report.leftovers.is_empty(), "{:?}", report.leftovers);
    assert!(!layout.port_dir().join("runtime").exists());
    assert!(!layout.assets_dir().exists());
    assert_eq!(fs::read(&save).unwrap(), b"player save");
    assert_eq!(fs::read(&log).unwrap(), b"ended session log");
    // Nothing is moved aside and left behind.
    let mut left: Vec<String> = fs::read_dir(layout.port_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["saves", "sessions"]);
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(!status.runtime.built && !status.prepared.imported);
}

#[test]
fn saves_go_only_when_the_player_asks() {
    let setup = Setup::ready_to_launch("remove-saves");
    let (save, log) = played(&setup);
    let plan = remove::plan(&setup.package, &setup.data, true).unwrap();
    assert_eq!(names(&plan.remove), ["runtime", "assets", "saves"]);
    assert_eq!(plan.keep, [setup.layout().sessions_dir()]);
    remove::remove(&setup.package, &setup.data, true).unwrap();
    assert!(!save.exists());
    assert_eq!(fs::read(&log).unwrap(), b"ended session log");
}

#[test]
fn removal_with_nothing_installed_writes_nothing() {
    let setup = Setup::new("remove-empty");
    let plan = remove::plan(&setup.package, &setup.data, true).unwrap();
    assert!(plan.remove.is_empty() && plan.keep.is_empty());
    let report = remove::remove(&setup.package, &setup.data, true).unwrap();
    assert!(report.removed.is_empty());
    assert!(!setup.layout().port_dir().exists());
}

#[test]
fn earlier_leftovers_are_removed_too() {
    let setup = Setup::ready_to_launch("remove-leftovers");
    let port_dir = setup.layout().port_dir();
    for name in [".remove-1-2-3-runtime", ".trash-4-5-6"] {
        fs::create_dir_all(port_dir.join(name).join("sub")).unwrap();
        fs::write(port_dir.join(name).join("sub/file"), b"x").unwrap();
    }
    let plan = remove::plan(&setup.package, &setup.data, false).unwrap();
    assert_eq!(
        names(&plan.remove),
        ["runtime", "assets", ".remove-1-2-3-runtime", ".trash-4-5-6"]
    );
    let report = remove::remove(&setup.package, &setup.data, false).unwrap();
    assert!(report.leftovers.is_empty());
    assert!(fs::read_dir(&port_dir).unwrap().next().is_none());
}

#[cfg(windows)]
#[test]
fn removal_is_refused_while_a_session_runs() {
    let setup = Setup::ready_to_launch("remove-running");
    let plan = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &session::SessionRequest::Play,
        session::Timeouts::default(),
    )
    .unwrap();
    let data = setup.data.clone();
    session::start(&plan, &setup.data, move |dir| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished().then(|| "host finished".to_owned())
        }))
    })
    .unwrap();
    let layout = setup.layout();
    let before = tree(&layout.port_dir().join("runtime"));
    let error = remove::remove(&setup.package, &setup.data, true).unwrap_err();
    assert_eq!(error.code, "SESSION_RUNNING", "{error}");
    assert_eq!(tree(&layout.port_dir().join("runtime")), before);
    assert!(layout.assets_dir().exists());
    session::stop(&setup.package, &setup.data).unwrap();
}

/// A file held open without delete sharing stops the removal before anything is
/// deleted; the folders moved aside so far come back.
#[cfg(windows)]
#[test]
fn a_file_in_use_stops_removal_before_anything_is_deleted() {
    use std::os::windows::fs::OpenOptionsExt;
    let setup = Setup::ready_to_launch("remove-in-use");
    let layout = setup.layout();
    let runtime = layout.port_dir().join("runtime");
    let runtime_before = tree(&runtime);
    let assets_before = tree(&layout.assets_dir());
    let held = layout.assets_dir().join("held.bin");
    fs::write(&held, b"held").unwrap();
    // FILE_SHARE_READ only.
    let open = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&held)
        .unwrap();
    let error = remove::remove(&setup.package, &setup.data, false).unwrap_err();
    drop(open);
    assert_eq!(error.code, "PORT_FILES_IN_USE", "{error}");
    assert!(error.message.contains("Nothing was removed"), "{error}");
    assert_eq!(tree(&runtime), runtime_before);
    fs::remove_file(&held).unwrap();
    assert_eq!(tree(&layout.assets_dir()), assets_before);
}

/// A junction in place of a declared folder is refused; its target is untouched.
#[cfg(windows)]
#[test]
fn a_linked_folder_is_refused_and_its_target_kept() {
    let setup = Setup::ready_to_launch("remove-link");
    let layout = setup.layout();
    let outside = setup.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.bin"), b"not nosblox's").unwrap();
    let saves = layout.saves_dir();
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(saves.to_string_lossy().replace('/', "\\"))
        .arg(outside.to_string_lossy().replace('/', "\\"))
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "Fixture junction creation failed");
    let error = remove::remove(&setup.package, &setup.data, true).unwrap_err();
    assert_eq!(error.code, "PATH_ESCAPE", "{error}");
    assert_eq!(
        fs::read(outside.join("keep.bin")).unwrap(),
        b"not nosblox's"
    );
    assert!(layout.assets_dir().exists());
    fs::remove_dir(&saves).unwrap();
}
