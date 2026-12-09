//! Pinned releases under the ports supervisor (ports-m4.md amendment HX11):
//! admission, obtaining through the cache, guarded atomic unpacking, approval,
//! drift, the player-file placeholder, launch, status, stop and removal. Synthetic
//! archives and a program compiled at test time only; nothing is downloaded.
mod release_fixture;

#[cfg(windows)]
use nosblox_core::ports::{release::SessionState, session::Phase};
use nosblox_core::{
    Result,
    catalog::{Package, Registry},
    ports::release::{self, PlayOptions, Stage},
    trust::TrustStore,
    util,
};
use release_fixture::{DLL, EXE, Fixture, README, program, release_zip, zip, zip_with};
#[cfg(windows)]
use release_fixture::{files_holding, wait_until};
use serde_json::{Value, json};
#[cfg(windows)]
use std::path::Path;
use std::{fs, io::Cursor, time::Duration};

fn code<T: std::fmt::Debug>(result: Result<T>) -> &'static str {
    result.unwrap_err().code
}

fn quick() -> PlayOptions {
    PlayOptions {
        stop_grace: Duration::from_secs(2),
    }
}

/// The host runs in a thread here; the CLI runs it as its own process.
#[cfg(windows)]
fn start(fixture: &Fixture, plan: &release::SessionPlan) -> Result<release::LaunchReport> {
    start_with(fixture, plan, false)
}

#[cfg(windows)]
fn start_with(
    fixture: &Fixture,
    plan: &release::SessionPlan,
    elevated: bool,
) -> Result<release::LaunchReport> {
    let data = fixture.data.clone();
    release::start(plan, &fixture.data, move |dir| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || {
            release::host_session_with(&data, &dir, &move || Ok(elevated))
        });
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }))
    })
}

#[cfg(windows)]
fn final_state(fixture: &Fixture, package: &Package, id: &str) -> SessionState {
    let dir = fixture.layout(package).sessions_dir().join(id);
    let mut state = None;
    wait_until("terminal session state", 30_000, || {
        state = release::read_state(&dir).ok().flatten();
        state.as_ref().is_some_and(SessionState::terminal)
    });
    state.unwrap()
}

