use super::*;
#[cfg(windows)]
use std::process::Command;
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn catalog_platforms_match_only_the_current_pinned_version() {
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let catalog = nosblox_core::hub::Catalog::load(&repository)
        .unwrap()
        .unwrap();
    let manifest = |id: &str| {
        let version = &catalog.entry(id).unwrap().current().unwrap().version;
        serde_json::json!({"id": id, "version": version})
    };
    let mut manifests = [
        manifest("skycraft"),
        manifest("bo2rust"),
        serde_json::json!({"id": "bo2rust", "version": "old", "listedPlatforms": ["windows"]}),
        serde_json::json!({"id": "unlisted", "version": "1.0", "listedPlatforms": ["macos"]}),
    ];
    attach_listed_platforms(&mut manifests, Some(&catalog));
    assert_eq!(manifests[0]["listedPlatforms"], serde_json::json!(["windows"]));
    assert_eq!(manifests[1]["listedPlatforms"], serde_json::json!(["windows", "macos"]));
    assert!(manifests[2].get("listedPlatforms").is_none());
    assert!(manifests[3].get("listedPlatforms").is_none());
    attach_listed_platforms(&mut manifests, None);
    assert!(manifests.iter().all(|item| item.get("listedPlatforms").is_none()));
}
#[test]
fn ordinary_launch_keeps_the_managed_passthrough_gate() {
    assert_eq!(
        confirmed_args("launch", "skycraft".into(), true).unwrap(),
        ["launch", "skycraft", "--yes", "--json"].map(OsString::from),
    );
    for id in [
        "bo2rust",
        "openttd",
        "unknown",
        "",
        "SkyCraft",
        "--yes",
        "skycraft --yes",
        "x/skycraft",
    ] {
        assert!(
            confirmed_args("launch", id.into(), true)
                .unwrap_err()
                .starts_with("UNSUPPORTED_PACKAGE:"),
            "{id:?}",
        );
    }
    assert!(confirmed_args("launch", "skycraft".into(), false)
        .unwrap_err()
        .starts_with("CONFIRMATION_REQUIRED:"),);
}

