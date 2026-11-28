//! Synthetic files under explicit temporary data roots; no game or account access.
use nosblox_core::trust::{LOCAL_FIXTURE_SOURCE, NativeArtifact, TrustStore};
use nosblox_core::{Result, util};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

struct Temp {
    root: PathBuf,
    links: Vec<PathBuf>,
}
impl Temp {
    fn new() -> Self {
        let root =
            test_paths::temp_root().join(format!("nosblox-trust-test-{}", util::unique_id()));
        fs::create_dir(&root).unwrap();
        Self {
            root,
            links: Vec::new(),
        }
    }
    fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    fn store(&self) -> TrustStore {
        TrustStore::new(&self.data()).unwrap()
    }
    fn approval(&self, artifact: &NativeArtifact) -> PathBuf {
        self.data()
            .join("approvals")
            .join(format!("{}.json", artifact.sha256))
    }
    fn blocklist(&self, value: Value) {
        fs::create_dir_all(self.data()).unwrap();
        fs::write(
            self.data().join("blocklist.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
    }
    fn directory_link(&mut self, name: &str, target: &Path) -> PathBuf {
        let link = name
            .split('/')
            .fold(self.root.clone(), |path, part| path.join(part));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let output = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&link)
                .arg(target)
                .creation_flags(0x0800_0000)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &link).unwrap();
        self.links.push(link.clone());
        link
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        // Unlink only run-owned links before recursively removing this fixture.
        for link in &self.links {
            #[cfg(windows)]
            let _ = fs::remove_dir(link);
            #[cfg(unix)]
            let _ = fs::remove_file(link);
        }
        if self.root.parent() == Some(test_paths::temp_root().as_path())
            && self
                .root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("nosblox-trust-test-")
        {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn artifact(bytes: &[u8]) -> NativeArtifact {
    NativeArtifact {
        name: "SKSE/Plugins/fixture.dll".into(),
        size: bytes.len() as u64,
        sha256: util::sha256(bytes),
        source: "https://example.org/releases/fixture.zip".into(),
    }
}
fn code<T>(result: Result<T>, expected: &str) {
    match result {
        Ok(_) => panic!("Expected {expected}"),
        Err(error) => assert_eq!(error.code, expected, "{error}"),
    }
}
fn record(temp: &Temp, artifact: &NativeArtifact) -> Value {
    serde_json::from_slice(&fs::read(temp.approval(artifact)).unwrap()).unwrap()
}
fn write_record(temp: &Temp, artifact: &NativeArtifact, value: &Value) {
    fs::write(temp.approval(artifact), serde_json::to_vec(value).unwrap()).unwrap();
}
fn revoked(hash: &str) -> Value {
    json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":"Withdrawn synthetic release"}]})
}

#[test]
fn reads_leave_missing_local_store_and_blocklist_absent() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.check_blocklist(&item.sha256).unwrap();
    store.check_hashes(&[]).unwrap();
    store.check_artifacts(&[]).unwrap();
    assert_eq!(
        store
            .missing_approvals(std::slice::from_ref(&item))
            .unwrap(),
        vec![item]
    );
    assert!(!temp.data().exists());
}

#[test]
fn first_native_archive_and_every_exe_dll_need_explicit_approval() {
    let temp = Temp::new();
    let store = temp.store();
    let mut archive = artifact(b"synthetic archive");
    archive.name = "fixture.zip".into();
    let mut exe = artifact(b"synthetic exe");
    exe.name = "loader.exe".into();
    let dll = artifact(b"synthetic dll");
    let items = vec![archive, exe, dll];
    for item in &items {
        code(store.check_artifacts(&items), "APPROVAL_REQUIRED");
        code(store.approve(item, false), "APPROVAL_REQUIRED");
        assert!(!temp.approval(item).exists());
        store.approve(item, true).unwrap();
        let saved = record(&temp, item);
        assert_eq!(saved["artifact"], serde_json::to_value(item).unwrap());
        assert_eq!(saved["explicit_local_approval"], true);
        assert_eq!(saved["source_kind"], "https");
        assert!(
            saved["approval_notice"]
                .as_str()
                .unwrap()
                .contains("not verification")
        );
        assert!(saved["approved_at"].as_str().unwrap().starts_with("unix:"));
        for key in ["verified", "safe", "trust_level", "acquired_by", "auth_key"] {
            assert!(saved.get(key).is_none());
        }
    }
    store.check_artifacts(&items).unwrap();
    temp.store().check_artifacts(&items).unwrap();
    assert_eq!(
        fs::read_dir(temp.data().join("approvals")).unwrap().count(),
        3
    );
    assert!(!temp.data().join("blocklist.json").exists());
}

#[test]
fn changed_hash_needs_new_consent() {
    let temp = Temp::new();
    let store = temp.store();
    let old = artifact(b"old");
    let new = artifact(b"new");
    store.approve(&old, true).unwrap();
    code(
        store.check_artifacts(std::slice::from_ref(&new)),
        "APPROVAL_REQUIRED",
    );
    assert_eq!(
        store.missing_approvals(&[old, new.clone()]).unwrap(),
        vec![new.clone()]
    );
    store.approve(&new, true).unwrap();
    store.check_artifacts(&[new]).unwrap();
}

#[test]
fn name_and_source_aliases_share_consent_and_preserve_original_evidence() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let original = fs::read(temp.approval(&item)).unwrap();
    for field in ["name", "source", "both"] {
        let mut changed = item.clone();
        match field {
            "name" => changed.name = "different.dll".into(),
            "source" => changed.source = "https://another.example/release.zip".into(),
            _ => {
                changed.name = "another/location/loader.exe".into();
                changed.source = LOCAL_FIXTURE_SOURCE.into();
            }
        }
        store
            .check_artifacts(std::slice::from_ref(&changed))
            .unwrap();
        assert!(
            store
                .missing_approvals(std::slice::from_ref(&changed))
                .unwrap()
                .is_empty()
        );
        store.approve(&changed, true).unwrap();
        temp.store().check_artifacts(&[changed]).unwrap();
        assert_eq!(original, fs::read(temp.approval(&item)).unwrap());
        assert_eq!(
            record(&temp, &item)["artifact"],
            serde_json::to_value(&item).unwrap()
        );
    }
    assert_eq!(
        fs::read_dir(temp.data().join("approvals")).unwrap().count(),
        1
    );
}

#[test]
fn approval_byte_size_and_hash_mismatches_are_refused() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let original = fs::read(temp.approval(&item)).unwrap();
    let mut changed = item.clone();
    changed.name = "renamed.dll".into();
    changed.source = LOCAL_FIXTURE_SOURCE.into();
    changed.size += 1;
    code(
        store.check_artifacts(std::slice::from_ref(&changed)),
        "APPROVAL_MISMATCH",
    );
    code(store.approve(&changed, true), "APPROVAL_MISMATCH");
    assert_eq!(original, fs::read(temp.approval(&item)).unwrap());
    let other = artifact(b"other");
    fs::copy(temp.approval(&item), temp.approval(&other)).unwrap();
    code(store.check_artifacts(&[other]), "APPROVAL_MISMATCH");
}

