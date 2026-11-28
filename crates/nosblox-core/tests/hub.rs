//! The curated catalog (HX9) and the updates data (HX14). Every catalog here except
//! the shipped one is synthetic and built in a temp dir at test time: synthetic ids,
//! hashes, people and `example.test` URLs. The two v2 manifest shapes start from the
//! shipped manifests (as tests/manifest_v2.rs does) with every identifying field and
//! pin replaced.
use nosblox_core::catalog::Package;
use nosblox_core::deploy::{self, Change, Engine, PlanRequest};
use nosblox_core::hub::{
    self, Catalog, READ_ITEMS, STATES, State, TRANSITIONS, UPDATE_STATUSES, VERDICT_WORDS,
};
use nosblox_core::util;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn hash(digit: char) -> String {
    digit.to_string().repeat(64)
}
fn rev(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// A synthetic v2 mod package (passthrough; launch contract as shipped).
fn mod_manifest(id: &str, version: &str, hashes: [&str; 3]) -> Value {
    let mut value: Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    value["schema_version"] = 2.into();
    value["id"] = id.into();
    value["version"] = version.into();
    value["entry_kind"] = "mod-package".into();
    value["title"] = "Fixture Mod".into();
    value["summary"] = "A synthetic entry built at test time.".into();
    value["licence_spdx"] = "MIT".into();
    value["platforms"] = json!(["windows"]);
    value["creator"] = "Fixture author".into();
    value["repo"] = "https://example.test/fixture/mod".into();
    value["tipRecipients"] = json!([]);
    for provenance in value["provenance"].as_array_mut().unwrap() {
        provenance["source_repo"] = "https://example.test/fixture/mod".into();
        provenance["source_url"] = "https://example.test/fixture/mod/releases".into();
    }
    for (artifact, sha) in value["artifacts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(hashes)
    {
        artifact["sha256"] = sha.into();
        artifact["filename"] = format!(
            "fixture-{}.{}",
            artifact["id"].as_str().unwrap(),
            artifact["format"].as_str().unwrap()
        )
        .into();
        artifact["source_url"] = format!(
            "https://example.test/fixture/files/{}",
            artifact["id"].as_str().unwrap()
        )
        .into();
    }
    value
}
fn mod_pins(value: &Value) -> Value {
    Value::Array(
        value["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| json!({"id": a["id"], "sha256": a["sha256"]}))
            .collect(),
    )
}
/// A synthetic v2 pinned release (port model).
fn release_manifest(id: &str, version: &str, win: &str, data: &str) -> Value {
    json!({
        "schema_version": 2, "id": id, "version": version, "kind": "port",
        "entry_kind": "source-port", "title": "Fixture Port",
        "summary": "A synthetic entry built at test time.",
        "licence_spdx": "GPL-2.0-only", "platforms": ["windows"],
        "creator": "Fixture author", "repo": "https://example.test/fixture/port",
        "license": "GPL-2.0-only", "notices": ["Synthetic test entry."],
        "provenance": [{
            "source_repo": "https://example.test/fixture/port", "commit": rev('a'),
            "licence_identifier": "GPL-2.0-only", "notices_path": "COPYING",
            "source_url": "https://example.test/fixture/port/releases",
            "checked_on": "2026-11-19", "note": "Synthetic test record."
        }],
        "status": {"works": [], "missing": []},
        "requires": {"games": [], "components": [], "accounts": []},
        "artifacts": [], "runtimeDownloads": false,
        "release": {
            "execution": "pinned-release",
            "artifacts": [
                {"id": "win", "filename": "fixture-win.zip", "size": 10, "sha256": win,
                 "source_url": "https://example.test/fixture/port/win.zip", "checked_on": "2026-11-19",
                 "acquired_by": "Fixture curator", "acquisition": "direct", "format": "zip"},
                {"id": "data", "filename": "fixture-data.7z", "size": 12, "sha256": data,
                 "source_url": "https://example.test/fixture/port/data.7z", "checked_on": "2026-11-19",
                 "acquired_by": "Fixture curator", "acquisition": "manual", "format": "7z"}
            ],
            "run": [{"platform": "windows", "artifact": "win", "exe": "fixture/fixture.exe", "args": []}]
        }
    })
}
/// A synthetic v1 source-build port (BO2Rust's contract with every pin replaced).
fn source_port_manifest(id: &str, version: &str, source_rev: &str) -> Value {
    let mut value: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    value["id"] = id.into();
    value["version"] = version.into();
    value["creator"] = "Fixture author".into();
    value["repo"] = "https://example.test/fixture/source-port.git".into();
    value["port"]["runtime"]["git"] = "https://example.test/fixture/source-port.git".into();
    value["port"]["runtime"]["rev"] = source_rev.into();
    for provenance in value["provenance"].as_array_mut().unwrap() {
        provenance["source_repo"] = "https://example.test/fixture/source-port".into();
        provenance["source_url"] = "https://example.test/fixture/source-port".into();
        provenance["commit"] = source_rev.into();
    }
    value
}

fn history(states: &[&str]) -> Value {
    Value::Array(
        states
            .iter()
            .map(|state| json!({"state": state, "on": "2026-11-19", "by": "Fixture curator"}))
            .collect(),
    )
}
fn pin(version: &str, state: &str, manifest: &str, artifacts: Value) -> Value {
    json!({
        "version": version, "state": state, "manifest": manifest, "artifacts": artifacts,
        "pinned_by": "Fixture curator", "pinned_on": "2026-11-19",
        "evidence": "Synthetic test record.",
    })
}
fn noted(version: &str, state: &str) -> Value {
    json!({
        "version": version, "state": state, "noted_by": "Fixture curator",
        "noted_on": "2026-11-19", "upstream_url": "https://example.test/fixture/releases/next",
    })
}

/// A temp catalog directory: `manifests/` plus `registry/catalog/`.
struct Cat {
    root: PathBuf,
}
impl Cat {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-hub-{}", util::unique_id()));
        fs::create_dir_all(root.join("manifests")).unwrap();
        fs::create_dir_all(root.join("registry/catalog")).unwrap();
        Self { root }
    }
    fn write(&self, rel: &str, value: &Value) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }
    fn index(&self, ids: &[&str]) {
        self.write(
            "registry/catalog/index.json",
            &json!({"schema": "nosblox-catalog/v1", "entries": ids}),
        );
    }
    fn entry(&self, id: &str, current: Option<&str>, releases: Value) {
        let mut record =
            json!({"schema": "nosblox-catalog-entry/v1", "id": id, "releases": releases});
        if let Some(current) = current {
            record["current"] = current.into();
        }
        self.write(&format!("registry/catalog/{id}/entry.json"), &record);
    }
    fn edit(&self, rel: &str, edit: impl FnOnce(&mut Value)) {
        let path = self.root.join(rel);
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        edit(&mut value);
        fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }
    fn reviews(&self, id: &str, reviews: Value) {
        self.write(
            &format!("registry/catalog/{id}/reviews.json"),
            &json!({"schema": "nosblox-catalog-reviews/v1", "reviews": reviews}),
        );
    }
    fn revocations(&self, id: &str, revocations: Value) {
        self.write(
            &format!("registry/catalog/{id}/revocations.json"),
            &json!({"schema": "nosblox-catalog-revocations/v1", "revocations": revocations}),
        );
    }
    fn load(&self) -> nosblox_core::Result<Catalog> {
        Catalog::load(&self.root).map(Option::unwrap)
    }
    fn code(&self) -> &'static str {
        self.load().unwrap_err().code
    }
    /// One listed synthetic v2 mod `id` 1.0.0. The deploy engine's ledger contract
    /// accepts only the `skycraft` id, so the updates tests reuse that id with
    /// synthetic data.
    fn mod_only(id: &str) -> Self {
        let cat = Self::new();
        let manifest = mod_manifest(id, "1.0.0", [&hash('1'), &hash('2'), &hash('3')]);
        cat.write(&format!("manifests/{id}.json"), &manifest);
        cat.entry(
            id,
            Some("1.0.0"),
            json!([with_history(
                pin(
                    "1.0.0",
                    "listed",
                    &format!("manifests/{id}.json"),
                    mod_pins(&manifest)
                ),
                &["candidate", "evaluated", "pinned", "listed"]
            )]),
        );
        cat.index(&[id]);
        cat
    }
    /// One listed v2 mod `fixture-mod` 1.0.0 and one listed v2 port `fixture-port`.
    fn valid() -> Self {
        let cat = Self::new();
        let manifest = mod_manifest("fixture-mod", "1.0.0", [&hash('1'), &hash('2'), &hash('3')]);
        cat.write("manifests/fixture-mod.json", &manifest);
        cat.entry(
            "fixture-mod",
            Some("1.0.0"),
            json!([with_history(
                pin(
                    "1.0.0",
                    "listed",
                    "manifests/fixture-mod.json",
                    mod_pins(&manifest)
                ),
                &["candidate", "evaluated", "pinned", "listed"]
            )]),
        );
        cat.write(
            "manifests/fixture-port.json",
            &release_manifest("fixture-port", "2.0.0", &hash('4'), &hash('5')),
        );
        cat.entry(
            "fixture-port",
            Some("2.0.0"),
            json!([with_history(
                pin(
                    "2.0.0",
                    "listed",
                    "manifests/fixture-port.json",
                    json!([{"id": "win", "sha256": hash('4')}, {"id": "data", "sha256": hash('5')}])
                ),
                &["candidate", "evaluated", "pinned", "listed"]
            )]),
        );
        cat.index(&["fixture-mod", "fixture-port"]);
        cat
    }
}
impl Drop for Cat {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn with_history(mut release: Value, states: &[&str]) -> Value {
    release["history"] = history(states);
    release
}
const MOD_ENTRY: &str = "registry/catalog/fixture-mod/entry.json";

#[test]
fn shipped_catalog_validates_and_lists_the_two_entries_with_their_manifest_pins() {
    let catalog = Catalog::load(&repo())
        .unwrap()
        .expect("registry/catalog is shipped");
    let ids: Vec<_> = catalog
        .entries
        .iter()
        .map(|e| e.record.id.as_str())
        .collect();
    assert_eq!(ids, ["skycraft", "bo2rust"]);
    for (id, kind) in [("skycraft", "mod-package"), ("bo2rust", "engine")] {
        let entry = catalog.entry(id).unwrap();
        assert_eq!(entry.state(), State::Listed);
        assert!(entry.installable());
        assert_eq!(entry.record.display_kind.unwrap().as_str(), kind);
        assert!(entry.reviews.is_empty() && entry.revocations.is_empty());
        let current = entry.current().unwrap();
        assert_eq!(
            current.manifest.as_deref(),
            Some(format!("manifests/{id}.json").as_str())
        );
        // No pin changed: the record names exactly the shipped manifest's pins.
        let package = Package::load(&repo().join(format!("manifests/{id}.json"))).unwrap();
        assert_eq!(package.schema_version, 1, "{id} stays v1");
        assert_eq!(current.version, package.version);
        let pinned: Vec<_> = current
            .artifacts
            .iter()
            .map(|p| (&p.id, &p.sha256))
            .collect();
        let manifest: Vec<_> = package
            .artifacts
            .iter()
            .map(|a| (&a.id, &a.sha256))
            .collect();
        assert_eq!(pinned, manifest);
        assert_eq!(
            current.source_rev.as_deref(),
            package.port.as_ref().map(|p| p.runtime.rev.as_str())
        );
        assert_eq!(
            entry.record.note.as_deref(),
            Some("listed 2026-11-19 by the coordinator on Emma's delegation, hub-redesign.md D2")
        );
        hub::require_listed(&repo(), id).unwrap();
        // No review or revocation record is shipped: none exists.
        let folder = repo().join("registry/catalog").join(id);
        assert!(!folder.join("reviews.json").exists() && !folder.join("revocations.json").exists());
    }
    let view = hub::show_view(&repo(), "skycraft").unwrap();
    assert_eq!(view["entry_kind_source"], "catalog");
    assert_eq!(view["data_model"], "passthrough");
    assert_eq!(view["current_pin"]["artifacts"][0]["review"], Value::Null);
    assert_eq!(
        view["current_pin"]["artifacts"][0]["revocation"],
        Value::Null
    );
    assert_eq!(
        hub::show_view(&repo(), "bo2rust").unwrap()["data_model"],
        "port"
    );
    hub::check_bundled_revocations(&repo(), &[hash('a')]).unwrap();
}

#[test]
fn lifecycle_has_exactly_the_spec_states_and_transitions() {
    assert_eq!(
        STATES,
        [
            "candidate",
            "evaluated",
            "pinned",
            "listed",
            "update-pending",
            "revoked"
        ]
    );
    let mut allowed = Vec::new();
    for from in State::ALL {
        for to in State::ALL {
            if hub::transition_allowed(from, to) {
                allowed.push((from.as_str(), to.as_str()));
            }
        }
    }
    assert_eq!(
        allowed,
        [
            ("candidate", "evaluated"),
            ("evaluated", "pinned"),
            ("pinned", "listed"),
            ("listed", "update-pending"),
            ("listed", "revoked"),
            ("update-pending", "pinned"),
        ]
    );
    assert_eq!(TRANSITIONS.len(), 6);
    for (state, text) in State::ALL.iter().zip(STATES) {
        assert_eq!(serde_json::to_value(state).unwrap(), text);
    }
}

#[test]
fn a_synthetic_catalog_loads_and_its_views_carry_the_listing_data() {
    let cat = Cat::valid();
    cat.reviews(
        "fixture-mod",
        json!([{"sha256": hash('1'), "reviewer": "Fixture curator", "on": "2026-11-19",
                "read": ["install-scripts", "capability-report", "licence"]}]),
    );
    let catalog = cat.load().unwrap();
    assert_eq!(catalog.entries.len(), 2);
    let list = hub::list_view(&cat.root).unwrap();
    let port = &list["entries"][1];
    assert_eq!(port["entry_kind"], "source-port");
    assert_eq!(port["entry_kind_source"], "manifest");
    assert_eq!(port["execution"], "pinned-release");
    assert_eq!(port["platforms"], json!(["windows"]));
    assert_eq!(port["licence"]["spdx"], "GPL-2.0-only");
    assert_eq!(port["repository"], "https://example.test/fixture/port");
    let artifact = &port["current_pin"]["artifacts"][0];
    assert_eq!(artifact["filename"], "fixture-win.zip");
    assert_eq!(artifact["bytes"], 10);
    assert_eq!(artifact["acquired_by"], "Fixture curator");
    assert_eq!(artifact["review"], Value::Null);
    let shown = hub::show_view(&cat.root, "fixture-mod").unwrap();
    assert_eq!(shown["title"], "Fixture Mod");
    assert_eq!(shown["installable"], true);
    let review = &shown["current_pin"]["artifacts"][0]["review"];
    assert_eq!(review["reviewer"], "Fixture curator");
    assert_eq!(
        review["read"],
        json!(["install-scripts", "capability-report", "licence"])
    );
    assert_eq!(shown["current_pin"]["artifacts"][1]["review"], Value::Null);
    assert_eq!(
        hub::show_view(&cat.root, "nope").unwrap_err().code,
        "UNKNOWN_ENTRY"
    );
}

#[test]
fn no_catalog_folder_means_no_records_and_no_gate() {
    let root = test_paths::temp_root().join(format!("nosblox-hub-none-{}", util::unique_id()));
    fs::create_dir_all(root.join("manifests")).unwrap();
    assert!(Catalog::load(&root).unwrap().is_none());
    hub::require_listed(&root, "anything").unwrap();
    hub::check_bundled_revocations(&root, &[hash('1')]).unwrap();
    assert_eq!(hub::list_view(&root).unwrap_err().code, "NO_CATALOG");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn records_with_unknown_fields_bad_values_or_unresolved_fail() {
    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "unknown entry field",
            Box::new(|v| v["verdict"] = "x".into()),
        ),
        (
            "unknown release field",
            Box::new(|v| v["releases"][0]["extra"] = 1.into()),
        ),
        (
            "unknown state",
            Box::new(|v| v["releases"][0]["state"] = "approved".into()),
        ),
        (
            "bad date",
            Box::new(|v| v["releases"][0]["pinned_on"] = "2026-13-01".into()),
        ),
        (
            "slashed date",
            Box::new(|v| v["releases"][0]["pinned_on"] = "2026/11/19".into()),
        ),
        (
            "upper-case hash",
            Box::new(|v| v["releases"][0]["artifacts"][0]["sha256"] = "A".repeat(64).into()),
        ),
        (
            "UNRESOLVED",
            Box::new(|v| v["releases"][0]["evidence"] = "UNRESOLVED".into()),
        ),
        (
            "wrong schema",
            Box::new(|v| v["schema"] = "nosblox-catalog-entry/v2".into()),
        ),
        (
            "id is not the folder",
            Box::new(|v| v["id"] = "fixture-port".into()),
        ),
        (
            "duplicate version",
            Box::new(|v| {
                let r = v["releases"][0].clone();
                v["releases"].as_array_mut().unwrap().push(r);
            }),
        ),
        (
            "control character",
            Box::new(|v| v["note"] = "line\nbreak".into()),
        ),
        (
            "oversized note",
            Box::new(|v| v["note"] = "x".repeat(1025).into()),
        ),
        (
            "pin without pinner",
            Box::new(|v| {
                v["releases"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("pinned_by");
            }),
        ),
        (
            "current not listed",
            Box::new(|v| v["current"] = "9.9.9".into()),
        ),
        (
            "listed without current",
            Box::new(|v| {
                v.as_object_mut().unwrap().remove("current");
            }),
        ),
        (
            "pin artifacts differ from manifest",
            Box::new(|v| v["releases"][0]["artifacts"][0]["sha256"] = hash('9').into()),
        ),
        (
            "pin misses an artifact",
            Box::new(|v| {
                v["releases"][0]["artifacts"].as_array_mut().unwrap().pop();
            }),
        ),
        ("v2 artifact carries acquired_by", Box::new(|_| {})),
        (
            "bad transition",
            Box::new(|v| v["releases"][0]["history"] = history(&["candidate", "pinned", "listed"])),
        ),
        (
            "history starts late",
            Box::new(|v| v["releases"][0]["history"] = history(&["pinned", "listed"])),
        ),
        (
            "history ends elsewhere",
            Box::new(|v| {
                v["releases"][0]["history"] = history(&["candidate", "evaluated", "pinned"])
            }),
        ),
        (
            "listed without history",
            Box::new(|v| {
                v["releases"][0].as_object_mut().unwrap().remove("history");
            }),
        ),
        (
            "display kind on a v2 entry",
            Box::new(|v| v["display_kind"] = "mod-package".into()),
        ),
        (
            "revocation on a listed release",
            Box::new(|v| {
                v["releases"][0]["revocation"] =
                    json!({"reason": "x", "on": "2026-11-19", "by": "y"})
            }),
        ),
        (
            "source_rev on a release build",
            Box::new(|v| v["releases"][0]["source_rev"] = rev('1').into()),
        ),
        (
            "manifest outside the allowed places",
            Box::new(|v| v["releases"][0]["manifest"] = "registry/games.json".into()),
        ),
    ];
    // Negative control: the base catalog loads.
    Cat::valid().load().unwrap();
    for (name, edit) in cases {
        let cat = Cat::valid();
        if name == "v2 artifact carries acquired_by" {
            cat.edit("registry/catalog/fixture-port/entry.json", |v| {
                v["releases"][0]["artifacts"][0]["acquired_by"] = "Fixture curator".into();
            });
        } else {
            cat.edit(MOD_ENTRY, |v| edit(v));
        }
        assert!(cat.load().is_err(), "{name} must fail");
    }
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        v["releases"][0]["evidence"] = "UNRESOLVED".into()
    });
    assert_eq!(cat.code(), "UNRESOLVED");
}

