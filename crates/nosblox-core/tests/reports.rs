//! Report store, lineage, diff, evidence and blocklist writer acceptance
//! (verification-and-tips.md section 6: the library part of VA5, VA6, VA8, VA9
//! and VA14, and VA16(a)). Fixtures are synthetic bytes built in the test, in a
//! temporary folder that is removed afterwards.
mod inspect_support;

use inspect_support::*;
use nosblox_core::{
    catalog::{Artifact, Package, PinSize},
    deploy::{self, Change, Plan, PlanRequest, PresentRequirement},
    inspect::{self, Analysis, Capability, Format, Note, Reason, Report},
    ports::runtime::{RuntimeOutput, RuntimeRecord, SCHEMA},
    reports::{
        BlocklistCheck, CHECK_IDS, CapabilityCheck, Collected, DiffReason, EvidenceInput, HashPin,
        Level, Lineage, LocalApproval, MAX_LINEAGE_BYTES, MAX_LINEAGE_ENTRIES, MAX_LINEAGE_KEYS,
        MAX_REPORT_BYTES, Options, PinnedRead, PinnedSource, ReportStore, Slot, SlotKind, Stored,
        UnavailableReason, append_lineage_with, collect_plan, collect_port, collect_stored,
        diff_reports, diffs, evidence, plan_slots, read_lineage, read_pinned,
    },
    trust::{BlocklistChange, TrustStore},
    util::{self, sha256},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

// ---------------------------------------------------------------- helpers

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        // No link in the path: on macOS the temp folder is below a linked `/var`.
        let base = if cfg!(unix) {
            std::env::temp_dir().canonicalize().unwrap()
        } else {
            std::env::temp_dir()
        };
        let root = base.join(format!("nosblox-reports-{name}-{}", util::unique_id()));
        fs::create_dir_all(&root).unwrap();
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

/// Every file below `dir` with its bytes, for "nothing changed" checks.
fn listing(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(format!("{}/", path.display()), Vec::new());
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
fn managed_pe() -> Vec<u8> {
    Pe {
        clr: true,
        ..Pe::with_imports(true, vec![import("ws2_32.dll", &["connect"])])
    }
    .build()
    .bytes
}

fn ids(report: &Report) -> Vec<&'static str> {
    report.capabilities.iter().map(|c| c.id.id()).collect()
}

fn artifact(id: &str, filename: &str, bytes: &[u8]) -> Artifact {
    Artifact {
        id: id.into(),
        filename: filename.into(),
        size: PinSize::Resolved(bytes.len() as u64),
        sha256: sha256(bytes),
        source_url: "https://example.test/archive".into(),
        checked_on: "2026-11-15".into(),
        acquisition: "direct".into(),
        format: "zip".into(),
    }
}

fn cache(data: &Path, bytes: &[u8]) {
    fs::create_dir_all(data.join("cache")).unwrap();
    fs::write(data.join("cache").join(sha256(bytes)), bytes).unwrap();
}

/// A fixture game folder and a plan that writes `changes`, keeps `kept` in place
/// and reads `archive` as the source artifact `skycraft`.
fn fixture_plan(
    temp: &Temp,
    changes: &[Change],
    kept: &[(&str, &[u8])],
    archive: Option<(&str, &[u8])>,
) -> Plan {
    let game = temp.0.join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("SkyrimSE.exe"), b"synthetic executable").unwrap();
    let mut present = Vec::new();
    for (path, bytes) in kept {
        fs::write(game.join(path), bytes).unwrap();
        present.push(PresentRequirement {
            path: (*path).into(),
            sha256: sha256(bytes),
            component: "skse64".into(),
        });
    }
    let mut plan = deploy::plan_with_present(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: false,
        },
        changes,
        &present,
    )
    .unwrap();
    if let Some((filename, bytes)) = archive {
        plan.source_artifacts = vec![artifact("skycraft", filename, bytes)];
    }
    plan
}

fn change(path: &str, bytes: &[u8]) -> Change {
    Change {
        path: path.into(),
        bytes: bytes.to_vec(),
    }
}

fn slot(name: &str, bytes: &[u8]) -> Slot {
    Slot {
        name: name.into(),
        sha256: sha256(bytes),
        kind: SlotKind::Output,
        native: true,
    }
}

fn stored(report: Report) -> Stored {
    Stored::Current(Box::new(report))
}

fn port_package() -> Package {
    Package::from_value(
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap(),
    )
    .unwrap()
}

/// Writes the outputs and a matching record below `<data>/ports/bo2rust/runtime/<rev>`.
fn seed_runtime(data: &Path, package: &Package, bytes: &[&[u8]]) -> (PathBuf, RuntimeRecord) {
    let port = package.port.as_ref().unwrap();
    let dir = data.join("ports/bo2rust/runtime").join(&port.runtime.rev);
    let mut outputs = Vec::new();
    for (index, output) in port.runtime.build.outputs.iter().enumerate() {
        let content = bytes[index % bytes.len()];
        let path = dir.join(&output.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        outputs.push(RuntimeOutput {
            path: output.path.clone(),
            size: content.len() as u64,
            sha256: sha256(content),
        });
    }
    let record = RuntimeRecord {
        schema: SCHEMA.into(),
        package: "bo2rust".into(),
        rev: port.runtime.rev.clone(),
        outputs,
    };
    (dir, record)
}

// ---------------------------------------------------------------- VA5

#[test]
fn va5_read_pinned_returns_only_bytes_with_the_recorded_hash() {
    let temp = Temp::new("pinned");
    let bytes = network_pe();
    fs::write(temp.0.join("a.dll"), &bytes).unwrap();
    let hash = sha256(&bytes);
    assert_eq!(
        read_pinned(&temp.0, "a.dll", &hash, 1 << 20),
        PinnedRead::Bytes(bytes.clone())
    );
    // A second hard link does not matter: cargo hard-links every build output.
    fs::hard_link(temp.0.join("a.dll"), temp.0.join("a-link.dll")).unwrap();
    assert_eq!(
        read_pinned(&temp.0, "a.dll", &hash, 1 << 20),
        PinnedRead::Bytes(bytes.clone())
    );
    // One changed byte: no bytes are returned.
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(temp.0.join("b.dll"), &changed).unwrap();
    assert_eq!(
        read_pinned(&temp.0, "b.dll", &hash, 1 << 20),
        PinnedRead::Mismatch
    );
    assert_eq!(
        read_pinned(&temp.0, "absent.dll", &hash, 1 << 20),
        PinnedRead::Missing
    );
    assert_eq!(
        read_pinned(&temp.0.join("no-root"), "a.dll", &hash, 1 << 20),
        PinnedRead::Missing
    );
    // Control: over the cap nothing is read, whatever the hash.
    assert_eq!(
        read_pinned(&temp.0, "a.dll", &hash, bytes.len() as u64 - 1),
        PinnedRead::TooLarge {
            size: bytes.len() as u64
        }
    );
    assert_eq!(
        read_pinned(&temp.0, "a.dll", &hash, bytes.len() as u64),
        PinnedRead::Bytes(bytes)
    );
    // Controls: a folder at the path, a path that leaves the root.
    fs::create_dir(temp.0.join("dir.dll")).unwrap();
    assert_eq!(
        read_pinned(&temp.0, "dir.dll", &hash, 1 << 20),
        PinnedRead::Unreadable
    );
    assert_eq!(
        read_pinned(&temp.0, "../a.dll", &hash, 1 << 20),
        PinnedRead::Unreadable
    );
}

/// A folder link that needs no extra privilege: a junction on Windows (as
/// `tests/components.rs` makes them), a symbolic link elsewhere. A control
/// whose link cannot be made fails; it never passes without running.
#[track_caller]
fn link_dir(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "Cannot author fixture junction: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("the fixture symbolic link");
}

/// A symbolic link to a file. Windows makes one only with the
/// create-symbolic-link privilege, so the tests that need it are listed as
/// ignored there; when run, they fail if the link cannot be made.
#[track_caller]
fn link_file(link: &Path, target: &Path) {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    made.expect("the fixture symbolic link could not be made, so this control cannot run");
}

fn unlink_dir(link: &Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(unix)]
    fs::remove_file(link).unwrap();
}

