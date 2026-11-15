//! Guarded in-memory archive reads and permanent manual acquisition checks.
pub use crate::cache::{ArtifactPin, Provenance};
use crate::cache::{official_url, read_local, resolved, verify_bytes};
use crate::util::{reject_link, sha256, unique_id, validate_rel};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::Path;

pub const MAX_ENTRIES: usize = 16_384;
pub const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArchiveFormat {
    Zip,
    SevenZip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveMember {
    pub path: String,
    pub bytes: Vec<u8>,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ManualCheck {
    Skse,
    AddressLibrary,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualSpec {
    pub id: String,
    pub version: String,
    pub game_version: String,
    pub source_page: String,
    pub instructions: Vec<String>,
    pub check: ManualCheck,
    pub pin: Option<ArtifactPin>,
}

impl ManualSpec {
    /// User-facing acquisition steps, also attached to all admission failures.
    pub fn user_steps(&self) -> String {
        format!(
            "Manually acquire {} {} for Skyrim {} from {}. {} Select the original downloaded archive; nosblox never downloads it.",
            self.id,
            self.version,
            self.game_version,
            self.source_page,
            self.instructions.join(" ")
        )
    }

    pub fn validate(&self) -> Result<()> {
        for value in [&self.id, &self.version, &self.game_version] {
            if !resolved(value) {
                return Err(Error::new("UNRESOLVED_COMPONENT", self.user_steps()));
            }
        }
        if !official_url(&self.source_page)
            || self.instructions.is_empty()
            || self.instructions.iter().any(|s| !resolved(s))
        {
            return Err(Error::new("MANUAL_SOURCE", self.user_steps()));
        }
        if version_parts(&self.game_version)? != vec![1, 7, 104] {
            return Err(Error::new(
                "UNSUPPORTED_RUNTIME",
                "Only the verified Skyrim runtime 1.7.104 is supported",
            ));
        }
        if self.check == ManualCheck::Skse && version_parts(&self.version)? != vec![2, 3, 1] {
            return Err(Error::new(
                "UNSUPPORTED_RUNTIME",
                "Skyrim 1.7.104 requires SKSE 2.3.1; never substitute 2.2.6",
            ));
        }
        if let Some(pin) = &self.pin {
            pin.validate()?;
            if pin.provenance.source_url != self.source_page {
                return Err(Error::new(
                    "MANUAL_SOURCE",
                    "Pin provenance must match the official source page",
                ));
            }
        }
        Ok(())
    }
}

pub fn read_archive(path: &Path, format: ArchiveFormat) -> Result<Vec<ArchiveMember>> {
    read_archive_bytes(&read_local(path)?, format)
}

pub(crate) fn read_archive_bytes(
    bytes: &[u8],
    format: ArchiveFormat,
) -> Result<Vec<ArchiveMember>> {
    match format {
        ArchiveFormat::Zip => read_zip(bytes),
        ArchiveFormat::SevenZip => read_seven_zip(bytes),
    }
}

/// File member names only, after the same structural guards and admission
/// bounds as [`read_archive`]. No member is decompressed and nothing is
/// written: this listing only explains why an unverified file failed its pin.
pub fn list_archive(bytes: &[u8], format: ArchiveFormat) -> Result<Vec<String>> {
    let mut admission = Admission::default();
    let mut names = Vec::new();
    match format {
        ArchiveFormat::Zip => {
            let count = guard_zip_directory(bytes)?;
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(archive_error)?;
            if archive.len() != count {
                return Err(Error::new(
                    "ARCHIVE_DUPLICATE",
                    "ZIP entry names were collapsed",
                ));
            }
            for i in 0..archive.len() {
                let file = archive.by_index_raw(i).map_err(archive_error)?;
                let path = admission.add(file.name(), file.is_dir(), file.size())?;
                if !file.is_dir() {
                    names.push(path);
                }
            }
        }
        ArchiveFormat::SevenZip => {
            guard_seven_header(bytes)?;
            let reader = sevenz_rust2::ArchiveReader::new(
                Cursor::new(bytes),
                sevenz_rust2::Password::empty(),
            )
            .map_err(archive_error)?;
            for entry in &reader.archive().files {
                if entry.is_anti_item {
                    return Err(archive_error("7z deletion anti-item"));
                }
                let path = admission.add(&entry.name, entry.is_directory, entry.size)?;
                if !entry.is_directory {
                    names.push(path);
                }
            }
        }
    }
    admission.finish()?;
    Ok(names)
}

/// True when a file starting with a valid signature ends before its own
/// directory: the usual shape of a download that has not finished.
pub fn archive_truncated(bytes: &[u8], format: ArchiveFormat) -> bool {
    match format {
        ArchiveFormat::SevenZip => {
            let field = |at: usize| {
                bytes
                    .get(at..at + 8)
                    .map(|v| u64::from_le_bytes(v.try_into().unwrap_or([0xff; 8])))
            };
            match (field(12), field(20)) {
                (Some(offset), Some(size)) => offset
                    .checked_add(size)
                    .and_then(|end| end.checked_add(32))
                    .is_none_or(|end| end > bytes.len() as u64),
                _ => true,
            }
        }
        ArchiveFormat::Zip => {
            let start = bytes.len().saturating_sub(65_557);
            !bytes[start..].windows(4).any(|w| w == b"PK\x05\x06")
        }
    }
}

#[derive(Default)]
struct Admission {
    entries: BTreeMap<String, bool>,
    total: u64,
}

impl Admission {
    fn add(&mut self, name: &str, directory: bool, size: u64) -> Result<String> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err(limit("Archive exceeds 16384 entries"));
        }
        let path = if directory {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        validate_rel(path)?;
        // Win32 treats these additional DOS device stems as reserved.
        for part in path.split('/') {
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end_matches(' ')
                .to_uppercase();
            if matches!(
                stem.as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "COM1"
                    | "COM2"
                    | "COM3"
                    | "COM4"
                    | "COM5"
                    | "COM6"
                    | "COM7"
                    | "COM8"
                    | "COM9"
                    | "LPT1"
                    | "LPT2"
                    | "LPT3"
                    | "LPT4"
                    | "LPT5"
                    | "LPT6"
                    | "LPT7"
                    | "LPT8"
                    | "LPT9"
                    | "CONIN$"
                    | "CONOUT$"
                    | "CLOCK$"
                    | "COM¹"
                    | "COM²"
                    | "COM³"
                    | "LPT¹"
                    | "LPT²"
                    | "LPT³"
            ) {
                return Err(Error::new(
                    "PATH_ESCAPE",
                    "Reserved Windows device filename",
                ));
            }
        }
        if size > MAX_FILE_BYTES || (directory && size != 0) {
            return Err(limit(
                "Archive member exceeds its 128 MiB bound or directory has data",
            ));
        }
        self.total = self
            .total
            .checked_add(size)
            .ok_or_else(|| limit("Archive size overflow"))?;
        if self.total > MAX_TOTAL_BYTES {
            return Err(limit("Archive exceeds 512 MiB uncompressed"));
        }
        let key = path.to_uppercase();
        if self.entries.insert(key, directory).is_some() {
            return Err(Error::new(
                "ARCHIVE_DUPLICATE",
                "Duplicate case-insensitive archive path",
            ));
        }
        Ok(path.to_string())
    }

    fn finish(&self) -> Result<()> {
        for name in self.entries.keys() {
            let mut parent = name.as_str();
            while let Some((prefix, _)) = parent.rsplit_once('/') {
                if self.entries.get(prefix) == Some(&false) {
                    return Err(Error::new(
                        "ARCHIVE_DUPLICATE",
                        "File/directory prefix conflict",
                    ));
                }
                parent = prefix;
            }
        }
        Ok(())
    }
}

fn limit(message: &str) -> Error {
    Error::new("ARCHIVE_LIMIT", message)
}
fn archive_error(error: impl std::fmt::Display) -> Error {
    Error::new("INVALID_ARCHIVE", error.to_string())
}
fn bounded_decode(reader: &mut dyn Read, expected: u64) -> Result<Vec<u8>> {
    if expected > MAX_FILE_BYTES {
        return Err(limit("Member exceeds 128 MiB"));
    }
    let mut bytes = Vec::new();
    reader
        .take(expected + 1)
        .read_to_end(&mut bytes)
        .map_err(archive_error)?;
    if bytes.len() as u64 != expected {
        return Err(Error::new(
            "ARCHIVE_SIZE",
            "Decoded member differs from declared byte size",
        ));
    }
    Ok(bytes)
}

fn member(path: String, bytes: Vec<u8>) -> ArchiveMember {
    ArchiveMember {
        path,
        sha256: sha256(&bytes),
        bytes,
    }
}

fn attributes(attributes: u32, directory: bool) -> Result<()> {
    let kind = (attributes >> 16) & 0xf000;
    if attributes & 0x400 != 0
        || !matches!(kind, 0 | 0x8000 | 0x4000)
        || (kind == 0x4000 && !directory)
        || (kind == 0x8000 && directory)
        || (attributes & 0x10 != 0 && !directory)
    {
        return Err(Error::new(
            "ARCHIVE_LINK",
            "Link, reparse point, special file or inconsistent directory attributes",
        ));
    }
    Ok(())
}

fn zip_extra(bytes: &[u8]) -> Result<()> {
    let mut cursor = ByteCursor::new(bytes);
    while cursor.remaining() != 0 {
        let tag = cursor.u16()?;
        let length = cursor.u16()? as usize;
        cursor.take(length)?;
        // These legacy Unix fields may encode a hardlink/symlink target.
        if matches!(tag, 0x000d | 0x756e) {
            return Err(Error::new(
                "ARCHIVE_LINK",
                "Unsupported Unix link-capable ZIP attribute field",
            ));
        }
    }
    Ok(())
}

fn read_zip(bytes: &[u8]) -> Result<Vec<ArchiveMember>> {
    // The crate indexes by name and can collapse identical names. Inspect the raw
    // central directory first, retaining entry counts and every attribute record.
    let count = guard_zip_directory(bytes)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(archive_error)?;
    if archive.len() != count {
        return Err(Error::new(
            "ARCHIVE_DUPLICATE",
            "ZIP entry names were collapsed",
        ));
    }
    let mut admission = Admission::default();
    let mut paths = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).map_err(archive_error)?;
        if file.encrypted() {
            return Err(Error::new(
                "ARCHIVE_ENCRYPTED",
                "Encrypted archives are not accepted",
            ));
        }
        if file.is_symlink() {
            return Err(Error::new("ARCHIVE_LINK", "ZIP symlink"));
        }
        let path = admission.add(file.name(), file.is_dir(), file.size())?;
        paths.push((path, file.is_dir(), file.size()));
    }
    admission.finish()?;
    let mut members = Vec::new();
    for (i, (path, directory, size)) in paths.into_iter().enumerate() {
        let mut file = archive.by_index(i).map_err(archive_error)?;
        let decoded = bounded_decode(&mut file, size)?;
        if !directory {
            members.push(member(path, decoded));
        }
    }
    Ok(members)
}

