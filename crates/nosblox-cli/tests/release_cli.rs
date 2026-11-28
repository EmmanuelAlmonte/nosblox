//! `nosblox release …` through the real CLI binary (ports-m4.md amendment HX11):
//! the JSON shapes the desktop reads, confirmations, refusals and a session that
//! outlives the CLI process. Synthetic manifests and archives only; nothing is
//! downloaded (`NOSBLOX_DOWNLOADS_DIR` always points into the fixture).
#[path = "../../nosblox-core/tests/release_fixture.rs"]
mod release_fixture;

use release_fixture::{Fixture, release_zip};
#[cfg(windows)]
use release_fixture::{files_holding, wait_until};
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
    fixture.list(&["fixture-release"]);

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
    assert_eq!(plan["run"]["exe"], release_fixture::EXE);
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
    assert_eq!(
        approvals[0]["name"],
        format!("win/{}", release_fixture::EXE)
    );
    assert_eq!(approvals[0]["approved"], false);
    assert!(
        approvals[0]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("run-target"))
    );
    // `updates` sees the set-up release and names the release command it needs.
    let updates = json(&run(&fixture, &["updates", "--json"]));
    let item = &updates["items"][0];
    assert_eq!(item["entry"], "fixture-release");
    assert_eq!(item["installed"]["source"], "pinned-release");
    assert_eq!(item["status"], "up-to-date", "{item}");
    assert_eq!(item["steps"][0]["command"], "release");
    assert_eq!(
        item["steps"][0]["args"],
        json!([
            "approve",
            "fixture-release",
            "--expect-plan",
            digest,
            "--json"
        ])
    );

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let play = error(&run(
            &fixture,
            &["release", "play", "fixture-release", "--yes", "--json"],
        ));
        assert!(play.starts_with("NATIVE_APPROVAL_REQUIRED:"), "{play}");
    }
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

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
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
    }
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

#[cfg(windows)]
trait UnpackedOf {
    fn unpacked_dir_of(&self, archive: &[u8]) -> std::path::PathBuf;
}
#[cfg(windows)]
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
    fixture.list(&["fixture-direct"]);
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
    fixture.list(&["fixture-direct", "fixture-policy"]);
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

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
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
}

/// A catalog that lists `fixture-release`, and the manifest of `fixture-unlisted`
/// beside it without a catalog entry.
fn gate_fixture(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.package("fixture-release", b"synthetic archive", &[]);
    fixture.package("fixture-unlisted", b"synthetic archive", &[]);
    fixture.list(&["fixture-release"]);
    fixture
}

fn assert_not_in_catalog(output: &Output, id: &str) {
    let refused = error(output);
    assert!(
        refused.starts_with(&format!("NOT_LISTED: {id} is not in the nosblox catalog")),
        "{refused}"
    );
}

#[test]
fn release_setup_refuses_a_package_that_is_not_listed() {
    let fixture = gate_fixture("cli-gate-setup");
    assert_not_in_catalog(
        &run(
            &fixture,
            &["release", "setup", "fixture-unlisted", "--yes", "--json"],
        ),
        "fixture-unlisted",
    );
    assert!(!fixture.data.join("ports").exists());
    assert!(!fixture.data.join("cache").exists());
    // Reading is not gated: plan and status of the same package still answer.
    for command in ["plan", "status"] {
        let value = json(&run(
            &fixture,
            &["release", command, "fixture-unlisted", "--json"],
        ));
        assert_eq!(value["stage"], "obtain", "{command}");
    }
}

#[test]
fn release_approve_refuses_a_package_that_is_not_listed() {
    let fixture = gate_fixture("cli-gate-approve");
    assert_not_in_catalog(
        &run(
            &fixture,
            &[
                "release",
                "approve",
                "fixture-unlisted",
                "--expect-plan",
                &"0".repeat(64),
                "--yes",
                "--json",
            ],
        ),
        "fixture-unlisted",
    );
    assert!(!fixture.data.join("approvals").exists());
}

#[test]
fn release_play_refuses_a_package_that_is_not_listed() {
    let fixture = gate_fixture("cli-gate-play");
    assert_not_in_catalog(
        &run(
            &fixture,
            &["release", "play", "fixture-unlisted", "--yes", "--json"],
        ),
        "fixture-unlisted",
    );
    assert!(!fixture.data.join("ports").exists());
}

#[test]
fn gated_release_commands_refuse_without_a_catalog_folder() {
    let fixture = Fixture::new("cli-gate-no-catalog");
    fixture.package("fixture-release", b"synthetic archive", &[]);
    assert!(!fixture.catalog.join("registry").exists());
    let digest = "0".repeat(64);
    for args in [
        vec!["release", "setup", "fixture-release", "--yes", "--json"],
        vec![
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            &digest,
            "--yes",
            "--json",
        ],
        vec!["release", "play", "fixture-release", "--yes", "--json"],
    ] {
        assert_not_in_catalog(&run(&fixture, &args), "fixture-release");
    }
    assert!(!fixture.data.join("ports").exists());
    // plan, status, stop and remove never need the catalog.
    for command in ["plan", "status"] {
        let value = json(&run(
            &fixture,
            &["release", command, "fixture-release", "--json"],
        ));
        assert_eq!(value["stage"], "obtain", "{command}");
    }
    let stop = error(&run(
        &fixture,
        &["release", "stop", "fixture-release", "--json"],
    ));
    assert!(stop.starts_with("SESSION_NOT_RUNNING:"), "{stop}");
    let removed = json(&run(
        &fixture,
        &["release", "remove", "fixture-release", "--yes", "--json"],
    ));
    assert_eq!(removed["removed"], Value::Null);
}

