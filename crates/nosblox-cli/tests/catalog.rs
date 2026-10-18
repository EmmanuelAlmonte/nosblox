//! `nosblox catalog` is the desktop library's source: it must list SkyCraft and
//! the runnable BO2Rust port (ports-m4.md slice 1).
use serde_json::Value;
use std::path::PathBuf;

fn catalog(args: &[&str]) -> std::process::Output {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::process::Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--catalog-dir")
        .arg(repo)
        .arg("catalog")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn listing_has_skycraft_and_bo2rust() {
    let output = catalog(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let ids: Vec<&str> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["skycraft", "bo2rust"]);
}

#[test]
fn single_package_lookup_accepts_bo2rust_and_refuses_others() {
    let output = catalog(&["bo2rust"]);
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["id"], "bo2rust");
    assert_eq!(value["port"]["execution"], "local-dev");
    assert!(!catalog(&["minecraft-java"]).status.success());
}