fn guard_zip_directory(bytes: &[u8]) -> Result<usize> {
    let end = (bytes.len().saturating_sub(65_557)..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| {
            bytes.get(i..i + 4) == Some(b"PK\x05\x06")
                && bytes.get(i + 20..i + 22).is_some_and(|b| {
                    i + 22 + u16::from_le_bytes([b[0], b[1]]) as usize == bytes.len()
                })
        })
        .ok_or_else(|| archive_error("Missing ZIP end record"))?;
    let mut eocd = ByteCursor::new(&bytes[end + 4..]);
    if eocd.u16()? != 0 || eocd.u16()? != 0 {
        return Err(archive_error("Multi-disk ZIP is unsupported"));
    }
    let disk_count = eocd.u16()? as u64;
    let mut count = eocd.u16()? as u64;
    let mut size = eocd.u32()? as u64;
    let mut start = eocd.u32()? as u64;
    let mut central_end = end as u64;
    if disk_count != count {
        return Err(archive_error("ZIP disk counts disagree"));
    }
    if count == 0xffff || size == 0xffff_ffff || start == 0xffff_ffff {
        let locator_start = end
            .checked_sub(20)
            .ok_or_else(|| archive_error("Missing ZIP64 locator"))?;
        let mut locator = ByteCursor::new(&bytes[locator_start..end]);
        if locator.u32()? != 0x07064b50 || locator.u32()? != 0 {
            return Err(archive_error("Invalid ZIP64 locator"));
        }
        central_end = locator.u64()?;
        if locator.u32()? != 1 {
            return Err(archive_error("Multi-disk ZIP64"));
        }
        let mut record = ByteCursor::new(slice_at(bytes, central_end, 56)?);
        if record.u32()? != 0x06064b50 || record.u64()? < 44 {
            return Err(archive_error("Invalid ZIP64 record"));
        }
        record.take(4)?;
        if record.u32()? != 0 || record.u32()? != 0 {
            return Err(archive_error("Multi-disk ZIP64"));
        }
        let disk_count = record.u64()?;
        count = record.u64()?;
        if disk_count != count {
            return Err(archive_error("ZIP64 disk counts disagree"));
        }
        size = record.u64()?;
        start = record.u64()?;
    }
    if count > MAX_ENTRIES as u64 {
        return Err(limit("ZIP exceeds 16384 entries"));
    }
    if start.checked_add(size) != Some(central_end) {
        return Err(archive_error("ZIP directory bounds disagree"));
    }
    let mut directory = ByteCursor::new(slice_at(bytes, start, size)?);
    let mut raw_names = BTreeSet::new();
    for _ in 0..count {
        if directory.u32()? != 0x02014b50 {
            return Err(archive_error("Invalid ZIP central header"));
        }
        directory.take(4)?;
        let flags = directory.u16()?;
        let method = directory.u16()?;
        if flags & 0x2041 != 0 || method == 99 {
            return Err(Error::new("ARCHIVE_ENCRYPTED", "Encrypted ZIP"));
        }
        directory.take(16)?;
        let name_len = directory.u16()? as usize;
        let extra_len = directory.u16()? as usize;
        let comment_len = directory.u16()? as usize;
        if directory.u16()? != 0 {
            return Err(archive_error("Multi-disk ZIP member"));
        }
        directory.take(2)?;
        let attrs = directory.u32()?;
        let local_offset = directory.u32()? as u64;
        let name = directory.take(name_len)?;
        let raw_name = if flags & 0x800 != 0 {
            std::borrow::Cow::Borrowed(std::str::from_utf8(name).map_err(archive_error)?)
        } else {
            String::from_utf8_lossy(name)
        };
        validate_rel(raw_name.strip_suffix('/').unwrap_or(&raw_name))?;
        if !raw_names.insert(name.to_ascii_lowercase()) {
            return Err(Error::new("ARCHIVE_DUPLICATE", "Duplicate ZIP path"));
        }
        attributes(attrs, name.ends_with(b"/"))?;
        let extra = directory.take(extra_len)?;
        zip_extra(extra)?;
        directory.take(comment_len)?;
        // Small ZIP64 archives can have extended sizes, but local offsets beyond
        // our 512 MiB compressed input bound can never be valid.
        let mut local = ByteCursor::new(slice_at(bytes, local_offset, 30)?);
        if local.u32()? != 0x04034b50 {
            return Err(archive_error("Invalid ZIP local header"));
        }
        local.take(2)?;
        if local.u16()? != flags || local.u16()? != method {
            return Err(archive_error("ZIP local/central flags disagree"));
        }
        local.take(16)?;
        let local_name_len = local.u16()? as u64;
        let local_extra_len = local.u16()? as u64;
        let local_name = slice_at(bytes, local_offset + 30, local_name_len)?;
        if local_name != name {
            return Err(archive_error("ZIP local/central names disagree"));
        }
        zip_extra(slice_at(
            bytes,
            local_offset + 30 + local_name_len,
            local_extra_len,
        )?)?;
    }
    if directory.remaining() != 0 {
        return Err(archive_error("Unexpected extra ZIP directory records"));
    }
    Ok(count as usize)
}