/// Parses JSON text into Tauri's own serde_json value, named by inference as the
/// bridge does, so the desktop crate needs no direct serde_json dependency.
macro_rules! json_value {
    ($text:expr) => {{
        let InvokeBody::Json(value) = InvokeBody::default() else {
            unreachable!("InvokeBody defaults to JSON")
        };
        infer_json(
            value,
            InvokeResponseBody::Json($text).deserialize().unwrap(),
        )
    }};
}
/// The manually acquired components whose pins Emma recorded.
const MANUAL: [&str; 2] = ["skse64", "address-library"];
struct Fixture {
    root: PathBuf,
    game: PathBuf,
    bridge: CliBridge,
}
impl Fixture {
    fn new() -> Self {
        // Parallel tests can read the same clock value; the counter keeps names apart.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "nosblox-desktop-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let steam = root.join("steam");
        let data = root.join("data");
        let game = steam.join("steamapps/common/FixtureSkyrim");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir(&data).unwrap();
        fs::write(steam.join("steamapps/appmanifest_489830.acf"), b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }").unwrap();
        fs::write(
            game.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        fs::write(game.join("original.ini"), b"original settings").unwrap();
        let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let bridge = CliBridge {
            binary: crate::bridge::fixture_cli(&repository),
            catalog: repository,
            steam: Some(steam),
            data: Some(data),
            op: None,
        };
        assert!(bridge.binary.is_file(), "Build the root CLI offline first");
        Self { root, game, bridge }
    }
    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.bridge.run(args.iter().map(OsString::from).collect())
    }
    /// `plan --json` through `bridge`: a structured preview of the fixture with no
    /// installable digest. Returns its missing requirements.
    #[cfg(windows)]
    fn preview(&self, bridge: &CliBridge) -> Vec<String> {
        let text = bridge
            .run(["plan", "skycraft", "--json"].map(OsString::from).to_vec())
            .unwrap();
        let preview = json_value!(text);
        assert!(preview["digest"].is_null(), "{preview}");
        assert_eq!(
            Path::new(preview["game_root"].as_str().unwrap()),
            self.game.canonicalize().unwrap()
        );
        assert_eq!(
            preview["required_approvals"]["download"][0]["filename"],
            "SkyCraft-0.1.2.zip"
        );
        let missing: Vec<String> = preview["missing_components"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry.as_str().unwrap().to_owned())
            .collect();
        // The synthetic SkyrimSE.exe never matches the registry's measured fingerprint.
        assert!(
            missing[0].starts_with("UNSUPPORTED_RUNTIME:"),
            "{missing:?}"
        );
        self.assert_untouched();
        missing
    }
    /// Even with every approval flag, a wrong confirmation digest refuses before any
    /// acquisition, approval or game write.
    #[cfg(windows)]
    fn refuse_wrong_digest(&self, bridge: &CliBridge) {
        let wrong = "0".repeat(64);
        let error = bridge
            .run(
                [
                    "install",
                    "skycraft",
                    "--json",
                    "--yes",
                    "--approve-download",
                    "--approve-native",
                    "--expect-plan",
                    &wrong,
                    "--expect-approvals",
                    &wrong,
                ]
                .map(OsString::from)
                .to_vec(),
            )
            .unwrap_err();
        assert!(error.contains("PLAN_CHANGED"), "{error}");
        assert!(error.contains("CLI exit 1"), "{error}");
        self.assert_untouched();
    }
    /// The data directory is empty and the fixture game tree is unchanged.
    fn assert_untouched(&self) {
        let mut names: Vec<_> = fs::read_dir(&self.game)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["SkyrimSE.exe", "original.ini"]);
        assert_eq!(
            fs::read(self.game.join("original.ini")).unwrap(),
            b"original settings"
        );
        // Besides the CLI's own diagnostics (`diagnostics/cli.jsonl`, every run).
        assert_eq!(
            crate::ports::tests::written(self.bridge.data.as_ref().unwrap()),
            0
        );
    }
    /// Temporary catalog derived from the repository manifests with both manual
    /// components returned to their pre-acquisition shape, as the CLI tests derive it:
    /// UNRESOLVED registry pin and package artifact, and neither the component
    /// operations nor the provenance entries that establishing a pin records.
    #[cfg(windows)]
    fn unpinned_catalog(&self) -> PathBuf {
        let manifests = self.bridge.catalog.join("manifests");
        let read = |name: &str| fs::read_to_string(manifests.join(name)).unwrap();
        let mut components = json_value!(read("components.json"));
        let mut package = json_value!(read("skycraft.json"));
        let mut sources = Vec::new();
        for id in MANUAL {
            let record = components["components"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|record| record["id"] == id)
                .unwrap();
            let artifact = package["artifacts"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|artifact| artifact["id"] == id)
                .unwrap();
            assert_eq!(artifact["acquisition"], "manual");
            for field in ["filename", "size", "sha256"] {
                record["pin"][field] = "UNRESOLVED".into();
                artifact[field] = "UNRESOLVED".into();
            }
            record["pin"]["provenance"].take();
            sources.push(artifact["source_url"].clone());
        }
        package["passthrough"]["operations"]
            .as_array_mut()
            .unwrap()
            .retain(|operation| !MANUAL.iter().any(|id| operation["artifact"] == *id));
        package["provenance"]
            .as_array_mut()
            .unwrap()
            .retain(|entry| !sources.contains(&entry["source_url"]));
        let catalog = self.root.join("unpinned-catalog");
        fs::create_dir_all(catalog.join("manifests")).unwrap();
        fs::write(
            catalog.join("manifests/components.json"),
            components.to_string(),
        )
        .unwrap();
        fs::write(catalog.join("manifests/skycraft.json"), package.to_string()).unwrap();
        catalog
    }
    #[cfg(windows)]
    fn seed(&self) {
        // Production admission deliberately rejects synthetic executable fingerprints.
        // Seed via the already-built core fixture engine, then test the real CLI
        // restore path through the host. No test admission switch ships in the CLI.
        let source = self.root.join("seed.rs");
        fs::write(&source, r#"
extern crate nosblox_core;
use nosblox_core::{deploy::{self, Change, Engine, PlanRequest}, trust::TrustStore};
use std::path::PathBuf;
fn main() {
 let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
 let changes = vec![Change { path: "original.ini".into(), bytes: b"replacement".to_vec() }, Change { path: "skse64_loader.exe".into(), bytes: b"synthetic loader; never launched".to_vec() }];
 let plan = deploy::plan(PlanRequest { package_id:"skycraft", package_version:"fixture", game_id:"skyrim-se", root:&args[0], game_executable:"SkyrimSE.exe", external_state:vec!["worlds preserved".into()], full_baseline:true }, &changes).unwrap();
 let store = TrustStore::new(&args[1]).unwrap();
 let collected = nosblox_core::reports::collect_plan(&args[1], &plan, Some(&changes), &nosblox_core::reports::Options::default());
 for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() { store.approve(&required.artifact, true).unwrap(); }
 let engine = Engine::with_steam_roots(&args[1], vec![args[2].clone()]).unwrap();
 engine.install(plan, &changes).unwrap(); engine.verify("skycraft", true).unwrap();
}
"#).unwrap();
        let deps = self.bridge.binary.with_file_name("deps");
        let library = fs::read_dir(&deps)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("libnosblox_core-")
                    && p.extension().is_some_and(|e| e == "rlib")
            })
            // Several builds can leave stale rlibs; link the most recent one.
            .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .expect("root core rlib from cargo build");
        let binary = self
            .root
            .join(if cfg!(windows) { "seed.exe" } else { "seed" });
        let mut compiler = Command::new("rustc");
        // Cargo's native link-search metadata is required for cached Windows libs.
        for entry in fs::read_dir(self.bridge.binary.with_file_name("build")).unwrap() {
            let entry = entry.unwrap();
            // Tauri's app build provides a placeholder msvcrt.lib. The standalone
            // core helper uses the normal MSVC runtime.
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(concat!(env!("CARGO_PKG_NAME"), "-"))
            {
                continue;
            }
            if let Ok(output) = fs::read_to_string(entry.path().join("output")) {
                for line in output.lines() {
                    if let Some(search) = line.strip_prefix("cargo:rustc-link-search=") {
                        compiler.arg("-L").arg(search);
                    }
                }
            }
        }
        let output = compiler
            .args(["--edition=2024", "--crate-name=desktop_fixture_seed"])
            .arg(&source)
            .arg("-L")
            .arg(format!("dependency={}", deps.display()))
            .arg("--extern")
            .arg(format!("nosblox_core={}", library.display()))
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = Command::new(binary)
            .arg(&self.game)
            .arg(self.bridge.data.as_ref().unwrap())
            .arg(self.bridge.steam.as_ref().unwrap())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root)
            .unwrap_or_else(|e| panic!("Fixture cleanup failed: {}: {e}", self.root.display()));
    }
}
#[test]
#[cfg(windows)]
fn fixture_detect_plan_and_digest_refusal_through_real_cli() {
    let f = Fixture::new();
    assert!(f.run(&["games"]).unwrap().contains("skyrim-se"));
    // Repository catalog with Emma's recorded pins: the preview asks for the user's
    // original files and the archives that enumerate the reviewed component
    // operations; no pin is reported unresolved.
    let missing = f.preview(&f.bridge);
    for id in MANUAL {
        let manual = format!("{id}: check the original manual file");
        assert!(missing.contains(&manual), "{missing:?}");
        let enumerate = format!("{id}: archive required to enumerate ");
        assert!(
            missing.iter().any(|m| m.starts_with(&enumerate)),
            "{missing:?}"
        );
    }
    assert!(
        !missing.iter().any(|m| m.contains("pin unresolved")),
        "{missing:?}"
    );
    f.refuse_wrong_digest(&f.bridge);
}
#[test]
#[cfg(windows)]
fn fixture_plan_shows_unresolved_pins_and_refuses_install_through_real_cli() {
    let f = Fixture::new();
    let bridge = CliBridge {
        catalog: f.unpinned_catalog(),
        ..f.bridge.clone()
    };
    let missing = f.preview(&bridge);
    for id in MANUAL {
        let unresolved = format!("{id}: pin unresolved; establish separately with Emma");
        assert!(missing.contains(&unresolved), "{missing:?}");
    }
    f.refuse_wrong_digest(&bridge);
}
#[test]
#[cfg(windows)]
fn fixture_status_verify_restore_roundtrip_through_real_cli() {
    let f = Fixture::new();
    f.seed();
    assert!(f.run(&["status", "--json"]).unwrap().contains("deployed"));
    assert!(f.run(&["verify", "skycraft"]).unwrap().contains("deployed"));
    assert!(f
        .run(&["uninstall", "skycraft", "--yes", "--json"])
        .unwrap()
        .contains("restored"));
    assert!(f
        .run(&["verify", "skycraft", "--full"])
        .unwrap()
        .contains("restored"));
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    assert!(!f.game.join(".nosblox-owner.json").exists());
}
#[test]
#[cfg(windows)]
fn fixture_launch_json_blocks_drift_without_spawning() {
    let f = Fixture::new();
    f.seed();
    fs::write(f.game.join("SkyrimSE.exe"), b"changed synthetic bytes").unwrap();
    assert!(f
        .run(&["launch", "skycraft", "--yes", "--json"])
        .unwrap_err()
        .contains("VERSION_MISMATCH"));
    assert!(!f.bridge.data.as_ref().unwrap().join("sessions").exists());
}
/// HX14: the Updates view reads `updates --json` only. Its arguments carry no package,
/// no `--yes` and no approval flag, and the command is registered.
#[test]
fn updates_reads_exactly_the_updates_json_and_is_registered() {
    assert_eq!(
        updates_args(),
        vec![OsString::from("updates"), "--json".into()]
    );
    assert!(include_str!("main.rs").contains("bridge::updates_list,"));
}
/// HX14 through the real CLI: nothing installed lists no items; a deployed fixture
/// (a version the catalog does not pin) is `installed-pin-unknown` with no steps, and
/// reading it writes nothing to the game folder.
#[test]
#[cfg(windows)]
fn fixture_updates_lists_installed_entries_through_real_cli() {
    let f = Fixture::new();
    let empty = json_value!(f.bridge.run(updates_args()).unwrap());
    assert_eq!(empty["schema"], "nosblox-updates/v1");
    assert_eq!(empty["items"].as_array().map(Vec::len), Some(0));
    f.seed();
    let before = fs::read(f.game.join("original.ini")).unwrap();
    let value = json_value!(f.bridge.run(updates_args()).unwrap());
    let item = &value["items"][0];
    assert_eq!(item["entry"], "skycraft", "{value}");
    assert_eq!(item["status"], "installed-pin-unknown", "{item}");
    assert_eq!(item["current_pin"]["version"], "0.1.2", "{item}");
    assert_eq!(item["steps"].as_array().map(Vec::len), Some(0), "{item}");
    assert_eq!(fs::read(f.game.join("original.ini")).unwrap(), before);
}
/// HX14 error path: a catalog the CLI cannot read is an error with the CLI's text,
/// never an empty list.
#[test]
#[cfg(windows)]
fn fixture_updates_reports_an_unreadable_catalog_through_real_cli() {
    let f = Fixture::new();
    let catalog = f.root.join("broken-catalog");
    fs::create_dir_all(catalog.join("registry")).unwrap();
    fs::write(catalog.join("registry/catalog"), b"not a folder").unwrap();
    let bridge = CliBridge {
        catalog,
        ..f.bridge.clone()
    };
    let error = bridge.run(updates_args()).unwrap_err();
    assert!(
        error.contains("registry/catalog must be a folder"),
        "{error}"
    );
    assert!(error.contains("(CLI exit "), "{error}");
}
#[test]
fn argument_admission_requires_confirmation_and_only_skycraft() {
    assert!(confirmed_args("install", "skycraft".into(), false).is_err());
    assert!(confirmed_args("launch", "skycraft".into(), false).is_err());
    assert!(confirmed_args("uninstall", "skycraft".into(), false).is_err());
    assert!(package_args("launch", "bo2rust".into()).is_err());
    let args = confirmed_args("install", "skycraft".into(), true).unwrap();
    assert_eq!(
        args,
        vec![
            OsString::from("install"),
            "skycraft".into(),
            "--yes".into(),
            "--json".into()
        ]
    );
}
/// VA18, bridge part: the download step is its own command with exactly the 2.7
/// arguments. It never carries `--yes` or `--approve-native`, whatever it is sent.
#[test]
fn fetch_builds_exactly_the_download_step_arguments() {
    let digest = "0123456789abcdef".repeat(4);
    let built = fetch_args("skycraft".into(), digest.clone(), true).unwrap();
    let expected: Vec<OsString> = [
        "fetch",
        "skycraft",
        "--expect-plan",
        digest.as_str(),
        "--approve-download",
        "--json",
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(built, expected);
    for forbidden in ["--yes", "--approve-native", "install", "--game-dir"] {
        assert!(!built.iter().any(|arg| arg == forbidden), "{forbidden}");
    }
    // The download consent is required; without it nothing is built.
    assert!(fetch_args("skycraft".into(), digest.clone(), false)
        .unwrap_err()
        .starts_with("DOWNLOAD_APPROVAL_REQUIRED:"));
    // The reviewed digest is always sent: one that is not a digest is refused.
    for bad in [
        String::new(),
        digest[..63].to_string(),
        format!("{digest}0"),
        digest.to_uppercase(),
        format!("{}g", &digest[..63]),
        "--approve-native".into(),
        format!("{} --yes", &digest[..58]),
    ] {
        assert!(
            fetch_args("skycraft".into(), bad.clone(), true)
                .unwrap_err()
                .starts_with("PLAN_CHANGED:"),
            "{bad:?}"
        );
    }
    // Only SkyCraft, as for every other deploy command.
    for package in ["bo2rust", "", "--yes", "skycraft --yes", "SkyCraft"] {
        assert!(
            fetch_args(package.into(), digest.clone(), true)
                .unwrap_err()
                .starts_with("UNSUPPORTED_PACKAGE:"),
            "{package:?}"
        );
    }
    // Registered beside the unchanged install command, which keeps its own flags.
    let main = include_str!("main.rs");
    assert!(main.contains("bridge::fetch,") && main.contains("bridge::install,"));
    let source = include_str!("bridge.rs");
    let fetch = source
        .split("pub(crate) fn fetch_args(")
        .nth(1)
        .unwrap()
        .split("#[tauri::command]")
        .next()
        .unwrap();
    assert!(!fetch.contains("\"--yes\"") && !fetch.contains("\"--approve-native\""));
    assert!(!fetch.contains("confirmed_args"));
}
/// The real CLI refuses a digest that is not the plan's before anything is acquired:
/// the data folder stays empty and the fixture game tree is unchanged.
#[test]
#[cfg(windows)]
fn fixture_fetch_refuses_a_wrong_digest_and_writes_nothing_through_real_cli() {
    let f = Fixture::new();
    let error = f
        .bridge
        .run(fetch_args("skycraft".into(), "0".repeat(64), true).unwrap())
        .unwrap_err();
    assert!(error.starts_with("PLAN_CHANGED:"), "{error}");
    assert!(error.contains("CLI exit 1"), "{error}");
    f.assert_untouched();
}
/// `evidence` as the real CLI prints it for a package with nothing of it on this PC
/// yet. `apps/desktop/tests/capability-reports.test.ts` holds the same literal.
#[cfg(windows)]
const FRESH_EVIDENCE: &str = r#"{"checks":[{"id":"hash-pin","outcome":"not-checked"},{"id":"local-approval","outcome":"missing"},{"id":"blocklist","outcome":"not-listed"},{"id":"capability-report","outcome":"not-available"},{"id":"built-from-pinned-source","outcome":"not-applicable"},{"id":"antivirus","outcome":"not-run"},{"id":"dependency-scan","outcome":"not-run"},{"id":"reproducible-build","outcome":"not-run"},{"id":"curator-attestation","outcome":"none"}],"level":"unverified"}"#;
/// The verification members reach the window as the real CLI writes them: the
/// bridge passes `plan --json` and `status --json` through unchanged, and the shapes
/// are the ones `src/api/reports.ts` reads (verification-and-tips.md 2.4, 2.5).
#[test]
#[cfg(windows)]
fn fixture_plan_carries_reports_diffs_reasons_and_evidence_through_real_cli() {
    let f = Fixture::new();
    let text = f.run(&["plan", "skycraft", "--json"]).unwrap();
    let plan = json_value!(text);
    // Nothing is cached in the fixture: no report, and a reason for each file.
    assert!(plan["capability_reports"]
        .as_object()
        .is_some_and(|reports| reports.is_empty()));
    assert!(plan["capability_diffs"].is_object());
    let unavailable = plan["capability_unavailable"].as_array().unwrap();
    assert!(!unavailable.is_empty());
    for entry in unavailable {
        assert_eq!(entry.as_object().unwrap().len(), 3, "{entry}");
        assert!(!entry["name"].as_str().unwrap().is_empty());
        assert_eq!(entry["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(entry["reason"], "archive-not-cached");
    }
    // The files the window names reports by: the plan's own lists.
    assert!(plan["plan"]["source_artifacts"][0]["filename"].is_string());
    assert!(plan["plan"]["source_artifacts"][0]["sha256"].is_string());
    assert!(plan["plan"]["writes"][0]["path"].is_string());
    assert!(plan["plan"]["writes"][0]["post_sha256"].is_string());
    assert_eq!(
        plan["required_approvals"]["native"][0]["sha256"],
        plan["capability_unavailable"][0]["sha256"]
    );
    // The evidence of a package with nothing of it on this PC yet, pinned on both
    // sides: the window test reads this same literal.
    assert_eq!(plan["evidence"], json_value!(FRESH_EVIDENCE.to_string()));
    let window = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/capability-reports.test.ts"),
    )
    .unwrap();
    assert!(window.contains(&format!("'{FRESH_EVIDENCE}'")));
    f.assert_untouched();
    // A deployed fixture: each status item carries its evidence.
    f.seed();
    let status = json_value!(f.run(&["status", "--json"]).unwrap());
    let item = &status.as_array().unwrap()[0];
    assert_eq!(item["package"], "skycraft");
    assert_eq!(item["evidence"]["level"], "unverified");
    assert_eq!(item["evidence"]["checks"].as_array().unwrap().len(), 9);
}
#[cfg(windows)]
fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
#[test]
#[cfg(windows)]
fn component_import_arguments_admit_a_local_file_and_an_optional_listed_id() {
    let file = "C:\\Users\\you\\Downloads\\Skyrim Script Extender (SKSE64) Steam (1).7z";
    assert_eq!(
        import_args(file, None).unwrap(),
        args(&["components", "import", "--file", file, "--json"])
    );
    assert_eq!(
        import_args(file, Some("address-library")).unwrap(),
        args(&[
            "components",
            "import",
            "--file",
            file,
            "address-library",
            "--json"
        ])
    );
    assert!(import_args(file, Some("skycraft"))
        .unwrap_err()
        .starts_with("UNKNOWN_COMPONENT:"));
    if cfg!(windows) {
        for path in [
            "",
            "relative.7z",
            "\\\\server\\share\\file.7z",
            "\\\\?\\C:\\file.7z",
            "C:\\file.7z:stream",
            "--json",
        ] {
            assert!(
                import_args(path, None)
                    .unwrap_err()
                    .starts_with("PATH_REQUIRED:"),
                "{path:?}"
            );
        }
    }
}
#[test]
#[cfg(windows)]
fn component_scan_arguments_import_only_on_request_and_bound_extra_folders() {
    assert_eq!(
        scan_args(false, &[]).unwrap(),
        args(&["components", "scan", "--json"])
    );
    let dirs = [
        "D:\\Mod Organizer 2\\downloads".to_string(),
        "E:/Downloads".to_string(),
    ];
    assert_eq!(
        scan_args(true, &dirs).unwrap(),
        args(&[
            "components",
            "scan",
            "--json",
            "--import",
            "--dir",
            &dirs[0],
            "--dir",
            &dirs[1]
        ])
    );
    let many = vec!["C:\\Downloads".to_string(); 9];
    assert!(scan_args(true, &many)
        .unwrap_err()
        .starts_with("SCAN_DIRS:"));
    if cfg!(windows) {
        assert!(scan_args(true, &["\\\\server\\share".to_string()])
            .unwrap_err()
            .starts_with("PATH_REQUIRED:"));
    }
}
#[test]
fn open_page_reads_exactly_one_listed_page_and_admits_it() {
    let page = "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files";
    let listing = |records: &str| format!("{{\"components\":[{records}]}}");
    let skse = format!("{{\"id\":\"skse64\",\"source_page\":\"{page}\"}}");
    let other = "{\"id\":\"address-library\",\"source_page\":\"https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files\"}";
    assert_eq!(
        source_page(&listing(&format!("{skse},{other}")), "skse64").unwrap(),
        page
    );
    for (records, code) in [
        (other.to_string(), "PAGE_UNKNOWN:"),
        (format!("{skse},{skse}"), "PAGE_UNKNOWN:"),
        (
            "{\"id\":\"skse64\",\"source_page\":7}".to_string(),
            "PAGE_UNKNOWN:",
        ),
        ("{\"id\":\"skse64\"}".to_string(), "PAGE_UNKNOWN:"),
        (
            "{\"id\":\"skse64\",\"source_page\":\"https://example.invalid/skse\"}".to_string(),
            "PAGE_REFUSED:",
        ),
        (
            "{\"id\":\"skse64\",\"source_page\":\"C:\\\\Windows\\\\System32\\\\cmd.exe\"}"
                .to_string(),
            "PAGE_REFUSED:",
        ),
    ] {
        let error = source_page(&listing(&records), "skse64").unwrap_err();
        assert!(error.starts_with(code), "{records}: {error}");
    }
    assert!(source_page("{}", "skse64")
        .unwrap_err()
        .starts_with("PAGE_UNKNOWN:"));
    assert!(source_page("not json", "skse64")
        .unwrap_err()
        .starts_with("CLI_JSON:"));
}
#[test]
fn component_commands_are_registered_and_the_old_typed_import_is_gone() {
    let main = include_str!("main.rs");
    for command in [
        "bridge::components_list,",
        "bridge::component_import_any,",
        "bridge::components_scan,",
        "bridge::component_open_page,",
    ] {
        assert!(main.contains(command), "{command}");
    }
    assert!(!main.contains("bridge::component_import,"));
    // Opening a page needs only the Shell and COM features of the existing windows-sys.
    let manifest = include_str!("../Cargo.toml");
    for feature in [
        "Win32_UI_Shell",
        "Win32_UI_WindowsAndMessaging",
        "Win32_System_Com",
    ] {
        assert!(manifest.contains(feature), "{feature}");
    }
    // The one plugin is the Windows folder picker (ADR 0017): Windows-only, pinned,
    // default features off. Any other plugin fails here.
    let plugins: Vec<&str> = manifest
        .lines()
        .filter(|line| line.contains("tauri-plugin") && !line.trim_start().starts_with('#'))
        .collect();
    assert_eq!(
        plugins,
        ["[target.'cfg(windows)'.dependencies.tauri-plugin-dialog]"]
    );
    assert!(manifest.contains("[target.'cfg(windows)'.dependencies.tauri-plugin-dialog]\nversion = \"=2.8.4\"\ndefault-features = false\n"));
}
#[test]
fn fixture_component_listing_resolves_both_official_pages_through_real_cli() {
    let f = Fixture::new();
    let listing = f.run(&["components", "list", "--json"]).unwrap();
    let manifests = fs::read_to_string(f.bridge.catalog.join("manifests/components.json")).unwrap();
    let recorded = json_value!(manifests);
    for id in MANUAL {
        let page = recorded["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|record| record["id"] == id)
            .unwrap()["source_page"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(source_page(&listing, id).unwrap(), page);
    }
    // The window's guidance comes from the same listing.
    let listing = json_value!(listing);
    for record in listing["components"].as_array().unwrap() {
        assert!(!record["guide"]["file_label"].as_str().unwrap().is_empty());
        assert!(record["guide"]["steps"]
            .as_array()
            .is_some_and(|s| !s.is_empty()));
        assert_eq!(record["cached"], false);
        assert_eq!(record["satisfied_in_place"], false);
    }
    f.assert_untouched();
}
/// Synthetic look-alike files in an added folder: scanned read-only and refused on
/// import with a stable code; a dropped folder is refused before any CLI run.
#[test]
#[cfg(windows)]
fn fixture_scan_and_import_any_explain_wrong_files_through_real_cli() {
    let f = Fixture::new();
    let drops = f.root.join("drops dir Zoë");
    fs::create_dir(&drops).unwrap();
    let gog = drops.join("skse64_2_00_20_gog.7z");
    fs::write(&gog, b"synthetic bytes; not an archive").unwrap();
    let partial = drops.join("Skyrim Script Extender (SKSE64) Steam.7z.crdownload");
    fs::write(&partial, b"partial").unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_owned();

    let report = f
        .bridge
        .run(scan_args(false, &[text(&drops)]).unwrap())
        .unwrap();
    let report = json_value!(report);
    assert_eq!(report["components"].as_array().unwrap().len(), 2);
    for item in report["components"].as_array().unwrap() {
        assert_eq!(item["cached"], false, "{item}");
        assert_eq!(item["satisfied_in_place"], false, "{item}");
        // Nothing in the added folder matches a pin (other folders are the machine's own).
        assert!(!item["found"]["path"]
            .as_str()
            .is_some_and(|p| Path::new(p).starts_with(&drops)));
    }
    assert!(report["searched"].as_array().unwrap().iter().any(|s| {
        s["source"] == "dir"
            && Path::new(s["path"].as_str().unwrap()) == drops
            && s["exists"] == true
    }));
    let ours: Vec<_> = report["diagnoses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| Path::new(d["path"].as_str().unwrap()).starts_with(&drops))
        .collect();
    // Look-alikes are explained while no verified SKSE was found. The scan also reads
    // this machine's own download folders, which may already hold the real archive.
    if report["components"][0]["found"].is_null() {
        assert!(
            ours.iter().any(
                |d| Path::new(d["path"].as_str().unwrap()) == gog && d["component"] == "skse64"
            ),
            "{ours:?}"
        );
    }
    // Partial downloads are skipped by the scan, never opened.
    assert!(!ours
        .iter()
        .any(|d| Path::new(d["path"].as_str().unwrap()) == partial));

    let refused = f
        .bridge
        .run(file_import_args(&text(&gog), None).unwrap())
        .unwrap_err();
    assert!(
        ["NOT_AN_ARCHIVE:", "WRONG_FILE:", "GOG_BUILD:"]
            .iter()
            .any(|code| refused.starts_with(code)),
        "{refused}"
    );
    assert!(refused.ends_with("(CLI exit 1)"), "{refused}");
    let incomplete = f
        .bridge
        .run(file_import_args(&text(&partial), Some("skse64")).unwrap())
        .unwrap_err();
    assert!(
        incomplete.starts_with("INCOMPLETE_DOWNLOAD:"),
        "{incomplete}"
    );
    assert!(file_import_args(&text(&drops), None)
        .unwrap_err()
        .starts_with("FOLDER_DROPPED:"));
    f.assert_untouched();
}
/// Opt-in probe with real files: `NOSBLOX_DESKTOP_PROBE=D:\nosblox-test` holding
/// `downloads\` (Emma's two pinned archives, read only) and `SteamLibrary\` (a
/// disposable Skyrim 1.7.104 copy, read only here). Writes only a fresh folder under
/// the probe root and removes it. Run with `cargo test -- --ignored real_file_probe`.
#[test]
#[ignore = "needs NOSBLOX_DESKTOP_PROBE with real archives and a disposable game copy"]
fn real_file_probe_through_host_arguments() {
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0)
                .unwrap_or_else(|e| panic!("Probe cleanup failed: {}: {e}", self.0.display()));
        }
    }
    let root = PathBuf::from(
        std::env::var_os("NOSBLOX_DESKTOP_PROBE").expect("set NOSBLOX_DESKTOP_PROBE"),
    );
    let downloads = root.join("downloads");
    let steam = root.join("SteamLibrary");
    let originals: Vec<PathBuf> = fs::read_dir(&downloads)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let original = |needle: &str| {
        originals
            .iter()
            .find(|p| p.file_name().unwrap().to_string_lossy().contains(needle))
            .unwrap()
            .clone()
    };
    let (skse, library) = (original("SKSE64"), original("Address Library"));
    let work = root.join(format!(
        "desktop-probe-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&work).unwrap();
    let _cleanup = Cleanup(work.clone());
    let (data, drops) = (work.join("data"), work.join("drops"));
    fs::create_dir(&data).unwrap();
    fs::create_dir(&drops).unwrap();
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let bridge = CliBridge {
        binary: crate::bridge::fixture_cli(&repository),
        catalog: repository,
        steam: Some(steam.clone()),
        data: Some(data),
        op: None,
    };
    let game_listing = || {
        let mut entries: Vec<(String, u64)> = fs::read_dir(steam.join("steamapps/common"))
            .unwrap()
            .flat_map(|game| fs::read_dir(game.unwrap().path()).unwrap())
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    e.metadata().unwrap().len(),
                )
            })
            .collect();
        entries.sort();
        entries
    };
    let before = game_listing();
    let text = |path: &Path| path.to_str().unwrap().to_owned();

    // Pages and guidance for both components; a vanilla copy has neither installed.
    let listing = bridge.run(list_args()).unwrap();
    for id in MANUAL {
        assert!(admit::official_page(&source_page(&listing, id).unwrap()).is_ok());
    }
    let parsed = json_value!(listing.clone());
    for record in parsed["components"].as_array().unwrap() {
        assert_eq!(record["satisfied_in_place"], false, "{record}");
    }
    println!("listing guide: {}", parsed["components"][0]["guide"]);

    // A read-only scan of the real downloads finds both archives by hash. The machine's
    // own Downloads folder is searched first and may hold the same files.
    let report = json_value!(bridge
        .run(scan_args(false, &[text(&downloads)]).unwrap())
        .unwrap());
    for item in report["components"].as_array().unwrap() {
        assert!(
            ["dir", "downloads"].contains(&item["found"]["source"].as_str().unwrap()),
            "{item}"
        );
        assert_eq!(item["cached"], false, "{item}");
    }
    println!("searched: {}", report["searched"]);

    // A browser-renamed copy with identical bytes is identified without an id.
    let renamed = drops.join(format!(
        "{} (1).7z",
        skse.file_stem().unwrap().to_string_lossy()
    ));
    fs::copy(&skse, &renamed).unwrap();
    let imported = json_value!(bridge
        .run(file_import_args(&text(&renamed), None).unwrap())
        .unwrap());
    assert_eq!(imported["component"], "skse64");
    assert_eq!(imported["cached"], true);
    assert_eq!(imported["renamed"], true);

    // The right file for the wrong step is refused with a plain reason.
    let wrong = bridge
        .run(file_import_args(&text(&library), Some("skse64")).unwrap())
        .unwrap_err();
    assert!(wrong.starts_with("WRONG_FILE:"), "{wrong}");
    println!("wrong step: {wrong}");

    // A truncated copy is explained, never accepted.
    let bytes = fs::read(&library).unwrap();
    let cut = drops.join("Address Library All in One (1.7.104.0) v13 cut.zip");
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let truncated = bridge
        .run(file_import_args(&text(&cut), None).unwrap())
        .unwrap_err();
    println!("truncated: {truncated}");
    assert!(!truncated.starts_with("CLI_"), "{truncated}");

    // Scan with import caches the remaining archive; both are now satisfied.
    let report = json_value!(bridge
        .run(scan_args(true, &[text(&downloads)]).unwrap())
        .unwrap());
    for item in report["components"].as_array().unwrap() {
        assert_eq!(item["cached"], true, "{item}");
    }
    let listing = json_value!(bridge.run(list_args()).unwrap());
    for record in listing["components"].as_array().unwrap() {
        assert_eq!(record["cached"], true, "{record}");
    }
    assert!(file_import_args(&text(&drops), None)
        .unwrap_err()
        .starts_with("FOLDER_DROPPED:"));
    assert_eq!(game_listing(), before, "the game copy is never written");
    assert!(
        originals.iter().all(|p| p.is_file()),
        "originals stay in place"
    );
}
#[test]
fn fixture_overrides_are_debug_only() {
    let root = std::env::temp_dir().join("nosblox-desktop-locate");
    let lookup = |name: &str| {
        let leaf = match name {
            "NOSBLOX_CLI" => "nosblox.exe",
            "NOSBLOX_CATALOG_DIR" => "catalog",
            "NOSBLOX_STEAM_ROOT" => "steam",
            "NOSBLOX_DATA_DIR" => "data",
            _ => return None,
        };
        Some(root.join(leaf).into_os_string())
    };
    let bridge = CliBridge::locate_with(lookup).unwrap();
    assert_eq!(bridge.binary, root.join("nosblox.exe"));
    assert_eq!(bridge.catalog, root.join("catalog"));
    // Release builds (no debug_assertions) never honour the fixture overrides.
    let expected = |leaf: &str| cfg!(debug_assertions).then(|| root.join(leaf));
    assert_eq!(bridge.steam, expected("steam"));
    assert_eq!(bridge.data, expected("data"));
}
/// No test reaches this PC through the real CLI: a bridge to the repository's own
/// build with no fixture Steam root, or no data folder, is refused before anything
/// starts. (`catalog` reads only the catalog, so a missing check fails here without
/// a scan.) Every real-CLI test therefore names both, as `Fixture::new` does.
#[test]
fn real_cli_bridge_without_a_fixture_steam_root_and_data_folder_starts_nothing() {
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let binary = crate::bridge::fixture_cli(&repository);
    // An absolute path that is only named: the refusal comes before any use of it.
    let named = std::env::temp_dir().join("nosblox-desktop-never-created");
    for (steam, data) in [
        (None, Some(named.clone())),
        (Some(named.clone()), None),
        (None, None),
    ] {
        let bridge = CliBridge {
            binary: binary.clone(),
            catalog: repository.clone(),
            steam,
            data,
            op: None,
        };
        let error = bridge.run(vec!["catalog".into()]).unwrap_err();
        assert!(error.starts_with("TEST_FIXTURE_REQUIRED:"), "{error}");
    }
    assert!(!named.exists());
}

/// Probes the shipped Windows transport with a small first-party program built
/// from source at test time (synthetic, read-only, never a game binary).
#[cfg(windows)]
mod windows_transport {
    use super::*;
    use std::{
        collections::{BTreeMap, BTreeSet},
        os::windows::ffi::OsStringExt,
        sync::mpsc,
        time::Duration,
    };

    const PROBE: &str = r#"
use std::ffi::{c_void, OsStr, OsString};
use std::io::{Read, Write};
use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
#[repr(C)]
#[derive(Default)]
struct FileInfo { attributes: u32, times: [u32; 6], volume: u32, size: [u32; 2], links: u32, index: [u32; 2] }
#[link(name = "kernel32")]
extern "system" { fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInfo) -> i32; }
/// Volume serial plus file index: the identity of the file object a handle refers to.
fn identity(handle: *mut c_void) -> Option<(u32, [u32; 2])> {
    let mut info = FileInfo::default();
    (unsafe { GetFileInformationByHandle(handle, &mut info) } != 0).then(|| (info.volume, info.index))
}
fn hex(value: &OsStr) -> String {
    format!("\"{}\"", value.encode_wide().map(|u| format!("{u:04x}")).collect::<String>())
}
fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}
fn after<'a>(args: &'a [OsString], flag: &str) -> Option<&'a [OsString]> {
    args.iter().position(|a| a == flag).map(|at| &args[at + 1..])
}
fn main() {
    let mut all = std::env::args_os();
    let argv0 = all.next().unwrap();
    let args: Vec<OsString> = all.collect();
    // Query the parent's handle values before this process opens any file, so a
    // recycled handle value cannot alias the sentinel this probe opens below.
    let sentinel = after(&args, "--sentinel");
    let seen: Vec<_> = sentinel.map_or(Vec::new(), |rest| rest[1..].iter().map(|value| {
        identity(usize::from_str_radix(value.to_str().unwrap(), 16).unwrap() as *mut c_void)
    }).collect());
    let inherited: Vec<String> = sentinel.map_or(Vec::new(), |rest| {
        let own = std::fs::File::open(&rest[0]).unwrap();
        let expected = identity(own.as_raw_handle()).unwrap();
        seen.iter().map(|object| format!("\"{}\"", *object == Some(expected))).collect()
    });
    let mut input = Vec::new();
    let stdin = std::io::stdin().read_to_end(&mut input).map_or("error".to_string(), |n| n.to_string());
    // Fill stderr first: a parent that drained stdout before stderr would deadlock here.
    let flood: usize = after(&args, "--flood").map_or(0, |rest| rest[0].to_str().unwrap().parse().unwrap());
    let mut err = std::io::stderr().lock();
    for _ in 0..flood { err.write_all(&[b'e'; 1023]).unwrap(); err.write_all(b"\n").unwrap(); }
    drop(err);
    let env = std::env::vars_os().map(|(key, value)| { let mut entry = key; entry.push("="); entry.push(value); hex(&entry) });
    let report = format!(
        "{{\"argv0\":[{}],\"args\":{},\"env\":{},\"inherited\":{},\"stdin\":[\"{}\"],\"pad\":[\"{}\"]}}\n",
        hex(&argv0), list(args.iter().map(|a| hex(a))), list(env), list(inherited), stdin, "o".repeat(flood * 1024)
    );
    let mut out = std::io::stdout().lock();
    out.write_all(report.as_bytes()).unwrap();
    out.flush().unwrap();
    std::process::exit(after(&args, "--exit").map_or(0, |rest| rest[0].to_str().unwrap().parse().unwrap()));
}
"#;

    type Report = BTreeMap<String, Vec<String>>;

    struct Probe {
        root: PathBuf,
        exe: PathBuf,
    }
    impl Probe {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "nosblox-desktop-probe-{label}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            // Spaces and non-ASCII in the application path exercise argv[0] quoting.
            let dir = root.join("probe dir Zoë 日本");
            fs::create_dir_all(&dir).unwrap();
            let source = root.join("probe.rs");
            fs::write(&source, PROBE).unwrap();
            let exe = dir.join("probe.exe");
            let output = Command::new("rustc")
                .args(["--edition=2021", "--crate-name=desktop_spawn_probe"])
                .arg(&source)
                .arg("-o")
                .arg(&exe)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            Self { root, exe }
        }
        fn bridge(&self) -> CliBridge {
            CliBridge {
                binary: self.exe.clone(),
                // Trailing backslash, spaces and non-ASCII in a bridge-supplied path.
                catalog: self.root.join("catalog dir Zoë 日本\\"),
                steam: None,
                data: None,
                op: None,
            }
        }
        /// The shipped transport, bounded so a pipe deadlock fails instead of hanging.
        fn run(&self, args: &[OsString]) -> Result<String, String> {
            let (bridge, args) = (self.bridge(), args.to_vec());
            let (sender, receiver) = mpsc::channel();
            std::thread::spawn(move || sender.send(bridge.run(args)));
            receiver
                .recv_timeout(Duration::from_secs(120))
                .expect("CLI transport stalled: stdout/stderr were not drained concurrently")
        }
        fn report(&self, args: &[OsString]) -> Report {
            parse(self.run(args).unwrap())
        }
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root)
                .unwrap_or_else(|e| panic!("Probe cleanup failed: {}: {e}", self.root.display()));
        }
    }
    fn parse(json: String) -> Report {
        InvokeResponseBody::Json(json).deserialize().unwrap()
    }
    fn unhex(value: &str) -> OsString {
        let units: Vec<u16> = (0..value.len())
            .step_by(4)
            .map(|at| u16::from_str_radix(&value[at..at + 4], 16).unwrap())
            .collect();
        OsString::from_wide(&units)
    }

    #[test]
    fn windows_spawn_inherits_only_its_own_stdio_handles() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{
            GetHandleInformation, SetHandleInformation, HANDLE_FLAG_INHERIT,
        };
        let probe = Probe::new("handles");
        let path = probe.root.join("sentinel.bin");
        fs::write(&path, b"inheritable sentinel").unwrap();
        // Deliberately inheritable handles held by the parent across both spawns.
        let sentinels: Vec<fs::File> = (0..2).map(|_| fs::File::open(&path).unwrap()).collect();
        let mut args: Vec<OsString> = vec!["--sentinel".into(), path.clone().into()];
        for file in &sentinels {
            let raw = file.as_raw_handle();
            assert_ne!(
                unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) },
                0
            );
            let mut flags = 0;
            assert_ne!(unsafe { GetHandleInformation(raw, &mut flags) }, 0);
            assert_eq!(flags & HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            args.push(format!("{:x}", raw as usize).into());
        }
        // Positive control: std::process::Command passes bInheritHandles=TRUE with
        // no handle list, so the same probe must find both sentinels. Without this
        // the negative result below could be vacuous.
        let control = Command::new(&probe.exe).args(&args).output().unwrap();
        assert!(control.status.success());
        let control = parse(String::from_utf8(control.stdout).unwrap());
        assert_eq!(
            control["inherited"],
            ["true", "true"],
            "probe could not observe handle inheritance"
        );
        // The shipped transport: the child shares no object with the sentinels.
        let report = probe.report(&args);
        assert_eq!(report["inherited"], ["false", "false"]);
        assert_eq!(report["stdin"], ["0"], "stdin must be the NUL device");
        drop(sentinels);
    }

    #[test]
    fn windows_spawn_round_trips_hostile_arguments_through_the_child_parser() {
        let probe = Probe::new("args");
        let mut args: Vec<OsString> = [
            "",
            "two words",
            "  padded  ",
            "tab\there",
            "new\nline",
            "say \"hi\"",
            "\"",
            "trailing\\",
            "two\\\\",
            "C:\\Program Files\\Some Dir\\",
            "back\\\"quote",
            "two\\\\\"quote",
            "\\\\server\\share\\",
            "C:\\Users\\Zoë\\日本語 フォルダ\\🎮 game.exe",
            "%PATH% & | > < ^ !",
            "--json",
        ]
        .map(OsString::from)
        .to_vec();
        args.push(OsString::from_wide(&[0xD800, b'x' as u16]));
        let report = probe.report(&args);
        assert_eq!(unhex(&report["argv0"][0]), probe.exe.as_os_str());
        let bridge = probe.bridge();
        let expected: Vec<OsString> = [OsString::from("--catalog-dir"), bridge.catalog.into()]
            .into_iter()
            .chain(args)
            .collect();
        let received: Vec<OsString> = report["args"].iter().map(|arg| unhex(arg)).collect();
        assert_eq!(received, expected);
    }

    #[test]
    fn windows_spawn_drains_large_stdout_and_stderr_and_reports_exit_codes() {
        let probe = Probe::new("flood");
        // 1 MiB on stderr before any stdout, far beyond the pipe buffer.
        let args = |exit: &str| -> Vec<OsString> {
            ["--flood", "1024", "--exit", exit]
                .map(OsString::from)
                .to_vec()
        };
        let json = probe.run(&args("0")).unwrap();
        assert_eq!(parse(json)["pad"][0].len(), 1024 * 1024);
        let error = probe.run(&args("3")).unwrap_err();
        assert!(
            error.ends_with("(CLI exit 3)"),
            "{}",
            &error[error.len() - 40..]
        );
        assert_eq!(error.matches(&"e".repeat(1023)).count(), 1024);
    }

    #[test]
    fn windows_spawn_strips_fixture_overrides_and_keeps_other_environment() {
        struct Restore(&'static [&'static str]);
        impl Drop for Restore {
            fn drop(&mut self) {
                for name in self.0 {
                    std::env::remove_var(name);
                }
            }
        }
        let probe = Probe::new("env");
        // Only this test sets these names. Every bridge child strips them, and the
        // fixture tests pass explicit --steam-root/--data-dir flags instead.
        let names: &'static [&'static str] = &[
            "nosblox_data_dir",
            "NOSBLOX_STEAM_ROOT",
            "Nosblox_Downloads_Dir",
            "NOSBLOX_BRIDGE_TEST_KEPT",
        ];
        let _restore = Restore(names);
        for name in &names[..3] {
            std::env::set_var(name, probe.root.join("must-not-be-read"));
        }
        std::env::set_var("NOSBLOX_BRIDGE_TEST_KEPT", "kept Zoë 日本");
        let report = probe.report(&[]);
        let mut received: BTreeSet<OsString> =
            report["env"].iter().map(|entry| unhex(entry)).collect();
        // Each run carries its own diagnostics op (a minted `cli-…` one here, as the
        // bridge has no window op); nothing else is added.
        let ops: Vec<OsString> = received
            .iter()
            .filter(|entry| entry.to_string_lossy().starts_with("NOSBLOX_DIAG_OP="))
            .cloned()
            .collect();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert!(ops[0].to_string_lossy().starts_with("NOSBLOX_DIAG_OP=cli-"));
        received.remove(&ops[0]);
        let expected: BTreeSet<OsString> = spawn::child_environment(std::env::vars_os())
            .into_iter()
            .map(|(mut entry, value)| {
                entry.push("=");
                entry.push(value);
                entry
            })
            .collect();
        assert!(received.contains(&OsString::from("NOSBLOX_BRIDGE_TEST_KEPT=kept Zoë 日本")));
        assert!(!received.iter().any(|entry| {
            let entry = entry.to_string_lossy().to_ascii_uppercase();
            entry.starts_with("NOSBLOX_DATA_DIR=")
                || entry.starts_with("NOSBLOX_STEAM_ROOT=")
                || entry.starts_with("NOSBLOX_DOWNLOADS_DIR=")
        }));
        assert_eq!(received, expected);
        // A window action's op reaches the CLI as given.
        let report = parse(
            probe
                .bridge()
                .with_op(Some("ui-test-op-7"))
                .run(vec![])
                .unwrap(),
        );
        let env: Vec<OsString> = report["env"].iter().map(|entry| unhex(entry)).collect();
        assert!(env.contains(&OsString::from("NOSBLOX_DIAG_OP=ui-test-op-7")));
    }

    /// SD9: the one stdin payload (`launch --join-stdin`) is written, then closed,
    /// through a pipe the child alone inherits. The probe reads stdin to its end, so
    /// a pipe left open would stall it past the bound below.
    #[test]
    fn windows_spawn_writes_a_bounded_stdin_payload_then_closes_it() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        let probe = Probe::new("stdin");
        let path = probe.root.join("sentinel.bin");
        fs::write(&path, b"inheritable sentinel").unwrap();
        let sentinel = fs::File::open(&path).unwrap();
        let raw = sentinel.as_raw_handle();
        assert_ne!(
            unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) },
            0
        );
        let args: Vec<OsString> = vec![
            "--sentinel".into(),
            path.clone().into(),
            format!("{:x}", raw as usize).into(),
        ];
        let run = |payload: Vec<u8>| {
            let (bridge, args) = (probe.bridge(), args.clone());
            let (sender, receiver) = mpsc::channel();
            std::thread::spawn(move || {
                sender.send(bridge.run_with_input(args, None, Some(&payload)))
            });
            receiver
                .recv_timeout(Duration::from_secs(120))
                .expect("stdin was not closed after the payload")
        };
        for size in [1, 4095, spawn::MAX_STDIN_BYTES] {
            let report = parse(run(vec![b'x'; size]).unwrap());
            assert_eq!(report["stdin"], [size.to_string()]);
            // The stdin pipe does not widen inheritance: the sentinel stays out.
            assert_eq!(report["inherited"], ["false"]);
        }
        // Over 4 KiB: refused before any process starts, without quoting it.
        let marker = "SECRETPAYLOAD";
        let large = marker.repeat(spawn::MAX_STDIN_BYTES / marker.len() + 1);
        let error = run(large.into_bytes()).unwrap_err();
        assert!(error.starts_with("CLI_INPUT:"), "{error}");
        assert!(!error.contains(marker), "{error}");
        drop(sentinel);
    }
}