#[test]
fn local_revocation_overrides_approval_for_install_and_every_launch() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let install_gate = || store.check_artifacts(std::slice::from_ref(&item));
    let launch_gate = || store.check_artifacts(std::slice::from_ref(&item));
    install_gate().unwrap();
    launch_gate().unwrap();
    temp.blocklist(revoked(&item.sha256));
    let mut alias = item.clone();
    alias.name = "another/location.dll".into();
    alias.source = LOCAL_FIXTURE_SOURCE.into();
    for result in [
        install_gate(),
        launch_gate(),
        store.approve(&item, true),
        store.check_artifacts(std::slice::from_ref(&alias)),
        store.approve(&alias, true),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.code, "REVOKED_HASH");
        assert!(error.message.contains(&item.sha256));
        assert!(error.message.contains("Withdrawn synthetic release"));
        assert!(
            error
                .message
                .contains("uninstall/restore remains available")
        );
    }
    assert!(temp.approval(&item).exists());
    temp.blocklist(json!({"schema_version":1,"revoked":[]}));
    launch_gate().unwrap();
}

#[test]
fn every_supplied_hash_is_checked_including_non_native_members() {
    let temp = Temp::new();
    let store = temp.store();
    let first = util::sha256(b"archive");
    let member = util::sha256(b"non-native member");
    temp.blocklist(revoked(&member));
    code(store.check_hashes(&[first, member.clone()]), "REVOKED_HASH");
    code(store.check_blocklist(&member), "REVOKED_HASH");
}

#[test]
fn revocations_precede_missing_and_corrupt_approvals_across_whole_batch() {
    let temp = Temp::new();
    let store = temp.store();
    let first = artifact(b"one");
    let second = artifact(b"two");
    temp.blocklist(revoked(&second.sha256));
    code(
        store.missing_approvals(&[first.clone(), second.clone()]),
        "REVOKED_HASH",
    );
    store.approve(&first, true).unwrap();
    fs::write(temp.approval(&first), b"broken json").unwrap();
    code(store.check_artifacts(&[first, second]), "REVOKED_HASH");
}