#[test]
fn layout_is_closed_and_ids_are_distinct() {
    let cat = Cat::valid();
    cat.index(&["fixture-mod", "fixture-mod", "fixture-port"]);
    assert_eq!(cat.code(), "INVALID_CATALOG", "duplicate id");
    for reserved in ["list", "show"] {
        let cat = Cat::valid();
        fs::create_dir_all(cat.root.join("registry/catalog").join(reserved)).unwrap();
        cat.index(&["fixture-mod", "fixture-port", reserved]);
        assert_eq!(cat.code(), "INVALID_CATALOG", "reserved {reserved}");
    }
    let cat = Cat::valid();
    cat.index(&["fixture-mod"]);
    assert_eq!(cat.code(), "INVALID_CATALOG", "folder without index line");
    let cat = Cat::valid();
    fs::write(
        cat.root.join("registry/catalog/fixture-mod/notes.txt"),
        b"x",
    )
    .unwrap();
    assert_eq!(cat.code(), "INVALID_CATALOG", "unknown file in an entry");
    let cat = Cat::valid();
    fs::write(cat.root.join("registry/catalog/extra.json"), b"{}").unwrap();
    assert_eq!(cat.code(), "INVALID_CATALOG", "unknown file at the root");
    let cat = Cat::valid();
    cat.write("registry/catalog/fixture-mod/pins/orphan.json", &json!({}));
    assert_eq!(cat.code(), "INVALID_CATALOG", "orphan pin manifest");
    let cat = Cat::valid();
    fs::write(
        cat.root.join("registry/catalog/fixture-mod/reviews.json"),
        vec![b' '; 1024 * 1024 + 1],
    )
    .unwrap();
    assert_eq!(cat.code(), "INVALID_CATALOG", "oversized file");
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        let release = v["releases"][0].clone();
        v["releases"] = Value::Array(
            (0..65)
                .map(|n| {
                    let mut r = release.clone();
                    r["version"] = format!("v{n}").into();
                    r
                })
                .collect(),
        );
    });
    assert_eq!(cat.code(), "INVALID_CATALOG", "too many releases");
}

