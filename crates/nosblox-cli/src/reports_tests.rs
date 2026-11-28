//! Unit tests of the install approval step with its report hook, the fetch
//! step and the fixed texts (verification-and-tips.md section 6: the passthrough
//! cases of VA6, VA14 and VA15, the inner cases of VA18, and VA17 for the CLI).
//!
//! No fixture can pass game admission (`select_game` admits only the measured
//! SkyrimSE.exe), so these call the functions the `install` and `fetch` arms
//! call, on a `deploy::plan` fixture with a synthetic archive in a temporary
//! cache. Nothing here downloads, prompts, launches or touches a real folder.
#[path = "../../nosblox-core/tests/inspect_support.rs"]
mod inspect_support;

use super::*;
use inspect_support::*;
use nosblox_core::{
    catalog::PinSize,
    inspect::{self, Capability, Note},
    reports::{self as core, DiffReason, ReportStore, Stored, UnavailableReason},
    trust::TrustStore,
};

struct Fx {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
    engine: Engine,
}
impl Fx {
    fn new(name: &str) -> Self {
        let root =
            test_paths::temp_root().join(format!("nosblox-hook-{name}-{}", util::unique_id()));
        let steam = root.join("steam");
        let game = steam.join("steamapps/common/FixtureSkyrim");
        fs::create_dir_all(&game).unwrap();
        fs::write(
            steam.join("steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(
            game.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        let engine = Engine::with_steam_roots(&root.join("data"), vec![steam]).unwrap();
        Self {
            data: engine.data_dir.clone(),
            root,
            game,
            engine,
        }
    }
    /// A plan that writes `changes` and reads `archive` (cached here) as the
    /// source artifact `skycraft` under the given file name.
    fn plan(&self, changes: &[Change], archive: Option<(&str, &[u8])>) -> Plan {
        let mut plan = deploy::plan(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: false,
            },
            changes,
        )
        .unwrap();
        if let Some((filename, bytes)) = archive {
            fs::create_dir_all(self.data.join("cache")).unwrap();
            fs::write(self.data.join("cache").join(util::sha256(bytes)), bytes).unwrap();
            plan.source_artifacts = vec![Artifact {
                id: "skycraft".into(),
                filename: filename.into(),
                size: PinSize::Resolved(bytes.len() as u64),
                sha256: util::sha256(bytes),
                source_url: "https://example.test/release.zip".into(),
                checked_on: "2026-11-15".into(),
                acquisition: "direct".into(),
                format: "zip".into(),
            }];
        }
        plan
    }
    /// The approval step of `install` with captured output: `(result, stdout, stderr)`.
    fn approve(
        &self,
        plan: &Plan,
        changes: &[Change],
        approve_native: bool,
        display: bool,
    ) -> (Result<()>, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let result = install_approval(
            &self.engine,
            plan,
            changes,
            true,
            approve_native,
            display,
            &mut out,
            &mut err,
        );
        (
            result,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }
    fn view(&self, plan: &Plan, changes: &[Change]) -> reports::View {
        let mut err = Vec::new();
        let view = reports::plan_view(
            &self.data,
            plan,
            Some(changes),
            false,
            reports::Mode::Read,
            &mut err,
        );
        assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
        view
    }
    fn missing(&self, plan: &Plan, changes: &[Change]) -> usize {
        let c = core::collect_plan(&self.data, plan, Some(changes), &core::Options::default());
        nosblox_core::approval::missing(&self.data, plan, &c.memo)
            .unwrap()
            .len()
    }
}
impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn change(path: &str, bytes: &[u8]) -> Change {
    Change {
        path: path.into(),
        bytes: bytes.to_vec(),
    }
}
fn pe(dll: &str, names: &[&str]) -> Vec<u8> {
    pe_importing(true, dll, names)
}
fn packed_pe() -> Vec<u8> {
    Pe {
        sections: vec![section("UPX0", SECTION_READ | SECTION_DATA, vec![0; 64])],
        ..Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])])
    }
    .build()
    .bytes
}
fn managed_pe(dll: &str, names: &[&str]) -> Vec<u8> {
    Pe {
        clr: true,
        ..Pe::with_imports(true, vec![import(dll, names)])
    }
    .build()
    .bytes
}
/// Every file below `dir` with its bytes.
fn listing(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten() {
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

// ---------------------------------------------------------------- VA15

#[test]
fn va15_the_state_sentence_comes_before_each_native_approval_line() {
    let fx = Fx::new("golden");
    let changes = [
        change(
            "Data/a.dll",
            &pe("ws2_32.dll", &["connect", "LoadLibraryW"]),
        ),
        change("Data/b.dll", &packed_pe()),
        change("Data/c.dll", &managed_pe("kernel32.dll", &["Sleep"])),
        change("Data/d.dll", &elf()),
        change("Data/e.exe", &pe("kernel32.dll", &["Sleep"])),
    ];
    let plan = fx.plan(&changes, None);
    let (result, out, err) = fx.approve(&plan, &changes, true, true);
    result.unwrap();
    assert_eq!(err, "");
    let line = |path: &str| {
        let entry = plan.writes.iter().find(|w| w.path == path).unwrap();
        let reasons = if matches!(path, "Data/c.dll" | "Data/d.dll") {
            "native-code, native-name, partial-analysis"
        } else {
            "native-code, native-name"
        };
        format!(
            "NATIVE APPROVAL: {path} | {} bytes | sha256 {} | source local-fixture | approval {reasons}\n",
            entry.size, entry.post_sha256
        )
    };
    let first = "  No earlier approved version of this file to compare with.\n";
    let expected = [
        "This package says it downloads more code when it runs.\n",
        // One artifact with a capability (both imports are from a network DLL)
        // and its note.
        "  can: use the network (2)\n",
        "  notes: loads libraries while running, so the import list is not the whole picture\n",
        first,
        &line("Data/a.dll"),
        // `full` with no capability: the fixed sentence, then its notes line.
        "  None of the listed capabilities found in what nosblox read. This is not a safety result.\n",
        "  notes: has a section name that packers use\n",
        first,
        &line("Data/b.dll"),
        // `partial` with no capability: no `can:` line at all.
        "  notes: holds .NET code, which nosblox does not read yet\n",
        "  Only part of this file could be read (format-not-analysed). The list may be incomplete.\n",
        first,
        &line("Data/c.dll"),
        // `none`.
        "  nosblox cannot read this kind of file yet (elf). No capability list.\n",
        first,
        &line("Data/d.dll"),
        "  None of the listed capabilities found in what nosblox read. This is not a safety result.\n",
        first,
        &line("Data/e.exe"),
    ]
    .concat();
    assert_eq!(out, expected);
    // Control: no bare `can:` line.
    assert!(out.lines().all(|line| line.trim() != "can:"), "{out}");
    assert_eq!(out.matches("NATIVE APPROVAL: ").count(), 5);
    assert_eq!(fx.missing(&plan, &changes), 0);

    // `launch` passes no reports: only the approval lines, as before, and it
    // stores no report and appends no lineage.
    let fx = Fx::new("golden-launch");
    let plan = fx.plan(&changes, None);
    let mut out = Vec::new();
    approve_native_hashes_output(&fx.engine, &plan, true, true, None, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let lines: String = [
        "Data/a.dll",
        "Data/b.dll",
        "Data/c.dll",
        "Data/d.dll",
        "Data/e.exe",
    ]
    .map(|path| {
        let entry = plan.writes.iter().find(|w| w.path == path).unwrap();
        format!(
            "NATIVE APPROVAL: {path} | {} bytes | sha256 {} | source local-fixture\n",
            entry.size, entry.post_sha256
        )
    })
    .concat();
    assert_eq!(out, lines);
    assert!(!fx.data.join("reports").exists());
    // In JSON mode nothing is printed, and the reports are still stored.
    let fx = Fx::new("golden-json");
    let plan = fx.plan(&changes, None);
    let (result, out, _) = fx.approve(&plan, &changes, true, false);
    result.unwrap();
    assert_eq!(out, "");
    assert_eq!(
        fs::read_dir(fx.data.join("reports")).unwrap().count(),
        5 + 2
    );
}

#[test]
fn va15_every_state_and_diff_row_has_its_fixed_text() {
    let report = |bytes: &[u8]| inspect::analyze("x", bytes);
    assert_eq!(
        reports::state_lines(Some(&report(&pe("ws2_32.dll", &["connect", "send"]))), None),
        ["  can: use the network (2)"]
    );
    assert_eq!(
        reports::state_lines(Some(&report(&managed_pe("ws2_32.dll", &["connect"]))), None),
        [
            "  can: use the network (1)",
            "  notes: holds .NET code, which nosblox does not read yet",
            "  Only part of this file could be read (format-not-analysed). The list may be incomplete."
        ]
    );
    assert_eq!(
        reports::state_lines(Some(&report(b"")), None),
        ["  nosblox could not read this file (empty). No capability list."]
    );
    assert_eq!(
        reports::state_lines(Some(&core::too_large_report(&"0".repeat(64), 9)), None),
        ["  nosblox could not read this file (too-large). No capability list."]
    );
    assert_eq!(
        reports::state_lines(Some(&report(&elf())), None),
        ["  nosblox cannot read this kind of file yet (elf). No capability list."]
    );
    for (reason, text) in [
        (
            UnavailableReason::ArchiveNotCached,
            "the archive is not downloaded yet",
        ),
        (
            UnavailableReason::RuntimeNotBuilt,
            "the port is not built yet",
        ),
        (UnavailableReason::FileMissing, "the file is not there"),
        (
            UnavailableReason::HashMismatch,
            "the file does not match its recorded hash",
        ),
        (
            UnavailableReason::Unreadable,
            "the file could not be opened",
        ),
    ] {
        assert_eq!(
            reports::state_lines(None, Some(reason)),
            [format!("  No capability report: {text}.")]
        );
    }
    let diff = |reason, added: &[Capability], notes: &[Note]| core::Diff {
        baseline_sha256: None,
        reason,
        added: added.to_vec(),
        removed: vec![Capability::Network],
        notes_added: notes.to_vec(),
        notes_removed: vec![],
    };
    let can_now = "  Compared with the version you approved before, this file can now: read or change another program's memory, start other programs.";
    let two = [Capability::ProcessInjection, Capability::ProcessStart];
    assert_eq!(reports::diff_lines(&diff(None, &two, &[])), [can_now]);
    assert_eq!(
        reports::diff_lines(&diff(None, &[], &[Note::PackerSection, Note::Truncated])),
        [
            "  No listed capability was added since the version you approved before. This is not a safety result.",
            "  New notes since the version you approved before: has a section name that packers use; nosblox stopped at its size limit."
        ]
    );
    let incomplete =
        "  nosblox could not read all of one version. This comparison may be incomplete.";
    assert_eq!(
        reports::diff_lines(&diff(Some(DiffReason::NotFullyAnalysed), &two, &[])),
        [can_now, incomplete]
    );
    assert_eq!(
        reports::diff_lines(&diff(Some(DiffReason::NotFullyAnalysed), &[], &[])),
        [incomplete]
    );
    for reason in [
        DiffReason::NotAnalysed,
        DiffReason::AnalyzerChanged,
        DiffReason::BaselineReportMissing,
        DiffReason::LineageUnreadable,
    ] {
        assert_eq!(
            reports::diff_lines(&diff(Some(reason), &[], &[])),
            ["  nosblox could not compare this file with the version you approved before."]
        );
    }
    assert_eq!(
        reports::diff_lines(&diff(Some(DiffReason::NoBaseline), &[], &[])),
        ["  No earlier approved version of this file to compare with."]
    );
}

#[test]
fn va15_human_plan_prints_closed_set_text_and_inspect_adds_the_escaped_evidence() {
    let fx = Fx::new("print");
    let changes = [
        change("Data/a.dll", &pe("ws2_32.dll", &["connect"])),
        change("Data/readme.txt", b"not native and not a container"),
    ];
    let plan = fx.plan(&changes, None);
    let hash = &plan
        .writes
        .iter()
        .find(|w| w.path == "Data/a.dll")
        .unwrap()
        .post_sha256;
    let view = fx.view(&plan, &changes);
    let printed = |evidence: bool| {
        let mut out = Vec::new();
        view.print(evidence, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    let state = format!(
        "REPORT Data/a.dll | sha256 {hash}
  can: use the network (1)
  No earlier approved version of this file to compare with.
"
    );
    // `plan`: slot names, counts and fixed text; no string taken from the file.
    assert_eq!(printed(false), state);
    assert!(!printed(false).contains("ws2_32"));
    // `inspect` adds the evidence, in its escaped form.
    assert_eq!(
        printed(true),
        format!(
            "{state}    network: ws2_32.dll!connect
"
        )
    );
}

#[test]
fn va9_a_listed_hash_stops_the_install_approval_step() {
    let fx = Fx::new("revoked");
    let changes = [change("Data/a.dll", &pe("ws2_32.dll", &["connect"]))];
    let plan = fx.plan(&changes, None);
    TrustStore::new(&fx.data)
        .unwrap()
        .blocklist_add(&plan.writes[0].post_sha256, "synthetic revocation")
        .unwrap();
    let (result, out, _) = fx.approve(&plan, &changes, true, true);
    assert_eq!(result.unwrap_err().code, "REVOKED_HASH");
    assert_eq!(out, "");
    assert!(!fx.data.join("approvals").exists());
    assert!(!fx.data.join("reports/lineage.json").exists());
}

// ---------------------------------------------------------------- VA6

/// One release: the plugin, a tool and the nested Minecraft archive.
fn release(dll: &[u8], tool: &[u8], inner: &[u8]) -> (Vec<u8>, Vec<Change>) {
    let archive = zip(&[
        ("SKSE/Plugins/SkyCraft.dll", dll),
        ("tool.exe", tool),
        ("SKSE/Plugins/SkyCraft/Minecraft.zip", inner),
    ]);
    let changes = vec![
        change("Data/SKSE/Plugins/SkyCraft.dll", dll),
        change("Data/tool.exe", tool),
        change("Data/SKSE/Plugins/SkyCraft/Minecraft.zip", inner),
    ];
    (archive, changes)
}

#[test]
fn va6_lineage_is_appended_by_the_install_step_and_the_diff_names_exactly_what_changed() {
    let fx = Fx::new("lineage");
    let plain = pe("kernel32.dll", &["Sleep"]);
    let dll1 = pe("ws2_32.dll", &["connect"]);
    let inner1 = zip(&[("a/Plain.class", &class_referencing(&["java/lang/Object"]))]);
    let (archive1, changes1) = release(&dll1, &plain, &inner1);
    let plan1 = fx.plan(&changes1, Some(("SkyCraft-1.zip", &archive1)));
    let key = |slot: &str| core::Lineage::key("skycraft", slot);
    let archive_key = key("artifact:skycraft");
    let dll_key = key("Data/SKSE/Plugins/SkyCraft.dll");

    // The plugin's hash was approved before any lineage existed.
    let store = TrustStore::new(&fx.data).unwrap();
    let dll_artifact = deploy::native_artifacts(&plan1)
        .unwrap()
        .into_iter()
        .find(|a| a.name == "Data/SKSE/Plugins/SkyCraft.dll")
        .unwrap();
    store.approve(&dll_artifact, true).unwrap();
    // Control: a first approval is `no-baseline`, not a list of added capabilities.
    let view = fx.view(&plan1, &changes1);
    assert_eq!(view.diffs.len(), 4);
    for diff in view.diffs.values() {
        assert_eq!(
            (diff.reason, &diff.baseline_sha256),
            (Some(DiffReason::NoBaseline), &None)
        );
        assert!(diff.added.is_empty());
    }
    assert!(
        !fx.data.join("reports").exists(),
        "showing a plan wrote a report"
    );

    // A declined approval appends nothing; the reports were stored before the prompt.
    let (result, out, _) = fx.approve(&plan1, &changes1, false, false);
    assert_eq!(result.unwrap_err().code, "CONFIRMATION_REQUIRED");
    assert_eq!(out, "");
    assert!(!fx.data.join("reports/lineage.json").exists());
    assert!(matches!(
        ReportStore::new(&fx.data)
            .unwrap()
            .read(&util::sha256(&archive1)),
        Stored::Current(_)
    ));
    assert_eq!(fx.missing(&plan1, &changes1), 3);

    // The gate passes: one entry per native artifact and per written container,
    // also for the hash that needed no new approval.
    fx.approve(&plan1, &changes1, true, false).0.unwrap();
    let lineage = core::read_lineage(&fx.data).unwrap();
    assert_eq!(lineage.entries.len(), 4);
    assert!(lineage.has(&archive_key, &util::sha256(&archive1)));
    assert!(lineage.has(&dll_key, &util::sha256(&dll1)));
    assert!(lineage.has(&key("Data/tool.exe"), &util::sha256(&plain)));
    assert!(lineage.has(
        &key("Data/SKSE/Plugins/SkyCraft/Minecraft.zip"),
        &util::sha256(&inner1)
    ));
    // A second passing run with every hash approved adds nothing.
    let before = fs::read(fx.data.join("reports/lineage.json")).unwrap();
    fx.approve(&plan1, &changes1, false, false).0.unwrap();
    assert_eq!(
        fs::read(fx.data.join("reports/lineage.json")).unwrap(),
        before
    );

    // Version 2: another archive file name. The plugin swaps the network for
    // starting programs; the tool only gains a packer section; a new nested
    // JAR, which has no key of its own, loads native libraries.
    let dll2 = pe("kernel32.dll", &["CreateProcessW"]);
    let jar = zip(&[(
        "b/Native.class",
        &class_referencing(&["com/sun/jna/Native"]),
    )]);
    let inner2 = zip(&[
        ("a/Plain.class", &class_referencing(&["java/lang/Object"])),
        ("mods/new.jar", &jar),
    ]);
    let (archive2, changes2) = release(&dll2, &packed_pe(), &inner2);
    let plan2 = fx.plan(&changes2, Some(("SkyCraft-2.zip", &archive2)));
    let view = fx.view(&plan2, &changes2);
    let archive = &view.diffs[&util::sha256(&archive2)];
    assert_eq!(archive.reason, None);
    assert_eq!(archive.baseline_sha256, Some(util::sha256(&archive1)));
    assert_eq!(
        archive.added,
        [Capability::NativeLibrary, Capability::ProcessStart]
    );
    assert_eq!(archive.removed, [Capability::Network]);
    let dll = &view.diffs[&util::sha256(&dll2)];
    assert_eq!(
        (dll.reason, &dll.added[..], &dll.removed[..]),
        (
            None,
            &[Capability::ProcessStart][..],
            &[Capability::Network][..]
        )
    );
    assert_eq!(
        view.lines_for(&util::sha256(&dll2)),
        [
            "  can: start other programs (1)",
            "  Compared with the version you approved before, this file can now: start other programs."
        ]
    );
    // The written container has its own diff too.
    let container = &view.diffs[&util::sha256(&inner2)];
    assert_eq!(container.added, [Capability::NativeLibrary]);
    // A version that only adds a note shows the new-notes sentence.
    let tool = &view.diffs[&util::sha256(&packed_pe())];
    assert!(tool.added.is_empty() && tool.removed.is_empty());
    assert_eq!(tool.notes_added, [Note::PackerSection]);
    assert_eq!(
        view.lines_for(&util::sha256(&packed_pe()))[2..],
        [
            "  No listed capability was added since the version you approved before. This is not a safety result.",
            "  New notes since the version you approved before: has a section name that packers use."
        ]
    );
    fx.approve(&plan2, &changes2, true, false).0.unwrap();

    // Version 3 is only partly readable: `added` stays, `removed` is emptied.
    let dll3 = managed_pe("ws2_32.dll", &["connect"]);
    let (archive3, changes3) = release(&dll3, &plain, &inner1);
    let plan3 = fx.plan(&changes3, Some(("SkyCraft-3.zip", &archive3)));
    let view = fx.view(&plan3, &changes3);
    let dll = &view.diffs[&util::sha256(&dll3)];
    assert_eq!(dll.reason, Some(DiffReason::NotFullyAnalysed));
    assert_eq!(dll.baseline_sha256, Some(util::sha256(&dll2)));
    assert_eq!(dll.added, [Capability::Network]);
    assert!(dll.removed.is_empty() && dll.notes_removed.is_empty());
    assert_eq!(
        view.lines_for(&util::sha256(&dll3))[3..],
        [
            "  Compared with the version you approved before, this file can now: use the network.",
            "  nosblox could not read all of one version. This comparison may be incomplete.",
            "  New notes since the version you approved before: holds .NET code, which nosblox does not read yet."
        ]
    );
    // A side that cannot be analysed is not compared.
    let dll4 = elf();
    let (archive4, changes4) = release(&dll4, &plain, &inner1);
    let plan4 = fx.plan(&changes4, Some(("SkyCraft-4.zip", &archive4)));
    let view = fx.view(&plan4, &changes4);
    let dll = &view.diffs[&util::sha256(&dll4)];
    assert_eq!(dll.reason, Some(DiffReason::NotAnalysed));
    assert!(dll.added.is_empty());
    assert_eq!(
        view.lines_for(&util::sha256(&dll4)),
        [
            "  nosblox cannot read this kind of file yet (elf). No capability list.",
            "  nosblox could not compare this file with the version you approved before."
        ]
    );
}

// ---------------------------------------------------------------- VA14

#[test]
fn va14_report_and_lineage_trouble_never_changes_the_approval_step() {
    let dll = pe("ws2_32.dll", &["connect"]);
    let (archive, changes) = release(
        &dll,
        &pe("kernel32.dll", &["Sleep"]),
        &zip(&[("a.txt", b"x")]),
    );
    // Control: the approval step without any report hook.
    let control = Fx::new("control");
    let plan = control.plan(&changes, Some(("SkyCraft-1.zip", &archive)));
    let control_view = control.view(&plan, &changes);
    approve_native_hashes_output(
        &control.engine,
        &plan,
        true,
        false,
        Some(&control_view),
        &mut Vec::new(),
    )
    .unwrap();
    let approved = |fx: &Fx| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(fx.data.join("approvals"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let expected = approved(&control);
    assert_eq!(expected.len(), 4);

    type Break = fn(&Fx);
    let cases: [(&str, Break, &str); 5] = [
        ("healthy", |_| {}, ""),
        (
            "corrupt-lineage",
            |fx| {
                fs::create_dir_all(fx.data.join("reports")).unwrap();
                fs::write(fx.data.join("reports/lineage.json"), b"{ not json").unwrap();
            },
            "the lineage record could not be read",
        ),
        (
            "unwritable-lineage",
            |fx| fs::create_dir_all(fx.data.join("reports/lineage.json")).unwrap(),
            "the lineage record was not updated",
        ),
        (
            "unwritable-store",
            |fx| fs::write(fx.data.join("reports"), b"a file where the folder belongs").unwrap(),
            "was not stored",
        ),
        (
            "full-lineage",
            |fx| {
                let entries: serde_json::Map<String, Value> = (0..core::MAX_LINEAGE_KEYS)
                    .map(|n| {
                        (
                            format!("other|file-{n}"),
                            json!([{"sha256": util::sha256(&n.to_le_bytes()), "approved_at": "unix:1"}]),
                        )
                    })
                    .collect();
                fs::create_dir_all(fx.data.join("reports")).unwrap();
                fs::write(
                    fx.data.join("reports/lineage.json"),
                    serde_json::to_vec(&json!({"schema_version": 1, "entries": entries})).unwrap(),
                )
                .unwrap();
            },
            "the lineage record is at its size limit; 4 entries were not added",
        ),
    ];
    for (name, break_it, warning) in cases {
        let fx = Fx::new(name);
        let plan = fx.plan(&changes, Some(("SkyCraft-1.zip", &archive)));
        let digest = plan_digest(&plan).unwrap();
        break_it(&fx);
        let (result, out, err) = fx.approve(&plan, &changes, true, false);
        // Same result, same approval records, no output on stdout.
        result.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(out, "", "{name}");
        assert_eq!(approved(&fx), expected, "{name}");
        assert_eq!(fx.missing(&plan, &changes), 0, "{name}");
        // The plan and its digest are untouched by storing reports.
        assert_eq!(plan_digest(&plan).unwrap(), digest, "{name}");
        if warning.is_empty() {
            assert_eq!(err, "", "{name}");
        } else {
            assert!(err.contains(warning), "{name}: {err}");
            assert!(
                err.lines().all(|line| line.starts_with("warning: ")),
                "{name}: {err}"
            );
        }
        // A declined approval is declined in the same way.
        let fx = Fx::new(name);
        let plan = fx.plan(&changes, Some(("SkyCraft-1.zip", &archive)));
        break_it(&fx);
        let (result, _, _) = fx.approve(&plan, &changes, false, false);
        assert_eq!(result.unwrap_err().code, "CONFIRMATION_REQUIRED", "{name}");
        assert!(!fx.data.join("approvals").exists(), "{name}");
    }

    // A held lineage lock: the step waits, warns and still approves.
    let fx = Fx::new("locked");
    let plan = fx.plan(&changes, Some(("SkyCraft-1.zip", &archive)));
    let digest = plan_digest(&plan).unwrap();
    fs::create_dir_all(fx.data.join("reports")).unwrap();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(fx.data.join("reports/lineage.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let (result, _, err) = fx.approve(&plan, &changes, true, false);
    result.unwrap();
    assert!(err.contains("LINEAGE_BUSY"), "{err}");
    assert_eq!(approved(&fx), expected);
    assert!(!fx.data.join("reports/lineage.json").exists());
    drop(lock);

    // The install that follows writes the same ledger plan either way.
    let ledger = install_with_rollback(&fx.engine, plan, &changes, true).unwrap();
    assert_eq!(ledger.state, State::Deployed);
    assert_eq!(plan_digest(&ledger.plan).unwrap(), digest);
    let ledger_bytes = fs::read(fx.data.join("ledgers/skycraft.json")).unwrap();
    let approval_bytes = listing(&fx.data.join("approvals"));
    // Reading the reports of the deployed plan changes neither record.
    fx.view(&ledger.plan, &changes);
    assert_eq!(
        fs::read(fx.data.join("ledgers/skycraft.json")).unwrap(),
        ledger_bytes
    );
    assert_eq!(listing(&fx.data.join("approvals")), approval_bytes);
    fx.engine.uninstall("skycraft").unwrap();
}

// ---------------------------------------------------------------- VA18

/// Review finding reports-cli-3: a file name the lineage reader would refuse
/// is left out with one warning, and the record stays readable.
#[test]
fn va14_a_name_the_lineage_reader_would_refuse_is_one_warning() {
    let fx = Fx::new("lineage-key");
    let slot = |name: &str, bytes: &[u8]| core::Slot {
        name: name.to_owned(),
        sha256: util::sha256(bytes),
        kind: core::SlotKind::Written,
        native: true,
    };
    let slots = [
        slot("Data/SKSE/Plugins/SkyCraft.dll", b"plugin"),
        slot(&"q".repeat(4096), b"long"),
    ];
    let mut err = Vec::new();
    reports::append_lineage(&fx.data, "skycraft", &slots, &mut err);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "warning: the lineage record cannot hold a file name that is too long or has a control character; 1 entries were not added
"
    );
    let lineage = core::read_lineage(&fx.data).unwrap();
    assert_eq!(
        lineage.entries.keys().collect::<Vec<_>>(),
        ["skycraft|Data/SKSE/Plugins/SkyCraft.dll"]
    );
    // Control: without the long name there is no warning.
    let mut err = Vec::new();
    reports::append_lineage(&fx.data, "skycraft", &slots[..1], &mut err);
    assert_eq!(String::from_utf8(err).unwrap(), "");
}

fn repository_package() -> Package {
    resolved_package(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

#[test]
fn va18_the_fetch_step_downloads_nothing_without_approval_and_writes_only_the_cache() {
    let package = repository_package();
    let direct: Vec<_> = package
        .artifacts
        .iter()
        .filter(|a| a.acquisition == "direct")
        .collect();
    assert_eq!(direct.len(), 1, "the fixture expects one direct artifact");
    let none = BTreeSet::new();

    // Not cached and not approved: refused, and nothing at all is created.
    let fx = Fx::new("fetch-refused");
    let error = fetch::artifacts(&package, &none, &fx.data, false, false).unwrap_err();
    assert_eq!(error.code, "DOWNLOAD_APPROVAL_REQUIRED");
    assert_eq!(
        fs::read_dir(&fx.data).unwrap().count(),
        0,
        "a refusal created a file"
    );

    // A revoked hash is refused before any acquisition, whatever is cached.
    let revoked = package
        .passthrough
        .as_ref()
        .unwrap()
        .operations
        .iter()
        .find_map(|operation| match operation {
            Operation::ExtractTo { members, .. } => Some(members[0].sha256.clone()),
            _ => None,
        })
        .unwrap();
    TrustStore::new(&fx.data)
        .unwrap()
        .blocklist_add(&revoked, "synthetic revocation")
        .unwrap();
    let error = fetch::artifacts(&package, &none, &fx.data, false, false).unwrap_err();
    assert_eq!(error.code, "REVOKED_HASH");
    assert!(!fx.data.join("cache").exists() && !fx.data.join("downloads").exists());

    // A direct artifact kept in place is not requested at all.
    let fx = Fx::new("fetch-kept");
    let kept: BTreeSet<String> = [direct[0].id.clone()].into();
    assert!(
        fetch::artifacts(&package, &kept, &fx.data, false, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(fs::read_dir(&fx.data).unwrap().count(), 0);

    // Every direct artifact pre-cached: the `cached` list, with no network and
    // no approval. The uncached `manual` artifacts are never requested.
    let fx = Fx::new("fetch-cached");
    let bytes = zip(&[("a.dll", &pe("ws2_32.dll", &["connect"]))]);
    let mut cached = package.clone();
    let index = cached
        .artifacts
        .iter()
        .position(|a| a.acquisition == "direct")
        .unwrap();
    cached.artifacts[index].sha256 = util::sha256(&bytes);
    cached.artifacts[index].size = PinSize::Resolved(bytes.len() as u64);
    assert!(cached.artifacts.iter().any(|a| a.acquisition == "manual"));
    fs::create_dir_all(fx.data.join("cache")).unwrap();
    fs::write(fx.data.join("cache").join(util::sha256(&bytes)), &bytes).unwrap();
    // Every native hash of a plan is already approved, as after an uninstall.
    let changes = [change("Data/a.dll", &pe("ws2_32.dll", &["connect"]))];
    let plan = fx.plan(&changes, None);
    fx.approve(&plan, &changes, true, false).0.unwrap();
    let before = (listing(&fx.data), listing(&fx.game));
    let handled = fetch::artifacts(&cached, &none, &fx.data, false, false).unwrap();
    assert_eq!(
        handled,
        [
            json!({"filename": direct[0].filename, "size": bytes.len(), "sha256": util::sha256(&bytes)})
        ]
    );
    // The game tree, ledgers, approvals and reports are unchanged, and no
    // download folder exists.
    assert_eq!((listing(&fx.data), listing(&fx.game)), before);
    assert!(!fx.data.join("downloads").exists() && !fx.data.join("ledgers").exists());
    // A cache entry that is not its pin is refused, not replaced.
    fs::write(fx.data.join("cache").join(util::sha256(&bytes)), b"other").unwrap();
    assert_eq!(
        fetch::artifacts(&cached, &none, &fx.data, false, false)
            .unwrap_err()
            .code,
        "CACHE_CORRUPT"
    );
}

#[test]
fn va18_the_fetch_code_never_reaches_approval_confirmation_or_install() {
    let forbidden = [
        "approve_native_hashes_output",
        "confirm_output",
        "confirm(",
        "install_with_rollback",
        "install_approval",
        "engine.install",
        "reports::",
        "append_lineage",
        ".approve(",
    ];
    let source = include_str!("fetch.rs");
    let main = include_str!("main.rs");
    let arm_start = main.find("        Action::Fetch {").expect("the fetch arm");
    let arm = &main[arm_start..];
    let arm = &arm[..arm.find("        Action::Blocklist").expect("the next arm")];
    assert!(arm.contains("fetch::run("));
    for name in forbidden {
        assert!(!source.contains(name), "fetch.rs names {name}");
        assert!(!arm.contains(name), "the fetch arm names {name}");
    }
}

// ---------------------------------------------------------------- VA17

/// The first banned word or phrase in a fixed text: whole words, any case.
fn banned(text: &str) -> Option<&'static str> {
    const WORDS: [&str; 12] = [
        "safe", "clean", "clear", "verified", "trusted", "malware", "virus", "ok", "pass",
        "passed", "secure", "harmless",
    ];
    let lower = text.to_lowercase();
    if lower.contains("no capabilities") {
        return Some("no capabilities");
    }
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    WORDS.into_iter().find(|banned| words.contains(banned))
}

#[test]
fn va17_no_fixed_cli_text_reads_as_a_verdict() {
    let mut texts = reports::fixed_texts();
    texts.extend(blocklist::fixed_texts());
    texts.extend(Capability::ALL.map(Capability::text));
    texts.extend(Note::ALL.map(Note::text));
    // 21 report texts with the signature label, then the blocklist, capability
    // and note texts, then the 25 fixed parts of a signature fact (TV12, HX16).
    assert_eq!(texts.len(), 21 + 9 + 9 + 15 + 25);
    for text in &texts {
        assert_eq!(banned(text), None, "{text}");
        assert!(!text.is_empty());
    }
    // Controls: a table entry with a banned word fails; the excluded forms pass.
    assert_eq!(banned("This file is clean."), Some("clean"));
    assert_eq!(banned("Marked SAFE by nosblox"), Some("safe"));
    assert_eq!(banned("Check passed"), Some("passed"));
    assert_eq!(banned("No capabilities found."), Some("no capabilities"));
    assert_eq!(banned("unverified"), None);
    assert_eq!(banned("This is not a safety result."), None);
    assert_eq!(banned("Approval is consent, not a safety verdict."), None);
    assert_eq!(
        banned("read saved Windows passwords and protected data"),
        None
    );
    // The texts of the specification, word for word.
    assert_eq!(
        reports::NONE_FOUND,
        "None of the listed capabilities found in what nosblox read. This is not a safety result."
    );
    assert_eq!(
        reports::RUNTIME_DOWNLOADS,
        "This package says it downloads more code when it runs."
    );
    assert_eq!(blocklist::ADDED, "Added to your own blocklist.");
    assert_eq!(
        blocklist::ALREADY_LISTED,
        "Already on your own blocklist; nothing was changed and the stored reason is kept."
    );
    assert_eq!(blocklist::REMOVED, "Removed from your own blocklist.");
    assert_eq!(
        blocklist::NOT_LISTED,
        "Not on your own blocklist; nothing was changed."
    );
    assert_eq!(blocklist::EMPTY, "Your own blocklist is empty.");
}

#[test]
fn va23_cli_keychain_text_is_the_fixed_mac_text() {
    let report = nosblox_core::inspect::analyze(
        "x",
        &macho_importing(true, LIB_SYSTEM, &["_SecItemCopyMatching"]),
    );
    assert_eq!(
        reports::state_lines(Some(&report), None),
        vec!["  can: read saved passwords and keys from the macOS keychain (1)"]
    );
}

#[test]
fn va28_same_run_bytes_override_planted_reports_and_upgrade_keeps_floor() {
    let fx = Fx::new("tv6-source");
    let bytes = pe("kernel32.dll", &["Sleep"]);
    let changes = [
        change("Data/x.bin", &bytes),
        change("mods.zip", &zip(&[("text", b"plain")])),
    ];
    let archive = zip(&[("x.bin", &bytes), ("mods.zip", &changes[1].bytes)]);
    let plan = fx.plan(&changes, Some(("SkyCraft-fixture.zip", &archive)));
    let view = fx.view(&plan, &changes);
    let expected = nosblox_core::approval::missing(&fx.data, &plan, &view.collected.memo).unwrap();
    assert!(
        expected
            .iter()
            .any(|r| r.artifact.name == "Data/x.bin" && r.approval == ["native-code"])
    );
    let mut json =
        json!({"digest": plan_digest(&plan).unwrap(), "required_approvals": {"native": []}});
    reports::add_plan_members(
        &mut json,
        &fx.data,
        &plan,
        nosblox_core::reports::BlocklistCheck::NotListed,
        &mut Vec::new(),
    )
    .unwrap();
    let control = json.clone();
    let mut planted = inspect::analyze("", b"plain data");
    planted.sha256 = util::sha256(&bytes);
    planted.size = bytes.len() as u64;
    ReportStore::new(&fx.data).unwrap().write(&planted).unwrap();
    let before = (listing(&fx.data), listing(&fx.game));
    reports::add_plan_members(
        &mut json,
        &fx.data,
        &plan,
        nosblox_core::reports::BlocklistCheck::NotListed,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(json, control);
    assert_eq!((listing(&fx.data), listing(&fx.game)), before);
    // A pre-TV6 deployment has floor approvals only. Neither execution gate nor
    // status evidence consults any byte of a content-only file for its gate.
    for artifact in deploy::native_artifacts(&plan).unwrap() {
        TrustStore::new(&fx.data)
            .unwrap()
            .approve(&artifact, true)
            .unwrap();
    }
    // Isolate the PE gate: approve the container so it cannot mask a PE bypass.
    let container = expected
        .iter()
        .find(|r| r.artifact.name == "mods.zip")
        .unwrap();
    TrustStore::new(&fx.data)
        .unwrap()
        .approve(&container.artifact, true)
        .unwrap();
    let before = listing(&fx.data);
    fx.engine.check_execution_approval(&plan).unwrap();
    assert_eq!(listing(&fx.data), before);
    // Install must still ask for x.bin despite the planted plain-data report.
    let error = fx.engine.install(plan.clone(), &changes).unwrap_err();
    assert_eq!(error.code, "APPROVAL_REQUIRED");
    assert!(!fx.data.join("transactions").exists());
    let view = fx.view(&plan, &changes);
    assert_eq!(
        nosblox_core::approval::missing(&fx.data, &plan, &view.collected.memo)
            .unwrap()
            .len(),
        1
    );
    let (result, _, _) = fx.approve(&plan, &changes, true, false);
    result.unwrap();
    let deployed = fx.engine.install(plan, &changes).unwrap();
    for c in &changes {
        fs::remove_file(
            fx.data
                .join("approvals")
                .join(format!("{}.json", util::sha256(&c.bytes))),
        )
        .unwrap();
    }
    let before = listing(&fx.data);
    let approval = fx.engine.check_execution_approval(&deployed.plan);
    approval.as_ref().unwrap();
    let _ = reports::ledger_evidence(&fx.engine, &deployed, &approval, false, None);
    fx.engine.repair("skycraft", false).unwrap();
    assert_eq!(listing(&fx.data), before);
    fx.engine.uninstall("skycraft").unwrap();
}

#[test]
fn va29_digest_binds_missing_consent_before_any_approval_or_install_write() {
    let fx = Fx::new("tv6-binding");
    let changes = [change("Data/x.bin", &pe("kernel32.dll", &["Sleep"]))];
    let plan = fx.plan(&changes, None);
    let view = fx.view(&plan, &changes);
    let missing = nosblox_core::approval::missing(&fx.data, &plan, &view.collected.memo).unwrap();
    let digest = nosblox_core::approval::digest(&missing).unwrap();
    assert_eq!(
        digest,
        nosblox_core::approval::digest(
            &nosblox_core::approval::missing(
                &fx.data,
                &plan,
                &fx.view(&plan, &changes).collected.memo
            )
            .unwrap()
        )
        .unwrap()
    );
    let before = (listing(&fx.data), listing(&fx.game));
    let result = install_approval_checked(
        &fx.engine,
        &plan,
        &changes,
        false,
        true,
        false,
        Some(&"0".repeat(64)),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(result.unwrap_err().code, "PLAN_CHANGED");
    assert_eq!((listing(&fx.data), listing(&fx.game)), before);
    let cli = Cli::try_parse_from([
        "nosblox",
        "--data-dir",
        fx.data.to_str().unwrap(),
        "--steam-root",
        fx.root.join("steam").to_str().unwrap(),
        "install",
        "skycraft",
        "--expect-plan",
        &plan_digest(&plan).unwrap(),
        "--approve-native",
        "--yes",
        "--json",
    ])
    .unwrap();
    assert_eq!(run(cli).unwrap_err().code, "PLAN_CHANGED");
    assert_eq!((listing(&fx.data), listing(&fx.game)), before);
    // Matching consent reaches the real fixture install, then restores exactly.
    let mut memo = install_approval_checked(
        &fx.engine,
        &plan,
        &changes,
        false,
        true,
        false,
        Some(&digest),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap();
    let approved = listing(&fx.data);
    assert!(!fx.data.join("transactions").exists());
    let new_missing = nosblox_core::approval::missing(&fx.data, &plan, &memo).unwrap();
    assert!(new_missing.is_empty());
    assert_ne!(
        digest,
        nosblox_core::approval::digest(&new_missing).unwrap()
    );
    let error = install_approval_checked(
        &fx.engine,
        &plan,
        &changes,
        false,
        true,
        false,
        Some(&digest),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, "PLAN_CHANGED");
    assert_eq!(listing(&fx.data), approved);
    let fresh = nosblox_core::approval::digest(&new_missing).unwrap();
    install_approval_checked(
        &fx.engine,
        &plan,
        &changes,
        false,
        true,
        false,
        Some(&fresh),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap();
    fx.engine
        .install_with_memo(plan, &changes, &mut memo)
        .unwrap();
    fx.engine.uninstall("skycraft").unwrap();
    assert_eq!(listing(&fx.game), before.1);
}

#[test]
fn va29_store_change_after_binding_cannot_expand_the_approved_set() {
    let fx = Fx::new("tv6-binding-race");
    let changes = [
        change("a.bin", &pe("a.dll", &["f"])),
        change("b.bin", &pe("b.dll", &["g"])),
    ];
    let plan = fx.plan(&changes, None);
    let view = fx.view(&plan, &changes);
    let all = nosblox_core::approval::set(&plan, &view.collected.memo).unwrap();
    let store = TrustStore::new(&fx.data).unwrap();
    store.approve(&all[0].artifact, true).unwrap();
    let bound = nosblox_core::approval::missing(&fx.data, &plan, &view.collected.memo).unwrap();
    assert_eq!(bound.len(), 1);
    fs::remove_file(
        fx.data
            .join("approvals")
            .join(format!("{}.json", all[0].artifact.sha256)),
    )
    .unwrap();
    let error = approve_missing_output(
        &fx.engine,
        &plan,
        true,
        false,
        Some(&view),
        bound.into_iter().map(|r| r.artifact).collect(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, "APPROVAL_REQUIRED");
    assert_eq!(
        store
            .missing_approvals(&[all[0].artifact.clone()])
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .missing_approvals(&[all[1].artifact.clone()])
            .unwrap()
            .is_empty()
    );
    assert!(!fx.data.join("transactions").exists());
}

#[test]
fn va28_content_only_approval_errors_fail_closed_and_incomplete_digest_is_null() {
    let fx = Fx::new("tv6-corrupt");
    let changes = [change("x.bin", &pe("x.dll", &["f"]))];
    let archive = zip(&[("x.bin", &changes[0].bytes)]);
    let mut plan = fx.plan(&changes, Some(("SkyCraft-fixture.zip", &archive)));
    let mut view = json!({"digest": "complete", "required_approvals": {"native": []}});
    fs::create_dir(fx.data.join("approvals")).unwrap();
    fs::write(
        fx.data
            .join("approvals")
            .join(format!("{}.json", util::sha256(&changes[0].bytes))),
        b"{corrupt",
    )
    .unwrap();
    assert!(
        reports::add_plan_members(
            &mut view,
            &fx.data,
            &plan,
            core::BlocklistCheck::NotListed,
            &mut Vec::new()
        )
        .is_err()
    );
    fs::remove_dir_all(fx.data.join("approvals")).unwrap();
    plan.source_artifacts[0].sha256 = "UNRESOLVED".into();
    plan.source_artifacts[0].size = PinSize::Marker("UNRESOLVED".into());
    view["digest"] = Value::Null;
    reports::add_plan_members(
        &mut view,
        &fx.data,
        &plan,
        core::BlocklistCheck::NotListed,
        &mut Vec::new(),
    )
    .unwrap();
    assert!(view.as_object().unwrap().contains_key("approvals_digest"));
    assert!(view["approvals_digest"].is_null());
    assert_eq!(
        view["required_approvals"]["native"][0]["approval"],
        json!(["content-not-read"])
    );
}

#[test]
fn va29_revocation_invalidates_bound_consent_before_writes() {
    let fx = Fx::new("tv6-revocation-binding");
    let changes = [change("x.bin", &pe("x.dll", &["f"]))];
    let plan = fx.plan(&changes, None);
    let c = fx.view(&plan, &changes);
    let digest = nosblox_core::approval::digest(
        &nosblox_core::approval::missing(&fx.data, &plan, &c.collected.memo).unwrap(),
    )
    .unwrap();
    TrustStore::new(&fx.data)
        .unwrap()
        .blocklist_add(&util::sha256(&changes[0].bytes), "fixture")
        .unwrap();
    let before = (listing(&fx.data), listing(&fx.game));
    let error = install_approval_checked(
        &fx.engine,
        &plan,
        &changes,
        false,
        true,
        false,
        Some(&digest),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, "PLAN_CHANGED");
    assert_eq!((listing(&fx.data), listing(&fx.game)), before);
    assert_eq!(
        fx.approve(&plan, &changes, true, false).0.unwrap_err().code,
        "REVOKED_HASH"
    );
}

#[test]
fn review_empty_missing_set_has_digest_despite_uncached_stored_display() {
    let fx = Fx::new("tv6-uncached-binding");
    let changes = [change("x.bin", &pe("x.dll", &["f"]))];
    let archive = zip(&[("x.bin", &changes[0].bytes)]);
    let plan = fx.plan(&changes, Some(("SkyCraft-fixture.zip", &archive)));
    fx.approve(&plan, &changes, true, false).0.unwrap();
    fs::remove_file(fx.data.join("cache").join(util::sha256(&archive))).unwrap();
    let before = listing(&fx.data);
    let mut json =
        json!({"digest": plan_digest(&plan).unwrap(), "required_approvals": {"native": []}});
    reports::add_plan_members(
        &mut json,
        &fx.data,
        &plan,
        core::BlocklistCheck::NotListed,
        &mut Vec::new(),
    )
    .unwrap();
    assert!(
        json["required_approvals"]["native"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!json["capability_reports"].as_object().unwrap().is_empty());
    assert_eq!(
        json["approvals_digest"],
        nosblox_core::approval::digest(&[]).unwrap()
    );
    assert_eq!(listing(&fx.data), before);
}

#[test]
fn va29_digest_uses_canonical_sorted_deduplicated_missing_hashes_and_reasons() {
    let fx = Fx::new("tv6-digest-format");
    let bytes = pe("x.dll", &["f"]);
    let changes = [
        change("a.bin", &bytes),
        change("b.bin", &bytes),
        change("mods.zip", &zip(&[("a", b"text")])),
    ];
    let plan = fx.plan(&changes, None);
    let c = fx.view(&plan, &changes);
    let missing = nosblox_core::approval::missing(&fx.data, &plan, &c.collected.memo).unwrap();
    assert_eq!(missing.len(), 2);
    let mut sorted = missing.clone();
    sorted.sort_by_key(|r| r.artifact.sha256.clone());
    let native = sorted
        .iter()
        .map(|r| {
            format!(
                "{{\"sha256\":\"{}\",\"size\":{},\"approval\":{}}}",
                r.artifact.sha256,
                r.artifact.size,
                serde_json::to_string(&r.approval).unwrap()
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let exact = format!(
        "{{\"schema_version\":1,\"analyzer\":{},\"native\":[{}]}}",
        inspect::ANALYZER,
        native
    );
    let digest = nosblox_core::approval::digest(&missing).unwrap();
    assert_eq!(digest, util::sha256(exact.as_bytes()));
    let mut reversed = missing.clone();
    reversed.reverse();
    assert_eq!(digest, nosblox_core::approval::digest(&reversed).unwrap());
    reversed[0].approval = vec!["content-not-read".into()];
    assert_ne!(digest, nosblox_core::approval::digest(&reversed).unwrap());
}

// These seams exist only in the unit-test executable, are scoped to one thread,
// and admit only the registered synthetic game's exact bytes. Normal CLI builds
// have neither the seam nor an environment flag that could turn it on.
std::thread_local! {
    static RUN_FIXTURE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    static RUN_JSON: std::cell::RefCell<Option<Vec<Value>>> = const { std::cell::RefCell::new(None) };
}
pub(super) fn run_fixture_admits(path: &Path) -> bool {
    RUN_FIXTURE.with(|root| {
        root.borrow().as_ref().is_some_and(|root| {
            root == path
                && util::sha256_file(&path.join("SkyrimSE.exe"))
                    .is_ok_and(|hash| hash == util::sha256(b"synthetic executable; never launched"))
        })
    })
}
pub(super) fn capture_run_json(value: &impl serde::Serialize) -> Result<bool> {
    RUN_JSON.with(|slot| {
        let mut capture = slot.borrow_mut();
        if let Some(values) = capture.as_mut() {
            values.push(serde_json::to_value(value)?);
            return Ok(true);
        }
        Ok(false)
    })
}
struct RunScope;
impl RunScope {
    fn fixture(fx: &Fx) -> Self {
        RUN_FIXTURE.with(|slot| {
            assert!(slot.borrow().is_none());
            *slot.borrow_mut() = Some(fx.game.canonicalize().unwrap());
        });
        Self
    }
    fn call(fx: &Fx, catalog: &Path, args: &[&str]) -> Value {
        struct Capture;
        impl Drop for Capture {
            fn drop(&mut self) {
                RUN_JSON.with(|slot| *slot.borrow_mut() = None);
            }
        }
        RUN_JSON.with(|slot| {
            assert!(slot.borrow().is_none());
            *slot.borrow_mut() = Some(Vec::new());
        });
        let _capture = Capture;
        let steam = fx.root.join("steam");
        let mut argv = vec![
            "nosblox",
            "--catalog-dir",
            catalog.to_str().unwrap(),
            "--data-dir",
            fx.data.to_str().unwrap(),
            "--steam-root",
            steam.to_str().unwrap(),
        ];
        argv.extend(args);
        run(Cli::try_parse_from(argv).unwrap()).unwrap();
        RUN_JSON.with(|slot| {
            let mut values = slot.borrow_mut();
            let values = values.as_mut().unwrap();
            assert_eq!(values.len(), 1);
            values.pop().unwrap()
        })
    }
}
impl Drop for RunScope {
    fn drop(&mut self) {
        RUN_FIXTURE.with(|slot| *slot.borrow_mut() = None);
    }
}

fn run_catalog(fx: &Fx) -> (PathBuf, Vec<Change>) {
    let changes = vec![
        change("Data/x.bin", &pe("x.dll", &["f"])),
        change(
            "Data/mods.jar",
            &zip(&[("x.class", &class_referencing(&["java/net/Socket"]))]),
        ),
        change("Data/hook.js", b"plain script without marker"),
        change("Data/notes.txt", b"plain data"),
    ];
    let archive = zip(&changes
        .iter()
        .map(|c| (c.path.strip_prefix("Data/").unwrap(), c.bytes.as_slice()))
        .collect::<Vec<_>>());
    let plan = fx.plan(&changes, Some(("SkyCraft-fixture.zip", &archive)));
    let mut package: Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    package["artifacts"] = serde_json::to_value(&plan.source_artifacts).unwrap();
    package["passthrough"]["operations"] = json!([
        {"op":"require-file", "root":"game", "path":"SkyrimSE.exe", "sha256": util::sha256(b"synthetic executable; never launched")},
        {"op":"extract-to", "artifact":"skycraft", "root":"game", "destination":"Data", "members":changes.iter().map(|c| json!({"source":c.path.strip_prefix("Data/").unwrap(),"destination":c.path.strip_prefix("Data/").unwrap(),"size":c.bytes.len(),"sha256":util::sha256(&c.bytes)})).collect::<Vec<_>>()}
    ]);
    Package::from_value(package.clone()).unwrap();
    let catalog = fx.root.join("run-catalog");
    fs::create_dir_all(catalog.join("manifests")).unwrap();
    fs::write(
        catalog.join("manifests/skycraft.json"),
        serde_json::to_vec(&package).unwrap(),
    )
    .unwrap();
    fs::write(
        catalog.join("manifests/components.json"),
        b"{\"schema_version\":1,\"components\":[]}",
    )
    .unwrap();
    (catalog, changes)
}

#[test]
fn review_real_run_plan_digest_is_accepted_by_install_and_restores() {
    let fx = Fx::new("review-real-run");
    let (catalog, changes) = run_catalog(&fx);
    assert!(select_game(Some(&fx.game), fx.engine.steam_roots()).is_err());
    let _scope = RunScope::fixture(&fx);
    let baseline = listing(&fx.game);
    let before_data = listing(&fx.data);
    let plan = RunScope::call(
        &fx,
        &catalog,
        &["plan", "skycraft", "--full-baseline", "--json"],
    );
    assert_eq!(listing(&fx.data), before_data);
    assert!(
        plan["missing_components"].as_array().unwrap().is_empty(),
        "{plan}"
    );
    assert_eq!(
        plan["required_approvals"]["native"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let d = plan["digest"].as_str().unwrap();
    let a = plan["approvals_digest"].as_str().unwrap();
    let second = RunScope::call(
        &fx,
        &catalog,
        &["plan", "skycraft", "--full-baseline", "--json"],
    );
    assert_eq!(second["approvals_digest"], a);
    let installed = RunScope::call(
        &fx,
        &catalog,
        &[
            "install",
            "skycraft",
            "--full-baseline",
            "--expect-plan",
            d,
            "--expect-approvals",
            a,
            "--approve-native",
            "--yes",
            "--json",
        ],
    );
    assert_eq!(installed["state"], "deployed");
    for c in changes {
        assert_eq!(fs::read(fx.game.join(c.path)).unwrap(), c.bytes);
    }
    let restored = RunScope::call(&fx, &catalog, &["uninstall", "skycraft", "--yes", "--json"]);
    assert_eq!(restored["state"], "restored");
    fx.engine.verify("skycraft", true).unwrap();
    assert_eq!(listing(&fx.game), baseline);
}

#[test]
fn review_pre_tv6_extended_names_keep_launch_status_and_deployed_repair_floor() {
    let fx = Fx::new("review-upgrade");
    let (catalog, _) = run_catalog(&fx);
    let changes = [
        change(
            "old.jar",
            &zip(&[("x.class", &class_referencing(&["java/net/Socket"]))]),
        ),
        change("old.js", b"unmarked script"),
        change("loader.dll", b"legacy floor"),
    ];
    let plan = fx.plan(&changes, None);
    let view = fx.view(&plan, &changes);
    // Fresh installs still require both extended names, independently of the legacy floor.
    let fresh = nosblox_core::approval::missing(&fx.data, &plan, &view.collected.memo).unwrap();
    assert!(
        fresh
            .iter()
            .any(|r| r.artifact.name == "old.jar" && r.approval == ["container", "script-name"])
    );
    assert!(
        fresh
            .iter()
            .any(|r| r.artifact.name == "old.js" && r.approval == ["script-name"])
    );
    assert_eq!(
        fx.engine.install(plan.clone(), &changes).unwrap_err().code,
        "APPROVAL_REQUIRED"
    );
    fx.approve(&plan, &changes, true, false).0.unwrap();
    let deployed = fx.engine.install(plan, &changes).unwrap();
    // Recreate the exact approval-store state of a pre-TV6 deployment.
    for c in &changes[..2] {
        fs::remove_file(
            fx.data
                .join("approvals")
                .join(format!("{}.json", util::sha256(&c.bytes))),
        )
        .unwrap();
    }
    let before = listing(&fx.data);
    fx.engine.check_execution_approval(&deployed.plan).unwrap(); // the launch gate; no process is started
    fx.engine.repair("skycraft", false).unwrap();
    let _scope = RunScope::fixture(&fx);
    let status = RunScope::call(&fx, &catalog, &["status", "--json"]);
    assert_eq!(status[0]["native_approved"], true, "{status}");
    assert!(status[0]["approval_error"].is_null());
    assert_eq!(listing(&fx.data), before);
    fx.engine.uninstall("skycraft").unwrap();
}

#[test]
fn review_uncached_missing_approvals_keep_null_digest_and_download_offer() {
    let fx = Fx::new("review-download");
    let changes = [change("x.bin", &pe("x.dll", &["f"]))];
    let archive = zip(&[("x.bin", &changes[0].bytes)]);
    let plan = fx.plan(&changes, Some(("SkyCraft-fixture.zip", &archive)));
    fs::remove_file(fx.data.join("cache").join(util::sha256(&archive))).unwrap();
    let mut json =
        json!({"digest": plan_digest(&plan).unwrap(), "required_approvals": {"native": []}});
    reports::add_plan_members(
        &mut json,
        &fx.data,
        &plan,
        core::BlocklistCheck::NotListed,
        &mut Vec::new(),
    )
    .unwrap();
    assert!(
        !json["required_approvals"]["native"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(json["approvals_digest"].is_null());
}

#[test]
fn review_bound_revocation_uses_same_condition_with_or_without_approve_flag() {
    let fx = Fx::new("review-revocation-condition");
    let (catalog, _) = run_catalog(&fx);
    let _scope = RunScope::fixture(&fx);
    let plan = RunScope::call(&fx, &catalog, &["plan", "skycraft", "--json"]);
    let hash = plan["required_approvals"]["native"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["approval"] == json!(["artifact-id"]))
        .unwrap()["sha256"]
        .as_str()
        .unwrap();
    TrustStore::new(&fx.data)
        .unwrap()
        .blocklist_add(hash, "fixture")
        .unwrap();
    for approve in [false, true] {
        let steam = fx.root.join("steam");
        let mut args = vec![
            "nosblox",
            "--data-dir",
            fx.data.to_str().unwrap(),
            "--steam-root",
            steam.to_str().unwrap(),
            "--catalog-dir",
            catalog.to_str().unwrap(),
            "install",
            "skycraft",
            "--expect-plan",
            plan["digest"].as_str().unwrap(),
            "--expect-approvals",
            plan["approvals_digest"].as_str().unwrap(),
            "--yes",
            "--json",
        ];
        if approve {
            args.push("--approve-native");
        }
        assert_eq!(
            run(Cli::try_parse_from(args).unwrap()).unwrap_err().code,
            "PLAN_CHANGED"
        );
    }
}