fn read_seven_zip(bytes: &[u8]) -> Result<Vec<ArchiveMember>> {
    guard_seven_header(bytes)?;
    let mut reader =
        sevenz_rust2::ArchiveReader::new(Cursor::new(bytes), sevenz_rust2::Password::empty())
            .map_err(archive_error)?;
    reader.set_thread_count(1);
    let mut admission = Admission::default();
    for block in &reader.archive().blocks {
        if block.get_unpack_size() > MAX_TOTAL_BYTES {
            return Err(limit("7z block exceeds 512 MiB"));
        }
        let mut dictionary_bytes = 0;
        for (index, coder) in block.coders.iter().enumerate() {
            // Checked: the crate's per-coder lookup indexes its unpack sizes,
            // which it keeps per output stream, without a bounds check.
            if block.get_unpack_size_at_index(index) > MAX_TOTAL_BYTES {
                return Err(limit("7z intermediate decoder stream exceeds 512 MiB"));
            }
            dictionary_bytes += guard_coder(coder.encoder_method_id(), coder.properties())?;
            if dictionary_bytes > MAX_FILE_BYTES {
                return Err(limit("7z decoder dictionaries exceed 128 MiB per block"));
            }
        }
    }
    for entry in &reader.archive().files {
        if entry.is_anti_item {
            return Err(archive_error("7z deletion anti-item"));
        }
        if entry.has_windows_attributes {
            attributes(entry.windows_attributes, entry.is_directory)?;
        }
        admission.add(&entry.name, entry.is_directory, entry.size)?;
    }
    admission.finish()?;
    let mut members = Vec::new();
    let mut failure = None;
    let mut seen = BTreeSet::new();
    reader
        .for_each_entries(|entry, stream| {
            if entry.is_directory {
                return Ok(true);
            }
            let decoded = bounded_decode(stream, entry.size).and_then(|data| {
                if !seen.insert(entry.name.to_uppercase()) {
                    return Err(archive_error("7z duplicate decoded member"));
                }
                Ok(member(entry.name.clone(), data))
            });
            match decoded {
                Ok(value) => members.push(value),
                Err(e) => {
                    failure = Some(e);
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .map_err(archive_error)?;
    if let Some(error) = failure {
        return Err(error);
    }
    if members.len()
        != reader
            .archive()
            .files
            .iter()
            .filter(|e| !e.is_directory)
            .count()
    {
        return Err(archive_error("7z did not decode every admitted file"));
    }
    Ok(members)
}

pub(crate) fn guard_coder(id: &[u8], properties: &[u8]) -> Result<u64> {
    if id == sevenz_rust2::EncoderMethod::ID_AES256_SHA256 {
        return Err(Error::new("ARCHIVE_ENCRYPTED", "Encrypted 7z"));
    }
    let dictionary = if id == sevenz_rust2::EncoderMethod::ID_LZMA {
        if properties.len() != 5 {
            return Err(archive_error("Invalid LZMA properties"));
        }
        u32::from_le_bytes(properties[1..5].try_into().map_err(archive_error)?) as u64
    } else if id == sevenz_rust2::EncoderMethod::ID_LZMA2 {
        if properties.len() != 1 || properties[0] > 40 {
            return Err(archive_error("Invalid LZMA2 properties"));
        }
        if properties[0] == 40 {
            u32::MAX as u64
        } else {
            (2 | (properties[0] as u64 & 1)) << (properties[0] / 2 + 11)
        }
    } else {
        return Ok(0);
    };
    if dictionary > MAX_FILE_BYTES {
        return Err(limit("LZMA dictionary exceeds 128 MiB"));
    }
    Ok(dictionary)
}

/// Bound encoded-header allocation and decoder dictionaries BEFORE the crate
/// parses/decompresses the 7z header. Entry admission follows header parsing.
pub(crate) fn guard_seven_header(bytes: &[u8]) -> Result<()> {
    if bytes.get(..6) != Some(b"7z\xbc\xaf\x27\x1c") {
        return Err(archive_error("Invalid 7z signature"));
    }
    let mut start = ByteCursor::new(slice_at(bytes, 12, 20)?);
    let offset = start
        .u64()?
        .checked_add(32)
        .ok_or_else(|| limit("7z header offset overflow"))?;
    let size = start.u64()?;
    if size == 0 || size > MAX_HEADER_BYTES {
        return Err(limit("7z header exceeds 8 MiB"));
    }
    let mut header = ByteCursor::new(slice_at(bytes, offset, size)?);
    match header.byte()? {
        1 => return guard_plain_seven_header(header.bytes),
        0x17 => {}
        _ => return Err(archive_error("Unknown 7z header")),
    }
    // Encoded header StreamsInfo; bounded single-stream coder chains suffice
    // for ordinary 7z headers. Unsupported structures fail before decoding.
    if header.byte()? != 6 {
        return Err(archive_error("Missing encoded-header PackInfo"));
    }
    header.varint()?; // pack position
    let packs = header.count(64)?;
    if header.byte()? != 9 {
        return Err(archive_error("Missing encoded-header sizes"));
    }
    for _ in 0..packs {
        if header.varint()? > MAX_HEADER_BYTES {
            return Err(limit("Encoded header pack exceeds 8 MiB"));
        }
    }
    let mut tag = header.byte()?;
    if tag == 10 {
        header.crcs(packs)?;
        tag = header.byte()?;
    }
    if tag != 0 || header.byte()? != 7 || header.byte()? != 11 {
        return Err(archive_error("Invalid encoded-header UnpackInfo"));
    }
    let blocks = header.count(64)?;
    if blocks != 1 || header.byte()? != 0 {
        return Err(archive_error(
            "Unsupported external/multiple encoded-header blocks",
        ));
    }
    let coders = header.count(16)?;
    if coders == 0 {
        return Err(archive_error("Empty encoded-header coder chain"));
    }
    let mut dictionary_bytes = 0;
    for _ in 0..coders {
        let flags = header.byte()?;
        let id_len = (flags & 15) as usize;
        if id_len == 0 || flags & 0x80 != 0 {
            return Err(archive_error("Invalid encoded-header coder"));
        }
        let id = header.take(id_len)?.to_vec();
        if flags & 0x10 != 0 && (header.varint()? != 1 || header.varint()? != 1) {
            return Err(archive_error(
                "Unsupported multi-stream encoded-header coder",
            ));
        }
        let properties = if flags & 0x20 != 0 {
            let n = header.count(64)?;
            header.take(n)?
        } else {
            &[]
        };
        dictionary_bytes += guard_coder(&id, properties)?;
        if dictionary_bytes > MAX_FILE_BYTES {
            return Err(limit("Encoded-header decoder dictionaries exceed 128 MiB"));
        }
        if !matches!(id.as_slice(), [0] | [3, 1, 1] | [0x21]) {
            return Err(archive_error(
                "Unsupported encoded-header compression method",
            ));
        }
    }
    for _ in 1..coders {
        if header.varint()? >= coders as u64 || header.varint()? >= coders as u64 {
            return Err(archive_error("Invalid encoded-header bind pair"));
        }
    }
    if packs != 1 || header.byte()? != 12 {
        return Err(archive_error("Invalid encoded-header unpack sizes"));
    }
    for _ in 0..coders {
        if header.varint()? > MAX_HEADER_BYTES {
            return Err(limit("Decoded 7z header exceeds 8 MiB"));
        }
    }
    let mut tag = header.byte()?;
    if tag == 10 {
        header.crcs(blocks)?;
        tag = header.byte()?;
    }
    if tag != 0 {
        return Err(archive_error("Invalid encoded-header block end"));
    }
    let mut tag = header.byte()?;
    // 7-Zip omits SubStreamsInfo from encoded headers and stores the header
    // CRC in UnpackInfo; sevenz-rust2's writer emits SubStreamsInfo instead.
    let has_substreams = tag == 8;
    if tag == 8 {
        tag = header.byte()?;
        if tag == 13 {
            if header.varint()? != 1 {
                return Err(archive_error("Multiple encoded-header substreams"));
            }
            tag = header.byte()?;
        }
        if tag == 10 {
            header.crcs(1)?;
            tag = header.byte()?;
        }
        if tag != 0 {
            return Err(archive_error("Unsupported encoded-header substreams"));
        }
        tag = header.byte()?;
    }
    if tag != 0 || header.remaining() != 0 {
        return Err(archive_error("Invalid encoded-header end"));
    }
    // Decode just the header as one synthetic entry, with no filesystem writes.
    // This lets us bound file/coder counts before Archive::read allocates metadata
    // for the real archive. The wrapper references the original packed streams.
    // A main-header file with a stream needs SubStreamsInfo in sevenz-rust2, so
    // an absent one is spelled out as the 7z default: one substream per block,
    // sized by the block, still verified by the block CRC in UnpackInfo.
    let descriptor = slice_at(bytes, offset, size)?;
    let mut plain = vec![1, 4];
    if has_substreams {
        plain.extend_from_slice(&descriptor[1..]);
    } else {
        // The guard above proved the descriptor ends with the StreamsInfo end byte.
        plain.extend_from_slice(&descriptor[1..descriptor.len() - 1]);
        plain.extend_from_slice(&[8, 0, 0]);
    }
    plain.extend_from_slice(&[5, 1, 17, 5, 0, b'h', 0, 0, 0, 0, 0]);
    let mut wrapper = bytes[..offset as usize].to_vec();
    wrapper[20..28].copy_from_slice(&(plain.len() as u64).to_le_bytes());
    wrapper[28..32].copy_from_slice(&header_crc(&plain).to_le_bytes());
    let checksum = header_crc(&wrapper[12..32]);
    wrapper[8..12].copy_from_slice(&checksum.to_le_bytes());
    wrapper.extend_from_slice(&plain);
    let mut reader =
        sevenz_rust2::ArchiveReader::new(Cursor::new(wrapper), sevenz_rust2::Password::empty())
            .map_err(archive_error)?;
    reader.set_thread_count(1);
    let mut decoded = Vec::new();
    reader
        .for_each_entries(|entry, input| {
            if entry.size > MAX_HEADER_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Header exceeds 8 MiB",
                )
                .into());
            }
            input.take(entry.size + 1).read_to_end(&mut decoded)?;
            if decoded.len() as u64 != entry.size {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Header size mismatch",
                )
                .into());
            }
            Ok(true)
        })
        .map_err(archive_error)?;
    guard_plain_seven_header(&decoded)
}

