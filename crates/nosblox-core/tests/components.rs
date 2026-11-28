//! Synthetic fixtures only: no retail executables, archives or game-root writes.
use nosblox_core::cache::{ArtifactPin, Cache, Provenance};
use nosblox_core::components::{
    ArchiveFormat, ManualCheck, ManualSpec, establish_manual_pin, read_archive, verify_manual,
};
use nosblox_core::util::{sha256, unique_id};
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!("nosblox-components-test-{}", unique_id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        // The exclusive test root contains only authored fixtures.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pin(file: &Path) -> ArtifactPin {
    let bytes = fs::read(file).unwrap();
    ArtifactPin {
        filename: file.file_name().unwrap().to_str().unwrap().into(),
        size: bytes.len() as u64,
        sha256: sha256(&bytes),
        provenance: Provenance {
            acquired_by: "Emma".into(),
            source_url: "https://example.org/official".into(),
            acquired_on: "2026-10-05".into(),
        },
    }
}

fn u16_into(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend(value.to_le_bytes());
}
fn u32_into(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend(value.to_le_bytes());
}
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

// Author raw stored ZIP records so tests can represent duplicates and hostile
// metadata which a well-behaved archive writer deliberately refuses to emit.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut result = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let offset = result.len() as u32;
        u32_into(&mut result, 0x04034b50);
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
        u32_into(&mut central, 0x02014b50);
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
        u32_into(
            &mut central,
            if name.ends_with('/') {
                0x41ed0010
            } else {
                0x81a40000
            },
        );
        u32_into(&mut central, offset);
        central.extend(name.as_bytes());
    }
    let start = result.len() as u32;
    let size = central.len() as u32;
    result.extend(central);
    u32_into(&mut result, 0x06054b50);
    u16_into(&mut result, 0);
    u16_into(&mut result, 0);
    u16_into(&mut result, entries.len() as u16);
    u16_into(&mut result, entries.len() as u16);
    u32_into(&mut result, size);
    u32_into(&mut result, start);
    u16_into(&mut result, 0);
    result
}

fn central_positions(bytes: &[u8]) -> Vec<usize> {
    bytes
        .windows(4)
        .enumerate()
        .filter_map(|(i, b)| (b == b"PK\x01\x02").then_some(i))
        .collect()
}

fn seven_zip(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for &(name, bytes, attributes) in entries {
        let mut entry = sevenz_rust2::ArchiveEntry::new_file(name);
        if let Some(value) = attributes {
            entry.has_windows_attributes = true;
            entry.windows_attributes = value;
        }
        writer
            .push_archive_entry(entry, Some(Cursor::new(bytes)))
            .unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn zip_roundtrip_returns_hashes_and_no_extraction() {
    let temp = Temp::new();
    let archive = temp.file(
        "good.zip",
        &zip(&[
            ("wrapper/", b""),
            ("wrapper/Data/readme.txt", b"authored"),
            ("empty", b""),
        ]),
    );
    let members = read_archive(&archive, ArchiveFormat::Zip).unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].path, "wrapper/Data/readme.txt");
    assert_eq!(members[0].bytes, b"authored");
    assert_eq!(members[0].sha256, sha256(b"authored"));
    assert!(!temp.0.join("wrapper").exists());
}

#[test]
fn deflate_zip_roundtrip() {
    let temp = Temp::new();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "Data/a.txt",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
    writer.write_all(b"synthetic deflate payload").unwrap();
    let file = temp.file("deflate.zip", &writer.finish().unwrap().into_inner());
    assert_eq!(
        read_archive(&file, ArchiveFormat::Zip).unwrap()[0].bytes,
        b"synthetic deflate payload"
    );
}

#[test]
fn seven_zip_roundtrip_including_empty_file() {
    let temp = Temp::new();
    let file = temp.file(
        "good.7z",
        &seven_zip(&[
            ("wrapper/a", b"authored 7z bytes", None),
            ("wrapper/empty", b"", None),
        ]),
    );
    let members = read_archive(&file, ArchiveFormat::SevenZip).unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].bytes, b"authored 7z bytes");
    assert_eq!(members[0].sha256, sha256(b"authored 7z bytes"));
    assert!(!temp.0.join("wrapper").exists());
}

#[test]
fn encoded_seven_zip_header_roundtrip() {
    let temp = Temp::new();
    let names: Vec<String> = (0..64)
        .map(|i| format!("a/long-common-header-prefix/file-{i:04}.txt"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|s| (s.as_str(), b"authored".as_slice(), None))
        .collect();
    let bytes = seven_zip(&entries);
    let header_offset = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize + 32;
    assert_eq!(
        bytes[header_offset], 0x17,
        "Fixture must exercise encoded-header guard"
    );
    let file = temp.file("header.7z", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::SevenZip).unwrap().len(),
        64
    );
}

