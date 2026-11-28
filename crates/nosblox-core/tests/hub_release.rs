//! `hub::updates` over pinned releases set up on this PC (HX14 with HX11). A real
//! `release::setup` of synthetic archives in a temp data root, against a synthetic
//! catalog with two listed pins. `updates` only reads; nothing is downloaded.
mod release_fixture;

use nosblox_core::{deploy::Engine, hub, ports::release, util};
use release_fixture::{Fixture, release_zip};
use serde_json::{Value, json};
use std::{fs, path::Path, time::SystemTime};

const ID: &str = "fixture-release";

/// Every file and folder under `root`: relative path, size and modification time.
fn snapshot(root: &Path) -> Vec<(String, u64, SystemTime)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, u64, SystemTime)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::symlink_metadata(&path).unwrap();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if metadata.is_dir() {
                out.push((rel, 0, metadata.modified().unwrap()));
                walk(root, &path, out);
            } else {
                out.push((rel, metadata.len(), metadata.modified().unwrap()));
            }
        }
    }
    let mut out = vec![];
    walk(root, root, &mut out);
    out.sort();
    out
}

/// `hub::updates`, with the proof that it changed nothing under the data root.
fn updates(fixture: &Fixture) -> Value {
    let engine = Engine::with_steam_roots(&fixture.data, vec![]).unwrap();
    let before = snapshot(&fixture.data);
    let value = hub::updates(&fixture.catalog, &engine).unwrap();
    assert_eq!(snapshot(&fixture.data), before, "updates only reads");
    value
}

fn only_item(value: &Value) -> &Value {
    assert_eq!(value["items"].as_array().unwrap().len(), 1, "{value}");
    &value["items"][0]
}

fn listed_pin(version: &str, manifest: &str, sha256: &str) -> Value {
    let history: Vec<Value> = ["candidate", "evaluated", "pinned", "listed"]
        .iter()
        .map(|state| json!({"state": state, "on": "2026-11-19", "by": "Fixture curator"}))
        .collect();
    json!({
        "version": version, "state": "listed", "manifest": manifest,
        "artifacts": [{"id": "win", "sha256": sha256}],
        "pinned_by": "Fixture curator", "pinned_on": "2026-11-19",
        "evidence": "Synthetic test record.", "history": history,
    })
}

fn approve_step(digest: &str) -> Value {
    json!([{
        "order": 1, "command": "release",
        "args": ["approve", ID, "--expect-plan", digest, "--json"],
        "what": "Approve the unpacked files after the player agrees; `release plan` lists them with this digest.",
    }])
}

