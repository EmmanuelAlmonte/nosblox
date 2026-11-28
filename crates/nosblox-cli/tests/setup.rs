//! Easy-setup CLI contract on synthetic fixtures: a temporary catalog whose two
//! manual pins are authored archives (never real SKSE/Address Library bytes), a
//! synthetic Skyrim folder and fixture Downloads/Vortex/MO2 folders. Every
//! child process gets fixture APPDATA, LOCALAPPDATA and Downloads overrides.
use nosblox_core::{
    catalog::Package,
    deploy::{self, Change, Engine, PlanRequest, PresentRequirement, State},
    setup, util,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SKSE_NAME: &str =
    "Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94.zip";
const LIBRARY_NAME: &str =
    "Address Library All in One (1.7.104.0) v13 32444 13 2026-08-27T15-29Z Ae46W7Fw2.zip";
const SKSE_TARGETS: [&str; 3] = [
    "skse64_loader.exe",
    "skse64_1_7_104.dll",
    "Data/Scripts/actor.pex",
];
const LIBRARY_TARGET: &str = "Data/SKSE/Plugins/versionlib-1-7-104-0.bin";

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}
/// Stored ZIP with UTF-8 names.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let p16 = |v: &mut Vec<u8>, x: u16| v.extend(x.to_le_bytes());
    let p32 = |v: &mut Vec<u8>, x: u32| v.extend(x.to_le_bytes());
    for &(name, data) in entries {
        let offset = out.len() as u32;
        for (target, central_record) in [(&mut out, false), (&mut central, true)] {
            p32(
                target,
                if central_record {
                    0x02014b50
                } else {
                    0x04034b50
                },
            );
            if central_record {
                p16(target, 0x314);
            }
            p16(target, 20);
            p16(target, 0x800);
            p16(target, 0);
            p16(target, 0);
            p16(target, 0);
            p32(target, crc32(data));
            p32(target, data.len() as u32);
            p32(target, data.len() as u32);
            p16(target, name.len() as u16);
            p16(target, 0);
            if central_record {
                p16(target, 0);
                p16(target, 0);
                p16(target, 0);
                p32(target, 0x81a40000);
                p32(target, offset);
            }
            target.extend(name.as_bytes());
            if !central_record {
                target.extend(data);
            }
        }
    }
    let start = out.len() as u32;
    let size = central.len() as u32;
    out.extend(central);
    p32(&mut out, 0x06054b50);
    p16(&mut out, 0);
    p16(&mut out, 0);
    p16(&mut out, entries.len() as u16);
    p16(&mut out, entries.len() as u16);
    p32(&mut out, size);
    p32(&mut out, start);
    p16(&mut out, 0);
    out
}
/// Authored x64 PE with only a VS_VERSION_INFO resource; data, never run.
fn authored_pe(version: [u16; 4], tag: u8) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x400];
    bytes[..2].copy_from_slice(b"MZ");
    put32(&mut bytes, 0x3c, 0x80);
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    put16(&mut bytes, 0x84, 0x8664);
    put16(&mut bytes, 0x86, 1);
    put16(&mut bytes, 0x94, 0xf0);
    put16(&mut bytes, 0x96, 0x22);
    let optional = 0x98;
    put16(&mut bytes, optional, 0x20b);
    put32(&mut bytes, optional + 8, 0x200);
    bytes[optional + 24..optional + 32].copy_from_slice(&0x140000000u64.to_le_bytes());
    put32(&mut bytes, optional + 32, 0x1000);
    put32(&mut bytes, optional + 36, 0x200);
    put16(&mut bytes, optional + 40, 6);
    put16(&mut bytes, optional + 48, 6);
    put32(&mut bytes, optional + 56, 0x2000);
    put32(&mut bytes, optional + 60, 0x200);
    put16(&mut bytes, optional + 68, 3);
    put32(&mut bytes, optional + 108, 16);
    put32(&mut bytes, optional + 128, 0x1000);
    put32(&mut bytes, optional + 132, 0x200);
    let section = optional + 0xf0;
    bytes[section..section + 5].copy_from_slice(b".rsrc");
    put32(&mut bytes, section + 8, 0x200);
    put32(&mut bytes, section + 12, 0x1000);
    put32(&mut bytes, section + 16, 0x200);
    put32(&mut bytes, section + 20, 0x200);
    put32(&mut bytes, section + 36, 0x40000040);
    let resource = 0x200;
    put16(&mut bytes, resource + 14, 1);
    put32(&mut bytes, resource + 16, 16);
    put32(&mut bytes, resource + 20, 0x80000018);
    put16(&mut bytes, resource + 24 + 14, 1);
    put32(&mut bytes, resource + 40, 1);
    put32(&mut bytes, resource + 44, 0x80000030);
    put16(&mut bytes, resource + 48 + 14, 1);
    put32(&mut bytes, resource + 64, 0x409);
    put32(&mut bytes, resource + 68, 72);
    put32(&mut bytes, resource + 72, 0x1000 + 88);
    put32(&mut bytes, resource + 76, 92);
    let info = resource + 88;
    put16(&mut bytes, info, 92);
    put16(&mut bytes, info + 2, 52);
    for (i, ch) in "VS_VERSION_INFO\0".encode_utf16().enumerate() {
        put16(&mut bytes, info + 6 + 2 * i, ch);
    }
    let fixed = info + 40;
    put32(&mut bytes, fixed, 0xfeef04bd);
    put32(&mut bytes, fixed + 4, 0x10000);
    let ms = ((version[0] as u32) << 16) | version[1] as u32;
    let ls = ((version[2] as u32) << 16) | version[3] as u32;
    put32(&mut bytes, fixed + 8, ms);
    put32(&mut bytes, fixed + 12, ls);
    put32(&mut bytes, fixed + 16, ms);
    put32(&mut bytes, fixed + 20, ls);
    put32(&mut bytes, fixed + 24, 0x3f);
    put32(&mut bytes, fixed + 32, 0x40004);
    put32(&mut bytes, fixed + 36, 1);
    // Distinguish otherwise identical authored files in an unused padding byte.
    bytes[0x3ff] = tag;
    bytes
}
/// Format-2 Address Library header for 1.7.104.0 with one authored entry.
fn library_database() -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [2u32, 1, 7, 104, 0, 12] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(b"SkyrimSE.exe");
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.push(0);
    bytes.extend(1u64.to_le_bytes());
    bytes.extend(0x1000u64.to_le_bytes());
    bytes
}

