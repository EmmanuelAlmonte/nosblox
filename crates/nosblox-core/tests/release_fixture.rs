//! Shared fixture for pinned-release tests (core and CLI). It compiles one tiny
//! std-only program with rustc at test time that records its working directory,
//! arguments and environment names into files in its working directory, then
//! waits (or exits at once with `--exit`). Archives are synthetic zip files
//! authored byte by byte here, so hostile entries can be represented. Every
//! manifest is synthetic: no real project, URL, hash or key.
#![allow(dead_code)]

use nosblox_core::{cache::Cache, catalog::Package, ports::release, util};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{Duration, Instant},
};

pub const PROGRAM_SOURCE: &str = r#"
use std::{env, fs, thread, time::Duration};
fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let cwd = env::current_dir().unwrap();
    let mut text = format!("{}\n", cwd.display());
    for arg in &args { text.push_str(arg); text.push('\n'); }
    fs::write(cwd.join("fixture-run.txt"), text).unwrap();
    let names: Vec<String> = env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    fs::write(cwd.join("fixture-env.txt"), names.join("\n")).unwrap();
    if args.iter().any(|a| a == "--exit") { std::process::exit(7); }
    for _ in 0..1200 {
        if cwd.join("fixture-quit.txt").exists() { std::process::exit(0); }
        thread::sleep(Duration::from_millis(50));
    }
}
"#;

/// The compiled program's bytes (a real PE on Windows), built once per test binary.
pub fn program() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let dir =
            std::env::temp_dir().join(format!("nosblox-release-program-{}", util::unique_id()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("program.rs");
        let exe = dir.join("program.exe");
        fs::write(&source, PROGRAM_SOURCE).unwrap();
        let output = Command::new("rustc")
            .args([
                "--edition=2021",
                "--crate-name=release_fixture_program",
                "-O",
            ])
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
        let bytes = fs::read(&exe).unwrap();
        let _ = fs::remove_dir_all(&dir);
        bytes
    })
}

fn u16_into(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}
fn u32_into(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// A regular file's Unix mode in the external attributes.
pub const FILE_ATTR: u32 = 0x81a4_0000;
/// A symbolic link's Unix mode.
pub const LINK_ATTR: u32 = 0xa1ff_0000;

/// A stored zip authored record by record: `(name, bytes, external attributes)`.
pub fn zip_with(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut result = Vec::new();
    let mut central = Vec::new();
    for &(name, data, attributes) in entries {
        let offset = result.len() as u32;
        u32_into(&mut result, 0x0403_4b50);
        u16_into(&mut result, 20);
        u16_into(&mut result, 0x800);
        u16_into(&mut result, 0);
        u16_into(&mut result, 0);
        u16_into(&mut result, 0);
        u32_into(&mut result, crc32(data));
        u32_into(&mut result, data.len() as u32);
        u32_into(&mut result, data.len() as u32);
        u16_into(&mut result, name.len() as u16);
        u16_into(&mut result, 0);
        result.extend(name.as_bytes());
        result.extend(data);
        u32_into(&mut central, 0x0201_4b50);
        u16_into(&mut central, 0x314);
        u16_into(&mut central, 20);
        u16_into(&mut central, 0x800);
        u16_into(&mut central, 0);
        u16_into(&mut central, 0);
        u16_into(&mut central, 0);
        u32_into(&mut central, crc32(data));
        u32_into(&mut central, data.len() as u32);
        u32_into(&mut central, data.len() as u32);
        u16_into(&mut central, name.len() as u16);
        u16_into(&mut central, 0);
        u16_into(&mut central, 0);
        u16_into(&mut central, 0);
        u16_into(&mut central, 0);
        u32_into(&mut central, attributes);
        u32_into(&mut central, offset);
        central.extend(name.as_bytes());
    }
    let start = result.len() as u32;
    let size = central.len() as u32;
    result.extend(central);
    u32_into(&mut result, 0x0605_4b50);
    u16_into(&mut result, 0);
    u16_into(&mut result, 0);
    u16_into(&mut result, entries.len() as u16);
    u16_into(&mut result, entries.len() as u16);
    u32_into(&mut result, size);
    u32_into(&mut result, start);
    u16_into(&mut result, 0);
    result
}

pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let entries: Vec<_> = entries.iter().map(|(n, b)| (*n, *b, FILE_ATTR)).collect();
    zip_with(&entries)
}

pub const EXE: &str = "bin/game.exe";
pub const DLL: &str = "bin/plugin.dll";
pub const README: &str = "data/readme.txt";

/// The standard release: the program, a library by name, two data files.
pub fn release_zip(extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut entries: Vec<(&str, &[u8])> = vec![
        (EXE, program()),
        (DLL, b"synthetic library bytes"),
        (README, b"synthetic readme"),
        ("data/levels/one.dat", b"synthetic level"),
    ];
    entries.extend_from_slice(extra);
    zip(&entries)
}

