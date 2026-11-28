//! A deployment whose game files vanished from under it (seen on PC 1, 2026-11-28:
//! the store removed the game and left nosblox's additions and ledger), then the
//! same folder reinstalled with the same or a newer game build. Synthetic fixture
//! trees only. RV1 pinned what already held; RV2 (docs/backlog.md) adds a quick
//! `verify` that fails, a plain `GAME_MISSING` status and a refusal that names the remedy.
use nosblox_core::{
    deploy::{self, Change, Engine, PlanRequest},
    util,
};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Fixture {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
}

const EXE: &[u8] = b"synthetic executable; never launched";

impl Fixture {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-vanished-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(game.join("Data")).unwrap();
        fs::write(root.join("steam/steamapps/appmanifest_489830.acf"),b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }").unwrap();
        fs::write(game.join("SkyrimSE.exe"), EXE).unwrap();
        fs::write(game.join("original.ini"), b"original settings").unwrap();
        fs::write(game.join("Data/Skyrim.esm"), b"synthetic master").unwrap();
        Self { root, data, game }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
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
        let changes = vec![
            Change {
                path: "skse64_loader.exe".into(),
                bytes: b"synthetic loader; never launched".to_vec(),
            },
            Change {
                path: "Data/SKSE/Plugins/nosblox.dll".into(),
                bytes: b"synthetic package bytes; never executed".to_vec(),
            },
        ];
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
        let store = nosblox_core::trust::TrustStore::new(&self.data).unwrap();
        let collected = nosblox_core::reports::collect_plan(
            &self.data,
            &plan,
            Some(&changes),
            &nosblox_core::reports::Options::default(),
        );
        for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() {
            store.approve(&required.artifact, true).unwrap();
        }
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")])
            .unwrap()
            .install(plan, &changes)
            .unwrap();
    }
    fn vanish(&self) {
        fs::remove_file(self.game.join("SkyrimSE.exe")).unwrap();
        fs::remove_file(self.game.join("original.ini")).unwrap();
        fs::remove_file(self.game.join("Data/Skyrim.esm")).unwrap();
        fs::remove_file(self.root.join("steam/steamapps/appmanifest_489830.acf")).unwrap();
    }
    fn reinstall(&self, exe: &[u8]) {
        fs::write(self.root.join("steam/steamapps/appmanifest_489830.acf"),b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }").unwrap();
        fs::write(self.game.join("SkyrimSE.exe"), exe).unwrap();
        fs::write(self.game.join("original.ini"), b"original settings").unwrap();
        fs::write(self.game.join("Data/Skyrim.esm"), b"synthetic master").unwrap();
    }
    fn tree(&self) -> Vec<String> {
        fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.is_dir() {
                    out.push(format!("{rel}/"));
                    walk(base, &path, out);
                } else {
                    out.push(rel);
                }
            }
        }
        let mut out = Vec::new();
        if self.game.exists() {
            walk(&self.game, &self.game, &mut out);
        }
        out.sort();
        out
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn json(out: &Output) -> serde_json::Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn ledger_bytes(f: &Fixture) -> Vec<u8> {
    fs::read(f.data.join("ledgers/skycraft.json")).unwrap()
}

const BASELINE: [&str; 4] = ["Data/", "Data/Skyrim.esm", "SkyrimSE.exe", "original.ini"];

