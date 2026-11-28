//! Portable synthetic TV6 acceptance and transaction crash matrix.
use super::*;
use crate::inspect_archive::inspect_support as support;
use crate::{approval, inspect, reports, trust::TrustStore};
use support::*;

struct Fixture {
    root: PathBuf,
    game: PathBuf,
    data: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        // Windows canonicalization adds a forbidden device prefix to Steam roots.
        let base = if cfg!(unix) {
            std::env::temp_dir().canonicalize().unwrap()
        } else {
            std::env::temp_dir()
        };
        let root = base.join(format!("nosblox-tv6-{}", util::unique_id()));
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
        fs::create_dir_all(game.join("Data")).unwrap();
        fs::write(root.join("steam/steamapps/appmanifest_489830.acf"), b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Fixture\" \"installdir\" \"FixtureSkyrim\" }").unwrap();
        fs::write(game.join("SkyrimSE.exe"), b"synthetic; never launched").unwrap();
        fs::write(game.join("Data/original.ini"), b"original").unwrap();
        let data = root.join("data");
        fs::create_dir(&data).unwrap();
        Self { root, game, data }
    }
    fn engine(&self) -> Engine {
        Engine::with_steam_roots(&self.data, vec![self.root.join("steam")]).unwrap()
    }
    fn plan(&self, changes: &[Change], kept: bool) -> Plan {
        let present = if kept {
            fs::write(self.game.join("kept.bin"), macho(true, false)).unwrap();
            vec![PresentRequirement {
                path: "kept.bin".into(),
                sha256: util::sha256(&macho(true, false)),
                component: "fixture".into(),
            }]
        } else {
            vec![]
        };
        plan_with_present(
            PlanRequest {
                package_id: "skycraft",
                package_version: "fixture",
                game_id: "skyrim-se",
                root: &self.game,
                game_executable: "SkyrimSE.exe",
                external_state: vec![],
                full_baseline: true,
            },
            changes,
            &present,
        )
        .unwrap()
    }
    fn approve(&self, plan: &Plan, changes: &[Change]) {
        let collected = reports::collect_plan(
            &self.data,
            plan,
            Some(changes),
            &reports::Options::default(),
        );
        for required in approval::set(plan, &collected.memo).unwrap() {
            TrustStore::new(&self.data)
                .unwrap()
                .approve(&required.artifact, true)
                .unwrap();
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}
fn change(path: &str, bytes: &[u8]) -> Change {
    Change {
        path: path.into(),
        bytes: bytes.to_vec(),
    }
}
fn changes() -> Vec<Change> {
    vec![
        change("Data/original.ini", b"changed"),
        change("loader.dll", b"floor text"),
        change(
            "Data/x.bin",
            &pe_importing(true, "kernel32.dll", &["Sleep"]),
        ),
        change(
            "mods.zip",
            &zip(&[(
                "mod.jar",
                &zip(&[("x.class", &class_referencing(&["java/net/Socket"]))]),
            )]),
        ),
    ]
}
fn listing(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn va26_fail_closed_table_and_plain_controls() {
    use inspect::{Analysis, Format, Reason};
    let decide =
        |bytes: &[u8]| approval::content_reasons(Some(bytes), Some(&inspect::analyze("", bytes)));
    for bytes in [
        b"DDS texture".as_slice(),
        b"",
        b"\xfa\x57\xc0\xde",
        b"plain data",
    ] {
        assert!(decide(bytes).is_empty());
    }
    assert_eq!(approval::content_reasons(None, None), ["content-not-read"]);
    for bytes in [
        pe_importing(true, "x.dll", &["f"]),
        class_referencing(&[]),
        macho(true, false),
        b"\x7fELF".to_vec(),
    ] {
        let r = inspect::analyze("", &bytes);
        for analysis in [Analysis::Full, Analysis::Partial, Analysis::None] {
            let mut r = r.clone();
            r.analysis = analysis;
            let expected = if analysis == Analysis::Full {
                vec!["native-code"]
            } else {
                vec!["native-code", "partial-analysis"]
            };
            assert_eq!(approval::content_reasons(Some(&bytes), Some(&r)), expected);
        }
    }
    for bytes in [
        zip(&[("x", b"text")]),
        seven_stored(&seven_blocks(&[("x", b"text")])).bytes,
    ] {
        let mut r = inspect::analyze("", &bytes);
        for analysis in [Analysis::Full, Analysis::Partial, Analysis::None] {
            r.analysis = analysis;
            for reason in [None, Some(Reason::Bounds), Some(Reason::Malformed)] {
                r.reason = reason;
                assert_eq!(
                    approval::content_reasons(Some(&bytes), Some(&r)),
                    ["container"]
                );
            }
        }
        let mut no_members = r.clone();
        no_members.members = None;
        assert_eq!(
            approval::content_reasons(Some(&bytes), Some(&no_members)),
            ["container"]
        );
        r.format = Format::Unknown;
        assert!(r.members.is_some());
        assert_eq!(
            approval::content_reasons(Some(&bytes), Some(&r)),
            ["container"]
        );
    }
    for bytes in [b"MZbroken".as_slice(), b"#!/bin/sh"] {
        assert_eq!(decide(bytes), ["native-code"]);
    }
    let mut tar = vec![0; 262];
    tar[257..].copy_from_slice(b"ustar");
    for bytes in [
        b"\x1f\x8b".as_slice(),
        b"MSCF",
        b"Rar!\x1a\x07",
        b"BSA\0",
        &tar,
    ] {
        assert_eq!(decide(bytes), ["container"]);
    }
    let plain = b"DDS data";
    for field in ["schema", "analyzer", "too-large", "unexpected"] {
        let mut r = inspect::analyze("", plain);
        match field {
            "schema" => r.schema_version += 1,
            "analyzer" => r.analyzer += 1,
            "too-large" => r.reason = Some(Reason::TooLarge),
            _ => r.analysis = Analysis::Partial,
        }
        assert_eq!(
            approval::content_reasons(Some(plain), Some(&r)),
            ["content-not-read"]
        );
    }
    let mut over_cap = inspect::analyze("", &pe_importing(true, "x.dll", &["f"]));
    over_cap.reason = Some(Reason::TooLarge);
    assert_eq!(
        approval::content_reasons(Some(b"MZ"), Some(&over_cap)),
        ["content-not-read"]
    );
    let f = Fixture::new();
    let plan = f.plan(&[change("empty.bin", b"")], false);
    assert!(
        approval::set(&plan, &approval::Memo::default())
            .unwrap()
            .is_empty()
    );
    let mut wrong = plan.clone();
    wrong.writes[0].post_sha256 = util::sha256(b"x");
    assert_eq!(
        approval::set(&wrong, &approval::Memo::default()).unwrap()[0].approval,
        ["content-not-read"]
    );
    let mut wrong = plan.clone();
    wrong.writes[0].size = 1;
    assert_eq!(
        approval::set(&wrong, &approval::Memo::default()).unwrap()[0].approval,
        ["content-not-read"]
    );
}

#[test]
fn va27_every_container_at_layers_one_and_four_and_name_controls() {
    let f = Fixture::new();
    for payload in [
        macho(true, false),
        b"\x7fELF".to_vec(),
        b"\x1f\x8bopaque".to_vec(),
        b"text only".to_vec(),
    ] {
        for kind in ["zip", "jar", "7z"] {
            for depth in [1, 4] {
                let mut bytes = payload.clone();
                for _ in 0..depth {
                    bytes = if kind == "7z" {
                        seven_stored(&seven_blocks(&[("x", &bytes)])).bytes
                    } else {
                        zip(&[("x", &bytes)])
                    };
                }
                let changes = [
                    change(&format!("x.{kind}"), &bytes),
                    change("x.dat", &bytes),
                    change("fake.zip", b"plain text"),
                    change("x.txt", b"text"),
                ];
                let plan = f.plan(&changes, false);
                let c = reports::collect_plan(
                    &f.data,
                    &plan,
                    Some(&changes),
                    &reports::Options::default(),
                );
                let set = approval::set(&plan, &c.memo).unwrap();
                assert_eq!(
                    set.iter()
                        .map(|r| r.artifact.name.as_str())
                        .collect::<Vec<_>>(),
                    [format!("x.{kind}"), "x.dat".into()]
                );
                assert_eq!(
                    approval::content_reasons(Some(&bytes), Some(&inspect::analyze("", &bytes))),
                    ["container"]
                );
                assert_eq!(set[1].approval, ["container"]);
                assert_eq!(
                    set[0].approval,
                    if kind == "jar" {
                        vec!["container", "script-name"]
                    } else {
                        vec!["container"]
                    }
                );
                assert_eq!(c.slots.len(), 2);
            }
        }
    }
}

#[test]
fn va30_floor_is_never_removed_and_approved_control() {
    let f = Fixture::new();
    let mut names = vec!["x.dll".to_owned(), "X.ASI".into(), "x.exe".into()];
    names.extend(
        crate::ports::release::NATIVE_SUFFIXES
            .iter()
            .chain(crate::catalog::SCRIPT_SUFFIXES.iter())
            .map(|s| format!("file{s}")),
    );
    for name in names {
        let changes = [change(&name, b"plain text")];
        let plan = f.plan(&changes, false);
        let c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
        assert_eq!(
            approval::missing(&f.data, &plan, &c.memo).unwrap().len(),
            1,
            "{name}"
        );
        f.approve(&plan, &changes);
        assert!(
            approval::missing(&f.data, &plan, &c.memo)
                .unwrap()
                .is_empty()
        );
        fs::remove_dir_all(f.data.join("approvals")).unwrap();
    }
}

#[test]
fn va32_memo_is_shared_by_reports_set_and_engine() {
    let f = Fixture::new();
    let bytes = pe_importing(true, "x.dll", &["f"]);
    let changes = [change("a.bin", &bytes), change("b.bin", &bytes)];
    let plan = f.plan(&changes, false);
    let mut c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
    assert_eq!(c.memo.analyses(), 1);
    assert_eq!(approval::set(&plan, &c.memo).unwrap().len(), 2);
    f.approve(&plan, &changes);
    f.engine()
        .install_with_memo(plan, &changes, &mut c.memo)
        .unwrap();
    assert_eq!(c.memo.analyses(), 1);
    let other = pe_importing(true, "other.dll", &["g"]);
    c.memo.analyze(&other, &inspect::Limits::default());
    assert_eq!(c.memo.analyses(), 2);
    f.engine().uninstall("skycraft").unwrap();
}

#[test]
fn va31_revocation_blocks_execution_but_not_uninstall_or_rollback() {
    for rollback in [false, true] {
        let f = Fixture::new();
        let changes = changes();
        let plan = f.plan(&changes, false);
        f.approve(&plan, &changes);
        let baseline = listing(&f.game);
        let engine = f.engine();
        let ledger = engine.install(plan, &changes).unwrap();
        let hash = util::sha256(&changes[2].bytes);
        TrustStore::new(&f.data)
            .unwrap()
            .blocklist_add(&hash, "fixture revocation")
            .unwrap();
        assert_eq!(
            engine
                .check_execution_approval(&ledger.plan)
                .unwrap_err()
                .code,
            "REVOKED_HASH"
        );
        if rollback {
            engine.repair("skycraft", true).unwrap();
        } else {
            engine.uninstall("skycraft").unwrap();
        }
        assert_eq!(listing(&f.game), baseline);
    }
}

#[test]
fn va31_fault_at_every_step_with_content_and_kept_files() {
    let mut crashes = 0usize;
    let mut refused = 0usize;
    for kept in [false, true] {
        for restore in [false, true] {
            let f = Fixture::new();
            let changes = changes();
            let plan = f.plan(&changes, kept);
            f.approve(&plan, &changes);
            let engine = f.engine();
            let mut labels = Vec::new();
            if restore {
                engine.install(plan, &changes).unwrap();
                engine
                    .restore(&mut engine.load("skycraft").unwrap(), false, &mut |s| {
                        labels.push(s.to_owned());
                        Ok(())
                    })
                    .unwrap();
            } else {
                engine
                    .install_inner_memo(
                        plan,
                        &changes,
                        &mut |s| {
                            labels.push(s.to_owned());
                            Ok(())
                        },
                        &mut approval::Memo::default(),
                    )
                    .unwrap();
            }
            assert!(labels.len() > 40);
            println!(
                "TV6 kept={kept} restore={restore}: {} crash points",
                labels.len()
            );
            for deleted in [false, true] {
                if restore && deleted {
                    continue;
                }
                for (fault, label) in labels.iter().enumerate() {
                    let f = Fixture::new();
                    let changes = changes.clone();
                    let plan = f.plan(&changes, kept);
                    f.approve(&plan, &changes);
                    let baseline = listing(&f.game);
                    let engine = f.engine();
                    if restore {
                        engine.install(plan.clone(), &changes).unwrap();
                    }
                    let status = std::process::Command::new(std::env::current_exe().unwrap())
                        .args(["--exact", "deploy::tv6_tests::crash_child", "--ignored"])
                        .env("NOSBLOX_TV6_ROOT", &f.root)
                        .env("NOSBLOX_TV6_PLAN", serde_json::to_string(&plan).unwrap())
                        .env("NOSBLOX_TV6_FAULT", fault.to_string())
                        .env("NOSBLOX_TV6_RESTORE", if restore { "1" } else { "0" })
                        .stdout(std::process::Stdio::null())
                        .status()
                        .unwrap();
                    assert_eq!(status.code(), Some(81), "{fault}: {label}");
                    crashes += 1;
                    if deleted && engine.load("skycraft").unwrap().state != State::Deployed {
                        refused += 1;
                        for c in &changes[2..] {
                            fs::remove_file(
                                f.data
                                    .join("approvals")
                                    .join(format!("{}.json", util::sha256(&c.bytes))),
                            )
                            .unwrap();
                        }
                        if kept {
                            fs::remove_file(
                                f.data
                                    .join("approvals")
                                    .join(format!("{}.json", util::sha256(&macho(true, false)))),
                            )
                            .unwrap();
                        }
                        let before_game = listing(&f.game);
                        let before_data = listing(&f.data);
                        let error = engine.repair("skycraft", false).unwrap_err();
                        assert_eq!(error.code, "APPROVAL_REQUIRED", "{label}");
                        assert!(error.message.contains("nosblox repair skycraft --rollback"));
                        assert_eq!(listing(&f.game), before_game);
                        assert_eq!(listing(&f.data), before_data);
                        engine.repair("skycraft", true).unwrap();
                        assert_eq!(listing(&f.game), baseline);
                    } else {
                        let recovered = engine.repair("skycraft", false).unwrap();
                        if recovered.state == State::Deployed {
                            for c in &changes {
                                assert_eq!(fs::read(f.game.join(&c.path)).unwrap(), c.bytes);
                            }
                            engine.uninstall("skycraft").unwrap();
                        }
                        assert_eq!(listing(&f.game), baseline);
                    }
                    engine.verify("skycraft", true).unwrap();
                }
            }
        }
    }
    println!(
        "TV6 crash matrix: {crashes} crashed processes, {refused} forward repairs refused without writes"
    );
}

#[test]
#[ignore = "TV6 crash matrix child only"]
fn crash_child() {
    let root = PathBuf::from(std::env::var_os("NOSBLOX_TV6_ROOT").unwrap());
    let f = Fixture {
        game: root.join("steam/steamapps/common/FixtureSkyrim"),
        data: root.join("data"),
        root,
    };
    let plan: Plan = serde_json::from_str(&std::env::var("NOSBLOX_TV6_PLAN").unwrap()).unwrap();
    let fault: usize = std::env::var("NOSBLOX_TV6_FAULT").unwrap().parse().unwrap();
    let mut index = 0;
    let mut hook = |_: &str| {
        if index == fault {
            std::process::exit(81);
        }
        index += 1;
        Ok(())
    };
    let engine = f.engine();
    if std::env::var("NOSBLOX_TV6_RESTORE").unwrap() == "1" {
        engine
            .restore(&mut engine.load("skycraft").unwrap(), false, &mut hook)
            .unwrap();
    } else {
        engine
            .install_inner_memo(plan, &changes(), &mut hook, &mut approval::Memo::default())
            .unwrap();
    }
    panic!("crash point not reached");
}

#[test]
#[ignore = "Windows coordinator: read-only real archive via NOSBLOX_TEST_SKYCRAFT_ARCHIVE"]
fn va33_real_skycraft_archive_approval_measurement() {
    let path = PathBuf::from(
        std::env::var_os("NOSBLOX_TEST_SKYCRAFT_ARCHIVE")
            .expect("set NOSBLOX_TEST_SKYCRAFT_ARCHIVE"),
    );
    let bytes = fs::read(path).unwrap();
    assert_eq!(
        util::sha256(&bytes),
        "1133ecde384d70d5261cbc9ba149bc7b544e1653b78846a1623b56241bb392c3"
    );
    let members =
        crate::components::read_archive_bytes(&bytes, crate::components::ArchiveFormat::Zip)
            .unwrap();
    let package: crate::catalog::Package =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("../../../manifests/skycraft.json")).unwrap();
    let op = raw["passthrough"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["op"] == "extract-to" && op["artifact"] == "skycraft")
        .unwrap();
    let changes: Vec<_> = op["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let member = members
                .iter()
                .find(|v| v.path == m["source"].as_str().unwrap())
                .unwrap();
            assert_eq!(member.sha256, m["sha256"].as_str().unwrap());
            change(
                &format!("Data/{}", m["destination"].as_str().unwrap()),
                &member.bytes,
            )
        })
        .collect();
    let f = Fixture::new();
    let mut plan = f.plan(&changes, false);
    plan.source_artifacts = vec![package.artifacts[0].clone()];
    let c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
    let set = approval::set(&plan, &c.memo).unwrap();
    println!("{}", serde_json::to_string_pretty(&set).unwrap());
    assert_eq!(set[0].approval, ["artifact-id"]);
    assert!(set.iter().any(
        |r| r.artifact.name.ends_with("SkyCraft-Minecraft.zip") && r.approval == ["container"]
    ));
}

