//! VA45 through prepare and inspect, using stored synthetic build outputs.
//! Nothing is built or launched by prepare; data stays in the fixture directory.
#[path = "../../nosblox-core/tests/source_tag_support.rs"]
mod source_tag_support;
use serde_json::{Value, json};
use source_tag_support::Fixture;
use std::{
    fs,
    process::{Command, Output, Stdio},
};

fn run(f: &Fixture, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .arg("--data-dir")
        .arg(f.data())
        .arg("--catalog-dir")
        .arg(f.root.join("catalog"))
        .arg("--steam-root")
        .arg(f.root.join("no-steam"))
        .args(args)
        .env_remove("NOSBLOX_DATA_DIR")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}
fn prepare(f: &Fixture) -> Output {
    run(
        f,
        &[
            "prepare",
            "bo2rust",
            "--source",
            f.repo.to_str().unwrap(),
            "--approve-native",
            "--yes",
            "--json",
        ],
    )
}
fn json_ok(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn va45_prepare_records_tags_and_inspect_displays_json_and_human_facts() {
    let f = Fixture::new();
    f.annotated(
        "refs/tags/signed",
        &f.rev,
        "-----BEGIN PGP SIGNATURE-----\nfixture\n-----END PGP SIGNATURE-----\n",
    );
    let dir = f.seed_runtime("refs/tags/signed");
    let out = prepare(&f);
    assert!(json_ok(&out).get("source_signature").is_none());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("warning:"));
    let fact: Value =
        serde_json::from_slice(&fs::read(dir.join("source-signature.json")).unwrap()).unwrap();
    assert_eq!(fact["tag"], "present-not-checked");
    assert_eq!(fact["tag_name"], "refs/tags/signed");
    assert_eq!(fact["tag_format"], "openpgp");
    assert_eq!(fact["key"], "none-pinned");
    assert_eq!(
        json_ok(&run(&f, &["inspect", "bo2rust", "--json"]))["source_signature"],
        fact
    );
    // HX16 in the desktop: port-status carries the same fact and inspect's sentences.
    let status = json_ok(&run(&f, &["port-status", "bo2rust", "--json"]));
    assert_eq!(status["sourceSignature"], fact);
    let lines: Vec<&str> = status["sourceSignatureLines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[1]
            .starts_with("The named tag carries a signature (OpenPGP). nosblox did not check it"),
        "{lines:?}"
    );
    let out = run(&f, &["inspect", "bo2rust"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("The named tag carries a signature (OpenPGP). nosblox did not check it")
    );
    for (tag, expected) in [
        ("refs/tags/unsigned", "none"),
        ("refs/tags/light", "none"),
        ("refs/tags/missing", "not-read"),
    ] {
        if tag.ends_with("unsigned") {
            f.annotated(tag, &f.rev, "");
        }
        if tag.ends_with("light") {
            f.run(&["update-ref", tag, &f.rev], None);
        }
        f.save_manifest(Some(tag));
        json_ok(&prepare(&f));
        let value = json_ok(&run(&f, &["inspect", "bo2rust", "--json"]));
        assert_eq!(value["source_signature"]["tag"], expected);
        assert!(value["source_signature"]["tag_format"].is_null());
    }
}
#[test]
fn va45_prepare_refuses_a_wrong_tag_with_and_without_a_cached_runtime() {
    let f = Fixture::new();
    f.annotated("refs/tags/wrong", &f.other, "");
    let dir = f.seed_runtime("refs/tags/wrong");
    for cached in [true, false] {
        if !cached {
            fs::remove_dir_all(&dir).unwrap();
        }
        let out = prepare(&f);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("TAG_REV_MISMATCH"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!dir.join("source-signature.json").exists());
        assert!(!f.data().join("approvals").exists());
    }
}
#[test]
fn va45_inspect_refuses_verified_tag_facts_and_facts_for_another_tag() {
    let f = Fixture::new();
    f.annotated(
        "refs/tags/signed",
        &f.rev,
        "-----BEGIN SSH SIGNATURE-----\nfixture\n-----END SSH SIGNATURE-----\n",
    );
    let dir = f.seed_runtime("refs/tags/signed");
    json_ok(&prepare(&f));
    let path = dir.join("source-signature.json");
    let fact: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (field, value) in [
        ("tag", json!("verified")),
        ("tag_name", json!("refs/tags/another")),
    ] {
        let mut planted = fact.clone();
        planted[field] = value;
        fs::write(&path, serde_json::to_vec(&planted).unwrap()).unwrap();
        let out = run(&f, &["inspect", "bo2rust", "--json"]);
        assert!(json_ok(&out)["source_signature"].is_null());
        assert_eq!(
            String::from_utf8_lossy(&out.stderr)
                .matches("warning: the source signature fact")
                .count(),
            1
        );
    }
}