/// VA5 control, on every platform: a linked folder in the path gives no bytes.
#[test]
fn va5_control_a_linked_folder_in_the_path_gives_no_bytes() {
    let temp = Temp::new("link-dir");
    let bytes = network_pe();
    let hash = sha256(&bytes);
    fs::create_dir(temp.0.join("actual")).unwrap();
    fs::write(temp.0.join("actual/real.dll"), &bytes).unwrap();
    link_dir(&temp.0.join("alias"), &temp.0.join("actual"));
    // The link resolves for an ordinary read, so only the guard stops it.
    assert_eq!(fs::read(temp.0.join("alias/real.dll")).unwrap(), bytes);
    assert_eq!(
        read_pinned(&temp.0, "alias/real.dll", &hash, 1 << 20),
        PinnedRead::Unreadable
    );
    // A linked root is refused as well.
    assert_eq!(
        read_pinned(&temp.0.join("alias"), "real.dll", &hash, 1 << 20),
        PinnedRead::Unreadable
    );
    // Control: the same file through its real folder.
    assert_eq!(
        read_pinned(&temp.0, "actual/real.dll", &hash, 1 << 20),
        PinnedRead::Bytes(bytes)
    );
    unlink_dir(&temp.0.join("alias"));
}

/// VA5 control: a symbolic link at the path itself gives no bytes. Windows
/// makes a file link only with the create-symbolic-link privilege, so there
/// the test is listed as ignored instead of passing without a link; the
/// junction control above runs everywhere.
#[test]
#[cfg_attr(
    windows,
    ignore = "needs the Windows create-symbolic-link privilege (Developer Mode or an elevated shell)"
)]
fn va5_control_a_link_at_the_path_gives_no_bytes() {
    let temp = Temp::new("link");
    let bytes = network_pe();
    fs::write(temp.0.join("real.dll"), &bytes).unwrap();
    link_file(&temp.0.join("l.dll"), &temp.0.join("real.dll"));
    assert_eq!(fs::read(temp.0.join("l.dll")).unwrap(), bytes);
    assert_eq!(
        read_pinned(&temp.0, "l.dll", &sha256(&bytes), 1 << 20),
        PinnedRead::Unreadable
    );
}

#[test]
fn va5_hard_linked_kept_file_and_port_output_still_give_a_stored_report() {
    let temp = Temp::new("hardlink");
    let data = temp.data();
    let kept = network_pe();
    // A plan needs a write; this one is neither native nor a container.
    let plan = fixture_plan(
        &temp,
        &[change("Data/note.txt", b"note")],
        &[("skse64_loader.exe", &kept)],
        None,
    );
    fs::hard_link(
        plan.game_root.join("skse64_loader.exe"),
        temp.0.join("second-link.exe"),
    )
    .unwrap();
    let collected = collect_plan(
        &data,
        &plan,
        Some(&[change("Data/note.txt", b"note")]),
        &Options::default(),
    );
    assert_eq!(collected.slots.len(), 1);
    assert_eq!(collected.slots[0].kind, SlotKind::Kept);
    assert!(
        collected.unavailable.is_empty(),
        "{:?}",
        collected.unavailable
    );
    let store = ReportStore::new(&data).unwrap();
    // Collecting wrote nothing; the store is created by its first write.
    assert!(!data.exists());
    assert!(collected.store(&store).is_empty());
    let Stored::Current(report) = store.read(&sha256(&kept)) else {
        panic!("no stored report for the kept file");
    };
    assert_eq!(ids(&report), ["network"]);

    let package = port_package();
    let output = spawning_pe();
    let (dir, record) = seed_runtime(&data, &package, &[&output]);
    let first = dir.join(&record.outputs[0].path);
    fs::hard_link(&first, temp.0.join("deps-link.exe")).unwrap();
    let collected = collect_port(&data, &package, Some(&record), &Options::default());
    assert!(
        collected.unavailable.is_empty(),
        "{:?}",
        collected.unavailable
    );
    assert_eq!(collected.hash_pin, HashPin::Matches);
    assert!(collected.store(&store).is_empty());
    let Stored::Current(report) = store.read(&sha256(&output)) else {
        panic!("no stored report for the port output");
    };
    assert_eq!(ids(&report), ["process-start"]);
}

#[test]
fn va5_changed_bytes_give_no_report_and_a_planted_report_is_replaced() {
    let temp = Temp::new("mismatch");
    let data = temp.data();
    let package = port_package();
    let output = network_pe();
    let (dir, record) = seed_runtime(&data, &package, &[&output]);
    let hash = sha256(&output);
    let store = ReportStore::new(&data).unwrap();
    // A planted report for a hash that was never approved: an empty list.
    let mut planted = inspect::analyze("x", &plain_pe());
    planted.sha256 = hash.clone();
    store.write(&planted).unwrap();
    let collected = collect_port(&data, &package, Some(&record), &Options::default());
    assert!(collected.store(&store).is_empty());
    let Stored::Current(report) = store.read(&hash) else {
        panic!("the computed report was not stored");
    };
    assert_eq!(ids(&report), ["network"], "the planted report was kept");

    // One byte of the first output changes after its hash was recorded.
    let before = listing(store.dir());
    let first = dir.join(&record.outputs[0].path);
    let mut changed = output.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&first, &changed).unwrap();
    let collected = collect_port(&data, &package, Some(&record), &Options::default());
    assert_eq!(collected.hash_pin, HashPin::Mismatch);
    assert_eq!(collected.unavailable.len(), 1);
    assert_eq!(collected.unavailable[0].name, record.outputs[0].path);
    assert_eq!(
        collected.unavailable[0].reason,
        UnavailableReason::HashMismatch
    );
    assert_eq!(
        CapabilityCheck::of(&collected),
        CapabilityCheck::NotAvailable
    );
    assert!(collected.store(&store).is_empty());
    // Nothing new below reports: the other outputs share the recorded hash.
    assert_eq!(listing(store.dir()), before);
    assert!(matches!(store.read(&sha256(&changed)), Stored::Missing));
}

#[test]
fn va5_control_a_file_over_the_cap_gives_a_too_large_report_that_is_never_stored() {
    let temp = Temp::new("cap");
    let data = temp.data();
    let package = port_package();
    let output = network_pe();
    let (_, record) = seed_runtime(&data, &package, &[&output]);
    let options = Options {
        file_cap: output.len() as u64 - 1,
        ..Options::default()
    };
    let collected = collect_port(&data, &package, Some(&record), &options);
    let report = &collected.reports[&sha256(&output)];
    assert_eq!(
        (report.analysis, report.reason, report.format, report.size),
        (
            Analysis::None,
            Some(Reason::TooLarge),
            Format::Unknown,
            output.len() as u64
        )
    );
    assert!(report.capabilities.is_empty() && report.members.is_none());
    assert!(collected.unavailable.is_empty());
    assert!(collected.computed.is_empty());
    assert_eq!(
        CapabilityCheck::of(&collected),
        CapabilityCheck::NotAnalysed
    );
    let store = ReportStore::new(&data).unwrap();
    assert!(collected.store(&store).is_empty());
    assert!(!store.dir().exists(), "a too-large report was stored");
    assert_eq!(store.write(report).unwrap_err().code, "REPORT_NOT_STORED");
    assert!(!store.dir().exists());
}

// ---------------------------------------------------------------- report set and plan reads