#[test]
fn stop_and_remove_still_work_for_a_revoked_package() {
    let fixture = Fixture::new("cli-gate-revoked");
    let archive = release_zip(&[]);
    fixture.package("fixture-release", &archive, &[]);
    fixture.list(&["fixture-release"]);
    fixture.download("fixture-win.zip", &archive);
    let setup = json(&run(
        &fixture,
        &["release", "setup", "fixture-release", "--yes", "--json"],
    ));
    let digest = setup["plan"]["digest"].as_str().unwrap().to_owned();
    json(&run(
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
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let started = json(&run(
            &fixture,
            &["release", "play", "fixture-release", "--yes", "--json"],
        ));
        assert!(started["pid"].as_u64().unwrap() > 0);
    }
    // The curator revokes the entry's own pin while its program runs: the release
    // is `revoked`, its archive hash has a bundled revocation, nothing is listed.
    fixture.revoke_entry("fixture-release");
    for args in [
        vec!["release", "setup", "fixture-release", "--yes", "--json"],
        vec![
            "release",
            "approve",
            "fixture-release",
            "--expect-plan",
            &digest,
            "--yes",
            "--json",
        ],
        vec!["release", "play", "fixture-release", "--yes", "--json"],
    ] {
        let refused = error(&run(&fixture, &args));
        assert!(
            refused.starts_with("NOT_LISTED: fixture-release is revoked in the catalog"),
            "{args:?}: {refused}"
        );
    }
    // Like uninstall, stop and remove are never gated.
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let stopped = json(&run(
            &fixture,
            &["release", "stop", "fixture-release", "--json"],
        ));
        assert_eq!(stopped["stopped"], true);
    }
    let removed = json(&run(
        &fixture,
        &["release", "remove", "fixture-release", "--yes", "--json"],
    ));
    assert!(removed["removed"]["files"].as_u64().unwrap() >= 4);
    assert!(!fixture.data.join("ports/fixture-release/release").exists());
}

fn approve(fixture: &Fixture, id: &str, digest: &str) {
    json(&run(
        fixture,
        &[
            "release",
            "approve",
            id,
            "--expect-plan",
            digest,
            "--yes",
            "--json",
        ],
    ));
}

