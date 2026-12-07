//! Stable launch paths (proposed ports-m4.md amendment, 2026-11-30): sessions run
//! the approved outputs from one rev-independent folder, `ports/<package>/active/`,
//! so one firewall rule covers every later rev. Fixture executables only.
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        active, remove,
        session::{self, LaunchReport, Phase, SessionPlan, SessionRequest, SessionState, Timeouts},
    },
    util,
};
use port_fixture::{OUTPUTS, Setup, wait_until};
use std::{fs, path::Path, time::Duration};

const REV2: &str = "0123456789abcdef0123456789abcdef01234567";

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn plan(setup: &Setup) -> Result<SessionPlan> {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Play,
        quick(),
    )
}

/// The host runs in a thread here; `before_host` runs after `start` filled the
/// launch folder and wrote the plan, just before the host starts.
fn start_with(
    setup: &Setup,
    plan: &SessionPlan,
    before_host: impl FnOnce() + Send + 'static,
) -> Result<LaunchReport> {
    let data = setup.data.clone();
    session::start(plan, &setup.data, move |dir| {
        before_host();
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }))
    })
}

fn start(setup: &Setup, plan: &SessionPlan) -> Result<LaunchReport> {
    start_with(setup, plan, || {})
}

fn final_state(plan: &SessionPlan) -> SessionState {
    let mut state = None;
    wait_until("terminal session state", 30_000, || {
        state = session::read_state(&plan.session_dir).ok().flatten();
        state
            .as_ref()
            .is_some_and(|state| matches!(state.phase, Phase::Finished | Phase::Failed))
    });
    state.unwrap()
}

fn stop(setup: &Setup, plan: &SessionPlan) {
    assert!(session::stop(&setup.package, &setup.data).unwrap().stopped);
    final_state(plan);
}

fn active_dir(setup: &Setup) -> std::path::PathBuf {
    setup.layout().port_dir().join("active")
}

fn every_exe(plan: &SessionPlan) -> Vec<&Path> {
    [&plan.verify, &plan.server]
        .into_iter()
        .chain(&plan.probe)
        .chain(&plan.clients)
        .map(|spec| spec.exe.as_path())
        .collect()
}

/// A build of another rev: outputs with other bytes and a matching record, not
/// approved yet.
fn build_rev(setup: &mut Setup, rev: &str, extra: &[u8]) -> Vec<u8> {
    setup.package.port.as_mut().unwrap().runtime.rev = rev.to_owned();
    setup.build();
    let mut bytes = port_fixture::fixture_bytes().to_vec();
    bytes.extend_from_slice(extra);
    let dir = setup.runtime_dir();
    let mut outputs = vec![];
    for name in OUTPUTS {
        fs::write(dir.join(name), &bytes).unwrap();
        port_fixture::executable(&dir.join(name));
        outputs.push(
            serde_json::json!({"path": name, "size": bytes.len(), "sha256": util::sha256(&bytes)}),
        );
    }
    let record = serde_json::json!({"schema": "nosblox-port-runtime/v1", "package": "bo2rust", "rev": rev, "outputs": outputs});
    fs::write(
        dir.join("runtime.json"),
        serde_json::to_vec_pretty(&record).unwrap(),
    )
    .unwrap();
    bytes
}

/// `prepare` of another rev: built and approved.
fn repin(setup: &mut Setup, rev: &str, extra: &[u8]) -> Vec<u8> {
    let bytes = build_rev(setup, rev, extra);
    setup.approve();
    bytes
}