fn header_crc(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn guard_plain_seven_header(bytes: &[u8]) -> Result<()> {
    let mut header = ByteCursor::new(bytes);
    if header.byte()? != 1 {
        return Err(archive_error("Missing decoded 7z header"));
    }
    let mut tag = header.byte()?;
    if tag == 2 {
        while header.byte()? != 0 {
            let n = header.count(MAX_HEADER_BYTES as usize)?;
            header.take(n)?;
        }
        tag = header.byte()?;
    }
    if tag == 3 {
        return Err(archive_error("Additional 7z streams are unsupported"));
    }
    if tag == 4 {
        guard_seven_streams(&mut header)?;
        tag = header.byte()?;
    }
    if tag == 5 {
        header.count(MAX_ENTRIES)?;
        return Ok(());
    }
    if tag != 0 {
        return Err(archive_error("Unexpected decoded 7z header property"));
    }
    Ok(())
}

fn guard_seven_streams(header: &mut ByteCursor<'_>) -> Result<()> {
    let mut tag = header.byte()?;
    if tag == 6 {
        header.varint()?;
        let packs = header.count(MAX_ENTRIES)?;
        if header.byte()? != 9 {
            return Err(archive_error("Missing 7z pack sizes"));
        }
        for _ in 0..packs {
            header.varint()?;
        }
        tag = header.byte()?;
        if tag == 10 {
            header.crcs(packs)?;
            tag = header.byte()?;
        }
        if tag != 0 {
            return Err(archive_error("Invalid 7z PackInfo end"));
        }
        tag = header.byte()?;
    }
    let mut outputs = Vec::new();
    let mut crc_defined = Vec::new();
    if tag == 7 {
        if header.byte()? != 11 {
            return Err(archive_error("Missing 7z folders"));
        }
        let blocks = header.count(MAX_ENTRIES)?;
        if header.byte()? != 0 {
            return Err(archive_error("External 7z folders unsupported"));
        }
        for _ in 0..blocks {
            let coders = header.count(16)?;
            let mut input_count = 0usize;
            let mut output_count = 0usize;
            let mut dictionary_bytes = 0;
            for _ in 0..coders {
                let flags = header.byte()?;
                let id_len = (flags & 15) as usize;
                if id_len == 0 || flags & 0x80 != 0 {
                    return Err(archive_error("Invalid 7z coder"));
                }
                let id = header.take(id_len)?.to_vec();
                let (inputs, outputs) = if flags & 0x10 != 0 {
                    (header.count(16)?, header.count(16)?)
                } else {
                    (1, 1)
                };
                // No real coder is without an input or an output stream, and
                // the crate keeps one unpack size per output stream: a coder
                // with none leaves fewer sizes than coders.
                if inputs == 0 || outputs == 0 {
                    return Err(archive_error("7z coder without an input or output stream"));
                }
                input_count += inputs;
                output_count += outputs;
                let properties = if flags & 0x20 != 0 {
                    let n = header.count(64)?;
                    header.take(n)?
                } else {
                    &[]
                };
                dictionary_bytes += guard_coder(&id, properties)?;
                if dictionary_bytes > MAX_FILE_BYTES {
                    return Err(limit("7z decoder dictionaries exceed 128 MiB per block"));
                }
            }
            if output_count == 0
                || output_count > 64
                || input_count > 64
                || input_count < output_count
            {
                return Err(archive_error("Invalid or excessive 7z coder stream counts"));
            }
            for _ in 1..output_count {
                if header.varint()? >= input_count as u64 || header.varint()? >= output_count as u64
                {
                    return Err(archive_error("Invalid 7z bind pair"));
                }
            }
            let packed = input_count - (output_count - 1);
            if packed != 1 {
                for _ in 0..packed {
                    if header.varint()? >= input_count as u64 {
                        return Err(archive_error("Invalid 7z packed stream index"));
                    }
                }
            }
            outputs.push(output_count);
        }
        if header.byte()? != 12 {
            return Err(archive_error("Missing 7z unpack sizes"));
        }
        for &count in &outputs {
            for _ in 0..count {
                if header.varint()? > MAX_TOTAL_BYTES {
                    return Err(limit("7z decoder stream exceeds 512 MiB"));
                }
            }
        }
        tag = header.byte()?;
        crc_defined = vec![false; blocks];
        if tag == 10 {
            crc_defined = header.crc_flags(blocks)?;
            tag = header.byte()?;
        }
        if tag != 0 {
            return Err(archive_error("Invalid 7z UnpackInfo end"));
        }
        tag = header.byte()?;
    }
    if tag == 8 {
        let mut counts = vec![1usize; outputs.len()];
        tag = header.byte()?;
        if tag == 13 {
            for count in &mut counts {
                *count = header.count(MAX_ENTRIES)?;
            }
            if counts.iter().sum::<usize>() > MAX_ENTRIES {
                return Err(limit("7z substream count exceeds 16384"));
            }
            tag = header.byte()?;
        }
        if tag == 9 {
            for &count in &counts {
                for _ in 1..count {
                    if header.varint()? > MAX_FILE_BYTES {
                        return Err(limit("7z member exceeds 128 MiB"));
                    }
                }
            }
            tag = header.byte()?;
        }
        if tag == 10 {
            let crcs = counts
                .iter()
                .zip(crc_defined)
                .map(|(&count, has_crc)| if count == 1 && has_crc { 0 } else { count })
                .sum();
            header.crcs(crcs)?;
            tag = header.byte()?;
        }
        if tag != 0 {
            return Err(archive_error("Invalid 7z SubStreamsInfo end"));
        }
        tag = header.byte()?;
    }
    if tag != 0 {
        return Err(archive_error("Invalid 7z StreamsInfo end"));
    }
    Ok(())
}

fn slice_at(bytes: &[u8], start: u64, size: u64) -> Result<&[u8]> {
    let end = start
        .checked_add(size)
        .ok_or_else(|| archive_error("Archive range overflow"))?;
    let start = usize::try_from(start).map_err(archive_error)?;
    let end = usize::try_from(end).map_err(archive_error)?;
    bytes
        .get(start..end)
        .ok_or_else(|| archive_error("Truncated archive"))
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    position: usize,
}
impl<'a> ByteCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| archive_error("Header range overflow"))?;
        let value = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| archive_error("Truncated archive header"))?;
        self.position = end;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().map_err(archive_error)?,
        ))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(archive_error)?,
        ))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(archive_error)?,
        ))
    }
    fn varint(&mut self) -> Result<u64> {
        let first = self.byte()?;
        let mut value = 0u64;
        for i in 0..8 {
            let mask = 0x80 >> i;
            if first & mask == 0 {
                return Ok(value | ((first & (mask - 1)) as u64) << (8 * i));
            }
            value |= (self.byte()? as u64) << (8 * i);
        }
        Ok(value)
    }
    fn count(&mut self, max: usize) -> Result<usize> {
        let count = self.varint()?;
        if count > max as u64 {
            return Err(limit("7z header count exceeds bound"));
        }
        Ok(count as usize)
    }
    fn crcs(&mut self, count: usize) -> Result<()> {
        self.crc_flags(count)?;
        Ok(())
    }
    fn crc_flags(&mut self, count: usize) -> Result<Vec<bool>> {
        let all = self.byte()?;
        let flags = if all != 0 {
            vec![true; count]
        } else {
            let bits = self.take(count.div_ceil(8))?;
            (0..count)
                .map(|i| bits[i / 8] & (0x80 >> (i % 8)) != 0)
                .collect()
        };
        self.take(flags.iter().filter(|&&b| b).count() * 4)?;
        Ok(flags)
    }
}

