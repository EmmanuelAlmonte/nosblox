//! `nosblox user-file check | status | forget` (HX10). Every manifest, file and
//! byte is synthetic and made at test time; the data directory is overridden.
#[path = "../../nosblox-core/tests/release_fixture.rs"]
mod release_fixture;

use nosblox_core::util;
use release_fixture::list_in_catalog;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const MARKER: &str = "hx10-cli-synthetic-player-file-k2v";
const PACKAGE: &str = "fixture-byof";

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("nosblox-user-file-cli-{}", util::unique_id()));
        for dir in ["data", "player", "catalog/manifests"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self(root)
    }
    fn data(&self) -> PathBuf {
        self.0.join("data")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn content(seed: u8) -> Vec<u8> {
    let mut out = MARKER.as_bytes().to_vec();
    out.extend((0..70_000_u32).map(|i| (i as u8).wrapping_mul(13).wrapping_add(seed)));
    out
}
fn manifest(accepted: &[u8]) -> Value {
    json!({
        "schema_version": 2,
        "id": PACKAGE,
        "version": "1.0.0",
        "kind": "port",
        "entry_kind": "decomp-port",
        "title": "Fixture BYOF",
        "summary": "A synthetic entry built at test time.",
        "licence_spdx": "MIT",
        "platforms": ["windows"],
        "creator": "Fixture author",
        "repo": "https://example.test/fixture/project",
        "license": "MIT",
        "notices": ["Synthetic test entry."],
        "provenance": [{
            "source_repo": "https://example.test/fixture/project",
            "commit": "b".repeat(40),
            "licence_identifier": "MIT",
            "notices_path": "LICENSE",
            "source_url": "https://example.test/fixture/project/releases",
            "checked_on": "2026-11-19",
            "note": "Synthetic test record."
        }],
        "status": {"works": [], "missing": []},
        "requires": {"games": [], "components": [], "accounts": []},
        "artifacts": [],
        "runtimeDownloads": false,
        "user_files": [{
            "id": "rom",
            "label": "Your own cartridge dump",
            "accepted": [{
                "label": "Synthetic region copy",
                "sha256": util::sha256(accepted),
                "size": accepted.len(),
                "source_url": "https://example.test/fixture/hashes",
                "checked_on": "2026-11-19"
            }]
        }],
        "release": {
            "execution": "pinned-release",
            "artifacts": [{
                "id": "win",
                "filename": "fixture-win.zip",
                "size": 10,
                "sha256": "2".repeat(64),
                "source_url": "https://example.test/fixture/releases/fixture-win.zip",
                "checked_on": "2026-11-19",
                "acquired_by": "Fixture reviewer",
                "acquisition": "direct",
                "format": "zip"
            }],
            "run": [{"platform": "windows", "artifact": "win", "exe": "fixture.exe", "args": []}]
        }
    })
}

struct Output {
    ok: bool,
    stdout: String,
    stderr: String,
}
impl Output {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|_| panic!("{} / {}", self.stdout, self.stderr))
    }
}
fn nosblox(temp: &Temp, args: &[&std::ffi::OsStr]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .env("NOSBLOX_DATA_DIR", temp.data())
        .arg("--catalog-dir")
        .arg(temp.0.join("catalog"))
        .arg("user-file")
        .args(args)
        .output()
        .unwrap();
    Output {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}
fn os(value: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(value)
}
fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if fs::symlink_metadata(&path).unwrap().is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn check_status_and_forget_through_the_catalog_and_a_manifest_file() {
    let temp = Temp::new();
    let good = content(1);
    let value = manifest(&good);
    fs::write(
        temp.0
            .join("catalog/manifests")
            .join(format!("{PACKAGE}.json")),
        value.to_string(),
    )
    .unwrap();
    // `check` needs a listed entry (the catalog gate).
    list_in_catalog(&temp.0.join("catalog"), &[PACKAGE]);
    let manifest_file = temp.0.join("synthetic-manifest.json");
    fs::write(&manifest_file, value.to_string()).unwrap();
    let player = temp.0.join("player").join(format!("{MARKER}.bin"));
    fs::write(&player, &good).unwrap();

    // Not provided yet.
    let status = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    assert!(status.ok, "{}", status.stderr);
    assert_eq!(
        status.json(),
        json!({"package": PACKAGE, "user_files": [{
            "user_file": "rom",
            "label": "Your own cartridge dump",
            "accepted": [{"label": "Synthetic region copy", "size": good.len()}],
            "state": "not-provided"
        }]})
    );

    // A file of another size: stopped before hashing.
    let short = temp.0.join("player").join("short.bin");
    fs::write(&short, &good[..100]).unwrap();
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            short.as_os_str(),
            os("--json"),
        ],
    );
    assert!(out.ok, "{}", out.stderr);
    let report = out.json();
    assert_eq!(report["result"], "no-match");
    assert_eq!(report["mismatch"], "size");
    assert_eq!(report["hashed_bytes"], 0);
    assert_eq!(report["size"], 100);
    assert!(report.get("sha256").is_none());
    assert_eq!(
        report["message"],
        "size does not match any accepted file (100 bytes)"
    );

    // The accepted file, through --manifest.
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            player.as_os_str(),
            os("--manifest"),
            manifest_file.as_os_str(),
            os("--json"),
        ],
    );
    assert!(out.ok, "{}", out.stderr);
    let report = out.json();
    assert_eq!(report["result"], "matched");
    assert_eq!(report["accepted_label"], "Synthetic region copy");
    assert_eq!(report["sha256"], util::sha256(&good));
    assert_eq!(report["hashed_bytes"], good.len());
    assert_eq!(report["recorded"], true);
    assert!(
        !out.stdout.contains(MARKER),
        "check output never prints the path"
    );

    let status = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    let value = status.json();
    assert_eq!(value["user_files"][0]["state"], "matched");
    assert_eq!(
        value["user_files"][0]["matched_label"],
        "Synthetic region copy"
    );
    assert!(!status.stdout.contains(MARKER));
    let plain = nosblox(&temp, &[os("status"), os(PACKAGE)]);
    assert!(plain.ok && plain.stdout.contains("matched (Synthetic region copy)"));
    assert!(!plain.stdout.contains(MARKER));
    let shown = nosblox(
        &temp,
        &[os("status"), os(PACKAGE), os("--show-path"), os("--json")],
    );
    assert_eq!(shown.json()["user_files"][0]["path"], json!(player));

    // Only the one record exists under the data root, without the file's bytes.
    let mut files = Vec::new();
    walk(&temp.data(), &mut files);
    assert_eq!(files.len(), 1, "{files:?}");
    let record = fs::read(&files[0]).unwrap();
    assert!(
        !record
            .windows(64)
            .any(|w| w == &good[MARKER.len()..MARKER.len() + 64])
    );
    assert_eq!(
        String::from_utf8(record).unwrap().matches(MARKER).count(),
        1
    );

    // Forget: record gone, the player's file untouched.
    let out = nosblox(&temp, &[os("forget"), os(PACKAGE), os("rom"), os("--json")]);
    assert_eq!(out.json()["forgotten"], true);
    assert_eq!(fs::read(&player).unwrap(), good);
    let mut files = Vec::new();
    walk(&temp.data(), &mut files);
    assert!(files.is_empty(), "{files:?}");
    let out = nosblox(&temp, &[os("forget"), os(PACKAGE), os("rom"), os("--json")]);
    assert_eq!(out.json()["forgotten"], false);
    let status = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    assert_eq!(status.json()["user_files"][0]["state"], "not-provided");
}