#[test]
fn va26_unread_missing_mismatched_and_over_cap_bytes_need_consent() {
    let f = Fixture::new();
    let bytes = pe_importing(true, "x.dll", &["f"]);
    let changes = [change("x.bin", &bytes)];
    let plan = f.plan(&changes, true);
    for held in [
        None,
        Some(Vec::new()),
        Some(vec![change("x.bin", b"wrong")]),
    ] {
        let c = reports::collect_plan(
            &f.data,
            &plan,
            held.as_deref(),
            &reports::Options::default(),
        );
        let set = approval::set(&plan, &c.memo).unwrap();
        assert_eq!(set[0].approval, ["content-not-read"]);
    }
    let options = reports::Options {
        file_cap: 1,
        ..Default::default()
    };
    let c = reports::collect_plan(&f.data, &plan, Some(&changes), &options);
    assert_eq!(
        approval::set(&plan, &c.memo).unwrap()[1].approval,
        ["content-not-read"]
    );
    assert_eq!(
        c.reports[&util::sha256(&macho(true, false))].reason,
        Some(inspect::Reason::TooLarge)
    );
    let mut member = entry("huge.bin", b"tiny");
    member.declared_size = Some((crate::components::MAX_FILE_BYTES + 1).try_into().unwrap());
    assert!(
        crate::components::read_archive_bytes(
            &zip_entries(&[member], 0),
            crate::components::ArchiveFormat::Zip
        )
        .is_err()
    );
}

