//! Capability reports, evidence, `inspect`, `fetch` and `blocklist` through the
//! real CLI binary (verification-and-tips.md section 6: VA5, VA7, VA8, VA9, VA14
//! and VA18 as far as a fixture reaches). Every run passes a temporary data
//! folder and a synthetic game folder. Nothing is downloaded, launched or
//! written to a real folder. The `install` and `fetch` steps behind game
//! admission are covered by the unit tests in `src/reports_tests.rs`.
#[path = "../../nosblox-core/tests/inspect_support.rs"]
mod inspect_support;
#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;

use inspect_support::*;
use nosblox_core::{
    deploy::{self, Change, Engine, Plan, PlanRequest, PresentRequirement},
    inspect,
    reports::{Lineage, ReportStore, Slot, SlotKind, append_lineage},
    trust::TrustStore,
    util::{self, sha256},
};
use port_fixture::Setup;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

// ---------------------------------------------------------------- helpers

struct Fixture {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root =
            port_fixture::temp_root().join(format!("nosblox-reports-cli-{}", util::unique_id()));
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
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    fn engine(&self) -> Engine {
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")]).unwrap()
    }
    /// Deploys through the engine, as cli.rs does: `install` cannot pass game
    /// admission on a synthetic SkyrimSE.exe.
    fn deploy(&self, changes: &[Change], kept: &[(&str, &[u8])]) -> Plan {
        let present: Vec<PresentRequirement> = kept
            .iter()
            .map(|(path, bytes)| {
                fs::write(self.game.join(path), bytes).unwrap();
                PresentRequirement {
                    path: (*path).into(),
                    sha256: sha256(bytes),
                    component: "skse64".into(),
                }
            })
            .collect();
        let plan = deploy::plan_with_present(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: true,
            },
            changes,
            &present,
        )
        .unwrap();
        let store = TrustStore::new(&self.data).unwrap();
        let collected = nosblox_core::reports::collect_plan(
            &self.data,
            &plan,
            Some(changes),
            &nosblox_core::reports::Options::default(),
        );
        for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() {
            store.approve(&required.artifact, true).unwrap();
        }
        self.engine().install(plan.clone(), changes).unwrap();
        plan
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn ok(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn refused(output: &Output) -> String {
    assert!(!output.status.success(), "the command succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn text(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}
/// Every file below `dir` with its bytes: equal maps mean a byte-identical tree.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(format!("{}/", path.display()), Vec::new());
                stack.push(path);
            } else {
                out.insert(path.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    out
}
fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}
fn check<'a>(evidence: &'a Value, id: &str) -> &'a str {
    evidence["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == id)
        .unwrap_or_else(|| panic!("no check {id}"))["outcome"]
        .as_str()
        .unwrap()
}
const CHECKS: [&str; 9] = [
    "hash-pin",
    "local-approval",
    "blocklist",
    "capability-report",
    "built-from-pinned-source",
    "antivirus",
    "dependency-scan",
    "reproducible-build",
    "curator-attestation",
];
/// The documented shape of `evidence`: a level and the nine checks in order.
fn assert_evidence_shape(evidence: &Value) {
    assert_eq!(keys(evidence), ["checks", "level"]);
    let ids: Vec<&str> = evidence["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|check| {
            assert_eq!(keys(check), ["id", "outcome"]);
            assert!(check["outcome"].is_string());
            check["id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(ids, CHECKS);
    assert!(matches!(
        evidence["level"].as_str(),
        Some("unverified" | "blocked")
    ));
}
const REPORT_KEYS: [&str; 11] = [
    "analysis",
    "analyzer",
    "capabilities",
    "format",
    "members",
    "notes",
    "pe",
    "reason",
    "schema_version",
    "sha256",
    "size",
];
const DIFF_KEYS: [&str; 6] = [
    "added",
    "baseline_sha256",
    "notes_added",
    "notes_removed",
    "reason",
    "removed",
];
fn network_pe() -> Vec<u8> {
    pe_importing(true, "ws2_32.dll", &["connect"])
}
fn plain_pe() -> Vec<u8> {
    pe_importing(true, "kernel32.dll", &["Sleep"])
}
fn spawning_pe() -> Vec<u8> {
    pe_importing(true, "kernel32.dll", &["CreateProcessW"])
}

/// A catalog whose `skycraft` release archive is this synthetic ZIP: the
/// repository manifests with the archive pin and the extract-to members replaced.
struct Release {
    catalog: PathBuf,
    archive: Vec<u8>,
    dll: Vec<u8>,
    inner: Vec<u8>,
}
fn release(f: &Fixture, dll: &[u8]) -> Release {
    let inner = zip(&[(
        "a/Tool.class",
        &class_referencing(&["java/lang/ProcessBuilder"]),
    )]);
    let archive = zip(&[
        ("SKSE/Plugins/SkyCraft.dll", dll),
        ("SKSE/Plugins/SkyCraft/Minecraft.zip", &inner),
    ]);
    let manifests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../manifests");
    let catalog = f.root.join("catalog");
    fs::create_dir_all(catalog.join("manifests")).unwrap();
    for name in ["components.json", "bo2rust.json"] {
        fs::copy(manifests.join(name), catalog.join("manifests").join(name)).unwrap();
    }
    let mut package: Value =
        serde_json::from_slice(&fs::read(manifests.join("skycraft.json")).unwrap()).unwrap();
    let artifact = package["artifacts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|artifact| artifact["id"] == "skycraft")
        .unwrap();
    artifact["filename"] = "SkyCraft-fixture.zip".into();
    artifact["size"] = archive.len().into();
    artifact["sha256"] = sha256(&archive).into();
    let operation = package["passthrough"]["operations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|operation| operation["op"] == "extract-to")
        .unwrap();
    operation["members"] = json!([
        {"source": "SKSE/Plugins/SkyCraft.dll", "destination": "SKSE/Plugins/SkyCraft.dll",
         "size": dll.len(), "sha256": sha256(dll)},
        {"source": "SKSE/Plugins/SkyCraft/Minecraft.zip", "destination": "SKSE/Plugins/SkyCraft/Minecraft.zip",
         "size": inner.len(), "sha256": sha256(&inner)},
    ]);
    fs::write(
        catalog.join("manifests/skycraft.json"),
        serde_json::to_vec_pretty(&package).unwrap(),
    )
    .unwrap();
    Release {
        catalog,
        archive,
        dll: dll.to_vec(),
        inner,
    }
}
fn cache(f: &Fixture, bytes: &[u8]) {
    fs::create_dir_all(f.data.join("cache")).unwrap();
    fs::write(f.data.join("cache").join(sha256(bytes)), bytes).unwrap();
}
fn with_catalog<'a>(release: &'a Release, args: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec!["--catalog-dir", release.catalog.to_str().unwrap()];
    all.extend_from_slice(args);
    all
}
const PLUGIN: &str = "Data/SKSE/Plugins/SkyCraft.dll";

// ---------------------------------------------------------------- VA7, VA14: plan

#[test]
fn va7_plan_json_gains_its_members_next_to_required_approvals_and_writes_nothing() {
    let f = Fixture::new();
    let release = release(&f, &network_pe());
    let args = with_catalog(&release, &["plan", "skycraft", "--json"]);
    let archive_hash = sha256(&release.archive);

    // The archive is not cached: no report, and the data folder stays empty.
    let plan = ok(&f.run(&args));
    assert_eq!(plan["capability_reports"], json!({}));
    assert_eq!(plan["capability_diffs"], json!({}));
    let unavailable = plan["capability_unavailable"].as_array().unwrap();
    assert_eq!(
        unavailable[0],
        json!({"name": "artifact:skycraft", "sha256": archive_hash, "reason": "archive-not-cached"})
    );
    assert!(unavailable.iter().any(|entry| entry["name"] == PLUGIN));
    assert_evidence_shape(&plan["evidence"]);
    assert_eq!(plan["evidence"]["level"], "unverified");
    assert_eq!(check(&plan["evidence"], "hash-pin"), "not-checked");
    assert_eq!(
        check(&plan["evidence"], "capability-report"),
        "not-available"
    );
    assert_eq!(check(&plan["evidence"], "local-approval"), "missing");
    assert_eq!(check(&plan["evidence"], "blocklist"), "not-listed");
    assert_eq!(
        check(&plan["evidence"], "built-from-pinned-source"),
        "not-applicable"
    );
    assert_eq!(
        fs::read_dir(&f.data).unwrap().count(),
        0,
        "plan --json wrote to the data folder"
    );
    // Existing members are all still there; the new ones are additions.
    assert_eq!(
        keys(&plan),
        [
            "adds",
            "approvals_digest",
            "capability_diffs",
            "capability_reports",
            "capability_unavailable",
            "components",
            "created_directories",
            "digest",
            "evidence",
            "external_state",
            "game_root",
            "kept_in_place",
            "missing_components",
            "overwrites",
            "package",
            "plan",
            "required_approvals",
        ]
    );
    assert_eq!(keys(&plan["required_approvals"]), ["download", "native"]);
    assert!(plan["plan"].get("capability_reports").is_none());
    assert!(plan["digest"].is_null());

    // A planted report for a hash that is not approved and not cached is not shown.
    let store = ReportStore::new(&f.data).unwrap();
    let mut planted = inspect::analyze("x", &plain_pe());
    planted.sha256 = archive_hash.clone();
    store.write(&planted).unwrap();
    let before = tree(&f.data);
    let plan = ok(&f.run(&args));
    assert_eq!(plan["capability_reports"], json!({}));
    assert_eq!(tree(&f.data), before);

    // Cached: one report per native artifact and per written container.
    cache(&f, &release.archive);
    let before = (tree(&f.data), tree(&f.game));
    let plan = ok(&f.run(&args));
    assert_eq!(
        (tree(&f.data), tree(&f.game)),
        before,
        "plan --json wrote something"
    );
    let reports = plan["capability_reports"].as_object().unwrap();
    let mut expected = [
        archive_hash.clone(),
        sha256(&release.dll),
        sha256(&release.inner),
    ];
    expected.sort();
    assert_eq!(
        reports.keys().collect::<Vec<_>>(),
        expected.iter().collect::<Vec<_>>()
    );
    for (hash, report) in reports {
        assert_eq!(keys(report), REPORT_KEYS);
        assert_eq!(report["sha256"], hash.as_str());
        assert_eq!(report["analysis"], "full");
    }
    // The computed report, not the planted one.
    assert_eq!(reports[&archive_hash]["capabilities"][0]["id"], "network");
    assert_eq!(
        reports[&archive_hash]["capabilities"][1]["id"],
        "process-start"
    );
    assert_eq!(
        reports[&sha256(&release.dll)]["capabilities"],
        json!([{"id": "network", "count": 1, "evidence": ["ws2_32.dll!connect"]}])
    );
    let diffs = plan["capability_diffs"].as_object().unwrap();
    assert_eq!(diffs.len(), 3);
    for diff in diffs.values() {
        assert_eq!(keys(diff), DIFF_KEYS);
        assert_eq!(diff["reason"], "no-baseline");
        assert!(diff["baseline_sha256"].is_null());
    }
    // The other archives are still not on this PC.
    assert_eq!(check(&plan["evidence"], "hash-pin"), "not-checked");
    assert_eq!(
        check(&plan["evidence"], "capability-report"),
        "not-available"
    );
    assert!(
        plan["capability_unavailable"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["name"] != "artifact:skycraft" && entry["name"] != PLUGIN)
    );

    // An earlier approved version of the plugin, with its stored report.
    let old = spawning_pe();
    store.write(&inspect::analyze("x", &old)).unwrap();
    let slot = Slot {
        name: PLUGIN.into(),
        sha256: sha256(&old),
        kind: SlotKind::Written,
        native: true,
    };
    append_lineage(&f.data, "skycraft", std::slice::from_ref(&slot)).unwrap();
    let before = tree(&f.data);
    let plan = ok(&f.run(&args));
    assert_eq!(tree(&f.data), before);
    assert_eq!(
        plan["capability_diffs"][sha256(&release.dll)],
        json!({"baseline_sha256": sha256(&old), "reason": null, "added": ["network"],
               "removed": ["process-start"], "notes_added": [], "notes_removed": []})
    );
    // A corrupt lineage record is one warning; stdout stays the JSON document.
    fs::write(f.data.join("reports/lineage.json"), b"{ not json").unwrap();
    let output = f.run(&args);
    let plan = ok(&output);
    assert_eq!(
        plan["capability_diffs"][sha256(&release.dll)]["reason"],
        "lineage-unreadable"
    );
    assert!(plan["capability_diffs"][sha256(&release.dll)]["baseline_sha256"].is_null());
    let warnings = String::from_utf8_lossy(&output.stderr);
    assert!(
        warnings.starts_with("warning: the lineage record could not be read"),
        "{warnings}"
    );
}

// ---------------------------------------------------------------- VA5, VA7: inspect

#[test]
fn va7_inspect_prints_reports_only_and_writes_only_the_report_store() {
    let f = Fixture::new();
    let release = release(&f, &network_pe());
    let args = with_catalog(&release, &["inspect", "skycraft", "--json"]);
    // Not cached: nothing can be computed and nothing is written.
    let result = ok(&f.run(&args));
    // TV12: `signatures` is new; a passthrough package has no source fact.
    assert_eq!(
        keys(&result),
        ["diffs", "package", "reports", "signatures", "unavailable"]
    );
    assert_eq!(result["package"], "skycraft");
    assert_eq!(result["reports"], json!({}));
    assert_eq!(result["signatures"], json!({}));
    assert_eq!(result["unavailable"][0]["reason"], "archive-not-cached");
    assert_eq!(fs::read_dir(&f.data).unwrap().count(), 0);

    cache(&f, &release.archive);
    // A planted report for the unapproved archive is replaced by the computed one.
    let store = ReportStore::new(&f.data).unwrap();
    let mut planted = inspect::analyze("x", &plain_pe());
    planted.sha256 = sha256(&release.archive);
    store.write(&planted).unwrap();
    let cache_before = tree(&f.data.join("cache"));
    let game_before = tree(&f.game);
    let result = ok(&f.run(&args));
    assert_eq!(result["reports"].as_object().unwrap().len(), 3);
    assert!(
        result.get("evidence").is_none(),
        "inspect prints no evidence"
    );
    for diff in result["diffs"].as_object().unwrap().values() {
        assert_eq!(keys(diff), DIFF_KEYS);
    }
    // Only `<data>/reports/` was written: the three reports, no lineage.
    let mut top: Vec<String> = fs::read_dir(&f.data)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    top.sort();
    assert_eq!(top, ["cache", "reports"]);
    assert_eq!(tree(&f.data.join("cache")), cache_before);
    assert_eq!(tree(&f.game), game_before);
    let mut stored: Vec<String> = fs::read_dir(f.data.join("reports"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    stored.sort();
    // Each report and, beside it, its signature fact (TV12).
    let mut expected: Vec<String> = [&release.archive, &release.dll, &release.inner]
        .iter()
        .flat_map(|bytes| {
            [
                format!("{}.json", sha256(bytes)),
                format!("{}.signature.json", sha256(bytes)),
            ]
        })
        .collect();
    expected.sort();
    assert_eq!(stored, expected);
    // One fact per report. None of these files is a PE read from disk.
    let signatures = result["signatures"].as_object().unwrap();
    assert_eq!(
        signatures.keys().collect::<Vec<_>>(),
        result["reports"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        signatures[&sha256(&release.dll)]["reason"],
        "inside-archive"
    );
    assert_eq!(signatures[&sha256(&release.archive)]["reason"], "not-pe");
    for fact in signatures.values() {
        assert_eq!(fact["result"], "not-checked");
        assert_eq!(fact["revocation"], "not-checked");
        assert_eq!(fact["catalog"], "not-checked");
    }
    let stored_fact: Value = serde_json::from_slice(
        &fs::read(
            f.data
                .join("reports")
                .join(format!("{}.signature.json", sha256(&release.dll))),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored_fact, signatures[&sha256(&release.dll)]);
    let on_disk: Value = serde_json::from_slice(
        &fs::read(
            f.data
                .join("reports")
                .join(format!("{}.json", sha256(&release.archive))),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(on_disk, result["reports"][sha256(&release.archive)]);
    assert_eq!(on_disk["capabilities"][0]["id"], "network");

    // Human output: the slot, its hash, the state sentence and the evidence.
    let human = text(&f.run(&with_catalog(&release, &["inspect", "skycraft"])));
    assert!(
        human.starts_with("This package says it downloads more code when it runs.\n"),
        "{human}"
    );
    let plugin = format!(
        "REPORT {PLUGIN} | sha256 {}\n  can: use the network (1)\n  No earlier approved version of this file to compare with.\n    network: ws2_32.dll!connect\n  signature: Not checked: the file was read from inside an archive.\n",
        sha256(&release.dll)
    );
    assert!(human.contains(&plugin), "{human}");
    assert!(
        human.contains("  No capability report: the archive is not downloaded yet.\n"),
        "{human}"
    );
    assert!(human.lines().all(|line| line.trim() != "can:"));

    // `inspect` fails as `plan --json` does, and never approves or downloads.
    assert!(!f.data.join("approvals").exists() && !f.data.join("downloads").exists());
    TrustStore::new(&f.data)
        .unwrap()
        .blocklist_add(&sha256(&release.dll), "synthetic revocation")
        .unwrap();
    assert!(refused(&f.run(&args)).starts_with("REVOKED_HASH:"));
    assert!(refused(&f.run(&["inspect", "other"])).starts_with("UNSUPPORTED_PACKAGE:"));
}

// ---------------------------------------------------------------- VA7, VA8: status

#[test]
fn va8_status_json_reports_blocked_only_for_a_listed_hash() {
    let f = Fixture::new();
    let loader = network_pe();
    let kept = plain_pe();
    let plan = f.deploy(
        &[Change {
            path: "skse64_loader.exe".into(),
            bytes: loader.clone(),
        }],
        &[("skse64_1_6_1170.dll", &kept)],
    );
    let before = tree(&f.data);
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(
        tree(&f.data),
        before,
        "status --json wrote to the data folder"
    );
    let item = &status[0];
    // Existing members are unchanged; `evidence` and RV2's `game_missing` are the additions.
    assert_eq!(
        keys(item),
        [
            "approval_error",
            "components",
            "drift_error",
            "evidence",
            "external_state",
            "game_drift",
            "game_missing",
            "game_root",
            "last_step",
            "native_approved",
            "package",
            "package_sha256",
            "sequence",
            "session_active",
            "session_error",
            "state",
            "version",
        ]
    );
    assert_eq!(item["native_approved"], true);
    let evidence = &item["evidence"];
    assert_evidence_shape(evidence);
    assert_eq!(evidence["level"], "unverified");
    // `status` hashes only the kept files, so it never says `matches`.
    assert_eq!(check(evidence, "hash-pin"), "not-checked");
    assert_eq!(check(evidence, "local-approval"), "present");
    assert_eq!(check(evidence, "blocklist"), "not-listed");
    // No stored report of an approved slot yet.
    assert_eq!(check(evidence, "capability-report"), "not-available");
    assert_eq!(
        check(evidence, "built-from-pinned-source"),
        "not-applicable"
    );
    // Plain `status` is unchanged.
    let plain = ok(&f.run(&["status"]));
    assert!(plain[0].get("evidence").is_none());

    // With the lineage entries and stored reports an install leaves behind.
    let store = ReportStore::new(&f.data).unwrap();
    let slots: Vec<Slot> = nosblox_core::reports::plan_slots(&plan).unwrap();
    assert_eq!(slots.len(), 2);
    for bytes in [&loader, &kept] {
        store.write(&inspect::analyze("x", bytes)).unwrap();
    }
    append_lineage(&f.data, "skycraft", &slots).unwrap();
    let before = tree(&f.data);
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(tree(&f.data), before);
    assert_eq!(check(&status[0]["evidence"], "capability-report"), "ran");
    // A stored report without its lineage entry is not used.
    fs::remove_file(f.data.join("reports/lineage.json")).unwrap();
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(
        check(&status[0]["evidence"], "capability-report"),
        "not-available"
    );

    // Control: a changed kept file is a mismatch, not a level.
    fs::write(f.game.join("skse64_1_6_1170.dll"), b"changed").unwrap();
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(check(&status[0]["evidence"], "hash-pin"), "mismatch");
    assert_eq!(status[0]["evidence"]["level"], "unverified");
    fs::write(f.game.join("skse64_1_6_1170.dll"), &kept).unwrap();
    // Control: a drifted game is not a level either.
    fs::write(f.game.join("SkyrimSE.exe"), b"changed synthetic executable").unwrap();
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(status[0]["game_drift"], true);
    assert_eq!(status[0]["evidence"]["level"], "unverified");
    assert_eq!(check(&status[0]["evidence"], "hash-pin"), "not-checked");

    // One approval record removed.
    let approval = f
        .data
        .join("approvals")
        .join(format!("{}.json", sha256(&loader)));
    let saved = fs::read(&approval).unwrap();
    fs::remove_file(&approval).unwrap();
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(status[0]["native_approved"], false);
    assert_eq!(check(&status[0]["evidence"], "local-approval"), "missing");
    assert_eq!(status[0]["evidence"]["level"], "unverified");
    fs::write(&approval, saved).unwrap();

    // An invalid blocklist file is `unreadable`, never `not-listed`.
    fs::write(f.data.join("blocklist.json"), b"{ not json").unwrap();
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(check(&status[0]["evidence"], "blocklist"), "unreadable");
    assert_eq!(status[0]["evidence"]["level"], "unverified");
    fs::remove_file(f.data.join("blocklist.json")).unwrap();

    // The loader's hash goes on the blocklist: `blocked`, existing fields as before.
    let added = f.run(&[
        "blocklist",
        "add",
        &sha256(&loader),
        "--reason",
        "synthetic revocation",
        "--yes",
    ]);
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    let status = ok(&f.run(&["status", "--json"]));
    let item = &status[0];
    assert_eq!(item["evidence"]["level"], "blocked");
    assert_eq!(check(&item["evidence"], "blocklist"), "listed");
    assert_eq!(item["native_approved"], false);
    assert!(
        item["approval_error"]
            .as_str()
            .unwrap()
            .starts_with("REVOKED_HASH:")
    );
    assert_evidence_shape(&item["evidence"]);
}

#[test]
fn va8_control_plan_json_with_a_revoked_hash_fails_and_prints_no_evidence() {
    let f = Fixture::new();
    let release = release(&f, &network_pe());
    TrustStore::new(&f.data)
        .unwrap()
        .blocklist_add(&sha256(&release.dll), "synthetic revocation")
        .unwrap();
    let output = f.run(&with_catalog(&release, &["plan", "skycraft", "--json"]));
    assert!(refused(&output).starts_with("REVOKED_HASH:"));
    assert!(output.stdout.is_empty());
}

/// Review finding reports-cli-4: `plan --json` takes its blocklist outcome from
/// the hashes `install` checks. Those are more than the ones that make the
/// plan itself fail: the pins of the manifest's `require-file` operations and
/// the game executable in the folder are checked only by `install`.
#[test]
fn va8_plan_json_reports_blocked_for_a_hash_that_only_install_refuses() {
    let manifest: Value = serde_json::from_slice(
        &fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../manifests/skycraft.json"))
            .unwrap(),
    )
    .unwrap();
    let pinned = manifest["passthrough"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|operation| operation["op"] == "require-file")
        .unwrap()["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    let on_disk = sha256(b"synthetic executable; never launched");
    for (label, hash) in [("require-file pin", pinned), ("game executable", on_disk)] {
        let f = Fixture::new();
        let release = release(&f, &network_pe());
        let args = with_catalog(&release, &["plan", "skycraft", "--json"]);
        // Control: nothing is listed.
        let plan = ok(&f.run(&args));
        assert_eq!(
            check(&plan["evidence"], "blocklist"),
            "not-listed",
            "{label}"
        );
        assert_eq!(plan["evidence"]["level"], "unverified", "{label}");

        TrustStore::new(&f.data)
            .unwrap()
            .blocklist_add(&hash, "synthetic revocation")
            .unwrap();
        let before = (tree(&f.data), tree(&f.game));
        // The plan is still printed: its own error path is unchanged.
        let listed = ok(&f.run(&args));
        assert_evidence_shape(&listed["evidence"]);
        assert_eq!(check(&listed["evidence"], "blocklist"), "listed", "{label}");
        assert_eq!(listed["evidence"]["level"], "blocked", "{label}");
        // Everything else the plan says is as it was (the plan itself holds
        // a fresh transaction id on every run).
        for member in [
            "adds",
            "overwrites",
            "kept_in_place",
            "missing_components",
            "required_approvals",
            "components",
            "digest",
            "capability_reports",
            "capability_unavailable",
        ] {
            assert_eq!(listed[member], plan[member], "{label}: {member}");
        }
        assert_eq!((tree(&f.data), tree(&f.game)), before, "{label}");
    }
}

// ---------------------------------------------------------------- VA9: blocklist

#[test]
fn va9_blocklist_commands_confirm_validate_and_keep_the_file_loadable() {
    let f = Fixture::new();
    let path = f.data.join("blocklist.json");
    let (a, b) = (sha256(b"a"), sha256(b"b"));
    assert_eq!(
        ok(&f.run(&["blocklist", "list", "--json"])),
        json!({"schema_version": 1, "revoked": []})
    );
    assert_eq!(
        text(&f.run(&["blocklist", "list"])),
        "Your own blocklist is empty.\n"
    );
    assert!(!path.exists(), "list wrote a file");

    // Without --yes the answer comes from stdin; an empty answer is a refusal.
    for args in [
        vec!["blocklist", "add", &a, "--reason", "first reason"],
        vec!["blocklist", "remove", &a],
    ] {
        assert!(refused(&f.run(&args)).starts_with("CONFIRMATION_REQUIRED:"));
        assert!(!path.exists());
    }
    let added = text(&f.run(&["blocklist", "add", &a, "--reason", "first reason", "--yes"]));
    assert_eq!(
        added,
        format!("{a}  first reason\nAdded to your own blocklist.\n")
    );
    text(&f.run(&["blocklist", "add", &b, "--reason", "second reason", "--yes"]));
    let listed = ok(&f.run(&["blocklist", "list", "--json"]));
    assert_eq!(
        listed,
        json!({"schema_version": 1, "revoked": [
            {"sha256": a, "reason": "first reason"}, {"sha256": b, "reason": "second reason"}
        ]})
    );
    // The file is the shape `list --json` prints, and the normal reader loads it.
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        listed
    );
    assert_eq!(
        text(&f.run(&["blocklist", "list"])),
        format!("{a}  first reason\n{b}  second reason\n")
    );
    let store = TrustStore::new(&f.data).unwrap();
    assert_eq!(
        store
            .check_hashes(std::slice::from_ref(&a))
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );

    // Each of these leaves the file byte-identical and loadable.
    let before = fs::read(&path).unwrap();
    let duplicate = text(&f.run(&[
        "blocklist",
        "add",
        &a,
        "--reason",
        "another reason",
        "--yes",
    ]));
    assert!(
        duplicate.ends_with(
            "Already on your own blocklist; nothing was changed and the stored reason is kept.\n"
        ),
        "{duplicate}"
    );
    let c = sha256(b"c");
    let long = "r".repeat(4097);
    for (args, code) in [
        (
            vec!["blocklist", "add", &c, "--reason", "a\ttab", "--yes"],
            "INVALID_BLOCKLIST:",
        ),
        (
            vec!["blocklist", "add", &c, "--reason", "  ", "--yes"],
            "INVALID_BLOCKLIST:",
        ),
        (
            vec!["blocklist", "add", &c, "--reason", &long, "--yes"],
            "INVALID_BLOCKLIST:",
        ),
        (
            vec!["blocklist", "add", "ABC", "--reason", "reason", "--yes"],
            "INVALID_HASH:",
        ),
        (
            vec!["blocklist", "remove", "not-a-hash", "--yes"],
            "INVALID_HASH:",
        ),
    ] {
        let error = refused(&f.run(&args));
        assert!(error.starts_with(code), "{args:?}: {error}");
        assert_eq!(fs::read(&path).unwrap(), before, "{args:?}");
    }
    // The operation lock is held by another command: BUSY, nothing changes.
    let engine = f.engine();
    let lock = engine.lock().unwrap();
    for args in [
        vec!["blocklist", "add", &c, "--reason", "reason", "--yes"],
        vec!["blocklist", "remove", &a, "--yes"],
    ] {
        assert!(refused(&f.run(&args)).starts_with("BUSY:"), "{args:?}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    // `list` takes no lock.
    assert_eq!(ok(&f.run(&["blocklist", "list", "--json"])), listed);
    drop(lock);
    assert_eq!(store.blocklist_entries().unwrap().len(), 2);

    let removed = text(&f.run(&["blocklist", "remove", &a, "--yes"]));
    assert_eq!(removed, format!("{a}\nRemoved from your own blocklist.\n"));
    store.check_hashes(std::slice::from_ref(&a)).unwrap();
    let again = text(&f.run(&["blocklist", "remove", &a, "--yes"]));
    assert!(
        again.ends_with("Not on your own blocklist; nothing was changed.\n"),
        "{again}"
    );
    text(&f.run(&["blocklist", "remove", &b, "--yes"]));
    // Removing the last entry leaves an empty list.
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        json!({"schema_version": 1, "revoked": []})
    );

    // A file that does not load is reported and left unchanged.
    fs::write(&path, b"{ not json").unwrap();
    for args in [
        vec!["blocklist", "add", &c, "--reason", "reason", "--yes"],
        vec!["blocklist", "remove", &c, "--yes"],
        vec!["blocklist", "list", "--json"],
    ] {
        assert!(
            refused(&f.run(&args)).starts_with("INVALID_BLOCKLIST:"),
            "{args:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"{ not json");
    }
}

// SkyCraft launch approval and revocation checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn va9_a_listed_hash_stops_launch_and_leaves_uninstall_usable() {
    let f = Fixture::new();
    let loader = network_pe();
    f.deploy(
        &[Change {
            path: "skse64_loader.exe".into(),
            bytes: loader.clone(),
        }],
        &[],
    );
    text(&f.run(&[
        "blocklist",
        "add",
        &sha256(&loader),
        "--reason",
        "synthetic revocation",
        "--yes",
    ]));
    let error = refused(&f.run(&["launch", "skycraft", "--yes"]));
    assert!(error.contains("REVOKED_HASH"), "{error}");
    assert!(error.contains("synthetic revocation"), "{error}");
    assert!(!f.data.join("sessions").exists());
    // Adding a hash deleted nothing: the deployed file and its approval remain.
    assert!(f.game.join("skse64_loader.exe").is_file());
    assert!(
        f.data
            .join("approvals")
            .join(format!("{}.json", sha256(&loader)))
            .is_file()
    );
    let restored = f.run(&["uninstall", "skycraft", "--yes"]);
    assert!(
        restored.status.success(),
        "{}",
        String::from_utf8_lossy(&restored.stderr)
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    assert!(f.run(&["verify", "skycraft", "--full"]).status.success());
}

// ---------------------------------------------------------------- VA14: launch

// SkyCraft launch approval and revocation checks require Windows Job Objects.
#[cfg(windows)]
#[test]
fn va14_launch_stores_no_report_and_prints_no_state_sentence() {
    let f = Fixture::new();
    let loader = network_pe();
    f.deploy(
        &[Change {
            path: "skse64_loader.exe".into(),
            bytes: loader.clone(),
        }],
        &[],
    );
    fs::remove_file(
        f.data
            .join("approvals")
            .join(format!("{}.json", sha256(&loader))),
    )
    .unwrap();
    // The operation lock file is the only thing a refused launch may leave.
    let lock = f.data.join("operation.lock").display().to_string();
    let mut before = tree(&f.data);
    before.remove(&lock);
    let output = f.run(&["launch", "skycraft", "--yes"]);
    assert!(refused(&output).contains("CONFIRMATION_REQUIRED"));
    let shown = String::from_utf8(output.stdout).unwrap();
    // The approval line as before, with nothing in front of it.
    assert!(
        shown.starts_with(&format!(
            "NATIVE APPROVAL: skse64_loader.exe | {} bytes | sha256 {} | source local-fixture\n",
            loader.len(),
            sha256(&loader)
        )),
        "{shown}"
    );
    assert!(
        !shown.contains("can:") && !shown.contains("capabilit"),
        "{shown}"
    );
    assert!(
        !f.data.join("reports").exists(),
        "launch wrote a report or lineage"
    );
    let mut after = tree(&f.data);
    after.remove(&lock);
    assert!(after == before, "a refused launch changed the data folder");
}

// ---------------------------------------------------------------- VA18: fetch

#[test]
fn va18_fetch_refuses_through_the_cli_and_changes_nothing() {
    let f = Fixture::new();
    let digest = "0".repeat(64);
    let before = (tree(&f.data), tree(&f.game));
    // A fixture plan has no digest, so every digest is a changed plan.
    for expected in [digest.as_str(), "not-a-digest"] {
        let output = f.run(&[
            "fetch",
            "skycraft",
            "--expect-plan",
            expected,
            "--approve-download",
            "--json",
        ]);
        assert!(refused(&output).starts_with("PLAN_CHANGED:"));
        assert!(output.stdout.is_empty());
    }
    // `--yes` and `--approve-native` do not exist on this command.
    for flag in ["--yes", "--approve-native"] {
        let output = f.run(&[
            "fetch",
            "skycraft",
            "--expect-plan",
            &digest,
            "--approve-download",
            flag,
        ]);
        assert_eq!(output.status.code(), Some(2));
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            error.contains(&format!("unexpected argument '{flag}'")),
            "{error}"
        );
    }
    // The digest is required, and a port has no archive to fetch.
    assert_eq!(
        f.run(&["fetch", "skycraft", "--approve-download"])
            .status
            .code(),
        Some(2)
    );
    let port = f.run(&[
        "fetch",
        "bo2rust",
        "--expect-plan",
        &digest,
        "--approve-download",
    ]);
    assert!(refused(&port).starts_with("UNSUPPORTED_PACKAGE:"));
    assert_eq!(
        (tree(&f.data), tree(&f.game)),
        before,
        "a refused fetch wrote something"
    );

    // A revoked hash is refused before the digest is even compared.
    let manifest: Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    let archive = manifest["artifacts"][0]["sha256"].as_str().unwrap();
    TrustStore::new(&f.data)
        .unwrap()
        .blocklist_add(archive, "synthetic revocation")
        .unwrap();
    let before = (tree(&f.data), tree(&f.game));
    let output = f.run(&[
        "fetch",
        "skycraft",
        "--expect-plan",
        &digest,
        "--approve-download",
        "--json",
    ]);
    assert!(refused(&output).starts_with("REVOKED_HASH:"));
    assert_eq!((tree(&f.data), tree(&f.game)), before);
    assert!(!f.data.join("cache").exists() && !f.data.join("downloads").exists());
}

// ---------------------------------------------------------------- ports

fn run_port(setup: &Setup, args: &[&str]) -> Output {
    // An empty Steam root keeps detection away from this PC's real library.
    let steam = setup.root.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .arg("--data-dir")
        .arg(&setup.data)
        .arg("--steam-root")
        .arg(&steam)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Writes synthetic outputs and their `runtime.json`, as `prepare` records them.
/// The output names come from the loaded package.
fn seed(setup: &Setup, files: &[&[u8]]) -> Vec<(String, String)> {
    let dir = setup.runtime_dir();
    let mut outputs = Vec::new();
    let mut named = Vec::new();
    for (index, name) in port_fixture::OUTPUTS.iter().enumerate() {
        let bytes = files[index % files.len()];
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        outputs.push(json!({"path": name, "size": bytes.len(), "sha256": sha256(bytes)}));
        named.push(((*name).to_owned(), sha256(bytes)));
    }
    fs::write(
        dir.join("runtime.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": "nosblox-port-runtime/v1", "package": "bo2rust",
            "rev": setup.rev(), "outputs": outputs,
        }))
        .unwrap(),
    )
    .unwrap();
    named
}

#[test]
fn va7_plan_for_the_port_is_byte_identical_to_before() {
    let setup = Setup::new("reports-port-plan");
    let output = run_port(&setup, &["plan", "bo2rust", "--json"]);
    let data = setup.data.canonicalize().unwrap();
    let port = data.join("ports").join("bo2rust");
    let expected = json!({
        "next": "game",
        "package": "bo2rust",
        "remove": {"keep": [], "package": "bo2rust", "remove": []},
        "steps": [
            {"command": "nosblox plan bo2rust --game-dir <Black Ops 2 folder>",
             "done": false, "step": "game", "writes": []},
            {"command": "nosblox prepare bo2rust --source <BO2Rust checkout> --yes --approve-native",
             "done": false, "step": "prepare", "writes": [port.join("runtime").join(setup.rev()), port.join("active")]},
            {"command": "nosblox port-assets bo2rust --import <prepared folder> --yes",
             "done": false, "step": "import", "writes": [port.join("assets")]},
            {"command": "nosblox launch bo2rust --yes",
             "done": false, "step": "launch", "writes": [port.join("active"), port.join("sessions"), port.join("saves")]},
        ],
    });
    assert_eq!(
        text(&output),
        format!("{}\n", serde_json::to_string_pretty(&expected).unwrap())
    );
}

#[test]
fn va7_va8_port_status_json_carries_reports_diffs_and_evidence_and_writes_nothing() {
    let setup = Setup::new("reports-port-status");
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    // Existing members in their order's set; the additions next to them.
    assert_eq!(
        keys(&status),
        [
            "active",
            "content",
            "evidence",
            "package",
            "prepared",
            "runtime",
            "session",
            "sourceSignature",
            "sourceSignatureLines"
        ]
    );
    // HX16: no fact until `prepare` records one; the sentence says so.
    assert!(status["sourceSignature"].is_null());
    assert_eq!(
        status["sourceSignatureLines"],
        json!(["No source signature fact recorded yet: prepare records it from the checkout."])
    );
    assert_eq!(
        keys(&status["runtime"]),
        [
            "approved",
            "built",
            "diffs",
            "outputs",
            "reports",
            "rev",
            "unavailable"
        ]
    );
    // Not built: every declared output is listed without a hash.
    let unavailable: Vec<Value> = port_fixture::OUTPUTS
        .iter()
        .map(|name| json!({"name": name, "sha256": null, "reason": "runtime-not-built"}))
        .collect();
    assert_eq!(status["runtime"]["unavailable"], json!(unavailable));
    assert_eq!(status["runtime"]["reports"], json!({}));
    assert_eq!(status["runtime"]["diffs"], json!({}));
    let evidence = &status["evidence"];
    assert_evidence_shape(evidence);
    assert_eq!(check(evidence, "hash-pin"), "not-checked");
    assert_eq!(check(evidence, "local-approval"), "missing");
    assert_eq!(check(evidence, "capability-report"), "not-available");
    assert_eq!(
        check(evidence, "built-from-pinned-source"),
        "not-applicable"
    );

    // Built from two PEs and a header-only Mach-O executable.
    let mach = macho(true, false);
    let named = seed(&setup, &[&network_pe(), &plain_pe(), &mach]);
    let before = tree(&setup.data);
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        tree(&setup.data),
        before,
        "port-status --json wrote to the data folder"
    );
    assert_eq!(status["runtime"]["built"], true);
    assert_eq!(status["runtime"]["approved"], false);
    assert_eq!(status["runtime"]["unavailable"], json!([]));
    let reports = status["runtime"]["reports"].as_object().unwrap();
    assert_eq!(reports.len(), 3);
    for (_, hash) in &named {
        let mut expected = REPORT_KEYS.to_vec();
        if reports[hash]["format"] == "macho" {
            expected.push("macho");
            expected.sort_unstable();
        }
        assert_eq!(keys(&reports[hash]), expected);
        assert_eq!(keys(&status["runtime"]["diffs"][hash]), DIFF_KEYS);
        assert_eq!(status["runtime"]["diffs"][hash]["reason"], "no-baseline");
    }
    assert_eq!(reports[&named[0].1]["capabilities"][0]["id"], "network");
    assert_eq!(reports[&named[2].1]["format"], "macho");
    assert_eq!(reports[&named[2].1]["analysis"], "full");
    assert_eq!(reports[&named[2].1]["notes"], json!(["no-imports"]));
    let evidence = &status["evidence"];
    // Every output was fully read, including Mach-O.
    assert_eq!(check(evidence, "capability-report"), "ran");
    assert_eq!(check(evidence, "hash-pin"), "matches");
    assert_eq!(check(evidence, "local-approval"), "missing");
    assert_eq!(check(evidence, "built-from-pinned-source"), "recorded");
    assert_eq!(evidence["level"], "unverified");
    setup.approve();
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(status["runtime"]["approved"], true);
    assert_eq!(check(&status["evidence"], "local-approval"), "present");
    assert_eq!(status["evidence"]["level"], "unverified");

    // An invalid blocklist file is `unreadable`; a revoked output is `blocked`.
    fs::write(setup.data.join("blocklist.json"), b"{ not json").unwrap();
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(check(&status["evidence"], "blocklist"), "unreadable");
    assert_eq!(status["evidence"]["level"], "unverified");
    fs::remove_file(setup.data.join("blocklist.json")).unwrap();
    TrustStore::new(&setup.data)
        .unwrap()
        .blocklist_add(&named[1].1, "synthetic revocation")
        .unwrap();
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(status["evidence"]["level"], "blocked");
    assert_eq!(check(&status["evidence"], "blocklist"), "listed");
    assert_eq!(status["runtime"]["approved"], false);
    TrustStore::new(&setup.data)
        .unwrap()
        .blocklist_remove(&named[1].1)
        .unwrap();

    // An output that no longer has its recorded bytes.
    fs::write(setup.runtime_dir().join(&named[0].0), b"changed").unwrap();
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(status["runtime"]["built"], false);
    assert_eq!(check(&status["evidence"], "hash-pin"), "mismatch");
    assert_eq!(
        check(&status["evidence"], "capability-report"),
        "not-available"
    );
    assert_eq!(status["evidence"]["level"], "unverified");
    assert_eq!(
        status["runtime"]["unavailable"],
        json!([{"name": named[0].0, "sha256": named[0].1, "reason": "hash-mismatch"}])
    );
    assert!(status["runtime"]["reports"].get(&named[0].1).is_none());
    assert!(!setup.data.join("reports").exists());
}

#[test]
fn va8_control_a_port_built_only_from_pe_files_gives_ran() {
    let setup = Setup::new("reports-port-pe");
    seed(&setup, &[&network_pe(), &plain_pe()]);
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(check(&status["evidence"], "capability-report"), "ran");
    assert_eq!(status["evidence"]["level"], "unverified");
}

#[test]
fn va5_inspect_stores_reports_of_hash_checked_outputs_only() {
    let setup = Setup::new("reports-port-inspect");
    // Not built: listed, nothing stored.
    let result = ok(&run_port(&setup, &["inspect", "bo2rust", "--json"]));
    // TV12 and HX16: `signatures`, and the source fact, null until `prepare`
    // records it.
    assert_eq!(
        keys(&result),
        [
            "diffs",
            "package",
            "reports",
            "signatures",
            "source_signature",
            "unavailable"
        ]
    );
    assert!(result["source_signature"].is_null());
    assert_eq!(result["signatures"], json!({}));
    assert_eq!(result["unavailable"].as_array().unwrap().len(), 3);
    assert_eq!(result["unavailable"][0]["reason"], "runtime-not-built");
    assert!(result["unavailable"][0]["sha256"].is_null());
    assert!(!setup.data.join("reports").exists());

    let named = seed(&setup, &[&network_pe(), &plain_pe(), &spawning_pe()]);
    let dir = setup.runtime_dir();
    // Cargo hard-links every build output; a second link must not matter.
    fs::hard_link(dir.join(&named[0].0), setup.root.join("deps-link")).unwrap();
    // The third output changes by one byte after its hash was recorded.
    let mut changed = spawning_pe();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(dir.join(&named[2].0), &changed).unwrap();
    let result = ok(&run_port(&setup, &["inspect", "bo2rust", "--json"]));
    assert_eq!(result["reports"].as_object().unwrap().len(), 2);
    assert!(
        result["reports"].get(&named[2].1).is_none(),
        "a report was returned for changed bytes"
    );
    assert_eq!(
        result["unavailable"],
        json!([{"name": named[2].0, "sha256": named[2].1, "reason": "hash-mismatch"}])
    );
    // Exactly the two hash-checked reports are stored, the hard-linked one included.
    let mut stored: Vec<String> = fs::read_dir(setup.data.join("reports"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    stored.sort();
    let mut expected = vec![
        format!("{}.json", named[0].1),
        format!("{}.json", named[1].1),
        format!("{}.signature.json", named[0].1),
        format!("{}.signature.json", named[1].1),
    ];
    expected.sort();
    assert_eq!(stored, expected);
    // A fact for each hash-checked output, none for the changed one. On
    // Windows the synthetic PE outputs carry no embedded signature.
    let signatures = result["signatures"].as_object().unwrap();
    assert_eq!(signatures.len(), 2);
    assert!(signatures.get(&named[2].1).is_none());
    for (_, hash) in &named[..2] {
        let expected = if cfg!(windows) {
            "no-embedded-signature"
        } else {
            "not-checked"
        };
        assert_eq!(signatures[hash]["result"], expected, "{signatures:?}");
    }
    assert!(!setup.data.join("approvals").exists());

    let human = String::from_utf8(run_port(&setup, &["inspect", "bo2rust"]).stdout).unwrap();
    assert!(
        human.contains(&format!(
            "REPORT {} | sha256 {}\n  can: use the network (1)\n",
            named[0].0, named[0].1
        )),
        "{human}"
    );
    assert!(
        human.contains("  No capability report: the file does not match its recorded hash.\n"),
        "{human}"
    );
    if cfg!(windows) {
        assert!(
            human.contains(
                "  signature: No embedded signature. Windows catalog signatures are not checked.\n"
            ),
            "{human}"
        );
    }
    // No source fact recorded yet (HX16).
    assert!(
        human.ends_with(&format!(
            "SOURCE bo2rust | rev {}\n  No source signature fact recorded yet: prepare records it from the checkout.\n",
            setup.rev()
        )),
        "{human}"
    );

    // An approved output that is gone: its stored report stands in for
    // `port-status`, and only because its slot has a lineage entry.
    fs::remove_file(dir.join(&named[1].0)).unwrap();
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert!(status["runtime"]["reports"].get(&named[1].1).is_none());
    let slot = Slot {
        name: named[1].0.clone(),
        sha256: named[1].1.clone(),
        kind: SlotKind::Output,
        native: true,
    };
    append_lineage(&setup.data, "bo2rust", std::slice::from_ref(&slot)).unwrap();
    assert!(
        nosblox_core::reports::read_lineage(&setup.data)
            .unwrap()
            .has(&Lineage::key("bo2rust", &named[1].0), &named[1].1)
    );
    let status = ok(&run_port(&setup, &["port-status", "bo2rust", "--json"]));
    assert_eq!(
        status["runtime"]["reports"][&named[1].1]["sha256"],
        named[1].1.as_str()
    );
    // `inspect` computes from bytes only: a missing file has no report.
    let result = ok(&run_port(&setup, &["inspect", "bo2rust", "--json"]));
    assert!(result["reports"].get(&named[1].1).is_none());
    assert!(
        result["unavailable"]
            .as_array()
            .unwrap()
            .contains(&json!({"name": named[1].0, "sha256": named[1].1, "reason": "file-missing"}))
    );
}

#[test]
fn va24_analyzer_one_is_missing_in_status_and_inspect_replaces_it() {
    assert_eq!(inspect::ANALYZER, 2);
    let f = Fixture::new();
    let deployed = release(&f, &network_pe());
    let plan = f.deploy(
        &[Change {
            path: PLUGIN.into(),
            bytes: deployed.dll.clone(),
        }],
        &[],
    );
    let slots = nosblox_core::reports::plan_slots(&plan).unwrap();
    append_lineage(&f.data, "skycraft", &slots).unwrap();
    let store = ReportStore::new(&f.data).unwrap();
    let current = inspect::analyze("x", &deployed.dll);
    store.write(&current).unwrap();
    // Control: analyzer 2 plus lineage is used by status.
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(check(&status[0]["evidence"], "capability-report"), "ran");
    let mut old = serde_json::to_value(&current).unwrap();
    old["analyzer"] = 1.into();
    let path = f
        .data
        .join("reports")
        .join(format!("{}.json", current.sha256));
    fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let before = tree(&f.data);
    let status = ok(&f.run(&["status", "--json"]));
    assert_eq!(
        check(&status[0]["evidence"], "capability-report"),
        "not-available"
    );
    assert_eq!(tree(&f.data), before);
    let diff = nosblox_core::reports::diff_reports(
        &inspect::analyze("x", &plain_pe()),
        &current.sha256,
        &store.read(&current.sha256),
    );
    assert_eq!(
        diff.reason,
        Some(nosblox_core::reports::DiffReason::AnalyzerChanged)
    );
    assert!(
        diff.added.is_empty()
            && diff.removed.is_empty()
            && diff.notes_added.is_empty()
            && diff.notes_removed.is_empty()
    );
    // Inspect previews a separate undeployed fixture; it computes from bytes,
    // regardless of the same stale report planted in its own report store.
    let inspection = Fixture::new();
    let release = release(&inspection, &network_pe());
    cache(&inspection, &release.archive);
    let inspect_store = ReportStore::new(&inspection.data).unwrap();
    inspect_store.write(&current).unwrap();
    let path = inspection
        .data
        .join("reports")
        .join(format!("{}.json", current.sha256));
    fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let result = ok(&inspection.run(&with_catalog(&release, &["inspect", "skycraft", "--json"])));
    assert_eq!(result["reports"][&current.sha256]["analyzer"], 2);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()["analyzer"],
        2
    );
}