#[test]
fn malformed_blocklists_and_duplicate_revocations_fail_closed() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let hash = &item.sha256;
    let invalid = vec![
        "{".into(),
        "null".into(),
        json!({"schema_version":2,"revoked":[]}).to_string(),
        json!({"schema_version":1,"revoked":[],"online":true}).to_string(),
        json!({"schema_version":1,"revoked":[{"sha256":"bad","reason":"bad"}]}).to_string(),
        json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":""}]}).to_string(),
        json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":"bad\nreason"}]}).to_string(),
        json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":"one"},{"sha256":hash,"reason":"two"}]}).to_string(),
        json!({"schema_version":1,"revoked":[{"sha256":hash,"reason":"bad","safe":true}]}).to_string(),
        "{\"schema_version\":1,\"schema_version\":1,\"revoked\":[]}".into(),
        format!("{{\"schema_version\":1,\"revoked\":[{{\"sha256\":\"{hash}\",\"sha256\":\"{hash}\",\"reason\":\"bad\"}}]}}"),
    ];
    for invalid in invalid {
        fs::write(temp.data().join("blocklist.json"), &invalid).unwrap();
        code(
            store.check_artifacts(std::slice::from_ref(&item)),
            "INVALID_BLOCKLIST",
        );
        code(store.approve(&item, true), "INVALID_BLOCKLIST");
        assert_eq!(
            fs::read_to_string(temp.data().join("blocklist.json")).unwrap(),
            invalid
        );
    }
}

#[test]
fn broken_approval_json_is_preserved_even_when_confirmation_is_true() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    for invalid in ["{", "null", "{}"] {
        fs::write(temp.approval(&item), invalid).unwrap();
        code(
            store.missing_approvals(std::slice::from_ref(&item)),
            "INVALID_APPROVAL",
        );
        code(store.approve(&item, true), "INVALID_APPROVAL");
        assert_eq!(fs::read_to_string(temp.approval(&item)).unwrap(), invalid);
    }
}

#[test]
fn edited_approval_claims_and_source_kind_fail_closed() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let original = record(&temp, &item);
    for (key, value) in [
        ("schema_version", json!(2)),
        ("explicit_local_approval", json!(false)),
        ("approval_notice", json!("verified safe")),
        ("source_kind", json!("local-fixture")),
        ("approved_at", json!("")),
        ("approved_at", json!("unix:not-a-time")),
        ("verified", json!(true)),
        ("auth_key", json!("invented")),
    ] {
        let mut edited = original.clone();
        edited[key] = value;
        write_record(&temp, &item, &edited);
        code(
            store.check_artifacts(std::slice::from_ref(&item)),
            "INVALID_APPROVAL",
        );
        code(store.approve(&item, true), "INVALID_APPROVAL");
    }
}

#[test]
fn approval_timestamp_is_metadata_not_an_authentication_or_expiry_key() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    for timestamp in ["unix:0", "unix:9999999999"] {
        let mut saved = record(&temp, &item);
        saved["approved_at"] = json!(timestamp);
        write_record(&temp, &item, &saved);
        store.check_artifacts(std::slice::from_ref(&item)).unwrap();
        saved["explicit_local_approval"] = json!(false);
        write_record(&temp, &item, &saved);
        code(
            store.check_artifacts(std::slice::from_ref(&item)),
            "INVALID_APPROVAL",
        );
        saved["explicit_local_approval"] = json!(true);
        write_record(&temp, &item, &saved);
    }
}

#[test]
fn native_descriptor_rejects_unknown_fields_and_safety_claims() {
    for field in [
        "verified",
        "safe",
        "scanned",
        "malwareFree",
        "trust_level",
        "acquired_by",
    ] {
        let mut value = serde_json::to_value(artifact(b"one")).unwrap();
        value[field] = json!(true);
        assert!(serde_json::from_value::<NativeArtifact>(value).is_err());
    }
}