/// Rewrite a sevenz-rust2 encoded header into the layout 7-Zip itself writes
/// (as in the real SKSE 2.3.1 archive): no packed-stream CRC, the header CRC in
/// UnpackInfo and no SubStreamsInfo. sevenz-rust2's writer cannot emit it.
fn seven_zip_tool_encoded_header(bytes: &[u8]) -> Vec<u8> {
    let offset = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize + 32;
    let mut header = bytes[offset..].to_vec();
    assert_eq!(
        &header[..2],
        &[0x17, 6],
        "Fixture must use an encoded header"
    );
    let varint_len = |first: u8| 1 + first.leading_ones() as usize;
    let mut at = 2;
    at += varint_len(header[at]);
    assert_eq!(&header[at..at + 2], &[1, 9], "One packed header stream");
    at += 2;
    at += varint_len(header[at]);
    assert_eq!(&header[at..at + 2], &[10, 1], "Packed-stream CRC");
    assert_eq!(header[at + 6], 0);
    header.drain(at..at + 6);
    let tail = header.len() - 10;
    assert_eq!(
        &header[tail..tail + 4],
        &[0, 8, 10, 1],
        "SubStreamsInfo CRC"
    );
    assert_eq!(&header[tail + 8..], &[0, 0]);
    let crc: [u8; 4] = header[tail + 4..tail + 8].try_into().unwrap();
    header.truncate(tail);
    header.extend([10, 1]);
    header.extend(crc);
    header.extend([0, 0]);
    let mut result = bytes[..offset].to_vec();
    result[20..28].copy_from_slice(&(header.len() as u64).to_le_bytes());
    put32(&mut result, 28, crc32(&header));
    let start = crc32(&result[12..32]);
    put32(&mut result, 8, start);
    result.extend(header);
    result
}

#[test]
fn seven_zip_tool_encoded_header_without_substreams_reads_every_member() {
    let temp = Temp::new();
    let names: Vec<String> = (0..64)
        .map(|i| format!("wrapper/Data/Scripts/file-{i:04}.pex"))
        .collect();
    let contents: Vec<Vec<u8>> = (0..64)
        .map(|i| format!("authored member {i}").into_bytes())
        .collect();
    let mut entries: Vec<_> = names
        .iter()
        .zip(&contents)
        .map(|(n, c)| (n.as_str(), c.as_slice(), None))
        .collect();
    entries.push(("wrapper/empty", b"".as_slice(), None));
    let bytes = seven_zip_tool_encoded_header(&seven_zip(&entries));
    let file = temp.file("tool.7z", &bytes);
    let members = read_archive(&file, ArchiveFormat::SevenZip).unwrap();
    assert_eq!(members.len(), 65);
    for (name, content) in names.iter().zip(&contents) {
        let member = members.iter().find(|m| &m.path == name).unwrap();
        assert_eq!(&member.bytes, content);
        assert_eq!(member.sha256, sha256(content));
    }
    assert!(!temp.0.join("wrapper").exists());
}

#[test]
fn seven_zip_tool_encoded_header_crc_is_still_verified() {
    let temp = Temp::new();
    let names: Vec<String> = (0..64)
        .map(|i| format!("a/long-common-header-prefix/file-{i:04}.txt"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|s| (s.as_str(), b"authored".as_slice(), None))
        .collect();
    let mut bytes = seven_zip_tool_encoded_header(&seven_zip(&entries));
    // Flip the decoded-header CRC stored in UnpackInfo, then re-seal the
    // start header so only the UnpackInfo CRC can catch the change.
    let offset = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize + 32;
    let crc_at = bytes.len() - 6;
    assert_eq!(&bytes[crc_at - 2..crc_at], &[10, 1]);
    bytes[crc_at] ^= 1;
    let header_crc = crc32(&bytes[offset..]);
    put32(&mut bytes, 28, header_crc);
    let start = crc32(&bytes[12..32]);
    put32(&mut bytes, 8, start);
    let file = temp.file("bad-crc.7z", &bytes);
    let error = read_archive(&file, ArchiveFormat::SevenZip).unwrap_err();
    assert_eq!(error.code, "INVALID_ARCHIVE");
    assert!(error.message.contains("Checksum"), "{}", error.message);
}

#[test]
fn unsafe_paths_rejected_for_both_formats() {
    let temp = Temp::new();
    for name in [
        "../escape",
        "/absolute",
        "C:/drive",
        "//server/share",
        "\\\\server\\share",
        "Data\\bad",
        "a:b",
        "NUL.txt",
        "NUL .txt",
        "COM1",
        "LPT².txt",
        "CONIN$",
        "trailing.",
        "trailing ",
        "a/../b",
        "a//b",
        "a/./b",
        "a\0b",
        "bad?.txt",
    ] {
        let file = temp.file("bad.zip", &zip(&[(name, b"hostile")]));
        assert!(
            read_archive(&file, ArchiveFormat::Zip).is_err(),
            "ZIP admitted {name:?}"
        );
        let file = temp.file("bad.7z", &seven_zip(&[(name, b"hostile", None)]));
        assert!(
            read_archive(&file, ArchiveFormat::SevenZip).is_err(),
            "7z admitted {name:?}"
        );
    }
    assert!(!temp.0.parent().unwrap().join("escape").exists());
}

#[test]
fn duplicate_and_prefix_paths_rejected_for_both_formats() {
    let temp = Temp::new();
    for names in [
        ["same", "same"],
        ["Data/a", "data/A"],
        ["unicode/Ä", "unicode/ä"],
        ["unicode/I", "unicode/ı"],
        ["file", "file/child"],
        ["dir/", "DIR/"],
    ] {
        let file = temp.file("bad.zip", &zip(&[(names[0], b""), (names[1], b"")]));
        assert!(read_archive(&file, ArchiveFormat::Zip).is_err());
        let file = temp.file(
            "bad.7z",
            &seven_zip(&[(names[0], b"", None), (names[1], b"", None)]),
        );
        assert!(read_archive(&file, ArchiveFormat::SevenZip).is_err());
    }
}

#[test]
fn link_reparse_and_special_attributes_rejected() {
    let temp = Temp::new();
    for attribute in [0xa1ff0000, 0x81a40400, 0x11ff0000, 0x61ff0000] {
        let mut bytes = zip(&[("link", b"target")]);
        let central = central_positions(&bytes)[0];
        put32(&mut bytes, central + 38, attribute);
        let file = temp.file("link.zip", &bytes);
        assert_eq!(
            read_archive(&file, ArchiveFormat::Zip).unwrap_err().code,
            "ARCHIVE_LINK"
        );
        let file = temp.file(
            "link.7z",
            &seven_zip(&[("link", b"target", Some(attribute))]),
        );
        assert_eq!(
            read_archive(&file, ArchiveFormat::SevenZip)
                .unwrap_err()
                .code,
            "ARCHIVE_LINK"
        );
    }
}

#[test]
fn encrypted_zip_is_rejected_before_decode() {
    let temp = Temp::new();
    let mut bytes = zip(&[("secret", b"ciphertext")]);
    let central = central_positions(&bytes)[0];
    put16(&mut bytes, 6, 0x801);
    put16(&mut bytes, central + 8, 0x801);
    let file = temp.file("encrypted.zip", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::Zip).unwrap_err().code,
        "ARCHIVE_ENCRYPTED"
    );
}