#[test]
fn errors_are_refusals_without_the_path() {
    let temp = Temp::new();
    let good = content(1);
    let manifest_file = temp.0.join("synthetic-manifest.json");
    fs::write(&manifest_file, manifest(&good).to_string()).unwrap();
    let player = temp.0.join("player").join(format!("{MARKER}.bin"));
    fs::write(&player, &good).unwrap();

    // Unknown package in the catalog, and a manifest for another id.
    let out = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    assert!(!out.ok && out.stderr.contains("UNKNOWN_PACKAGE"));
    let out = nosblox(
        &temp,
        &[
            os("status"),
            os("other-id"),
            os("--manifest"),
            manifest_file.as_os_str(),
        ],
    );
    assert!(!out.ok && out.stderr.contains("UNKNOWN_PACKAGE"));
    let out = nosblox(&temp, &[os("status"), os("../x")]);
    assert!(!out.ok && out.stderr.contains("UNKNOWN_PACKAGE"));

    // `check` needs a listed entry (the catalog gate), so the package is in the
    // catalog from here on; every check below still reads `--manifest`.
    fs::write(
        temp.0
            .join("catalog/manifests")
            .join(format!("{PACKAGE}.json")),
        manifest(&good).to_string(),
    )
    .unwrap();
    list_in_catalog(&temp.0.join("catalog"), &[PACKAGE]);

    // Unknown requirement and a relative path.
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("disc"),
            player.as_os_str(),
            os("--manifest"),
            manifest_file.as_os_str(),
        ],
    );
    assert!(!out.ok && out.stderr.contains("USER_FILE_UNKNOWN"));
    let relative = format!("{MARKER}.bin");
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            os(&relative),
            os("--manifest"),
            manifest_file.as_os_str(),
        ],
    );
    assert!(!out.ok && out.stderr.contains("USER_FILE_PATH"));
    assert!(!out.stderr.contains(MARKER));

    // A folder is a result, not an error.
    let folder = temp.0.join("player");
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            folder.as_os_str(),
            os("--manifest"),
            manifest_file.as_os_str(),
            os("--json"),
        ],
    );
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(out.json()["result"], "not-a-regular-file");

    // A same-size file with other bytes shows its measured hash to the player only.
    let other = temp.0.join("player").join("other.bin");
    fs::write(&other, content(2)).unwrap();
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            other.as_os_str(),
            os("--manifest"),
            manifest_file.as_os_str(),
        ],
    );
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.starts_with("no-match: "));
    assert!(out.stdout.contains(&util::sha256(&content(2))));
    assert!(!temp.data().join("user-files").exists());
}

