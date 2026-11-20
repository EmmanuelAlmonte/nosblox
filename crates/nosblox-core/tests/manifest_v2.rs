//! Manifest schema v2 (ADR 0014). Every v2 manifest here is synthetic and built at
//! test time: no real project, URL, hash or key.
use nosblox_core::catalog::{
    ENTRY_KINDS, EntryKind, Kind, MAX_RELEASE_BYTES, MAX_USER_FILE_BYTES, PINNED_RELEASE,
    PLATFORMS, Package, Platform, RELEASE_FORMATS, Registry, SCHEMA_V2, V2_FIELDS, spdx_expression,
};
use nosblox_core::ports::runtime;
use serde_json::{Value, json};

fn skycraft() -> Value {
    serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap()
}
fn bo2rust() -> Value {
    serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap()
}
fn schema() -> Value {
    serde_json::from_str(include_str!("../../../schemas/package.schema.json")).unwrap()
}
fn hash(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// A synthetic pinned-release entry for two platforms with one player file.
fn release() -> Value {
    json!({
        "schema_version": 2,
        "id": "fixture-release",
        "version": "1.0.0",
        "kind": "port",
        "entry_kind": "source-port",
        "title": "Fixture Release",
        "summary": "A synthetic entry built at test time.",
        "licence_spdx": "GPL-2.0-only",
        "platforms": ["windows", "macos"],
        "creator": "Fixture author",
        "repo": "https://example.test/fixture/project",
        "license": "GPL-2.0-only",
        "notices": ["Synthetic test entry."],
        "provenance": [{
            "source_repo": "https://example.test/fixture/project",
            "commit": "a".repeat(40),
            "licence_identifier": "GPL-2.0-only",
            "notices_path": "COPYING",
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
                "sha256": hash('1'),
                "size": 3,
                "source_url": "https://example.test/fixture/hashes",
                "checked_on": "2026-11-19"
            }]
        }],
        "release": {
            "execution": "pinned-release",
            "artifacts": [
                {
                    "id": "win",
                    "filename": "fixture-win.zip",
                    "size": 10,
                    "sha256": hash('2'),
                    "source_url": "https://example.test/fixture/releases/fixture-win.zip",
                    "checked_on": "2026-11-19",
                    "acquired_by": "Fixture reviewer",
                    "acquisition": "direct",
                    "format": "zip",
                    "platform": "windows"
                },
                {
                    "id": "mac",
                    "filename": "fixture-mac.zip",
                    "size": 11,
                    "sha256": hash('3'),
                    "source_url": "https://example.test/fixture/releases/fixture-mac.zip",
                    "checked_on": "2026-11-19",
                    "acquired_by": "Fixture reviewer",
                    "acquisition": "direct",
                    "format": "zip",
                    "platform": "macos"
                },
                {
                    "id": "data",
                    "filename": "fixture-data.7z",
                    "size": 12,
                    "sha256": hash('4'),
                    "source_url": "https://example.test/fixture/releases/fixture-data.7z",
                    "checked_on": "2026-11-19",
                    "acquired_by": "Fixture reviewer",
                    "acquisition": "manual",
                    "format": "7z"
                }
            ],
            "run": [
                {"platform": "windows", "artifact": "win", "exe": "fixture/fixture.exe", "args": ["-f", "--name=x"]},
                {"platform": "macos", "artifact": "mac", "exe": "Fixture.app/Contents/MacOS/fixture", "args": []}
            ]
        }
    })
}
/// The shipped manifests with v2 listing fields added.
fn v2_of(mut value: Value, entry_kind: &str, platforms: Value) -> Value {
    value["schema_version"] = SCHEMA_V2.into();
    value["entry_kind"] = entry_kind.into();
    value["title"] = "Fixture Title".into();
    value["summary"] = "Fixture summary.".into();
    value["licence_spdx"] = "MIT".into();
    value["platforms"] = platforms;
    value["repo"] = "https://example.test/fixture/project".into();
    value
}
fn v2_mod() -> Value {
    v2_of(skycraft(), "mod-package", json!(["windows"]))
}
fn v2_port() -> Value {
    v2_of(bo2rust(), "engine", json!(["windows", "macos"]))
}
fn code(value: Value) -> &'static str {
    Package::from_value(value).unwrap_err().code
}
fn edited(edit: impl FnOnce(&mut Value)) -> Value {
    let mut value = release();
    edit(&mut value);
    value
}

