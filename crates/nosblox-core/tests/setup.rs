//! Synthetic fixtures only: authored archives in exclusive temporary folders.
//! Nothing here downloads, writes to a game, extracts to disk or executes.
use nosblox_core::cache::{ArtifactPin, Provenance};
use nosblox_core::catalog::Package;
use nosblox_core::components::{
    ArchiveFormat, ManualCheck, ManualSpec, list_archive, read_archive,
};
use nosblox_core::setup::{self, Location, Source};
use nosblox_core::util::{sha256, unique_id};
use serde_json::{Value, json};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-setup-test-{}", unique_id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        // The exclusive test root contains only authored fixtures.
        let _ = fs::remove_dir_all(&self.0);
    }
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

/// Stored ZIP; `bad_crc` records a wrong CRC so decoding (not listing) fails.
fn zip_with(entries: &[(&str, &[u8])], bad_crc: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let put16 = |v: &mut Vec<u8>, x: u16| v.extend(x.to_le_bytes());
    let put32 = |v: &mut Vec<u8>, x: u32| v.extend(x.to_le_bytes());
    for &(name, data) in entries {
        let crc = crc32(data) ^ u32::from(bad_crc);
        let offset = out.len() as u32;
        put32(&mut out, 0x04034b50);
        put16(&mut out, 20);
        put16(&mut out, 0x800);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put16(&mut out, 0);
        put32(&mut out, crc);
        put32(&mut out, data.len() as u32);
        put32(&mut out, data.len() as u32);
        put16(&mut out, name.len() as u16);
        put16(&mut out, 0);
        out.extend(name.as_bytes());
        out.extend(data);
        put32(&mut central, 0x02014b50);
        put16(&mut central, 0x314);
        put16(&mut central, 20);
        put16(&mut central, 0x800);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put32(&mut central, crc);
        put32(&mut central, data.len() as u32);
        put32(&mut central, data.len() as u32);
        put16(&mut central, name.len() as u16);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put16(&mut central, 0);
        put32(&mut central, 0x81a40000);
        put32(&mut central, offset);
        central.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    let size = central.len() as u32;
    out.extend(central);
    put32(&mut out, 0x06054b50);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, entries.len() as u16);
    put16(&mut out, entries.len() as u16);
    put32(&mut out, size);
    put32(&mut out, start);
    put16(&mut out, 0);
    out
}
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    zip_with(entries, false)
}
fn seven_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for &(name, bytes) in entries {
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file(name),
                Some(Cursor::new(bytes)),
            )
            .unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const SKSE_PAGE: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files";
const LIBRARY_PAGE: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files";

fn pinned(check: ManualCheck, bytes: &[u8], filename: &str) -> ManualSpec {
    let (id, version, page) = match check {
        ManualCheck::Skse => ("skse64", "2.3.1", SKSE_PAGE),
        ManualCheck::AddressLibrary => ("address-library", "13", LIBRARY_PAGE),
    };
    ManualSpec {
        id: id.into(),
        version: version.into(),
        game_version: "1.7.104.0".into(),
        source_page: page.into(),
        instructions: vec!["Synthetic fixture instructions.".into()],
        check,
        pin: Some(ArtifactPin {
            filename: filename.into(),
            size: bytes.len() as u64,
            sha256: sha256(bytes),
            provenance: Provenance {
                acquired_by: "Emma".into(),
                source_url: page.into(),
                acquired_on: "2026-10-06".into(),
            },
        }),
    }
}

/// Synthetic stand-ins for the two pinned archives (never real SKSE bytes).
fn verified() -> (Vec<u8>, Vec<u8>, Vec<ManualSpec>) {
    let skse = zip(&[
        ("skse64_2_03_01/skse64_loader.exe", b"synthetic loader"),
        ("skse64_2_03_01/skse64_1_7_104.dll", b"synthetic runtime"),
    ]);
    let library = zip(&[(
        "SKSE/Plugins/versionlib-1-7-104-0.bin",
        b"synthetic database, a little longer",
    )]);
    let specs = vec![
        pinned(
            ManualCheck::Skse,
            &skse,
            "Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94.zip",
        ),
        pinned(
            ManualCheck::AddressLibrary,
            &library,
            "Address Library All in One (1.7.104.0) v13 32444 13 2026-08-27T15-29Z Ae46W7Fw2.zip",
        ),
    ];
    (skse, library, specs)
}

