//! `nosblox validate` output for schema v1 and v2 (ADR 0014). v1 output is unchanged;
//! v2 adds `entry_kind`. Every v2 manifest here is synthetic.
use nosblox_core::util;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nosblox-v2-cli-{}", util::unique_id()));
        fs::create_dir_all(root.join("data")).unwrap();
        Self(root)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn validate(temp: &Temp, path: &std::path::Path) -> (bool, Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .env("NOSBLOX_DATA_DIR", temp.0.join("data"))
        .arg("validate")
        .arg(path)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (
        output.status.success(),
        report,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}
fn manifest(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../manifests/{name}.json"))
}
fn write(temp: &Temp, name: &str, value: &Value) -> PathBuf {
    let path = temp.0.join(format!("{name}.json"));
    fs::write(&path, value.to_string()).unwrap();
    path
}

#[test]
fn v1_validate_output_is_unchanged() {
    let temp = Temp::new();
    for (name, kind, execution) in [
        ("skycraft", "passthrough", "not launched"),
        ("bo2rust", "port", "local-dev"),
    ] {
        let (ok, report, stderr) = validate(&temp, &manifest(name));
        assert!(ok, "{stderr}");
        assert_eq!(
            report,
            json!({"valid": true, "package": name, "kind": kind, "execution": execution})
        );
    }
}

#[test]
fn v2_validate_output_adds_entry_kind_and_pinned_release() {
    let temp = Temp::new();
    let hash = |digit: char| digit.to_string().repeat(64);
    let release = json!({
        "schema_version": 2,
        "id": "fixture-release",
        "version": "1.0.0",
        "kind": "port",
        "entry_kind": "recompilation",
        "title": "Fixture Release",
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
            "id": "game-data",
            "label": "Your game file",
            "accepted": [{
                "label": "Synthetic copy",
                "sha256": hash('5'),
                "size": 3,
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
                "sha256": hash('6'),
                "source_url": "https://example.test/fixture/releases/fixture-win.zip",
                "checked_on": "2026-11-19",
                "acquired_by": "Fixture reviewer",
                "acquisition": "direct",
                "format": "zip",
                "platform": "windows"
            }],
            "run": [{"platform": "windows", "artifact": "win", "exe": "fixture.exe", "args": []}]
        }
    });
    let (ok, report, stderr) = validate(&temp, &write(&temp, "release", &release));
    assert!(ok, "{stderr}");
    assert_eq!(
        report,
        json!({
            "valid": true,
            "package": "fixture-release",
            "kind": "port",
            "execution": "pinned-release",
            "entry_kind": "recompilation"
        })
    );
    // A v2 mod package built from the shipped SkyCraft manifest.
    let mut value: Value =
        serde_json::from_str(&fs::read_to_string(manifest("skycraft")).unwrap()).unwrap();
    value["schema_version"] = 2.into();
    value["entry_kind"] = "mod-package".into();
    value["title"] = "Fixture Title".into();
    value["summary"] = "Fixture summary.".into();
    value["licence_spdx"] = "MIT".into();
    value["platforms"] = json!(["windows"]);
    let (ok, report, stderr) = validate(&temp, &write(&temp, "mod", &value));
    assert!(ok, "{stderr}");
    assert_eq!(report["entry_kind"], "mod-package");
    assert_eq!(report["execution"], "not launched");
    // Negative controls: a mismatched entry kind and a v2 field in a v1 manifest.
    value["entry_kind"] = "engine".into();
    let (ok, _, stderr) = validate(&temp, &write(&temp, "mismatch", &value));
    assert!(!ok && stderr.starts_with("INVALID_MANIFEST:"), "{stderr}");
    value["schema_version"] = 1.into();
    let (ok, _, stderr) = validate(&temp, &write(&temp, "v1-with-v2", &value));
    assert!(!ok && stderr.starts_with("INVALID_MANIFEST:"), "{stderr}");
}