#[test]
fn a_session_runs_every_role_from_the_active_folder() {
    let setup = Setup::ready_to_launch("active-launch");
    let plan = plan(&setup).unwrap();
    let root = active::root_of(&plan.runtime_dir).unwrap();
    assert_eq!(
        root.canonicalize().ok(),
        None,
        "planning writes nothing; the folder appears at start"
    );
    for exe in every_exe(&plan) {
        assert!(exe.starts_with(&root), "{}", exe.display());
        assert!(!exe.starts_with(&plan.runtime_dir), "{}", exe.display());
    }
    assert_eq!(
        plan.server.exe,
        root.join(OUTPUTS[0].replace('/', std::path::MAIN_SEPARATOR_STR))
    );
    start(&setup, &plan).unwrap();
    // The server reports the image it runs from.
    let ran = fs::read_to_string(plan.session_dir.join("server-exe.txt")).unwrap();
    assert_eq!(
        Path::new(&ran).canonicalize().unwrap(),
        plan.server.exe.canonicalize().unwrap()
    );
    let manifest = active::read_manifest(&setup.layout()).unwrap().unwrap();
    assert_eq!(manifest.rev, setup.rev());
    let approved = util::sha256(port_fixture::fixture_bytes());
    for name in OUTPUTS {
        assert_eq!(
            util::sha256_file(&active_dir(&setup).join(name)).unwrap(),
            approved
        );
    }
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert_eq!(status.active.rev.as_deref(), Some(setup.rev().as_str()));
    assert!(status.active.current);
    assert_eq!(
        status.active.dir.canonicalize().unwrap(),
        active_dir(&setup).canonicalize().unwrap()
    );
    assert_eq!(
        status.active.files[0], plan.server.exe,
        "the exact launch path"
    );
    stop(&setup, &plan);
}

#[test]
fn a_repin_keeps_the_same_launch_path_and_updates_its_bytes() {
    let mut setup = Setup::ready_to_launch("active-repin");
    let first = plan(&setup).unwrap();
    start(&setup, &first).unwrap();
    stop(&setup, &first);
    let first_server = first.server.exe.canonicalize().unwrap();

    let bytes = repin(&mut setup, REV2, b"rev two");
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert_eq!(status.active.rev.as_deref(), Some(first.rev.as_str()));
    assert!(!status.active.current, "the folder still holds the old rev");
    let second = plan(&setup).unwrap();
    assert_ne!(second.rev, first.rev);
    assert_ne!(second.runtime_dir, first.runtime_dir);
    assert_eq!(every_exe(&second), every_exe(&first), "same absolute paths");

    let report = active::activate(&setup.package, &setup.data).unwrap();
    // macOS also copies the client into its app bundle.
    let launch_files = OUTPUTS.len() + usize::from(active::APP_BUNDLES);
    assert_eq!(report.copied.len(), launch_files);
    assert_eq!(report.rev, REV2);
    assert_eq!(second.server.exe.canonicalize().unwrap(), first_server);
    for name in OUTPUTS {
        assert_eq!(fs::read(active_dir(&setup).join(name)).unwrap(), bytes);
    }
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert_eq!(status.active.rev.as_deref(), Some(REV2));
    assert!(status.active.current);
    // A second sync finds every file in place.
    let again = active::activate(&setup.package, &setup.data).unwrap();
    assert!(again.copied.is_empty() && again.kept.len() == launch_files);
}

#[test]
fn a_tampered_active_file_is_replaced_before_the_next_launch() {
    let setup = Setup::ready_to_launch("active-tamper");
    let first = plan(&setup).unwrap();
    start(&setup, &first).unwrap();
    stop(&setup, &first);
    let client = active_dir(&setup).join(OUTPUTS[1]);
    let mut bytes = fs::read(&client).unwrap();
    bytes.push(7);
    fs::write(&client, &bytes).unwrap();
    // A stray temporary file of an interrupted sync goes too.
    let stray = client.with_file_name(".nosblox-stray.tmp");
    fs::write(&stray, b"partial").unwrap();

    let second = plan(&setup).unwrap();
    start(&setup, &second).unwrap();
    assert_eq!(
        util::sha256_file(&client).unwrap(),
        util::sha256(port_fixture::fixture_bytes())
    );
    assert!(!stray.exists());
    stop(&setup, &second);
}

