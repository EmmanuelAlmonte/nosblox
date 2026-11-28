//! In-memory ZIP, JAR and 7z walks for the capability report
//! (verification-and-tips.md 2.1, "Containers").
//!
//! Members are read one at a time, analysed and dropped; nothing is written to
//! disk. Names are labels: a member is analysed by content and never selected
//! or refused by its name, so no path check is applied here. The guarded
//! readers of `components.rs` are not used, because they return every member
//! decoded, fail the whole archive on the first bad entry and apply path
//! checks. Only their numeric bounds and the 7z header guard are shared.
use crate::components::{MAX_FILE_BYTES, MAX_TOTAL_BYTES, guard_coder, guard_seven_header};
use crate::inspect::{Reason, Walk, le16, le32, le64, slice};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

/// Position of the ZIP end record: the last `PK\x05\x06` in the final 65,557
/// bytes whose comment ends exactly at the end of the file. A bare scan for
/// the signature is not enough.
pub(crate) fn zip_end_record(bytes: &[u8]) -> Option<usize> {
    let len = bytes.len();
    (len.saturating_sub(65_557)..len.saturating_sub(21))
        .rev()
        .find(|&at| {
            bytes.get(at..at + 4) == Some(b"PK\x05\x06")
                && bytes
                    .get(at + 20..at + 22)
                    .is_some_and(|b| at + 22 + usize::from(u16::from_le_bytes([b[0], b[1]])) == len)
        })
}

/// True when the file holds an end record the exact rule refuses and another
/// reader may still accept: a `PK\x05\x06` in the final 65,557 bytes whose
/// directory size field leads back to a central-directory record
/// (`PK\x01\x02`). That is a ZIP with bytes after its end record. Java's
/// `ZipFile` opens such a file when the directory and the first local header
/// are where the record says; nosblox never opens it, so the caller reports
/// an archive that could not be read instead of an unknown file.
pub(crate) fn zip_loose_end_record(bytes: &[u8]) -> bool {
    let len = bytes.len();
    (len.saturating_sub(65_557)..len.saturating_sub(21))
        .rev()
        .any(|at| {
            bytes.get(at..at + 4) == Some(b"PK\x05\x06")
                && le32(bytes, at as u64 + 12)
                    .and_then(|size| at.checked_sub(usize::try_from(size).ok()?))
                    .is_some_and(|start| bytes.get(start..start + 4) == Some(b"PK\x01\x02"))
        })
}

struct ZipDirectory {
    /// File offset of the first central-directory record.
    start: u64,
    /// Every record, directories and names hidden by a duplicate included.
    records: usize,
    /// Records that are file members.
    files: u64,
    /// Raw names of records marked as encrypted (bit 0, bit 6 or method 99).
    encrypted: BTreeSet<Vec<u8>>,
}

/// The ZIP64 blocks (id 0x0001) in one record's extra field: how many, and
/// whether one holds 24 data bytes or more. The walk steps block by block, as
/// the `zip` crate's does.
fn zip64_blocks(extra: &[u8]) -> (usize, bool) {
    let (mut count, mut full, mut at) = (0usize, false, 0u64);
    while let (Some(id), Some(len)) = (le16(extra, at), le16(extra, at + 2)) {
        if id == 0x0001 {
            count += 1;
            full |= len >= 24;
        }
        at += 4 + u64::from(len);
    }
    (count, full)
}