#[test]
fn member_and_total_size_limits_precede_decode() {
    let temp = Temp::new();
    let mut bytes = zip(&[("oversized", b"tiny")]);
    let central = central_positions(&bytes)[0];
    put32(&mut bytes, central + 24, 128 * 1024 * 1024 + 1);
    let file = temp.file("file-bound.zip", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::Zip).unwrap_err().code,
        "ARCHIVE_LIMIT"
    );
    let mut bytes = zip(&[
        ("a", b"x"),
        ("b", b"x"),
        ("c", b"x"),
        ("d", b"x"),
        ("e", b"x"),
    ]);
    for offset in central_positions(&bytes) {
        put32(&mut bytes, offset + 24, 128 * 1024 * 1024);
    }
    let file = temp.file("total-bound.zip", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::Zip).unwrap_err().code,
        "ARCHIVE_LIMIT"
    );
}

#[test]
fn entry_limit_rejected_before_zip_allocation() {
    let temp = Temp::new();
    let mut bytes = zip(&[]);
    put16(&mut bytes, 8, 16_385);
    put16(&mut bytes, 10, 16_385);
    let file = temp.file("count.zip", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::Zip).unwrap_err().code,
        "ARCHIVE_LIMIT"
    );
}

#[test]
fn dishonest_size_crc_and_local_names_fail_closed() {
    let temp = Temp::new();
    for modification in 0..3 {
        let mut bytes = zip(&[("a.txt", b"payload")]);
        let central = central_positions(&bytes)[0];
        match modification {
            0 => put32(&mut bytes, central + 24, 1),
            1 => bytes[35] ^= 1,
            _ => bytes[30] = b'b',
        }
        let file = temp.file("bad.zip", &bytes);
        assert!(read_archive(&file, ArchiveFormat::Zip).is_err());
    }
}

#[test]
fn excessive_seven_header_dictionary_rejected_before_decode() {
    let temp = Temp::new();
    // Encoded StreamsInfo: one LZMA2 coder requesting the 4 GiB dictionary.
    let header = [
        0x17, 6, 0, 1, 9, 1, 0, 7, 11, 1, 0, 1, 0x21, 0x21, 1, 40, 12, 1, 0, 0,
    ];
    let mut bytes = vec![0u8; 32];
    bytes[..6].copy_from_slice(b"7z\xbc\xaf\x27\x1c");
    bytes[20..28].copy_from_slice(&(header.len() as u64).to_le_bytes());
    bytes.extend(header);
    let file = temp.file("dictionary.7z", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::SevenZip)
            .unwrap_err()
            .code,
        "ARCHIVE_LIMIT"
    );
}

fn seven_varint(bytes: &mut Vec<u8>, value: u64) {
    for following in 0..8 {
        let high = value >> (following * 8);
        if high < (1u64 << (7 - following)) {
            bytes.push(((0xffu16 << (8 - following)) as u8) | high as u8);
            for i in 0..following {
                bytes.push((value >> (i * 8)) as u8);
            }
            return;
        }
    }
    bytes.push(0xff);
    bytes.extend(value.to_le_bytes());
}

fn seven_raw_header(header: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 32];
    bytes[..8].copy_from_slice(b"7z\xbc\xaf\x27\x1c\0\x04");
    bytes[12..20].copy_from_slice(&(packed.len() as u64).to_le_bytes());
    bytes[20..28].copy_from_slice(&(header.len() as u64).to_le_bytes());
    put32(&mut bytes, 28, crc32(header));
    let crc = crc32(&bytes[12..32]);
    put32(&mut bytes, 8, crc);
    bytes.extend(packed);
    bytes.extend(header);
    bytes
}