#[test]
fn an_active_file_changed_after_the_sync_is_refused_by_the_host() {
    let setup = Setup::ready_to_launch("active-late");
    let plan = plan(&setup).unwrap();
    let client = active_dir(&setup).join(OUTPUTS[1]);
    let error = start_with(&setup, &plan, move || {
        let mut bytes = fs::read(&client).unwrap();
        bytes.push(1);
        fs::write(&client, bytes).unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code, "RUNTIME_CHANGED");
    let state = final_state(&plan);
    assert!(state.processes.is_empty(), "nothing started");
}

#[test]
fn bytes_that_are_not_the_approved_hash_are_never_copied_or_launched() {
    let setup = Setup::ready_to_launch("active-mismatch");
    let plan = plan(&setup).unwrap();
    // The build output changed after planning; its record and approval did not.
    let output = setup.runtime_dir().join(OUTPUTS[1]);
    let mut bytes = fs::read(&output).unwrap();
    bytes.push(2);
    fs::write(&output, &bytes).unwrap();
    let error = start(&setup, &plan).unwrap_err();
    assert_eq!(error.code, "RUNTIME_CHANGED");
    assert!(
        error.message.contains("not the approved build"),
        "{}",
        error.message
    );
    assert!(final_state(&plan).processes.is_empty());
    let copied = active_dir(&setup).join(OUTPUTS[1]);
    assert!(!copied.exists() || fs::read(&copied).unwrap() != bytes);
    assert!(
        active::read_manifest(&setup.layout()).unwrap().is_none(),
        "a half-updated folder names no rev"
    );

    // Outputs whose approvals do not match are refused before anything is copied.
    let port = setup.package.port.as_ref().unwrap();
    let record = session::read_runtime(&setup.layout(), port).unwrap();
    let mut artifacts: Vec<_> = record
        .outputs
        .iter()
        .map(|output| session::output_artifact(port, output))
        .collect();
    artifacts[0].sha256 = "f".repeat(64);
    let refused = active::sync(
        &setup.layout(),
        &record.rev,
        &setup.runtime_dir(),
        &record.outputs,
        &artifacts,
        active::client_bundle("bo2rust", port).as_ref(),
    )
    .unwrap_err();
    assert_eq!(refused.code, "ACTIVE_INVALID");
}

#[test]
fn an_unapproved_or_revoked_hash_is_never_activated() {
    let mut setup = Setup::ready_to_launch("active-approval");
    let first = plan(&setup).unwrap();
    start(&setup, &first).unwrap();
    stop(&setup, &first);
    let before = fs::read(active_dir(&setup).join(OUTPUTS[0])).unwrap();

    // A new build whose hashes nobody approved.
    let bytes = build_rev(&mut setup, REV2, b"unapproved");
    assert_eq!(
        active::activate(&setup.package, &setup.data)
            .unwrap_err()
            .code,
        "NATIVE_APPROVAL_REQUIRED"
    );
    assert_eq!(
        fs::read(active_dir(&setup).join(OUTPUTS[0])).unwrap(),
        before
    );
    // Revocation wins over approval.
    setup.approve();
    let blocklist = serde_json::json!({"schema_version": 1, "revoked": [{"sha256": util::sha256(&bytes), "reason": "fixture revocation"}]});
    fs::write(
        setup.data.join("blocklist.json"),
        serde_json::to_vec(&blocklist).unwrap(),
    )
    .unwrap();
    assert_eq!(
        active::activate(&setup.package, &setup.data)
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    assert_eq!(
        fs::read(active_dir(&setup).join(OUTPUTS[0])).unwrap(),
        before
    );
}

#[test]
fn an_update_is_refused_while_a_session_runs() {
    let mut setup = Setup::ready_to_launch("active-running");
    let plan = plan(&setup).unwrap();
    start(&setup, &plan).unwrap();
    let before = fs::read(active_dir(&setup).join(OUTPUTS[0])).unwrap();
    repin(&mut setup, REV2, b"while running");
    let error = active::activate(&setup.package, &setup.data).unwrap_err();
    assert_eq!(error.code, "SESSION_RUNNING");
    assert_eq!(
        fs::read(active_dir(&setup).join(OUTPUTS[0])).unwrap(),
        before
    );
    assert_eq!(
        active::read_manifest(&setup.layout()).unwrap().unwrap().rev,
        plan.rev
    );
    stop(&setup, &plan);
}

#[test]
fn removal_deletes_the_active_folder() {
    let setup = Setup::ready_to_launch("active-remove");
    let plan = plan(&setup).unwrap();
    start(&setup, &plan).unwrap();
    stop(&setup, &plan);
    let removal = remove::plan(&setup.package, &setup.data, false).unwrap();
    assert!(removal.remove.iter().any(|target| target.name == "active"
        && target.path == active_dir(&setup)
        // active.json, plus the app bundle's executable and Info.plist on macOS.
        && target.files == OUTPUTS.len() as u64 + 1 + 2 * u64::from(active::APP_BUNDLES)));
    remove::remove(&setup.package, &setup.data, false).unwrap();
    assert!(!active_dir(&setup).exists());
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(status.active.rev.is_none() && !status.active.current);
}

/// A plan written before the launch folder existed (every role under
/// `runtime/<rev>`) is never started again: every new session runs from the launch
/// folder, the one path a firewall rule names (P4.3).
#[test]
fn a_plan_from_before_the_launch_folder_is_refused() {
    let setup = Setup::ready_to_launch("active-legacy");
    let mut plan = plan(&setup).unwrap();
    let active_root = active::root_of(&plan.runtime_dir).unwrap();
    let runtime = plan.runtime_dir.clone();
    let legacy = |exe: &mut std::path::PathBuf| {
        *exe = runtime.join(exe.strip_prefix(&active_root).unwrap());
    };
    legacy(&mut plan.verify.exe);
    legacy(&mut plan.server.exe);
    for client in &mut plan.clients {
        legacy(&mut client.exe);
    }
    let mut spawned = false;
    let error = session::start(&plan, &setup.data, |_| {
        spawned = true;
        Err(nosblox_core::Error::new("TEST", "the host must not start"))
    })
    .unwrap_err();
    assert_eq!(error.code, "SESSION_RECORD", "{}", error.message);
    assert!(!spawned && !active_dir(&setup).exists());
    let status = session::port_status(&setup.package, &setup.data, Some(&setup.game)).unwrap();
    assert!(!status.session.running);
}

/// The app bundle the macOS client window runs from (ports-m4.md P4.3). `sync`
/// takes the bundle explicitly, so this runs on every OS.
#[test]
fn the_client_app_bundle_is_a_verified_copy_written_once() {
    let setup = Setup::ready_to_launch("active-bundle");
    let layout = setup.layout();
    let port = setup.package.port.as_ref().unwrap();
    let record = session::read_runtime(&layout, port).unwrap();
    let artifacts: Vec<_> = record
        .outputs
        .iter()
        .map(|output| session::output_artifact(port, output))
        .collect();
    let bundle = active::bundle_for("bo2rust", port, true).unwrap();
    assert_eq!(bundle.output, OUTPUTS[1]);
    assert_eq!(bundle.identifier, "dev.nosblox.port.bo2rust");
    let file = OUTPUTS[1].rsplit('/').next().unwrap();
    assert_eq!(
        bundle.executable,
        format!("BO2Rust.app/Contents/MacOS/{file}")
    );
    let sync = || {
        active::sync(
            &layout,
            &record.rev,
            &setup.runtime_dir(),
            &record.outputs,
            &artifacts,
            Some(&bundle),
        )
    };
    let exe = active_dir(&setup).join(&bundle.executable);
    let plist = active_dir(&setup).join(&bundle.info_plist);

    let first = sync().unwrap();
    assert_eq!(first.copied.len(), OUTPUTS.len() + 1);
    assert!(first.copied.contains(&bundle.executable));
    assert_eq!(first.app_bundle.as_ref(), Some(&bundle));
    let approved = util::sha256(port_fixture::fixture_bytes());
    assert_eq!(util::sha256_file(&exe).unwrap(), approved);
    for name in OUTPUTS {
        // The other outputs, and the client itself, stay at their output paths.
        assert_eq!(
            util::sha256_file(&active_dir(&setup).join(name)).unwrap(),
            approved
        );
    }
    let text = fs::read_to_string(&plist).unwrap();
    assert_eq!(text, bundle.plist());
    for needle in [
        "<key>CFBundleIdentifier</key>
	<string>dev.nosblox.port.bo2rust</string>",
        &format!(
            "<key>CFBundleExecutable</key>
	<string>{file}</string>"
        ),
        "<key>CFBundlePackageType</key>
	<string>APPL</string>",
        "<key>NSHighResolutionCapable</key>
	<true/>",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
    assert!(!text.contains("LSUIElement") && !text.contains("LSBackgroundOnly"));
    let status = active::status(&layout, &record.rev, Some(&record.outputs), Some(&bundle));
    assert!(status.current);
    assert_eq!(
        status.app.as_ref().map(|app| app.ends_with(file)),
        Some(true)
    );

    // Idempotent: nothing is written when the bundle already matches.
    let stamp = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    let (exe_before, plist_before) = (stamp(&exe), stamp(&plist));
    let manifest_before = stamp(&active_dir(&setup).join(active::MANIFEST_FILE));
    let again = sync().unwrap();
    assert!(again.copied.is_empty());
    assert_eq!(again.kept.len(), OUTPUTS.len() + 1);
    assert_eq!(stamp(&exe), exe_before);
    assert_eq!(stamp(&plist), plist_before);
    assert_eq!(
        stamp(&active_dir(&setup).join(active::MANIFEST_FILE)),
        manifest_before
    );

    // A wrong executable or Info.plist is replaced; the rest is kept.
    fs::write(&exe, b"tampered").unwrap();
    fs::write(&plist, "<plist/>").unwrap();
    let fixed = sync().unwrap();
    assert_eq!(fixed.copied, vec![bundle.executable.clone()]);
    assert_eq!(util::sha256_file(&exe).unwrap(), approved);
    assert_eq!(fs::read_to_string(&plist).unwrap(), bundle.plist());
    assert!(active::read_manifest(&layout).unwrap().is_some());
    active::check_plist(&plist, &bundle).unwrap();
    fs::write(&plist, "<plist/>").unwrap();
    assert_eq!(
        active::check_plist(&plist, &bundle).unwrap_err().code,
        "RUNTIME_CHANGED"
    );
    assert!(!active::status(&layout, &record.rev, Some(&record.outputs), Some(&bundle)).current);

    // A bundle for an output that is not recorded is refused before any write.
    let stray = active::AppBundle::new("bo2rust", "release/not-an-output").unwrap();
    let error = active::sync(
        &layout,
        &record.rev,
        &setup.runtime_dir(),
        &record.outputs,
        &artifacts,
        Some(&stray),
    )
    .unwrap_err();
    assert_eq!(error.code, "ACTIVE_INVALID");
    assert!(
        !active_dir(&setup)
            .join("BO2Rust.app/Contents/MacOS/not-an-output")
            .exists()
    );
    // `remove` counts and deletes the bundle with the rest of the launch folder:
    // the outputs, active.json, the bundle's executable and Info.plist.
    let removal = remove::plan(&setup.package, &setup.data, false).unwrap();
    assert!(
        removal
            .remove
            .iter()
            .any(|target| target.name == "active" && target.files == OUTPUTS.len() as u64 + 3)
    );
    remove::remove(&setup.package, &setup.data, false).unwrap();
    assert!(!active_dir(&setup).exists());
}

/// Elsewhere than macOS nothing changes: no bundle, the client runs from its output.
#[cfg(not(target_os = "macos"))]
#[test]
fn no_app_bundle_outside_macos() {
    let setup = Setup::ready_to_launch("active-no-bundle");
    let port = setup.package.port.as_ref().unwrap();
    assert!(active::client_bundle("bo2rust", port).is_none());
    let plan = plan(&setup).unwrap();
    let root = active::root_of(&plan.runtime_dir).unwrap();
    for client in &plan.clients {
        assert_eq!(
            client.exe,
            root.join(OUTPUTS[1].replace('/', std::path::MAIN_SEPARATOR_STR))
        );
    }
    start(&setup, &plan).unwrap();
    stop(&setup, &plan);
    assert!(!active_dir(&setup).join("BO2Rust.app").exists());
}

/// macOS: every window runs from the bundle; the other roles do not.
#[cfg(target_os = "macos")]
#[test]
fn the_macos_windows_run_from_the_app_bundle() {
    let setup = Setup::ready_to_launch("active-mac-bundle");
    let plan = plan(&setup).unwrap();
    let root = active::root_of(&plan.runtime_dir).unwrap();
    let bundle = active::client_bundle("bo2rust", setup.package.port.as_ref().unwrap()).unwrap();
    for client in &plan.clients {
        assert_eq!(client.exe, root.join(&bundle.executable));
    }
    assert_eq!(plan.server.exe, root.join(OUTPUTS[0]));
    start(&setup, &plan).unwrap();
    assert_eq!(
        fs::read_to_string(root.join(&bundle.info_plist)).unwrap(),
        bundle.plist()
    );
    stop(&setup, &plan);
}