pub fn establish_manual_pin(
    spec: &ManualSpec,
    file: &Path,
    acquired_on: &str,
    acquired_by: &str,
) -> Result<ArtifactPin> {
    manual_error(spec, || {
        spec.validate()?;
        if !resolved(acquired_on) || !resolved(acquired_by) {
            return Err(Error::new(
                "MANUAL_PROVENANCE",
                "Acquisition date and person are required",
            ));
        }
        let bytes = read_local(file)?;
        if let Some(pin) = &spec.pin {
            // Identity is the pinned content; the format follows the pinned name.
            verify_bytes(&bytes, pin)?;
            sanity(
                spec,
                &read_archive_bytes(&bytes, format_of(Path::new(&pin.filename))?)?,
            )?;
            return Ok(pin.clone());
        }
        sanity(spec, &read_archive_bytes(&bytes, format_of(file)?)?)?;
        let pin = ArtifactPin {
            filename: file
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or_else(|| Error::new("MANUAL_FILENAME", "Archive needs a UTF-8 filename"))?
                .to_owned(),
            size: bytes.len() as u64,
            sha256: sha256(&bytes),
            provenance: Provenance {
                acquired_by: acquired_by.to_owned(),
                source_url: spec.source_page.clone(),
                acquired_on: acquired_on.to_owned(),
            },
        };
        pin.validate()?;
        Ok(pin)
    })
}

