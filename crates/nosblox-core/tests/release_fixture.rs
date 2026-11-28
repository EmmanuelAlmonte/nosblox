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

#[cfg(windows)]
pub const EXE: &str = "bin/game.exe";
#[cfg(not(windows))]
pub const EXE: &str = "bin/game";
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

    /// A synthetic v2 pinned release for this platform; artifact IDs are arbitrary.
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
            "platforms": [release::this_platform().unwrap().as_str()],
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
                    "platform": release::this_platform().unwrap().as_str()
                }],
                "run": [{"platform": release::this_platform().unwrap().as_str(), "artifact": "win", "exe": EXE, "args": args}]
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

    /// Lists `ids` in this fixture's curated catalog; see [`list_in_catalog`].
    pub fn list(&self, ids: &[&str]) {
        list_in_catalog(&self.catalog, ids);
    }

    /// Revokes `id`'s own listed pin in the catalog: the release becomes `revoked`
    /// with a bundled revocation of its first artifact hash, and the entry is no
    /// longer listed.
    pub fn revoke_entry(&self, id: &str) {
        let folder = self.catalog.join("registry/catalog").join(id);
        let mut entry: Value =
            serde_json::from_slice(&fs::read(folder.join("entry.json")).unwrap()).unwrap();
        entry.as_object_mut().unwrap().remove("current");
        entry["releases"][0]["state"] = "revoked".into();
        entry["releases"][0]["history"] =
            catalog_history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
        let sha256 = entry["releases"][0]["artifacts"][0]["sha256"].clone();
        write_json(&folder.join("entry.json"), &entry);
        write_json(&folder.join("revocations.json"), &revocations(&sha256));
    }

    /// A second, revoked catalog entry (`fixture-tool`) whose pinned release names
    /// `sha256`: a bundled revocation of that hash, whichever entry uses it. The
    /// entries listed before stay listed.
    pub fn revoked_tool(&self, sha256: &str) {
        let mut manifest = self.manifest_value("fixture-tool", b"synthetic", "zip", &[]);
        manifest["release"]["artifacts"][0]["sha256"] = sha256.into();
        self.write_manifest(&manifest);
        let root = self.catalog.join("registry/catalog");
        let mut entry = listed_entry(&self.catalog, "fixture-tool");
        entry.as_object_mut().unwrap().remove("current");
        entry["releases"][0]["state"] = "revoked".into();
        entry["releases"][0]["history"] =
            catalog_history(&["candidate", "evaluated", "pinned", "listed", "revoked"]);
        write_json(&root.join("fixture-tool/entry.json"), &entry);
        write_json(
            &root.join("fixture-tool/revocations.json"),
            &revocations(&sha256.into()),
        );
        let mut index: Value =
            serde_json::from_slice(&fs::read(root.join("index.json")).unwrap()).unwrap();
        index["entries"]
            .as_array_mut()
            .unwrap()
            .push("fixture-tool".into());
        write_json(&root.join("index.json"), &index);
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

fn files_under(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if fs::symlink_metadata(&path).unwrap().is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Every file under `root` whose bytes hold `token`, as UTF-8 or UTF-16LE.
pub fn files_holding(root: &Path, token: &str) -> Vec<PathBuf> {
    let narrow = token.as_bytes().to_vec();
    let wide: Vec<u8> = token.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut files = vec![];
    files_under(root, &mut files);
    files.retain(|path| {
        let bytes = fs::read(path).unwrap();
        [&narrow, &wide].iter().any(|needle| {
            bytes
                .windows(needle.len())
                .any(|window| window == &needle[..])
        })
    });
    files.sort();
    files
}

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn catalog_history(states: &[&str]) -> Value {
    Value::Array(
        states
            .iter()
            .map(|state| json!({"state": state, "on": "2026-11-19", "by": "Fixture curator"}))
            .collect(),
    )
}

fn revocations(sha256: &Value) -> Value {
    json!({"schema": "nosblox-catalog-revocations/v1", "revocations": [{
        "sha256": sha256, "reason": "Synthetic bundled revocation.",
        "on": "2026-11-19", "by": "Fixture curator"
    }]})
}

/// The catalog record of `<catalog>/manifests/<id>.json` as the entry's current
/// listed pin, with exactly that manifest's artifact pins.
fn listed_entry(catalog: &Path, id: &str) -> Value {
    let manifest: Value = serde_json::from_slice(
        &fs::read(catalog.join("manifests").join(format!("{id}.json"))).unwrap(),
    )
    .unwrap();
    let pins: Vec<Value> = manifest["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            manifest["release"]["artifacts"]
                .as_array()
                .into_iter()
                .flatten(),
        )
        .map(|artifact| json!({"id": artifact["id"], "sha256": artifact["sha256"]}))
        .collect();
    json!({
        "schema": "nosblox-catalog-entry/v1", "id": id, "current": manifest["version"],
        "releases": [{
            "version": manifest["version"], "state": "listed",
            "manifest": format!("manifests/{id}.json"), "artifacts": pins,
            "pinned_by": "Fixture curator", "pinned_on": "2026-11-19",
            "evidence": "Synthetic test record.",
            "history": catalog_history(&["candidate", "evaluated", "pinned", "listed"]),
        }]
    })
}

/// Writes the curated catalog of the catalog directory `catalog`
/// (`registry/catalog/`, replaced whole) with each of `ids` at `listed`: the
/// state `release setup | approve | play` and `user-file check` need. Synthetic
/// records only.
pub fn list_in_catalog(catalog: &Path, ids: &[&str]) {
    let root = catalog.join("registry/catalog");
    let _ = fs::remove_dir_all(&root);
    for id in ids {
        write_json(
            &root.join(id).join("entry.json"),
            &listed_entry(catalog, id),
        );
    }
    write_json(
        &root.join("index.json"),
        &json!({"schema": "nosblox-catalog/v1", "entries": ids}),
    );
}