pub fn wait_until(what: &str, timeout_ms: u64, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A temp root with `data/`, `downloads/` and `catalog/manifests/`.
pub struct Fixture {
    pub root: PathBuf,
    pub data: PathBuf,
    pub downloads: PathBuf,
    pub catalog: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    pub fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .join(format!("nosblox-release-{name}-{}", util::unique_id()))
            .canonicalize_parent();
        let fixture = Self {
            data: root.join("data"),
            downloads: root.join("downloads"),
            catalog: root.join("catalog"),
            root,
        };
        fs::create_dir_all(&fixture.data).unwrap();
        fs::create_dir_all(&fixture.downloads).unwrap();
        fs::create_dir_all(fixture.catalog.join("manifests")).unwrap();
        fixture
    }

    /// A synthetic v2 pinned release for Windows whose one artifact is `archive`.
    pub fn manifest_value(&self, id: &str, archive: &[u8], format: &str, args: &[&str]) -> Value {
        json!({
            "schema_version": 2,
            "id": id,
            "version": "1.0.0",
            "kind": "port",
            "entry_kind": "source-port",
            "title": "Fixture Release",
            "summary": "A synthetic entry built at test time.",
            "licence_spdx": "MIT",
            "platforms": ["windows"],
            "creator": "Fixture author",
            "repo": "https://example.test/fixture/project",
            "license": "MIT",
            "notices": ["Synthetic test entry."],
            "provenance": [{
                "source_repo": "https://example.test/fixture/project",
                "commit": "a".repeat(40),
                "licence_identifier": "MIT",
                "notices_path": "LICENSE",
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
                    "sha256": "1".repeat(64),
                    "size": 3,
                    "source_url": "https://example.test/fixture/hashes",
                    "checked_on": "2026-11-19"
                }]
            }],
            "release": {
                "execution": "pinned-release",
                "artifacts": [{
                    "id": "win",
                    "filename": format!("fixture-win.{format}"),
                    "size": archive.len(),
                    "sha256": util::sha256(archive),
                    "source_url": format!("https://example.test/fixture/releases/fixture-win.{format}"),
                    "checked_on": "2026-11-19",
                    "acquired_by": "Fixture reviewer",
                    "acquisition": "manual",
                    "format": format,
                    "platform": "windows"
                }],
                "run": [{"platform": "windows", "artifact": "win", "exe": EXE, "args": args}]
            }
        })
    }

    /// Writes `catalog/manifests/<id>.json` and returns the validated package.
    pub fn write_manifest(&self, value: &Value) -> Package {
        let id = value["id"].as_str().unwrap();
        fs::write(
            self.catalog.join("manifests").join(format!("{id}.json")),
            serde_json::to_vec_pretty(value).unwrap(),
        )
        .unwrap();
        Package::from_value(value.clone()).unwrap()
    }

    pub fn package(&self, id: &str, archive: &[u8], args: &[&str]) -> Package {
        self.write_manifest(&self.manifest_value(id, archive, "zip", args))
    }

    /// A file in the fixture's Downloads folder.
    pub fn download(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.downloads.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// The archive placed into the cache by the normal cache import.
    pub fn cache(&self, package: &Package, archive: &[u8]) {
        let artifact = &package.release.as_ref().unwrap().artifacts[0];
        let file = self.root.join(format!("import-{}", util::unique_id()));
        fs::write(&file, archive).unwrap();
        Cache::new(&self.data)
            .unwrap()
            .import(&file, &release::pin_of(artifact, "fixture"))
            .unwrap();
        fs::remove_file(&file).unwrap();
    }

    /// Bytes written straight into the cache slot of the manifest's pin, without
    /// the cache import's checks: a corrupt or hostile cache entry.
    pub fn plant_cache(&self, package: &Package, bytes: &[u8]) {
        let artifact = &package.release.as_ref().unwrap().artifacts[0];
        fs::create_dir_all(self.data.join("cache")).unwrap();
        fs::write(self.data.join("cache").join(&artifact.sha256), bytes).unwrap();
    }

    pub fn layout(&self, package: &Package) -> release::ReleaseLayout {
        release::ReleaseLayout::new(&self.data, &package.id).unwrap()
    }

    pub fn unpacked(&self, package: &Package) -> PathBuf {
        let artifact = &package.release.as_ref().unwrap().artifacts[0];
        self.layout(package).unpacked_dir(&artifact.sha256)
    }
}

trait CanonicalParent {
    fn canonicalize_parent(self) -> PathBuf;
}
impl CanonicalParent for PathBuf {
    /// The temp folder's long, canonical name (Windows short names differ).
    fn canonicalize_parent(self) -> PathBuf {
        let parent = self.parent().unwrap().canonicalize().unwrap();
        let parent = util::ordinary_child_path(&parent).unwrap_or(parent);
        parent.join(self.file_name().unwrap())
    }
}

pub fn in_dir(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}