pub fn verify_manual(spec: &ManualSpec, file: &Path) -> Result<Vec<ArchiveMember>> {
    manual_error(spec, || {
        spec.validate()?;
        let pin = spec.pin.as_ref().ok_or_else(|| {
            Error::new(
                "UNRESOLVED_PIN",
                "Supply your legitimate acquisition to establish the first pin",
            )
        })?;
        let bytes = read_local(file)?;
        // A browser-renamed copy ("... (1).7z") with the pinned bytes is the same file.
        verify_bytes(&bytes, pin)?;
        let members = read_archive_bytes(&bytes, format_of(Path::new(&pin.filename))?)?;
        sanity(spec, &members)?;
        Ok(members)
    })
}

/// Archive format named by a file's extension, if it is .zip or .7z.
pub fn format_from_name(file: &Path) -> Option<ArchiveFormat> {
    format_of(file).ok()
}

fn manual_error<T>(spec: &ManualSpec, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    operation().map_err(|e| Error::new(e.code, format!("{}\n{}", e.message, spec.user_steps())))
}

fn format_of(file: &Path) -> Result<ArchiveFormat> {
    match file
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("zip") => Ok(ArchiveFormat::Zip),
        Some("7z") => Ok(ArchiveFormat::SevenZip),
        _ => Err(Error::new(
            "ARCHIVE_FORMAT",
            "Supply the original .zip or .7z archive",
        )),
    }
}