#[test]
fn the_report_set_is_decided_from_the_plan_alone() {
    let temp = Temp::new("slots");
    let archive = zip(&[("a.dll", &network_pe())]);
    let plan = fixture_plan(
        &temp,
        &[
            change("Data/SKSE/Plugins/SkyCraft.dll", &network_pe()),
            change("Data/SKSE/Plugins/SkyCraft.ini", b"settings"),
            change(
                "Data/SKSE/Plugins/SkyCraft/Minecraft.ZIP",
                &zip(&[("a.txt", b"x")]),
            ),
            change("Data/readme.zip.txt", b"not a container"),
        ],
        &[
            ("skse64_loader.exe", &plain_pe()),
            ("kept.jar", &zip(&[("b.txt", b"y")])),
        ],
        Some(("SkyCraft-1.zip", &archive)),
    );
    let slots = plan_slots(&plan).unwrap();
    let seen: Vec<(&str, SlotKind, bool)> = slots
        .iter()
        .map(|slot| (slot.name.as_str(), slot.kind, slot.native))
        .collect();
    assert_eq!(
        seen,
        [
            ("artifact:skycraft", SlotKind::Archive, true),
            ("Data/SKSE/Plugins/SkyCraft.dll", SlotKind::Written, true),
            ("skse64_loader.exe", SlotKind::Kept, true),
            (
                "Data/SKSE/Plugins/SkyCraft/Minecraft.ZIP",
                SlotKind::Written,
                false
            ),
            ("kept.jar", SlotKind::Kept, false),
        ]
    );
    // An unresolved pin is no slot and no error.
    let mut unresolved = plan.clone();
    unresolved.source_artifacts[0].sha256 = "UNRESOLVED".into();
    unresolved.source_artifacts[0].size = PinSize::Marker("UNRESOLVED".into());
    assert!(
        plan_slots(&unresolved)
            .unwrap()
            .iter()
            .all(|slot| slot.kind != SlotKind::Archive)
    );
}

#[test]
fn plan_reports_come_from_the_cached_archive_and_its_members_by_hash() {
    let temp = Temp::new("plan");
    let data = temp.data();
    let dll = network_pe();
    let inner = zip(&[(
        "lib/Tool.class",
        &class_referencing(&["java/lang/ProcessBuilder"]),
    )]);
    let archive = zip(&[
        ("SKSE/Plugins/SkyCraft.dll", &dll),
        ("SKSE/Plugins/SkyCraft/Minecraft.zip", &inner),
    ]);
    let changes = [
        change("Data/SKSE/Plugins/SkyCraft.dll", &dll),
        change("Data/SKSE/Plugins/SkyCraft/Minecraft.zip", &inner),
    ];
    let plan = fixture_plan(&temp, &changes, &[], Some(("SkyCraft-1.zip", &archive)));

    // Not cached: no report, and no folder is created by looking.
    let collected = collect_plan(&data, &plan, None, &Options::default());
    assert!(collected.reports.is_empty());
    assert_eq!(collected.hash_pin, HashPin::NotChecked);
    assert_eq!(collected.unavailable.len(), 3);
    assert!(
        collected
            .unavailable
            .iter()
            .all(|entry| entry.reason == UnavailableReason::ArchiveNotCached)
    );
    assert_eq!(collected.unavailable[0].name, "artifact:skycraft");
    assert_eq!(
        CapabilityCheck::of(&collected),
        CapabilityCheck::NotAvailable
    );
    assert!(!data.exists());

    cache(&data, &archive);
    let before = listing(&data);
    let collected = collect_plan(&data, &plan, None, &Options::default());
    assert!(
        collected.unavailable.is_empty(),
        "{:?}",
        collected.unavailable
    );
    assert_eq!(collected.hash_pin, HashPin::Matches);
    assert_eq!(collected.reports.len(), 3);
    assert_eq!(ids(&collected.reports[&sha256(&dll)]), ["network"]);
    assert_eq!(ids(&collected.reports[&sha256(&inner)]), ["process-start"]);
    // The archive's one flat report covers every member, nested ones included.
    assert_eq!(
        ids(&collected.reports[&sha256(&archive)]),
        ["network", "process-start"]
    );
    assert_eq!(CapabilityCheck::of(&collected), CapabilityCheck::Ran);
    assert_eq!(
        listing(&data),
        before,
        "collecting wrote to the data folder"
    );
    // The member bytes `install` holds give the same reports.
    let held = collect_plan(&data, &plan, Some(&changes), &Options::default());
    assert_eq!(held.reports, collected.reports);

    // A planned hash that no member of the cached archive has.
    let mut wrong = plan.clone();
    wrong.writes[0].post_sha256 = sha256(b"other bytes");
    let collected = collect_plan(&data, &wrong, None, &Options::default());
    assert_eq!(collected.hash_pin, HashPin::Mismatch);
    assert_eq!(collected.unavailable.len(), 1);
    assert_eq!(
        collected.unavailable[0].reason,
        UnavailableReason::HashMismatch
    );

    // A cache entry whose bytes are not its name: nothing is analysed from it.
    fs::write(data.join("cache").join(sha256(&archive)), b"other bytes").unwrap();
    let collected = collect_plan(&data, &plan, None, &Options::default());
    assert_eq!(collected.hash_pin, HashPin::Mismatch);
    assert!(collected.reports.is_empty());
}

#[test]
fn a_stored_report_stands_in_only_for_a_hash_with_a_lineage_entry() {
    let temp = Temp::new("planted");
    let data = temp.data();
    let dll = network_pe();
    let archive = zip(&[("a.dll", &dll)]);
    let plan = fixture_plan(
        &temp,
        &[change("Data/a.dll", &dll)],
        &[],
        Some(("SkyCraft-1.zip", &archive)),
    );
    let store = ReportStore::new(&data).unwrap();
    // Planted reports for an archive that is not cached and was never approved.
    for bytes in [&archive, &dll] {
        let mut planted = inspect::analyze("x", &plain_pe());
        planted.sha256 = sha256(bytes);
        store.write(&planted).unwrap();
    }
    let mut collected = collect_plan(&data, &plan, None, &Options::default());
    collected.fill_from_store("skycraft", &Lineage::default(), &store);
    assert!(collected.reports.is_empty(), "a planted report was shown");
    assert_eq!(collected.unavailable.len(), 2);

    // Once the hash has a lineage entry in its slot, its stored report is used.
    append_lineage_with(&data, "skycraft", &collected.slots[..1], Duration::ZERO, 1).unwrap();
    let lineage = read_lineage(&data).unwrap();
    collected.fill_from_store("skycraft", &lineage, &store);
    assert_eq!(
        collected.reports.keys().collect::<Vec<_>>(),
        [&sha256(&archive)]
    );
    assert!(
        collected.computed.is_empty(),
        "a stored report is never rewritten"
    );
    assert_eq!(collected.unavailable.len(), 1);
    assert_eq!(collected.unavailable[0].name, "Data/a.dll");

    // `status` holds no bytes: stored reports of approved slots only.
    let slots = plan_slots(&plan).unwrap();
    let status = collect_stored(slots.clone(), "skycraft", Some(&lineage), &store);
    assert_eq!(status.reports.len(), 1);
    assert_eq!(CapabilityCheck::of(&status), CapabilityCheck::NotAvailable);
    let unreadable = collect_stored(slots, "skycraft", None, &store);
    assert!(unreadable.reports.is_empty());
}

// ---------------------------------------------------------------- VA14: store