/// Set up and approved: the state Play needs.
fn approved(name: &str, args: &[&str]) -> (Fixture, Package) {
    let fixture = Fixture::new(name);
    let archive = release_zip(&[]);
    let package = fixture.package("fixture-release", &archive, args);
    fixture.cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
    let digest = release::plan(&package, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    release::approve(&package, &fixture.data, &digest, true).unwrap();
    (fixture, package)
}

#[test]
fn full_journey_plan_setup_approve_play_status_stop_remove() {
    let fixture = Fixture::new("journey");
    let archive = release_zip(&[]);
    let package = fixture.package("fixture-release", &archive, &["--level", "one", "--name=x"]);
    let sha = util::sha256(&archive);

    // Plan before anything is obtained: nothing written, approvals not known.
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.stage, Stage::Obtain);
    assert!(!plan.approvals_known && plan.digest.is_none());
    assert_eq!(plan.obtain.len(), 1);
    assert_eq!(plan.obtain[0].size, archive.len() as u64);
    assert_eq!(plan.obtain[0].sha256, sha);
    assert_eq!(plan.obtain[0].acquisition, "manual");
    assert!(
        plan.obtain[0]
            .steps
            .as_deref()
            .unwrap()
            .contains("Downloads")
    );
    assert!(!fixture.data.join("cache").exists());
    assert!(!fixture.data.join("ports").exists());

    // Manual acquisition from Downloads: a renamed copy with the pinned bytes.
    fixture.download("other-name (1).zip", &archive);
    fixture.download("unrelated.zip", &release_zip(&[("x.txt", b"x")]));
    let obtained = release::import_files(
        &package,
        &fixture.data,
        &[],
        std::slice::from_ref(&fixture.downloads),
    )
    .unwrap();
    assert_eq!(obtained.len(), 1);
    assert!(fixture.data.join("cache").join(&sha).is_file());

    // Cached: the approval set is known from the archive in memory.
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.stage, Stage::Setup);
    assert!(plan.approvals_known);
    let names: Vec<_> = plan.approvals.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, [format!("win/{EXE}"), format!("win/{DLL}")]);
    assert_eq!(
        plan.approvals[0].reasons,
        if cfg!(windows) {
            vec!["run-target", "native-code", "native-name"]
        } else {
            vec!["run-target", "native-code"]
        }
    );
    assert_eq!(
        plan.approvals[0].format,
        if cfg!(windows) { "pe" } else { "macho" }
    );
    assert_eq!(plan.approvals[1].reasons, ["native-name"]);
    assert!(plan.approvals.iter().all(|a| !a.approved));
    let digest = plan.digest.clone().unwrap();
    assert!(!fixture.data.join("ports").exists(), "plan writes nothing");

    let report = release::setup(&package, &fixture.data).unwrap();
    assert_eq!(report.unpacked.len(), 1);
    assert!(!report.unpacked[0].reused);
    assert_eq!(report.unpacked[0].files, 4);
    let unpacked = fixture.unpacked(&package);
    assert_eq!(fs::read(unpacked.join(EXE)).unwrap(), program());
    assert_eq!(
        fs::read(unpacked.join(README)).unwrap(),
        b"synthetic readme"
    );
    let record = release::read_record(
        &fixture.layout(&package),
        &package.release.as_ref().unwrap().artifacts[0],
    )
    .unwrap()
    .unwrap();
    assert_eq!(record.files.len(), 4);
    let exe = record.files.iter().find(|f| f.path == EXE).unwrap();
    assert_eq!(exe.sha256, util::sha256(program()));
    assert_eq!(exe.size, program().len() as u64);
    // Capability reports are stored for the files to approve.
    assert!(
        fixture
            .data
            .join("reports")
            .join(format!("{}.json", exe.sha256))
            .is_file()
    );

    // The digest is the same before and after unpacking.
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.stage, Stage::Approve);
    assert_eq!(plan.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(plan.run.working_dir, unpacked);
    assert_eq!(plan.run.args, ["--level", "one", "--name=x"]);

    // Missing approval refuses Play.
    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "NATIVE_APPROVAL_REQUIRED"
    );
    // A wrong digest approves nothing; unconfirmed approval approves nothing.
    assert_eq!(
        code(release::approve(
            &package,
            &fixture.data,
            &"0".repeat(64),
            true
        )),
        "PLAN_CHANGED"
    );
    assert_eq!(
        code(release::approve(&package, &fixture.data, &digest, false)),
        "APPROVAL_REQUIRED"
    );
    let approved = release::approve(&package, &fixture.data, &digest, true).unwrap();
    assert_eq!(approved.approved.len(), 2);
    assert_eq!(
        release::plan(&package, &fixture.data).unwrap().stage,
        Stage::Ready
    );

    // Mac setup and approval work, but pinned-release Play is not built yet.
    #[cfg(not(windows))]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "UNSUPPORTED_PLATFORM"
    );

    // A second setup keeps the unchanged folder.
    let again = release::setup(&package, &fixture.data).unwrap();
    assert!(again.unpacked[0].reused);

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    let logs = {
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        assert_eq!(session.args, ["--level", "one", "--name=x"]);
        let report = start(&fixture, &session).unwrap();
        assert!(report.pid > 0);
        let run = unpacked.join("fixture-run.txt");
        wait_until("the program's run file", 20_000, || run.is_file());
        let lines: Vec<String> = fs::read_to_string(&run)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            fs::canonicalize(&lines[0]).unwrap(),
            unpacked.canonicalize().unwrap(),
            "working directory is the unpacked folder"
        );
        assert_eq!(&lines[1..], ["--level", "one", "--name=x"]);
        let allowed = nosblox_core::supervisor::GAME_ENVIRONMENT_ALLOWLIST;
        wait_until("the program's env file", 20_000, || {
            unpacked.join("fixture-env.txt").is_file()
        });
        for name in fs::read_to_string(unpacked.join("fixture-env.txt"))
            .unwrap()
            .lines()
        {
            assert!(
                allowed.iter().any(|a| a.eq_ignore_ascii_case(name)),
                "{name} is outside the allowlist"
            );
        }
        let status = release::status(&package, &fixture.data).unwrap();
        assert!(status.session.running);
        assert_eq!(status.stage, Stage::Running);
        assert_eq!(status.session.pid, Some(report.pid));
        // Setup and removal are refused while it runs.
        assert_eq!(
            code(release::setup(&package, &fixture.data)),
            "SESSION_RUNNING"
        );
        assert_eq!(
            code(release::remove(&package, &fixture.data)),
            "SESSION_RUNNING"
        );
        // A second Play is refused while one runs.
        let second = release::plan_play(&package, &fixture.data, quick()).unwrap();
        assert_eq!(code(start(&fixture, &second)), "SESSION_RUNNING");

        let stopped = release::stop(&package, &fixture.data).unwrap();
        assert!(stopped.stopped);
        let state = final_state(&fixture, &package, &report.session_id);
        assert_eq!(state.phase, Phase::Finished);
        assert!(state.stop_requested);
        let status = release::status(&package, &fixture.data).unwrap();
        assert!(!status.session.running);
        assert_eq!(status.stage, Stage::Ready);
        assert_eq!(
            code(release::stop(&package, &fixture.data)),
            "SESSION_NOT_RUNNING"
        );
        let logs = fixture
            .layout(&package)
            .sessions_dir()
            .join(&report.session_id)
            .join("logs");
        assert!(logs.join("program.stdout.log").is_file());

        logs
    };
    // Removal: only nosblox's release folder; the cache, logs and approvals stay.
    let removal = release::removal_plan(&package, &fixture.data).unwrap();
    let _target = removal.remove.unwrap();
    // The program's unrecorded file exists only after Windows Play.
    #[cfg(windows)]
    assert!(
        _target
            .unrecorded
            .iter()
            .any(|p| p.ends_with("fixture-run.txt"))
    );
    let player_file = fixture.root.join("player-file.bin");
    fs::write(&player_file, b"mine").unwrap();
    release::remove(&package, &fixture.data).unwrap();
    assert!(!fixture.layout(&package).release_dir().exists());
    assert!(fixture.data.join("cache").join(&sha).is_file());
    // Session logs are produced by the Windows-only release host.
    #[cfg(windows)]
    assert!(logs.join("program.stdout.log").is_file());
    assert!(fixture.data.join("approvals").is_dir());
    assert_eq!(fs::read(&player_file).unwrap(), b"mine");
    assert_eq!(
        release::plan(&package, &fixture.data).unwrap().stage,
        Stage::Setup
    );
    // Set up again from the cache: the same hashes need no new approval.
    release::setup(&package, &fixture.data).unwrap();
    assert_eq!(
        release::plan(&package, &fixture.data).unwrap().stage,
        Stage::Ready
    );
}

#[test]
fn a_seven_zip_release_unpacks_and_runs_the_same_way() {
    let fixture = Fixture::new("sevenz");
    let mut writer = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in [(EXE, program()), (README, b"synthetic readme".as_slice())] {
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file(name),
                Some(Cursor::new(bytes)),
            )
            .unwrap();
    }
    let archive = writer.finish().unwrap().into_inner();
    let package = fixture.write_manifest(&fixture.manifest_value(
        "fixture-seven",
        &archive,
        "7z",
        &["--exit"],
    ));
    fixture.cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.approvals.len(), 1);
    release::approve(
        &package,
        &fixture.data,
        plan.digest.as_deref().unwrap(),
        true,
    )
    .unwrap();
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        let report = start(&fixture, &session).unwrap();
        let state = final_state(&fixture, &package, &report.session_id);
        assert_eq!(state.exit_code, Some(7));
        assert_eq!(state.phase, Phase::Finished);
    }
}

fn with_game(fixture: &Fixture, id: &str, game: &str, role: &str) -> Package {
    let archive = release_zip(&[]);
    let mut value = fixture.manifest_value(id, &archive, "zip", &[]);
    value["requires"]["games"] = json!([{"game_id": game, "versions": ["any"], "role": role}]);
    let package = fixture.write_manifest(&value);
    fixture.download("fixture-win.zip", &archive);
    package
}

