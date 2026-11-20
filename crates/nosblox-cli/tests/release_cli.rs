//! `nosblox release …` through the real CLI binary (ports-m4.md amendment HX11):
//! the JSON shapes the desktop reads, confirmations, refusals and a session that
//! outlives the CLI process. Synthetic manifests and archives only; nothing is
//! downloaded (`NOSBLOX_DOWNLOADS_DIR` always points into the fixture).
#[path = "../../nosblox-core/tests/release_fixture.rs"]
mod release_fixture;

use release_fixture::{Fixture, release_zip, wait_until};
use serde_json::{Value, json};
use std::{fs, process::Output};

fn run(fixture: &Fixture, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .env("NOSBLOX_DOWNLOADS_DIR", &fixture.downloads)
        .arg("--data-dir")
        .arg(&fixture.data)
        .arg("--catalog-dir")
        .arg(&fixture.catalog)
        .args(args)
        .output()
        .unwrap()
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error(output: &Output) -> String {
    assert!(
        !output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn the_release_journey_through_the_cli() {
    let fixture = Fixture::new("cli-journey");
    let archive = release_zip(&[]);
    fixture.package("fixture-release", &archive, &["--level", "one"]);

    let plan = json(&run(
        &fixture,
        &["release", "plan", "fixture-release", "--json"],
    ));
    assert_eq!(plan["schema"], "nosblox-release-plan/v1");
    assert_eq!(plan["stage"], "obtain");
    assert_eq!(plan["approvalsKnown"], false);
    assert_eq!(plan["digest"], Value::Null);
    assert_eq!(plan["obtain"][0]["filename"], "fixture-win.zip");
    assert_eq!(plan["obtain"][0]["size"], archive.len());
    assert_eq!(
        plan["obtain"][0]["sourceUrl"],
        "https://example.test/fixture/releases/fixture-win.zip"
    );
    assert_eq!(plan["run"]["exe"], "bin/game.exe");
    assert_eq!(plan["run"]["args"], json!(["--level", "one"]));
    assert_eq!(plan["remove"]["remove"], Value::Null);
    assert_eq!(plan["runtimeDownloads"]["declared"], false);
    assert_eq!(plan["setupReplaces"], json!([]));
    assert_eq!(plan["run"]["userFiles"], json!([]));

    // Setup needs confirmation and a pinned file.
    let refused = error(&run(
        &fixture,
        &["release", "setup", "fixture-release", "--json"],
    ));
    assert!(refused.starts_with("CONFIRMATION_REQUIRED:"), "{refused}");
    let missing = error(&run(
        &fixture,
        &["release", "setup", "fixture-release", "--yes", "--json"],
    ));
    assert!(missing.starts_with("MANUAL_REQUIRED:"), "{missing}");
    assert!(!fixture.data.join("ports").exists());

    fixture.download("fixture-win (1).zip", &archive);
    let setup = json(&run(
        &fixture,
        &["release", "setup", "fixture-release", "--yes", "--json"],
    ));
    assert_eq!(setup["obtained"][0]["artifact"], "win");
    assert_eq!(setup["setup"]["unpacked"][0]["files"], 4);
    assert_eq!(setup["plan"]["stage"], "approve");
    let digest = setup["plan"]["digest"].as_str().unwrap().to_owned();
    let approvals = setup["plan"]["approvals"].as_array().unwrap();
    assert_eq!(approvals.len(), 2);
    assert_eq!(approvals[0]["name"], "win/bin/game.exe");
    assert_eq!(approvals[0]["approved"], false);
    assert!(
        approvals[0]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("run-target"))
    );

    let play = error(&run(
        &fixture,
        &["release", "play", "fixture-release", "--yes", "--json"],
    ));
    assert!(play.starts_with("NATIVE_APPROVAL_REQUIRED:"), "{play}");
    let wrong = error(&run(
        &fixture,
        &[
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            &"0".repeat(64),
            "--yes",
            "--json",
        ],
    ));
    assert!(wrong.starts_with("PLAN_CHANGED:"), "{wrong}");
    let unconfirmed = error(&run(
        &fixture,
        &[
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            &digest,
            "--json",
        ],
    ));
    assert!(
        unconfirmed.starts_with("CONFIRMATION_REQUIRED:"),
        "{unconfirmed}"
    );
    let approved = json(&run(
        &fixture,
        &[
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            &digest,
            "--yes",
            "--json",
        ],
    ));
    assert_eq!(approved["digest"], digest.as_str());
    assert_eq!(approved["approved"].as_array().unwrap().len(), 2);

    // Play returns once the program started; the CLI exits and the program runs on.
    let unconfirmed = error(&run(
        &fixture,
        &["release", "play", "fixture-release", "--json"],
    ));
    assert!(
        unconfirmed.starts_with("CONFIRMATION_REQUIRED:"),
        "{unconfirmed}"
    );
    let started = json(&run(
        &fixture,
        &["release", "play", "fixture-release", "--yes", "--json"],
    ));
    assert_eq!(started["package"], "fixture-release");
    assert!(started["pid"].as_u64().unwrap() > 0);
    let session = started["sessionId"].as_str().unwrap().to_owned();
    let status = json(&run(
        &fixture,
        &["release", "status", "fixture-release", "--json"],
    ));
    assert_eq!(status["stage"], "running");
    assert_eq!(status["session"]["running"], true);
    assert_eq!(status["session"]["id"], session.as_str());
    assert_eq!(status["session"]["pid"], started["pid"]);
    let run_file = fixture.unpacked_dir_of(&archive).join("fixture-run.txt");
    wait_until("the program's run file", 20_000, || run_file.is_file());
    let removal = error(&run(
        &fixture,
        &["release", "remove", "fixture-release", "--yes", "--json"],
    ));
    assert!(removal.starts_with("SESSION_RUNNING:"), "{removal}");

    let stopped = json(&run(
        &fixture,
        &["release", "stop", "fixture-release", "--json"],
    ));
    assert_eq!(stopped["stopped"], true);
    let status = json(&run(
        &fixture,
        &["release", "status", "fixture-release", "--json"],
    ));
    assert_eq!(status["session"]["running"], false);
    assert_eq!(status["stage"], "ready");
    let again = error(&run(
        &fixture,
        &["release", "stop", "fixture-release", "--json"],
    ));
    assert!(again.starts_with("SESSION_NOT_RUNNING:"), "{again}");

    let plan = json(&run(
        &fixture,
        &["release", "plan", "fixture-release", "--json"],
    ));
    assert!(
        plan["remove"]["remove"]["unrecorded"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path.as_str().unwrap().ends_with("fixture-run.txt"))
    );
    let removed = json(&run(
        &fixture,
        &["release", "remove", "fixture-release", "--yes", "--json"],
    ));
    assert_eq!(removed["package"], "fixture-release");
    assert!(removed["removed"]["files"].as_u64().unwrap() >= 4);
    assert!(!fixture.data.join("ports/fixture-release/release").exists());
    assert!(
        fixture
            .data
            .join("cache")
            .join(release_fixture_sha(&archive))
            .is_file()
    );
}

fn release_fixture_sha(bytes: &[u8]) -> String {
    nosblox_core::util::sha256(bytes)
}

trait UnpackedOf {
    fn unpacked_dir_of(&self, archive: &[u8]) -> std::path::PathBuf;
}
impl UnpackedOf for Fixture {
    fn unpacked_dir_of(&self, archive: &[u8]) -> std::path::PathBuf {
        self.data
            .join("ports/fixture-release/release")
            .join(release_fixture_sha(archive))
    }
}

#[test]
fn refusals_through_the_cli() {
    let fixture = Fixture::new("cli-refusals");
    let archive = release_zip(&[]);
    // A direct pin that is not cached is never fetched without --approve-download.
    let mut direct = fixture.manifest_value("fixture-direct", &archive, "zip", &[]);
    direct["release"]["artifacts"][0]["acquisition"] = "direct".into();
    fixture.write_manifest(&direct);
    let refused = error(&run(
        &fixture,
        &["release", "setup", "fixture-direct", "--yes", "--json"],
    ));
    // The existing fetch path names the file, its size and source, then refuses.
    assert!(
        refused.contains("Artifact: fixture-win.zip | ")
            && refused.contains("\nDOWNLOAD_APPROVAL_REQUIRED:"),
        "{refused}"
    );
    assert!(!fixture.data.join("downloads").exists());
    // The same direct pin from a local copy needs no download.
    let copy = fixture.root.join("copy.zip");
    fs::write(&copy, &archive).unwrap();
    let setup = json(&run(
        &fixture,
        &[
            "release",
            "setup",
            "fixture-direct",
            "--file",
            copy.to_str().unwrap(),
            "--yes",
            "--json",
        ],
    ));
    assert_eq!(setup["downloaded"], json!([]));
    assert_eq!(setup["plan"]["stage"], "approve");

    // A policy-listed game.
    let mut policy = fixture.manifest_value("fixture-policy", &archive, "zip", &[]);
    policy["requires"]["games"] =
        json!([{"game_id": "helldivers-2", "versions": ["any"], "role": "host"}]);
    fixture.write_manifest(&policy);
    for args in [
        vec!["release", "plan", "fixture-policy", "--json"],
        vec!["release", "setup", "fixture-policy", "--yes", "--json"],
        vec!["release", "play", "fixture-policy", "--yes", "--json"],
    ] {
        let refused = error(&run(&fixture, &args));
        assert!(refused.starts_with("POLICY_REFUSED:"), "{refused}");
    }
    assert!(!fixture.data.join("ports/fixture-policy").exists());

    // Unknown entries, bad ids and entries that are not pinned releases.
    let unknown = error(&run(
        &fixture,
        &["release", "plan", "no-such-entry", "--json"],
    ));
    assert!(unknown.starts_with("UNSUPPORTED_PACKAGE:"), "{unknown}");
    let bad = error(&run(&fixture, &["release", "plan", "../x", "--json"]));
    assert!(bad.starts_with("INVALID_MANIFEST:"), "{bad}");
    fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../manifests/bo2rust.json"),
        fixture.catalog.join("manifests/bo2rust.json"),
    )
    .unwrap();
    let source_build = error(&run(&fixture, &["release", "plan", "bo2rust", "--json"]));
    assert!(
        source_build.starts_with("NOT_A_PINNED_RELEASE:"),
        "{source_build}"
    );

    // The hidden host refuses a folder that is not a release session folder.
    let outside = fixture.root.join("not-a-session");
    fs::create_dir(&outside).unwrap();
    let host = error(&run(
        &fixture,
        &[
            "release",
            "__host",
            "--session-dir",
            outside.to_str().unwrap(),
        ],
    ));
    assert!(host.starts_with("PATH_ESCAPE:"), "{host}");
}
