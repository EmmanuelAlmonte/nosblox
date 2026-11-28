//! Black Ops 2 as a read-only content source (ports-m4.md P4.1), synthetic only.
use nosblox_core::catalog::Registry;
use nosblox_core::detect::{content_check, content_source};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
const DIR: &str = "Call of Duty Black Ops II";

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!(
            "nosblox-content-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("steam/steamapps/common").join(DIR)).unwrap();
        Self { root }
    }
    fn steam(&self) -> PathBuf {
        self.root.join("steam")
    }
    fn game(&self) -> PathBuf {
        self.steam().join("steamapps/common").join(DIR)
    }
    fn manifest(&self, app_id: &str, installdir: &str) {
        fs::write(
            self.steam()
                .join(format!("steamapps/appmanifest_{app_id}.acf")),
            format!(
                "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"Fixture\"\n\t\"installdir\"\t\t\"{installdir}\"\n\t\"buildid\"\t\t\"1\"\n}}\n"
            ),
        )
        .unwrap();
    }
    fn content(&self, relative: &str, bytes: &[u8]) {
        let path = self.game().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn tree(&self) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let meta = fs::symlink_metadata(entry.path()).unwrap();
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    stack.push(entry.path());
                }
                out.push((entry.path(), meta.len()));
            }
        }
        out.sort();
        out
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(self.root.starts_with(test_paths::temp_root()));
        // Junction fixtures are removed as links, never followed.
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn spec() -> nosblox_core::catalog::ContentSource {
    Registry::bundled()
        .unwrap()
        .game("black-ops-2")
        .unwrap()
        .content_source
        .clone()
        .unwrap()
}

#[test]
fn registry_entry_is_content_source_only_and_never_admitted() {
    let registry = Registry::bundled().unwrap();
    let game = registry.game("black-ops-2").unwrap();
    let spec = game.content_source.as_ref().unwrap();
    spec.validate().unwrap();
    assert_eq!(spec.role, "content-source");
    assert!(!spec.deploy && !spec.launch_retail);
    assert_eq!(spec.steam_app_ids, [202970, 202990, 212910]);
    assert!(spec.steam_app_ids.contains(&game.steam_app_id.unwrap()));
    assert_eq!(game.executable, None);
    assert!(game.policy.online_anti_cheat && !game.policy.offline_modding_allowed);
    assert_eq!(
        registry.admit("black-ops-2").unwrap_err().code,
        "POLICY_REFUSED"
    );
    // The bo2rust prepared-root content mode needs exactly the verified files.
    let bo2rust = nosblox_core::catalog::Package::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests/bo2rust.json"),
    )
    .unwrap();
    let mode = &bo2rust.port.unwrap().content_modes[0];
    assert_eq!(mode.id, "prepared-root");
    assert_eq!(mode.verify_files, spec.verify_files);
    for bad in [
        |s: &mut nosblox_core::catalog::ContentSource| s.deploy = true,
        |s: &mut nosblox_core::catalog::ContentSource| s.launch_retail = true,
        |s: &mut nosblox_core::catalog::ContentSource| s.role = "host".into(),
        |s: &mut nosblox_core::catalog::ContentSource| s.verify_files = vec!["../x.ff".into()],
        |s: &mut nosblox_core::catalog::ContentSource| s.install_dir = "UNRESOLVED".into(),
    ] {
        let mut changed = spec.clone();
        bad(&mut changed);
        assert!(changed.validate().is_err());
    }
}

#[test]
fn steam_root_with_files_is_found_without_writes() {
    let fixture = Fixture::new();
    fixture.manifest("202990", DIR);
    fixture.content("zone/all/common_mp.ff", b"common");
    fixture.content("zone/all/mp_raid.ff", b"raid bytes");
    let before = fixture.tree();
    let found = content_source(&[fixture.steam()], "black-ops-2")
        .unwrap()
        .unwrap();
    assert_eq!(found, fixture.game().canonicalize().unwrap());
    let check = content_check(&found, &spec()).unwrap();
    assert!(check.complete());
    let raid = check
        .present
        .iter()
        .find(|f| f.path == "zone/all/mp_raid.ff")
        .unwrap();
    assert_eq!(raid.size, 10);
    assert_eq!(
        raid.sha256.as_deref(),
        Some(nosblox_core::util::sha256(b"raid bytes").as_str())
    );
    // Only hash_files are hashed.
    assert!(check.present.iter().any(|f| f.sha256.is_none()));
    assert_eq!(before, fixture.tree(), "detection wrote nothing");
}