#[test]
fn va14_the_store_keeps_only_reports_it_can_trust_to_be_its_own() {
    let temp = Temp::new("store");
    let data = temp.data();
    let store = ReportStore::new(&data).unwrap();
    assert!(!data.exists(), "the constructor created a folder");
    let bytes = network_pe();
    let hash = sha256(&bytes);
    assert_eq!(store.read(&hash), Stored::Missing);
    assert!(!data.exists(), "reading created a folder");
    let report = inspect::analyze("a.dll", &bytes);
    store.write(&report).unwrap();
    let path = store.dir().join(format!("{hash}.json"));
    // Compact JSON, byte for byte what serde writes.
    assert_eq!(
        fs::read(&path).unwrap(),
        serde_json::to_vec(&report).unwrap()
    );
    assert_eq!(store.read(&hash), stored(report.clone()));

    // Another analyser version: readable, never shown.
    let mut value = serde_json::to_value(&report).unwrap();
    value["analyzer"] = (inspect::ANALYZER + 1).into();
    value["capabilities"][0]["id"] = "a-capability-of-a-later-version".into();
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(store.read(&hash), Stored::AnalyzerChanged);
    // An unknown schema, a report that names another file, an unknown member
    // and a corrupt file are all treated as missing.
    let mut value = serde_json::to_value(&report).unwrap();
    value["schema_version"] = 2.into();
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    let mut other = report.clone();
    other.sha256 = sha256(b"another file");
    fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    let mut value = serde_json::to_value(&report).unwrap();
    value["verdict"] = "added by hand".into();
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    fs::write(&path, b"{ not json").unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    // The next write replaces the corrupt file.
    store.write(&report).unwrap();
    assert_eq!(store.read(&hash), stored(report.clone()));

    // A hand-built report over 1 MiB is not stored and the old file stays.
    let mut huge = report.clone();
    huge.capabilities[0].evidence = vec!["x".repeat(300); 4000];
    assert_eq!(store.write(&huge).unwrap_err().code, "REPORT_TOO_LARGE");
    assert_eq!(store.read(&hash), stored(report));
    // A name that is not a hash never becomes a path.
    assert!(matches!(store.read("../lineage"), Stored::Unreadable(_)));
    assert!(ReportStore::new(Path::new("relative")).is_err());
}

/// Review finding reports-cli-2: with `<data>/reports` a link to a real report
/// folder, nothing is read through it and nothing is written through it.
#[test]
fn va14_control_a_linked_reports_folder_is_never_read_or_written_through() {
    let temp = Temp::new("link-store");
    let data = temp.data();
    let other = temp.0.join("other");
    fs::create_dir_all(&data).unwrap();
    let bytes = network_pe();
    let hash = sha256(&bytes);
    let report = inspect::analyze("a.dll", &bytes);
    // A real store with a report and a lineage record, and its controls.
    ReportStore::new(&other).unwrap().write(&report).unwrap();
    let first = [slot("release/a.exe", b"v1")];
    append_lineage_with(&other, "pkg", &first, Duration::ZERO, 1).unwrap();
    assert_eq!(
        ReportStore::new(&other).unwrap().read(&hash),
        stored(report.clone())
    );
    assert_eq!(read_lineage(&other).unwrap().entries.len(), 1);

    link_dir(&data.join("reports"), &other.join("reports"));
    // The link resolves for an ordinary read, so only the guards stop it.
    assert!(data.join("reports").join(format!("{hash}.json")).is_file());
    let before = listing(&other);
    let store = ReportStore::new(&data).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    assert_eq!(store.write(&report).unwrap_err().code, "PATH_ESCAPE");
    let second = inspect::analyze("b.dll", &spawning_pe());
    assert_eq!(store.write(&second).unwrap_err().code, "PATH_ESCAPE");
    assert_eq!(read_lineage(&data).unwrap_err().code, "PATH_ESCAPE");
    let next = [slot("release/a.exe", b"v2"), slot("release/b.exe", b"v1")];
    assert_eq!(
        append_lineage_with(&data, "pkg", &next, Duration::ZERO, 2)
            .unwrap_err()
            .code,
        "PATH_ESCAPE"
    );
    assert_eq!(
        listing(&other),
        before,
        "something was written through the link"
    );
    unlink_dir(&data.join("reports"));
    // The same when the link is further up: the data folder itself.
    let alias = temp.0.join("alias-data");
    link_dir(&alias, &other);
    assert!(alias.join("reports").join(format!("{hash}.json")).is_file());
    let through = ReportStore::new(&alias).unwrap();
    assert!(matches!(through.read(&hash), Stored::Unreadable(_)));
    assert_eq!(through.write(&second).unwrap_err().code, "PATH_ESCAPE");
    assert_eq!(read_lineage(&alias).unwrap_err().code, "PATH_ESCAPE");
    assert_eq!(
        append_lineage_with(&alias, "pkg", &next, Duration::ZERO, 2)
            .unwrap_err()
            .code,
        "PATH_ESCAPE"
    );
    assert_eq!(
        listing(&other),
        before,
        "something was written through the link"
    );
    unlink_dir(&alias);
    // Control: without the link the same calls work.
    store.write(&report).unwrap();
    assert_eq!(store.read(&hash), stored(report));
    assert_eq!(
        append_lineage_with(&data, "pkg", &next, Duration::ZERO, 2)
            .unwrap()
            .added,
        2
    );
    assert_eq!(listing(&other), before);
}

/// The file-level link guards: a report, a lock file and a lineage record
/// that are links to real ones.
#[test]
#[cfg_attr(
    windows,
    ignore = "needs the Windows create-symbolic-link privilege (Developer Mode or an elevated shell)"
)]
fn va14_control_a_linked_report_lineage_or_lock_file_is_refused() {
    let temp = Temp::new("link-files");
    let data = temp.data();
    let other = temp.0.join("other");
    let bytes = network_pe();
    let hash = sha256(&bytes);
    let report = inspect::analyze("a.dll", &bytes);
    ReportStore::new(&other).unwrap().write(&report).unwrap();
    let first = [slot("release/a.exe", b"v1")];
    append_lineage_with(&other, "pkg", &first, Duration::ZERO, 1).unwrap();
    fs::create_dir_all(data.join("reports")).unwrap();
    let link = |name: &str| {
        link_file(
            &data.join("reports").join(name),
            &other.join("reports").join(name),
        );
    };
    // A report file that is a link to a real report.
    let name = format!("{hash}.json");
    link(&name);
    assert!(data.join("reports").join(&name).is_file());
    let store = ReportStore::new(&data).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));
    // A lock file that is a link: the append stops before it takes the lock.
    fs::write(other.join("reports/lineage.lock"), b"").unwrap();
    link("lineage.lock");
    let next = [slot("release/a.exe", b"v2")];
    assert_eq!(
        append_lineage_with(&data, "pkg", &next, Duration::ZERO, 2)
            .unwrap_err()
            .code,
        "PATH_ESCAPE"
    );
    fs::remove_file(data.join("reports/lineage.lock")).unwrap();
    // A lineage record that is a link to a real record.
    link("lineage.json");
    assert_eq!(read_lineage(&data).unwrap_err().code, "PATH_ESCAPE");
    assert_eq!(read_lineage(&other).unwrap().entries.len(), 1);
}