#[test]
fn device_traversal_control_and_unbounded_names_are_rejected() {
    let temp = Temp::new();
    let store = temp.store();
    let mut names = vec![
        "",
        "../evil.dll",
        "a/../../b",
        "/absolute.dll",
        "C:/evil.dll",
        "a\\b.dll",
        "CON",
        "CONIN$.exe",
        "CONOUT$",
        "CLOCK$",
        "COM¹.dll",
        "LPT².exe",
        "a/NUL.dll",
        "COM1.exe",
        "LPT9.dll",
        "a//b",
        "a/./b",
        "name.",
        "name ",
        "a\n.dll",
        "a\u{0085}.dll",
        "evil:stream",
        " leading.dll",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    names.push("x".repeat(256));
    names.push("part/".repeat(205));
    for name in names {
        let mut item = artifact(b"one");
        item.name = name;
        assert!(store.approve(&item, true).is_err(), "{}", item.name);
        assert!(!temp.data().exists());
    }
}

#[test]
fn zero_byte_native_artifacts_are_rejected() {
    let temp = Temp::new();
    let mut item = artifact(b"");
    code(temp.store().approve(&item, true), "INVALID_ARTIFACT");
    item.size = 1;
    item.validate().unwrap();
    assert!(!temp.data().exists());
}

#[test]
fn invalid_hashes_cannot_be_used_as_record_paths() {
    let temp = Temp::new();
    let store = temp.store();
    for hash in [
        "",
        "../escape",
        &"a".repeat(63),
        &"g".repeat(64),
        &"A".repeat(64),
    ] {
        code(store.check_blocklist(hash), "INVALID_HASH");
        let mut item = artifact(b"one");
        item.sha256 = hash.into();
        code(store.approve(&item, true), "INVALID_ARTIFACT");
    }
    assert!(!temp.data().exists());
}

#[test]
fn sources_require_https_authority_or_exact_fixture_literal() {
    for source in [
        "https://example.org/a#member",
        "https://example.org:443/a",
        "https://[::1]:443/a",
        LOCAL_FIXTURE_SOURCE,
    ] {
        let mut item = artifact(b"one");
        item.source = source.into();
        item.validate().unwrap();
    }
    for source in [
        "",
        "http://example.org/a",
        "https://",
        "https:///a",
        "https://?query",
        "https://user@example.org/a",
        "https://x\\evil/a",
        "https://x/a\n",
        "https://bad host/a",
        "https://x:/a",
        "https://x:65536/a",
        "https://x:0/a",
        "https://[bad]/a",
        "https://[::1]extra/a",
        "https://-bad/a",
        "https://./a",
        "file:///fixture.dll",
        "fixture://synthetic",
        "local-fixture/../../evil",
        "safe",
    ] {
        let mut item = artifact(b"one");
        item.source = source.into();
        code(item.validate(), "INVALID_SOURCE");
    }
    let mut item = artifact(b"one");
    item.source = format!("https://example.org/{}", "x".repeat(4096));
    code(item.validate(), "INVALID_SOURCE");
}

#[test]
fn literal_fixture_source_is_recorded_as_provenance_only() {
    let temp = Temp::new();
    let store = temp.store();
    let mut item = artifact(b"fixture");
    item.source = LOCAL_FIXTURE_SOURCE.into();
    store.approve(&item, true).unwrap();
    assert_eq!(record(&temp, &item)["source_kind"], "local-fixture");
    store.check_artifacts(&[item]).unwrap();
}

#[test]
fn repeated_hashes_are_deduplicated_across_names_and_sources() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    assert_eq!(
        store
            .missing_approvals(&[item.clone(), item.clone()])
            .unwrap(),
        vec![item.clone()]
    );
    let mut alias = item.clone();
    alias.name = "another.dll".into();
    alias.source = LOCAL_FIXTURE_SOURCE.into();
    let items = [item.clone(), alias.clone(), item.clone()];
    assert_eq!(store.missing_approvals(&items).unwrap(), vec![item.clone()]);
    assert_eq!(
        store
            .missing_approvals(&[alias.clone(), item.clone()])
            .unwrap(),
        vec![alias.clone()]
    );
    code(store.check_artifacts(&items), "APPROVAL_REQUIRED");
    store.approve(&alias, true).unwrap();
    store.check_artifacts(&items).unwrap();
    store.approve(&item, true).unwrap();
    assert_eq!(
        record(&temp, &item)["artifact"],
        serde_json::to_value(alias).unwrap()
    );
}

#[test]
fn conflicting_sizes_for_one_hash_fail_before_and_after_approval() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    let mut conflict = item.clone();
    conflict.name = "another.dll".into();
    conflict.source = LOCAL_FIXTURE_SOURCE.into();
    conflict.size += 1;
    let items = [item.clone(), conflict];
    code(store.missing_approvals(&items), "APPROVAL_MISMATCH");
    code(store.check_artifacts(&items), "APPROVAL_MISMATCH");
    assert!(!temp.data().exists());
    store.approve(&item, true).unwrap();
    code(store.missing_approvals(&items), "APPROVAL_MISMATCH");
    code(store.check_artifacts(&items), "APPROVAL_MISMATCH");
}