/// The synthetic member bytes each target file receives.
fn skse_members() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("skse64_loader.exe", authored_pe([0, 2, 3, 1], 1)),
        ("skse64_1_7_104.dll", authored_pe([0, 2, 3, 1], 2)),
        (
            "Data/Scripts/actor.pex",
            b"synthetic papyrus script".to_vec(),
        ),
    ]
}

struct Fixture {
    root: PathBuf,
    data: PathBuf,
    game: PathBuf,
    catalog: PathBuf,
    downloads: PathBuf,
    appdata: PathBuf,
    local: PathBuf,
    skse: Vec<u8>,
    library: Vec<u8>,
}
impl Fixture {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-setup-cli-{}", util::unique_id()));
        fs::create_dir(&root).unwrap();
        let data = root.join("data");
        let game = root.join("steam/steamapps/common/FixtureSkyrim");
        let catalog = root.join("catalog");
        let (downloads, appdata, local) = (
            root.join("Downloads"),
            root.join("AppData/Roaming"),
            root.join("AppData/Local"),
        );
        for dir in [
            &data,
            &game,
            &catalog.join("manifests"),
            &downloads,
            &appdata,
            &local,
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(
            root.join("steam/steamapps/appmanifest_489830.acf"),
            b"\"AppState\" { \"appid\" \"489830\" \"name\" \"Synthetic Skyrim\" \"installdir\" \"FixtureSkyrim\" }",
        )
        .unwrap();
        fs::write(
            game.join("SkyrimSE.exe"),
            b"synthetic executable; never launched",
        )
        .unwrap();
        fs::write(game.join("original.ini"), b"original settings").unwrap();
        let members = skse_members();
        let entries: Vec<(String, &[u8])> = members
            .iter()
            .map(|(path, bytes)| (format!("skse64_2_03_01/{path}"), bytes.as_slice()))
            .collect();
        let entries: Vec<(&str, &[u8])> = entries.iter().map(|(p, b)| (p.as_str(), *b)).collect();
        let skse = zip(&entries);
        let library = zip(&[("SKSE/Plugins/versionlib-1-7-104-0.bin", &library_database())]);
        let fixture = Self {
            root,
            data,
            game,
            catalog,
            downloads,
            appdata,
            local,
            skse,
            library,
        };
        fixture.write_catalog();
        fixture
    }
    fn repository(name: &str) -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../manifests")
            .join(name);
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }
    /// Repository manifests with both manual pins replaced by the synthetic
    /// archives and their copy operations by the synthetic members.
    fn write_catalog(&self) {
        let mut components = Self::repository("components.json");
        let mut package = Self::repository("skycraft.json");
        for (id, name, bytes) in [
            ("skse64", SKSE_NAME, &self.skse),
            ("address-library", LIBRARY_NAME, &self.library),
        ] {
            let record = components["components"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|r| r["id"] == id)
                .unwrap();
            record["pin"]["filename"] = name.into();
            record["pin"]["size"] = bytes.len().into();
            record["pin"]["sha256"] = util::sha256(bytes).into();
            let artifact = package["artifacts"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|a| a["id"] == id)
                .unwrap();
            artifact["filename"] = name.into();
            artifact["size"] = bytes.len().into();
            artifact["sha256"] = util::sha256(bytes).into();
            artifact["format"] = "zip".into();
        }
        let operations = package["passthrough"]["operations"].as_array_mut().unwrap();
        operations.retain(|op| op["artifact"] != "skse64" && op["artifact"] != "address-library");
        for (path, bytes) in skse_members() {
            operations.push(json!({"op":"copy","artifact":"skse64","member":format!("skse64_2_03_01/{path}"),"root":"game","destination":path,"sha256":util::sha256(&bytes)}));
        }
        operations.push(json!({"op":"copy","artifact":"address-library","member":"SKSE/Plugins/versionlib-1-7-104-0.bin","root":"game","destination":LIBRARY_TARGET,"sha256":util::sha256(&library_database())}));
        fs::write(
            self.catalog.join("manifests/components.json"),
            serde_json::to_vec_pretty(&components).unwrap(),
        )
        .unwrap();
        fs::write(
            self.catalog.join("manifests/skycraft.json"),
            serde_json::to_vec_pretty(&package).unwrap(),
        )
        .unwrap();
    }
    #[cfg(windows)]
    fn manifests(&self) -> (Vec<u8>, Vec<u8>) {
        (
            fs::read(self.catalog.join("manifests/components.json")).unwrap(),
            fs::read(self.catalog.join("manifests/skycraft.json")).unwrap(),
        )
    }
    fn package(&self) -> Package {
        serde_json::from_slice(&fs::read(self.catalog.join("manifests/skycraft.json")).unwrap())
            .unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.catalog, args)
    }
    fn run_in(&self, catalog: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            .env("NOSBLOX_DATA_DIR", &self.data)
            .env("NOSBLOX_DOWNLOADS_DIR", &self.downloads)
            .env("APPDATA", &self.appdata)
            .env("LOCALAPPDATA", &self.local)
            .arg("--catalog-dir")
            .arg(catalog)
            .arg("--steam-root")
            .arg(self.root.join("steam"))
            .arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .output()
            .unwrap()
    }
    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    /// Runs a command expected to fail; returns (code, message) from stderr.
    fn failure(&self, args: &[&str]) -> (String, String) {
        let output = self.run(args);
        assert!(!output.status.success(), "{args:?} unexpectedly succeeded");
        assert!(output.stdout.is_empty(), "{args:?}: stdout must stay empty");
        let text = String::from_utf8(output.stderr).unwrap();
        let line = text.trim_end();
        assert!(!line.contains('\n'), "one line: {line}");
        let (code, message) = line.split_once(": ").unwrap();
        (code.to_owned(), message.to_owned())
    }
    fn place_skse(&self) {
        for (path, bytes) in skse_members() {
            let target = self.game.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, bytes).unwrap();
        }
    }
    fn cache_entries(&self) -> usize {
        fs::read_dir(self.data.join("cache"))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn component<'a>(value: &'a Value, id: &str) -> &'a Value {
    value["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap()
}