fn not_in_catalog(out: &Output) -> bool {
    !out.ok
        && out.stderr.starts_with(&format!(
            "NOT_LISTED: {PACKAGE} is not in the nosblox catalog"
        ))
}

#[test]
fn check_refuses_a_package_that_is_not_listed() {
    let temp = Temp::new();
    let good = content(1);
    let catalog = temp.0.join("catalog");
    // The manifest is in the catalog directory, but the curated catalog lists
    // another entry only.
    fs::write(
        catalog.join("manifests").join(format!("{PACKAGE}.json")),
        manifest(&good).to_string(),
    )
    .unwrap();
    let mut other = manifest(&good);
    other["id"] = "fixture-other".into();
    fs::write(
        catalog.join("manifests/fixture-other.json"),
        other.to_string(),
    )
    .unwrap();
    list_in_catalog(&catalog, &["fixture-other"]);
    let manifest_file = temp.0.join("synthetic-manifest.json");
    fs::write(&manifest_file, manifest(&good).to_string()).unwrap();
    let player = temp.0.join("player").join(format!("{MARKER}.bin"));
    fs::write(&player, &good).unwrap();

    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            player.as_os_str(),
            os("--json"),
        ],
    );
    assert!(not_in_catalog(&out), "{} / {}", out.stdout, out.stderr);
    assert!(!out.stderr.contains(MARKER));
    // A manifest file does not stand in for a catalog entry.
    let out = nosblox(
        &temp,
        &[
            os("check"),
            os(PACKAGE),
            os("rom"),
            player.as_os_str(),
            os("--manifest"),
            manifest_file.as_os_str(),
            os("--json"),
        ],
    );
    assert!(not_in_catalog(&out), "{} / {}", out.stdout, out.stderr);
    assert!(!temp.data().join("user-files").exists());
    // status and forget are never gated.
    let status = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    assert_eq!(status.json()["user_files"][0]["state"], "not-provided");
    let out = nosblox(&temp, &[os("forget"), os(PACKAGE), os("rom"), os("--json")]);
    assert_eq!(out.json()["forgotten"], false);
}

#[test]
fn check_refuses_without_a_catalog_folder_and_forget_still_works() {
    let temp = Temp::new();
    let good = content(1);
    let catalog = temp.0.join("catalog");
    fs::write(
        catalog.join("manifests").join(format!("{PACKAGE}.json")),
        manifest(&good).to_string(),
    )
    .unwrap();
    let player = temp.0.join("player").join(format!("{MARKER}.bin"));
    fs::write(&player, &good).unwrap();
    let check = [
        os("check"),
        os(PACKAGE),
        os("rom"),
        player.as_os_str(),
        os("--json"),
    ];

    // No `registry/catalog` folder at all: refused, nothing recorded.
    assert!(!catalog.join("registry").exists());
    let out = nosblox(&temp, &check);
    assert!(not_in_catalog(&out), "{} / {}", out.stdout, out.stderr);
    assert!(!temp.data().join("user-files").exists());

    // Listed: the same command records the file.
    list_in_catalog(&catalog, &[PACKAGE]);
    assert_eq!(nosblox(&temp, &check).json()["result"], "matched");

    // The catalog folder goes away again: check refuses, while status still
    // answers and forget still removes the record.
    fs::remove_dir_all(catalog.join("registry")).unwrap();
    let out = nosblox(&temp, &check);
    assert!(not_in_catalog(&out), "{} / {}", out.stdout, out.stderr);
    let status = nosblox(&temp, &[os("status"), os(PACKAGE), os("--json")]);
    assert_eq!(status.json()["user_files"][0]["state"], "matched");
    let out = nosblox(&temp, &[os("forget"), os(PACKAGE), os("rom"), os("--json")]);
    assert_eq!(out.json()["forgotten"], true);
    assert_eq!(fs::read(&player).unwrap(), good);
}