/// Count the central-directory records from the end record at `end`. The walk
/// checks only structure, the entry limit, the encryption flags and the ZIP64
/// blocks the `zip` crate reads differently from other readers.
fn zip_directory(bytes: &[u8], end: usize, max_entries: usize) -> Result<ZipDirectory, Reason> {
    let bad = Reason::Malformed;
    let end = end as u64;
    let field16 = |at: u64| le16(bytes, end + at).map(u64::from).ok_or(bad);
    let field32 = |at: u64| le32(bytes, end + at).map(u64::from).ok_or(bad);
    if field16(4)? != 0 || field16(6)? != 0 {
        return Err(bad); // multi-disk
    }
    let disk_count = field16(8)?;
    let mut count = field16(10)?;
    let mut size = field32(12)?;
    let mut start = field32(16)?;
    let mut directory_end = end;
    if disk_count != count {
        return Err(bad);
    }
    if count == 0xffff || size == 0xffff_ffff || start == 0xffff_ffff {
        // ZIP64: a locator just before the end record points at the real one.
        let locator = end.checked_sub(20).ok_or(bad)?;
        if le32(bytes, locator) != Some(0x0706_4b50)
            || le32(bytes, locator + 4) != Some(0)
            || le32(bytes, locator + 16) != Some(1)
        {
            return Err(bad);
        }
        let record = le64(bytes, locator + 8).ok_or(bad)?;
        let field = slice(bytes, record, 56).ok_or(bad)?;
        if le32(field, 0) != Some(0x0606_4b50)
            || le64(field, 4).is_none_or(|size| size < 44)
            || le32(field, 16) != Some(0)
            || le32(field, 20) != Some(0)
        {
            return Err(bad);
        }
        count = le64(field, 32).ok_or(bad)?;
        if le64(field, 24) != Some(count) {
            return Err(bad);
        }
        size = le64(field, 40).ok_or(bad)?;
        start = le64(field, 48).ok_or(bad)?;
        directory_end = record;
    }
    if count > max_entries as u64 {
        return Err(Reason::Bounds);
    }
    if start.checked_add(size) != Some(directory_end) {
        return Err(bad);
    }
    let directory = slice(bytes, start, size).ok_or(bad)?;
    let mut found = ZipDirectory {
        start,
        records: count as usize,
        files: 0,
        encrypted: BTreeSet::new(),
    };
    let mut at = 0u64;
    for _ in 0..count {
        let record = slice(directory, at, 46).ok_or(bad)?;
        if le32(record, 0) != Some(0x0201_4b50) {
            return Err(bad);
        }
        let flags = le16(record, 8).ok_or(bad)?;
        let method = le16(record, 10).ok_or(bad)?;
        let compressed_size = le32(record, 20).ok_or(bad)?;
        let declared_size = le32(record, 24).ok_or(bad)?;
        let name_len = u64::from(le16(record, 28).ok_or(bad)?);
        let extra_len = u64::from(le16(record, 30).ok_or(bad)?);
        let comment_len = u64::from(le16(record, 32).ok_or(bad)?);
        let header_offset = le32(record, 42).ok_or(bad)?;
        // The name, extra field and comment must stay inside the directory.
        let name = slice(directory, at + 46, name_len).ok_or(bad)?;
        let extra = slice(directory, at + 46 + name_len, extra_len).ok_or(bad)?;
        slice(directory, at + 46 + name_len + extra_len, comment_len).ok_or(bad)?;
        // The `zip` crate takes both sizes and the header offset from a ZIP64
        // block of 24 bytes or more whatever the 32-bit fields hold, and from
        // the last such block. A reader that honours a real 32-bit field, or
        // the first block, would read other bytes: the directory is refused.
        let (blocks, full) = zip64_blocks(extra);
        let real_field = [compressed_size, declared_size, header_offset]
            .iter()
            .any(|&field| field != u32::MAX);
        if blocks > 1 || (full && real_field) {
            return Err(bad);
        }
        if flags & 0x2000 != 0 {
            return Err(bad); // the directory itself is encrypted
        }
        if flags & 0x41 != 0 || method == 99 {
            found.encrypted.insert(name.to_vec());
        }
        if !(declared_size == 0 && name.ends_with(b"/")) {
            found.files += 1;
        }
        at += 46 + name_len + extra_len + comment_len;
    }
    if at != size {
        return Err(bad);
    }
    Ok(found)
}

/// Exactly `size` bytes from a decoder, or nothing: a short stream, a longer
/// one and a failed checksum (reported by the decoder as a read error) all
/// give `None`.
fn decode(reader: &mut dyn Read, size: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take(size.checked_add(1)?)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 == size).then_some(data)
}

/// The reader handed to the `zip` crate, with an allowance of bytes. Once the
/// allowance is spent every read fails, which ends whatever the crate was
/// doing.
struct Metered<'a> {
    inner: Cursor<&'a [u8]>,
    left: &'a Cell<u64>,
}

impl Read for Metered<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        match self.left.get().checked_sub(read as u64) {
            Some(left) => {
                self.left.set(left);
                Ok(read)
            }
            None => {
                self.left.set(0);
                Err(io::Error::other("the directory read allowance is spent"))
            }
        }
    }
}