#[test]
fn a_policy_listed_or_unknown_game_is_refused_before_anything_happens() {
    let fixture = Fixture::new("policy");
    for game in [
        "rainbow-six-siege",
        "deadlock",
        "helldivers-2",
        "black-ops-2",
    ] {
        for role in ["host", "content-source", "companion"] {
            let package = with_game(&fixture, "fixture-policy", game, role);
            assert_eq!(
                code(release::plan(&package, &fixture.data)),
                "POLICY_REFUSED",
                "{game} {role}"
            );
            assert_eq!(
                code(release::import_files(
                    &package,
                    &fixture.data,
                    &[],
                    std::slice::from_ref(&fixture.downloads)
                )),
                "POLICY_REFUSED"
            );
            assert_eq!(
                code(release::setup(&package, &fixture.data)),
                "POLICY_REFUSED"
            );
            assert_eq!(
                code(release::plan_play(&package, &fixture.data, quick())),
                "POLICY_REFUSED"
            );
        }
    }
    let unknown = with_game(&fixture, "fixture-policy", "not-a-registered-game", "host");
    assert_eq!(code(release::plan(&unknown, &fixture.data)), "UNKNOWN_GAME");
    // Nothing was cached, unpacked or recorded.
    assert!(!fixture.data.join("cache").exists());
    assert!(!fixture.data.join("ports").exists());
    // Negative control: a registered game without the policy flag is admitted.
    let allowed = with_game(&fixture, "fixture-policy", "skyrim-se", "content-source");
    release::plan(&allowed, &fixture.data).unwrap();
    release::import_files(
        &allowed,
        &fixture.data,
        &[],
        std::slice::from_ref(&fixture.downloads),
    )
    .unwrap();
    release::setup(&allowed, &fixture.data).unwrap();
}

#[test]
fn local_dev_ports_refuse_policy_listed_games_except_a_read_only_content_source() {
    let registry = Registry::bundled().unwrap();
    let bo2rust: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    // As shipped: Black Ops 2 is a registered read-only content source.
    release::admit_port_games(&Package::from_value(bo2rust.clone()).unwrap(), &registry).unwrap();
    let mut hosted = bo2rust.clone();
    hosted["requires"]["games"] =
        json!([{"game_id": "rainbow-six-siege", "versions": ["any"], "role": "host"}]);
    assert_eq!(
        release::admit_port_games(&Package::from_value(hosted).unwrap(), &registry)
            .unwrap_err()
            .code,
        "POLICY_REFUSED"
    );
    let mut wrong_role = bo2rust;
    wrong_role["port"]["content_modes"][0]["requires"][0]["role"] = "host".into();
    assert_eq!(
        release::admit_port_games(&Package::from_value(wrong_role).unwrap(), &registry)
            .unwrap_err()
            .code,
        "POLICY_REFUSED"
    );
}

#[test]
fn only_the_pinned_bytes_are_obtained_and_unpacked() {
    let fixture = Fixture::new("pins");
    let archive = release_zip(&[]);
    let package = fixture.package("fixture-release", &archive, &[]);
    // Same size, other bytes; other size: never imported.
    let mut flipped = archive.clone();
    let last = flipped.len() - 30;
    flipped[last] ^= 0xff;
    fixture.download("fixture-win.zip", &flipped);
    fixture.download("short.zip", &archive[..archive.len() - 1]);
    let explicit = fixture.download("explicit.zip", &flipped);
    let obtained = release::import_files(
        &package,
        &fixture.data,
        &[explicit],
        std::slice::from_ref(&fixture.downloads),
    )
    .unwrap();
    assert!(obtained.is_empty());
    assert_eq!(
        release::plan(&package, &fixture.data).unwrap().stage,
        Stage::Obtain
    );
    assert_eq!(
        code(release::setup(&package, &fixture.data)),
        "ARTIFACT_MISSING"
    );
    // A cache entry with the pinned size but other bytes is never unpacked.
    fixture.plant_cache(&package, &flipped);
    assert_eq!(
        code(release::setup(&package, &fixture.data)),
        "CACHE_CORRUPT"
    );
    assert!(!fixture.unpacked(&package).exists());
    // A cache entry of another size.
    fixture.plant_cache(&package, &archive[..10]);
    assert_eq!(
        code(release::setup(&package, &fixture.data)),
        "CACHE_CORRUPT"
    );
    // Negative control: the pinned bytes.
    fixture.plant_cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
    assert!(fixture.unpacked(&package).join(EXE).is_file());
}

#[test]
fn a_pin_larger_than_the_cache_bound_is_refused_at_plan() {
    let fixture = Fixture::new("large");
    let archive = release_zip(&[]);
    let mut value = fixture.manifest_value("fixture-large", &archive, "zip", &[]);
    value["release"]["artifacts"][0]["size"] = json!(nosblox_core::cache::MAX_ARTIFACT_BYTES + 1);
    let package = fixture.write_manifest(&value);
    assert_eq!(
        code(release::plan(&package, &fixture.data)),
        "RELEASE_TOO_LARGE"
    );
}

fn hostile(name: &str, archive: Vec<u8>) -> &'static str {
    let fixture = Fixture::new(name);
    let package = fixture.package("fixture-hostile", &archive, &[]);
    fixture.cache(&package, &archive);
    let error = release::setup(&package, &fixture.data).unwrap_err();
    // Nothing is trusted and nothing was written outside the release folder.
    assert!(!fixture.unpacked(&package).exists(), "{name}");
    assert!(
        release::read_record(
            &fixture.layout(&package),
            &package.release.as_ref().unwrap().artifacts[0]
        )
        .unwrap()
        .is_none()
    );
    assert!(!fixture.root.join("evil.txt").exists());
    assert!(!fixture.data.join("evil.txt").exists());
    error.code
}