#[test]
fn a_pin_manifest_must_validate_and_match_the_entry() {
    let cat = Cat::valid();
    let mut manifest = mod_manifest("fixture-mod", "1.0.0", [&hash('1'), &hash('2'), &hash('3')]);
    manifest["id"] = "other-id".into();
    cat.write("manifests/fixture-mod.json", &manifest);
    assert_eq!(cat.code(), "INVALID_CATALOG", "manifest id differs");
    let cat = Cat::valid();
    cat.write(
        "manifests/fixture-mod.json",
        &mod_manifest("fixture-mod", "1.0.1", [&hash('1'), &hash('2'), &hash('3')]),
    );
    assert_eq!(cat.code(), "INVALID_CATALOG", "manifest version differs");
    let cat = Cat::valid();
    cat.edit("manifests/fixture-mod.json", |v| {
        v["artifacts"][0]["sha256"] = "UNRESOLVED".into()
    });
    assert_eq!(cat.code(), "INVALID_CATALOG", "manifest does not validate");
    let cat = Cat::valid();
    cat.edit("manifests/fixture-mod.json", |v| {
        v["reviewed_by"] = "x".into()
    });
    assert_eq!(
        cat.code(),
        "INVALID_CATALOG",
        "a package claiming its own review"
    );
}

#[test]
fn review_and_revocation_records_name_pinned_hashes_only_and_are_unique() {
    let review = |sha: &str| json!({"sha256": sha, "reviewer": "Fixture curator", "on": "2026-11-19", "read": ["build-scripts"]});
    let cat = Cat::valid();
    cat.reviews("fixture-mod", json!([review(&hash('1'))]));
    cat.load().unwrap();
    for (name, reviews) in [
        ("unpinned hash", json!([review(&hash('9'))])),
        ("another entry's hash", json!([review(&hash('4'))])),
        ("duplicate", json!([review(&hash('1')), review(&hash('1'))])),
        (
            "unknown read item",
            json!([{"sha256": hash('1'), "reviewer": "a", "on": "2026-11-19", "read": ["vibes"]}]),
        ),
        (
            "nothing read",
            json!([{"sha256": hash('1'), "reviewer": "a", "on": "2026-11-19", "read": []}]),
        ),
        (
            "read twice",
            json!([{"sha256": hash('1'), "reviewer": "a", "on": "2026-11-19", "read": ["licence", "licence"]}]),
        ),
        (
            "verdict field",
            json!([{"sha256": hash('1'), "reviewer": "a", "on": "2026-11-19", "read": ["licence"], "verdict": "ok"}]),
        ),
        (
            "bad date",
            json!([{"sha256": hash('1'), "reviewer": "a", "on": "19-11-2026", "read": ["licence"]}]),
        ),
    ] {
        let cat = Cat::valid();
        cat.reviews("fixture-mod", reviews);
        assert_eq!(cat.code(), "INVALID_CATALOG", "review: {name}");
    }
    let revocation = |sha: &str| json!({"sha256": sha, "reason": "Synthetic reason.", "on": "2026-11-19", "by": "Fixture curator"});
    let revoke_pin = |cat: &Cat| {
        cat.edit(MOD_ENTRY, |v| {
            v.as_object_mut().unwrap().remove("current");
            v["releases"][0]["state"] = "revoked".into();
            v["releases"][0]["history"] =
                history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
        })
    };
    let cat = Cat::valid();
    revoke_pin(&cat);
    cat.revocations("fixture-mod", json!([revocation(&hash('2'))]));
    cat.load().unwrap();
    for (name, revocations) in [
        ("unpinned hash", json!([revocation(&hash('9'))])),
        (
            "duplicate",
            json!([revocation(&hash('2')), revocation(&hash('2'))]),
        ),
        (
            "blank reason",
            json!([{"sha256": hash('2'), "reason": "", "on": "2026-11-19", "by": "a"}]),
        ),
        (
            "missing who",
            json!([{"sha256": hash('2'), "reason": "r", "on": "2026-11-19"}]),
        ),
    ] {
        let cat = Cat::valid();
        revoke_pin(&cat);
        cat.revocations("fixture-mod", revocations);
        assert_eq!(cat.code(), "INVALID_CATALOG", "revocation: {name}");
    }
    // A listed release that pins a revoked hash is refused; so is a revoked
    // release with no revoked hash and no reason of its own.
    let cat = Cat::valid();
    cat.revocations("fixture-mod", json!([revocation(&hash('2'))]));
    assert_eq!(cat.code(), "INVALID_CATALOG");
    let cat = Cat::valid();
    revoke_pin(&cat);
    assert_eq!(cat.code(), "INVALID_CATALOG");
}