#[test]
fn seven_zip_member_and_total_limits_precede_decode() {
    let temp = Temp::new();
    for (count, size) in [(1, 128 * 1024 * 1024 + 1), (5, 128 * 1024 * 1024)] {
        let mut header = vec![1, 4, 6, 0, count, 9];
        header.extend(std::iter::repeat_n(1, count as usize));
        header.extend([0, 7, 11, count, 0]);
        for _ in 0..count {
            header.extend([1, 1, 0]);
        } // one COPY coder per block
        header.push(12);
        for _ in 0..count {
            seven_varint(&mut header, size);
        }
        header.extend([0, 8, 0, 0, 5, count, 17]);
        header.push(1 + count * 4);
        header.push(0);
        for index in 0..count {
            header.extend([b'a' + index, 0, 0, 0]);
        }
        header.extend([0, 0]);
        let file = temp.file(
            "size-bound.7z",
            &seven_raw_header(&header, &vec![b'x'; count as usize]),
        );
        assert_eq!(
            read_archive(&file, ArchiveFormat::SevenZip)
                .unwrap_err()
                .code,
            "ARCHIVE_LIMIT"
        );
    }
}

/// Review finding analyser-1: a folder with a coder that declares no output
/// stream made the size check index past the crate's unpack sizes and panic.
/// The header guard refuses a coder without an input or an output stream.
#[test]
fn seven_zip_coder_without_an_output_or_input_stream_is_refused() {
    let temp = Temp::new();
    // One folder, one file `a`. `folder` is the coder count, the coders and
    // what follows them; pack streams and unpack sizes are 1 byte each.
    let header = |packs: u8, folder: &[u8], unpack_sizes: u8| {
        let mut header = vec![1, 4, 6, 0, packs, 9];
        header.extend(std::iter::repeat_n(1, packs as usize));
        header.extend([0, 7, 11, 1, 0]);
        header.extend(folder);
        header.push(12);
        header.extend(std::iter::repeat_n(1, unpack_sizes as usize));
        header.extend([0, 8, 0, 0, 5, 1, 17, 5, 0, b'a', 0, 0, 0, 0, 0]);
        header
    };
    for (name, bytes) in [
        // 1 in / 1 out and 1 in / 0 out, then the two packed stream indexes.
        (
            "no-output.7z",
            seven_raw_header(
                &header(2, &[2, 0x11, 0, 1, 1, 0x11, 0, 1, 0, 0, 1], 1),
                b"xy",
            ),
        ),
        // 2 in / 1 out and 0 in / 1 out, then one bind pair.
        (
            "no-input.7z",
            seven_raw_header(
                &header(1, &[2, 0x11, 0, 2, 1, 0x11, 0, 0, 1, 0, 1], 2),
                b"x",
            ),
        ),
    ] {
        let file = temp.file(name, &bytes);
        assert_eq!(
            read_archive(&file, ArchiveFormat::SevenZip)
                .unwrap_err()
                .code,
            "INVALID_ARCHIVE",
            "{name}"
        );
    }
    // Control: one coder with the explicit counts 1 in / 1 out is read.
    let file = temp.file(
        "explicit.7z",
        &seven_raw_header(&header(1, &[1, 0x11, 0, 1, 1], 1), b"x"),
    );
    let members = read_archive(&file, ArchiveFormat::SevenZip).unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(
        (members[0].path.as_str(), &members[0].bytes[..]),
        ("a", &b"x"[..])
    );
}

#[test]
fn seven_zip_entry_count_and_header_size_precede_metadata_allocation() {
    let temp = Temp::new();
    let mut header = vec![1, 5];
    seven_varint(&mut header, 16_385);
    let file = temp.file("entry-bound.7z", &seven_raw_header(&header, &[]));
    assert_eq!(
        read_archive(&file, ArchiveFormat::SevenZip)
            .unwrap_err()
            .code,
        "ARCHIVE_LIMIT"
    );
    let mut bytes = seven_raw_header(&[1, 0], &[]);
    bytes[20..28].copy_from_slice(&(8u64 * 1024 * 1024 + 1).to_le_bytes());
    let file = temp.file("header-bound.7z", &bytes);
    assert_eq!(
        read_archive(&file, ArchiveFormat::SevenZip)
            .unwrap_err()
            .code,
        "ARCHIVE_LIMIT"
    );
}

#[test]
fn encrypted_seven_zip_header_is_rejected_before_decode() {
    let temp = Temp::new();
    let header = [
        0x17, 6, 0, 1, 9, 1, 0, 7, 11, 1, 0, 1, 4, 6, 0xf1, 7, 1, 12, 1, 0, 0,
    ];
    let file = temp.file("encrypted.7z", &seven_raw_header(&header, b"x"));
    assert_eq!(
        read_archive(&file, ArchiveFormat::SevenZip)
            .unwrap_err()
            .code,
        "ARCHIVE_ENCRYPTED"
    );
}

