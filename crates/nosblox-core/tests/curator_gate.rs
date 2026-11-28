//! Separate binary: the process-wide catalog binding is set exactly once.
mod curator_support;
mod port_fixture;
mod release_fixture;
use curator_support::*;
use nosblox_core::{
    curator,
    deploy::Engine,
    ports::{release, remove, runtime, session},
    trust::{self, TrustStore},
    util,
};
use std::fs;
#[test]
fn va41_port_prepare_launch_release_play_and_removal_on_both_platforms() {
    let f = Fixture::new();
    trust::use_bundled_catalog(&f.catalog);
    let c = f.load();
    for (key, blocked) in [(3, false), (2, false), (4, true)] {
        let event = signed(
            key,
            1985,
            tags("revoked", &f.hash, &f.url),
            "Withdrawn.",
            NOW,
        );
        fs::write(
            f.data.join(curator::STORE),
            serde_json::to_vec(&records(vec![event])).unwrap(),
        )
        .unwrap();
        let checked = curator::check_gate(Some(&f.catalog), &f.data, std::slice::from_ref(&f.hash));
        let trust = TrustStore::new(&f.data)
            .unwrap()
            .check_hashes(std::slice::from_ref(&f.hash));
        if blocked {
            assert_eq!(checked.unwrap_err().code, "REVOKED_HASH");
            assert_eq!(trust.unwrap_err().code, "REVOKED_HASH");
        } else {
            checked.unwrap();
            trust.unwrap();
        }
    }
    fs::remove_file(f.data.join(curator::STORE)).unwrap();

    let p = port_fixture::Setup::new("curator-port");
    p.build();
    p.approve();
    let record = runtime::verify_record(&p.data, &p.package).unwrap();
    let hash = record.outputs[0].sha256.clone();
    let event = signed(
        1,
        1985,
        tags("revoked", &hash, &f.url),
        "Withdrawn output.",
        NOW,
    );
    let engine = Engine::with_steam_roots(&p.data, Vec::new()).unwrap();
    curator::import(&engine, &c, &records(vec![event]), NOW).unwrap();
    // The view has no artifact/filename for source-built port outputs.
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for rel in [
        "manifests/bo2rust.json",
        "registry/catalog/bo2rust/entry.json",
    ] {
        f.write(rel, &util::read_json(&repo.join(rel)).unwrap());
    }
    f.write(
        "registry/catalog/index.json",
        &serde_json::json!({"schema":"nosblox-catalog/v1","entries":["skycraft","bo2rust"]}),
    );
    let view = nosblox_core::hub::show_view_with_records(&f.catalog, "bo2rust", Some(&p.data), NOW)
        .unwrap();
    let row = view["known_files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["sha256"] == hash)
        .unwrap();
    assert!(!row["records"]["revocations"].as_array().unwrap().is_empty());

    assert_eq!(
        runtime::missing_approvals(&p.data, &p.package, &record)
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    assert_eq!(
        runtime::approve(&p.data, &p.package, &record, true)
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    assert_eq!(
        runtime::check_launch(&p.data, &p.package).unwrap_err().code,
        "REVOKED_HASH"
    );
    assert_eq!(
        TrustStore::new(&p.data)
            .unwrap()
            .check_hashes(&[hash])
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    assert_eq!(
        session::stop(&p.package, &p.data).unwrap_err().code,
        "SESSION_NOT_RUNNING"
    );
    remove::remove(&p.package, &p.data, false).unwrap();
    p.build();
    fs::write(p.data.join(curator::STORE), b"damaged").unwrap();
    assert_eq!(
        runtime::check_launch(&p.data, &p.package).unwrap_err().code,
        "INVALID_CURATOR_RECORDS"
    );
    assert_eq!(
        session::stop(&p.package, &p.data).unwrap_err().code,
        "SESSION_NOT_RUNNING"
    );
    remove::remove(&p.package, &p.data, false).unwrap();
    for corrupt in [false, true] {
        let r = release_fixture::Fixture::new("curator-release");
        let archive = release_fixture::release_zip(&[]);
        let package = r.package("fixture-release", &archive, &[]);
        r.cache(&package, &archive);
        release::setup(&package, &r.data).unwrap();
        let hash = package.release.as_ref().unwrap().artifacts[0]
            .sha256
            .clone();
        let e = signed(
            1,
            1985,
            tags("revoked", &hash, &f.url),
            "Withdrawn archive.",
            NOW,
        );
        let engine = Engine::with_steam_roots(&r.data, Vec::new()).unwrap();
        curator::import(&engine, &c, &records(vec![e]), NOW).unwrap();
        let updates = nosblox_core::hub::updates(&f.catalog, &engine).unwrap();
        assert_eq!(updates["items"][0]["status"], "installed-pin-revoked");
        if corrupt {
            fs::write(r.data.join(curator::STORE), b"damaged").unwrap();
        }
        assert_eq!(
            release::plan_play(&package, &r.data, release::PlayOptions::default())
                .unwrap_err()
                .code,
            if corrupt {
                "INVALID_CURATOR_RECORDS"
            } else {
                "REVOKED_HASH"
            }
        );
        assert_eq!(
            release::stop(&package, &r.data).unwrap_err().code,
            "SESSION_NOT_RUNNING"
        );
        release::remove(&package, &r.data).unwrap();
    }
    let engine = Engine::with_steam_roots(&f.data, Vec::new()).unwrap();
    curator::import(&engine, &c, &records(vec![f.event("revoked")]), NOW).unwrap();
    assert_eq!(
        TrustStore::new(&f.data)
            .unwrap()
            .check_hashes(std::slice::from_ref(&f.hash))
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    fs::write(f.data.join(curator::STORE), b"bad").unwrap();
    assert_eq!(
        TrustStore::new(&f.data)
            .unwrap()
            .check_hashes(&[])
            .unwrap_err()
            .code,
        "INVALID_CURATOR_RECORDS"
    );
}
