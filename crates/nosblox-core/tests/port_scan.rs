//! Remote scan metadata only. No port acquisition, execution or launcher admission.
use serde_json::{Value, json};

const DESCRIPTOR: &str = include_str!("../../../security/ports/skate-3-rust-engine.json");
const PIN: &str = "af5640486253bd940d9b21c5029a9f835cd3e087";

fn keys(value: &Value, expected: &[&str]) -> Result<(), &'static str> {
    let map = value.as_object().ok_or("expected object")?;
    if map.len() != expected.len() || !expected.iter().all(|key| map.contains_key(*key)) {
        return Err("unknown or missing fields");
    }
    Ok(())
}

fn validate(value: &Value, ready: bool) -> Result<(), &'static str> {
    keys(
        value,
        &[
            "schemaVersion",
            "id",
            "repository",
            "commit",
            "licence",
            "checkedAt",
            "release",
            "build",
            "knownRisks",
        ],
    )?;
    for (key, expected) in [
        ("schemaVersion", json!(1)),
        ("id", json!("skate-3-rust-engine")),
        (
            "repository",
            json!("https://github.com/SK8-ENGINE/skate-3-rust-engine"),
        ),
        ("commit", json!(PIN)),
        ("licence", json!("GPL-3.0-only")),
    ] {
        if value[key] != expected {
            return Err("unreviewed identity");
        }
    }
    keys(
        &value["release"],
        &[
            "tag",
            "build",
            "metadata",
            "metadataSha256",
            "zip",
            "checksum",
            "zipBytes",
        ],
    )?;
    for (key, expected) in [
        ("tag", json!("experimental")),
        ("build", json!(45)),
        ("metadata", json!("release-45.json")),
        ("zip", json!("skate3rust-windows-x64-build-45.zip")),
        (
            "checksum",
            json!("skate3rust-windows-x64-build-45.zip.sha256"),
        ),
        ("zipBytes", json!(91_542_810)),
    ] {
        if value["release"][key] != expected {
            return Err("unreviewed release");
        }
    }
    let hash = value["release"]["metadataSha256"]
        .as_str()
        .ok_or("missing hash")?;
    let measured = hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !(measured || !ready && hash == "UNRESOLVED") {
        return Err("unresolved or malformed pin");
    }
    let build = &value["build"];
    keys(
        build,
        &[
            "command",
            "toolchain",
            "artifacts",
            "optionalArtifacts",
            "excluded",
            "updaterMitigation",
        ],
    )?;
    if build["command"]
        != json!([
            "cargo",
            "build",
            "--release",
            "--locked",
            "--target",
            "x86_64-pc-windows-msvc",
            "-p",
            "skate-game",
            "--bin",
            "skate3rust",
            "--no-default-features"
        ])
        || build["artifacts"] != json!(["target/x86_64-pc-windows-msvc/release/skate3rust.exe"])
        || build["optionalArtifacts"]
            != json!(["target/x86_64-pc-windows-msvc/release/skate3rust.pdb"])
        || build["excluded"]
            != json!([
                "support/skate3update.exe",
                "release.json",
                "support/skate3setup.exe",
                "Python/Tk",
                "steam-relay"
            ])
    {
        return Err("unreviewed build or packaging");
    }
    for key in ["toolchain", "updaterMitigation"] {
        if build[key].as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err("missing build disclosure");
        }
    }
    if value["checkedAt"].as_str().is_none_or(|s| {
        s.len() != 10
            || s.bytes().enumerate().any(|(i, b)| {
                if i == 4 || i == 7 {
                    b != b'-'
                } else {
                    !b.is_ascii_digit()
                }
            })
    }) {
        return Err("missing date");
    }
    if value["knownRisks"].as_array().is_none_or(|notes| {
        notes.is_empty()
            || notes
                .iter()
                .any(|note| note.as_str().is_none_or(|s| s.trim().is_empty()))
    }) {
        return Err("missing risk notes");
    }
    Ok(())
}

fn fixture() -> Value {
    serde_json::from_str(DESCRIPTOR).unwrap()
}

#[test]
fn reviewed_descriptor_is_valid_draft() {
    validate(&fixture(), false).unwrap();
}

#[test]
fn unresolved_release_pin_blocks_remote_release_scanning() {
    let mut value = fixture();
    value["release"]["metadataSha256"] = json!("UNRESOLVED");
    assert!(validate(&value, true).is_err());
}

#[test]
fn synthetic_hash_can_complete_fixture_only() {
    let mut value = fixture();
    value["release"]["metadataSha256"] = json!("a".repeat(64));
    validate(&value, true).unwrap();
    for hash in ["", "a", "G", "UNRESOLVED "] {
        value["release"]["metadataSha256"] = json!(hash);
        assert!(validate(&value, true).is_err());
    }
}

#[test]
fn moving_revision_release_or_repository_is_rejected() {
    for (key, wrong) in [
        ("commit", json!("main")),
        ("repository", json!("https://example.com")),
        ("licence", json!("MIT")),
    ] {
        let mut value = fixture();
        value[key] = wrong;
        assert!(validate(&value, false).is_err());
    }
    let mut value = fixture();
    value["release"]["build"] = json!(46);
    assert!(validate(&value, false).is_err());
}

#[test]
fn unknown_claims_and_missing_fields_are_rejected() {
    for container in ["", "release", "build"] {
        let mut value = fixture();
        let object = if container.is_empty() {
            &mut value
        } else {
            &mut value[container]
        };
        object["safe"] = json!(true);
        assert!(validate(&value, false).is_err());
    }
    let mut value = fixture();
    value.as_object_mut().unwrap().remove("knownRisks");
    assert!(validate(&value, false).is_err());
}

#[test]
fn commands_and_output_paths_cannot_redirect_or_run_a_shell() {
    for path in [
        "../game.exe",
        "C:/game.exe",
        "/tmp/game.exe",
        "target/../game.exe",
    ] {
        let mut value = fixture();
        value["build"]["artifacts"] = json!([path]);
        assert!(validate(&value, false).is_err());
    }
    let mut value = fixture();
    value["build"]["command"] = json!(["powershell", "-Command", "echo bad"]);
    assert!(validate(&value, false).is_err());
}

#[test]
fn updater_omission_and_risk_disclosure_are_required() {
    for (key, wrong) in [("excluded", json!([])), ("updaterMitigation", json!(""))] {
        let mut value = fixture();
        value["build"][key] = wrong;
        assert!(validate(&value, false).is_err());
    }
    let mut value = fixture();
    value["knownRisks"] = json!([]);
    assert!(validate(&value, false).is_err());
}