#[cfg(windows)]
#[test]
fn cache_and_archive_refuse_junction_ancestors_and_cache_entries() {
    let temp = Temp::new();
    let directory = temp.0.join("actual");
    fs::create_dir(&directory).unwrap();
    let original = directory.join("original.zip");
    fs::write(&original, zip(&[("a", b"fixture")])).unwrap();
    let alias = temp.0.join("alias");
    let output = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(&alias)
        .arg(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Cannot author fixture junction: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(Cache::new(&alias.join("data")).is_err());
    assert!(read_archive(&alias.join("original.zip"), ArchiveFormat::Zip).is_err());
    let cache = Cache::new(&temp.0.join("data")).unwrap();
    assert!(
        cache
            .import(&alias.join("original.zip"), &pin(&original))
            .is_err()
    );
    fs::remove_dir(&alias).unwrap();
    let destination = temp.0.join("data/cache").join(pin(&original).sha256);
    let output = std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(destination.as_os_str().to_string_lossy().replace('/', "\\"))
        .arg(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Fixture junction failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(cache.import(&original, &pin(&original)).is_err());
    assert_eq!(fs::read(&original).unwrap(), zip(&[("a", b"fixture")]));
    fs::remove_dir(&destination).unwrap();
}

#[test]
fn cache_exact_import_reuses_verified_content() {
    let temp = Temp::new();
    let file = temp.file("original.zip", b"local-only authored artifact");
    let pin = pin(&file);
    let cache = Cache::new(&temp.0.join("data")).unwrap();
    let destination = cache.import(&file, &pin).unwrap();
    assert_eq!(destination, temp.0.join("data/cache").join(&pin.sha256));
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&file).unwrap());
    assert_eq!(cache.import(&file, &pin).unwrap(), destination);
    assert_eq!(fs::read_dir(temp.0.join("data/cache")).unwrap().count(), 1);
}

#[test]
fn cache_rejects_size_hash_and_unresolved_pin_but_not_a_renamed_copy() {
    let temp = Temp::new();
    let file = temp.file("original.zip", b"fixture");
    let good = pin(&file);
    let cache = Cache::new(&temp.0.join("data")).unwrap();
    for change in 0..4 {
        let mut bad = good.clone();
        match change {
            0 => bad.size += 1,
            1 => bad.sha256 = "0".repeat(64),
            2 => bad.sha256 = "UNRESOLVED".into(),
            _ => bad.filename = "../escape.zip".into(),
        }
        assert!(cache.import(&file, &bad).is_err());
    }
    assert_eq!(fs::read_dir(temp.0.join("data/cache")).unwrap().count(), 0);
    // The recorded filename is provenance; identical bytes under another name match.
    let renamed = temp.file("original (1).zip", b"fixture");
    let destination = cache.import(&renamed, &good).unwrap();
    assert_eq!(destination, temp.0.join("data/cache").join(&good.sha256));
    assert_eq!(fs::read(&destination).unwrap(), b"fixture");
}

#[test]
fn cache_preserves_corrupt_existing_entry() {
    let temp = Temp::new();
    let file = temp.file("original.zip", b"fixture");
    let pin = pin(&file);
    let cache = Cache::new(&temp.0.join("data")).unwrap();
    let destination = temp.0.join("data/cache").join(&pin.sha256);
    fs::write(&destination, b"corrupt").unwrap();
    assert_eq!(cache.import(&file, &pin).unwrap_err().code, "CACHE_CORRUPT");
    assert_eq!(fs::read(&destination).unwrap(), b"corrupt");
}

#[test]
fn hardlinked_input_and_cache_entry_are_refused() {
    let temp = Temp::new();
    let file = temp.file("original.zip", b"fixture");
    let pin = pin(&file);
    let cache = Cache::new(&temp.0.join("data")).unwrap();
    let alias = temp.0.join("alias.zip");
    fs::hard_link(&file, &alias).unwrap();
    assert_eq!(cache.import(&file, &pin).unwrap_err().code, "UNSAFE_FILE");
    fs::remove_file(&alias).unwrap();
    let destination = cache.import(&file, &pin).unwrap();
    fs::hard_link(&destination, &alias).unwrap();
    assert!(cache.import(&file, &pin).is_err());
    assert_eq!(fs::read(&destination).unwrap(), b"fixture");
}

#[test]
fn serde_denies_unknown_pin_provenance_and_spec_fields() {
    let temp = Temp::new();
    let file = temp.file("a.zip", b"fixture");
    let mut value = serde_json::to_value(pin(&file)).unwrap();
    value["network_url"] = "https://example.org/download".into();
    assert!(serde_json::from_value::<ArtifactPin>(value).is_err());
    let mut value = serde_json::to_value(pin(&file)).unwrap();
    value["provenance"]["independent_digest"] = "invented".into();
    assert!(serde_json::from_value::<ArtifactPin>(value).is_err());
    let mut value = serde_json::to_value(address_spec()).unwrap();
    value["download"] = true.into();
    assert!(serde_json::from_value::<ManualSpec>(value).is_err());
}

fn address_spec() -> ManualSpec {
    ManualSpec {
        id: "address-library".into(),
        version: "13".into(),
        game_version: "1.7.104.0".into(),
        source_page: "https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files".into(),
        instructions: vec![
            "Download the All in One (1.7.104.0) v13 file through your own Nexus account.".into(),
        ],
        check: ManualCheck::AddressLibrary,
        pin: None,
    }
}