#[test]
fn components_list_reports_guide_cache_and_in_place_state() {
    let f = Fixture::new();
    let list = f.json(&["components", "list", "--json"]);
    let skse = component(&list, "skse64");
    assert_eq!(skse["title"], "SKSE64 (Skyrim Script Extender)");
    assert_eq!(skse["version"], "2.3.1");
    assert_eq!(skse["game_version"], "1.7.104.0");
    assert_eq!(skse["expected_filename"], SKSE_NAME);
    assert_eq!(skse["size"], f.skse.len());
    assert_eq!(skse["sha256"], util::sha256(&f.skse));
    assert!(
        skse["source_page"]
            .as_str()
            .unwrap()
            .starts_with("https://www.nexusmods.com/")
    );
    assert_eq!(skse["cached"], false);
    assert_eq!(skse["verified"], false);
    assert_eq!(skse["satisfied_in_place"], false);
    assert_eq!(
        skse["guide"]["file_label"],
        "Skyrim Script Extender (SKSE64) Steam"
    );
    assert_eq!(skse["guide"]["section"], "Main files");
    assert!(!skse["guide"]["steps"].as_array().unwrap().is_empty());
    assert!(skse["guide"]["avoid"].to_string().contains("GOG"));
    let library = component(&list, "address-library");
    assert_eq!(
        library["guide"]["file_label"],
        "Address Library All in One (1.7.104.0) v13"
    );
    assert_eq!(library["in_place"]["missing"], 1);
    // Already installed SKSE files with the pinned bytes are recognized in place.
    f.place_skse();
    let list = f.json(&["components", "list", "--json"]);
    let skse = component(&list, "skse64");
    assert_eq!(skse["satisfied_in_place"], true);
    assert_eq!(skse["in_place"]["matching"], 3);
    assert_eq!(
        component(&list, "address-library")["satisfied_in_place"],
        false
    );
    assert_eq!(f.cache_entries(), 0);
}