#[test]
fn hostile_archives_are_refused_and_leave_nothing_trusted() {
    let exe = program();
    assert_eq!(
        hostile("traversal", zip(&[(EXE, exe), ("../evil.txt", b"x")])),
        "PATH_ESCAPE"
    );
    assert_eq!(
        hostile(
            "deep-traversal",
            zip(&[(EXE, exe), ("bin/../../evil.txt", b"x")])
        ),
        "PATH_ESCAPE"
    );
    assert_eq!(
        hostile("absolute", zip(&[(EXE, exe), ("/evil.txt", b"x")])),
        "PATH_ESCAPE"
    );
    assert_eq!(
        hostile("drive", zip(&[(EXE, exe), ("C:/evil.txt", b"x")])),
        "PATH_ESCAPE"
    );
    assert_eq!(
        hostile("backslash", zip(&[(EXE, exe), ("bin\\evil.txt", b"x")])),
        "PATH_ESCAPE"
    );
    assert_eq!(
        hostile("duplicate", zip(&[(EXE, exe), (EXE, exe)])),
        "ARCHIVE_DUPLICATE"
    );
    assert_eq!(
        hostile(
            "case",
            zip(&[(EXE, exe), ("data/A.txt", b"x"), ("Data/a.txt", b"y")])
        ),
        "ARCHIVE_DUPLICATE"
    );
    assert_eq!(
        hostile(
            "prefix",
            zip(&[(EXE, exe), ("data", b"x"), ("data/a.txt", b"y")])
        ),
        "ARCHIVE_DUPLICATE"
    );
    let link = hostile(
        "link",
        zip_with(&[
            (EXE, exe, release_fixture::FILE_ATTR),
            ("data/link", b"../../evil.txt", release_fixture::LINK_ATTR),
        ]),
    );
    assert_eq!(link, "ARCHIVE_LINK");
    assert_eq!(
        hostile("reserved", zip(&[(EXE, exe), ("data/CON.txt", b"x")])),
        "PATH_ESCAPE"
    );
    // The run target must be in the archive and be a native program by content.
    assert_eq!(
        hostile("no-exe", zip(&[(README, b"x")])),
        "RELEASE_CONTRACT"
    );
    assert_eq!(
        hostile(
            "text-exe",
            zip(&[(EXE, b"echo not a program"), (README, b"x")])
        ),
        "RELEASE_CONTRACT"
    );
    // Negative control: the same shape without the hostile entry unpacks.
    let fixture = Fixture::new("hostile-control");
    let archive = zip(&[(EXE, exe), ("data/a.txt", b"x")]);
    let package = fixture.package("fixture-hostile", &archive, &[]);
    fixture.cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
}

#[test]
fn an_interrupted_unpack_is_never_trusted_and_the_next_setup_converges() {
    for step in ["file-2", "renamed", "recorded"] {
        let fixture = Fixture::new("crash");
        let archive = release_zip(&[]);
        let package = fixture.package("fixture-release", &archive, &[]);
        fixture.cache(&package, &archive);
        let crash = release::setup_with(&package, &fixture.data, &mut |at| {
            if at == step {
                Err(nosblox_core::Error::new("INJECTED", at))
            } else {
                Ok(())
            }
        });
        assert_eq!(code(crash), "INJECTED");
        let plan = release::plan(&package, &fixture.data).unwrap();
        if step == "recorded" {
            // The record was the last write: the folder is complete and trusted.
            assert_eq!(plan.stage, Stage::Approve, "{step}");
        } else {
            assert_eq!(
                plan.stage,
                Stage::Setup,
                "{step}: a half-unpacked folder is not trusted"
            );
            // Play admission belongs to the Windows-only release supervisor.
            #[cfg(windows)]
            assert_eq!(
                code(release::plan_play(&package, &fixture.data, quick())),
                "SETUP_REQUIRED"
            );
            assert_eq!(
                code(release::approve(
                    &package,
                    &fixture.data,
                    plan.digest.as_deref().unwrap(),
                    true
                )),
                "SETUP_REQUIRED"
            );
        }
        let report = release::setup(&package, &fixture.data).unwrap();
        assert!(report.leftovers.is_empty());
        let entries: Vec<String> = fs::read_dir(fixture.layout(&package).release_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            entries.iter().all(|e| !e.starts_with('.')),
            "{step}: {entries:?}"
        );
        assert_eq!(
            fs::read(fixture.unpacked(&package).join(EXE)).unwrap(),
            program()
        );
        assert_eq!(
            release::plan(&package, &fixture.data).unwrap().stage,
            Stage::Approve
        );
    }
}

#[test]
fn selected_release_reads_only_its_original_exact_approval_times() {
    let (fixture, package) = approved("approval-timestamps", &["--exit"]);
    let initial = release::plan(&package, &fixture.data).unwrap();
    assert!(!initial.approvals.is_empty());
    let mut expected = vec![];
    for (index, file) in initial.approvals.iter().enumerate() {
        let path = fixture
            .data
            .join("approvals")
            .join(format!("{}.json", file.sha256));
        let mut record: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let time = 1_790_000_000 + index as u64;
        record["approved_at"] = format!("unix:{time}").into();
        let saved = serde_json::to_vec(&record).unwrap();
        fs::write(&path, &saved).unwrap();
        expected.push((path, saved, time));
    }
    let selected = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(selected.stage, Stage::Ready);
    assert_eq!(selected.digest, initial.digest);
    for (file, (path, saved, time)) in selected.approvals.iter().zip(&expected) {
        assert_eq!(file.approved_at, Some(*time));
        assert_eq!(
            fs::read(path).unwrap(),
            *saved,
            "planning cannot rewrite approval"
        );
    }
    let json = serde_json::to_value(&selected).unwrap();
    assert_eq!(json["approvals"][0]["approvedAt"], expected[0].2);
    let (path, saved, _) = &expected[0];
    let mut wrong: serde_json::Value = serde_json::from_slice(saved).unwrap();
    wrong["artifact"]["size"] = (selected.approvals[0].size + 1).into();
    fs::write(path, serde_json::to_vec(&wrong).unwrap()).unwrap();
    assert_eq!(
        code(release::plan(&package, &fixture.data)),
        "APPROVAL_MISMATCH"
    );
}