impl Seek for Metered<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Bytes the `zip` crate may read while it parses the directory that
/// `zip_directory` accepted. One parse reads the tail of the file (the
/// directory, the end records and the comment) once, and searches backwards
/// for the end record over part of it again; the rest is slack.
fn directory_allowance(len: usize, directory: &ZipDirectory) -> u64 {
    (len as u64)
        .saturating_sub(directory.start)
        .saturating_mul(2)
        .saturating_add(128 * 1024)
}

/// The `zip` crate's view of the archive whose directory `zip_directory`
/// accepted, or `Malformed` when the crate reads another archive or none.
///
/// Never `ZipArchive::new`: it accepts an archive whose offsets do not match
/// the file. `with_config` with a known offset still searches the whole file
/// for an end record, with a relaxed rule, and after a directory it refuses it
/// goes back to every earlier end record in turn and parses that one's
/// directory. The allowance in `left` ends that after the first directory;
/// it is lifted only once the archive is the one `zip_directory` walked.
fn crate_archive<'a>(
    bytes: &'a [u8],
    directory: &ZipDirectory,
    left: &'a Cell<u64>,
) -> Result<zip::ZipArchive<Metered<'a>>, Reason> {
    left.set(directory_allowance(bytes.len(), directory));
    let config = zip::read::Config {
        archive_offset: zip::read::ArchiveOffset::Known(0),
    };
    let reader = Metered {
        inner: Cursor::new(bytes),
        left,
    };
    let archive = zip::ZipArchive::with_config(config, reader).map_err(|_| Reason::Malformed)?;
    if archive.offset() != 0
        || archive.central_directory_start() != directory.start
        || archive.len() > directory.records
    {
        return Err(Reason::Malformed);
    }
    left.set(u64::MAX);
    Ok(archive)
}

