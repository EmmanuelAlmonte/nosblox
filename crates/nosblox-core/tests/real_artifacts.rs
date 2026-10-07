//! LOCAL REAL-ARTIFACT CHECKS. These read Emma's own manual downloads of the
//! proprietary SKSE and Address Library archives from D:\nosblox-test\downloads.
//! The archives are never copied into this repository, extracted to disk or
//! committed.
//!
//! Every test here is `#[ignore]`d, so a normal `cargo test` lists them as
//! "ignored" and never as passed. Run them deliberately on Emma's machine:
//!
//! ```text
//! cargo test --locked --offline -p nosblox-core --test real_artifacts -- --ignored
//! ```
//!
//! An explicit run fails, not skips, when a download is absent or differs from
//! the measured file, so it can never pass without checking the real bytes.
//! Reports must say whether these checks ran.
//!
//! Expected member manifests were measured independently: libarchive
//! (Windows tar.exe) for the .7z and Python's zipfile for the .zip.
use nosblox_core::components::{
    ArchiveFormat, ArchiveMember, ManualCheck, ManualSpec, establish_manual_pin, read_archive,
};
use nosblox_core::util::sha256;
use std::path::Path;

const SKSE_ARCHIVE: &str = r"D:\nosblox-test\downloads\Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94.7z";
const SKSE_SHA256: &str = "7bad616ed360823a027f8828801d91e3a4aa2eacd952023af7f3e31adb2ae250";
const ADDRESS_ARCHIVE: &str = r"D:\nosblox-test\downloads\Address Library All in One (1.7.104.0) v13 32444 13 2026-08-27T15-29Z Ae46W7Fw2.zip";
const ADDRESS_SHA256: &str = "be0c7c07fb63fd1c1403690d4797c7a8fdf8799118acceb605f285d7b0ee055f";

/// Returns the path after checking the download is Emma's measured file.
/// Panics when the file is absent: these tests only run when asked for.
fn local_artifact(path: &'static str, expected_sha256: &str) -> &'static Path {
    let path = Path::new(path);
    assert!(
        path.is_file(),
        "local real-artifact check needs {}; it is absent, so nothing was checked",
        path.display()
    );
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(
        sha256(&bytes),
        expected_sha256,
        "Local artifact differs from Emma's measured download"
    );
    path
}

/// SHA-256 of the sorted "path<TAB>sha256<LF>" list of every file member.
fn member_manifest(members: &[ArchiveMember]) -> String {
    let mut rows: Vec<String> = members
        .iter()
        .map(|m| format!("{}\t{}\n", m.path, m.sha256))
        .collect();
    rows.sort();
    sha256(rows.concat().as_bytes())
}

fn member<'a>(members: &'a [ArchiveMember], path: &str) -> &'a ArchiveMember {
    let matching: Vec<_> = members.iter().filter(|m| m.path == path).collect();
    assert_eq!(matching.len(), 1, "{path}");
    matching[0]
}

#[test]
#[ignore = "local real-artifact check: needs D:\\nosblox-test\\downloads; run with -- --ignored"]
fn local_real_artifact_skse_7z_reads_every_member_exactly() {
    let path = local_artifact(SKSE_ARCHIVE, SKSE_SHA256);
    let members = read_archive(path, ArchiveFormat::SevenZip).unwrap();
    assert_eq!(members.len(), 129);
    for m in &members {
        assert_eq!(m.sha256, sha256(&m.bytes), "{}", m.path);
    }
    assert_eq!(
        members.iter().map(|m| m.bytes.len() as u64).sum::<u64>(),
        2_420_443
    );
    assert_eq!(
        member_manifest(&members),
        "048e070cf46e0fec6b26beeea87d584704ebc173911c6ba9aed9f8e0d80935f9"
    );
    assert_eq!(
        member(&members, "skse64_2_03_01/skse64_loader.exe").sha256,
        "cde6ae26e7340a59c72fc113e7e5534087db5a86b7cb833876d2d1d84a39dd59"
    );
    assert_eq!(
        member(&members, "skse64_2_03_01/skse64_1_7_104.dll").sha256,
        "d5158f8c61a2257138692940ed27048c40d6ff62676e64791bdc83d4549fb94e"
    );
}

#[cfg(windows)]
#[test]
#[ignore = "local real-artifact check: needs D:\\nosblox-test\\downloads; run with -- --ignored"]
fn local_real_artifact_skse_7z_passes_manual_sanity() {
    let path = local_artifact(SKSE_ARCHIVE, SKSE_SHA256);
    let spec = ManualSpec {
        id: "skse64".into(),
        version: "2.3.1".into(),
        game_version: "1.7.104.0".into(),
        source_page: "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files".into(),
        instructions: vec!["Local real-artifact check.".into()],
        check: ManualCheck::Skse,
        pin: None,
    };
    let pin = establish_manual_pin(&spec, path, "2026-10-06", "Emma").unwrap();
    assert_eq!(pin.size, 952_607);
    assert_eq!(pin.sha256, SKSE_SHA256);
}