#[test]
fn a_new_hash_needs_a_new_approval() {
    let (fixture, package) = approved("new-hash", &["--exit"]);
    assert_eq!(
        release::plan(&package, &fixture.data).unwrap().stage,
        Stage::Ready
    );
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();
    // Version 2: the same program with other bytes appended (still a PE).
    let mut exe = program().to_vec();
    exe.extend_from_slice(b"version two");
    let archive = zip(&[(EXE, &exe), (DLL, b"synthetic library bytes")]);
    let mut value = fixture.manifest_value("fixture-release", &archive, "zip", &["--exit"]);
    value["version"] = "2.0.0".into();
    let v2 = fixture.write_manifest(&value);
    fixture.cache(&v2, &archive);
    release::setup(&v2, &fixture.data).unwrap();
    let plan = release::plan(&v2, &fixture.data).unwrap();
    assert_eq!(plan.stage, Stage::Approve);
    let pending: Vec<_> = plan
        .approvals
        .iter()
        .filter(|a| !a.approved)
        .map(|a| a.name.as_str())
        .collect();
    // The unchanged library keeps its approval; the new program needs one.
    assert_eq!(pending, [format!("win/{EXE}")]);
    assert!(
        plan.approvals
            .iter()
            .all(|file| file.approved == file.approved_at.is_some())
    );

    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&v2, &fixture.data, quick())),
        "NATIVE_APPROVAL_REQUIRED"
    );
}

#[test]
fn the_blocklist_is_checked_at_every_step_and_removal_still_works() {
    let (fixture, package) = approved("blocklist", &["--exit"]);
    let trust = TrustStore::new(&fixture.data).unwrap();
    let dll = util::sha256(b"synthetic library bytes");
    trust.blocklist_add(&dll, "synthetic revocation").unwrap();
    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "REVOKED_HASH"
    );
    assert_eq!(code(release::plan(&package, &fixture.data)), "REVOKED_HASH");
    // Revoked between planning and the host's own check.
    trust.blocklist_remove(&dll).unwrap();
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        trust.blocklist_add(&dll, "synthetic revocation").unwrap();
        assert_eq!(code(start(&fixture, &session)), "REVOKED_HASH");
        assert!(!fixture.unpacked(&package).join("fixture-run.txt").exists());
    }
    // The archive's own hash.
    trust.blocklist_remove(&dll).unwrap();
    let archive = package.release.as_ref().unwrap().artifacts[0]
        .sha256
        .clone();
    trust
        .blocklist_add(&archive, "synthetic revocation")
        .unwrap();
    assert_eq!(
        code(release::setup(&package, &fixture.data)),
        "REVOKED_HASH"
    );
    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "REVOKED_HASH"
    );
    // Removal needs no admission or clean hash.
    release::removal_plan(&package, &fixture.data).unwrap();
    release::remove(&package, &fixture.data).unwrap();
    assert!(!fixture.layout(&package).release_dir().exists());
    // Negative control: without revocations Play plans again after setup.
    trust.blocklist_remove(&archive).unwrap();
    release::setup(&package, &fixture.data).unwrap();
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();
}

#[test]
fn a_drifted_or_planted_program_refuses_launch_with_a_remedy() {
    let (fixture, package) = approved("drift", &["--exit"]);
    let dir = fixture.unpacked(&package);
    // Negative control: a new modification time with the same bytes re-hashes and passes.
    let file = fs::OpenOptions::new()
        .write(true)
        .open(dir.join(EXE))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    drop(file);
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();
    // Data written by the program is fine.
    fs::write(dir.join("settings.cfg"), b"volume=3").unwrap();
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();

    let mut changed = program().to_vec();
    changed.push(0);
    fs::write(dir.join(EXE), &changed).unwrap();
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let error = release::plan_play(&package, &fixture.data, quick()).unwrap_err();
        assert_eq!(error.code, "RELEASE_CHANGED");
        assert!(
            error.message.contains("release setup fixture-release"),
            "{}",
            error.message
        );
    }
    assert!(
        release::status(&package, &fixture.data)
            .unwrap()
            .problem
            .is_some()
    );
    // The remedy: setup unpacks the pinned file again; the approval still matches.
    // What the program wrote in that folder is named first and goes with it.
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.setup_replaces, ["win/settings.cfg"]);
    let report = release::setup(&package, &fixture.data).unwrap();
    assert_eq!(report.replaced, ["win/settings.cfg"]);
    assert!(!dir.join("settings.cfg").exists());
    assert!(
        release::plan(&package, &fixture.data)
            .unwrap()
            .setup_replaces
            .is_empty()
    );
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        for (name, bytes) in [
            ("bin/evil.dll", b"x".as_slice()),
            ("bin/evil.ps1", b"x".as_slice()),
            ("bin/evil.dat", program()),
            ("data/extra.zip", zip(&[("a.txt", b"x")]).leak()),
        ] {
            fs::write(dir.join(name), bytes).unwrap();
            assert_eq!(
                code(release::plan_play(&package, &fixture.data, quick())),
                "RELEASE_CHANGED",
                "{name}"
            );
            fs::remove_file(dir.join(name)).unwrap();
        }
        // A recorded data file replaced by a program.
        fs::write(dir.join(README), program()).unwrap();
        assert_eq!(
            code(release::plan_play(&package, &fixture.data, quick())),
            "RELEASE_CHANGED"
        );
        release::setup(&package, &fixture.data).unwrap();
        // The approved library deleted.
        fs::remove_file(dir.join(DLL)).unwrap();
        assert_eq!(
            code(release::plan_play(&package, &fixture.data, quick())),
            "RELEASE_CHANGED"
        );
        release::setup(&package, &fixture.data).unwrap();
        // Changed after planning: the host refuses before starting it.
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        fs::write(dir.join(EXE), &changed).unwrap();
        assert_eq!(code(start(&fixture, &session)), "RELEASE_CHANGED");
        assert!(!dir.join("fixture-run.txt").exists());
    }
}

// Pinned-release process execution uses Windows Job Objects (ports-m4.md HX11).
#[cfg(windows)]
#[test]
fn an_elevated_session_host_refuses_before_starting_anything() {
    let (fixture, package) = approved("elevated", &["--exit"]);
    let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
    assert_eq!(
        code(start_with(&fixture, &session, true)),
        "ELEVATED_LAUNCH"
    );
    assert!(!fixture.unpacked(&package).join("fixture-run.txt").exists());
    // Negative control.
    let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
    let report = start_with(&fixture, &session, false).unwrap();
    assert_eq!(
        final_state(&fixture, &package, &report.session_id).exit_code,
        Some(7)
    );
}