#[test]
fn va31_each_content_approval_is_required_from_durable_images_including_kept() {
    for target in ["Data/x.bin", "mods.zip", "kept.bin"] {
        let f = Fixture::new();
        let changes = changes();
        let plan = f.plan(&changes, true);
        f.approve(&plan, &changes);
        let engine = f.engine();
        let result = engine.install_inner_memo(
            plan.clone(),
            &changes,
            &mut |step| {
                if step == "journal.planned.after" {
                    return Err(Error::new("TV6_CRASH", "fixture"));
                }
                Ok(())
            },
            &mut approval::Memo::default(),
        );
        assert_eq!(result.unwrap_err().code, "TV6_CRASH");
        let file = plan_files(&plan).find(|file| file.path == target).unwrap();
        fs::remove_file(
            f.data
                .join("approvals")
                .join(format!("{}.json", file.sha256)),
        )
        .unwrap();
        // A fake stored report cannot replace either post-images or kept bytes.
        let mut planted = inspect::analyze("", b"plain data");
        planted.sha256 = file.sha256.into();
        planted.size = file.size;
        reports::ReportStore::new(&f.data)
            .unwrap()
            .write(&planted)
            .unwrap();
        let before = (listing(&f.data), listing(&f.game));
        let error = engine.repair("skycraft", false).unwrap_err();
        assert_eq!(error.code, "APPROVAL_REQUIRED", "{target}");
        assert!(error.message.contains("--rollback"));
        assert_eq!((listing(&f.data), listing(&f.game)), before);
        engine.repair("skycraft", true).unwrap();
        engine.verify("skycraft", true).unwrap();
    }
}