fn address_bytes(runtime: [u32; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    u32_into(&mut bytes, 2);
    for part in runtime {
        u32_into(&mut bytes, part);
    }
    u32_into(&mut bytes, 12);
    bytes.extend(b"SkyrimSE.exe");
    u32_into(&mut bytes, 8);
    u32_into(&mut bytes, 1);
    // Type 0: authored absolute ID and address; never a retail table.
    bytes.push(0);
    bytes.extend(1u64.to_le_bytes());
    bytes.extend(0x1000u64.to_le_bytes());
    bytes
}

#[test]
fn first_manual_address_pin_and_later_exact_match() {
    let temp = Temp::new();
    let data = address_bytes([1, 7, 104, 0]);
    let file = temp.file(
        "Emma-original.zip",
        &zip(&[("wrapper/Data/SKSE/Plugins/versionlib-1-7-104-0.bin", &data)]),
    );
    let mut spec = address_spec();
    assert_eq!(
        verify_manual(&spec, &file).unwrap_err().code,
        "UNRESOLVED_PIN"
    );
    let pinned = establish_manual_pin(&spec, &file, "2026-10-05", "Emma").unwrap();
    assert_eq!(pinned.filename, "Emma-original.zip");
    assert_eq!(pinned.sha256, sha256(&fs::read(&file).unwrap()));
    assert_eq!(pinned.provenance.acquired_by, "Emma");
    spec.pin = Some(pinned.clone());
    assert_eq!(verify_manual(&spec, &file).unwrap().len(), 1);
    assert_eq!(
        establish_manual_pin(&spec, &file, "2026-10-06", "Emma").unwrap(),
        pinned
    );
}

#[test]
fn later_renamed_copy_is_the_same_file_but_size_and_hash_mismatch_never_repin() {
    let temp = Temp::new();
    let data = address_bytes([1, 7, 104, 0]);
    let original = zip(&[("versionlib-1-7-104-0.bin", &data)]);
    let file = temp.file("original.zip", &original);
    let mut spec = address_spec();
    spec.pin = Some(establish_manual_pin(&spec, &file, "2026-10-05", "Emma").unwrap());
    // Identity is the pinned content: a browser-renamed copy is accepted, and the
    // recorded pin (including its original filename) never changes.
    for name in ["original (1).zip", "renamed.zip", "no-extension"] {
        let renamed = temp.file(name, &original);
        assert_eq!(verify_manual(&spec, &renamed).unwrap().len(), 1, "{name}");
        assert_eq!(
            establish_manual_pin(&spec, &renamed, "2026-10-06", "Emma").unwrap(),
            *spec.pin.as_ref().unwrap(),
            "{name}"
        );
    }
    assert_eq!(spec.pin.as_ref().unwrap().filename, "original.zip");
    let mut changed = original.clone();
    changed[50] ^= 1;
    fs::write(&file, changed).unwrap();
    assert_eq!(
        verify_manual(&spec, &file).unwrap_err().code,
        "PIN_MISMATCH"
    );
    fs::write(&file, b"different size").unwrap();
    assert_eq!(
        verify_manual(&spec, &file).unwrap_err().code,
        "PIN_MISMATCH"
    );
}

#[test]
fn address_library_seven_zip_pin_finds_actual_nested_runtime() {
    let temp = Temp::new();
    let data = address_bytes([1, 7, 104, 0]);
    let file = temp.file(
        "authored.7z",
        &seven_zip(&[("arbitrary/Plugins/versionlib-1-7-104-0.bin", &data, None)]),
    );
    let mut spec = address_spec();
    spec.pin = Some(establish_manual_pin(&spec, &file, "2026-10-05", "Emma").unwrap());
    assert_eq!(verify_manual(&spec, &file).unwrap()[0].bytes, data);
}

#[test]
fn address_wrong_runtime_missing_empty_duplicate_and_forged_header_fail() {
    let temp = Temp::new();
    let wrong = address_bytes([1, 6, 1170, 0]);
    let correct = address_bytes([1, 7, 104, 0]);
    for entries in [
        vec![("versionlib-1-6-1170-0.bin", correct.as_slice())],
        vec![("versionlib-1-7-104-0.bin", b"".as_slice())],
        vec![("versionlib-1-7-104-0.bin", wrong.as_slice())],
        vec![
            ("a/versionlib-1-7-104-0.bin", correct.as_slice()),
            ("b/versionlib-1-7-104-0.bin", correct.as_slice()),
        ],
        vec![("versionlib-1-7-104-0.bin", b"not a real header".as_slice())],
    ] {
        let file = temp.file("wrong.zip", &zip(&entries));
        let error = establish_manual_pin(&address_spec(), &file, "2026-10-05", "Emma").unwrap_err();
        assert!(error.message.contains("nexusmods.com"));
        assert!(error.message.contains("own Nexus account"));
    }
}

/// Authored format-5 header (measured layout of v13's 1.7.x databases) with a
/// tiny synthetic table; never retail offsets.
fn address_v5_bytes(runtime: [u32; 4], name: &[u8], entries: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::new();
    u32_into(&mut bytes, 5);
    for part in runtime {
        u32_into(&mut bytes, part);
    }
    let mut field = [0u8; 64];
    field[..name.len()].copy_from_slice(name);
    bytes.extend(field);
    u32_into(&mut bytes, 8);
    u32_into(&mut bytes, 0);
    u32_into(&mut bytes, entries.len() as u32);
    for &entry in entries {
        u32_into(&mut bytes, entry);
    }
    bytes
}

const V5_TABLE: [u32; 4] = [0, 0x1000, 0x1010, 0];

#[test]
fn address_format_5_header_establishes_pin() {
    let temp = Temp::new();
    let data = address_v5_bytes([1, 7, 104, 0], b"SkyrimSE.exe", &V5_TABLE);
    assert_eq!(data.len(), 96 + 4 * V5_TABLE.len());
    let file = temp.file(
        "aio.zip",
        &zip(&[
            (
                "SKSE/Plugins/versionlib-1-6-1179-0.bin",
                &address_bytes([1, 6, 1179, 0]),
            ),
            ("SKSE/Plugins/versionlib-1-7-104-0.bin", &data),
        ]),
    );
    let mut spec = address_spec();
    spec.pin = Some(establish_manual_pin(&spec, &file, "2026-10-06", "Emma").unwrap());
    assert_eq!(verify_manual(&spec, &file).unwrap().len(), 2);
}

#[test]
fn address_format_5_wrong_runtime_executable_and_truncation_fail() {
    let temp = Temp::new();
    let good = address_v5_bytes([1, 7, 104, 0], b"SkyrimSE.exe", &V5_TABLE);
    let mut cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "wrong runtime",
            address_v5_bytes([1, 7, 99, 0], b"SkyrimSE.exe", &V5_TABLE),
            "does not match runtime 1.7.104.0",
        ),
        (
            "wrong executable",
            address_v5_bytes([1, 7, 104, 0], b"SkyrimVR.exe", &V5_TABLE),
            "different executable",
        ),
        (
            "unterminated name",
            address_v5_bytes([1, 7, 104, 0], &[b'A'; 64], &V5_TABLE),
            "not terminated",
        ),
        (
            "truncated table",
            good[..good.len() - 2].to_vec(),
            "empty or truncated",
        ),
        (
            "truncated header",
            good[..90].to_vec(),
            "header is truncated",
        ),
        (
            "empty table",
            address_v5_bytes([1, 7, 104, 0], b"SkyrimSE.exe", &[]),
            "empty or truncated",
        ),
        (
            "no addresses",
            address_v5_bytes([1, 7, 104, 0], b"SkyrimSE.exe", &[0, 0, 0]),
            "no addresses",
        ),
        (
            "non-zero ID 0",
            address_v5_bytes([1, 7, 104, 0], b"SkyrimSE.exe", &[7, 0x1000]),
            "non-zero ID 0",
        ),
        (
            "trailing data",
            [good.as_slice(), &[0, 0, 0, 0]].concat(),
            "trailing data",
        ),
        (
            "unknown format",
            [&[4u8, 0, 0, 0][..], &good[4..]].concat(),
            "format 2 or 5",
        ),
    ];
    let mut bytes = good.clone();
    bytes[20 + 12 + 3] = b'x';
    cases.push(("name field trailing data", bytes, "trailing data"));
    let mut bytes = good.clone();
    put32(&mut bytes, 84, 4);
    cases.push(("32-bit pointers", bytes, "pointer width"));
    let mut bytes = good.clone();
    put32(&mut bytes, 88, 1);
    cases.push(("pointer high word", bytes, "pointer width"));
    for (case, data, expected) in cases {
        let file = temp.file(
            "v5.zip",
            &zip(&[("SKSE/Plugins/versionlib-1-7-104-0.bin", &data)]),
        );
        let error = establish_manual_pin(&address_spec(), &file, "2026-10-06", "Emma").unwrap_err();
        assert_eq!(error.code, "MANUAL_RUNTIME", "{case}: {}", error.message);
        assert!(
            error.message.contains(expected),
            "{case}: {}",
            error.message
        );
        assert!(error.message.contains("nexusmods.com"), "{case}");
    }
}

