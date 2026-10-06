use super::*;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
struct Fixture {
    root: PathBuf,
    game: PathBuf,
    bridge: CliBridge,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "nosblox-desktop-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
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
            binary: repository.join(if cfg!(windows) {
                "target/debug/nosblox.exe"
            } else {
                "target/debug/nosblox"
            }),
            catalog: repository,
            steam: Some(steam),
            data: Some(data),
        };
        assert!(bridge.binary.is_file(), "Build the root CLI offline first");
        Self { root, game, bridge }
    }
    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.bridge.run(args.iter().map(OsString::from).collect())
    }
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
 for artifact in deploy::native_artifacts(&plan).unwrap() { store.approve(&artifact, true).unwrap(); }
 let engine = Engine::with_steam_roots(&args[1], vec![args[2].clone()]).unwrap();
 engine.install(plan, &changes).unwrap(); engine.verify("skycraft", true).unwrap();
}
"#).unwrap();
        let deps = self.bridge.catalog.join("target/debug/deps");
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
        for entry in fs::read_dir(self.bridge.catalog.join("target/debug/build")).unwrap() {
            if let Ok(output) = fs::read_to_string(entry.unwrap().path().join("output")) {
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
fn fixture_detect_plan_and_digest_refusal_through_real_cli() {
    let f = Fixture::new();
    assert!(f.run(&["games"]).unwrap().contains("skyrim-se"));
    let preview = f.run(&["plan", "skycraft", "--json"]).unwrap();
    assert!(preview.contains("missing_components"));
    assert!(preview.contains("pin unresolved"));
    let error = f
        .run(&[
            "install",
            "skycraft",
            "--json",
            "--yes",
            "--approve-download",
            "--approve-native",
            "--expect-plan",
            &"0".repeat(64),
        ])
        .unwrap_err();
    assert!(error.contains("PLAN_CHANGED"));
    assert!(error.contains("CLI exit 1"));
    assert_eq!(fs::read_dir(&f.game).unwrap().count(), 2);
    assert_eq!(
        fs::read_dir(f.bridge.data.as_ref().unwrap())
            .unwrap()
            .count(),
        0
    );
}
#[test]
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