#[test]
#[ignore = "local real-artifact check: needs D:\\nosblox-test\\downloads; run with -- --ignored"]
fn local_real_artifact_address_library_zip_passes_format_5_sanity() {
    let path = local_artifact(ADDRESS_ARCHIVE, ADDRESS_SHA256);
    let members = read_archive(path, ArchiveFormat::Zip).unwrap();
    assert_eq!(members.len(), 24);
    assert_eq!(
        member_manifest(&members),
        "7ed327ccb65f3fe3f0f9e6bd946c15d352dd7a24d2e55c221c8dada6b486b338"
    );
    let library = member(&members, "SKSE/Plugins/versionlib-1-7-104-0.bin");
    assert_eq!(library.bytes.len(), 2_263_132);
    assert_eq!(
        library.sha256,
        "8aab3dd251d135b849bd983f86a4a205c920fa3e81f8e30c0e63ccfef9423842"
    );
    assert_eq!(library.bytes[..4], 5u32.to_le_bytes());
    let spec = ManualSpec {
        id: "address-library".into(),
        version: "13".into(),
        game_version: "1.7.104.0".into(),
        source_page: "https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files".into(),
        instructions: vec!["Local real-artifact check.".into()],
        check: ManualCheck::AddressLibrary,
        pin: None,
    };
    let pin = establish_manual_pin(&spec, path, "2026-10-06", "Emma").unwrap();
    assert_eq!(pin.size, 6_640_552);
    assert_eq!(pin.sha256, ADDRESS_SHA256);
}

/// Bounded listing (names only, no member decoding) agrees with the full read.
#[test]
#[ignore = "local real-artifact check: needs D:\\nosblox-test\\downloads; run with -- --ignored"]
fn local_real_artifact_listing_names_every_member_without_decoding() {
    for (path, hash, format, count) in [
        (SKSE_ARCHIVE, SKSE_SHA256, ArchiveFormat::SevenZip, 129),
        (ADDRESS_ARCHIVE, ADDRESS_SHA256, ArchiveFormat::Zip, 24),
    ] {
        let path = local_artifact(path, hash);
        let bytes = std::fs::read(path).unwrap();
        let mut listed = nosblox_core::components::list_archive(&bytes, format).unwrap();
        let mut read: Vec<String> = read_archive(path, format)
            .unwrap()
            .into_iter()
            .map(|m| m.path)
            .collect();
        listed.sort();
        read.sort();
        assert_eq!(listed.len(), count);
        assert_eq!(listed, read);
    }
}

/// The real archives are identified by content under a browser-style name, and
/// damaged copies of them are explained instead of accepted.
#[test]
#[ignore = "local real-artifact check: needs D:\\nosblox-test\\downloads; run with -- --ignored"]
fn local_real_artifact_renamed_copies_identify_and_damaged_copies_explain() {
    use nosblox_core::setup;
    let records: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manifests/components.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let specs: Vec<ManualSpec> = records["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap())
        .collect();
    let temp = std::env::temp_dir().join(format!(
        "nosblox-real-rename-{}",
        nosblox_core::util::unique_id()
    ));
    std::fs::create_dir(&temp).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(temp.clone());
    for (path, hash, id, extension) in [
        (SKSE_ARCHIVE, SKSE_SHA256, "skse64", "7z"),
        (ADDRESS_ARCHIVE, ADDRESS_SHA256, "address-library", "zip"),
    ] {
        let bytes = std::fs::read(local_artifact(path, hash)).unwrap();
        let renamed = temp.join(format!("download (1).{extension}"));
        std::fs::write(&renamed, &bytes).unwrap();
        assert_eq!(setup::identify(&renamed, &specs).unwrap().unwrap().id, id);
        let half = setup::diagnose_bytes("download.part1", &bytes[..bytes.len() / 2], &specs);
        assert_eq!(half.code, "INCOMPLETE_DOWNLOAD", "{id}: {}", half.message);
        let mut flipped = bytes.clone();
        flipped[1000] ^= 1;
        let changed = setup::diagnose_bytes("download", &flipped, &specs);
        assert_eq!(changed.code, "MODIFIED_COPY", "{id}: {}", changed.message);
        assert_eq!(changed.component.as_deref(), Some(id));
    }
}
