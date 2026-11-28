//! `nosblox catalog list|show`, `nosblox updates` and the catalog gate (HX9, HX14).
//! Synthetic Skyrim folder, bytes and catalog records in temp dirs; the shipped
//! catalog is only read.
use nosblox_core::{
    deploy::{self, Change, Engine, PlanRequest},
    util,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Fixture {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
    catalog: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-hub-cli-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
        let catalog = root.join("catalog");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(
            root.join("steam/steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(
            game.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        fs::write(game.join("original.ini"), b"original settings").unwrap();
        // A catalog directory with the shipped manifests and SkyCraft's record.
        for rel in [
            "manifests/skycraft.json",
            "manifests/components.json",
            "registry/catalog/skycraft/entry.json",
        ] {
            let target = catalog.join(rel);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(repo().join(rel), target).unwrap();
        }
        let f = Self {
            root,
            data,
            game,
            catalog,
        };
        f.index(&["skycraft"]);
        f
    }
    fn write(&self, rel: &str, value: &Value) {
        let path = self.catalog.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }
    fn index(&self, ids: &[&str]) {
        self.write(
            "registry/catalog/index.json",
            &json!({"schema": "nosblox-catalog/v1", "entries": ids}),
        );
    }
    fn run(&self, catalog: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            .arg("--catalog-dir")
            .arg(catalog)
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
                path: "original.ini".into(),
                bytes: b"synthetic modified settings".to_vec(),
            },
            Change {
                path: "skse64_loader.exe".into(),
                bytes: b"synthetic loader; never launched".to_vec(),
            },
        ];
        let plan = deploy::plan(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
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
    /// A second, revoked synthetic entry whose pinned release names `sha256`.
    fn revoked_tool(&self, sha256: &str) {
        let history: Vec<Value> = ["candidate", "evaluated", "pinned", "listed", "revoked"]
            .iter()
            .map(|s| json!({"state": s, "on": "2026-11-19", "by": "Fixture curator"}))
            .collect();
        self.write(
            "manifests/fixture-tool.json",
            &json!({
                "schema_version": 2, "id": "fixture-tool", "version": "1.0.0", "kind": "port",
                "entry_kind": "source-port", "title": "Fixture Tool", "summary": "Synthetic.",
                "licence_spdx": "MIT", "platforms": ["windows"], "creator": "Fixture author",
                "repo": "https://example.test/fixture/tool", "license": "MIT",
                "notices": ["Synthetic test entry."],
                "provenance": [{"source_repo": "https://example.test/fixture/tool", "commit": "a".repeat(40),
                    "licence_identifier": "MIT", "notices_path": "LICENSE",
                    "source_url": "https://example.test/fixture/tool/releases", "checked_on": "2026-11-19",
                    "note": "Synthetic test record."}],
                "status": {"works": [], "missing": []},
                "requires": {"games": [], "components": [], "accounts": []},
                "artifacts": [], "runtimeDownloads": false,
                "release": {"execution": "pinned-release",
                    "artifacts": [{"id": "win", "filename": "fixture-tool.zip", "size": 32, "sha256": sha256,
                        "source_url": "https://example.test/fixture/tool/win.zip", "checked_on": "2026-11-19",
                        "acquired_by": "Fixture curator", "acquisition": "direct", "format": "zip"}],
                    "run": [{"platform": "windows", "artifact": "win", "exe": "tool.exe", "args": []}]}
            }),
        );
        self.write(
            "registry/catalog/fixture-tool/entry.json",
            &json!({"schema": "nosblox-catalog-entry/v1", "id": "fixture-tool", "releases": [{
                "version": "1.0.0", "state": "revoked", "manifest": "manifests/fixture-tool.json",
                "artifacts": [{"id": "win", "sha256": sha256}], "pinned_by": "Fixture curator",
                "pinned_on": "2026-11-19", "evidence": "Synthetic test record.", "history": history}]}),
        );
        self.write(
            "registry/catalog/fixture-tool/revocations.json",
            &json!({"schema": "nosblox-catalog-revocations/v1", "revocations": [{"sha256": sha256,
                "reason": "Synthetic bundled revocation.", "on": "2026-11-19", "by": "Fixture curator"}]}),
        );
        self.index(&["skycraft", "fixture-tool"]);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn stdout_json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn catalog_list_and_show_give_the_listing_and_bare_catalog_is_unchanged() {
    let f = Fixture::new();
    let list = stdout_json(&f.run(&repo(), &["catalog", "list", "--json"]));
    assert_eq!(list["schema"], "nosblox-catalog-view/v1");
    let entries = list["entries"].as_array().unwrap();
    let ids: Vec<_> = entries.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["skycraft", "bo2rust"]);
    for entry in entries {
        for key in [
            "title",
            "summary",
            "entry_kind",
            "data_model",
            "platforms",
            "licence",
            "repository",
            "state",
            "installable",
            "current_pin",
            "pins",
            "pending_updates",
        ] {
            assert!(entry.get(key).is_some(), "{key} missing");
        }
        assert_eq!(entry["state"], "listed");
    }
    let show = stdout_json(&f.run(&repo(), &["catalog", "show", "skycraft", "--json"]));
    assert_eq!(show["id"], "skycraft");
    assert_eq!(
        show["current_pin"]["artifacts"].as_array().unwrap().len(),
        3
    );
    let text = f.run(&repo(), &["catalog", "show", "skycraft"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("Not reviewed"));
    let missing = f.run(&repo(), &["catalog", "show", "nope", "--json"]);
    assert!(
        stderr(&missing).starts_with("UNKNOWN_ENTRY"),
        "{}",
        stderr(&missing)
    );
    // `catalog` and `catalog <id>` keep printing the raw manifests, byte for byte.
    let read = |id: &str| -> Value {
        serde_json::from_slice(&fs::read(repo().join(format!("manifests/{id}.json"))).unwrap())
            .unwrap()
    };
    let bare = f.run(&repo(), &["catalog"]);
    assert!(bare.status.success());
    let expected =
        serde_json::to_string_pretty(&json!([read("skycraft"), read("bo2rust")])).unwrap();
    assert_eq!(
        String::from_utf8(bare.stdout).unwrap(),
        format!("{expected}\n")
    );
    let one = f.run(&repo(), &["catalog", "bo2rust"]);
    let expected = serde_json::to_string_pretty(&read("bo2rust")).unwrap();
    assert_eq!(
        String::from_utf8(one.stdout).unwrap(),
        format!("{expected}\n")
    );
}

#[test]
fn updates_json_reports_what_is_installed_against_the_catalog() {
    let f = Fixture::new();
    let empty = stdout_json(&f.run(&repo(), &["updates", "--json"]));
    assert_eq!(empty["schema"], "nosblox-updates/v1");
    assert_eq!(empty["items"], json!([]));
    f.deploy();
    let value = stdout_json(&f.run(&repo(), &["updates", "--json"]));
    let item = &value["items"][0];
    assert_eq!(item["entry"], "skycraft");
    // The synthetic deployment's version is not a pin the catalog knows.
    assert_eq!(item["status"], "installed-pin-unknown", "{item}");
    assert_eq!(item["installed"]["source"], "deployment-ledger");
    assert_eq!(item["current_pin"]["version"], "0.1.2");
    let text = f.run(&repo(), &["updates"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("installed-pin-unknown"));
}

#[test]
fn a_bundled_revocation_blocks_launch_and_uninstall_still_restores_exactly() {
    let f = Fixture::new();
    f.deploy();
    let loader = util::sha256_file(&f.game.join("skse64_loader.exe")).unwrap();
    f.revoked_tool(&loader);
    let catalog = f.catalog.clone();
    let shown = stdout_json(&f.run(&catalog, &["catalog", "show", "fixture-tool", "--json"]));
    assert_eq!(shown["state"], "revoked");
    assert_eq!(
        shown["pins"][0]["artifacts"][0]["revocation"]["reason"],
        "Synthetic bundled revocation."
    );
    // Without the loader's approval nothing can be launched in either run; the
    // revocation check comes before the approval check.
    fs::remove_file(f.data.join("approvals").join(format!("{loader}.json"))).unwrap();
    // SkyCraft launch checks require Windows Job Objects; catalog/restore stay portable.
    #[cfg(windows)]
    {
        let launch = f.run(&catalog, &["launch", "skycraft", "--yes"]);
        assert!(!launch.status.success());
        assert!(
            stderr(&launch).contains("REVOKED_HASH"),
            "{}",
            stderr(&launch)
        );
        assert!(stderr(&launch).contains("Synthetic bundled revocation."));
        assert!(!f.data.join("sessions").exists());
        // Negative control: the repository catalog revokes nothing, so the same launch
        // passes the revocation check and stops at the missing approval.
        let control = f.run(&repo(), &["launch", "skycraft", "--yes"]);
        assert!(
            stderr(&control).contains("CONFIRMATION_REQUIRED"),
            "{}",
            stderr(&control)
        );
        assert!(!f.data.join("sessions").exists());
    }
    let uninstall = f.run(&catalog, &["uninstall", "skycraft", "--yes"]);
    assert!(uninstall.status.success(), "{}", stderr(&uninstall));
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    assert!(
        f.run(&catalog, &["verify", "skycraft", "--full"])
            .status
            .success()
    );
}

#[test]
fn entries_that_are_not_listed_cannot_be_installed_or_launched() {
    let f = Fixture::new();
    f.deploy();
    let catalog = f.catalog.clone();
    // Revoke SkyCraft's own pin in the temp catalog.
    let sky = "registry/catalog/skycraft/entry.json";
    let mut entry: Value = serde_json::from_slice(&fs::read(catalog.join(sky)).unwrap()).unwrap();
    entry.as_object_mut().unwrap().remove("current");
    entry["releases"][0]["state"] = "revoked".into();
    entry["releases"][0]["revocation"] =
        json!({"reason": "Synthetic reason.", "on": "2026-11-19", "by": "Fixture curator"});
    f.write(sky, &entry);
    for args in [
        &["install", "skycraft", "--yes", "--json"][..],
        &["launch", "skycraft", "--yes"][..],
        &["fetch", "skycraft", "--expect-plan", "x", "--json"][..],
    ] {
        let output = f.run(&catalog, args);
        assert!(
            stderr(&output).starts_with("NOT_LISTED"),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    let shown = stdout_json(&f.run(&catalog, &["catalog", "show", "skycraft", "--json"]));
    assert_eq!(shown["state"], "revoked");
    assert_eq!(
        shown["pins"][0]["revocation"]["reason"],
        "Synthetic reason."
    );
    let updates = stdout_json(&f.run(&catalog, &["updates", "--json"]));
    assert_eq!(updates["items"][0]["status"], "installed-pin-unknown");
    // Uninstall is never gated.
    let uninstall = f.run(&catalog, &["uninstall", "skycraft", "--yes"]);
    assert!(uninstall.status.success(), "{}", stderr(&uninstall));
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    // Not in the catalog at all.
    let output = f.run(&catalog, &["install", "nope", "--yes", "--json"]);
    assert!(
        stderr(&output).starts_with("NOT_LISTED"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn repair_rollback_under_a_bundled_revocation_restores_exactly() {
    let f = Fixture::new();
    f.deploy();
    let loader = util::sha256_file(&f.game.join("skse64_loader.exe")).unwrap();
    f.revoked_tool(&loader);
    // An interrupted deployment of the revoked hash.
    let ledger_path = f.data.join("ledgers/skycraft.json");
    let mut ledger: Value = serde_json::from_slice(&fs::read(&ledger_path).unwrap()).unwrap();
    ledger["state"] = json!("applying");
    fs::write(&ledger_path, serde_json::to_vec(&ledger).unwrap()).unwrap();
    let repair = f.run(&f.catalog, &["repair", "skycraft", "--rollback", "--json"]);
    assert_eq!(stdout_json(&repair)["state"], "restored");
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    assert!(
        f.run(&f.catalog, &["verify", "skycraft", "--full"])
            .status
            .success()
    );
}

#[test]
fn a_broken_catalog_never_blocks_uninstall() {
    let f = Fixture::new();
    f.deploy();
    fs::write(
        f.catalog.join("registry/catalog/skycraft/entry.json"),
        b"{\"schema\": \"broken\"}",
    )
    .unwrap();
    // Gated commands refuse (fail closed) ...
    let launch = f.run(&f.catalog, &["launch", "skycraft", "--yes"]);
    assert!(
        stderr(&launch).starts_with("INVALID_CATALOG"),
        "{}",
        stderr(&launch)
    );
    // ... and uninstall restores exactly.
    let uninstall = f.run(&f.catalog, &["uninstall", "skycraft", "--yes"]);
    assert!(uninstall.status.success(), "{}", stderr(&uninstall));
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    assert!(
        f.run(&f.catalog, &["verify", "skycraft", "--full"])
            .status
            .success()
    );
}

#[path = "../../nosblox-core/tests/test_paths.rs"]
mod test_paths;