#[test]
fn verdict_words_are_refused_in_every_record_string() {
    assert_eq!(VERDICT_WORDS.len(), 9);
    for word in VERDICT_WORDS.iter().map(|w| w.to_string()).chain([
        "Malware free".to_owned(),
        "VIRUSFREE".to_owned(),
        "SAFE".to_owned(),
    ]) {
        let text = format!("The reviewer found it {word} enough.");
        assert!(hub::verdict_word(&text).is_some(), "{word}");
        for target in ["note", "review", "revocation"] {
            let cat = Cat::valid();
            match target {
                "note" => cat.edit(MOD_ENTRY, |v| v["note"] = text.clone().into()),
                "review" => cat.reviews(
                    "fixture-mod",
                    json!([{"sha256": hash('1'), "reviewer": "a", "on": "2026-11-19",
                            "read": ["licence"], "note": text}]),
                ),
                _ => cat.revocations(
                    "fixture-mod",
                    json!([{"sha256": hash('1'), "reason": text, "on": "2026-11-19", "by": "a"}]),
                ),
            }
            assert_eq!(cat.code(), "VERDICT_WORDS_FORBIDDEN", "{word} in {target}");
        }
    }
    // Negative controls: plain words that contain the letters are not refused.
    for plain in [
        "unsafely-named file",
        "cleanup step",
        "securities",
        "Read the licence.",
    ] {
        assert!(hub::verdict_word(plain).is_none(), "{plain}");
    }
}