#[test]
fn review_kept_drift_precedes_any_approval_decision() {
    let f = Fixture::new();
    let changes = changes();
    let plan = f.plan(&changes, true);
    fs::write(f.game.join("kept.bin"), b"changed kept bytes").unwrap();
    let before = listing(&f.game);
    assert_eq!(
        f.engine().install(plan, &changes).unwrap_err().code,
        "PLAN_DRIFT"
    );
    assert_eq!(listing(&f.game), before);
    assert!(!f.data.join("approvals").exists());
    assert!(!f.data.join("transactions").exists());
    assert!(f.engine().load("skycraft").is_err());
}

#[test]
fn review_named_content_reasons_and_extended_pinned_empty_exemption() {
    let f = Fixture::new();
    let changes = [
        change("mods.jar", &zip(&[("x.class", &class_referencing(&[]))])),
        change("script.js", b"#!script"),
        change("native.dll", &pe_importing(true, "x.dll", &["f"])),
    ];
    let plan = f.plan(&changes, false);
    let c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
    let set = approval::set(&plan, &c.memo).unwrap();
    assert_eq!(set[0].approval, ["container", "script-name"]);
    assert_eq!(set[1].approval, ["native-code", "script-name"]);
    assert_eq!(set[2].approval, ["native-code", "native-name"]);
    for suffix in crate::ports::release::NATIVE_SUFFIXES
        .iter()
        .chain(crate::catalog::SCRIPT_SUFFIXES.iter())
    {
        let name = format!("empty{suffix}");
        let changes = [change(&name, b"")];
        let plan = f.plan(&changes, false);
        let c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
        let set = approval::set(&plan, &c.memo).unwrap();
        if approval::legacy_native_name(&name) {
            assert_eq!(set[0].approval, ["native-name"]);
        } else {
            assert!(set.is_empty(), "{name}");
        }
    }
    #[cfg(windows)]
    assert!(
        !f.engine().steam_roots()[0]
            .to_string_lossy()
            .starts_with(r"\\?\")
    );
}

#[test]
fn review_fresh_extended_names_require_consent() {
    let f = Fixture::new();
    // Both are plain by content; only the install/forward-repair name extension catches them.
    let changes = [
        change("script.js", b"unmarked script"),
        change("named.jar", b"plain text"),
    ];
    let plan = f.plan(&changes, false);
    let c = reports::collect_plan(&f.data, &plan, Some(&changes), &reports::Options::default());
    let missing = approval::missing(&f.data, &plan, &c.memo).unwrap();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().all(|r| r.approval == ["script-name"]));
    assert_eq!(
        f.engine().install(plan, &changes).unwrap_err().code,
        "APPROVAL_REQUIRED"
    );
    assert!(!f.data.join("transactions").exists());
}