/// Review finding reports-cli-2: a report or lineage file on disk is read up
/// to 1 MiB and not one byte further.
#[test]
fn va14_a_stored_file_of_exactly_one_mebibyte_is_read_and_one_byte_more_is_not() {
    let temp = Temp::new("store-bound");
    let data = temp.data();
    let store = ReportStore::new(&data).unwrap();
    let bytes = network_pe();
    let hash = sha256(&bytes);
    let report = inspect::analyze("a.dll", &bytes);
    store.write(&report).unwrap();
    let path = store.dir().join(format!("{hash}.json"));
    // JSON allows spaces after the value, so padding changes only the size.
    let padded = |json: Vec<u8>, size: usize| {
        let mut bytes = json;
        assert!(bytes.len() < size);
        bytes.resize(size, b' ');
        bytes
    };
    let json = serde_json::to_vec(&report).unwrap();
    fs::write(&path, padded(json.clone(), MAX_REPORT_BYTES)).unwrap();
    assert_eq!(store.read(&hash), stored(report));
    fs::write(&path, padded(json, MAX_REPORT_BYTES + 1)).unwrap();
    assert!(matches!(store.read(&hash), Stored::Unreadable(_)));

    let slots = [slot("release/a.exe", b"v1")];
    append_lineage_with(&data, "pkg", &slots, Duration::ZERO, 1).unwrap();
    let path = data.join("reports/lineage.json");
    let json = fs::read(&path).unwrap();
    fs::write(&path, padded(json.clone(), MAX_LINEAGE_BYTES)).unwrap();
    assert!(
        read_lineage(&data)
            .unwrap()
            .has("pkg|release/a.exe", &sha256(b"v1"))
    );
    fs::write(&path, padded(json, MAX_LINEAGE_BYTES + 1)).unwrap();
    assert_eq!(read_lineage(&data).unwrap_err().code, "LINEAGE_UNREADABLE");
}

// ---------------------------------------------------------------- VA14: lineage

#[test]
fn va14_lineage_keeps_eight_entries_per_key_and_skips_what_is_already_newest() {
    let temp = Temp::new("lineage");
    let data = temp.data();
    assert_eq!(read_lineage(&data).unwrap(), Lineage::default());
    assert!(!data.exists(), "reading created a folder");
    // Nothing to append: no folder and no lock file.
    assert_eq!(
        append_lineage_with(&data, "bo2rust", &[], Duration::ZERO, 1)
            .unwrap()
            .added,
        0
    );
    assert!(!data.exists());

    let key = Lineage::key("bo2rust", "release/t6-session.exe");
    for version in 0..9u8 {
        let slots = [slot("release/t6-session.exe", &[version])];
        let done = append_lineage_with(&data, "bo2rust", &slots, Duration::ZERO, 100).unwrap();
        assert_eq!(done.added, 1);
        // The same hash again adds nothing and leaves the file byte-identical.
        let before = listing(&data);
        let again = append_lineage_with(&data, "bo2rust", &slots, Duration::ZERO, 200).unwrap();
        assert_eq!(again.added, 0);
        assert_eq!(listing(&data), before);
    }
    let lineage = read_lineage(&data).unwrap();
    let entries = &lineage.entries[&key];
    assert_eq!(entries.len(), MAX_LINEAGE_ENTRIES);
    // The ninth approval dropped the oldest; the newest is last.
    assert!(!lineage.has(&key, &sha256(&[0])));
    assert_eq!(entries[0].sha256, sha256(&[1]));
    assert_eq!(entries[7].sha256, sha256(&[8]));
    assert_eq!(entries[7].approved_at, "unix:100");
    // The baseline is the newest entry whose hash differs.
    assert_eq!(
        lineage.baseline(&key, &sha256(&[8])),
        Some(sha256(&[7]).as_str())
    );
    assert_eq!(
        lineage.baseline(&key, &sha256(&[42])),
        Some(sha256(&[8]).as_str())
    );
    assert_eq!(lineage.baseline("bo2rust|other", &sha256(&[8])), None);
    // An older version approved again becomes the newest entry.
    let back = [slot("release/t6-session.exe", &[3])];
    append_lineage_with(&data, "bo2rust", &back, Duration::ZERO, 300).unwrap();
    let lineage = read_lineage(&data).unwrap();
    assert_eq!(
        lineage.baseline(&key, &sha256(&[3])),
        Some(sha256(&[8]).as_str())
    );
}

#[test]
fn va14_at_4096_keys_or_one_mebibyte_a_new_key_is_skipped_and_reported() {
    let temp = Temp::new("lineage-bounds");
    let data = temp.data();
    let entry = |n: usize| serde_json::json!([{"sha256": sha256(&n.to_le_bytes()), "approved_at": "unix:1"}]);
    let full: serde_json::Map<String, serde_json::Value> = (0..MAX_LINEAGE_KEYS)
        .map(|n| (format!("pkg|file-{n}"), entry(n)))
        .collect();
    fs::create_dir_all(data.join("reports")).unwrap();
    let path = data.join("reports/lineage.json");
    fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({"schema_version": 1, "entries": full})).unwrap(),
    )
    .unwrap();
    assert!(fs::metadata(&path).unwrap().len() < MAX_LINEAGE_BYTES as u64);
    let slots = [slot("a-new-file", b"new"), slot("file-7", b"version 2")];
    let done = append_lineage_with(&data, "pkg", &slots, Duration::ZERO, 2).unwrap();
    // The 4,097th key is left out; an existing key still gets its entry.
    assert_eq!(done.skipped, ["pkg|a-new-file"]);
    assert_eq!(done.added, 1);
    let lineage = read_lineage(&data).unwrap();
    assert_eq!(lineage.entries.len(), MAX_LINEAGE_KEYS);
    assert_eq!(lineage.entries["pkg|file-7"].len(), 2);

    // Close to 1 MiB with few keys: the append that would pass it is skipped.
    let long = |n: usize| format!("pkg|{}-{n}", "p".repeat(3900));
    let near: serde_json::Map<String, serde_json::Value> =
        (0..261).map(|n| (long(n), entry(n))).collect();
    fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({"schema_version": 1, "entries": near})).unwrap(),
    )
    .unwrap();
    let size = fs::metadata(&path).unwrap().len() as usize;
    assert!(
        size < MAX_LINEAGE_BYTES && size + 4200 > MAX_LINEAGE_BYTES,
        "{size}"
    );
    let before = fs::read(&path).unwrap();
    let wide = [slot(&format!("{}-new", "q".repeat(3900)), b"new")];
    let done = append_lineage_with(&data, "pkg", &wide, Duration::ZERO, 2).unwrap();
    assert_eq!((done.added, done.skipped.len()), (0, 1));
    assert_eq!(fs::read(&path).unwrap(), before);
}

/// Review finding reports-cli-3: the writer never publishes a key the reader
/// refuses. One did make the whole record unreadable, and the next append
/// then started from an empty record.
#[test]
fn va14_a_key_the_reader_would_refuse_is_left_out_and_the_record_still_loads() {
    let temp = Temp::new("lineage-key");
    let data = temp.data();
    // `pkg|` and the name: 4,096 bytes is the longest key the reader takes.
    let fits = "p".repeat(4096 - 4);
    let long = "q".repeat(4096 - 3);
    let slots = [
        slot("release/a.exe", b"v1"),
        slot(&long, b"long"),
        slot("line\nbreak", b"control"),
    ];
    let done = append_lineage_with(&data, "pkg", &slots, Duration::ZERO, 1).unwrap();
    assert_eq!(done.added, 1);
    assert_eq!(
        done.refused,
        [
            format!("pkg|{long}"),
            "pkg|line
break"
                .to_owned()
        ]
    );
    assert!(done.skipped.is_empty());
    let lineage = read_lineage(&data).unwrap();
    assert_eq!(
        lineage.entries.keys().collect::<Vec<_>>(),
        ["pkg|release/a.exe"]
    );
    // The entries of other packages survive the next append.
    let done = append_lineage_with(&data, "other", &slots, Duration::ZERO, 2).unwrap();
    assert_eq!((done.added, done.refused.len()), (1, 2));
    assert_eq!(read_lineage(&data).unwrap().entries.len(), 2);
    // Nothing but refused keys: reported, and no folder or lock file is made.
    let empty = Temp::new("lineage-key-only");
    let only = [slot(&long, b"long")];
    let done = append_lineage_with(&empty.data(), "pkg", &only, Duration::ZERO, 3).unwrap();
    assert_eq!((done.added, done.refused.len()), (0, 1));
    assert!(!empty.data().exists());
    // Control: a key of exactly 4,096 bytes is written and read back.
    let done =
        append_lineage_with(&data, "pkg", &[slot(&fits, b"fits")], Duration::ZERO, 3).unwrap();
    assert_eq!((done.added, done.refused.len()), (1, 0));
    let lineage = read_lineage(&data).unwrap();
    assert!(lineage.has(&format!("pkg|{fits}"), &sha256(b"fits")));
    assert_eq!(lineage.entries.len(), 3);
}