fn version_parts(value: &str) -> Result<Vec<u32>> {
    let mut parts: Vec<u32> = value
        .split('.')
        .map(|part| {
            part.parse()
                .map_err(|_| Error::new("COMPONENT_VERSION", "Invalid numeric component version"))
        })
        .collect::<Result<_>>()?;
    while parts.last() == Some(&0) {
        parts.pop();
    }
    Ok(parts)
}

fn basename(member: &ArchiveMember) -> String {
    member
        .path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}
fn unique_member<'a>(members: &'a [ArchiveMember], name: &str) -> Result<&'a ArchiveMember> {
    let mut matching = members.iter().filter(|m| basename(m) == name);
    let value = matching
        .next()
        .ok_or_else(|| Error::new("MANUAL_CONTENT", format!("Missing actual {name}")))?;
    if matching.next().is_some() {
        return Err(Error::new(
            "MANUAL_CONTENT",
            format!("Multiple {name} members"),
        ));
    }
    if value.bytes.is_empty() {
        return Err(Error::new("MANUAL_CONTENT", format!("Empty {name}")));
    }
    Ok(value)
}

fn sanity(spec: &ManualSpec, members: &[ArchiveMember]) -> Result<()> {
    match spec.check {
        ManualCheck::AddressLibrary => {
            // Locate by real filename, independent of wrapper/Data/root layout.
            let library = unique_member(members, "versionlib-1-7-104-0.bin")?;
            address_library_header(&library.bytes).map_err(|e| {
                if e.code == "INVALID_ARCHIVE" {
                    runtime_error("Address Library header is truncated")
                } else {
                    e
                }
            })?;
        }
        ManualCheck::Skse => {
            // Official skse_version.rc uses FILEVERSION 0, major, minor, beta.
            // Release 2.3.1 therefore has fixed Windows resource 0.2.3.1.
            let mut expected_resource = vec![0];
            expected_resource.extend(version_parts(&spec.version)?);
            let loader = unique_member(members, "skse64_loader.exe")?;
            let actual = pe_version(loader)?.ok_or_else(|| {
                Error::new(
                    "MANUAL_RUNTIME",
                    "SKSE loader has no readable PE version resource",
                )
            })?;
            if version_parts(&actual)? != expected_resource {
                return Err(Error::new(
                    "MANUAL_RUNTIME",
                    format!(
                        "Actual SKSE loader resource {actual} differs from the official 0-prefixed resource for release {}",
                        spec.version
                    ),
                ));
            }
            let runtime = unique_member(members, "skse64_1_7_104.dll")?;
            let loader_parent = loader.path.rsplit_once('/').map(|(p, _)| p);
            if runtime.path.rsplit_once('/').map(|(p, _)| p) != loader_parent {
                return Err(Error::new(
                    "MANUAL_RUNTIME",
                    "SKSE loader and runtime DLL must share their archive directory",
                ));
            }
            for file in members {
                let name = basename(file);
                if name.starts_with("skse64_")
                    && name.ends_with(".dll")
                    && name.as_bytes().get(7).is_some_and(u8::is_ascii_digit)
                    && name != "skse64_1_7_104.dll"
                {
                    return Err(Error::new(
                        "MANUAL_RUNTIME",
                        "Archive contains a SKSE DLL for a different game runtime",
                    ));
                }
            }
            if let Some(actual) = pe_version(runtime)?
                && version_parts(&actual)? != expected_resource
            {
                return Err(Error::new(
                    "MANUAL_RUNTIME",
                    format!(
                        "SKSE runtime DLL version {actual} differs from {}",
                        spec.version
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn runtime_error(message: &str) -> Error {
    Error::new("MANUAL_RUNTIME", message)
}

/// Fixed name field of the format-5 header, observed in v13's 1.7.99 and 1.7.104 databases.
const VERSIONLIB_V5_NAME_BYTES: usize = 64;

/// Check an Address Library database header and table bounds for runtime 1.7.104.0.
///
/// Format 2 (1.6 AE files): u32 format, 4 x u32 runtime, u32 name length, name,
/// u32 pointer size, u32 count, then a variable-length delta-coded table.
/// Format 5 (1.7 files, layout measured from v13's real 1.7.99 and 1.7.104
/// databases): u32 format, 4 x u32 runtime, 64-byte zero-padded name, u32
/// pointer size 8, a zero u32, u32 count at byte 92, then exactly `count` u32
/// offsets indexed by ID from byte 96. ID 1 holds the same offset as the first
/// format-2 record, and slot 0 is zero. Reading bytes 84 and 92 as 64-bit
/// fields instead gives the same accepted files, so both zero words are required.
fn address_library_header(bytes: &[u8]) -> Result<()> {
    let mut header = ByteCursor::new(bytes);
    let format = header.u32()?;
    if format != 2 && format != 5 {
        return Err(runtime_error(
            "Address Library requires the AE versionlib format 2 or 5",
        ));
    }
    let runtime = [header.u32()?, header.u32()?, header.u32()?, header.u32()?];
    if runtime != [1, 7, 104, 0] {
        return Err(runtime_error(
            "Address Library header does not match runtime 1.7.104.0",
        ));
    }
    let executable = if format == 2 {
        let name_len = header.u32()? as usize;
        if name_len > 256 {
            return Err(runtime_error(
                "Address Library executable name exceeds bound",
            ));
        }
        header.take(name_len)?
    } else {
        let field = header.take(VERSIONLIB_V5_NAME_BYTES)?;
        let len = field
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| runtime_error("Address Library executable name is not terminated"))?;
        if field[len..].iter().any(|&b| b != 0) {
            return Err(runtime_error(
                "Address Library executable name field has trailing data",
            ));
        }
        &field[..len]
    };
    let pointer_width = header.u32()?;
    let pointer_high = if format == 5 { header.u32()? } else { 0 };
    if !(executable.eq_ignore_ascii_case(b"SkyrimSE.exe")
        || executable.eq_ignore_ascii_case(b"SkyrimSE"))
        || pointer_width != 8
        || pointer_high != 0
    {
        return Err(runtime_error(
            "Address Library targets a different executable or pointer width",
        ));
    }
    let addresses = header.u32()? as usize;
    if format == 2 {
        if addresses == 0 || header.remaining() < addresses {
            return Err(runtime_error("Address Library table is empty or truncated"));
        }
        return Ok(());
    }
    // Format 5 entries are fixed-size, so the table must fill the file exactly.
    if addresses < 2 || header.remaining() / 4 < addresses {
        return Err(runtime_error("Address Library table is empty or truncated"));
    }
    if header.remaining() != addresses * 4 {
        return Err(runtime_error(
            "Address Library table has trailing data after its declared entries",
        ));
    }
    let table = header.take(addresses * 4)?;
    let mut offsets = table
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_le_bytes(*v));
    if offsets.next() != Some(0) || offsets.all(|offset| offset == 0) {
        return Err(runtime_error(
            "Address Library table has a non-zero ID 0 or no addresses",
        ));
    }
    Ok(())
}

fn pe_version(member: &ArchiveMember) -> Result<Option<String>> {
    // These are validation bytes only. They are never run or written to a game.
    if member.bytes.get(..2) != Some(b"MZ") {
        return Err(Error::new(
            "MANUAL_RUNTIME",
            format!("{} is not a PE file", member.path),
        ));
    }
    let offset = member
        .bytes
        .get(0x3c..0x40)
        .map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
        .ok_or_else(|| Error::new("MANUAL_RUNTIME", "Truncated DOS header"))?;
    if member.bytes.get(offset..offset.saturating_add(4)) != Some(b"PE\0\0") {
        return Err(Error::new("MANUAL_RUNTIME", "Missing PE signature"));
    }
    let mut coff = ByteCursor::new(slice_at(&member.bytes, offset as u64 + 4, 20)?);
    if coff.u16()? != 0x8664 {
        return Err(Error::new("MANUAL_RUNTIME", "SKSE requires an x64 PE"));
    }
    let sections = coff.u16()? as usize;
    coff.take(12)?;
    let optional_size = coff.u16()? as usize;
    coff.u16()?;
    if sections == 0 || sections > 96 || optional_size < 112 {
        return Err(Error::new(
            "MANUAL_RUNTIME",
            "Invalid SKSE PE section/optional header",
        ));
    }
    let optional = slice_at(&member.bytes, offset as u64 + 24, optional_size as u64)?;
    if optional.get(..2) != Some(b"\x0b\x02") {
        return Err(Error::new("MANUAL_RUNTIME", "SKSE requires PE32+"));
    }
    let mut section_table = ByteCursor::new(slice_at(
        &member.bytes,
        offset as u64 + 24 + optional_size as u64,
        (sections * 40) as u64,
    )?);
    for _ in 0..sections {
        section_table.take(16)?;
        let raw_size = section_table.u32()? as u64;
        let raw_offset = section_table.u32()? as u64;
        slice_at(&member.bytes, raw_offset, raw_size)?;
        section_table.take(16)?;
    }
    let directory = std::env::temp_dir().join(format!("nosblox-version-check-{}", unique_id()));
    crate::cache::reject_link_chain(&directory)?;
    fs::create_dir(&directory)?;
    let checkfile = directory.join("checkfile.exe");
    let result = (|| {
        reject_link(&directory)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&checkfile)?;
        output.write_all(&member.bytes)?;
        output.sync_all()?;
        drop(output);
        crate::detect::executable_version(&checkfile)
    })();
    // Remove only this run's exclusive checkfile and directory, on both success and failure.
    let cleanup_file = match fs::remove_file(&checkfile) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    let cleanup_dir = fs::remove_dir(&directory);
    cleanup_file?;
    cleanup_dir?;
    result
}