#[test]
fn v1_entries_carry_display_data_whose_kind_matches_the_model() {
    let cat = Cat::new();
    cat.write(
        "manifests/fixture-source.json",
        &source_port_manifest("fixture-source", "0.1.0", &rev('7')),
    );
    let release = json!({
        "version": "0.1.0", "state": "listed", "manifest": "manifests/fixture-source.json",
        "artifacts": [], "source_rev": rev('7'), "pinned_by": "Fixture curator",
        "pinned_on": "2026-11-19", "evidence": "Synthetic test record.",
        "history": history(&["candidate", "evaluated", "pinned", "listed"]),
    });
    cat.write(
        "registry/catalog/fixture-source/entry.json",
        &json!({"schema": "nosblox-catalog-entry/v1", "id": "fixture-source", "display_kind": "engine",
                "title": "Fixture Source", "summary": "Synthetic.", "platforms": ["windows", "macos"],
                "current": "0.1.0", "releases": [release]}),
    );
    cat.index(&["fixture-source"]);
    cat.load().unwrap();
    let view = hub::show_view(&cat.root, "fixture-source").unwrap();
    assert_eq!(view["entry_kind"], "engine");
    assert_eq!(view["entry_kind_source"], "catalog");
    assert_eq!(view["current_pin"]["source_rev"], rev('7'));
    let entry = "registry/catalog/fixture-source/entry.json";
    for (name, edit) in [
        (
            "passthrough kind on a port",
            json!({"display_kind": "mod-package"}),
        ),
        ("no display kind", json!({"display_kind": null})),
        ("no title", json!({"title": null})),
        ("no platforms", json!({"platforms": []})),
        ("unknown platform", json!({"platforms": ["linux"]})),
    ] {
        cat.edit(entry, |v| {
            for (key, value) in edit.as_object().unwrap() {
                v[key] = value.clone();
            }
        });
        assert_eq!(cat.load().unwrap_err().code, "INVALID_CATALOG", "{name}");
        cat.edit(entry, |v| {
            v["display_kind"] = "engine".into();
            v["title"] = "Fixture Source".into();
            v["platforms"] = json!(["windows", "macos"]);
        });
        cat.load().unwrap();
    }
    cat.edit(entry, |v| v["releases"][0]["source_rev"] = rev('8').into());
    assert_eq!(
        cat.code(),
        "INVALID_CATALOG",
        "source_rev differs from the manifest"
    );
}