// SKSE import verifies PE version resources through the Windows version API.
#[cfg(windows)]
#[test]
fn import_identifies_a_renamed_download_by_hash_and_caches_it() {
    let f = Fixture::new();
    let before = f.manifests();
    let renamed = f.downloads.join(SKSE_NAME.replace(".zip", " (1).zip"));
    fs::write(&renamed, &f.skse).unwrap();
    let path = renamed.to_str().unwrap();
    // Without a component id the hash identifies it.
    let imported = f.json(&["components", "import", "--file", path, "--json"]);
    assert_eq!(imported["component"], "skse64");
    assert_eq!(imported["cached"], true);
    assert_eq!(imported["renamed"], true);
    assert_eq!(
        Path::new(imported["source_path"].as_str().unwrap()),
        renamed
    );
    assert_eq!(imported["manifests_changed"], false);
    assert!(f.data.join("cache").join(util::sha256(&f.skse)).is_file());
    // The explicit id form and a repeat import are accepted too.
    let again = f.json(&["components", "import", "skse64", "--file", path, "--json"]);
    assert_eq!(again["component"], "skse64");
    let list = f.json(&["components", "list", "--json"]);
    assert_eq!(component(&list, "skse64")["cached"], true);
    assert_eq!(component(&list, "address-library")["cached"], false);
    // The verified SKSE file offered to the Address Library step is refused plainly.
    let (code, message) = f.failure(&[
        "components",
        "import",
        "address-library",
        "--file",
        path,
        "--json",
    ]);
    assert_eq!(code, "WRONG_FILE");
    assert!(message.contains("not Address Library"), "{message}");
    assert_eq!(f.manifests(), before);
    assert_eq!(f.cache_entries(), 1);
}