// Pinned-release process execution uses Windows Job Objects (ports-m4.md HX11).
#[cfg(windows)]
#[test]
fn stop_ends_only_its_own_job() {
    let (fixture, package) = approved("stop-own", &[]);
    let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
    let report = start(&fixture, &session).unwrap();
    // The same program started by someone else, outside nosblox.
    let outside_dir = fixture.root.join("outside");
    fs::create_dir(&outside_dir).unwrap();
    let outside_exe = outside_dir.join("game.exe");
    fs::write(&outside_exe, program()).unwrap();
    let mut outside = std::process::Command::new(&outside_exe)
        .current_dir(&outside_dir)
        .spawn()
        .unwrap();
    release::stop(&package, &fixture.data).unwrap();
    let state = final_state(&fixture, &package, &report.session_id);
    assert!(state.exit_code.is_some());
    assert!(
        outside.try_wait().unwrap().is_none(),
        "the outside program still runs"
    );
    outside.kill().unwrap();
    let _ = outside.wait();
}

// Pinned-release process execution uses Windows Job Objects (ports-m4.md HX11).
#[cfg(windows)]
#[test]
fn the_cli_process_ending_does_not_end_the_program() {
    // The host outlives `start` (here: the host thread outlives the call).
    let (fixture, package) = approved("outlives", &[]);
    let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
    let report = start(&fixture, &session).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let status = release::status(&package, &fixture.data).unwrap();
    assert!(status.session.running);
    assert_eq!(status.session.pid, Some(report.pid));
    // The program ends by itself; the session finishes without nosblox's stop.
    fs::write(fixture.unpacked(&package).join("fixture-quit.txt"), b"").unwrap();
    let state = final_state(&fixture, &package, &report.session_id);
    assert_eq!(state.exit_code, Some(0));
    assert!(!state.stop_requested && !state.terminated);
}

#[test]
fn the_player_file_placeholder_is_validated_and_resolved_only_at_launch() {
    let fixture = Fixture::new("placeholder");
    let archive = release_zip(&[]);
    let mut base = fixture.manifest_value(
        "fixture-release",
        &archive,
        "zip",
        &["--data", "{user-file:game-data}", "--exit"],
    );
    // The requirement accepts exactly the bytes the player's file has below.
    base["user_files"][0]["accepted"][0]["sha256"] = util::sha256(b"own").into();
    // Validator: whole argument, declared id only.
    Package::from_value(base.clone()).unwrap();
    for arg in [
        "{user-file:other}",
        "x{user-file:game-data}",
        "{user-file:game-data}x",
        "--data={user-file:game-data}",
        "{user-file:}",
        "{user-file:Game-Data}",
        "{USER-FILE:game-data}",
        "{user-file:game-data}}",
        "{{user-file:game-data}",
        "{game_dir}",
        "{user-file:../x}",
    ] {
        let mut value = base.clone();
        value["release"]["run"][0]["args"][1] = arg.into();
        assert!(Package::from_value(value).is_err(), "{arg}");
    }
    let mut undeclared = base.clone();
    undeclared["user_files"] = json!([]);
    assert!(Package::from_value(undeclared).is_err());

    let package = fixture.write_manifest(&base);
    fixture.cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert_eq!(plan.run.user_files.len(), 1);
    assert!(!plan.run.user_files[0].verified);
    assert_eq!(plan.run.args[1], "{user-file:game-data}");
    release::approve(
        &package,
        &fixture.data,
        plan.digest.as_deref().unwrap(),
        true,
    )
    .unwrap();
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        // No file has been checked yet (`userfiles`, HX10): fail closed.
        assert_eq!(
            code(release::plan_play(&package, &fixture.data, quick())),
            "USER_FILE_MISSING"
        );
        // A resolver result must be an absolute regular file.
        for bad in [
            Path::new("relative.bin").to_owned(),
            fixture.root.join("absent.bin"),
            fixture.root.clone(),
        ] {
            let result = release::plan_play_with(&package, &fixture.data, quick(), &move |_, _| {
                Ok(bad.clone())
            });
            assert_eq!(code(result), "USER_FILE_MISSING");
        }
        let player_file = fixture.root.join("my game.bin");
        fs::write(&player_file, b"own").unwrap();
        let file = player_file.clone();
        let session =
            release::plan_play_with(&package, &fixture.data, quick(), &move |id, accepted| {
                assert_eq!(id, "game-data");
                assert_eq!(accepted.len(), 1);
                Ok(file.clone())
            })
            .unwrap();
        // The plan keeps the placeholder and the declared requirement, never the path:
        // the host resolves it with the real check right before it starts the program.
        assert_eq!(session.args, ["--data", "{user-file:game-data}", "--exit"]);
        assert_eq!(session.user_files.len(), 1);
        assert_eq!(session.user_files[0].id, "game-data");
        // The player's file was never checked, so the host refuses to start.
        assert_eq!(code(start(&fixture, &session)), "USER_FILE_MISSING");
        let check =
            nosblox_core::userfiles::check(&fixture.data, &package, "game-data", &player_file)
                .unwrap();
        assert_eq!(check.result, nosblox_core::userfiles::Outcome::Matched);
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        assert_eq!(session.args, ["--data", "{user-file:game-data}", "--exit"]);
        let report = start(&fixture, &session).unwrap();
        let state = final_state(&fixture, &package, &report.session_id);
        assert_eq!(state.exit_code, Some(7));
        let lines: Vec<String> =
            fs::read_to_string(fixture.unpacked(&package).join("fixture-run.txt"))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect();
        assert_eq!(
            &lines[1..],
            ["--data", player_file.to_str().unwrap(), "--exit"]
        );
        assert_eq!(fs::read(&player_file).unwrap(), b"own");
    }
}

#[test]
fn a_source_build_or_passthrough_entry_is_not_a_pinned_release() {
    let bo2rust: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    let package = Package::from_value(bo2rust).unwrap();
    let fixture = Fixture::new("not-release");
    assert_eq!(
        code(release::plan(&package, &fixture.data)),
        "NOT_A_PINNED_RELEASE"
    );
    assert_eq!(
        code(release::setup(&package, &fixture.data)),
        "NOT_A_PINNED_RELEASE"
    );
    assert_eq!(
        code(release::remove(&package, &fixture.data)),
        "NOT_A_PINNED_RELEASE"
    );
}