#[test]
fn only_listed_entries_are_installable_and_pending_updates_do_not_replace_the_pin() {
    let cat = Cat::valid();
    // An update-pending record beside the listed pin: still installable, and visible.
    cat.edit(MOD_ENTRY, |v| {
        v["releases"]
            .as_array_mut()
            .unwrap()
            .push(noted("1.1.0", "update-pending"));
    });
    hub::require_listed(&cat.root, "fixture-mod").unwrap();
    let view = hub::show_view(&cat.root, "fixture-mod").unwrap();
    assert_eq!(view["state"], "listed");
    assert_eq!(view["current_pin"]["version"], "1.0.0");
    assert_eq!(view["pending_updates"][0]["version"], "1.1.0");
    assert_eq!(view["pending_updates"][0]["state"], "update-pending");
    // Entries without a listed pin are visible with their state, never installable.
    for (state, releases) in [
        ("candidate", json!([noted("0.1.0", "candidate")])),
        (
            "evaluated",
            json!([with_history(
                noted("0.1.0", "evaluated"),
                &["candidate", "evaluated"]
            )]),
        ),
    ] {
        let cat = Cat::valid();
        cat.entry("fixture-mod", None, releases);
        cat.edit(MOD_ENTRY, |v| {
            v["display_kind"] = "mod-package".into();
            v["title"] = "Fixture".into();
            v["summary"] = "Synthetic.".into();
            v["platforms"] = json!(["windows"]);
        });
        // The listed manifest no longer belongs to a release; move it away.
        fs::remove_file(cat.root.join("manifests/fixture-mod.json")).unwrap();
        let view = hub::show_view(&cat.root, "fixture-mod").unwrap();
        assert_eq!(view["state"], state);
        assert_eq!(view["installable"], false);
        assert_eq!(view["in_review"][0]["state"], state);
        let error = hub::require_listed(&cat.root, "fixture-mod").unwrap_err();
        assert_eq!(error.code, "NOT_LISTED");
        assert!(error.message.contains(state));
    }
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        v.as_object_mut().unwrap().remove("current");
        v["releases"][0]["state"] = "pinned".into();
        v["releases"][0]["history"] = history(&["candidate", "evaluated", "pinned"]);
    });
    assert_eq!(
        hub::show_view(&cat.root, "fixture-mod").unwrap()["state"],
        "pinned"
    );
    assert_eq!(
        hub::require_listed(&cat.root, "fixture-mod")
            .unwrap_err()
            .code,
        "NOT_LISTED"
    );
    assert_eq!(
        hub::require_listed(&cat.root, "not-there")
            .unwrap_err()
            .code,
        "NOT_LISTED"
    );
    // An update-pending record without a listed pin is refused.
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        v.as_object_mut().unwrap().remove("current");
        v["releases"][0]["state"] = "pinned".into();
        v["releases"][0]["history"] = history(&["candidate", "evaluated", "pinned"]);
        v["releases"]
            .as_array_mut()
            .unwrap()
            .push(noted("1.1.0", "update-pending"));
    });
    assert_eq!(cat.code(), "INVALID_CATALOG");
    // A pinned-only manifest under manifests/ is not the current pin's place.
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        v["releases"][0]["manifest"] = "registry/catalog/fixture-mod/pins/1.0.0.json".into();
    });
    fs::create_dir_all(cat.root.join("registry/catalog/fixture-mod/pins")).unwrap();
    fs::rename(
        cat.root.join("manifests/fixture-mod.json"),
        cat.root
            .join("registry/catalog/fixture-mod/pins/1.0.0.json"),
    )
    .unwrap();
    assert_eq!(
        cat.code(),
        "INVALID_CATALOG",
        "current pin must be manifests/<id>.json"
    );
}

#[test]
fn a_revoked_entry_stays_visible_with_its_reason_and_blocks_its_hash() {
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| {
        v.as_object_mut().unwrap().remove("current");
        v["releases"][0]["state"] = "revoked".into();
        v["releases"][0]["history"] =
            history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
    });
    cat.revocations(
        "fixture-mod",
        json!([{"sha256": hash('2'), "reason": "Synthetic: the archive changed upstream.",
                "on": "2026-11-19", "by": "Fixture curator"}]),
    );
    let view = hub::show_view(&cat.root, "fixture-mod").unwrap();
    assert_eq!(view["state"], "revoked");
    assert_eq!(view["installable"], false);
    assert_eq!(
        view["pins"][0]["artifacts"][1]["revocation"]["reason"],
        "Synthetic: the archive changed upstream."
    );
    assert_eq!(view["pins"][0]["artifacts"][0]["revocation"], Value::Null);
    let error = hub::check_bundled_revocations(&cat.root, &[hash('1'), hash('2')]).unwrap_err();
    assert_eq!(error.code, "REVOKED_HASH");
    assert!(
        error
            .message
            .contains("Synthetic: the archive changed upstream.")
    );
    assert!(
        error
            .message
            .contains("uninstall/restore remains available")
    );
    hub::check_bundled_revocations(&cat.root, &[hash('1'), hash('4')]).unwrap();
    assert_eq!(
        hub::require_listed(&cat.root, "fixture-mod")
            .unwrap_err()
            .code,
        "NOT_LISTED"
    );
    // A source build has no hash: its release carries the reason itself.
    let cat = Cat::valid();
    cat.edit("registry/catalog/fixture-port/entry.json", |v| {
        v.as_object_mut().unwrap().remove("current");
        v["releases"][0]["state"] = "revoked".into();
        v["releases"][0]["history"] =
            history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
        v["releases"][0]["revocation"] =
            json!({"reason": "Synthetic reason.", "on": "2026-11-19", "by": "Fixture curator"});
    });
    let view = hub::show_view(&cat.root, "fixture-port").unwrap();
    assert_eq!(view["pins"][0]["revocation"]["reason"], "Synthetic reason.");
    // An invalid catalog refuses inside the gate (fail closed).
    let cat = Cat::valid();
    cat.edit(MOD_ENTRY, |v| v["unknown"] = 1.into());
    assert_eq!(
        hub::check_bundled_revocations(&cat.root, &[hash('1')])
            .unwrap_err()
            .code,
        "INVALID_CATALOG"
    );
}

#[test]
fn closed_vocabularies_match_their_constants() {
    for (item, text) in [
        "upstream-identity",
        "maintainer-signals",
        "install-scripts",
        "build-scripts",
        "capability-report",
        "diff-since-last-review",
        "licence",
    ]
    .iter()
    .zip(READ_ITEMS)
    {
        assert_eq!(*item, text);
    }
    assert_eq!(
        UPDATE_STATUSES,
        [
            "installed-pin-revoked",
            "installed-pin-unknown",
            "update-available",
            "update-pending-review",
            "up-to-date"
        ]
    );
}