#[test]
fn import_explains_wrong_files_with_stable_codes() {
    let f = Fixture::new();
    let write = |name: &str, bytes: &[u8]| {
        let path = f.downloads.join(name);
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let cases = [
        (
            write("skse_2_3_1.7z.crdownload", &f.skse[..20]),
            None,
            "INCOMPLETE_DOWNLOAD",
            "hasn't finished",
        ),
        (
            write(
                "Skyrim Script Extender (SKSE64) Steam.zip",
                &f.skse[..f.skse.len() - 40],
            ),
            None,
            "INCOMPLETE_DOWNLOAD",
            "cut off",
        ),
        (
            write("notes.txt", b"just some text"),
            Some("skse64"),
            "NOT_AN_ARCHIVE",
            ".7z or .zip",
        ),
        (
            write(
                "Skyrim Script Extender (SKSE64) Steam 30379 2.2.6.zip",
                &zip(&[
                    ("skse64_2_02_06/skse64_loader.exe", b"old loader"),
                    ("skse64_2_02_06/skse64_1_6_1170.dll", b"old runtime"),
                ]),
            ),
            None,
            "UNSUPPORTED_RUNTIME",
            "1.6.1170",
        ),
        (
            write(
                "Skyrim Script Extender (SKSE64) GOG.zip",
                &zip(&[
                    ("skse64_2_02_06_gog/skse64_loader.exe", b"gog loader"),
                    ("skse64_2_02_06_gog/skse64_1_6_1179.dll", b"gog runtime"),
                ]),
            ),
            Some("skse64"),
            "GOG_BUILD",
            "Steam",
        ),
        (
            write(
                "All in one (Special Edition).zip",
                &zip(&[("SKSE/Plugins/version-1-5-97-0.bin", b"se database")]),
            ),
            Some("address-library"),
            "SPECIAL_EDITION_1_5_97",
            "1.5.97",
        ),
        (
            write(
                "Address Library (Anniversary Edition).zip",
                &zip(&[("SKSE/Plugins/versionlib-1-6-1170-0.bin", b"ae database")]),
            ),
            Some("skse64"),
            "WRONG_FILE",
            "not SKSE64",
        ),
        (
            f.downloads.join("gone.zip").to_str().unwrap().to_owned(),
            None,
            "FILE_NOT_FOUND",
            "isn't there",
        ),
    ];
    for (path, id, expected, phrase) in cases {
        let mut args = vec!["components", "import", "--file", path.as_str(), "--json"];
        if let Some(id) = id {
            args.push(id);
        }
        let (code, message) = f.failure(&args);
        assert_eq!(code, expected, "{path}: {message}");
        assert!(message.contains(phrase), "{path}: {message}");
    }
    assert_eq!(f.cache_entries(), 0);
}

// SKSE import verifies PE version resources through the Windows version API.
#[cfg(windows)]
#[test]
fn scan_searches_downloads_vortex_mo2_and_dirs_and_imports_on_request() {
    let f = Fixture::new();
    let vortex = f.appdata.join("Vortex/downloads/skyrimse");
    let instance = f.local.join("ModOrganizer/Skyrim Special Edition");
    let mo2_downloads = f.root.join("Modding/MO2 Downloads");
    let extra = f.root.join("extra");
    for dir in [&vortex, &instance, &mo2_downloads, &extra] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(
        instance.join("ModOrganizer.ini"),
        format!(
            "[General]\ngameName=Skyrim Special Edition\n[Settings]\ndownload_directory=@ByteArray({})\n",
            mo2_downloads.to_str().unwrap().replace('\\', "/")
        ),
    )
    .unwrap();
    // First only an unfinished download and an old SKSE exist.
    fs::write(
        f.downloads
            .join("Address Library All in One (1.7.104.0) v13.zip.part"),
        &f.library[..10],
    )
    .unwrap();
    fs::write(
        extra.join("skse64_2_02_06.zip"),
        zip(&[("skse64_2_02_06/skse64_1_6_1170.dll", b"old runtime")]),
    )
    .unwrap();
    let dir = extra.to_str().unwrap();
    let report = f.json(&["components", "scan", "--json", "--dir", dir]);
    let sources: Vec<_> = report["searched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["source"].as_str().unwrap().to_owned(),
                s["exists"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        sources,
        [
            ("downloads".to_owned(), true),
            ("vortex".to_owned(), true),
            ("mo2".to_owned(), true),
            ("dir".to_owned(), true),
        ]
    );
    assert_eq!(
        Path::new(report["searched"][2]["path"].as_str().unwrap()),
        mo2_downloads
    );
    for id in ["skse64", "address-library"] {
        let item = component(&report, id);
        assert!(item["found"].is_null(), "{item}");
        assert_eq!(item["cached"], false);
        assert_eq!(item["satisfied_in_place"], false);
    }
    // The unfinished download is skipped; the old SKSE is explained.
    let diagnoses = report["diagnoses"].as_array().unwrap();
    assert_eq!(diagnoses.len(), 1, "{diagnoses:?}");
    assert_eq!(diagnoses[0]["code"], "UNSUPPORTED_RUNTIME");
    assert_eq!(diagnoses[0]["component"], "skse64");
    assert_eq!(
        Path::new(diagnoses[0]["path"].as_str().unwrap()),
        extra.join("skse64_2_02_06.zip")
    );
    // Browser-renamed verified copies in Vortex and the MO2 download folder.
    fs::write(vortex.join("SKSE (1).zip"), &f.skse).unwrap();
    fs::write(mo2_downloads.join("library-renamed.zip"), &f.library).unwrap();
    let report = f.json(&["components", "scan", "--json", "--dir", dir]);
    let skse = component(&report, "skse64");
    assert_eq!(skse["found"]["source"], "vortex");
    assert_eq!(
        Path::new(skse["found"]["path"].as_str().unwrap()),
        vortex.join("SKSE (1).zip")
    );
    assert_eq!(
        component(&report, "address-library")["found"]["source"],
        "mo2"
    );
    assert!(report["diagnoses"].as_array().unwrap().is_empty());
    // A plain scan is read-only.
    assert_eq!(f.cache_entries(), 0);
    let imported = f.json(&["components", "scan", "--json", "--import", "--dir", dir]);
    for id in ["skse64", "address-library"] {
        let item = component(&imported, id);
        assert_eq!(item["imported"], true, "{item}");
        assert_eq!(item["cached"], true, "{item}");
    }
    assert_eq!(f.cache_entries(), 2);
    // Relative extra folders are refused.
    let (code, _) = f.failure(&["components", "scan", "--json", "--dir", "relative"]);
    assert_eq!(code, "PATH_REQUIRED");
}

#[test]
fn plan_json_keeps_complete_installed_components_and_explains_partial_ones() {
    let f = Fixture::new();
    f.place_skse();
    let output = f.run(&["plan", "skycraft", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    let skse = component(&plan, "skse64");
    assert_eq!(skse["satisfied_in_place"], true);
    assert!(
        skse["note"]
            .as_str()
            .unwrap()
            .contains("never changes them")
    );
    assert_eq!(
        component(&plan, "address-library")["satisfied_in_place"],
        false
    );
    let kept: Vec<_> = plan["kept_in_place"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    assert_eq!(kept, SKSE_TARGETS);
    assert_eq!(
        plan["plan"]["verified_present"].as_array().unwrap().len(),
        3
    );
    let missing = plan["missing_components"].to_string();
    assert!(!missing.contains("skse64:"), "{missing}");
    assert!(missing.contains("address-library: check the original manual file"));
    // Kept native files still need approval; the unused SKSE archive does not.
    let native = plan["required_approvals"]["native"].to_string();
    assert!(native.contains("skse64_loader.exe") && native.contains("skse64_1_7_104.dll"));
    assert!(!native.contains(&util::sha256(&f.skse)));
    assert!(
        !plan["plan"]["source_artifacts"]
            .to_string()
            .contains(&util::sha256(&f.skse))
    );
    for list in ["adds", "overwrites"] {
        assert!(
            !plan[list].to_string().contains("skse64_loader.exe"),
            "{list}"
        );
    }
    // A different existing file: nothing is kept, and the plan says what happens.
    fs::write(
        f.game.join("skse64_1_7_104.dll"),
        b"older runtime from another release",
    )
    .unwrap();
    let plan: Value =
        serde_json::from_slice(&f.run(&["plan", "skycraft", "--json"]).stdout).unwrap();
    let skse = component(&plan, "skse64");
    assert_eq!(skse["satisfied_in_place"], false);
    assert_eq!(
        (skse["matching"].as_u64(), skse["different"].as_u64()),
        (Some(2), Some(1))
    );
    assert!(
        skse["note"]
            .as_str()
            .unwrap()
            .contains("puts your originals back")
    );
    assert!(plan["kept_in_place"].as_array().unwrap().is_empty());
    assert!(
        plan["missing_components"]
            .to_string()
            .contains("skse64: check the original manual file")
    );
    assert_eq!(f.cache_entries(), 0);
    assert!(!f.game.join(deploy::OWNER_MARKER).exists());
}

/// Deploys a synthetic change set while the player's own SKSE files stay in
/// place: the plan comes from the same presence check the CLI uses.
fn deploy_with_kept_skse(f: &Fixture) -> deploy::Ledger {
    f.place_skse();
    let presence = setup::presence(&f.package(), "skse64", &f.game).unwrap();
    assert!(presence.satisfied());
    let changes = vec![Change {
        path: "original.ini".into(),
        bytes: b"synthetic modified settings".to_vec(),
    }];
    let plan = deploy::plan_with_present(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec!["external worlds preserved".into()],
            full_baseline: true,
        },
        &changes,
        &presence.requirements,
    )
    .unwrap();
    let store = nosblox_core::trust::TrustStore::new(&f.data).unwrap();
    let collected = nosblox_core::reports::collect_plan(
        &f.data,
        &plan,
        Some(&changes),
        &nosblox_core::reports::Options::default(),
    );
    for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() {
        store.approve(&required.artifact, true).unwrap();
    }
    Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
        .unwrap()
        .install(plan, &changes)
        .unwrap()
}

#[test]
fn kept_skse_is_never_written_launch_checks_its_loader_and_uninstall_leaves_it() {
    let f = Fixture::new();
    let ledger = deploy_with_kept_skse(&f);
    assert_eq!(ledger.state, State::Deployed);
    assert!(
        ledger
            .plan
            .writes
            .iter()
            .all(|w| !SKSE_TARGETS.contains(&w.path.as_str()))
    );
    let status = f.json(&["status", "--json"]);
    let skse = &status[0]["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "skse64")
        .unwrap()
        .clone();
    assert_eq!(skse["satisfied_in_place"], true);
    assert_eq!(skse["kept_files"], 3);
    assert!(skse["kept_changed"].as_array().unwrap().is_empty());
    // The player later changes the loader: status shows it and launch refuses
    // before any process starts, with a plain remedy.
    let loader = f.game.join("skse64_loader.exe");
    let original = fs::read(&loader).unwrap();
    fs::write(&loader, b"some other loader").unwrap();
    let status = f.json(&["status", "--json"]);
    assert!(
        status[0]["components"]
            .to_string()
            .contains("\"kept_changed\":[\"skse64_loader.exe\"]")
    );
    // SkyCraft launch drift checks require Windows Job Objects.
    #[cfg(windows)]
    {
        let output = f.run(&["launch", "skycraft", "--yes", "--json"]);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.starts_with("VERSION_MISMATCH:"), "{error}");
        assert!(error.contains("already in your game folder"), "{error}");
        assert!(!f.data.join("sessions").exists());
    }
    // A changed kept script blocks verification too.
    fs::write(&loader, &original).unwrap();
    fs::write(f.game.join("Data/Scripts/actor.pex"), b"edited script").unwrap();
    let output = f.run(&["verify", "skycraft"]);
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("PRESENT_DRIFT:"));
    fs::write(
        f.game.join("Data/Scripts/actor.pex"),
        b"synthetic papyrus script",
    )
    .unwrap();
    let times: Vec<_> = SKSE_TARGETS
        .iter()
        .map(|p| fs::metadata(f.game.join(p)).unwrap().modified().unwrap())
        .collect();
    // Uninstall restores the owned change and leaves every kept file alone.
    let output = f.run(&["uninstall", "skycraft", "--yes", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(f.game.join("original.ini")).unwrap(),
        b"original settings"
    );
    for ((path, bytes), time) in skse_members().iter().zip(&times) {
        let file = f.game.join(path);
        assert_eq!(fs::read(&file).unwrap(), *bytes, "{path}");
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), *time);
    }
    assert!(f.run(&["verify", "skycraft", "--full"]).status.success());
    assert!(!f.game.join(deploy::OWNER_MARKER).exists());
}

#[test]
fn partial_existing_skse_is_replaced_with_backups_and_restored_on_uninstall() {
    let f = Fixture::new();
    // The player has an older loader and one matching script; the DLL is missing.
    fs::create_dir_all(f.game.join("Data/Scripts")).unwrap();
    fs::write(f.game.join("skse64_loader.exe"), b"player's older loader").unwrap();
    fs::write(
        f.game.join("Data/Scripts/actor.pex"),
        b"synthetic papyrus script",
    )
    .unwrap();
    let presence = setup::presence(&f.package(), "skse64", &f.game).unwrap();
    assert!(!presence.satisfied());
    assert_eq!(
        (presence.matching, presence.different, presence.missing),
        (1, 1, 1)
    );
    // Not satisfied in place: every target is planned, existing ones with pre-images.
    let changes: Vec<Change> = skse_members()
        .into_iter()
        .map(|(path, bytes)| Change {
            path: path.into(),
            bytes,
        })
        .collect();
    let plan = deploy::plan_with_present(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: true,
        },
        &changes,
        &[] as &[PresentRequirement],
    )
    .unwrap();
    let overwrites: Vec<_> = plan
        .writes
        .iter()
        .filter(|w| w.pre_sha256.is_some())
        .map(|w| w.path.as_str())
        .collect();
    assert_eq!(overwrites, ["skse64_loader.exe", "Data/Scripts/actor.pex"]);
    let store = nosblox_core::trust::TrustStore::new(&f.data).unwrap();
    let collected = nosblox_core::reports::collect_plan(
        &f.data,
        &plan,
        Some(&changes),
        &nosblox_core::reports::Options::default(),
    );
    for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() {
        store.approve(&required.artifact, true).unwrap();
    }
    let engine = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")]).unwrap();
    engine.install(plan, &changes).unwrap();
    assert_eq!(
        fs::read(f.game.join("skse64_loader.exe")).unwrap(),
        authored_pe([0, 2, 3, 1], 1)
    );
    let output = f.run(&["uninstall", "skycraft", "--yes", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(f.game.join("skse64_loader.exe")).unwrap(),
        b"player's older loader"
    );
    assert_eq!(
        fs::read(f.game.join("Data/Scripts/actor.pex")).unwrap(),
        b"synthetic papyrus script"
    );
    assert!(!f.game.join("skse64_1_7_104.dll").exists());
    assert!(f.run(&["verify", "skycraft", "--full"]).status.success());
}

#[test]
fn skse_installed_by_nosblox_is_not_reported_as_the_players_own_copy() {
    let f = Fixture::new();
    // nosblox installs SKSE itself: every target is an owned write.
    let changes: Vec<Change> = skse_members()
        .into_iter()
        .map(|(path, bytes)| Change {
            path: path.into(),
            bytes,
        })
        .collect();
    let plan = deploy::plan_with_present(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &f.game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: true,
        },
        &changes,
        &[] as &[PresentRequirement],
    )
    .unwrap();
    let store = nosblox_core::trust::TrustStore::new(&f.data).unwrap();
    let collected = nosblox_core::reports::collect_plan(
        &f.data,
        &plan,
        Some(&changes),
        &nosblox_core::reports::Options::default(),
    );
    for required in nosblox_core::approval::set(&plan, &collected.memo).unwrap() {
        store.approve(&required.artifact, true).unwrap();
    }
    let engine = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")]).unwrap();
    engine.install(plan, &changes).unwrap();
    // The files match the pin, but uninstall removes them, so neither list
    // nor scan may call them the player's own copy.
    let list = f.json(&["components", "list", "--json"]);
    let skse = component(&list, "skse64");
    assert_eq!(skse["satisfied_in_place"], false, "{skse}");
    assert_eq!(skse["installed_by_nosblox"], true, "{skse}");
    assert_eq!(
        component(&list, "address-library")["installed_by_nosblox"],
        false
    );
    let scan = f.json(&["components", "scan", "--json"]);
    assert_eq!(component(&scan, "skse64")["satisfied_in_place"], false);
    // After uninstall the files are gone and nothing is reported in place.
    let output = f.run(&["uninstall", "skycraft", "--yes", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!f.game.join("skse64_loader.exe").exists());
    let list = f.json(&["components", "list", "--json"]);
    let skse = component(&list, "skse64");
    assert_eq!(skse["satisfied_in_place"], false);
    assert_eq!(skse["installed_by_nosblox"], false);
    // The player's own copy kept in place by a deployment stays reported as such.
    let ledger = deploy_with_kept_skse(&f);
    assert_eq!(ledger.plan.verified_present.len(), 3);
    let list = f.json(&["components", "list", "--json"]);
    let skse = component(&list, "skse64");
    assert_eq!(skse["satisfied_in_place"], true, "{skse}");
    assert_eq!(skse["installed_by_nosblox"], false);
}

// SKSE import verifies PE version resources through the Windows version API.
#[cfg(windows)]
#[test]
fn repeated_import_scans_skip_cached_files_and_network_folders_are_refused() {
    let f = Fixture::new();
    fs::write(f.downloads.join("SKSE (1).zip"), &f.skse).unwrap();
    let first = f.json(&["components", "scan", "--json", "--import"]);
    let skse = component(&first, "skse64");
    assert_eq!(
        (skse["imported"].as_bool(), skse["cached"].as_bool()),
        (Some(true), Some(true))
    );
    let cache = f.data.join("cache");
    let modified: Vec<_> = fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().modified().unwrap())
        .collect();
    // A later watch tick finds the same file but neither re-verifies nor
    // re-imports it, and holds no operation lock while the player works.
    let _held = Engine::with_steam_roots(&f.data, vec![f.root.join("steam")])
        .unwrap()
        .lock()
        .unwrap();
    let again = f.json(&["components", "scan", "--json", "--import"]);
    let skse = component(&again, "skse64");
    assert_eq!(skse["cached"], true);
    assert_eq!(skse["imported"], false);
    assert!(skse["import_error"].is_null(), "{skse}");
    assert_eq!(skse["found"]["source"], "downloads");
    let after: Vec<_> = fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().modified().unwrap())
        .collect();
    assert_eq!(modified, after);
    // Network shares and device paths are refused as extra folders.
    #[cfg(windows)]
    for dir in [r"\nas\mods", "//nas/mods", r"\?\C:\Downloads"] {
        let (code, _) = f.failure(&["components", "scan", "--json", "--dir", dir]);
        assert_eq!(code, "PATH_REQUIRED", "{dir}");
    }
}

#[path = "../../nosblox-core/tests/test_paths.rs"]
mod test_paths;
