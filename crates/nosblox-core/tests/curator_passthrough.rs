#![cfg(windows)]
mod curator_support;
use curator_support::*;
use nosblox_core::{
    curator,
    deploy::Engine,
    trust::{self, TrustStore},
};
use std::fs;
#[cfg(windows)]
#[test]
fn va40_passthrough_revocation_and_tamper_leave_uninstall_and_rollback_usable() {
    use nosblox_core::deploy::{self, Change, PlanRequest};
    let bound = Fixture::new();
    trust::use_bundled_catalog(&bound.catalog);
    for corrupt in [false, true] {
        let f = Fixture::new();
        let game = f.base.join("steam/steamapps/common/FixtureSkyrim");
        fs::create_dir_all(&game).unwrap();
        fs::write(
            f.base.join("steam/steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Fixture\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(game.join("SkyrimSE.exe"), b"fixture game").unwrap();
        fs::write(game.join("original.ini"), b"original").unwrap();
        let baseline = listing(&game);
        let baseline_tree = serde_json::to_value(deploy::snapshot(&game, true).unwrap()).unwrap();
        let changes = [
            Change {
                path: "original.ini".into(),
                bytes: b"modified".to_vec(),
            },
            Change {
                path: "loader.exe".into(),
                bytes: b"fixture loader".to_vec(),
            },
        ];
        let plan = deploy::plan(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: true,
            },
            &changes,
        )
        .unwrap();
        let store = TrustStore::new(&f.data).unwrap();
        for a in deploy::native_artifacts(&plan).unwrap() {
            store.approve(&a, true).unwrap();
        }
        let engine = Engine::with_steam_roots(&f.data, vec![f.base.join("steam")]).unwrap();
        engine.install(plan.clone(), &changes).unwrap();
        // A damaged store exercises the gate without a pinned key. Signed revocations are
        // covered in va41; this branch uses a catalog explicitly through check_gate too.
        let revoked = nosblox_core::util::sha256(b"fixture loader");
        let e = signed(
            1,
            1985,
            tags("revoked", &revoked, &f.url),
            "Withdrawn.",
            NOW,
        );
        curator::import(&engine, &f.load(), &records(vec![e]), NOW).unwrap();
        assert_eq!(
            curator::check_gate(Some(&f.catalog), &f.data, &[revoked])
                .unwrap_err()
                .code,
            "REVOKED_HASH"
        );
        if corrupt {
            fs::write(f.data.join(curator::STORE), b"damaged").unwrap();
        }
        let expected = if corrupt {
            "INVALID_CURATOR_RECORDS"
        } else {
            "REVOKED_HASH"
        };
        assert_eq!(
            engine.check_execution_approval(&plan).unwrap_err().code,
            expected
        );
        assert_eq!(engine.repair("skycraft", false).unwrap_err().code, expected);
        for a in deploy::native_artifacts(&plan).unwrap() {
            assert_eq!(store.approve(&a, true).unwrap_err().code, expected);
        }

        if corrupt {
            engine.repair("skycraft", true).unwrap();
        } else {
            engine.uninstall("skycraft").unwrap();
        }
        assert_eq!(
            engine.install(plan.clone(), &changes).unwrap_err().code,
            expected
        );
        assert_eq!(
            serde_json::to_value(deploy::snapshot(&game, true).unwrap()).unwrap(),
            baseline_tree
        );
        assert_eq!(listing(&game), baseline);
        engine.repair("skycraft", true).unwrap();
        assert_eq!(listing(&game), baseline);
    }
}