// ---- HX14: updates -------------------------------------------------------------

/// A synthetic Steam Skyrim folder and data directory (never launched).
struct Pc {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
}
impl Pc {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-hub-pc-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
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
        Self { root, data, game }
    }
    fn engine(&self) -> Engine {
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")]).unwrap()
    }
    /// Deploys `id` `version` whose ledger names `manifest`'s artifacts as sources.
    fn deploy(&self, id: &str, version: &str, manifest: &Value) {
        let changes = vec![Change {
            path: "original.ini".into(),
            bytes: b"synthetic modified settings".to_vec(),
        }];
        let mut plan = deploy::plan(
            PlanRequest {
                package_id: id,
                package_version: version,
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: true,
            },
            &changes,
        )
        .unwrap();
        plan.source_artifacts = serde_json::from_value(manifest["artifacts"].clone()).unwrap();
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
        self.engine().install(plan, &changes).unwrap();
    }
    fn port_build(&self, id: &str, source_rev: &str) {
        let dir = self
            .data
            .join("ports")
            .join(id)
            .join("runtime")
            .join(source_rev);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("runtime.json"),
            serde_json::to_vec(&json!({"schema": "nosblox-port-runtime/v1", "package": id,
                "rev": source_rev, "outputs": [{"path": "release/fixture.exe", "size": 3, "sha256": hash('c')}]}))
            .unwrap(),
        )
        .unwrap();
    }
}
impl Drop for Pc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn items(cat: &Path, pc: &Pc) -> Vec<Value> {
    let value = hub::updates(cat, &pc.engine()).unwrap();
    assert_eq!(value["schema"], "nosblox-updates/v1");
    value["items"].as_array().unwrap().clone()
}

const SKY_ENTRY: &str = "registry/catalog/skycraft/entry.json";

/// skycraft with 1.0.0 (pins/) and 1.1.0 (current, manifests/), both listed.
fn two_pins() -> (Cat, Value, Value) {
    let cat = Cat::mod_only("skycraft");
    let old = mod_manifest("skycraft", "1.0.0", [&hash('1'), &hash('2'), &hash('3')]);
    let new = mod_manifest("skycraft", "1.1.0", [&hash('6'), &hash('2'), &hash('3')]);
    cat.write("registry/catalog/skycraft/pins/1.0.0.json", &old);
    cat.write("manifests/skycraft.json", &new);
    cat.entry(
        "skycraft",
        Some("1.1.0"),
        json!([
            with_history(
                pin(
                    "1.0.0",
                    "listed",
                    "registry/catalog/skycraft/pins/1.0.0.json",
                    mod_pins(&old)
                ),
                &["candidate", "evaluated", "pinned", "listed"]
            ),
            with_history(
                pin("1.1.0", "listed", "manifests/skycraft.json", mod_pins(&new)),
                &["update-pending", "pinned", "listed"]
            ),
        ]),
    );
    cat.load().unwrap();
    (cat, old, new)
}

#[test]
fn updates_reports_each_status_with_its_data() {
    // up-to-date
    let cat = Cat::mod_only("skycraft");
    let current = mod_manifest("skycraft", "1.0.0", [&hash('1'), &hash('2'), &hash('3')]);
    let pc = Pc::new();
    assert!(items(&cat.root, &pc).is_empty(), "nothing installed");
    pc.deploy("skycraft", "1.0.0", &current);
    let item = &items(&cat.root, &pc)[0];
    assert_eq!(item["status"], "up-to-date", "{item}");
    assert_eq!(item["installed"]["pin_state"], "listed");
    assert_eq!(item["steps"], json!([]));

    // update-pending-review: the listed pin stays; nothing is offered.
    cat.edit(SKY_ENTRY, |v| {
        v["releases"]
            .as_array_mut()
            .unwrap()
            .push(noted("1.1.0", "update-pending"));
    });
    let item = &items(&cat.root, &pc)[0];
    assert_eq!(item["status"], "update-pending-review");
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("has not been reviewed")
    );
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("does not offer it")
    );
    assert_eq!(item["pending_updates"][0]["version"], "1.1.0");
    assert_eq!(item["steps"], json!([]));

    // installed-pin-unknown: a version the catalog does not pin.
    let pc2 = Pc::new();
    pc2.deploy("skycraft", "0.9.0", &current);
    assert_eq!(items(&cat.root, &pc2)[0]["status"], "installed-pin-unknown");
    // Same version but a hash the pin does not name.
    let pc3 = Pc::new();
    pc3.deploy(
        "skycraft",
        "1.0.0",
        &mod_manifest("skycraft", "1.0.0", [&hash('1'), &hash('2'), &hash('9')]),
    );
    assert_eq!(items(&cat.root, &pc3)[0]["status"], "installed-pin-unknown");
    // Not in the catalog at all.
    let other = Cat::valid();
    let item = &items(&other.root, &pc)[0];
    assert_eq!(item["status"], "installed-pin-unknown");
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("not in the nosblox catalog")
    );

    // A ledger without source artifacts (older ledgers) matches no pin, even at
    // the pinned version.
    let pc5 = Pc::new();
    pc5.deploy("skycraft", "1.0.0", &json!({"artifacts": []}));
    assert_eq!(items(&cat.root, &pc5)[0]["status"], "installed-pin-unknown");
    // Only some of the pin's artifacts but not the entry's own: no match either.
    let pc6 = Pc::new();
    let mut partial = current.clone();
    partial["artifacts"].as_array_mut().unwrap().remove(0);
    pc6.deploy("skycraft", "1.0.0", &partial);
    assert_eq!(items(&cat.root, &pc6)[0]["status"], "installed-pin-unknown");
    // Negative control: the entry's own artifact alone (kept components) matches.
    let pc7 = Pc::new();
    let mut own = current.clone();
    own["artifacts"].as_array_mut().unwrap().truncate(1);
    pc7.deploy("skycraft", "1.0.0", &own);
    assert_ne!(items(&cat.root, &pc7)[0]["status"], "installed-pin-unknown");

    // Uninstalled (restored) entries are not reported.
    pc.engine().uninstall("skycraft").unwrap();
    assert!(items(&cat.root, &pc).is_empty());
}