impl Walk<'_> {
    /// Open the ZIP whose end record is at `end` and analyse its members at
    /// `layer + 1`. `Err` means the archive was not opened.
    pub(crate) fn open_zip(
        &mut self,
        bytes: &[u8],
        end: usize,
        layer: u32,
        prefix: &str,
    ) -> Result<(), Reason> {
        let directory = zip_directory(bytes, end, self.limits.max_archive_entries)?;
        if directory.records == 0 {
            return Ok(());
        }
        let allowance = Cell::new(0);
        let mut archive = crate_archive(bytes, &directory, &allowance)?;
        if archive.len() != directory.records {
            // The crate indexes by name: members share a name and it has
            // collapsed them.
            self.note(crate::inspect::Note::DuplicateMemberNames);
            self.container_bounds();
        }
        let mut files = 0u64;
        let mut archive_bytes = 0u64;
        for index in 0..archive.len() {
            let header = archive.by_index_raw(index).map(|file| {
                (
                    file.name_raw().to_vec(),
                    file.size(),
                    file.compressed_size(),
                    file.encrypted(),
                )
            });
            let Ok((name, size, compressed, encrypted)) = header else {
                // The local header cannot be read, so the member cannot be decoded.
                files += 1;
                self.skip();
                continue;
            };
            if size == 0 && name.ends_with(b"/") {
                continue; // a directory is not a member
            }
            files += 1;
            if self.members_left == 0 {
                self.skip();
                self.truncate();
                continue;
            }
            // A member costs the larger of its declared size and its
            // compressed size: the decoder reads every compressed byte, and
            // records may share one compressed stream. Honest data is never
            // much larger compressed than not.
            let charge = size.max(compressed);
            if encrypted
                || directory.encrypted.contains(&name)
                || charge > self.limits.max_member_bytes
                || archive_bytes.saturating_add(charge) > self.limits.max_archive_bytes
            {
                self.skip();
                continue;
            }
            // The charge is checked against what is left before the member is
            // decoded, and stays charged afterwards.
            if charge > self.bytes_left {
                self.skip();
                self.truncate();
                continue;
            }
            self.bytes_left -= charge;
            archive_bytes += charge;
            // An unsupported compression method fails here; a wrong size or a
            // failed checksum fails in `decode`.
            let data = archive
                .by_index(index)
                .ok()
                .and_then(|mut file| decode(&mut file, size));
            let Some(data) = data else {
                self.skip();
                continue;
            };
            self.members_left -= 1;
            self.member(&data, layer + 1, prefix, &name);
        }
        // Records hidden by a duplicate name were listed and never read.
        let hidden = directory.files.saturating_sub(files);
        for _ in 0..hidden {
            self.skip();
        }
        self.members.total += files + hidden;
        Ok(())
    }

    /// Open a 7z archive and analyse its members at `layer + 1`. `Err` means
    /// the archive was not opened.
    pub(crate) fn open_seven(
        &mut self,
        bytes: &[u8],
        layer: u32,
        prefix: &str,
    ) -> Result<(), Reason> {
        let refused = |error: crate::Error| {
            if error.code == "ARCHIVE_LIMIT" {
                Reason::Bounds
            } else {
                Reason::Malformed
            }
        };
        // Bounds the header and every coder before the crate parses anything.
        // An archive with an AES-coded block is refused here.
        guard_seven_header(bytes).map_err(refused)?;
        let password = sevenz_rust2::Password::empty();
        let mut source = Cursor::new(bytes);
        let archive =
            sevenz_rust2::Archive::read(&mut source, &password).map_err(|_| Reason::Malformed)?;
        if archive.files.len() > self.limits.max_archive_entries {
            return Err(Reason::Bounds);
        }
        for block in &archive.blocks {
            if block.get_unpack_size() > MAX_TOTAL_BYTES {
                return Err(Reason::Bounds);
            }
            let mut dictionary_bytes = 0u64;
            for (index, coder) in block.coders.iter().enumerate() {
                // Checked: the crate's per-coder lookup indexes its unpack
                // sizes, which it keeps per output stream, without a bounds
                // check.
                if block.get_unpack_size_at_index(index) > MAX_TOTAL_BYTES {
                    return Err(Reason::Bounds);
                }
                dictionary_bytes = dictionary_bytes.saturating_add(
                    guard_coder(coder.encoder_method_id(), coder.properties()).map_err(refused)?,
                );
                if dictionary_bytes > MAX_FILE_BYTES {
                    return Err(Reason::Bounds);
                }
            }
        }
        let files = &archive.files;
        // True once an entry was handled: analysed, or known not to be a member.
        let mut handled: Vec<bool> = files.iter().map(|entry| entry.is_directory).collect();
        let mut archive_bytes = 0u64;
        for block_index in 0..archive.blocks.len() {
            let Some(&first) = archive.stream_map.block_first_file_index.get(block_index) else {
                continue;
            };
            let decoder =
                sevenz_rust2::BlockDecoder::new(1, block_index, &archive, &password, &mut source);
            let count = decoder.entry_count();
            // The crate slices `files[first..first + count]` unchecked.
            if count == 0 || first.checked_add(count).is_none_or(|end| end > files.len()) {
                continue;
            }
            // A solid block is decoded as one stream, so its whole unpack size
            // is checked, and charged, before any of it is decoded.
            let unpack = archive.blocks[block_index].get_unpack_size();
            if archive_bytes.saturating_add(unpack) > self.limits.max_archive_bytes {
                continue;
            }
            if unpack > self.bytes_left {
                self.truncate();
                continue;
            }
            self.bytes_left -= unpack;
            archive_bytes += unpack;
            let mut index = first;
            let mut each = |entry: &sevenz_rust2::ArchiveEntry,
                            reader: &mut dyn Read|
             -> Result<bool, sevenz_rust2::Error> {
                let at = index;
                index += 1;
                if entry.is_directory {
                    return Ok(true);
                }
                if self.members_left == 0 {
                    self.truncate();
                    return Ok(false);
                }
                // A stream is never left partly read: a member that is too
                // large, short or corrupt ends the block, and it and every
                // later member of the block count as skipped.
                if entry.size > self.limits.max_member_bytes {
                    return Ok(false);
                }
                let Some(data) = decode(reader, entry.size) else {
                    return Ok(false);
                };
                if let Some(done) = handled.get_mut(at) {
                    *done = true;
                }
                self.members_left -= 1;
                self.member(&data, layer + 1, prefix, entry.name.as_bytes());
                Ok(true)
            };
            // An error here is a coder this build cannot decode, or a stream
            // that failed: the block is abandoned.
            let _ = decoder.for_each_entries(&mut each);
        }
        // Entries without a stream belong to no block: empty files.
        for (index, entry) in files.iter().enumerate() {
            if handled[index] {
                continue;
            }
            let in_block = archive
                .stream_map
                .file_block_index
                .get(index)
                .is_some_and(Option::is_some);
            if in_block || entry.has_stream {
                self.skip();
            } else if self.members_left == 0 {
                self.skip();
                self.truncate();
            } else {
                self.members_left -= 1;
                self.member(&[], layer + 1, prefix, entry.name.as_bytes());
            }
        }
        self.members.total += files.iter().filter(|entry| !entry.is_directory).count() as u64;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/inspect_support.rs"]
pub(crate) mod inspect_support;

#[cfg(test)]
mod tests {
    use super::inspect_support::zip_with_fake_end_records;
    use super::*;

    /// Review finding analyser-4: after the `zip` crate refuses a directory it
    /// goes back to every earlier end record in the file and parses that
    /// one's directory. The allowance ends that after the first.
    #[test]
    fn a_refused_directory_is_not_retried_from_every_earlier_end_record() {
        let bytes = zip_with_fake_end_records(300, 300);
        let end = zip_end_record(&bytes).expect("the fixture has an end record");
        let Ok(directory) = zip_directory(&bytes, end, 16_384) else {
            panic!("the structural walk accepts the fixture's directory");
        };
        assert_eq!(directory.records, 2);

        // Control: with no allowance the crate parses the fake directory once
        // for each of the 300 fake end records.
        let free = Cell::new(u64::MAX);
        let reader = Metered {
            inner: Cursor::new(&bytes[..]),
            left: &free,
        };
        let config = zip::read::Config {
            archive_offset: zip::read::ArchiveOffset::Known(0),
        };
        assert!(zip::ZipArchive::with_config(config, reader).is_err());
        let unbounded = u64::MAX - free.get();
        assert!(unbounded > 100 * bytes.len() as u64, "{unbounded}");

        // With it the crate stops within the allowance, which was not lifted.
        let left = Cell::new(0);
        assert_eq!(
            crate_archive(&bytes, &directory, &left).err(),
            Some(Reason::Malformed)
        );
        let allowance = directory_allowance(bytes.len(), &directory);
        assert!(left.get() <= allowance, "{} of {allowance}", left.get());
        assert!(allowance < unbounded / 10, "{allowance} of {unbounded}");
    }

    /// A well-formed archive opens within the allowance, also with the
    /// longest comment an end record can carry, and the allowance is lifted.
    #[test]
    fn a_well_formed_directory_opens_within_the_allowance() {
        let class = inspect_support::class_referencing(&["java/net/Socket"]);
        let entries: Vec<inspect_support::ZipEntry> = (0..200)
            .map(|index| inspect_support::entry(&format!("pkg/C{index}.class"), &class))
            .collect();
        let plain = inspect_support::zip_entries(&entries, 0);
        let mut commented = plain.clone();
        let at = commented.len() - 2;
        commented[at..].copy_from_slice(&u16::MAX.to_le_bytes());
        commented.extend(vec![b'c'; usize::from(u16::MAX)]);
        let wide = inspect_support::zip64_entries(&entries);
        for bytes in [plain, commented, wide] {
            let end = zip_end_record(&bytes).expect("the fixture has an end record");
            let Ok(directory) = zip_directory(&bytes, end, 16_384) else {
                panic!("the structural walk accepts the fixture's directory");
            };
            let left = Cell::new(0);
            let archive = crate_archive(&bytes, &directory, &left);
            assert_eq!(archive.map(|archive| archive.len()).ok(), Some(200));
            assert_eq!(left.get(), u64::MAX);
        }
    }

    #[test]
    fn zip64_blocks_are_counted_block_by_block() {
        assert_eq!(zip64_blocks(&[]), (0, false));
        assert_eq!(
            zip64_blocks(&[1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            (1, false)
        );
        let mut full = vec![1, 0, 24, 0];
        full.extend([0u8; 24]);
        assert_eq!(zip64_blocks(&full), (1, true));
        // Behind another block, and twice.
        let mut behind = vec![0x55, 0x54, 5, 0, 1, 0, 0, 0, 0];
        behind.extend(&full);
        assert_eq!(zip64_blocks(&behind), (1, true));
        behind.extend(&full);
        assert_eq!(zip64_blocks(&behind), (2, true));
        // The id inside another block's data is not a block.
        let mut inside = vec![0x99, 0x99, 28, 0];
        inside.extend(&full);
        assert_eq!(zip64_blocks(&inside), (0, false));
        // A header cut short ends the walk.
        assert_eq!(zip64_blocks(&[1, 0, 24]), (0, false));
    }
}