#[test]
fn va14_a_corrupt_unwritable_or_locked_lineage_is_an_error_for_the_caller_to_warn_about() {
    let temp = Temp::new("lineage-bad");
    let data = temp.data();
    fs::create_dir_all(data.join("reports")).unwrap();
    let path = data.join("reports/lineage.json");
    let slots = [slot("release/a.exe", b"v1")];
    for bad in [
        &b"{ not json"[..],
        br#"{"schema_version":2,"entries":{}}"#,
        br#"{"schema_version":1,"entries":{},"extra":1}"#,
        br#"{"schema_version":1,"entries":{"pkg|a":[{"sha256":"zz","approved_at":"unix:1"}]}}"#,
        br#"{"schema_version":1,"entries":{"pkg|a":[]}}"#,
    ] {
        fs::write(&path, bad).unwrap();
        assert_eq!(read_lineage(&data).unwrap_err().code, "LINEAGE_UNREADABLE");
        // Treated as missing: the next successful append replaces it.
        let done = append_lineage_with(&data, "pkg", &slots, Duration::ZERO, 5).unwrap();
        assert!(done.replaced_unreadable);
        assert_eq!(done.added, 1);
        assert!(
            read_lineage(&data)
                .unwrap()
                .has("pkg|release/a.exe", &sha256(b"v1"))
        );
    }
    // A held lock: the append gives up after its wait and writes nothing.
    let before = fs::read(&path).unwrap();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(data.join("reports/lineage.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let next = [slot("release/a.exe", b"v2")];
    let error =
        append_lineage_with(&data, "pkg", &next, Duration::from_millis(100), 6).unwrap_err();
    assert_eq!(error.code, "LINEAGE_BUSY");
    assert_eq!(fs::read(&path).unwrap(), before);
    drop(lock);
    // Unwritable: a folder where the file belongs.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(read_lineage(&data).unwrap_err().code, "LINEAGE_UNREADABLE");
    assert!(append_lineage_with(&data, "pkg", &next, Duration::ZERO, 7).is_err());
    assert!(path.is_dir());
}

// ---------------------------------------------------------------- VA6: diff

#[test]
fn va6_each_diff_reason_has_its_case_and_added_survives_a_partial_report() {
    let v1 = inspect::analyze("v1", &network_pe());
    let v2 = inspect::analyze(
        "v2",
        &Pe::with_imports(
            true,
            vec![import("kernel32.dll", &["CreateProcessW", "LoadLibraryW"])],
        )
        .build()
        .bytes,
    );
    let base = sha256(b"baseline");
    let diff = diff_reports(&v2, &base, &stored(v1.clone()));
    assert_eq!(diff.reason, None);
    assert_eq!(diff.baseline_sha256.as_deref(), Some(base.as_str()));
    assert_eq!(diff.added, [Capability::ProcessStart]);
    assert_eq!(diff.removed, [Capability::Network]);
    assert_eq!(diff.notes_added, [Note::LoadsLibrariesAtRuntime]);
    assert!(diff.notes_removed.is_empty());
    // Control: the same report on both sides adds and removes nothing.
    let same = diff_reports(&v1, &base, &stored(v1.clone()));
    assert_eq!(same.reason, None);
    assert!(same.added.is_empty() && same.removed.is_empty() && same.notes_added.is_empty());

    // A partial new version against a full baseline: `added` stays.
    let partial = inspect::analyze("partial", &managed_pe());
    assert_eq!(partial.analysis, Analysis::Partial);
    let plain = inspect::analyze("plain", &plain_pe());
    let diff = diff_reports(&partial, &base, &stored(plain.clone()));
    assert_eq!(diff.reason, Some(DiffReason::NotFullyAnalysed));
    assert_eq!(diff.added, [Capability::Network]);
    assert_eq!(diff.notes_added, [Note::ManagedCodeNotAnalysed]);
    let diff = diff_reports(&plain, &base, &stored(partial));
    assert_eq!(diff.reason, Some(DiffReason::NotFullyAnalysed));
    assert!(diff.removed.is_empty() && diff.notes_removed.is_empty());

    // A side that was not analysed, on either side.
    let none = inspect::analyze("macho", &elf());
    assert_eq!(none.analysis, Analysis::None);
    for (current, baseline) in [(&none, &v1), (&v1, &none)] {
        let diff = diff_reports(current, &base, &stored(baseline.clone()));
        assert_eq!(diff.reason, Some(DiffReason::NotAnalysed));
        assert!(diff.added.is_empty() && diff.notes_added.is_empty());
    }
    assert_eq!(
        diff_reports(&v2, &base, &Stored::AnalyzerChanged).reason,
        Some(DiffReason::AnalyzerChanged)
    );
    for missing in [Stored::Missing, Stored::Unreadable("corrupt".into())] {
        let diff = diff_reports(&v2, &base, &missing);
        assert_eq!(diff.reason, Some(DiffReason::BaselineReportMissing));
        assert_eq!(diff.baseline_sha256.as_deref(), Some(base.as_str()));
    }
    // The reasons are tested in order: a missing baseline wins over `none`.
    assert_eq!(
        diff_reports(&none, &base, &Stored::Missing).reason,
        Some(DiffReason::BaselineReportMissing)
    );
    assert_eq!(
        serde_json::to_value(diff_reports(&v2, &base, &stored(v1))).unwrap(),
        serde_json::json!({
            "baseline_sha256": base, "reason": null,
            "added": ["process-start"], "removed": ["network"],
            "notes_added": ["loads-libraries-at-runtime"], "notes_removed": []
        })
    );
}

fn collected_for(slots: Vec<Slot>, files: &[&[u8]]) -> Collected {
    Collected {
        memo: Default::default(),
        approval_incomplete: false,
        slots,
        reports: files
            .iter()
            .map(|bytes| (sha256(bytes), inspect::analyze("x", bytes)))
            .collect(),
        computed: Default::default(),
        unavailable: Vec::new(),
        signatures: Default::default(),
        hash_pin: HashPin::Matches,
        warnings: Vec::new(),
    }
}

#[test]
fn va6_the_baseline_is_the_last_other_hash_in_the_same_slot_and_never_an_older_one() {
    let temp = Temp::new("diffs");
    let data = temp.data();
    let store = ReportStore::new(&data).unwrap();
    let (v1, v2, v3) = (plain_pe(), network_pe(), spawning_pe());
    let name = "release/t6-session.exe";

    // Control: a first approval is `no-baseline`, not a list of added capabilities.
    let first = collected_for(vec![slot(name, &v2)], &[&v2]);
    let lineage = read_lineage(&data).unwrap();
    let diff = &diffs("bo2rust", &first, Some(&lineage), &store)[&sha256(&v2)];
    assert_eq!(
        (diff.reason, &diff.baseline_sha256),
        (Some(DiffReason::NoBaseline), &None)
    );
    assert!(diff.added.is_empty());
    // A report with `analysis: none` and no earlier entry is also `no-baseline`.
    let mach = elf();
    let none = collected_for(vec![slot(name, &mach)], &[&mach]);
    assert_eq!(
        diffs("bo2rust", &none, Some(&lineage), &store)[&sha256(&mach)].reason,
        Some(DiffReason::NoBaseline)
    );
    // An unreadable lineage record.
    let diff = &diffs("bo2rust", &first, None, &store)[&sha256(&v2)];
    assert_eq!(
        (diff.reason, &diff.baseline_sha256),
        (Some(DiffReason::LineageUnreadable), &None)
    );

    // v1 then v2 were approved and their reports stored; v3 is new.
    for bytes in [&v1, &v2] {
        store.write(&inspect::analyze("x", bytes)).unwrap();
        append_lineage_with(&data, "bo2rust", &[slot(name, bytes)], Duration::ZERO, 1).unwrap();
    }
    let lineage = read_lineage(&data).unwrap();
    let third = collected_for(
        vec![slot(name, &v3), slot("release/new-output.exe", &v3)],
        &[&v3],
    );
    let diff = &diffs("bo2rust", &third, Some(&lineage), &store)[&sha256(&v3)];
    assert_eq!(diff.reason, None);
    assert_eq!(diff.baseline_sha256.as_deref(), Some(sha256(&v2).as_str()));
    assert_eq!(
        (&diff.added[..], &diff.removed[..]),
        (&[Capability::ProcessStart][..], &[Capability::Network][..])
    );
    // Showing the approved v2 again compares it with v1, the version before it.
    let second = collected_for(vec![slot(name, &v2)], &[&v2]);
    let diff = &diffs("bo2rust", &second, Some(&lineage), &store)[&sha256(&v2)];
    assert_eq!(diff.baseline_sha256.as_deref(), Some(sha256(&v1).as_str()));
    assert_eq!(diff.added, [Capability::Network]);
    // A new output path has no earlier entry, whatever other slots hold.
    let new_path = collected_for(vec![slot("release/new-output.exe", &v3)], &[&v3]);
    assert_eq!(
        diffs("bo2rust", &new_path, Some(&lineage), &store)[&sha256(&v3)].reason,
        Some(DiffReason::NoBaseline)
    );
    // A hash with no report has no diff entry.
    let unknown = collected_for(vec![slot(name, &v3)], &[]);
    assert!(diffs("bo2rust", &unknown, Some(&lineage), &store).is_empty());

    // The baseline's stored report is deleted: the entry before it is not used.
    fs::remove_file(store.dir().join(format!("{}.json", sha256(&v2)))).unwrap();
    let diff = &diffs("bo2rust", &third, Some(&lineage), &store)[&sha256(&v3)];
    assert_eq!(diff.reason, Some(DiffReason::BaselineReportMissing));
    assert_eq!(diff.baseline_sha256.as_deref(), Some(sha256(&v2).as_str()));
    assert!(diff.added.is_empty());
    // The baseline's report was made by another analyser version.
    let mut old = serde_json::to_value(inspect::analyze("x", &v2)).unwrap();
    old["analyzer"] = 0.into();
    fs::write(
        store.dir().join(format!("{}.json", sha256(&v2))),
        serde_json::to_vec(&old).unwrap(),
    )
    .unwrap();
    assert_eq!(
        diffs("bo2rust", &third, Some(&lineage), &store)[&sha256(&v3)].reason,
        Some(DiffReason::AnalyzerChanged)
    );
}

// ---------------------------------------------------------------- VA8: evidence

#[test]
fn va8_no_combination_of_checks_reaches_a_level_above_unverified() {
    let mut seen = 0;
    for hash_pin in HashPin::ALL {
        for local_approval in LocalApproval::ALL {
            for blocklist in BlocklistCheck::ALL {
                for capability_report in CapabilityCheck::ALL {
                    for built_from_pinned_source in PinnedSource::ALL {
                        let result = evidence(&EvidenceInput {
                            hash_pin,
                            local_approval,
                            blocklist,
                            capability_report,
                            built_from_pinned_source,
                            curator_recorded: true,
                            rebuild_recorded: true,
                        });
                        seen += 1;
                        // `blocked` only for a listed hash; everything else is `unverified`.
                        let expected = if blocklist == BlocklistCheck::Listed {
                            Level::Blocked
                        } else {
                            Level::Unverified
                        };
                        assert_eq!(result.level, expected);
                        let ids: Vec<&str> = result.checks.iter().map(|check| check.id).collect();
                        assert_eq!(ids, CHECK_IDS);
                        let text = serde_json::to_string(&result).unwrap();
                        for level in ["scanned", "source-matched", "reviewed"] {
                            assert!(!text.contains(level), "{text}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen, 3 * 3 * 3 * 4 * 2);
    // Every check at its best value is still `unverified`.
    let best = evidence(&EvidenceInput {
        hash_pin: HashPin::Matches,
        local_approval: LocalApproval::Present,
        blocklist: BlocklistCheck::NotListed,
        capability_report: CapabilityCheck::Ran,
        built_from_pinned_source: PinnedSource::Recorded,
        curator_recorded: false,
        rebuild_recorded: false,
    });
    assert_eq!(
        serde_json::to_value(&best).unwrap(),
        serde_json::json!({"level": "unverified", "checks": [
            {"id": "hash-pin", "outcome": "matches"},
            {"id": "local-approval", "outcome": "present"},
            {"id": "blocklist", "outcome": "not-listed"},
            {"id": "capability-report", "outcome": "ran"},
            {"id": "built-from-pinned-source", "outcome": "recorded"},
            {"id": "antivirus", "outcome": "not-run"},
            {"id": "dependency-scan", "outcome": "not-run"},
            {"id": "reproducible-build", "outcome": "not-run"},
            {"id": "curator-attestation", "outcome": "none"}
        ]})
    );
    // Worst first, so the package value is the smallest.
    assert!(HashPin::Mismatch < HashPin::NotChecked && HashPin::NotChecked < HashPin::Matches);
    assert!(CapabilityCheck::NotAvailable < CapabilityCheck::NotAnalysed);
    assert!(CapabilityCheck::NotAnalysed < CapabilityCheck::Partial);
    assert!(CapabilityCheck::Partial < CapabilityCheck::Ran);
}

#[test]
fn va8_the_capability_outcome_is_the_worst_over_the_report_set() {
    let pe = network_pe();
    let mach = elf();
    let partial = managed_pe();
    let of = |files: &[&[u8]], reported: &[&[u8]]| {
        let slots = files
            .iter()
            .enumerate()
            .map(|(n, bytes)| slot(&format!("release/out-{n}"), bytes))
            .collect();
        CapabilityCheck::of(&collected_for(slots, reported))
    };
    // Control: a PE that was read in full gives `ran`.
    assert_eq!(of(&[&pe], &[&pe]), CapabilityCheck::Ran);
    // Mach-O is read in full; ELF is recognised and not analysed.
    let executable = macho(true, false);
    assert_eq!(
        of(&[&pe, &executable], &[&pe, &executable]),
        CapabilityCheck::Ran
    );
    assert_eq!(
        of(&[&pe, &mach], &[&pe, &mach]),
        CapabilityCheck::NotAnalysed
    );
    assert_eq!(
        of(&[&pe, &partial], &[&pe, &partial]),
        CapabilityCheck::Partial
    );
    assert_eq!(
        of(&[&pe, &mach, &partial], &[&pe, &partial]),
        CapabilityCheck::NotAvailable
    );
    // A blocklist file that does not load is `unreadable`, never `not-listed`.
    let temp = Temp::new("blocklist-check");
    fs::create_dir_all(temp.data()).unwrap();
    let store = TrustStore::new(&temp.data()).unwrap();
    assert_eq!(
        BlocklistCheck::of(&store.check_hashes(&[])),
        BlocklistCheck::NotListed
    );
    fs::write(temp.data().join("blocklist.json"), b"{ not json").unwrap();
    assert_eq!(
        BlocklistCheck::of(&store.check_hashes(&[])),
        BlocklistCheck::Unreadable
    );
    fs::remove_file(temp.data().join("blocklist.json")).unwrap();
    store.blocklist_add(&sha256(&pe), "synthetic").unwrap();
    assert_eq!(
        BlocklistCheck::of(&store.check_hashes(&[sha256(&pe)])),
        BlocklistCheck::Listed
    );
}

// ---------------------------------------------------------------- VA9: blocklist writer

#[cfg(unix)]
fn links(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).unwrap().nlink()
}
#[cfg(windows)]
fn links(path: &Path) -> u64 {
    // The reader refuses any link count other than 1, so a file it loads has one.
    let _ = path;
    1
}

#[test]
fn va9_the_writer_publishes_only_what_the_reader_accepts() {
    let temp = Temp::new("blocklist");
    let data = temp.data();
    fs::create_dir_all(&data).unwrap();
    let store = TrustStore::new(&data).unwrap();
    let path = data.join("blocklist.json");
    let (a, b) = (sha256(b"a"), sha256(b"b"));
    assert!(store.blocklist_entries().unwrap().is_empty());
    assert_eq!(
        store.blocklist_remove(&a).unwrap(),
        BlocklistChange::NotListed
    );
    assert!(!path.exists(), "listing or a no-change remove wrote a file");

    assert_eq!(
        store.blocklist_add(&a, "first reason").unwrap(),
        BlocklistChange::Added
    );
    assert_eq!(
        store.blocklist_add(&b, "second reason").unwrap(),
        BlocklistChange::Added
    );
    assert_eq!(links(&path), 1);
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // The file's own shape, a new entry last.
    assert_eq!(
        value,
        serde_json::json!({"schema_version": 1, "revoked": [
            {"sha256": a, "reason": "first reason"}, {"sha256": b, "reason": "second reason"}
        ]})
    );
    // A listed hash stops the install and launch gate; others pass.
    assert_eq!(
        store
            .check_hashes(std::slice::from_ref(&a))
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    store.check_hashes(&[sha256(b"c")]).unwrap();

    // Each refused change leaves the file byte-identical and loadable.
    let before = fs::read(&path).unwrap();
    assert_eq!(
        store.blocklist_add(&a, "another reason").unwrap(),
        BlocklistChange::AlreadyListed
    );
    for (hash, reason, code) in [
        (sha256(b"c"), "line\nbreak".to_owned(), "INVALID_BLOCKLIST"),
        (sha256(b"c"), "   ".to_owned(), "INVALID_BLOCKLIST"),
        (sha256(b"c"), "r".repeat(4097), "INVALID_BLOCKLIST"),
        ("ABCDEF".to_owned(), "reason".to_owned(), "INVALID_HASH"),
        (a.to_uppercase(), "reason".to_owned(), "INVALID_HASH"),
    ] {
        assert_eq!(store.blocklist_add(&hash, &reason).unwrap_err().code, code);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert_eq!(
        store.blocklist_remove("nope").unwrap_err().code,
        "INVALID_HASH"
    );
    assert_eq!(store.blocklist_entries().unwrap().len(), 2);

    assert_eq!(
        store.blocklist_remove(&a).unwrap(),
        BlocklistChange::Removed
    );
    assert_eq!(
        store.blocklist_remove(&b).unwrap(),
        BlocklistChange::Removed
    );
    assert_eq!(links(&path), 1);
    // Removing the last entry leaves an empty list, not a missing file.
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"schema_version": 1, "revoked": []})
    );
    store.check_hashes(std::slice::from_ref(&a)).unwrap();

    // A file that does not load is reported and left unchanged.
    for bad in [
        &b"{ not json"[..],
        br#"{"schema_version":2,"revoked":[]}"#,
        br#"{"schema_version":1,"revoked":[{"sha256":"zz","reason":"x"}]}"#,
    ] {
        fs::write(&path, bad).unwrap();
        assert_eq!(
            store.blocklist_add(&a, "reason").unwrap_err().code,
            "INVALID_BLOCKLIST"
        );
        assert_eq!(
            store.blocklist_remove(&a).unwrap_err().code,
            "INVALID_BLOCKLIST"
        );
        assert_eq!(
            store.blocklist_entries().unwrap_err().code,
            "INVALID_BLOCKLIST"
        );
        assert_eq!(fs::read(&path).unwrap(), bad);
    }
}

#[test]
fn va9_an_add_that_would_pass_one_mebibyte_is_refused_and_the_file_still_loads() {
    let temp = Temp::new("blocklist-size");
    let data = temp.data();
    fs::create_dir_all(&data).unwrap();
    let store = TrustStore::new(&data).unwrap();
    let path = data.join("blocklist.json");
    // Entries of the largest reason, written directly up to just below the bound.
    let reason = "r".repeat(4096);
    let entries: Vec<serde_json::Value> = (0..247u32)
        .map(|n| serde_json::json!({"sha256": sha256(&n.to_le_bytes()), "reason": reason}))
        .collect();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&serde_json::json!({"schema_version": 1, "revoked": entries}))
            .unwrap(),
    )
    .unwrap();
    let mut added = 0u32;
    let error = loop {
        let before = fs::read(&path).unwrap();
        assert!(before.len() <= 1024 * 1024);
        match store.blocklist_add(&sha256(&(1000 + added).to_le_bytes()), &reason) {
            Ok(change) => {
                assert_eq!(change, BlocklistChange::Added);
                added += 1;
                assert!(added < 10, "the size bound was never reached");
            }
            Err(error) => {
                assert_eq!(
                    fs::read(&path).unwrap(),
                    before,
                    "a refused add changed the file"
                );
                break error;
            }
        }
    };
    assert_eq!(error.code, "INVALID_BLOCKLIST");
    assert!(added > 0, "the fixture started over the bound");
    assert_eq!(
        store.blocklist_entries().unwrap().len(),
        247 + added as usize
    );
    store.check_hashes(&[sha256(b"unlisted")]).unwrap();
}

// ---------------------------------------------------------------- VA16(a)

/// LOCAL REAL-ARTIFACT CHECK, read-only: no download, no game-folder write, no
/// launch, and the real data folder is never read implicitly. Run it on Emma's
/// machine with the path of the cached SkyCraft archive:
///
/// ```text
/// NOSBLOX_TEST_SKYCRAFT_ARCHIVE=<path> cargo test --locked --offline -p nosblox-core \
///     --test reports va16 -- --ignored
/// ```
///
/// An explicit run fails, not skips, when the file is absent or is another file.
/// First run: 2026-11-15, on Emma's PC, after the review corrections. It passed
/// with these counts.
#[test]
#[ignore = "reads the real cached SkyCraft archive named by NOSBLOX_TEST_SKYCRAFT_ARCHIVE"]
fn va16_the_real_skycraft_archive_gives_the_measured_report() {
    const SHA256: &str = "1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3";
    let path = std::env::var_os("NOSBLOX_TEST_SKYCRAFT_ARCHIVE")
        .map(PathBuf::from)
        .expect("set NOSBLOX_TEST_SKYCRAFT_ARCHIVE to the cached archive; nothing was checked");
    assert!(
        path.is_file(),
        "{} is absent, so nothing was checked",
        path.display()
    );
    let bytes = fs::read(&path).unwrap();
    assert_eq!(
        sha256(&bytes),
        SHA256,
        "this is not the measured SkyCraft archive"
    );
    let report = inspect::analyze("SkyCraft-0.1.2.zip", &bytes);
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    assert_eq!(report.sha256, SHA256);
    assert_eq!(report.analysis, Analysis::Full, "{:?}", report.reason);
    let members = report.members.as_ref().expect("an archive has members");
    assert!(!members.truncated);
    assert_eq!(
        (
            members.total,
            members.pe,
            members.class,
            members.archives,
            members.skipped
        ),
        (3630, 37, 2556, 52, 0)
    );
    for note in [
        Note::NestedTooDeep,
        Note::ArchiveAppended,
        Note::ArchiveUnreadable,
        Note::ManagedCodeNotAnalysed,
    ] {
        assert!(!report.notes.contains(&note), "{}", note.id());
    }
}