fn approve(fixture: &Fixture, package: &nosblox_core::catalog::Package) {
    let digest = release::plan(package, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    release::approve(package, &fixture.data, &digest, true).unwrap();
}

#[test]
fn updates_cover_pinned_release_set_ups_with_release_steps() {
    let fixture = Fixture::new("hub-release");
    let old = release_zip(&[]);
    let new = release_zip(&[("bin/extra.dll", b"synthetic new library")]);
    let (old_sha, new_sha) = (util::sha256(&old), util::sha256(&new));

    // 1.0.0 is the listed pin. Nothing is set up yet: nothing is reported.
    let v1 = fixture.manifest_value(ID, &old, "zip", &[]);
    let package_v1 = fixture.write_manifest(&v1);
    fixture.list(&[ID]);
    assert_eq!(updates(&fixture)["items"], json!([]));

    // Set up, not approved: the listed pin, with the approve step and its digest.
    fixture.cache(&package_v1, &old);
    release::setup(&package_v1, &fixture.data).unwrap();
    let value = updates(&fixture);
    assert_eq!(
        value["network"].as_str().unwrap().split(':').next(),
        Some("none")
    );
    let item = only_item(&value);
    assert_eq!(item["entry"], ID);
    assert_eq!(item["installed"]["source"], "pinned-release");
    assert_eq!(item["installed"]["version"], "1.0.0");
    assert_eq!(item["installed"]["sha256"], json!([old_sha]));
    assert_eq!(item["installed"]["pin_state"], "listed");
    assert_eq!(item["installed"]["other_builds"], json!([]));
    assert_eq!(item["status"], "up-to-date", "{item}");
    let digest = release::plan(&package_v1, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    assert_eq!(item["steps"], approve_step(&digest));
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("2 of its files still need your approval"),
        "{item}"
    );
    approve(&fixture, &package_v1);
    let value = updates(&fixture);
    let item = only_item(&value);
    assert_eq!(item["status"], "up-to-date");
    assert_eq!(item["steps"], json!([]));
    assert_eq!(item["message"], "1.0.0 is the listed pin.");

    // The curator lists 2.0.0: 1.0.0's manifest moves to pins/, 2.0.0 is current.
    let folder = fixture.catalog.join("registry/catalog").join(ID);
    fs::create_dir_all(folder.join("pins")).unwrap();
    fs::write(
        folder.join("pins/1.0.0.json"),
        serde_json::to_vec_pretty(&v1).unwrap(),
    )
    .unwrap();
    let mut v2 = fixture.manifest_value(ID, &new, "zip", &[]);
    v2["version"] = "2.0.0".into();
    let package_v2 = fixture.write_manifest(&v2);
    fs::write(
        folder.join("entry.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": "nosblox-catalog-entry/v1", "id": ID, "current": "2.0.0",
            "releases": [
                listed_pin("1.0.0", &format!("registry/catalog/{ID}/pins/1.0.0.json"), &old_sha),
                listed_pin("2.0.0", &format!("manifests/{ID}.json"), &new_sha),
            ],
        }))
        .unwrap(),
    )
    .unwrap();
    let value = updates(&fixture);
    let item = only_item(&value);
    assert_eq!(item["status"], "update-available", "{item}");
    assert_eq!(item["installed"]["version"], "1.0.0");
    assert_eq!(item["current_pin"]["version"], "2.0.0");
    assert_eq!(item["changed_artifacts"][0]["sha256"], new_sha.as_str());
    assert_eq!(
        item["changed_artifacts"][0]["previous_sha256"],
        old_sha.as_str()
    );
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("Nothing of 1.0.0 is deleted"),
        "{item}"
    );
    // The steps are the release commands, in order, and nothing that deletes.
    let steps = item["steps"].as_array().unwrap();
    let commands: Vec<(&str, Vec<&str>)> = steps
        .iter()
        .map(|step| {
            (
                step["command"].as_str().unwrap(),
                step["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|arg| arg.as_str().unwrap())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        commands,
        [
            ("release", vec!["setup", ID, "--json"]),
            ("release", vec!["plan", ID, "--json"]),
            (
                "release",
                vec![
                    "approve",
                    ID,
                    "--expect-plan",
                    "<digest from step 2>",
                    "--json"
                ]
            ),
        ]
    );
    for word in ["remove", "prepare", "port-assets", "uninstall", "install"] {
        assert!(
            commands
                .iter()
                .all(|(command, args)| *command != word && !args.contains(&word)),
            "{word}"
        );
    }

    // The player follows the steps: 2.0.0 is unpacked beside 1.0.0. Its program and
    // first library keep their approval; the new library waits for it.
    fixture.cache(&package_v2, &new);
    release::setup(&package_v2, &fixture.data).unwrap();
    let value = updates(&fixture);
    let item = only_item(&value);
    assert_eq!(item["status"], "up-to-date", "{item}");
    assert_eq!(item["installed"]["version"], "2.0.0");
    assert_eq!(item["installed"]["other_builds"], json!([old_sha]));
    let digest = release::plan(&package_v2, &fixture.data)
        .unwrap()
        .digest
        .unwrap();
    assert_eq!(item["steps"], approve_step(&digest));
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("1 of its files still need your approval"),
        "{item}"
    );
    approve(&fixture, &package_v2);
    assert_eq!(only_item(&updates(&fixture))["steps"], json!([]));

    // A bundled revocation of the set-up archive: only removal is offered.
    fixture.revoked_tool(&new_sha);
    let value = updates(&fixture);
    let item = only_item(&value);
    assert_eq!(item["status"], "installed-pin-revoked", "{item}");
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("Synthetic bundled revocation."),
        "{item}"
    );
    assert_eq!(item["steps"].as_array().unwrap().len(), 1);
    assert_eq!(item["steps"][0]["command"], "release");
    assert_eq!(item["steps"][0]["args"], json!(["remove", ID, "--json"]));
}