#[test]
fn a_release_without_a_run_target_for_this_platform_is_refused() {
    let fixture = Fixture::new("platform");
    let archive = release_zip(&[]);
    let mut value = fixture.manifest_value("fixture-mac-only", &archive, "zip", &[]);
    let other = if cfg!(windows) { "macos" } else { "windows" };
    value["platforms"] = json!([other]);
    value["release"]["artifacts"][0]["platform"] = other.into();
    let other_exe = if cfg!(windows) {
        "Game.app/Contents/MacOS/game"
    } else {
        "bin/game.exe"
    };
    value["release"]["run"] =
        json!([{"platform": other, "artifact": "win", "exe": other_exe, "args": []}]);
    let package = fixture.write_manifest(&value);
    assert_eq!(
        code(release::plan(&package, &fixture.data)),
        "UNSUPPORTED_PLATFORM"
    );
}

#[test]
fn empty_files_need_no_approval_but_refuse_launch_once_they_gain_content() {
    let fixture = Fixture::new("empty");
    let archive = release_zip(&[("scripts/__init__.py", b""), ("web/app.js", b"")]);
    let package = fixture.package("fixture-release", &archive, &["--exit"]);
    fixture.cache(&package, &archive);
    let plan = release::plan(&package, &fixture.data).unwrap();
    let names: Vec<_> = plan.approvals.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, [format!("win/{EXE}"), format!("win/{DLL}")]);
    release::setup(&package, &fixture.data).unwrap();
    let digest = release::plan(&package, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    release::approve(&package, &fixture.data, &digest, true).unwrap();
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();
    fs::write(fixture.unpacked(&package).join("web/app.js"), b"run()").unwrap();
    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "RELEASE_CHANGED"
    );
}

#[test]
fn the_plan_carries_the_runtime_download_disclosure_in_its_digest() {
    let fixture = Fixture::new("runtime-downloads");
    let archive = release_zip(&[]);
    let package = fixture.package("fixture-release", &archive, &[]);
    fixture.cache(&package, &archive);
    let quiet = release::plan(&package, &fixture.data).unwrap();
    assert!(!quiet.runtime_downloads.declared);
    let mut value = fixture.manifest_value("fixture-release", &archive, "zip", &[]);
    value["runtimeDownloads"] = true.into();
    value["runtimeDownloadDescription"] = "Downloads free graphics on first run.".into();
    value["runtimeDownloadSources"] = json!(["https://example.test/fixture/content"]);
    let declared = fixture.write_manifest(&value);
    let plan = release::plan(&declared, &fixture.data).unwrap();
    assert!(plan.runtime_downloads.declared);
    assert_eq!(
        plan.runtime_downloads.sources,
        ["https://example.test/fixture/content"]
    );
    assert_ne!(plan.digest, quiet.digest);
}

#[test]
fn the_player_file_placeholder_exists_only_in_release_run_arguments() {
    let user_files = json!([{
        "id": "game-data",
        "label": "Your game file",
        "accepted": [{
            "label": "Synthetic copy",
            "sha256": "1".repeat(64),
            "size": 3,
            "source_url": "https://example.test/fixture/hashes",
            "checked_on": "2026-11-19"
        }]
    }]);
    let v2 = |mut value: Value, entry_kind: &str, platforms: Value| {
        value["schema_version"] = 2.into();
        value["entry_kind"] = entry_kind.into();
        value["title"] = "Fixture Title".into();
        value["summary"] = "Fixture summary.".into();
        value["licence_spdx"] = "MIT".into();
        value["platforms"] = platforms;
        value["repo"] = "https://example.test/fixture/project".into();
        value
    };
    // A v2 source build that declares the player file: its role arguments keep
    // their own closed placeholder vocabulary.
    let bo2rust: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    let mut port = v2(bo2rust, "engine", json!(["windows", "macos"]));
    port["user_files"] = user_files;
    Package::from_value(port.clone()).unwrap();
    let mut placed = port;
    placed["port"]["roles"][0]["args"]
        .as_array_mut()
        .unwrap()
        .push("{user-file:game-data}".into());
    assert!(Package::from_value(placed).is_err());
    // A passthrough launch argument.
    let skycraft: Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    let mut mod_package = v2(skycraft, "mod-package", json!(["windows"]));
    Package::from_value(mod_package.clone()).unwrap();
    mod_package["passthrough"]["launch"]["args"] = json!(["{user-file:game-data}"]);
    assert!(Package::from_value(mod_package).is_err());
}