#[test]
fn any_bo2_app_id_sharing_the_folder_is_accepted() {
    let fixture = Fixture::new();
    fixture.manifest("212910", DIR);
    fixture.content("zone/all/common_mp.ff", b"c");
    fixture.content("zone/all/mp_raid.ff", b"r");
    assert!(
        content_source(&[fixture.steam()], "black-ops-2")
            .unwrap()
            .is_some()
    );
}

#[test]
fn missing_files_wrong_folder_or_other_app_find_nothing() {
    let fixture = Fixture::new();
    fixture.manifest("202990", DIR);
    fixture.content("zone/all/common_mp.ff", b"common");
    assert_eq!(
        content_source(&[fixture.steam()], "black-ops-2").unwrap(),
        None
    );
    let check = content_check(&fixture.game(), &spec()).unwrap();
    assert_eq!(check.missing, ["zone/all/mp_raid.ff"]);

    // An unrelated app id with the right folder is not BO2.
    let other = Fixture::new();
    other.manifest("123", DIR);
    other.content("zone/all/common_mp.ff", b"c");
    other.content("zone/all/mp_raid.ff", b"r");
    assert_eq!(
        content_source(&[other.steam()], "black-ops-2").unwrap(),
        None
    );

    // A BO2 app id whose installdir names a different folder is not accepted.
    let moved = Fixture::new();
    fs::create_dir_all(moved.steam().join("steamapps/common/Elsewhere/zone/all")).unwrap();
    moved.manifest("202990", "Elsewhere");
    for file in ["common_mp.ff", "mp_raid.ff"] {
        fs::write(
            moved
                .steam()
                .join("steamapps/common/Elsewhere/zone/all")
                .join(file),
            b"x",
        )
        .unwrap();
    }
    assert_eq!(
        content_source(&[moved.steam()], "black-ops-2").unwrap(),
        None
    );

    // No Steam root at all.
    let empty = Fixture::new();
    assert_eq!(
        content_source(&[empty.root.join("absent")], "black-ops-2").unwrap(),
        None
    );
    assert_eq!(
        content_source(&[empty.steam()], "skyrim-se")
            .unwrap_err()
            .code,
        "NOT_CONTENT_SOURCE"
    );
}

#[test]
fn traversal_in_verify_files_is_refused() {
    let fixture = Fixture::new();
    fixture.content("zone/all/mp_raid.ff", b"r");
    fs::write(fixture.steam().join("steamapps/outside.ff"), b"o").unwrap();
    for bad in [
        "../outside.ff",
        "zone/../../outside.ff",
        "C:/outside.ff",
        "zone\\all\\mp_raid.ff",
    ] {
        let mut spec = spec();
        spec.verify_files = vec![bad.into()];
        spec.hash_files.clear();
        assert_eq!(
            content_check(&fixture.game(), &spec).unwrap_err().code,
            "PATH_ESCAPE",
            "{bad}"
        );
    }
}

#[cfg(windows)]
fn junction(target: &Path, link: &Path) {
    // New fixture junction only; cmd's mklink needs backslash separators.
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link.to_string_lossy().replace('/', "\\"))
        .arg(target.to_string_lossy().replace('/', "\\"))
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "Fixture junction creation failed");
}

#[cfg(windows)]
#[test]
fn junction_escapes_are_refused() {
    let fixture = Fixture::new();
    fixture.manifest("202990", DIR);
    let outside = fixture.root.join("outside/all");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("common_mp.ff"), b"c").unwrap();
    fs::write(outside.join("mp_raid.ff"), b"r").unwrap();
    fs::create_dir_all(fixture.game().join("zone")).unwrap();
    junction(&outside, &fixture.game().join("zone/all"));
    assert_eq!(
        content_source(&[fixture.steam()], "black-ops-2")
            .unwrap_err()
            .code,
        "PATH_ESCAPE"
    );
    // The game folder itself as a junction is refused too.
    let aliased = Fixture::new();
    aliased.manifest("202990", DIR);
    fs::remove_dir(aliased.game()).unwrap();
    let real = aliased.root.join("real");
    fs::create_dir_all(real.join("zone/all")).unwrap();
    fs::write(real.join("zone/all/common_mp.ff"), b"c").unwrap();
    fs::write(real.join("zone/all/mp_raid.ff"), b"r").unwrap();
    junction(&real, &aliased.game());
    assert!(content_check(&aliased.game(), &spec()).is_err());
    assert_eq!(
        content_source(&[aliased.steam()], "black-ops-2").unwrap(),
        None
    );
}

#[path = "test_paths.rs"]
mod test_paths;