#[test]
fn address_format_2_header_still_checked() {
    let temp = Temp::new();
    let good = address_bytes([1, 7, 104, 0]);
    let mut wrong_executable = good.clone();
    wrong_executable[24..36].copy_from_slice(b"SkyrimVR.exe");
    for (data, expected) in [
        (good[..good.len() - 17].to_vec(), "empty or truncated"),
        (good[..30].to_vec(), "header is truncated"),
        (wrong_executable, "different executable"),
    ] {
        let file = temp.file("v2.zip", &zip(&[("versionlib-1-7-104-0.bin", &data)]));
        let error = establish_manual_pin(&address_spec(), &file, "2026-10-06", "Emma").unwrap_err();
        assert_eq!(error.code, "MANUAL_RUNTIME", "{}", error.message);
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

#[test]
fn unresolved_manual_values_and_provenance_are_denied() {
    let temp = Temp::new();
    let data = address_bytes([1, 7, 104, 0]);
    let file = temp.file("authored.zip", &zip(&[("versionlib-1-7-104-0.bin", &data)]));
    for acquired in ["", "UNRESOLVED"] {
        assert!(establish_manual_pin(&address_spec(), &file, acquired, "Emma").is_err());
        assert!(establish_manual_pin(&address_spec(), &file, "2026-10-05", acquired).is_err());
    }
    let mut spec = address_spec();
    spec.version = "UNRESOLVED".into();
    assert!(establish_manual_pin(&spec, &file, "2026-10-05", "Emma").is_err());
    let mut spec = address_spec();
    spec.source_page = "http://unofficial.example".into();
    assert!(establish_manual_pin(&spec, &file, "2026-10-05", "Emma").is_err());
}

fn skse_spec() -> ManualSpec {
    ManualSpec { id:"skse64".into(), version:"2.3.1".into(), game_version:"1.7.104.0".into(), source_page:"https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files".into(), instructions:vec!["Download the Steam AE build for 1.7.104 using the official SKSE page and your Nexus account.".into()], check:ManualCheck::Skse, pin:None }
}

// Fully authored x64 PE with a minimal RT_VERSION tree and VS_FIXEDFILEINFO.
// This fixture is data only and has no executable entry point or game bytes.
// Synthetic PE version resources are read through the Windows version API.
#[cfg(windows)]
fn authored_pe(version: [u16; 4]) -> Vec<u8> {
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
    bytes
}

#[cfg(windows)]
#[test]
fn authored_windows_pe_resource_reads_actual_version() {
    let temp = Temp::new();
    let file = temp.file("authored-check.exe", &authored_pe([0, 2, 3, 1]));
    assert_eq!(
        nosblox_core::detect::executable_version(&file)
            .unwrap()
            .as_deref(),
        Some("0.2.3.1")
    );
}

#[cfg(windows)]
#[test]
fn skse_actual_loader_resource_and_runtime_dll_establish_pin() {
    let temp = Temp::new();
    let loader = authored_pe([0, 2, 3, 1]);
    let file = temp.file(
        "original.7z",
        &seven_zip(&[
            ("wrapper/skse64_loader.exe", &loader, None),
            ("wrapper/skse64_1_7_104.dll", &loader, None),
        ]),
    );
    let mut spec = skse_spec();
    spec.pin = Some(establish_manual_pin(&spec, &file, "2026-10-05", "Emma").unwrap());
    assert_eq!(verify_manual(&spec, &file).unwrap().len(), 2);
}

#[cfg(windows)]
#[test]
fn skse_rejects_actual_loader_version_runtime_basename_and_dll_version() {
    let temp = Temp::new();
    let good = authored_pe([0, 2, 3, 1]);
    let old = authored_pe([0, 2, 2, 6]);
    let wrong_layout = authored_pe([2, 3, 1, 0]);
    for entries in [
        vec![
            ("skse64_loader.exe", wrong_layout.as_slice()),
            ("skse64_1_7_104.dll", good.as_slice()),
        ],
        vec![
            ("skse64_loader.exe", old.as_slice()),
            ("skse64_1_7_104.dll", good.as_slice()),
        ],
        vec![
            ("skse64_loader.exe", good.as_slice()),
            ("skse64_1_6_1170.dll", good.as_slice()),
        ],
        vec![
            ("skse64_loader.exe", good.as_slice()),
            ("skse64_1_7_104.dll", old.as_slice()),
        ],
        vec![
            ("a/skse64_loader.exe", good.as_slice()),
            ("b/skse64_loader.exe", good.as_slice()),
            ("a/skse64_1_7_104.dll", good.as_slice()),
        ],
        vec![
            ("a/skse64_loader.exe", good.as_slice()),
            ("b/skse64_1_7_104.dll", good.as_slice()),
        ],
    ] {
        let file = temp.file("bad.zip", &zip(&entries));
        assert!(establish_manual_pin(&skse_spec(), &file, "2026-10-05", "Emma").is_err());
    }
}

#[test]
fn skse_never_substitutes_old_spec_or_fake_loader() {
    let temp = Temp::new();
    let file = temp.file(
        "fake.zip",
        &zip(&[
            ("skse64_loader.exe", b"not PE"),
            ("skse64_1_7_104.dll", b"not PE"),
        ]),
    );
    assert!(establish_manual_pin(&skse_spec(), &file, "2026-10-05", "Emma").is_err());
    let mut spec = skse_spec();
    spec.version = "2.2.6".into();
    assert_eq!(
        establish_manual_pin(&spec, &file, "2026-10-05", "Emma")
            .unwrap_err()
            .code,
        "UNSUPPORTED_RUNTIME"
    );
}

/// LOCAL REAL-ARTIFACT CHECK, read-only: no download, no game-folder write, no
/// launch, and the real data folder is never read implicitly. The 7z guard is
/// shared with the install path, so a change to it is checked against the
/// pinned SKSE archive:
///
/// ```text
/// NOSBLOX_TEST_SKSE_ARCHIVE=<path> cargo test --locked --offline -p nosblox-core \
///     --test components real_skse -- --ignored
/// ```
///
/// An explicit run fails, not skips, when the file is absent or is another file.
#[test]
#[ignore = "reads the real cached SKSE archive named by NOSBLOX_TEST_SKSE_ARCHIVE"]
fn real_skse_archive_still_reads_through_the_seven_zip_guard() {
    const SHA256: &str = "7bad616ed360823a027f8828801d91e3a4aa2eacd952023af7f3e31adb2ae250";
    let path = std::env::var_os("NOSBLOX_TEST_SKSE_ARCHIVE")
        .map(PathBuf::from)
        .expect("set NOSBLOX_TEST_SKSE_ARCHIVE to the cached archive; nothing was checked");
    assert!(
        path.is_file(),
        "{} is absent, so nothing was checked",
        path.display()
    );
    assert_eq!(
        sha256(&fs::read(&path).unwrap()),
        SHA256,
        "this is not the pinned SKSE archive"
    );
    let members = read_archive(&path, ArchiveFormat::SevenZip).unwrap();
    println!("{} members", members.len());
    assert!(
        members
            .iter()
            .any(|member| member.path.ends_with("skse64_loader.exe"))
    );
}

#[path = "test_paths.rs"]
mod test_paths;