#[test]
fn va44_catalog_show_is_read_only_bounded_and_admits_only_ids() {
    let args = catalog_show_args("fixture-port").unwrap();
    assert_eq!(
        args,
        ["catalog", "show", "fixture-port", "--json"].map(OsString::from)
    );
    for bad in ["", "../skycraft", "--yes", "skycraft;echo", "UPPER"] {
        assert!(catalog_show_args(bad).is_err());
    }
    assert!(catalog_show_response("x".repeat(256 * 1024)).is_ok());
    assert!(catalog_show_response("x".repeat(256 * 1024 + 1)).is_err());
}
#[cfg(unix)]
#[test]
fn va44_catalog_show_standin_receives_exact_argv() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "nosblox-curator-bridge-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    struct RemoveOnDrop(PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = RemoveOnDrop(root.clone());
    let binary = root.join("cli");
    fs::write(&binary,b"#!/bin/sh\n[ \"$3\" = catalog ] && [ \"$4\" = show ] && [ \"$5\" = fixture ] && [ \"$6\" = --json ] || exit 1\nprintf '{\"schema\":\"nosblox-catalog-view/v1\"}'\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let bridge = CliBridge {
        binary,
        catalog: root.clone(),
        steam: None,
        data: None,
        op: None,
    };
    assert!(
        catalog_show_response(bridge.run(catalog_show_args("fixture").unwrap()).unwrap()).is_ok()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn tv6_install_passes_both_reviewed_digests() {
    let plan = "1".repeat(64);
    let approvals = "2".repeat(64);
    let args = install_args(
        "skycraft".into(),
        plan.clone(),
        approvals.clone(),
        true,
        false,
        true,
    )
    .unwrap();
    let expected: Vec<OsString> = [
        "install",
        "skycraft",
        "--yes",
        "--json",
        "--expect-plan",
        &plan,
        "--expect-approvals",
        &approvals,
        "--approve-native",
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(args, expected);
    for bad in [String::new(), "X".repeat(64), "1".repeat(63)] {
        assert!(
            install_args("skycraft".into(), plan.clone(), bad, true, false, true)
                .unwrap_err()
                .starts_with("PLAN_CHANGED")
        );
    }
    assert!(
        install_args("skycraft".into(), plan, approvals, false, false, true)
            .unwrap_err()
            .starts_with("CONFIRMATION_REQUIRED")
    );
}