#[test]
fn a_vanished_game_refuses_repair_and_uninstall_and_writes_nothing() {
    let f = Fixture::new();
    f.deploy();
    f.vanish();
    // The launch-path check refuses a missing executable with its own code.
    let engine = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")]).unwrap();
    let refused = engine.verify("skycraft", false).unwrap_err().to_string();
    assert!(
        refused.starts_with("GAME_MISSING: SkyrimSE.exe is missing"),
        "{refused}"
    );
    // With the store manifest gone too, launch refuses at the installation check,
    // which names the missing executable and the remedy, not the update remedy.
    let out = f.run(&["launch", "skycraft", "--yes", "--json"]);
    let launch = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        launch.starts_with("INSTALLATION_AUTHORITY:") && launch.contains("SkyrimSE.exe is missing"),
        "{launch}"
    );
    assert!(!launch.contains("Re-plan"), "{launch}");
    let tree = f.tree();
    let ledger = ledger_bytes(&f);
    let status = json(&f.run(&["status", "--json"]));
    assert_eq!(status[0]["state"], "deployed");
    assert_eq!(status[0]["game_drift"], true);
    assert_eq!(status[0]["game_missing"], true);
    let drift = status[0]["drift_error"].as_str().unwrap();
    assert!(
        drift.starts_with("GAME_MISSING: SkyrimSE.exe is missing"),
        "{drift}"
    );
    assert!(
        drift.contains("Reinstall the game in the same folder"),
        "{drift}"
    );
    // RV2: the quick verify no longer calls this a healthy deployment.
    let out = f.run(&["verify", "skycraft"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with(
            "GAME_FILES_MISSING: 3 of 3 game files recorded before install are missing"
        ),
        "{err}"
    );
    assert_eq!(f.tree(), tree, "verify changed the game folder");
    assert_eq!(ledger_bytes(&f), ledger, "verify changed the ledger");
    for args in [
        &["repair", "skycraft", "--json"][..],
        &["uninstall", "skycraft", "--yes", "--json"][..],
    ] {
        let out = f.run(args);
        assert!(!out.status.success(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.starts_with("INSTALLATION_AUTHORITY:"),
            "{args:?}: {err}"
        );
        assert!(
            err.contains("SkyrimSE.exe is missing from the game folder")
                && err.contains("Reinstall the game in the same folder"),
            "{args:?}: {err}"
        );
        assert_eq!(f.tree(), tree, "{args:?} changed the game folder");
        assert_eq!(ledger_bytes(&f), ledger, "{args:?} changed the ledger");
    }
}

#[test]
fn a_same_build_reinstall_lets_uninstall_restore_exactly() {
    let f = Fixture::new();
    f.deploy();
    f.vanish();
    f.reinstall(EXE);
    let status = json(&f.run(&["status", "--json"]));
    assert_eq!(
        (
            status[0]["state"].as_str(),
            status[0]["game_drift"].as_bool()
        ),
        (Some("deployed"), Some(false))
    );
    assert_eq!(status[0]["game_missing"], false);
    assert_eq!(json(&f.run(&["verify", "skycraft"]))["state"], "deployed");
    let restored = json(&f.run(&["uninstall", "skycraft", "--yes", "--json"]));
    assert_eq!(restored["state"], "restored");
    assert_eq!(f.tree(), BASELINE);
    assert_eq!(
        json(&f.run(&["verify", "skycraft", "--full"]))["state"],
        "restored"
    );
}

#[test]
fn a_newer_build_reinstall_is_drift_and_uninstall_still_restores_and_keeps_it() {
    let newer = b"synthetic executable, a newer game build";
    let f = Fixture::new();
    f.deploy();
    f.vanish();
    f.reinstall(newer);
    let status = json(&f.run(&["status", "--json"]));
    assert_eq!(
        (
            status[0]["state"].as_str(),
            status[0]["game_drift"].as_bool()
        ),
        (Some("deployed"), Some(true))
    );
    assert_eq!(status[0]["game_missing"], false);
    assert!(status[0]["drift_error"].is_null());
    let restored = json(&f.run(&["uninstall", "skycraft", "--yes", "--json"]));
    assert_eq!(restored["state"], "restored");
    assert_eq!(f.tree(), BASELINE);
    assert_eq!(fs::read(f.game.join("SkyrimSE.exe")).unwrap(), newer);
    assert_eq!(json(&f.run(&["verify", "skycraft"]))["state"], "restored");
}

#[test]
fn one_missing_game_file_fails_the_quick_verify_and_a_gone_folder_names_the_remedy() {
    let f = Fixture::new();
    f.deploy();
    fs::remove_file(f.game.join("Data/Skyrim.esm")).unwrap();
    let out = f.run(&["verify", "skycraft"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.starts_with("GAME_FILES_MISSING: 1 of 3 game files recorded before install are missing (first: Data/Skyrim.esm)"),
        "{err}"
    );
    assert!(
        err.contains("If you removed them yourself this is expected"),
        "{err}"
    );
    // The executable is still there: not a missing game, and the launch-path check
    // (no listing) still passes, so a stray deleted file does not block Play.
    let status = json(&f.run(&["status", "--json"]));
    assert_eq!(status[0]["game_missing"], false);
    let engine = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")]).unwrap();
    assert!(engine.verify("skycraft", false).is_ok());
    assert!(engine.verify_command("skycraft", false).is_err());
    let keys = |v: &serde_json::Value| {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    let ready_keys = keys(&status[0]);
    fs::remove_dir_all(&f.game).unwrap();
    fs::remove_file(f.root.join("steam/steamapps/appmanifest_489830.acf")).unwrap();
    // `status` still lists the package, with the same members, instead of failing.
    let status = json(&f.run(&["status", "--json"]));
    assert_eq!(status.as_array().unwrap().len(), 1);
    assert_eq!(keys(&status[0]), ready_keys);
    assert_eq!(status[0]["state"], "deployed");
    assert_eq!(status[0]["game_missing"], true);
    assert_eq!(status[0]["evidence"], serde_json::Value::Null);
    assert!(
        status[0]["drift_error"]
            .as_str()
            .unwrap()
            .starts_with("GAME_FOLDER_MISSING: The game folder recorded for skycraft is not there")
    );
    let human = json(&f.run(&["status"]));
    assert!(
        human[0]["error"]
            .as_str()
            .unwrap()
            .starts_with("GAME_FOLDER_MISSING:")
    );
    let out = f.run(&["uninstall", "skycraft", "--yes", "--json"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.starts_with("GAME_FOLDER_MISSING: The game folder recorded for skycraft is not there")
            && err.contains("a drive that is not connected, connect it")
            && err.contains("reinstall it in the same folder"),
        "{err}"
    );
    assert!(!f.game.exists());
}

#[test]
fn launch_with_only_the_game_executable_gone_says_game_missing_not_update() {
    let f = Fixture::new();
    f.deploy();
    // The store manifest stays, so the installation is still detected; before RV2
    // the drift check called this a game update ("Re-plan for the current game version").
    fs::remove_file(f.game.join("SkyrimSE.exe")).unwrap();
    let tree = f.tree();
    let ledger = ledger_bytes(&f);
    let out = f.run(&["launch", "skycraft", "--yes", "--json"]);
    let launch = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        launch.starts_with("GAME_MISSING: SkyrimSE.exe is missing"),
        "{launch}"
    );
    assert!(!launch.contains("Re-plan"), "{launch}");
    assert_eq!(f.tree(), tree, "launch changed the game folder");
    assert_eq!(ledger_bytes(&f), ledger, "launch changed the ledger");
}

#[test]
fn rv3_verify_and_repair_of_every_package_name_the_one_whose_folder_is_gone() {
    let f = Fixture::new();
    f.deploy();
    fs::remove_dir_all(&f.game).unwrap();
    fs::remove_file(f.root.join("steam/steamapps/appmanifest_489830.acf")).unwrap();
    let ledger = ledger_bytes(&f);
    // `verify` with no id lists the packages from `status` and names the failing one.
    let out = f.run(&["verify"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.starts_with("skycraft: GAME_FOLDER_MISSING:"), "{err}");
    assert!(
        err.contains("GAME_FOLDER_MISSING: 1 of 1 packages failed; each is listed above"),
        "{err}"
    );
    // A deployed ledger needs no repair, so `repair` with no id has nothing to do.
    let out = f.run(&["repair", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        ledger_bytes(&f),
        ledger,
        "verify or repair changed the ledger"
    );
}

#[test]
fn rv3_a_case_only_rename_is_reported_because_uninstall_compares_names_exactly() {
    let f = Fixture::new();
    f.deploy();
    let probe = f.game.join("Data/CASEPROBE");
    fs::write(&probe, b"probe").unwrap();
    let insensitive = f.game.join("Data/caseprobe").exists();
    fs::remove_file(&probe).unwrap();
    fs::rename(f.game.join("Data/Skyrim.esm"), f.game.join("Data/tmp.esm")).unwrap();
    fs::rename(f.game.join("Data/tmp.esm"), f.game.join("Data/skyrim.esm")).unwrap();
    // Uninstall compares names exactly too, so a passing check keeps meaning that
    // the folder can be restored (the probe only shows which kind of folder this is).
    let _ = insensitive;
    let out = f.run(&["verify", "skycraft"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with("GAME_FILES_MISSING: 1 of 3 game files recorded before install are missing (first: Data/Skyrim.esm)"),
        "{err}"
    );
}

#[cfg(unix)]
#[test]
fn rv3_a_listing_failure_says_what_it_is_and_changes_nothing() {
    let f = Fixture::new();
    f.deploy();
    // A named pipe added after install is not a file nosblox lists.
    let made = Command::new("mkfifo")
        .arg(f.game.join("Data/added.pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    let ledger = ledger_bytes(&f);
    let out = f.run(&["verify", "skycraft"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.starts_with(
            "GAME_FILES_UNLISTED: The game folder could not be listed to check its files ("
        ) && err.contains("nosblox changed nothing"),
        "{err}"
    );
    assert_eq!(ledger_bytes(&f), ledger);
}

#[test]
fn a_gone_folder_after_removal_gets_no_remove_step() {
    let f = Fixture::new();
    f.deploy();
    assert_eq!(
        json(&f.run(&["uninstall", "skycraft", "--yes", "--json"]))["state"],
        "restored"
    );
    fs::remove_dir_all(&f.game).unwrap();
    assert_eq!(json(&f.run(&["status", "--json"]))[0]["state"], "restored");
    let out = f.run(&["verify", "skycraft"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.starts_with("GAME_FOLDER_MISSING:")
            && err.contains("The package was already removed")
            && !err.contains("remove the package"),
        "{err}"
    );
}

#[path = "../../nosblox-core/tests/test_paths.rs"]
mod test_paths;