fn repository(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../manifests")
        .join(name);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn guide_and_file_labels_follow_the_recorded_pins() {
    let records = repository("components.json");
    let specs: Vec<ManualSpec> = records["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap())
        .collect();
    let skse = specs.iter().find(|s| s.id == "skse64").unwrap();
    let library = specs.iter().find(|s| s.id == "address-library").unwrap();
    assert_eq!(
        setup::file_label(skse),
        "Skyrim Script Extender (SKSE64) Steam"
    );
    assert_eq!(
        setup::file_label(library),
        "Address Library All in One (1.7.104.0) v13"
    );
    let guide = setup::guide(skse);
    assert_eq!(guide.section, "Main files");
    assert!(
        guide
            .steps
            .iter()
            .any(|s| s.contains(&guide.file_label) && s.contains("2.3.1"))
    );
    assert!(guide.steps.iter().any(|s| s.contains(".7z")));
    assert!(guide.avoid.iter().any(|s| s.contains("GOG")));
    assert!(guide.avoid.iter().any(|s| s.contains("2.2.6")));
    let guide = setup::guide(library);
    assert!(guide.steps.iter().any(|s| s.contains(&guide.file_label)));
    assert!(guide.steps.iter().any(|s| s.contains(".zip")));
    assert!(guide.avoid.iter().any(|s| s.contains("Offsets")));
    assert!(guide.avoid.iter().any(|s| s.contains("1.5.97")));
    // Without a pin the label falls back to the documented file name.
    let mut unpinned = skse.clone();
    unpinned.pin = None;
    assert_eq!(
        setup::file_label(&unpinned),
        "Skyrim Script Extender (SKSE64) Steam"
    );
}

#[test]
fn identify_matches_pinned_content_under_any_name_and_reads_only_pinned_sizes() {
    let temp = Temp::new();
    let (skse, library, specs) = verified();
    let downloads = temp.dir("downloads");
    let renamed = downloads.join(
        "Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94 (1).zip",
    );
    fs::write(&renamed, &skse).unwrap();
    assert_eq!(
        setup::identify(&renamed, &specs).unwrap().unwrap().id,
        "skse64"
    );
    let anything = downloads.join("whatever.bin");
    fs::write(&anything, &library).unwrap();
    assert_eq!(
        setup::identify(&anything, &specs).unwrap().unwrap().id,
        "address-library"
    );
    // Same size, different bytes: not identified.
    let mut changed = skse.clone();
    let last = changed.len() - 30;
    changed[last] ^= 1;
    let same_size = downloads.join("same-size.zip");
    fs::write(&same_size, &changed).unwrap();
    assert!(setup::identify(&same_size, &specs).unwrap().is_none());
    // Reading refuses hardlinked inputs, so these prove which files are opened: a
    // file of any other size is never read, a pinned-size file is.
    let other = downloads.join("other-size.zip");
    fs::write(&other, b"different size entirely").unwrap();
    fs::hard_link(&other, downloads.join("other-alias.zip")).unwrap();
    assert!(setup::identify(&other, &specs).unwrap().is_none());
    fs::hard_link(&renamed, downloads.join("pinned-alias.zip")).unwrap();
    assert_eq!(
        setup::identify(&renamed, &specs).unwrap_err().code,
        "UNSAFE_FILE"
    );
}

#[test]
fn scan_finds_verified_files_skips_partials_and_explains_related_files() {
    let temp = Temp::new();
    let (skse, library, specs) = verified();
    let downloads = temp.dir("Downloads");
    let vortex = temp.dir("Vortex/downloads/skyrimse");
    let extra = temp.dir("extra");
    // Nothing verified yet: a partial Address Library download and an old SKSE.
    fs::write(
        downloads.join("Address Library All in One (1.7.104.0) v13 32444.zip.crdownload"),
        &library[..10],
    )
    .unwrap();
    fs::write(
        downloads.join("Skyrim Script Extender (SKSE64) Steam 30379 2.2.6.zip"),
        zip(&[
            ("skse64_2_02_06/skse64_loader.exe", b"old loader"),
            ("skse64_2_02_06/skse64_1_6_1170.dll", b"old runtime"),
        ]),
    )
    .unwrap();
    // Unrelated files are neither hashed nor explained.
    fs::write(downloads.join("holiday photos.zip"), vec![7u8; 4096]).unwrap();
    fs::write(downloads.join("notes.txt"), b"unrelated").unwrap();
    let locations = vec![
        Location::new(Source::Downloads, downloads.clone()),
        Location::new(Source::Vortex, vortex.clone()),
        Location::new(Source::Mo2, temp.0.join("missing-mo2/downloads")),
        Location::new(Source::Dir, extra.clone()),
        Location::new(Source::Dir, downloads.clone()),
    ];
    let report = setup::scan(&locations, &specs);
    assert!(report.found.is_empty());
    let codes: Vec<_> = report
        .diagnoses
        .iter()
        .map(|d| (d.code, d.component.as_deref()))
        .collect();
    // The unfinished download is skipped, not explained.
    assert_eq!(codes, [("UNSUPPORTED_RUNTIME", Some("skse64"))]);
    let old = report
        .diagnoses
        .iter()
        .find(|d| d.code == "UNSUPPORTED_RUNTIME")
        .unwrap();
    assert!(old.message.contains("1.6.1170"), "{}", old.message);
    assert!(old.message.contains("2.2.6"), "{}", old.message);
    assert!(old.message.contains("1.7.104"), "{}", old.message);
    assert_eq!(report.searched.len(), 5);
    assert!(!report.searched[2].exists);
    assert!(report.searched[0].exists);
    // Browser-renamed verified copies in Vortex and an extra folder are found; the
    // earlier wrong files no longer need explaining.
    fs::write(vortex.join("skse (1).zip"), &skse).unwrap();
    fs::write(extra.join("renamed library.zip"), &library).unwrap();
    let report = setup::scan(&locations, &specs);
    let found: Vec<_> = report
        .found
        .iter()
        .map(|f| (f.component.as_str(), f.source, f.path.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("skse64", Source::Vortex, vortex.join("skse (1).zip")),
            (
                "address-library",
                Source::Dir,
                extra.join("renamed library.zip")
            ),
        ]
    );
    assert!(report.diagnoses.is_empty(), "{:?}", report.diagnoses);
    // A partial name is skipped, even with the pinned bytes; every partial suffix.
    let only_partial = temp.dir("only-partial");
    for suffix in setup::PARTIAL_SUFFIXES {
        fs::write(only_partial.join(format!("skse.zip{suffix}")), &skse).unwrap();
    }
    let report = setup::scan(&[Location::new(Source::Dir, only_partial)], &specs);
    assert!(report.found.is_empty());
    assert!(report.diagnoses.is_empty(), "{:?}", report.diagnoses);
}

#[test]
fn scan_hashes_only_pinned_sizes_and_bounds_its_work() {
    let temp = Temp::new();
    let (skse, _, specs) = verified();
    let folder = temp.dir("many");
    // Many same-size impostors: hashing stops at the bound and nothing is found.
    let mut impostor = skse.clone();
    let last = impostor.len() - 30;
    impostor[last] ^= 1;
    for i in 0..(setup::MAX_HASHED + 8) {
        fs::write(folder.join(format!("impostor-{i:03}.bin")), &impostor).unwrap();
    }
    let report = setup::scan(&[Location::new(Source::Dir, folder.clone())], &specs);
    assert!(report.found.is_empty());
    assert!(report.diagnoses.len() <= setup::MAX_DIAGNOSED);
    // A hardlinked file of another size is never read, so it causes no diagnosis.
    let quiet = temp.dir("quiet");
    fs::write(quiet.join("big.iso"), vec![0u8; 100]).unwrap();
    fs::hard_link(quiet.join("big.iso"), quiet.join("alias.iso")).unwrap();
    let report = setup::scan(&[Location::new(Source::Dir, quiet)], &specs);
    assert!(report.found.is_empty() && report.diagnoses.is_empty());
}

#[test]
fn size_only_candidates_are_reported_only_when_recognized() {
    let temp = Temp::new();
    let (skse, _, specs) = verified();
    let folder = temp.dir("downloads");
    // An unrelated archive whose size is within a tenth of the SKSE pin.
    let base = zip(&[("photos/readme.txt", b"")]).len();
    let filler = vec![b'x'; skse.len() + 5 - base];
    let unrelated = zip(&[("photos/readme.txt", &filler)]);
    assert!(unrelated.len().abs_diff(skse.len()) <= skse.len() / 10);
    fs::write(folder.join("holiday.zip"), &unrelated).unwrap();
    let report = setup::scan(&[Location::new(Source::Dir, folder.clone())], &specs);
    assert!(report.diagnoses.is_empty(), "{:?}", report.diagnoses);
    // A same-size SKSE archive under an unrelated name is explained.
    let modified = zip(&[
        ("skse64_2_03_01/skse64_loader.exe", b"synthetic loadeR"),
        ("skse64_2_03_01/skse64_1_7_104.dll", b"synthetic runtime"),
    ]);
    assert_eq!(modified.len(), skse.len());
    fs::write(folder.join("download.zip"), &modified).unwrap();
    let report = setup::scan(&[Location::new(Source::Dir, folder)], &specs);
    assert_eq!(report.diagnoses.len(), 1, "{:?}", report.diagnoses);
    assert_eq!(report.diagnoses[0].code, "MODIFIED_COPY");
    assert_eq!(report.diagnoses[0].component.as_deref(), Some("skse64"));
}

#[test]
fn mo2_download_folders_come_from_instance_settings() {
    let temp = Temp::new();
    let root = temp.dir("ModOrganizer");
    let instance = |name: &str, ini: Option<&str>| {
        let dir = temp.dir(&format!("ModOrganizer/{name}"));
        if let Some(text) = ini {
            fs::write(dir.join("ModOrganizer.ini"), text).unwrap();
        }
        dir
    };
    let absolute = if cfg!(windows) {
        PathBuf::from("D:/Modding/Downloads")
    } else {
        temp.0.join("Modding/Downloads")
    };
    let base = if cfg!(windows) {
        PathBuf::from("C:/MO2/Base")
    } else {
        temp.0.join("MO2/Base")
    };
    let quoted = if cfg!(windows) {
        PathBuf::from(r"C:\Mods\dl")
    } else {
        temp.0.join("Mods/dl")
    };
    let a = instance(
        "A",
        Some(&format!(
            "[General]\ngameName=Skyrim Special Edition\n[Settings]\ndownload_directory=@ByteArray({})\n",
            absolute.display()
        )),
    );
    let b = instance(
        "B",
        Some(&format!(
            "[Settings]\nbase_directory={}\ndownload_directory=%BASE_DIR%/downloads\n",
            base.display()
        )),
    );
    let c = instance("C", None);
    let d = instance("D", Some("[Settings]\nmod_directory=%BASE_DIR%/mods\n"));
    let e = instance(
        "E",
        Some(&format!(
            "[Other]\ndownload_directory=X:/ignored\n[Settings]\ndownload_directory=\"{}\"\n",
            quoted.to_string_lossy().replace('\\', "\\\\")
        )),
    );
    let dirs = setup::mo2_download_dirs(&root);
    assert_eq!(dirs.len(), 5);
    assert_eq!(dirs[0], absolute);
    assert_eq!(dirs[1], base.join("downloads"));
    assert_eq!(dirs[2], c.join("downloads"));
    assert_eq!(dirs[3], d.join("downloads"));
    assert_eq!(dirs[4], quoted);
    assert_eq!(
        setup::parse_mo2_download_dir("[Settings]\ndownload_directory=dl\n", &a),
        a.join("dl")
    );
    assert_eq!(
        setup::parse_mo2_download_dir("[Settings]\ndownload_directory=%BASE_DIR%\n", &b),
        b
    );
    assert!(!e.join("downloads").exists());
    assert!(setup::mo2_download_dirs(&temp.0.join("absent")).is_empty());
}

fn diagnose(name: &str, bytes: &[u8], specs: &[ManualSpec]) -> setup::Diagnosis {
    setup::diagnose_bytes(name, bytes, specs)
}

#[test]
fn wrong_files_get_stable_codes_and_plain_messages() {
    let (skse, library, specs) = verified();
    /// (file name, bytes, expected code, expected component, phrase in the message)
    type Case<'a> = (&'a str, Vec<u8>, &'a str, Option<&'a str>, &'a str);
    let cases: Vec<Case> = vec![
        (
            "Skyrim Script Extender (SKSE64) GOG 30379 2.2.6.7z",
            seven_zip(&[
                ("skse64_2_02_06_gog/skse64_loader.exe", b"gog loader"),
                ("skse64_2_02_06_gog/skse64_1_6_1179.dll", b"gog runtime"),
            ]),
            "GOG_BUILD",
            Some("skse64"),
            "Steam",
        ),
        (
            "skse old.zip",
            zip(&[
                ("skse64_2_00_20/skse64_loader.exe", b"se loader"),
                ("skse64_2_00_20/skse64_1_5_97.dll", b"se runtime"),
            ]),
            "SPECIAL_EDITION_1_5_97",
            Some("skse64"),
            "1.5.97",
        ),
        (
            "skse.zip",
            zip(&[
                ("skse64_2_03_00/skse64_loader.exe", b"other release"),
                ("skse64_2_03_00/skse64_1_7_104.dll", b"other release"),
            ]),
            "WRONG_VERSION",
            Some("skse64"),
            "2.3.0",
        ),
        (
            "skse repack.zip",
            zip(&[
                ("skse64_2_03_01/skse64_loader.exe", b"repacked loader"),
                ("skse64_2_03_01/skse64_1_7_104.dll", b"repacked runtime"),
            ]),
            "MODIFIED_COPY",
            Some("skse64"),
            "isn't the exact file",
        ),
        (
            "sksevr.7z",
            seven_zip(&[("sksevr_2_00_12/sksevr_loader.exe", b"vr loader")]),
            "WRONG_FILE",
            Some("skse64"),
            "Skyrim VR",
        ),
        (
            "Address Library for SKSE Plugins.zip",
            zip(&[
                ("SKSE/Plugins/versionlib-1-6-1170-0.bin", b"ae database"),
                ("SKSE/Plugins/versionlib-1-6-1179-0.bin", b"ae database"),
            ]),
            "UNSUPPORTED_RUNTIME",
            Some("address-library"),
            "1.6.1170, 1.6.1179",
        ),
        (
            "All in one SE.zip",
            zip(&[("SKSE/Plugins/version-1-5-97-0.bin", b"se database")]),
            "SPECIAL_EDITION_1_5_97",
            Some("address-library"),
            "1.5.97",
        ),
        (
            "offsets.zip",
            zip(&[("offsets-1-6-1170-0.txt", b"id offset")]),
            "WRONG_FILE",
            Some("address-library"),
            "Offsets",
        ),
        (
            "library v12.zip",
            zip(&[
                ("SKSE/Plugins/versionlib-1-7-104-0.bin", b"older table"),
                ("SKSE/Plugins/version-1-5-97-0.bin", b"se table"),
            ]),
            "MODIFIED_COPY",
            Some("address-library"),
            "1.7.104",
        ),
        (
            "readme.zip",
            zip(&[("docs/readme.txt", b"unrelated archive")]),
            "WRONG_FILE",
            None,
            "doesn't contain",
        ),
        (
            "skse.7z",
            b"plain text, not an archive".to_vec(),
            "NOT_AN_ARCHIVE",
            Some("skse64"),
            ".7z or .zip",
        ),
        (
            "download.zip",
            b"<!DOCTYPE html><html><body>Nexus</body></html>".to_vec(),
            "NOT_AN_ARCHIVE",
            None,
            "web page",
        ),
        (
            "skse.rar",
            b"Rar!\x1a\x07\x01\x00rest".to_vec(),
            "WRONG_FILE",
            Some("skse64"),
            "RAR",
        ),
        (
            "Address Library.zip",
            library[..library.len() / 2].to_vec(),
            "INCOMPLETE_DOWNLOAD",
            Some("address-library"),
            "cut off",
        ),
        (
            "skse.7z",
            seven_zip(&[("skse64_2_03_01/skse64_loader.exe", b"loader")])[..40].to_vec(),
            "INCOMPLETE_DOWNLOAD",
            Some("skse64"),
            "cut off",
        ),
    ];
    for (name, bytes, code, component, phrase) in cases {
        let found = diagnose(name, &bytes, &specs);
        assert_eq!(found.code, code, "{name}: {}", found.message);
        assert_eq!(found.component.as_deref(), component, "{name}");
        assert!(found.message.contains(phrase), "{name}: {}", found.message);
        assert!(!found.message.contains('\n'), "{name}");
    }
    // The right archive kinds name what to click instead.
    let wrong = diagnose(
        "x.zip",
        &zip(&[("skse64_2_02_06/skse64_1_6_1170.dll", b"old")]),
        &specs,
    );
    assert!(
        wrong
            .message
            .contains("Skyrim Script Extender (SKSE64) Steam")
    );
    // Verified archives classify as their own kind (callers check the pin first).
    assert_eq!(diagnose("a.zip", &skse, &specs).code, "MODIFIED_COPY");
}

#[test]
fn diagnosis_of_paths_handles_partial_empty_missing_and_changing_files() {
    let temp = Temp::new();
    let (_, _, specs) = verified();
    let folder = temp.dir("files");
    let partial = folder.join("skse.7z.crdownload");
    assert_eq!(
        setup::diagnose(&partial, &specs).code,
        "INCOMPLETE_DOWNLOAD"
    );
    assert_eq!(
        setup::diagnose(&partial, &specs).component.as_deref(),
        Some("skse64")
    );
    let empty = folder.join("Address Library.zip");
    fs::write(&empty, b"").unwrap();
    assert_eq!(setup::diagnose(&empty, &specs).code, "INCOMPLETE_DOWNLOAD");
    assert_eq!(
        setup::diagnose(&folder.join("gone.zip"), &specs).code,
        "FILE_NOT_FOUND"
    );
    assert_eq!(setup::diagnose(&folder, &specs).code, "NOT_AN_ARCHIVE");
    // A file the diagnosis may not read safely is reported, not opened.
    let linked = folder.join("linked.zip");
    fs::write(&linked, b"PK\x03\x04 linked").unwrap();
    fs::hard_link(&linked, folder.join("linked-alias.zip")).unwrap();
    assert_eq!(setup::diagnose(&linked, &specs).code, "UNREADABLE_FILE");
}

#[test]
fn diagnosis_lists_member_names_without_decoding_member_bytes() {
    // A wrong CRC fails decoding, but the bounded listing still explains the file.
    let temp = Temp::new();
    let bytes = zip_with(
        &[("skse64_2_02_06/skse64_1_6_1170.dll", b"old runtime")],
        true,
    );
    let file = temp.0.join("crc.zip");
    fs::write(&file, &bytes).unwrap();
    assert!(read_archive(&file, ArchiveFormat::Zip).is_err());
    assert_eq!(
        list_archive(&bytes, ArchiveFormat::Zip).unwrap(),
        ["skse64_2_02_06/skse64_1_6_1170.dll"]
    );
    let (_, _, specs) = verified();
    assert_eq!(
        setup::diagnose_bytes("old.zip", &bytes, &specs).code,
        "UNSUPPORTED_RUNTIME"
    );
    // Listing keeps the archive admission guards.
    let escape = zip(&[("../escape.dll", b"x")]);
    assert!(list_archive(&escape, ArchiveFormat::Zip).is_err());
}

/// The repository package with the SKSE copy operations replaced by three
/// synthetic targets.
fn package_with_targets(targets: &[(&str, &[u8])]) -> Package {
    let mut package = repository("skycraft.json");
    let operations = package["passthrough"]["operations"].as_array_mut().unwrap();
    operations.retain(|op| op["artifact"] != "skse64");
    for (path, bytes) in targets {
        operations.push(json!({"op":"copy","artifact":"skse64","member":format!("w/{path}"),"root":"game","destination":path,"sha256":sha256(bytes)}));
    }
    serde_json::from_value(package).unwrap()
}

#[test]
fn presence_requires_every_target_file_with_its_pinned_hash() {
    let temp = Temp::new();
    let game = temp.dir("game");
    let targets: [(&str, &[u8]); 3] = [
        ("skse64_loader.exe", b"synthetic loader"),
        ("skse64_1_7_104.dll", b"synthetic runtime"),
        ("Data/Scripts/actor.pex", b"synthetic script"),
    ];
    let package = package_with_targets(&targets);
    let none = setup::presence(&package, "skse64", &game).unwrap();
    assert_eq!((none.total, none.missing, none.satisfied()), (3, 3, false));
    assert!(none.note("SKSE").contains("removes them again"));
    fs::create_dir_all(game.join("Data/Scripts")).unwrap();
    for (path, bytes) in targets {
        fs::write(game.join(path), bytes).unwrap();
    }
    let all = setup::presence(&package, "skse64", &game).unwrap();
    assert!(all.satisfied());
    assert_eq!(all.requirements.len(), 3);
    assert_eq!(all.requirements[0].path, "skse64_loader.exe");
    assert!(all.note("SKSE").contains("leaves them in place"));
    fs::write(game.join("skse64_1_7_104.dll"), b"older runtime").unwrap();
    fs::remove_file(game.join("Data/Scripts/actor.pex")).unwrap();
    let partial = setup::presence(&package, "skse64", &game).unwrap();
    assert_eq!(
        (partial.matching, partial.different, partial.missing),
        (1, 1, 1)
    );
    assert!(!partial.satisfied());
    assert!(partial.note("SKSE").contains("puts your originals back"));
    // A directory where a file belongs is different, never satisfied.
    fs::remove_file(game.join("skse64_1_7_104.dll")).unwrap();
    fs::create_dir(game.join("skse64_1_7_104.dll")).unwrap();
    assert_eq!(
        setup::presence(&package, "skse64", &game)
            .unwrap()
            .different,
        1
    );
    // Components the package does not copy are never satisfied.
    assert!(
        !setup::presence(&package, "unknown", &game)
            .unwrap()
            .satisfied()
    );
}

#[test]
fn skse_plugin_downloads_are_not_reported_as_wrong_skse_files() {
    let temp = Temp::new();
    let (skse, _, specs) = verified();
    let folder = temp.dir("vortex");
    // Ordinary SKSE plugins, as Vortex/MO2 users keep many of: a readable one,
    // an unreadable one and one close to the SKSE pin size.
    let plugin = zip(&[("SKSE/Plugins/EngineFixes.dll", b"plugin")]);
    fs::write(
        folder.join("Engine Fixes - SKSE64 Plugin-17230-7-0-19.zip"),
        &plugin,
    )
    .unwrap();
    fs::write(
        folder.join("powerofthree's Tweaks SKSE-51073-1-2.7z"),
        b"not really an archive",
    )
    .unwrap();
    let base = zip(&[("SKSE/Plugins/Close.dll", b"")]).len();
    let filler = vec![b'x'; skse.len() + 3 - base];
    fs::write(
        folder.join("Close SKSE plugin.zip"),
        zip(&[("SKSE/Plugins/Close.dll", &filler)]),
    )
    .unwrap();
    for i in 0..(setup::MAX_DIAGNOSED + 4) {
        fs::write(folder.join(format!("A{i:02} SKSE plugin.zip")), &plugin).unwrap();
    }
    // The one real wrong SKSE file sorts last by name but is still explained.
    fs::write(
        folder.join("zz skse64_2_03_01_gog.zip"),
        zip(&[("skse64_2_03_01_gog/skse64_1_7_104.dll", b"gog runtime")]),
    )
    .unwrap();
    let report = setup::scan(&[Location::new(Source::Vortex, folder)], &specs);
    let codes: Vec<_> = report
        .diagnoses
        .iter()
        .map(|d| (d.code, d.component.as_deref()))
        .collect();
    assert_eq!(
        codes,
        [("GOG_BUILD", Some("skse64"))],
        "{:?}",
        report.diagnoses
    );
    // An explicit import of a plugin still gets a plain explanation.
    let direct = setup::diagnose_bytes("Engine Fixes - SKSE64 Plugin.zip", &plugin, &specs);
    assert_eq!(direct.code, "WRONG_FILE");
    assert!(!direct.evidence);
}

#[test]
fn network_and_device_folders_are_never_searched() {
    let temp = Temp::new();
    let local = temp.dir("local");
    assert!(setup::is_local_path(&local));
    assert!(!setup::is_local_path(Path::new("relative/folder")));
    #[cfg(windows)]
    for path in [
        r"\nas\mods\downloads",
        "//nas/mods/downloads",
        r"\?\C:\Downloads",
        r"\.\C:\Downloads",
        r"\?\UNC\nas\mods",
        r"C:relative",
    ] {
        assert!(!setup::is_local_path(Path::new(path)), "{path}");
        let location = Location::new(Source::Mo2, PathBuf::from(path));
        assert!(!location.exists, "{path}");
        assert!(location.skipped.is_some(), "{path}");
    }
    let location = Location::new(Source::Dir, local);
    assert!(location.exists && location.skipped.is_none());
    // An MO2 setting naming a share is listed but skipped, never opened.
    let instance = temp.dir("ModOrganizer/Share");
    fs::write(
        instance.join("ModOrganizer.ini"),
        "[Settings]\ndownload_directory=@ByteArray(//nas/mods/downloads)\n",
    )
    .unwrap();
    let dirs = setup::mo2_download_dirs(&temp.0.join("ModOrganizer"));
    assert_eq!(dirs, [PathBuf::from("//nas/mods/downloads")]);
    #[cfg(windows)]
    assert!(!Location::new(Source::Mo2, dirs[0].clone()).exists);
}

#[path = "test_paths.rs"]
mod test_paths;