#[test]
fn update_available_names_both_versions_the_changed_artifacts_and_existing_steps() {
    let (cat, old, _new) = two_pins();
    let pc = Pc::new();
    pc.deploy("skycraft", "1.0.0", &old);
    let item = &items(&cat.root, &pc)[0];
    assert_eq!(item["status"], "update-available", "{item}");
    assert_eq!(item["installed"]["version"], "1.0.0");
    assert_eq!(item["current_pin"]["version"], "1.1.0");
    let changed = item["changed_artifacts"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "only the artifact whose hash differs");
    assert_eq!(changed[0]["sha256"], hash('6'));
    assert_eq!(changed[0]["previous_sha256"], hash('1'));
    assert!(changed[0]["filename"].is_string() && changed[0]["source_url"].is_string());
    let commands: Vec<_> = item["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["command"].as_str().unwrap())
        .collect();
    assert_eq!(
        commands,
        ["uninstall", "plan", "install"],
        "remove, then install through consent"
    );
    // The 1.1.0 install is current; installing it is up to date.
    let pc2 = Pc::new();
    pc2.deploy(
        "skycraft",
        "1.1.0",
        &mod_manifest("skycraft", "1.1.0", [&hash('6'), &hash('2'), &hash('3')]),
    );
    assert_eq!(items(&cat.root, &pc2)[0]["status"], "up-to-date");
}

#[test]
fn a_revoked_installed_pin_outranks_every_other_status() {
    let (cat, old, _) = two_pins();
    cat.edit(SKY_ENTRY, |v| {
        v["releases"][0]["state"] = "revoked".into();
        v["releases"][0]["history"] =
            history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
    });
    cat.revocations(
        "skycraft",
        json!([{"sha256": hash('1'), "reason": "Synthetic reason.", "on": "2026-11-19", "by": "Fixture curator"}]),
    );
    let pc = Pc::new();
    pc.deploy("skycraft", "1.0.0", &old);
    let item = &items(&cat.root, &pc)[0];
    assert_eq!(item["status"], "installed-pin-revoked", "{item}");
    assert_eq!(item["revocation"]["reason"], "Synthetic reason.");
    assert_eq!(item["steps"][0]["command"], "uninstall");
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("still restores exactly")
    );
}

#[test]
fn port_builds_are_compared_by_their_source_rev() {
    let cat = Cat::new();
    let old_rev = rev('7');
    let new_rev = rev('8');
    cat.write(
        "registry/catalog/fixture-source/pins/0.1.0.json",
        &source_port_manifest("fixture-source", "0.1.0", &old_rev),
    );
    cat.write(
        "manifests/fixture-source.json",
        &source_port_manifest("fixture-source", "0.2.0", &new_rev),
    );
    let release = |version: &str, manifest: &str, source_rev: &str, states: &[&str]| {
        json!({
            "version": version, "state": "listed", "manifest": manifest, "artifacts": [],
            "source_rev": source_rev, "pinned_by": "Fixture curator", "pinned_on": "2026-11-19",
            "evidence": "Synthetic test record.", "history": history(states),
        })
    };
    cat.write(
        "registry/catalog/fixture-source/entry.json",
        &json!({"schema": "nosblox-catalog-entry/v1", "id": "fixture-source", "display_kind": "engine",
                "title": "Fixture Source", "summary": "Synthetic.", "platforms": ["windows"],
                "current": "0.2.0", "releases": [
                    release("0.1.0", "registry/catalog/fixture-source/pins/0.1.0.json", &old_rev, &["candidate", "evaluated", "pinned", "listed"]),
                    release("0.2.0", "manifests/fixture-source.json", &new_rev, &["update-pending", "pinned", "listed"]),
                ]}),
    );
    cat.index(&["fixture-source"]);
    cat.load().unwrap();
    let pc = Pc::new();
    pc.port_build("fixture-source", &old_rev);
    let item = &items(&cat.root, &pc)[0];
    assert_eq!(item["status"], "update-available", "{item}");
    assert_eq!(item["installed"]["source"], "port-runtime");
    assert_eq!(item["current_pin"]["source_rev"], new_rev);
    let commands: Vec<_> = item["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["command"].clone())
        .collect();
    assert_eq!(
        commands,
        [json!("remove"), json!("prepare"), json!("port-assets")],
        "remove deletes the prepared folder, so it is imported again"
    );
    let pc2 = Pc::new();
    pc2.port_build("fixture-source", &new_rev);
    assert_eq!(items(&cat.root, &pc2)[0]["status"], "up-to-date");
    // prepare keeps the old rev folder after a repin: still one row, the current one.
    pc2.port_build("fixture-source", &old_rev);
    pc2.port_build("fixture-source", &rev('9'));
    let rows = items(&cat.root, &pc2);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["status"], "up-to-date");
    assert_eq!(rows[0]["installed"]["source_rev"], new_rev);
    let mut others: Vec<_> = rows[0]["installed"]["other_builds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rev| rev.as_str().unwrap().to_owned())
        .collect();
    others.sort();
    assert_eq!(others, [old_rev.clone(), rev('9')]);
    // Without the current build the latest known pin's build is the row.
    let pc5 = Pc::new();
    pc5.port_build("fixture-source", &rev('9'));
    pc5.port_build("fixture-source", &old_rev);
    let rows = items(&cat.root, &pc5);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["status"], "update-available");
    assert_eq!(rows[0]["installed"]["other_builds"], json!([rev('9')]));
    let pc3 = Pc::new();
    pc3.port_build("fixture-source", &rev('9'));
    assert_eq!(items(&cat.root, &pc3)[0]["status"], "installed-pin-unknown");
    // A record that does not match its folder is reported, not trusted.
    let pc4 = Pc::new();
    pc4.port_build("fixture-source", &new_rev);
    fs::write(
        pc4.data
            .join("ports/fixture-source/runtime")
            .join(&new_rev)
            .join("runtime.json"),
        serde_json::to_vec(
            &json!({"schema": "nosblox-port-runtime/v1", "package": "fixture-source",
            "rev": old_rev, "outputs": []}),
        )
        .unwrap(),
    )
    .unwrap();
    let item = &items(&cat.root, &pc4)[0];
    assert_eq!(item["status"], "installed-pin-unknown");
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .contains("could not be read")
    );
}

#[path = "test_paths.rs"]
mod test_paths;
