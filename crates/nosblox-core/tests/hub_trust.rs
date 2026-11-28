//! Bundled catalog revocations (HX9) through the same gate as the local blocklist:
//! they block install, approval and launch of that exact hash and leave uninstall
//! restoring exactly. Its own test binary, because the catalog binding is once per
//! process. Synthetic catalog, bytes and Skyrim folder in a temp dir.
use nosblox_core::deploy::{self, Change, Engine, PlanRequest, State};
use nosblox_core::trust::{NativeArtifact, TrustStore, use_bundled_catalog};
use nosblox_core::util;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const MODIFIED: &[u8] = b"synthetic modified settings";

fn manifest(revoked: &str) -> Value {
    let mut value: Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    value["repo"] = "https://example.test/fixture/mod".into();
    value["creator"] = "Fixture author".into();
    for provenance in value["provenance"].as_array_mut().unwrap() {
        provenance["source_repo"] = "https://example.test/fixture/mod".into();
        provenance["source_url"] = "https://example.test/fixture/mod/releases".into();
    }
    let hashes = [revoked.to_owned(), "2".repeat(64), "3".repeat(64)];
    for (artifact, sha) in value["artifacts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(hashes)
    {
        artifact["sha256"] = sha.into();
        artifact["source_url"] = "https://example.test/fixture/files".into();
    }
    value
}

struct Setup {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
    catalog: PathBuf,
}
impl Setup {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-hub-trust-{}", util::unique_id()));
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
        let setup = Self {
            root,
            data,
            game,
            catalog,
        };
        setup.write_catalog(false);
        setup
    }
    fn write(&self, rel: &str, value: &Value) {
        let path = self.catalog.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }
    /// SkyCraft-shaped synthetic entry whose first artifact pin is the hash the
    /// deployment writes; `revoked` adds a bundled revocation of that hash.
    fn write_catalog(&self, revoked: bool) {
        let hash = util::sha256(MODIFIED);
        let manifest = manifest(&hash);
        self.write("manifests/skycraft.json", &manifest);
        self.write(
            "registry/catalog/index.json",
            &json!({"schema": "nosblox-catalog/v1", "entries": ["skycraft"]}),
        );
        let artifacts: Vec<Value> = manifest["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| json!({"id": a["id"], "sha256": a["sha256"]}))
            .collect();
        let mut entry = json!({
            "schema": "nosblox-catalog-entry/v1", "id": "skycraft", "display_kind": "mod-package",
            "title": "Fixture", "summary": "Synthetic.", "platforms": ["windows"],
            "current": "0.1.2",
            "releases": [{"version": "0.1.2", "state": "listed", "manifest": "manifests/skycraft.json",
                "artifacts": artifacts, "pinned_by": "Fixture curator", "pinned_on": "2026-11-19",
                "evidence": "Synthetic test record."}],
        });
        let revocations = self
            .catalog
            .join("registry/catalog/skycraft/revocations.json");
        if revoked {
            entry.as_object_mut().unwrap().remove("current");
            entry["releases"][0]["state"] = "revoked".into();
            self.write(
                "registry/catalog/skycraft/revocations.json",
                &json!({"schema": "nosblox-catalog-revocations/v1", "revocations": [
                    {"sha256": hash, "reason": "Synthetic bundled revocation.", "on": "2026-11-19", "by": "Fixture curator"}
                ]}),
            );
        } else if revocations.exists() {
            fs::remove_file(revocations).unwrap();
        }
        self.write("registry/catalog/skycraft/entry.json", &entry);
    }
    fn engine(&self) -> Engine {
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")]).unwrap()
    }
    fn plan(&self) -> (deploy::Plan, Vec<Change>) {
        let changes = vec![
            Change {
                path: "original.ini".into(),
                bytes: MODIFIED.to_vec(),
            },
            Change {
                path: "added.ini".into(),
                bytes: b"synthetic addition".to_vec(),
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
        (plan, changes)
    }
    fn assert_original(&self) {
        assert_eq!(
            fs::read(self.game.join("original.ini")).unwrap(),
            b"original settings"
        );
        assert!(!self.game.join("added.ini").exists());
    }
}
impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn revoked(result: nosblox_core::Result<impl std::fmt::Debug>) {
    let error = result.unwrap_err();
    assert_eq!(error.code, "REVOKED_HASH", "{error}");
    assert!(
        error.message.contains("revoked by the nosblox catalog"),
        "{error}"
    );
    assert!(
        error.message.contains("Synthetic bundled revocation."),
        "{error}"
    );
}

#[test]
fn bundled_revocation_blocks_install_approval_and_launch_and_uninstall_still_restores_exactly() {
    let setup = Setup::new();
    use_bundled_catalog(&setup.catalog);
    let hash = util::sha256(MODIFIED);
    let store = TrustStore::new(&setup.data).unwrap();

    // Negative control: without the revocation the same plan installs.
    let (plan, changes) = setup.plan();
    let ledger = setup.engine().install(plan, &changes).unwrap();
    assert_eq!(ledger.state, State::Deployed);
    setup
        .engine()
        .check_execution_approval(&ledger.plan)
        .unwrap();

    // The curator's record ships: launch and approval of that hash are blocked.
    setup.write_catalog(true);
    revoked(setup.engine().check_execution_approval(&ledger.plan));
    revoked(store.check_hashes(std::slice::from_ref(&hash)));
    revoked(store.approve(
        &NativeArtifact {
            name: "fixture.dll".into(),
            size: MODIFIED.len() as u64,
            sha256: hash.clone(),
            source: "https://example.test/fixture/files".into(),
        },
        true,
    ));
    store.check_hashes(&["4".repeat(64)]).unwrap();

    // Uninstall and restore stay available and restore exactly.
    let restored = setup.engine().uninstall("skycraft").unwrap();
    assert_eq!(restored.state, State::Restored);
    setup.assert_original();
    setup.engine().verify("skycraft", true).unwrap();

    // A new install of the revoked hash is refused before any game write.
    let (plan, changes) = setup.plan();
    revoked(setup.engine().install(plan, &changes));
    setup.assert_original();

    // An invalid shipped catalog refuses inside the gate (fail closed) ...
    fs::write(
        setup.catalog.join("registry/catalog/skycraft/entry.json"),
        b"{}",
    )
    .unwrap();
    assert_eq!(
        store.check_hashes(&["4".repeat(64)]).unwrap_err().code,
        "INVALID_CATALOG"
    );
    // ... and once the record is withdrawn the same plan installs again.
    setup.write_catalog(false);
    let (plan, changes) = setup.plan();
    setup.engine().install(plan, &changes).unwrap();
    setup.engine().uninstall("skycraft").unwrap();
    setup.assert_original();
}

#[path = "test_paths.rs"]
mod test_paths;