#[test]
fn shipped_manifests_stay_v1_and_serialize_without_v2_fields() {
    for (value, execution) in [(skycraft(), None), (bo2rust(), Some("local-dev"))] {
        assert_eq!(value["schema_version"], 1);
        let package = Package::from_value(value.clone()).unwrap();
        assert!(package.entry_kind.is_none() && package.release.is_none());
        assert!(package.platforms.is_empty() && package.user_files.is_empty());
        assert_eq!(package.execution(), execution);
        let encoded = serde_json::to_value(&package).unwrap();
        for field in V2_FIELDS {
            assert!(encoded.get(field).is_none(), "{field}");
        }
        // Same top-level keys as the file (null `port`/`passthrough` included).
        let keys = |v: &Value| {
            let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        assert_eq!(keys(&encoded), keys(&value));
        Package::from_value(encoded).unwrap();
    }
}

#[test]
fn v1_refuses_every_v2_field_in_any_form() {
    for base in [skycraft(), bo2rust()] {
        for field in V2_FIELDS {
            for filler in [
                Value::Null,
                json!(""),
                json!([]),
                json!("engine"),
                json!(["windows"]),
                json!({}),
            ] {
                let mut value = base.clone();
                value[field] = filler.clone();
                let error = Package::from_value(value).unwrap_err();
                assert_eq!(error.code, "INVALID_MANIFEST", "{field} = {filler}");
            }
        }
        // A typed v1 package given a v2 field is refused by direct validation too.
        let mut package = Package::from_value(base.clone()).unwrap();
        package.entry_kind = Some(EntryKind::Tool);
        assert_eq!(package.validate().unwrap_err().code, "INVALID_MANIFEST");
        let mut package = Package::from_value(base).unwrap();
        package.platforms = vec![Platform::Windows];
        assert_eq!(package.validate().unwrap_err().code, "INVALID_MANIFEST");
    }
    // The v2 pinned-release shape as v1.
    let mut value = release();
    value["schema_version"] = 1.into();
    assert_eq!(code(value), "INVALID_MANIFEST");
}

#[test]
fn v2_fields_are_refused_before_tolerated_unresolved_pins_in_v1() {
    // CLI preview tolerates UNRESOLVED and then deserializes directly.
    let mut value = skycraft();
    value["artifacts"][1]["sha256"] = "UNRESOLVED".into();
    assert_eq!(code(value.clone()), "UNRESOLVED");
    value["title"] = "Fixture".into();
    assert_eq!(code(value), "INVALID_MANIFEST");
}

#[test]
fn v1_shaped_blocks_of_a_v2_entry_get_the_v2_pin_checks() {
    for (field, bad) in [
        ("source_url", json!("https://bad host/x.zip")),
        ("source_url", json!("https://user@example.test/x.zip")),
        ("checked_on", json!("2026-13-01")),
        ("checked_on", json!("today")),
        ("size", json!(MAX_RELEASE_BYTES + 1)),
    ] {
        let mut value = v2_mod();
        value["artifacts"][0][field] = bad.clone();
        assert_eq!(code(value), "INVALID_MANIFEST", "{field} = {bad}");
        // The same values stay as they were for v1.
        let mut value = skycraft();
        if field != "size" {
            value["artifacts"][0][field] = bad.clone();
            Package::from_value(value).unwrap();
        }
    }
    let mut value = v2_port();
    value["port"]["runtime"]["git"] = "https://bad host/project".into();
    assert_eq!(code(value), "INVALID_PROVENANCE");
}

#[test]
fn unknown_schema_versions_are_refused() {
    for version in [json!(0), json!(3), json!("2"), Value::Null] {
        let mut value = release();
        value["schema_version"] = version.clone();
        assert!(Package::from_value(value).is_err(), "{version}");
    }
}

#[test]
fn pinned_release_is_refused_as_a_source_port_execution_in_both_versions() {
    for base in [bo2rust(), v2_port()] {
        let mut value = base;
        value["port"]["execution"] = PINNED_RELEASE.into();
        assert_eq!(code(value), "INVALID_MANIFEST");
    }
}

#[test]
fn a_synthetic_pinned_release_validates_and_round_trips() {
    let package = Package::from_value(release()).unwrap();
    assert_eq!(package.schema_version, SCHEMA_V2);
    assert_eq!(package.entry_kind, Some(EntryKind::SourcePort));
    assert_eq!(package.kind, Kind::Port);
    assert_eq!(package.execution(), Some(PINNED_RELEASE));
    assert!(package.port.is_none() && package.passthrough.is_none());
    let release = package.release.as_ref().unwrap();
    assert_eq!(release.artifacts.len(), 3);
    assert_eq!(release.artifacts[2].platform, None);
    assert_eq!(release.run[1].platform, Platform::Macos);
    assert_eq!(package.user_files[0].accepted[0].size, 3);
    let encoded = serde_json::to_value(&package).unwrap();
    assert_eq!(encoded["release"], self::release()["release"]);
    Package::from_value(encoded).unwrap();
    // One platform, one run target.
    Package::from_value(edited(|v| {
        v["platforms"] = json!(["windows"]);
        v["release"]["artifacts"].as_array_mut().unwrap().remove(1);
        v["release"]["run"].as_array_mut().unwrap().pop();
    }))
    .unwrap();
    // A platform-neutral artifact may hold the run target; no player files is fine.
    Package::from_value(edited(|v| {
        v["release"]["run"][0]["artifact"] = "data".into();
        v.as_object_mut().unwrap().remove("user_files");
    }))
    .unwrap();
}

#[test]
fn a_validated_pinned_release_cannot_run_before_hx11() {
    let package = Package::from_value(release()).unwrap();
    assert_eq!(runtime::recipe(&package).unwrap_err().code, "NOT_A_PORT");
}

#[test]
fn shipped_models_validate_as_v2_with_their_entry_kinds() {
    let package = Package::from_value(v2_mod()).unwrap();
    assert_eq!(package.entry_kind, Some(EntryKind::ModPackage));
    assert_eq!(package.execution(), None);
    Package::from_value(v2_of(skycraft(), "tool", json!(["windows"]))).unwrap();
    let package = Package::from_value(v2_port()).unwrap();
    assert_eq!(package.execution(), Some("local-dev"));
    for kind in [
        "source-port",
        "engine",
        "recompilation",
        "decomp-port",
        "crossplay-addon",
    ] {
        Package::from_value(v2_of(bo2rust(), kind, json!(["windows"]))).unwrap();
        Package::from_value(edited(|v| v["entry_kind"] = kind.into())).unwrap();
    }
    // A v2 source-build port keeps every port rule.
    let mut value = v2_port();
    value["port"]["roles"][0]["exe"]["root"] = "game".into();
    assert_eq!(code(value), "PATH_ESCAPE");
}

#[test]
fn entry_kinds_map_to_exactly_one_data_model() {
    for kind in EntryKind::ALL {
        let expected = match kind {
            EntryKind::ModPackage | EntryKind::Tool => Kind::Passthrough,
            _ => Kind::Port,
        };
        assert_eq!(kind.model(), expected, "{}", kind.as_str());
        // The wrong model is refused.
        let wrong = if expected == Kind::Port {
            v2_of(skycraft(), kind.as_str(), json!(["windows"]))
        } else {
            edited(|v| v["entry_kind"] = kind.as_str().into())
        };
        assert_eq!(code(wrong), "INVALID_MANIFEST", "{}", kind.as_str());
    }
    assert_eq!(
        EntryKind::ALL.map(EntryKind::as_str),
        ENTRY_KINDS,
        "names and order"
    );
    for bad in [
        "mod",
        "port",
        "passthrough",
        "Mod-Package",
        "mod_package",
        "",
        "game",
    ] {
        assert!(
            Package::from_value(edited(|v| v["entry_kind"] = bad.into())).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn v2_listing_fields_are_required_and_bounded() {
    for base in [release(), v2_mod(), v2_port()] {
        for field in [
            "entry_kind",
            "title",
            "summary",
            "licence_spdx",
            "platforms",
        ] {
            let mut value = base.clone();
            value.as_object_mut().unwrap().remove(field);
            assert!(Package::from_value(value).is_err(), "{field}");
        }
    }
    let cases: Vec<(&str, Value, &str)> = vec![
        ("title", json!(""), "INVALID_MANIFEST"),
        ("title", json!(" padded"), "INVALID_MANIFEST"),
        ("title", json!("x".repeat(121)), "INVALID_MANIFEST"),
        ("title", json!("line\nbreak"), "INVALID_MANIFEST"),
        ("summary", json!(""), "INVALID_MANIFEST"),
        ("summary", json!("x".repeat(1025)), "INVALID_MANIFEST"),
        ("licence_spdx", json!(""), "INVALID_PROVENANCE"),
        ("licence_spdx", json!("GPL licence"), "INVALID_PROVENANCE"),
        ("licence_spdx", json!("MIT OR"), "INVALID_PROVENANCE"),
        (
            "licence_spdx",
            json!("(MIT OR Apache-2.0)"),
            "INVALID_PROVENANCE",
        ),
        (
            "repo",
            json!("http://example.test/project"),
            "INVALID_PROVENANCE",
        ),
        ("repo", json!("example.test/project"), "INVALID_PROVENANCE"),
        (
            "repo",
            json!("https://bad host/project"),
            "INVALID_PROVENANCE",
        ),
        ("platforms", json!([]), "INVALID_MANIFEST"),
        (
            "platforms",
            json!(["windows", "windows"]),
            "INVALID_MANIFEST",
        ),
    ];
    for (field, bad, expected) in cases {
        let value = edited(|v| v[field] = bad.clone());
        assert_eq!(code(value), expected, "{field} = {bad}");
    }
    for bad in [json!(["linux"]), json!(["Windows"]), json!("windows")] {
        assert!(Package::from_value(edited(|v| v["platforms"] = bad.clone())).is_err());
    }
}

#[test]
fn spdx_expressions_are_plain_identifiers_and_operators() {
    for good in [
        "MIT",
        "GPL-3.0-or-later",
        "MIT OR Apache-2.0",
        "GPL-2.0-only WITH Classpath-exception-2.0",
        "LicenseRef-fixture",
        "NOASSERTION",
    ] {
        assert!(spdx_expression(good), "{good}");
    }
    for bad in [
        "",
        " MIT",
        "MIT ",
        "MIT  OR Apache-2.0",
        "OR",
        "MIT OR",
        "MIT Apache-2.0",
        "MIT or Apache-2.0",
        "-MIT",
        "MIT/Apache",
        "(MIT)",
        "UNRESOLVED OR",
    ] {
        assert!(!spdx_expression(bad), "{bad}");
    }
}

#[test]
fn passthrough_entries_stay_windows_only_without_releases_or_player_files() {
    let mut value = v2_mod();
    value["platforms"] = json!(["windows", "macos"]);
    assert_eq!(code(value), "INVALID_MANIFEST");
    let mut value = v2_mod();
    value["platforms"] = json!(["macos"]);
    assert_eq!(code(value), "INVALID_MANIFEST");
    let mut value = v2_mod();
    value["release"] = release()["release"].clone();
    assert_eq!(code(value), "INVALID_MANIFEST");
    let mut value = v2_mod();
    value["user_files"] = release()["user_files"].clone();
    assert_eq!(code(value), "INVALID_MANIFEST");
}

#[test]
fn a_release_is_the_only_runtime_shape_of_its_entry() {
    // Together with a source build or a deployment, or with top-level artifacts.
    let with_port = edited(|v| v["port"] = bo2rust()["port"].clone());
    assert_eq!(code(with_port), "INVALID_MANIFEST");
    let with_deploy = edited(|v| v["passthrough"] = skycraft()["passthrough"].clone());
    assert_eq!(code(with_deploy), "INVALID_MANIFEST");
    let with_artifacts = edited(|v| v["artifacts"] = skycraft()["artifacts"].clone());
    assert_eq!(code(with_artifacts), "INVALID_MANIFEST");
    // A v2 port with neither shape.
    let neither = edited(|v| {
        v.as_object_mut().unwrap().remove("release");
    });
    assert_eq!(code(neither), "INVALID_MANIFEST");
    for execution in [
        "",
        "local-dev",
        "validate-only",
        "Pinned-Release",
        "pinned_release",
    ] {
        let value = edited(|v| v["release"]["execution"] = execution.into());
        assert_eq!(code(value), "INVALID_MANIFEST", "{execution:?}");
    }
}

#[test]
fn release_pins_refuse_malformed_and_absurd_values() {
    let at = "/release/artifacts/0";
    let cases: Vec<(&str, Value)> = vec![
        ("filename", json!("dir/fixture.zip")),
        ("filename", json!("../fixture.zip")),
        ("filename", json!("C:fixture.zip")),
        ("filename", json!("fixture\\x.zip")),
        ("filename", json!("NUL.zip")),
        ("size", json!(0)),
        ("size", json!(MAX_RELEASE_BYTES + 1)),
        ("sha256", json!("A".repeat(64))),
        ("sha256", json!("a".repeat(63))),
        ("sha256", json!("g".repeat(64))),
        ("sha256", json!(hash('3'))),
        ("source_url", json!("http://example.test/fixture.zip")),
        ("source_url", json!("https://")),
        ("source_url", json!("https://user@example.test/fixture.zip")),
        ("source_url", json!("https://example.test/a b.zip")),
        ("source_url", json!("ftp://example.test/fixture.zip")),
        ("checked_on", json!("2026-13-01")),
        ("checked_on", json!("2026-11-00")),
        ("checked_on", json!("today")),
        ("acquired_by", json!("")),
        ("acquired_by", json!(" Fixture")),
        ("acquired_by", json!("x".repeat(257))),
        ("acquisition", json!("scraped")),
        ("format", json!("tar.gz")),
        ("format", json!("exe")),
        ("id", json!("Win")),
        ("id", json!("mac")),
    ];
    for (field, bad) in cases {
        let value = edited(|v| *v.pointer_mut(&format!("{at}/{field}")).unwrap() = bad.clone());
        let error = Package::from_value(value).unwrap_err();
        assert!(
            matches!(error.code, "INVALID_MANIFEST" | "PATH_ESCAPE"),
            "{field} = {bad}: {}",
            error.code
        );
    }
    for bad in [json!(-1), json!(1.5), json!("10"), json!(u64::MAX)] {
        let value = edited(|v| v["release"]["artifacts"][0]["size"] = bad.clone());
        assert!(Package::from_value(value).is_err(), "{bad}");
    }
    // An artifact for a platform the entry does not list.
    let value = edited(|v| {
        v["platforms"] = json!(["windows"]);
        v["release"]["run"].as_array_mut().unwrap().pop();
    });
    assert_eq!(code(value), "INVALID_MANIFEST");
    // Empty and oversized artifact lists.
    let value = edited(|v| v["release"]["artifacts"] = json!([]));
    assert_eq!(code(value), "INVALID_MANIFEST");
    let value = edited(|v| {
        let artifacts = v["release"]["artifacts"].as_array_mut().unwrap();
        let template = artifacts[2].clone();
        for index in 0..14 {
            let mut extra = template.clone();
            extra["id"] = format!("extra-{index}").into();
            extra["sha256"] = format!("{index:064x}").into();
            artifacts.push(extra);
        }
    });
    assert_eq!(code(value), "INVALID_MANIFEST");
    // Unknown fields, including ways to smuggle a command or a path.
    for field in ["shell", "command", "install_path", "url"] {
        let value = edited(|v| v["release"]["artifacts"][0][field] = "x".into());
        assert!(Package::from_value(value).is_err(), "{field}");
        let value = edited(|v| v["release"]["run"][0][field] = "x".into());
        assert!(Package::from_value(value).is_err(), "{field}");
        let value = edited(|v| v["release"][field] = "x".into());
        assert!(Package::from_value(value).is_err(), "{field}");
    }
}

#[test]
fn run_targets_are_native_programs_with_fixed_arguments() {
    let refused = |edit: &dyn Fn(&mut Value)| {
        let mut value = release();
        edit(&mut value);
        let error = Package::from_value(value).unwrap_err();
        assert!(
            matches!(error.code, "INVALID_MANIFEST" | "PATH_ESCAPE"),
            "{}",
            error.code
        );
    };
    // Coverage of platforms.
    refused(&|v| {
        v["release"]["run"].as_array_mut().unwrap().pop();
    });
    refused(&|v| v["release"]["run"][1]["platform"] = "windows".into());
    refused(&|v| v["release"]["run"] = json!([]));
    // Artifacts: unknown, or another platform's.
    refused(&|v| v["release"]["run"][0]["artifact"] = "missing".into());
    refused(&|v| v["release"]["run"][0]["artifact"] = "mac".into());
    // Executables.
    for exe in [
        "../fixture.exe",
        "/fixture.exe",
        "C:/fixture.exe",
        "fixture\\fixture.exe",
        "fixture//fixture.exe",
        "fixture/CON.exe",
        "fixture/run.bat",
        "fixture/run.cmd",
        "fixture/run.ps1",
        "fixture/run.com",
        "fixture/run.lnk",
        "fixture/fixture",
        "fixture/fixture.exe.bat",
    ] {
        refused(&|v| v["release"]["run"][0]["exe"] = exe.into());
    }
    for exe in [
        "fixture.exe",
        "run.sh",
        "Fixture.command",
        "Fixture.app",
        "run.py",
        "lib.jar",
    ] {
        refused(&|v| v["release"]["run"][1]["exe"] = exe.into());
    }
    // Arguments: data, never placeholders, shells or escaping paths.
    for arg in [
        "",
        "{game_dir}",
        "{save_dir}/x",
        "x{y}",
        "/etc/passwd",
        "C:/x",
        "c:x",
        "a\\b",
        "../x",
        "a/../b",
        "--dir=..",
        "--dir=/abs",
        "--dir=C:/x",
        "-o=c:x",
        "line\nbreak",
        "nul\0",
    ] {
        refused(&|v| v["release"]["run"][0]["args"][0] = arg.into());
    }
    refused(&|v| v["release"]["run"][0]["args"][0] = "x".repeat(1025).into());
    refused(&|v| v["release"]["run"][0]["args"] = json!(vec!["-x"; 65]));
    // A shell-style string is not an argument list.
    let value = edited(|v| v["release"]["run"][0]["args"] = json!("-f --name=x"));
    assert_eq!(code(value), "INVALID_JSON");
    // Accepted shapes.
    for exe in ["fixture.exe", "bin/Fixture.EXE"] {
        Package::from_value(edited(|v| v["release"]["run"][0]["exe"] = exe.into())).unwrap();
    }
    Package::from_value(edited(|v| {
        v["release"]["run"][0]["args"] = json!(vec!["-x"; 64]);
    }))
    .unwrap();
}

#[test]
fn player_files_carry_hashes_never_paths() {
    let at = "/user_files/0/accepted/0";
    let cases: Vec<(&str, Value)> = vec![
        ("sha256", json!("A".repeat(64))),
        ("sha256", json!("1".repeat(65))),
        ("size", json!(0)),
        ("size", json!(MAX_USER_FILE_BYTES + 1)),
        ("source_url", json!("http://example.test/hashes")),
        ("source_url", json!("https://bad host/hashes")),
        ("checked_on", json!("2026-1-01")),
        ("label", json!("")),
        ("label", json!("x".repeat(121))),
    ];
    for (field, bad) in cases {
        let value = edited(|v| *v.pointer_mut(&format!("{at}/{field}")).unwrap() = bad.clone());
        assert_eq!(code(value), "INVALID_MANIFEST", "{field} = {bad}");
    }
    for field in ["path", "file", "location", "install_dir"] {
        let value = edited(|v| v["user_files"][0][field] = "C:/Games/file.bin".into());
        assert_eq!(code(value), "INVALID_JSON", "{field}");
        let value = edited(|v| v.pointer_mut(at).unwrap()[field] = "file.bin".into());
        assert_eq!(code(value), "INVALID_JSON", "{field}");
    }
    let duplicate = edited(|v| {
        let accepted = v["user_files"][0]["accepted"].as_array_mut().unwrap();
        accepted.push(accepted[0].clone());
    });
    assert_eq!(code(duplicate), "INVALID_MANIFEST");
    let duplicate = edited(|v| {
        let files = v["user_files"].as_array_mut().unwrap();
        files.push(files[0].clone());
    });
    assert_eq!(code(duplicate), "INVALID_MANIFEST");
    for (field, bad) in [
        ("id", json!("Game Data")),
        ("label", json!("")),
        ("accepted", json!([])),
    ] {
        let value = edited(|v| v["user_files"][0][field] = bad.clone());
        assert!(matches!(code(value), "INVALID_MANIFEST"), "{field} = {bad}");
    }
    let many = edited(|v| {
        let accepted = v["user_files"][0]["accepted"].as_array_mut().unwrap();
        let template = accepted[0].clone();
        accepted.clear();
        for index in 0..65 {
            let mut entry = template.clone();
            entry["sha256"] = format!("{index:064x}").into();
            accepted.push(entry);
        }
    });
    assert_eq!(code(many), "INVALID_MANIFEST");
    let many = edited(|v| {
        let files = v["user_files"].as_array_mut().unwrap();
        let template = files[0].clone();
        files.clear();
        for index in 0..17 {
            let mut entry = template.clone();
            entry["id"] = format!("file-{index}").into();
            files.push(entry);
        }
    });
    assert_eq!(code(many), "INVALID_MANIFEST");
}

const AUTHORED: &[(&str, &str)] = &[
    ("price", "PAYMENT_FIELDS_FORBIDDEN"),
    ("paywall", "PAYMENT_FIELDS_FORBIDDEN"),
    ("unlock", "PAYMENT_FIELDS_FORBIDDEN"),
    ("licence_key", "PAYMENT_FIELDS_FORBIDDEN"),
    ("verified", "TRUST_FIELDS_FORBIDDEN"),
    ("safe", "TRUST_FIELDS_FORBIDDEN"),
    ("malwareFree", "TRUST_FIELDS_FORBIDDEN"),
    ("trust_level", "TRUST_FIELDS_FORBIDDEN"),
    ("lifecycle", "CATALOG_FIELDS_FORBIDDEN"),
    ("reviewed_by", "CATALOG_FIELDS_FORBIDDEN"),
    ("Reviewer", "CATALOG_FIELDS_FORBIDDEN"),
    ("curator", "CATALOG_FIELDS_FORBIDDEN"),
    ("listed", "CATALOG_FIELDS_FORBIDDEN"),
    ("revoked", "CATALOG_FIELDS_FORBIDDEN"),
    ("approval", "CATALOG_FIELDS_FORBIDDEN"),
];
const BLOCKS: [&str; 6] = [
    "",
    "/release",
    "/release/artifacts/0",
    "/release/run/0",
    "/user_files/0",
    "/user_files/0/accepted/0",
];

#[test]
fn payment_trust_and_catalog_claims_are_refused_in_every_v2_block() {
    for &(key, expected) in AUTHORED {
        for block in BLOCKS {
            let value = edited(|v| v.pointer_mut(block).unwrap()[key] = false.into());
            assert_eq!(code(value), expected, "{block}/{key}");
        }
        // Nested anywhere, also inside the source-build port of a v2 entry.
        let mut value = v2_port();
        value["port"]["generated_files"][0]["fields"]["annotation"] =
            json!({"nested": [{key: true}]});
        assert_eq!(code(value), expected, "port/{key}");
    }
    // Catalog keys are a v2 rule; the v1 refusal of an unknown field is unchanged.
    let mut value = bo2rust();
    value["lifecycle"] = "listed".into();
    assert_eq!(code(value), "INVALID_JSON");
}

#[test]
fn unresolved_is_refused_in_every_v2_string() {
    for pointer in [
        "/title",
        "/summary",
        "/licence_spdx",
        "/release/artifacts/0/filename",
        "/release/artifacts/0/sha256",
        "/release/artifacts/0/size",
        "/release/artifacts/0/source_url",
        "/release/artifacts/0/acquired_by",
        "/release/run/0/exe",
        "/release/run/0/args/0",
        "/user_files/0/label",
        "/user_files/0/accepted/0/sha256",
        "/user_files/0/accepted/0/size",
        "/user_files/0/accepted/0/source_url",
    ] {
        let value = edited(|v| *v.pointer_mut(pointer).unwrap() = "UNRESOLVED".into());
        assert_eq!(code(value), "UNRESOLVED", "{pointer}");
    }
}

#[test]
fn anti_cheat_titles_stay_refused_for_v2_hosts() {
    let registry = Registry::bundled().unwrap();
    for game in [
        "rainbow-six-siege",
        "deadlock",
        "helldivers-2",
        "black-ops-2",
    ] {
        let mut value = v2_mod();
        value["requires"]["games"][0]["game_id"] = game.into();
        // Valid data; admission is what refuses it, before any deployment.
        let package = Package::from_value(value).unwrap();
        let host = &package.requires.games[0];
        assert_eq!(host.role, "host");
        assert_eq!(
            registry.admit(&host.game_id).unwrap_err().code,
            "POLICY_REFUSED",
            "{game}"
        );
    }
    registry.admit("skyrim-se").unwrap();
}

/// No JSON Schema crate is available; this keeps the closed lists of
/// `schemas/package.schema.json` and the Rust validator in step.
#[test]
fn json_schema_agrees_with_the_v2_vocabularies() {
    let schema = schema();
    let strings = |pointer: &str| -> Vec<String> {
        schema
            .pointer(pointer)
            .unwrap_or_else(|| panic!("{pointer}"))
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        schema["properties"]["schema_version"]["enum"],
        json!([1, 2])
    );
    assert_eq!(strings("/$defs/entryKind/enum"), ENTRY_KINDS);
    assert_eq!(strings("/$defs/platform/enum"), PLATFORMS);
    assert_eq!(
        strings("/$defs/releaseArtifact/properties/format/enum"),
        RELEASE_FORMATS
    );
    assert_eq!(
        schema.pointer("/$defs/release/properties/execution/const"),
        Some(&json!(PINNED_RELEASE))
    );
    assert_eq!(
        strings("/$defs/port/properties/execution/enum"),
        ["validate-only", "local-dev"]
    );
    assert_eq!(
        schema.pointer("/$defs/releaseArtifact/properties/size/maximum"),
        Some(&json!(MAX_RELEASE_BYTES))
    );
    assert_eq!(
        schema.pointer("/$defs/acceptedFile/properties/size/maximum"),
        Some(&json!(MAX_USER_FILE_BYTES))
    );
    for field in V2_FIELDS {
        assert!(schema["properties"].get(field).is_some(), "{field}");
    }
    // The v1 branch forbids every v2 field; the v2 branch requires the listing fields.
    let branches = schema["allOf"].as_array().unwrap();
    let v1 = branches
        .iter()
        .find(|b| b.pointer("/if/properties/schema_version/const") == Some(&json!(1)))
        .expect("v1 branch");
    let forbidden: Vec<_> = v1["then"]["not"]["anyOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["required"][0].as_str().unwrap())
        .collect();
    assert_eq!(forbidden, V2_FIELDS);
    let v2 = branches
        .iter()
        .find(|b| b.pointer("/if/properties/schema_version/const") == Some(&json!(2)))
        .expect("v2 branch");
    assert_eq!(
        v2["then"]["required"],
        json!([
            "entry_kind",
            "title",
            "summary",
            "licence_spdx",
            "platforms"
        ])
    );
    // Entry kind to model: one branch per model.
    for kind in EntryKind::ALL {
        let model = match kind.model() {
            Kind::Passthrough => "passthrough",
            Kind::Port => "port",
        };
        assert!(
            branches.iter().any(|b| {
                b.pointer("/if/properties/kind/const") == Some(&json!(model))
                    && b.pointer("/then/properties/entry_kind/enum")
                        .and_then(Value::as_array)
                        .is_some_and(|kinds| kinds.contains(&json!(kind.as_str())))
            }),
            "{}",
            kind.as_str()
        );
    }
}