/// A set-up, approved release whose `game-data` requirement accepts exactly
/// `own`, and the player's file with those bytes, checked and recorded.
fn with_checked_player_file(
    name: &str,
    file_name: &str,
    own: &[u8],
) -> (Fixture, Package, std::path::PathBuf) {
    let fixture = Fixture::new(name);
    let archive = release_zip(&[]);
    let mut value = fixture.manifest_value(
        "fixture-release",
        &archive,
        "zip",
        &["--data", "{user-file:game-data}", "--exit"],
    );
    value["user_files"][0]["accepted"][0]["sha256"] = util::sha256(own).into();
    value["user_files"][0]["accepted"][0]["size"] = own.len().into();
    let package = fixture.write_manifest(&value);
    fixture.cache(&package, &archive);
    release::setup(&package, &fixture.data).unwrap();
    let digest = release::plan(&package, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    release::approve(&package, &fixture.data, &digest, true).unwrap();
    let player_file = fixture.root.join(file_name);
    fs::write(&player_file, own).unwrap();
    let check =
        nosblox_core::userfiles::check(&fixture.data, &package, "game-data", &player_file).unwrap();
    assert_eq!(check.result, nosblox_core::userfiles::Outcome::Matched);
    assert!(check.recorded);
    (fixture, package, player_file)
}

#[test]
fn plan_status_and_play_planning_never_hash_or_rewrite_a_player_file_record() {
    use nosblox_core::userfiles;
    let (fixture, package, player_file) =
        with_checked_player_file("read-only-plan", "my game.bin", b"own synthetic bytes");
    let record_path = userfiles::record_path(&fixture.data, &package.id, "game-data").unwrap();
    let record = fs::read(&record_path).unwrap();
    // Checked and unchanged: verified everywhere.
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert!(plan.run.user_files[0].verified);
    assert_eq!(plan.run.user_files[0].problem, None);
    let status = release::status(&package, &fixture.data).unwrap();
    assert!(status.user_files[0].verified);
    // Play admission belongs to the Windows-only release supervisor.
    #[cfg(windows)]
    release::plan_play(&package, &fixture.data, quick()).unwrap();

    // The same bytes with another modification time. A re-hash would match and
    // rewrite the record; the read-only calls must report it and leave it alone.
    let file = fs::OpenOptions::new()
        .write(true)
        .open(&player_file)
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    drop(file);
    let needs_check = |problem: &Option<String>| {
        problem.as_deref().is_some_and(|text| {
            text.starts_with("USER_FILE_CHANGED:") && text.contains("check it again")
        })
    };
    let plan = release::plan(&package, &fixture.data).unwrap();
    assert!(!plan.run.user_files[0].verified);
    assert!(needs_check(&plan.run.user_files[0].problem), "{plan:?}");
    assert_eq!(fs::read(&record_path).unwrap(), record, "plan");
    let status = release::status(&package, &fixture.data).unwrap();
    assert_eq!(status.user_files.len(), 1);
    assert_eq!(status.user_files[0].id, "game-data");
    assert!(!status.user_files[0].verified);
    assert!(needs_check(&status.user_files[0].problem), "{status:?}");
    assert_eq!(fs::read(&record_path).unwrap(), record, "status");
    // Pinned-release Play is Windows-only; plan/setup/approval remain portable.
    #[cfg(windows)]
    assert_eq!(
        code(release::plan_play(&package, &fixture.data, quick())),
        "USER_FILE_CHANGED"
    );
    assert_eq!(fs::read(&record_path).unwrap(), record, "plan_play");

    // Control: the hashing check, which the read-only calls must not use, accepts
    // the same file and does rewrite the record.
    userfiles::verified_path(
        &fixture.data,
        &package.id,
        "game-data",
        &package.user_files[0].accepted,
    )
    .unwrap();
    assert_ne!(fs::read(&record_path).unwrap(), record);
    assert!(
        release::plan(&package, &fixture.data)
            .unwrap()
            .run
            .user_files[0]
            .verified
    );
}

#[test]
fn the_player_file_path_is_kept_in_its_record_only() {
    #[cfg(windows)]
    use nosblox_core::userfiles;
    // The token is in the file's name, so it is in every form of its path.
    const TOKEN: &str = "player-path-token-9f3c7";
    let (fixture, package, _player_file) = with_checked_player_file(
        "path-stays",
        &format!("{TOKEN}.bin"),
        b"own synthetic bytes",
    );
    #[cfg(windows)]
    let player_file = _player_file;
    #[cfg(windows)]
    let record = userfiles::record_path(&fixture.data, &package.id, "game-data").unwrap();
    #[cfg(windows)]
    let sessions = fixture.layout(&package).sessions_dir();

    let plan = release::plan(&package, &fixture.data).unwrap();
    assert!(!serde_json::to_string(&plan).unwrap().contains(TOKEN));
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        // What the player sees before Play names the requirement, never the path.
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        assert_eq!(session.args, ["--data", "{user-file:game-data}", "--exit"]);
        assert!(!serde_json::to_string(&session).unwrap().contains(TOKEN));
        let lines = session.describe().join(" | ");
        assert!(
            lines.contains("{user-file:game-data}") && !lines.contains(TOKEN),
            "{lines}"
        );
        let plan = release::plan(&package, &fixture.data).unwrap();
        assert!(!serde_json::to_string(&plan).unwrap().contains(TOKEN));

        // A first session ends at once (`--exit`). A second one starts after the file
        // got another modification time, so the host re-hashes it (the hashing check).
        let report = start(&fixture, &session).unwrap();
        assert_eq!(
            final_state(&fixture, &package, &report.session_id).exit_code,
            Some(7)
        );
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&player_file)
            .unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        drop(file);
        let report = start(&fixture, &session).unwrap();
        assert_eq!(
            final_state(&fixture, &package, &report.session_id).exit_code,
            Some(7)
        );
        // The program got the path as its argument.
        let run_file = fixture.unpacked(&package).join("fixture-run.txt");
        let lines: Vec<String> = fs::read_to_string(&run_file)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            &lines[1..],
            ["--data", player_file.to_str().unwrap(), "--exit"]
        );

        // A third session whose file is gone when the host looks: refused by the host
        // with the check's own code, and still no path anywhere.
        let session = release::plan_play(&package, &fixture.data, quick()).unwrap();
        let moved = fixture.root.join("moved-away.bin");
        fs::rename(&player_file, &moved).unwrap();
        let error = start(&fixture, &session).unwrap_err();
        assert_eq!(error.code, "USER_FILE_MISSING");
        assert!(!error.message.contains(TOKEN), "{error}");
        fs::rename(&moved, &player_file).unwrap();

        // Search the bytes: three session folders, none holds the path.
        assert_eq!(fs::read_dir(&sessions).unwrap().count(), 3);
        assert_eq!(
            files_holding(&sessions, TOKEN),
            Vec::<std::path::PathBuf>::new()
        );
        // Under the whole data root only the record holds it, and the file the fixture
        // program itself wrote from its own arguments.
        let mut expected = vec![record, run_file];
        expected.sort();
        assert_eq!(files_holding(&fixture.data, TOKEN), expected);
    }
    // A path that is not a regular file is refused by naming the requirement.
    let folder = fixture.root.join(format!("{TOKEN}-folder"));
    fs::create_dir(&folder).unwrap();
    let wrong = folder.clone();
    let plan = release::plan_with(&package, &fixture.data, &move |_, _| Ok(wrong.clone())).unwrap();
    let problem = plan.run.user_files[0].problem.clone().unwrap();
    assert!(
        problem.contains("game-data") && !problem.contains(TOKEN),
        "{problem}"
    );
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let error = release::plan_play_with(&package, &fixture.data, quick(), &move |_, _| {
            Ok(folder.clone())
        })
        .unwrap_err();
        assert_eq!(error.code, "USER_FILE_MISSING");
        assert!(
            error.message.contains("game-data") && !error.message.contains(TOKEN),
            "{error}"
        );
    }
}
