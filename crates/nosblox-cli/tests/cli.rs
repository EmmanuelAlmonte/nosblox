use nosblox_core::{
    deploy::{self, Change, Engine, PlanRequest, State},
    util,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
struct Fixture {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root =
            test_paths::temp_root().join(format!("nosblox-cli-fixture-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(root.join("steam/steamapps/appmanifest_489830.acf"),b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }").unwrap();
        fs::write(
            game.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        fs::write(game.join("original.ini"), b"original settings").unwrap();
        Self { root, data, game }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .env("NOSBLOX_DATA_DIR", &self.data)
            .arg("--steam-root")
            .arg(self.root.join("steam"))
            .arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .output()
            .unwrap()
    }
    fn deploy(&self) {
        self.deploy_changes(vec![
            Change {
                path: "original.ini".into(),
                bytes: b"synthetic modified settings".to_vec(),
            },
            Change {
                path: "skse64_loader.exe".into(),
                bytes: b"synthetic loader; never launched".to_vec(),
            },
        ]);
    }
    fn deploy_changes(&self, changes: Vec<Change>) {
        let plan = deploy::plan(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec!["external worlds preserved".into()],
                full_baseline: true,
            },
            &changes,
        )
        .unwrap();
        approve_fixture(&self.data, &plan, &changes);
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")])
            .unwrap()
            .install(plan, &changes)
            .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn help_exposes_requested_commands_and_hides_keeper() {
    let f = Fixture::new();
    let result = f.run(&["--help"]);
    assert!(result.status.success());
    let output = String::from_utf8(result.stdout).unwrap();
    for command in [
        "games",
        "plan",
        "install",
        "launch",
        "uninstall",
        "repair",
        "status",
        "verify",
        "components",
        "recover-sessions",
        "inspect",
        "fetch",
        "blocklist",
    ] {
        assert!(output.contains(command));
    }
    assert!(!output.contains("__session-keeper"));
}
#[test]
fn cli_restore_roundtrip_uses_real_ledger_and_full_verification() {
    let f = Fixture::new();
    f.deploy();
    let result = f.run(&["status"]);
    assert!(result.status.success());
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("deployed")
    );
    let result = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = f.run(&["verify", "skycraft", "--full"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
            .unwrap()
            .load("skycraft")
            .unwrap()
            .state,
        State::Restored
    );
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
}
// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn cli_launch_drift_fails_before_any_process_spawn() {
    let f = Fixture::new();
    f.deploy();
    fs::write(f.game.join("SkyrimSE.exe"), b"changed synthetic executable").unwrap();
    let result = f.run(&["launch", "skycraft", "--yes"]);
    assert!(!result.status.success());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains("VERSION_MISMATCH"));
    assert!(error.contains("planned SHA-256"));
    assert!(error.contains("Re-plan"));
    assert!(!f.data.join("sessions").exists());
}
// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn cli_native_approval_and_revocation_block_launch_but_allow_restore() {
    let f = Fixture::new();
    f.deploy();
    let hash = util::sha256_file(&f.game.join("skse64_loader.exe")).unwrap();
    let approval = f.data.join("approvals").join(format!("{hash}.json"));
    fs::remove_file(approval).unwrap();
    let result = f.run(&["launch", "skycraft", "--yes"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("CONFIRMATION_REQUIRED"));
    let displayed = String::from_utf8(result.stdout).unwrap();
    assert!(displayed.contains(&hash));
    assert!(displayed.contains("skse64_loader.exe"));
    assert!(!f.data.join("sessions").exists());
    fs::write(
        f.data.join("blocklist.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema_version":1,"revoked":[{"sha256":hash,"reason":"synthetic local revocation"}]
        }))
        .unwrap(),
    )
    .unwrap();
    let result = f.run(&["launch", "skycraft", "--yes"]);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("REVOKED_HASH"), "{error}");
    assert!(error.contains("synthetic local revocation"));
    assert!(!f.data.join("sessions").exists());
    let result = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!f.game.join(".nosblox-owner.json").exists());
    assert!(f.run(&["verify", "skycraft", "--full"]).status.success());
}
#[test]
fn cli_restore_refuses_a_ledger_redirected_outside_detected_installation() {
    let f = Fixture::new();
    f.deploy();
    let victim = f.root.join("unregistered-tree");
    fs::create_dir(&victim).unwrap();
    fs::write(victim.join("original.ini"), b"foreign bytes").unwrap();
    let path = f.data.join("ledgers/skycraft.json");
    let mut edited: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    edited["plan"]["game_root"] = serde_json::json!(victim.canonicalize().unwrap());
    fs::write(&path, serde_json::to_vec(&edited).unwrap()).unwrap();
    for args in [
        vec!["uninstall", "skycraft", "--yes"],
        vec!["repair", "skycraft", "--rollback"],
    ] {
        let result = f.run(&args);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("INSTALLATION_AUTHORITY"), "{error}");
        assert_eq!(
            fs::read(victim.join("original.ini")).unwrap(),
            b"foreign bytes"
        );
        assert_eq!(
            fs::read(f.game.join("original.ini")).unwrap(),
            b"synthetic modified settings"
        );
    }
}
fn repository_manifest(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../manifests")
        .join(name);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
/// Temporary catalog derived from the repository manifests with `unpinned` manual
/// components returned to their pre-acquisition shape: UNRESOLVED registry pin and
/// package artifact, and neither the component operations nor the provenance entry
/// that `components import --establish-pin` records.
fn unpinned_catalog(root: &Path, unpinned: &[&str]) -> PathBuf {
    let catalog = root.join(format!("catalog-{}", unpinned.join("+")));
    fs::create_dir_all(catalog.join("manifests")).unwrap();
    let mut components = repository_manifest("components.json");
    let mut package = repository_manifest("skycraft.json");
    let mut sources = Vec::new();
    for id in unpinned {
        let record = components["components"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|record| record["id"] == *id)
            .unwrap();
        record["pin"] = json!({"filename":"UNRESOLVED","size":"UNRESOLVED","sha256":"UNRESOLVED","provenance":null});
        let artifact = package["artifacts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|artifact| artifact["id"] == *id)
            .unwrap();
        assert_eq!(artifact["acquisition"], "manual");
        for field in ["filename", "size", "sha256"] {
            artifact[field] = "UNRESOLVED".into();
        }
        sources.push(artifact["source_url"].clone());
    }
    package["passthrough"]["operations"]
        .as_array_mut()
        .unwrap()
        .retain(|operation| !unpinned.iter().any(|id| operation["artifact"] == *id));
    package["provenance"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| !sources.contains(&entry["source_url"]));
    fs::write(
        catalog.join("manifests/components.json"),
        serde_json::to_vec_pretty(&components).unwrap(),
    )
    .unwrap();
    fs::write(
        catalog.join("manifests/skycraft.json"),
        serde_json::to_vec_pretty(&package).unwrap(),
    )
    .unwrap();
    catalog
}
/// Nothing was created in the data directory and the fixture game tree is unchanged.
fn assert_untouched(f: &Fixture) {
    assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);
    let mut names: Vec<_> = fs::read_dir(&f.game)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["SkyrimSE.exe", "original.ini"]);
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
}
#[test]
fn unresolved_manual_components_block_before_real_game_selection() {
    let f = Fixture::new();
    for (unpinned, reported) in [
        (&["skse64", "address-library"][..], "skse64"),
        (&["skse64"][..], "skse64"),
        (&["address-library"][..], "address-library"),
    ] {
        let catalog = unpinned_catalog(&f.root, unpinned);
        let check = Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .env("NOSBLOX_DATA_DIR", &f.data)
            .arg("validate")
            .arg(catalog.join("manifests/skycraft.json"))
            .output()
            .unwrap();
        assert!(!check.status.success());
        assert!(String::from_utf8_lossy(&check.stderr).starts_with("UNRESOLVED:"));
        // Synthetic SkyrimSE.exe would fail game selection; UNRESOLVED proves it came first.
        let result = f.run(&[
            "--catalog-dir",
            catalog.to_str().unwrap(),
            "plan",
            "skycraft",
        ]);
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(error.starts_with("UNRESOLVED:"), "{unpinned:?}: {error}");
        assert!(
            error.contains(&format!("Manually acquire {reported} ")),
            "{error}"
        );
        assert!(error.contains("nosblox never downloads"), "{error}");
        assert_untouched(&f);
    }
}
#[test]
fn recorded_manual_pins_resolve_past_manual_stage_to_game_selection() {
    let f = Fixture::new();
    // Default catalog is the repository; synthetic SkyrimSE.exe is the next blocker.
    let result = f.run(&["plan", "skycraft"]);
    assert!(!result.status.success());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.starts_with("UNSUPPORTED_RUNTIME:"), "{error}");
    for earlier in [
        "UNRESOLVED",
        "PIN_MISMATCH",
        "MANUAL_REQUIRED",
        "never downloads",
    ] {
        assert!(!error.contains(earlier), "{error}");
    }
    assert_untouched(&f);
}
#[test]
fn port_manifest_validates_but_cannot_launch() {
    let f = Fixture::new();
    let port = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../manifests/bo2rust.json");
    let result = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .env("NOSBLOX_DATA_DIR", &f.data)
        .arg("validate")
        .arg(port)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["execution"], "local-dev");
    // Ports never deploy. `launch bo2rust` runs only through the P4.5 supervisor
    // and refuses without a Black Ops 2 folder (port_cli.rs covers the session).
    let result = f.run(&["launch", "bo2rust", "--yes"]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .starts_with("GAME_MISSING:")
    );
    // `plan bo2rust` is the port's read-only plan (P4.6); `install` stays refused.
    let result = f.run(&["plan", "bo2rust", "--json"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = f.run(&["install", "bo2rust", "--yes"]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("UNSUPPORTED_PACKAGE")
    );
    assert_untouched(&f);
}
#[test]
fn port_without_local_dev_reports_validate_only() {
    let f = Fixture::new();
    let mut value: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    value["id"] = "fixture-port".into();
    value["port"]["execution"] = "validate-only".into();
    let path = f.root.join("fixture-port.json");
    fs::write(&path, value.to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .env("NOSBLOX_DATA_DIR", &f.data)
        .arg("validate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["execution"], "validate-only");
    value["port"]["execution"] = "run".into();
    fs::write(&path, value.to_string()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .env("NOSBLOX_DATA_DIR", &f.data)
        .arg("validate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("INVALID_MANIFEST"));
}
#[test]
fn uninstall_without_confirmation_leaves_fixture_deployed() {
    let f = Fixture::new();
    f.deploy();
    let result = f.run(&["uninstall", "skycraft"]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("CONFIRMATION_REQUIRED")
    );
    assert_eq!(
        Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
            .unwrap()
            .load("skycraft")
            .unwrap()
            .state,
        State::Deployed
    );
}

#[cfg(windows)]
#[test]
fn revocation_during_confirmation_and_pre_resume_prevents_owned_loader_execution() {
    use std::os::windows::process::CommandExt;
    use std::{
        io::{Read, Write},
        process::Stdio,
        sync::mpsc,
        time::Duration,
    };
    let f = Fixture::new();
    let local = f.root.join("local");
    fs::create_dir(&local).unwrap();
    let source = f.root.join("owned_consent_loader.rs");
    let exe = f.root.join("owned_consent_loader.exe");
    fs::write(&source, format!("fn main(){{let p=std::path::PathBuf::from({:?});std::fs::write(p.join(\"unexpected-launch\"),b\"owned synthetic loader ran\").unwrap();}}", local.to_str().unwrap())).unwrap();
    let build = Command::new("rustc")
        .args(["--edition=2024", "--crate-name=owned_consent_loader"])
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let changes = vec![Change {
        path: "skse64_loader.exe".into(),
        bytes: fs::read(&exe).unwrap(),
    }];
    let plan = deploy::plan(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: true,
        },
        &changes,
    )
    .unwrap();
    approve_fixture(&f.data, &plan, &changes);
    let engine = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")]).unwrap();
    engine.install(plan.clone(), &changes).unwrap();
    let hash = plan.writes[0].post_sha256.clone();
    let revoke = || {
        fs::write(f.data.join("blocklist.json"),serde_json::to_vec(&serde_json::json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":"revoked during user confirmation"}]})).unwrap()).unwrap()
    };
    let mut cli = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .arg("--data-dir")
        .arg(&f.data)
        .arg("--steam-root")
        .arg(f.root.join("steam"))
        .args(["launch", "skycraft"])
        .env("LOCALAPPDATA", &local)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = cli.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut byte = [0];
        while stdout.read(&mut byte).unwrap() == 1 {
            bytes.push(byte[0]);
            if bytes.ends_with(b"Type YES: ") {
                tx.send(()).unwrap();
                break;
            }
        }
        stdout.read_to_end(&mut bytes).unwrap();
        bytes
    });
    if let Err(error) = rx.recv_timeout(Duration::from_secs(10)) {
        let _ = cli.kill();
        let _ = cli.wait();
        panic!("owned CLI did not reach confirmation: {error}");
    }
    revoke();
    cli.stdin.take().unwrap().write_all(b"YES\n").unwrap();
    let output = cli.wait_with_output().unwrap();
    reader.join().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("REVOKED_HASH"));
    assert!(!f.data.join("sessions").exists());
    assert!(!local.join("unexpected-launch").exists());

    fs::remove_file(f.data.join("blocklist.json")).unwrap();
    let request = nosblox_core::supervisor::LaunchRequest {
        game_root: plan.game_root.clone(),
        game_executable: plan.game_executable.clone(),
        planned_game_sha256: plan.game_sha256.clone(),
        loader_relative: "skse64_loader.exe".into(),
        loader_sha256: hash.clone(),
        logs: vec![],
        data_dir: f.data.clone(),
    };
    let error = nosblox_core::supervisor::launch_with_keeper(&request, |_| {
        revoke();
        engine.check_execution_approval(&plan)
    })
    .unwrap_err();
    assert!(error.message.contains("REVOKED_HASH"));
    assert!(!local.join("unexpected-launch").exists());
    assert!(!nosblox_core::supervisor::is_game_active(&f.data, &f.game).unwrap());
    engine.uninstall("skycraft").unwrap();
    engine.verify("skycraft", true).unwrap();
}

#[cfg(windows)]
#[test]
fn actual_cli_keeper_retains_ownership_after_cli_exit() {
    use nosblox_core::supervisor::{self, SessionReport, SessionStatus};
    use std::{
        os::windows::process::CommandExt,
        process::Stdio,
        time::{Duration, Instant},
    };
    fn wait_until(mut predicate: impl FnMut() -> bool) {
        let start = Instant::now();
        while !predicate() {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "synthetic process fixture timed out"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let f = Fixture::new();
    let runtime = f.root.join("runtime");
    let local = f.root.join("local");
    fs::create_dir(&runtime).unwrap();
    fs::create_dir(&local).unwrap();
    struct Release {
        root: PathBuf,
    }
    impl Drop for Release {
        fn drop(&mut self) {
            let _ = fs::write(self.root.join("release-game"), b"release");
            let _ = fs::write(self.root.join("release-tree"), b"release");
        }
    }
    let _release = Release {
        root: runtime.clone(),
    };
    let source = f.root.join("owned_runtime.rs");
    fs::write(&source,r#"
use std::{fs,path::PathBuf,process::Command,thread,time::{Duration,Instant}};
use std::os::windows::process::CommandExt;
fn wait(path:&std::path::Path){let start=Instant::now();while !path.exists(){assert!(start.elapsed()<Duration::from_secs(15));thread::sleep(Duration::from_millis(10));}}
fn main(){
  unsafe extern "system" {fn GetConsoleWindow()->*mut std::ffi::c_void;}
  assert!(unsafe{GetConsoleWindow()}.is_null());
  let exe=std::env::current_exe().unwrap();let game=exe.parent().unwrap();let events=PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).parent().unwrap().join("runtime");
  assert_eq!(std::env::args_os().count(),1);
  match exe.file_name().unwrap().to_str().unwrap(){
    "skse64_loader.exe"=>{Command::new(game.join("SkyrimSE.exe")).creation_flags(0x08000000).spawn().unwrap();fs::write(events.join("loader-started"),b"yes").unwrap();std::process::exit(7);},
    "SkyrimSE.exe"=>{
      Command::new(game.join("grandchild.exe")).creation_flags(0x08000000).spawn().unwrap();
      let log=PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("SkyCraft/Prism/instances/SkyCraft/.minecraft/logs/latest.log");fs::create_dir_all(log.parent().unwrap()).unwrap();fs::write(&log,b"synthetic companion start").unwrap();
      fs::write(events.join("game-started"),b"yes").unwrap();wait(&events.join("release-game"));
      fs::write(&log,b"synthetic companion finished").unwrap();fs::write(events.join("game-finished"),b"yes").unwrap();std::process::exit(23);
    },
    "grandchild.exe"=>{fs::write(events.join("grandchild-started"),b"yes").unwrap();wait(&events.join("release-tree"));fs::write(events.join("grandchild-finished"),b"yes").unwrap();},
    _=>panic!("unexpected synthetic image")
  }
}
"#).unwrap();
    let build = Command::new("rustc")
        .args(["--edition=2024", "--crate-name=owned_cli_fixture"])
        .arg(&source)
        .arg("-o")
        .arg(f.game.join("SkyrimSE.exe"))
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let bytes = fs::read(f.game.join("SkyrimSE.exe")).unwrap();
    fs::write(f.game.join("grandchild.exe"), &bytes).unwrap();
    let changes = vec![Change {
        path: "skse64_loader.exe".into(),
        bytes,
    }];
    let plan = deploy::plan(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec!["synthetic fixture state".into()],
            full_baseline: true,
        },
        &changes,
    )
    .unwrap();
    approve_fixture(&f.data, &plan, &changes);
    Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
        .unwrap()
        .install(plan, &changes)
        .unwrap();
    // Test-owned synthetic processes last only until these explicit release gates.
    let mut origin = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .arg("--data-dir")
        .arg(&f.data)
        .arg("--steam-root")
        .arg(f.root.join("steam"))
        .args(["launch", "skycraft", "--yes"])
        .env("NOSBLOX_DATA_DIR", &f.data)
        .env("LOCALAPPDATA", &local)
        .env("NOSBLOX_FIXTURE_EVENTS", &runtime)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until(|| {
        runtime.join("game-started").exists() && runtime.join("grandchild-started").exists()
    });
    let session = fs::read_dir(f.data.join("sessions"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    wait_until(|| {
        session.join("keeper.ready").is_file()
            && util::read_json::<SessionReport>(&session.join("session.json"))
                .is_ok_and(|r| r.root_exit.is_some_and(|e| e.exit_code == Some(7)))
    });
    origin.kill().unwrap();
    origin.wait().unwrap();
    assert!(supervisor::is_game_active(&f.data, &f.game).unwrap());
    let blocked = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("GAME_ACTIVE"));
    fs::write(runtime.join("release-game"), b"release").unwrap();
    wait_until(|| runtime.join("game-finished").exists());
    assert!(supervisor::is_game_active(&f.data, &f.game).unwrap());
    fs::write(runtime.join("release-tree"), b"release").unwrap();
    wait_until(|| session.join("keeper.finished").is_file());
    let report: SessionReport = util::read_json(&session.join("session.json")).unwrap();
    assert_eq!(report.status, SessionStatus::Finished);
    assert_eq!(report.active_job_processes, Some(0));
    assert_eq!(report.root_exit.unwrap().exit_code, Some(7));
    assert!(report.game_exits.iter().any(|e| e.exit_code == Some(23)));
    assert!(!supervisor::is_game_active(&f.data, &f.game).unwrap());
    let captured = report
        .logs
        .iter()
        .find(|l| l.label == "minecraft-latest")
        .unwrap()
        .copied_path
        .as_ref()
        .unwrap();
    assert_eq!(fs::read(captured).unwrap(), b"synthetic companion finished");
    let restored = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(
        restored.status.success(),
        "{}",
        String::from_utf8_lossy(&restored.stderr)
    );
    Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
        .unwrap()
        .verify("skycraft", true)
        .unwrap();
}

fn approve_fixture(data: &std::path::Path, plan: &nosblox_core::deploy::Plan, changes: &[Change]) {
    let store = nosblox_core::trust::TrustStore::new(data).unwrap();
    let collected = nosblox_core::reports::collect_plan(
        data,
        plan,
        Some(changes),
        &nosblox_core::reports::Options::default(),
    );
    for required in nosblox_core::approval::set(plan, &collected.memo).unwrap() {
        store.approve(&required.artifact, true).unwrap();
    }
}

/// Runs `plan --json` (on the repository catalog unless `catalog` is given) and checks
/// what every preview of the synthetic fixture shares: a structured plan, no installable
/// digest and no writes. Returns the plan and its missing requirements.
fn json_preview(f: &Fixture, catalog: Option<&Path>) -> (Value, Vec<String>) {
    let mut args = Vec::new();
    if let Some(catalog) = catalog {
        args.extend(["--catalog-dir", catalog.to_str().unwrap()]);
    }
    args.extend(["plan", "skycraft", "--json"]);
    let result = f.run(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let plan: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(plan["digest"].is_null());
    assert_eq!(plan["adds"].as_array().unwrap().len(), 6);
    assert_eq!(plan["overwrites"].as_array().unwrap().len(), 0);
    assert_eq!(
        Path::new(plan["game_root"].as_str().unwrap()),
        f.game.canonicalize().unwrap()
    );
    assert!(!plan["external_state"].as_array().unwrap().is_empty());
    assert_eq!(
        plan["required_approvals"]["download"][0]["filename"],
        "SkyCraft-0.1.2.zip"
    );
    assert!(plan["required_approvals"]["native"].is_array());
    // Read-only preview: no cache, approval, ledger or game writes (no owner marker).
    assert_untouched(f);
    let missing: Vec<String> = plan["missing_components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    // The synthetic SkyrimSE.exe never matches the registry's measured fingerprint.
    assert!(
        missing[0].starts_with("UNSUPPORTED_RUNTIME:"),
        "{missing:?}"
    );
    (plan, missing)
}
#[test]
fn plan_json_previews_recorded_pins_without_installable_digest() {
    let f = Fixture::new();
    let (plan, missing) = json_preview(&f, None);
    for id in ["skse64", "address-library"] {
        // Recorded pin: the user's uncached original file is requested, never downloaded.
        let manual = format!("{id}: check the original manual file");
        assert!(missing.contains(&manual), "{missing:?}");
        // Reviewed component operations are enumerated only from the verified archive.
        let enumerate = format!("{id}: archive required to enumerate ");
        assert!(
            missing.iter().any(|m| m.starts_with(&enumerate)),
            "{missing:?}"
        );
    }
    assert!(
        !missing.iter().any(|m| m.contains("pin unresolved")),
        "{missing:?}"
    );
    // The recorded SKSE archive (it ships the loader) awaits native-hash approval.
    let components = repository_manifest("components.json");
    let skse = components["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == "skse64")
        .unwrap();
    assert!(
        plan["required_approvals"]["native"]
            .as_array()
            .unwrap()
            .iter()
            .any(|artifact| artifact["sha256"] == skse["pin"]["sha256"])
    );
}
#[test]
fn plan_json_displays_unresolved_pins_without_installable_digest() {
    let f = Fixture::new();
    let catalog = unpinned_catalog(&f.root, &["skse64", "address-library"]);
    let (_, missing) = json_preview(&f, Some(&catalog));
    for id in ["skse64", "address-library"] {
        let unresolved = format!("{id}: pin unresolved; establish separately with Emma");
        assert!(missing.contains(&unresolved), "{missing:?}");
        // No pin, so no component operations or manual-file request exist yet.
        assert!(
            !missing
                .iter()
                .any(|m| m.starts_with(&format!("{id}: ")) && *m != unresolved),
            "{missing:?}"
        );
    }
}

#[test]
fn mismatched_plan_refuses_before_acquisition_approval_or_game_writes() {
    let f = Fixture::new();
    let before = deploy::snapshot(&f.game, true).unwrap();
    let result = f.run(&[
        "install",
        "skycraft",
        "--json",
        "--yes",
        "--approve-download",
        "--approve-native",
        "--expect-plan",
        &"0".repeat(64),
    ]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("PLAN_CHANGED"));
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(deploy::snapshot(&f.game, true).unwrap()).unwrap()
    );
    assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);
}

#[test]
fn json_uninstall_is_one_parseable_verified_result() {
    let f = Fixture::new();
    f.deploy();
    let result = f.run(&["status", "--json"]);
    let status: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(result.status.success());
    assert_eq!(status[0]["native_approved"], true);
    let result = f.run(&["uninstall", "skycraft", "--yes", "--json"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let verified: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(verified["state"], "restored");
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
}

const GAME_ADDITIONS_MESSAGE: &str = "Skyrim created these while you played; nosblox kept them.";

fn game_additions_fixture() -> Fixture {
    let f = Fixture::new();
    f.deploy_changes(vec![
        Change {
            path: "original.ini".into(),
            bytes: b"synthetic modified settings".to_vec(),
        },
        Change {
            path: "Data/SKSE/Plugins/nosblox.dll".into(),
            bytes: b"synthetic package bytes; never executed".to_vec(),
        },
    ]);
    fs::write(
        f.game.join("Data/SKSE/Plugins/runtime.log"),
        b"synthetic runtime log",
    )
    .unwrap();
    fs::write(f.game.join("played.txt"), b"synthetic game output").unwrap();
    fs::create_dir(f.game.join("empty-runtime-dir")).unwrap();
    f
}

fn successful_json(result: Output) -> Value {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn assert_game_additions_report(report: &Value) {
    assert_eq!(report["state"], "restored");
    assert_eq!(report["game_additions_message"], GAME_ADDITIONS_MESSAGE);
    let additions = report["unowned_additions"].as_array().unwrap();
    assert!(
        additions
            .iter()
            .any(|entry| { entry["path"] == "played.txt" && entry["kind"] == "file" })
    );
    assert!(
        additions
            .iter()
            .any(|entry| { entry["path"] == "empty-runtime-dir" && entry["kind"] == "dir" })
    );
    assert!(additions.iter().any(|entry| {
        entry["path"] == "Data/SKSE/Plugins/runtime.log" && entry["kind"] == "file"
    }));
    assert!(
        report["retained_owned_directories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "Data/SKSE/Plugins" && entry["kept_reason"].is_string())
    );
}

#[test]
fn cli_game_additions_flags_are_explicit() {
    let f = Fixture::new();
    for action in ["uninstall", "repair"] {
        let result = f.run(&[action, "--help"]);
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stdout).contains("--remove-game-additions"));
    }
    for action in ["repair", "verify"] {
        let result = f.run(&[action, "--help"]);
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stdout).contains("--json"));
    }
}

#[test]
fn cli_uninstall_preserves_and_reports_game_additions_in_every_json_summary() {
    let f = game_additions_fixture();
    let report = successful_json(f.run(&["uninstall", "skycraft", "--yes", "--json"]));
    assert_game_additions_report(&report);
    assert_eq!(
        fs::read(f.game.join("played.txt")).unwrap(),
        b"synthetic game output"
    );
    assert!(!f.game.join("Data/SKSE/Plugins/nosblox.dll").exists());
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    for args in [
        vec!["verify", "skycraft", "--full"],
        vec!["verify", "skycraft", "--full", "--json"],
        vec!["repair", "skycraft", "--json"],
    ] {
        assert_game_additions_report(&successful_json(f.run(&args)));
    }
    for args in [vec!["status"], vec!["status", "--json"]] {
        let report = successful_json(f.run(&args));
        assert_game_additions_report(&report[0]);
    }
}

#[test]
fn cli_uninstall_plain_output_explains_kept_game_additions() {
    let f = game_additions_fixture();
    let result = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains(GAME_ADDITIONS_MESSAGE));
    assert!(text.contains("Kept game addition: played.txt"));
    assert!(text.contains("Kept nosblox-created directory: Data/SKSE/Plugins"));
}

#[test]
fn cli_uninstall_removes_game_additions_only_with_separate_opt_in() {
    let f = game_additions_fixture();
    let report = successful_json(f.run(&[
        "uninstall",
        "skycraft",
        "--yes",
        "--json",
        "--remove-game-additions",
    ]));
    assert_eq!(report["state"], "restored");
    assert!(report.get("unowned_additions").is_none());
    assert!(report.get("retained_owned_directories").is_none());
    assert!(report.get("game_additions_message").is_none());
    assert!(!f.game.join("played.txt").exists());
    assert!(!f.game.join("empty-runtime-dir").exists());
    assert!(!f.game.join("Data").exists());
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert_eq!(
        successful_json(f.run(&["verify", "skycraft", "--full"]))["state"],
        "restored"
    );
}

#[test]
fn cli_repair_passes_game_additions_choice_to_interrupted_restore() {
    for remove in [false, true] {
        let f = game_additions_fixture();
        let ledger_path = f.data.join("ledgers/skycraft.json");
        let mut ledger: Value = serde_json::from_slice(&fs::read(&ledger_path).unwrap()).unwrap();
        ledger["state"] = json!("restoring");
        ledger["direction"] = json!("restore");
        fs::write(&ledger_path, serde_json::to_vec(&ledger).unwrap()).unwrap();
        let mut args = vec!["repair", "skycraft", "--json"];
        if remove {
            args.push("--remove-game-additions");
        }
        let report = successful_json(f.run(&args));
        assert_eq!(report["state"], "restored");
        assert_eq!(f.game.join("played.txt").exists(), !remove);
        assert!(!f.game.join("Data/SKSE/Plugins/nosblox.dll").exists());
        if remove {
            assert!(report.get("game_additions_message").is_none());
        } else {
            assert_game_additions_report(&report);
        }
        assert_eq!(
            successful_json(f.run(&["verify", "skycraft", "--full"]))["state"],
            "restored"
        );
    }
}

// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn launch_json_preserves_drift_remedy_without_running_synthetic_bytes() {
    let f = Fixture::new();
    f.deploy();
    fs::write(f.game.join("SkyrimSE.exe"), b"changed synthetic executable").unwrap();
    let result = f.run(&["launch", "skycraft", "--yes", "--json"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("VERSION_MISMATCH"));
    assert!(result.stdout.is_empty());
}

// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn json_mode_never_prompts_and_keeps_stdout_clean_on_refusal() {
    let f = Fixture::new();
    f.deploy();
    let hash = util::sha256_file(&f.game.join("skse64_loader.exe")).unwrap();
    fs::remove_file(f.data.join("approvals").join(format!("{hash}.json"))).unwrap();
    let result = f.run(&["launch", "skycraft", "--yes", "--json"]);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("CONFIRMATION_REQUIRED"), "{error}");
    assert!(error.contains(&hash), "{error}");
    assert!(result.stdout.is_empty());
    assert!(!f.data.join("sessions").exists());
    assert!(
        !f.data
            .join("approvals")
            .join(format!("{hash}.json"))
            .exists()
    );
    let result = f.run(&["uninstall", "skycraft", "--json"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("CONFIRMATION_REQUIRED"));
    assert!(result.stdout.is_empty());
    assert_eq!(
        Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
            .unwrap()
            .load("skycraft")
            .unwrap()
            .state,
        State::Deployed
    );
}

#[cfg(windows)]
fn run_with_local(f: &Fixture, local: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .env("NOSBLOX_DATA_DIR", &f.data)
        .env("LOCALAPPDATA", local)
        .arg("--steam-root")
        .arg(f.root.join("steam"))
        .arg("--data-dir")
        .arg(&f.data)
        .args(args)
        .output()
        .unwrap()
}

// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn external_state_removal_stays_interactive_without_json() {
    let f = Fixture::new();
    f.deploy();
    let local = f.root.join("local");
    fs::create_dir_all(local.join("SkyCraft/worlds")).unwrap();
    fs::write(local.join("SkyCraft/worlds/level.dat"), b"synthetic world").unwrap();
    let result = run_with_local(
        &f,
        &local,
        &["uninstall", "skycraft", "--yes", "--remove-external-state"],
    );
    // --yes restores the game but never covers deleting external worlds interactively.
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("CONFIRMATION_REQUIRED"));
    assert!(local.join("SkyCraft/worlds/level.dat").exists());
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
}

// SkyCraft launch/external-state removal checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn json_uninstall_removes_only_opted_in_external_state() {
    let f = Fixture::new();
    f.deploy();
    let local = f.root.join("local");
    fs::create_dir_all(local.join("SkyCraft/worlds")).unwrap();
    fs::write(local.join("SkyCraft/worlds/level.dat"), b"synthetic world").unwrap();
    fs::write(local.join("unrelated.txt"), b"keep").unwrap();
    let result = run_with_local(&f, &local, &["uninstall", "skycraft", "--yes", "--json"]);
    assert!(result.status.success());
    assert!(local.join("SkyCraft/worlds/level.dat").exists());
    let f = Fixture::new();
    f.deploy();
    let local = f.root.join("local");
    fs::create_dir_all(local.join("SkyCraft/worlds")).unwrap();
    fs::write(local.join("SkyCraft/worlds/level.dat"), b"synthetic world").unwrap();
    fs::write(local.join("unrelated.txt"), b"keep").unwrap();
    let result = run_with_local(
        &f,
        &local,
        &[
            "uninstall",
            "skycraft",
            "--yes",
            "--json",
            "--remove-external-state",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let verified: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(verified["state"], "restored");
    assert!(!local.join("SkyCraft").exists());
    assert_eq!(fs::read(local.join("unrelated.txt")).unwrap(), b"keep");
}

#[test]
fn malformed_expected_plan_refuses_without_writes() {
    let f = Fixture::new();
    let before = deploy::snapshot(&f.game, true).unwrap();
    for digest in ["not-a-digest", &"A".repeat(64)] {
        let result = f.run(&[
            "install",
            "skycraft",
            "--json",
            "--yes",
            "--expect-plan",
            digest,
        ]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("PLAN_CHANGED"));
        assert!(result.stdout.is_empty());
    }
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(deploy::snapshot(&f.game, true).unwrap()).unwrap()
    );
    assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);
}

#[test]
fn status_json_reports_drift_without_failing_when_executable_changes_or_vanishes() {
    let f = Fixture::new();
    f.deploy();
    let status: serde_json::Value =
        serde_json::from_slice(&f.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(status[0]["state"], "deployed");
    assert_eq!(status[0]["game_drift"], false);
    assert!(status[0]["drift_error"].is_null());
    assert_eq!(status[0]["session_active"], false);
    assert_eq!(
        status[0]["uninstall_preview"],
        json!({"remove":1,"restore":1,"keep":0})
    );
    fs::write(f.game.join("SkyrimSE.exe"), b"changed synthetic executable").unwrap();
    let status: serde_json::Value =
        serde_json::from_slice(&f.run(&["status", "--json"]).stdout).unwrap();
    assert_eq!(status[0]["game_drift"], true);
    assert!(status[0]["drift_error"].is_null());
    fs::remove_file(f.game.join("SkyrimSE.exe")).unwrap();
    let result = f.run(&["status", "--json"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(status[0]["game_drift"], true);
    assert!(status[0]["drift_error"].is_string());
    assert!(status[0].get("uninstall_preview").is_none());
    // Plain status output keeps its original fields.
    let plain: serde_json::Value = serde_json::from_slice(&f.run(&["status"]).stdout).unwrap();
    assert!(plain[0].get("game_drift").is_none());
}

#[path = "../../nosblox-core/tests/test_paths.rs"]
mod test_paths;