#[test]
fn user_file_check_then_release_play_passes_the_checked_file_to_the_program() {
    // The token is in the file's name, so it is in every form of its path.
    const TOKEN: &str = "cli-player-path-token-4d81";
    let own = b"own synthetic bytes";
    let fixture = Fixture::new("cli-user-file-play");
    let archive = release_zip(&[]);
    let mut value = fixture.manifest_value(
        "fixture-release",
        &archive,
        "zip",
        &["--data", "{user-file:game-data}", "--exit"],
    );
    value["user_files"][0]["accepted"][0]["sha256"] = release_fixture_sha(own).into();
    value["user_files"][0]["accepted"][0]["size"] = own.len().into();
    fixture.write_manifest(&value);
    fixture.list(&["fixture-release"]);
    fixture.download("fixture-win.zip", &archive);
    let setup = json(&run(
        &fixture,
        &["release", "setup", "fixture-release", "--yes", "--json"],
    ));
    approve(
        &fixture,
        "fixture-release",
        setup["plan"]["digest"].as_str().unwrap(),
    );
    let player = fixture.root.join(format!("{TOKEN}.bin"));
    fs::write(&player, own).unwrap();
    // Play arguments are used only by the Windows pinned-release host.
    #[cfg(windows)]
    let play = ["release", "play", "fixture-release", "--yes"];
    #[cfg(windows)]
    let play_json = ["release", "play", "fixture-release", "--yes", "--json"];
    let status = ["release", "status", "fixture-release", "--json"];

    // Not checked yet: Play fails closed.
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let refused = error(&run(&fixture, &play_json));
        assert!(refused.starts_with("USER_FILE_MISSING:"), "{refused}");
    }
    assert_eq!(
        json(&run(&fixture, &status))["userFiles"][0]["verified"],
        false
    );

    // The real check records the file; plan and status then show it as verified.
    let check = json(&run(
        &fixture,
        &[
            "user-file",
            "check",
            "fixture-release",
            "game-data",
            player.to_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(check["result"], "matched");
    assert_eq!(check["recorded"], true);
    let plan = run(&fixture, &["release", "plan", "fixture-release", "--json"]);
    assert_eq!(json(&plan)["run"]["userFiles"][0]["verified"], true);
    let shown = run(&fixture, &status);
    assert_eq!(json(&shown)["userFiles"][0]["verified"], true);

    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    let (started, run_file) = {
        // Play (plain output): the player sees the requirement, the program gets the path.
        let started = run(&fixture, &play);
        assert!(
            started.status.success(),
            "{}",
            String::from_utf8_lossy(&started.stderr)
        );
        let text = String::from_utf8_lossy(&started.stdout).into_owned();
        assert!(
            text.contains("--data {user-file:game-data} --exit"),
            "{text}"
        );
        let run_file = fixture.unpacked_dir_of(&archive).join("fixture-run.txt");
        wait_until("the program's run file", 20_000, || run_file.is_file());
        let lines: Vec<String> = fs::read_to_string(&run_file)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(&lines[1..], ["--data", player.to_str().unwrap(), "--exit"]);
        wait_until("the session to end", 20_000, || {
            json(&run(&fixture, &status))["session"]["running"] == false
        });
        (started, run_file)
    };
    // The same bytes with another modification time: status reports it without
    // hashing, Play refuses until the file is checked again.
    let file = fs::OpenOptions::new().write(true).open(&player).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    drop(file);
    let changed = run(&fixture, &status);
    let item = json(&changed)["userFiles"][0].clone();
    assert_eq!(item["verified"], false);
    assert!(
        item["problem"]
            .as_str()
            .unwrap()
            .starts_with("USER_FILE_CHANGED:"),
        "{item}"
    );
    // Plan/status path privacy and the player's bytes are portable guarantees.
    for output in [&plan, &shown, &changed] {
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains(TOKEN));
        }
    }
    assert_eq!(fs::read(&player).unwrap(), own);
    // Pinned-release Play uses the Windows Job Object supervisor (ports-m4.md HX11).
    #[cfg(windows)]
    {
        let refused = run(&fixture, &play_json);
        assert!(
            error(&refused).starts_with("USER_FILE_CHANGED:"),
            "{}",
            error(&refused)
        );

        // None of that output names the path, and on disk only the record holds it,
        // beside the file the fixture program wrote from its own arguments.
        for output in [&plan, &shown, &started, &changed, &refused] {
            for stream in [&output.stdout, &output.stderr] {
                assert!(!String::from_utf8_lossy(stream).contains(TOKEN));
            }
        }
        let mut expected = vec![
            fixture
                .data
                .join("user-files/fixture-release/game-data.json"),
            run_file,
        ];
        expected.sort();
        assert_eq!(files_holding(&fixture.data, TOKEN), expected);
        assert_eq!(
            files_holding(&fixture.data.join("ports/fixture-release/sessions"), TOKEN),
            Vec::<std::path::PathBuf>::new()
        );
        assert_eq!(fs::read(&player).unwrap(), own);
    }
}

#[test]
fn a_bundled_revocation_of_a_release_hash_blocks_setup_and_play_but_not_remove() {
    let fixture = Fixture::new("cli-release-revoked-hash");
    let archive = release_zip(&[]);
    let sha256 = release_fixture_sha(&archive);
    fixture.package("fixture-release", &archive, &[]);
    fixture.list(&["fixture-release"]);
    fixture.download("fixture-win.zip", &archive);
    let setup = ["release", "setup", "fixture-release", "--yes", "--json"];
    #[cfg(windows)]
    let play = ["release", "play", "fixture-release", "--yes", "--json"];
    let revoked = |output: &Output| {
        let refused = error(output);
        assert!(
            refused.starts_with(&format!(
                "REVOKED_HASH: SHA-256 {sha256} is revoked by the nosblox catalog (fixture-tool"
            )) && refused.contains("Synthetic bundled revocation."),
            "{refused}"
        );
    };

    // Another catalog entry revokes this exact archive: the entry stays listed, so
    // the gate passes and the hash check refuses. Set-up creates nothing.
    fixture.revoked_tool(&sha256);
    revoked(&run(&fixture, &setup));
    assert!(!fixture.data.join("ports").exists());
    assert!(!fixture.data.join("cache").exists());

    // Control: without that record the same command sets the release up.
    fixture.list(&["fixture-release"]);
    let done = json(&run(&fixture, &setup));
    approve(
        &fixture,
        "fixture-release",
        done["plan"]["digest"].as_str().unwrap(),
    );

    // The revocation arrives after set-up and approval: Play is refused before any
    // session exists, and set-up is refused again.
    fixture.revoked_tool(&sha256);
    // Play admission uses the Windows-only pinned-release supervisor.
    #[cfg(windows)]
    revoked(&run(&fixture, &play));
    assert!(!fixture.data.join("ports/fixture-release/sessions").exists());
    revoked(&run(&fixture, &setup));

    // Removal never asks the blocklist.
    let removed = json(&run(
        &fixture,
        &["release", "remove", "fixture-release", "--yes", "--json"],
    ));
    assert!(removed["removed"]["files"].as_u64().unwrap() >= 4);
    assert!(!fixture.data.join("ports/fixture-release/release").exists());
}