#[test]
fn repeated_approval_does_not_rewrite_record_or_leave_staging_files() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let before = fs::read(temp.approval(&item)).unwrap();
    store.approve(&item, true).unwrap();
    assert_eq!(before, fs::read(temp.approval(&item)).unwrap());
    assert_eq!(
        fs::read_dir(temp.data().join("approvals")).unwrap().count(),
        1
    );
}

#[test]
fn oversized_local_json_fails_closed() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let huge = vec![b' '; 1024 * 1024 + 1];
    fs::write(temp.approval(&item), &huge).unwrap();
    code(
        store.check_artifacts(std::slice::from_ref(&item)),
        "INVALID_APPROVAL",
    );
    fs::write(temp.data().join("blocklist.json"), huge).unwrap();
    code(store.check_blocklist(&item.sha256), "INVALID_BLOCKLIST");
}

#[test]
fn json_directories_and_non_directory_store_roots_are_refused() {
    let temp = Temp::new();
    fs::write(temp.data(), b"not a directory").unwrap();
    code(TrustStore::new(&temp.data()), "PATH_ESCAPE");
    fs::remove_file(temp.data()).unwrap();
    fs::create_dir_all(temp.data().join("blocklist.json")).unwrap();
    let store = temp.store();
    code(
        store.check_blocklist(&artifact(b"one").sha256),
        "INVALID_BLOCKLIST",
    );
    fs::remove_dir(temp.data().join("blocklist.json")).unwrap();
    fs::create_dir_all(temp.approval(&artifact(b"one"))).unwrap();
    code(
        store.check_artifacts(&[artifact(b"one")]),
        "INVALID_APPROVAL",
    );
}

#[test]
fn relative_and_traversing_roots_are_refused_without_writes() {
    code(TrustStore::new(Path::new("relative-data")), "PATH_ESCAPE");
    let temp = Temp::new();
    code(
        TrustStore::new(&temp.root.join("nested/../data")),
        "PATH_ESCAPE",
    );
    assert!(!temp.data().exists());
}

#[test]
#[cfg(any(windows, unix))]
fn game_directory_link_and_linked_ancestors_are_refused() {
    let mut temp = Temp::new();
    let target = temp.root.join("synthetic-game");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("preserve.ini"), b"foreign synthetic bytes").unwrap();
    let link = temp.directory_link("game-link", &target);
    code(TrustStore::new(&link), "PATH_ESCAPE");
    code(TrustStore::new(&link.join("absent-data")), "PATH_ESCAPE");
    assert!(!target.join("absent-data").exists());
    assert_eq!(
        fs::read(target.join("preserve.ini")).unwrap(),
        b"foreign synthetic bytes"
    );
}

#[test]
#[cfg(any(windows, unix))]
fn approvals_directory_links_are_rechecked_after_store_creation() {
    let mut temp = Temp::new();
    let store = temp.store();
    let target = temp.root.join("foreign");
    fs::create_dir(&target).unwrap();
    fs::create_dir(temp.data()).unwrap();
    temp.directory_link("data/approvals", &target);
    let item = artifact(b"one");
    code(store.check_blocklist(&item.sha256), "PATH_ESCAPE");
    code(
        store.check_artifacts(std::slice::from_ref(&item)),
        "PATH_ESCAPE",
    );
    code(store.approve(&item, true), "PATH_ESCAPE");
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn hardlinked_approval_and_blocklist_files_fail_closed() {
    let temp = Temp::new();
    let store = temp.store();
    let item = artifact(b"one");
    store.approve(&item, true).unwrap();
    let preserved = temp.root.join("preserved-approval.json");
    fs::hard_link(temp.approval(&item), &preserved).unwrap();
    code(
        store.check_artifacts(std::slice::from_ref(&item)),
        "PATH_ESCAPE",
    );
    code(store.approve(&item, true), "PATH_ESCAPE");
    let before = fs::read(preserved).unwrap();
    assert_eq!(before, fs::read(temp.approval(&item)).unwrap());
    temp.blocklist(json!({"schema_version":1,"revoked":[]}));
    fs::hard_link(
        temp.data().join("blocklist.json"),
        temp.root.join("preserved-blocklist.json"),
    )
    .unwrap();
    code(store.check_blocklist(&item.sha256), "PATH_ESCAPE");
}

#[path = "test_paths.rs"]
mod test_paths;
