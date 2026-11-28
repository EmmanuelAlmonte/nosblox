mod curator_support;
mod release_fixture;
use curator_support::*;
use nosblox_core::{catalog::Package, curator, hub, ports::release, util};
use serde_json::{Value, json};
use std::fs;
#[test]
fn fix6_view_covers_user_files_and_older_installed_pins_without_paths() {
    let r = release_fixture::Fixture::new("curator-view");
    let old_archive = release_fixture::release_zip(&[]);
    let mut old_value = r.manifest_value("fixture-port", &old_archive, "zip", &[]);
    old_value["version"] = "0.9.0".into();
    let old = Package::from_value(old_value.clone()).unwrap();
    r.cache(&old, &old_archive);
    release::setup(&old, &r.data).unwrap();
    let new_archive = release_fixture::release_zip(&[("note.txt", b"new pin")]);
    let new = r.package("fixture-port", &new_archive, &[]);
    r.list(&["fixture-port"]);
    let folder = r.catalog.join("registry/catalog/fixture-port");
    fs::create_dir_all(folder.join("pins")).unwrap();
    fs::write(
        folder.join("pins/old.json"),
        serde_json::to_vec(&old_value).unwrap(),
    )
    .unwrap();
    let mut entry: Value = util::read_json(&folder.join("entry.json")).unwrap();
    let mut old_pin = entry["releases"][0].clone();
    old_pin["version"] = "0.9.0".into();
    old_pin["manifest"] = "registry/catalog/fixture-port/pins/old.json".into();
    old_pin["artifacts"][0]["sha256"] = old.release.as_ref().unwrap().artifacts[0]
        .sha256
        .clone()
        .into();
    entry["releases"].as_array_mut().unwrap().push(old_pin);
    fs::write(
        folder.join("entry.json"),
        serde_json::to_vec(&entry).unwrap(),
    )
    .unwrap();
    fs::write(
        r.catalog.join("registry/catalog/curators.json"),
        serde_json::to_vec(&root()).unwrap(),
    )
    .unwrap();
    let old_hash = old.release.as_ref().unwrap().artifacts[0].sha256.clone();
    let user_hash = new.user_files[0].accepted[0].sha256.clone();
    let events = [&old_hash, &user_hash].map(|h| {
        signed(
            1,
            1985,
            tags("revoked", h, "https://example.test/fixture"),
            "Withdrawn.",
            NOW,
        )
    });
    fs::write(
        r.data.join(curator::STORE),
        serde_json::to_vec(&records(events.into())).unwrap(),
    )
    .unwrap();
    let view = hub::show_view_with_records(&r.catalog, "fixture-port", Some(&r.data), NOW).unwrap();
    for hash in [&old_hash, &user_hash] {
        let row = view["known_files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["sha256"] == *hash)
            .unwrap();
        assert!(!row["records"]["revocations"].as_array().unwrap().is_empty());
        assert!(row.get("filename").is_none());
    }
    assert_eq!(
        view["current_pin"]["artifacts"][0]["records"]["revocations"],
        json!([])
    );
    assert!(view["pins"].as_array().unwrap().iter().any(|pin| {
        pin["version"] == "0.9.0"
            && !pin["artifacts"][0]["records"]["revocations"]
                .as_array()
                .unwrap()
                .is_empty()
    }));
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains(r.data.to_str().unwrap())
    );
}
