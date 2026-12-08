//! Capability reports, lineage and diffs through the real `prepare` command
//! (verification-and-tips.md section 6: the port cases of VA6, VA7, VA14 and
//! VA15). The runtime folder is seeded with synthetic outputs and their
//! `runtime.json`, under a fixture git repository that holds the catalog's
//! commit, so `prepare` only verifies and approves: nothing is built or run.
//!
//! Windows only, like prepare.rs (the `prepare` fixture is not ported to macOS).
#![cfg(windows)]
#[path = "../../nosblox-core/tests/inspect_support.rs"]
mod inspect_support;

use inspect_support::*;
use nosblox_core::util::{self, sha256};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

struct Fixture {
    root: PathBuf,
    revs: Vec<String>,
    git_url: String,
    outputs: Vec<String>,
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=nosblox fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    /// A repository with two commits (two versions of the port) and a catalog
    /// that pins the first.
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("nosblox-reports-prepare-{}", util::unique_id()));
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("catalog/manifests")).unwrap();
        git(&repo, &["init", "-q"]);
        let mut revs = Vec::new();
        for version in ["version 1", "version 2"] {
            fs::write(repo.join("README.md"), version).unwrap();
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", version]);
            revs.push(git(&repo, &["rev-parse", "HEAD"]));
        }
        let manifest: Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        let outputs = manifest["port"]["runtime"]["build"]["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|output| output["path"].as_str().unwrap().to_owned())
            .collect();
        let fixture = Self {
            root,
            git_url: manifest["port"]["runtime"]["git"]
                .as_str()
                .unwrap()
                .to_owned(),
            outputs,
            revs,
        };
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests/skycraft.json"),
            fixture.root.join("catalog/manifests/skycraft.json"),
        )
        .unwrap();
        fixture.pin(0);
        fixture
    }
    fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    /// Points the catalog at one of the two commits.
    fn pin(&self, version: usize) {
        let mut manifest: Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        manifest["port"]["runtime"]["rev"] = self.revs[version].clone().into();
        fs::write(
            self.root.join("catalog/manifests/bo2rust.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }
    fn runtime(&self, version: usize) -> PathBuf {
        self.data()
            .join("ports/bo2rust/runtime")
            .join(&self.revs[version])
    }
    /// Writes the outputs of one version and the record `prepare` would write.
    fn seed(&self, version: usize, files: [&[u8]; 3]) {
        let dir = self.runtime(version);
        let mut outputs = Vec::new();
        for (path, bytes) in self.outputs.iter().zip(files) {
            fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            fs::write(dir.join(path), bytes).unwrap();
            outputs.push(json!({"path": path, "size": bytes.len(), "sha256": sha256(bytes)}));
        }
        fs::write(
            dir.join("runtime.json"),
            serde_json::to_vec_pretty(&json!({
                "schema": "nosblox-port-runtime/v1", "package": "bo2rust",
                "rev": self.revs[version], "outputs": outputs,
            }))
            .unwrap(),
        )
        .unwrap();
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .arg("--data-dir")
            .arg(self.data())
            .arg("--catalog-dir")
            .arg(self.root.join("catalog"))
            .arg("--steam-root")
            .arg(self.root.join("no-steam"))
            .args(args)
            .env_remove("NOSBLOX_DATA_DIR")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    fn prepare(&self, extra: &[&str]) -> Output {
        let source = self.root.join("repo").to_string_lossy().into_owned();
        let mut args = vec!["prepare", "bo2rust", "--source", source.as_str(), "--json"];
        args.extend_from_slice(extra);
        self.run(&args)
    }
    /// The approval line `prepare` prints for one output.
    fn approval_line(&self, version: usize, index: usize, bytes: &[u8]) -> String {
        format!(
            "NATIVE APPROVAL: {} | {} bytes | sha256 {} | source {}#{}",
            self.outputs[index].rsplit('/').next().unwrap(),
            bytes.len(),
            sha256(bytes),
            self.git_url,
            self.revs[version]
        )
    }
    fn lineage(&self) -> Value {
        serde_json::from_slice(&fs::read(self.data().join("reports/lineage.json")).unwrap())
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
fn ok(output: &Output) -> Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_slice(&output.stdout).unwrap()
}
fn check<'a>(evidence: &'a Value, id: &str) -> &'a str {
    evidence["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == id)
        .unwrap()["outcome"]
        .as_str()
        .unwrap()
}
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.insert(path.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    out
}
fn network_pe() -> Vec<u8> {
    pe_importing(true, "ws2_32.dll", &["connect"])
}
fn plain_pe() -> Vec<u8> {
    pe_importing(true, "kernel32.dll", &["Sleep"])
}
fn spawning_pe() -> Vec<u8> {
    pe_importing(true, "kernel32.dll", &["CreateProcessW"])
}
const FIRST: &str = "  No earlier approved version of this file to compare with.";
const NONE_FOUND: &str =
    "  None of the listed capabilities found in what nosblox read. This is not a safety result.";

#[test]
fn va6_va7_va15_prepare_stores_reports_shows_each_state_and_appends_lineage_once_approved() {
    let fixture = Fixture::new();
    let mach = macho(true, false);
    let (v1_a, v1_b) = (network_pe(), plain_pe());
    fixture.seed(0, [&v1_a, &v1_b, &mach]);

    // Declined: the state sentences come before each approval line on stderr,
    // the reports are already stored, and no lineage is appended.
    let output = fixture.prepare(&["--yes"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let err = stderr(&output);
    let lines: Vec<&str> = err.lines().collect();
    let mut expected = vec![
        "prepare: Runtime already built; outputs match runtime.json, no rebuild".to_owned(),
        "  can: use the network (1)".to_owned(),
        FIRST.to_owned(),
        fixture.approval_line(0, 0, &v1_a),
        NONE_FOUND.to_owned(),
        FIRST.to_owned(),
        fixture.approval_line(0, 1, &v1_b),
        // TV7: a header-only Mach-O is read (full) and lists no imports.
        NONE_FOUND.to_owned(),
        "  notes: lists no imports, which does not show what it can do".to_owned(),
        FIRST.to_owned(),
        fixture.approval_line(0, 2, &mach),
    ];
    assert_eq!(lines[..lines.len() - 1], expected[..], "{err}");
    assert!(
        lines[lines.len() - 1].starts_with("NATIVE_APPROVAL_REQUIRED: "),
        "{err}"
    );
    // Control: no bare `can:` line.
    assert!(lines.iter().all(|line| line.trim() != "can:"));
    assert_eq!(
        fs::read_dir(fixture.data().join("reports"))
            .unwrap()
            .count(),
        3
    );
    assert!(!fixture.data().join("reports/lineage.json").exists());
    assert!(!fixture.data().join("approvals").exists());

    // Approved: the success output gains reports, diffs and evidence.
    let value = ok(&fixture.prepare(&["--approve-native"]));
    assert_eq!(
        value.as_object().unwrap().keys().collect::<Vec<_>>(),
        [
            "active",
            "approved",
            "diffs",
            "evidence",
            "outputs",
            "package",
            "reports",
            "rev",
            "runtimeDir"
        ]
    );
    assert_eq!(value["approved"], true);
    assert_eq!(value["outputs"].as_array().unwrap().len(), 3);
    let reports = value["reports"].as_object().unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(reports[&sha256(&v1_a)]["capabilities"][0]["id"], "network");
    assert_eq!(reports[&sha256(&mach)]["analysis"], "full"); // TV7
    for bytes in [&v1_a, &v1_b, &mach] {
        // Control: a first approval is `no-baseline`, not a list of added capabilities.
        assert_eq!(
            value["diffs"][sha256(bytes)],
            json!({"baseline_sha256": null, "reason": "no-baseline", "added": [], "removed": [],
                   "notes_added": [], "notes_removed": []})
        );
    }
    let evidence = &value["evidence"];
    assert_eq!(evidence["level"], "unverified");
    assert_eq!(check(evidence, "hash-pin"), "matches");
    assert_eq!(check(evidence, "local-approval"), "present");
    assert_eq!(check(evidence, "blocklist"), "not-listed");
    assert_eq!(check(evidence, "capability-report"), "ran"); // TV7: every output read
    assert_eq!(check(evidence, "built-from-pinned-source"), "recorded");
    // One lineage entry per output, keyed by the declared output path.
    let lineage = fixture.lineage();
    let entries = lineage["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 3);
    for (path, bytes) in fixture.outputs.iter().zip([&v1_a, &v1_b, &mach]) {
        let key = format!("bo2rust|{path}");
        assert_eq!(entries[&key].as_array().unwrap().len(), 1);
        assert_eq!(entries[&key][0]["sha256"], sha256(bytes));
    }

    // A second prepare: the same output, no new approval line, and the approval
    // records and the lineage record byte-identical.
    let before = (
        tree(&fixture.data().join("approvals")),
        tree(&fixture.data().join("reports")),
    );
    let output = fixture.prepare(&[]);
    assert_eq!(ok(&output), value);
    assert!(!stderr(&output).contains("NATIVE APPROVAL: "));
    assert_eq!(
        (
            tree(&fixture.data().join("approvals")),
            tree(&fixture.data().join("reports"))
        ),
        before
    );

    // Version 2 is another commit and another runtime folder. Its first output
    // starts programs where version 1 used the network.
    let (v2_a, v2_c) = (spawning_pe(), elf());
    fixture.pin(1);
    fixture.seed(1, [&v2_a, &v1_b, &v2_c]);
    let output = fixture.prepare(&[]);
    let err = stderr(&output);
    assert!(!output.status.success());
    expected = vec![
        "  can: start other programs (1)".to_owned(),
        "  Compared with the version you approved before, this file can now: start other programs."
            .to_owned(),
        fixture.approval_line(1, 0, &v2_a),
        "  nosblox cannot read this kind of file yet (elf). No capability list.".to_owned(),
        "  nosblox could not compare this file with the version you approved before.".to_owned(),
        fixture.approval_line(1, 2, &v2_c),
    ];
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines[1..lines.len() - 1], expected[..], "{err}");
    // A declined approval appended nothing.
    assert_eq!(fixture.lineage(), lineage);
    let value = ok(&fixture.prepare(&["--approve-native"]));
    assert_eq!(
        value["diffs"][sha256(&v2_a)],
        json!({"baseline_sha256": sha256(&v1_a), "reason": null, "added": ["process-start"],
               "removed": ["network"], "notes_added": [], "notes_removed": []})
    );
    // The same bytes in the same slot have no earlier version to compare with.
    assert_eq!(value["diffs"][sha256(&v1_b)]["reason"], "no-baseline");
    // A side that is not analysed is not compared.
    assert_eq!(value["diffs"][sha256(&v2_c)]["reason"], "not-analysed");
    assert_eq!(
        value["diffs"][sha256(&v2_c)]["baseline_sha256"],
        sha256(&mach)
    );
    let lineage = fixture.lineage();
    let first = &lineage["entries"][format!("bo2rust|{}", fixture.outputs[0])];
    assert_eq!(first.as_array().unwrap().len(), 2);
    assert_eq!(first[1]["sha256"], sha256(&v2_a));
    assert_eq!(
        lineage["entries"][format!("bo2rust|{}", fixture.outputs[1])]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // `port-status` shows the same diff, and writes nothing.
    let before = tree(&fixture.data());
    let status = ok(&fixture.run(&["port-status", "bo2rust", "--json"]));
    assert_eq!(tree(&fixture.data()), before);
    assert_eq!(
        status["runtime"]["diffs"][sha256(&v2_a)],
        value["diffs"][sha256(&v2_a)]
    );
    assert_eq!(status["runtime"]["approved"], true);
    // The baseline's stored report was made by another analyser version.
    let baseline = fixture
        .data()
        .join("reports")
        .join(format!("{}.json", sha256(&v1_a)));
    let mut old: Value = serde_json::from_slice(&fs::read(&baseline).unwrap()).unwrap();
    old["analyzer"] = 0.into();
    fs::write(&baseline, serde_json::to_vec(&old).unwrap()).unwrap();
    let status = ok(&fixture.run(&["port-status", "bo2rust", "--json"]));
    assert_eq!(
        status["runtime"]["diffs"][sha256(&v2_a)]["reason"],
        "analyzer-changed"
    );
    // The baseline's stored report is gone: the entry before it is not used.
    fs::remove_file(&baseline).unwrap();
    let status = ok(&fixture.run(&["port-status", "bo2rust", "--json"]));
    let diff = &status["runtime"]["diffs"][sha256(&v2_a)];
    assert_eq!(diff["reason"], "baseline-report-missing");
    assert_eq!(diff["baseline_sha256"], sha256(&v1_a));
    assert_eq!(diff["added"], json!([]));
}

#[test]
fn va14_prepare_approves_the_same_way_when_reports_or_lineage_cannot_be_written() {
    let files = [network_pe(), plain_pe(), spawning_pe()];
    let seeded = || {
        let fixture = Fixture::new();
        fixture.seed(0, [&files[0], &files[1], &files[2]]);
        fixture
    };
    let approvals = |fixture: &Fixture| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(fixture.data().join("approvals"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let mut expected: Vec<String> = files
        .iter()
        .map(|bytes| format!("{}.json", sha256(bytes)))
        .collect();
    expected.sort();

    // A corrupt lineage record.
    let fixture = seeded();
    fs::create_dir_all(fixture.data().join("reports")).unwrap();
    fs::write(fixture.data().join("reports/lineage.json"), b"{ not json").unwrap();
    let output = fixture.prepare(&["--approve-native"]);
    let value = ok(&output);
    assert_eq!(value["approved"], true);
    assert_eq!(approvals(&fixture), expected);
    assert_eq!(
        value["diffs"][sha256(&files[0])]["reason"],
        "lineage-unreadable"
    );
    assert!(stderr(&output).contains("warning: the lineage record could not be read"));
    // The successful append replaced the corrupt file.
    assert_eq!(fixture.lineage()["entries"].as_object().unwrap().len(), 3);

    // A report store that cannot be written: a file where the folder belongs.
    let fixture = seeded();
    fs::write(fixture.data().join("reports"), b"not a folder").unwrap();
    let output = fixture.prepare(&["--approve-native"]);
    let value = ok(&output);
    assert_eq!(value["approved"], true);
    assert_eq!(approvals(&fixture), expected);
    // The reports of this run are still in the output; they were not stored.
    assert_eq!(value["reports"].as_object().unwrap().len(), 3);
    let err = stderr(&output);
    assert!(err.contains("was not stored"), "{err}");
    assert!(
        err.contains("warning: the lineage record was not updated"),
        "{err}"
    );
    assert_eq!(
        fs::read(fixture.data().join("reports")).unwrap(),
        b"not a folder"
    );

    // A held lineage lock: prepare waits, warns and still succeeds.
    let fixture = seeded();
    fs::create_dir_all(fixture.data().join("reports")).unwrap();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(fixture.data().join("reports/lineage.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let output = fixture.prepare(&["--approve-native"]);
    assert_eq!(ok(&output)["approved"], true);
    assert_eq!(approvals(&fixture), expected);
    assert!(
        stderr(&output).contains("LINEAGE_BUSY"),
        "{}",
        stderr(&output)
    );
    assert!(!fixture.data().join("reports/lineage.json").exists());
    drop(lock);

    // A revoked output fails exactly as before and nothing is stored.
    let fixture = seeded();
    fs::write(
        fixture.data().join("blocklist.json"),
        serde_json::to_vec(&json!({"schema_version": 1, "revoked": [
            {"sha256": sha256(&files[1]), "reason": "synthetic revocation"}
        ]}))
        .unwrap(),
    )
    .unwrap();
    let output = fixture.prepare(&["--approve-native"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        stderr(&output).contains("REVOKED_HASH"),
        "{}",
        stderr(&output)
    );
    assert!(!fixture.data().join("reports").exists());
    assert!(!fixture.data().join("approvals").exists());
    // HX16: nor is the source fact.
    assert!(!fixture.runtime(0).join("source-signature.json").exists());
}

/// HX16: `prepare` records whether the pinned commit carries a signature, from
/// the checkout's own objects, beside the build; `inspect` shows it. A present
/// signature is never called checked: no key is pinned.
#[test]
fn va20_prepare_records_the_commit_signature_fact_and_inspect_shows_it() {
    let mut fixture = Fixture::new();
    let files = [network_pe(), plain_pe(), spawning_pe()];
    fixture.seed(0, [&files[0], &files[1], &files[2]]);
    let fact_path = fixture.runtime(0).join("source-signature.json");
    assert!(!fact_path.exists());
    // Declined approval: the fact is still recorded, and nothing is printed for it.
    let output = fixture.prepare(&[]);
    assert!(!output.status.success());
    assert!(!stderr(&output).contains("warning:"), "{}", stderr(&output));
    let fact: Value = serde_json::from_slice(&fs::read(&fact_path).unwrap()).unwrap();
    assert_eq!(
        fact,
        json!({"schema_version": 1, "rev": fixture.revs[0], "commit": "none", "format": null,
               "tag": "not-named", "key": "none-pinned"})
    );
    let value = ok(&fixture.run(&["inspect", "bo2rust", "--json"]));
    assert_eq!(value["source_signature"], fact);
    // The prepare output itself is unchanged.
    let approved = ok(&fixture.prepare(&["--approve-native"]));
    assert!(approved.get("source_signature").is_none());

    // A commit object with a signature header, written by hand (no gpg, no key).
    let tree = git(&fixture.root.join("repo"), &["rev-parse", "HEAD^{tree}"]);
    let object = format!(
        "tree {tree}\nauthor A <a@example.invalid> 1700000000 +0000\n\
         committer A <a@example.invalid> 1700000000 +0000\n\
         gpgsig -----BEGIN SSH SIGNATURE-----\n U1NIU0lH\n -----END SSH SIGNATURE-----\n\nsigned\n"
    );
    let mut child = Command::new("git")
        .arg("-C")
        .arg(fixture.root.join("repo"))
        .args(["hash-object", "-t", "commit", "-w", "--stdin"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(object.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    fixture
        .revs
        .push(String::from_utf8(output.stdout).unwrap().trim().to_owned());
    fixture.pin(2);
    fixture.seed(2, [&files[0], &files[1], &files[2]]);
    let output = fixture.prepare(&["--approve-native"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let fact: Value = serde_json::from_slice(
        &fs::read(fixture.runtime(2).join("source-signature.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(fact["commit"], "present-not-checked");
    assert_eq!(fact["format"], "ssh");
    assert_eq!(fact["key"], "none-pinned");
    let human = String::from_utf8(fixture.run(&["inspect", "bo2rust"]).stdout).unwrap();
    assert!(
        human.ends_with(&format!(
            "SOURCE bo2rust | rev {}\n  The pinned commit carries a signature (SSH). nosblox did not check it: no key is pinned to check it against.\n  The manifest names no tag, so no tag signature was looked for.\n",
            fixture.revs[2]
        )),
        "{human}"
    );
    // A planted fact that claims a check is refused and shown as not recorded.
    let mut planted = fact.clone();
    planted["commit"] = "verified".into();
    fs::write(
        fixture.runtime(2).join("source-signature.json"),
        serde_json::to_vec(&planted).unwrap(),
    )
    .unwrap();
    let output = fixture.run(&["inspect", "bo2rust", "--json"]);
    assert!(stderr(&output).contains("warning: the source signature fact could not be read"));
    assert!(ok(&output)["source_signature"].is_null());
}
