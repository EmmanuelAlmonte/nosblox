//! Synthetic fixtures for the capability analyser (verification-and-tips.md
//! 2.1): a PE32 / PE32+ builder with import and delay-load import tables, a
//! class-file builder, a raw ZIP writer for nested archives and a raw 7z
//! writer for stored members.
//!
//! Every byte is authored here: no retail file, no compiler output. The file
//! uses only `std`, so core and CLI tests can include it by path:
//!
//! ```ignore
//! #[path = "../../nosblox-core/tests/inspect_support.rs"]
//! mod inspect_support;
//! ```
//!
//! The compressing 7z and deflate builders need the core-only `sevenz-rust2`
//! and `zip` crates and live in `inspect.rs`.
#![allow(dead_code)]

pub fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
pub fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
pub fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
pub fn get32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// The escape of 2.1, written again here so tests do not lean on the code
/// under test: bytes outside 0x20-0x7E, and the backslash, become `\xNN`.
pub fn escaped(raw: &[u8]) -> String {
    let mut out = String::new();
    for &byte in raw {
        if (0x20..=0x7e).contains(&byte) && byte != b'\\' {
            out.push(byte as char);
        } else {
            out.push_str(&format!("\\x{byte:02x}"));
        }
    }
    out
}

// ---------------------------------------------------------------- PE

pub const MACHINE_X64: u16 = 0x8664;
pub const MACHINE_X86: u16 = 0x014c;
pub const MACHINE_ARM64: u16 = 0xaa64;
pub const SECTION_EXECUTE: u32 = 0x2000_0000;
pub const SECTION_READ: u32 = 0x4000_0000;
pub const SECTION_DATA: u32 = 0x0000_0040;

#[derive(Clone, Debug)]
pub enum Symbol {
    Name(Vec<u8>),
    Ordinal(u16),
}

#[derive(Clone, Debug)]
pub struct Import {
    pub dll: Vec<u8>,
    pub symbols: Vec<Symbol>,
}

/// One DLL with functions imported by name.
pub fn import(dll: &str, names: &[&str]) -> Import {
    Import {
        dll: dll.as_bytes().to_vec(),
        symbols: names
            .iter()
            .map(|name| Symbol::Name(name.as_bytes().to_vec()))
            .collect(),
    }
}

/// One DLL with functions imported by ordinal.
pub fn import_ordinals(dll: &str, ordinals: &[u16]) -> Import {
    Import {
        dll: dll.as_bytes().to_vec(),
        symbols: ordinals.iter().map(|&n| Symbol::Ordinal(n)).collect(),
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    pub name: Vec<u8>,
    pub characteristics: u32,
    pub data: Vec<u8>,
}

/// A section after the import section.
pub fn section(name: &str, characteristics: u32, data: Vec<u8>) -> Section {
    assert!(name.len() <= 8);
    Section {
        name: name.as_bytes().to_vec(),
        characteristics,
        data,
    }
}

#[derive(Clone, Debug)]
pub struct Pe {
    /// PE32+ when true, PE32 when false.
    pub wide: bool,
    pub machine: u16,
    pub dll: bool,
    pub imports: Vec<Import>,
    pub delay_imports: Vec<Import>,
    /// Sections after the import section.
    pub sections: Vec<Section>,
    /// Sets data directory 14.
    pub clr: bool,
    /// Sets data directory 4 and appends a small block for it.
    pub certificate: bool,
    /// False leaves `OriginalFirstThunk` 0, so names are read through
    /// `FirstThunk`.
    pub lookup_table: bool,
    /// Name of the first section, which holds every import structure.
    pub import_section_name: Vec<u8>,
}

/// Where the builder put things, for tests that then damage them.
#[derive(Clone, Debug)]
pub struct PeImage {
    pub bytes: Vec<u8>,
    /// `e_lfanew`: file offset of `PE\0\0`.
    pub pe_offset: usize,
    pub coff_offset: usize,
    pub optional_offset: usize,
    /// File offset of data directory 0; directory `n` is at `+ 8 * n`.
    pub directories_offset: usize,
    pub section_table_offset: usize,
    /// File offset and RVA of the import section's raw data.
    pub import_section_offset: usize,
    pub import_section_rva: u32,
    pub import_section_raw_size: usize,
    /// File offset of each import descriptor (20 bytes each).
    pub import_descriptors: Vec<usize>,
    /// File offset of each delay-load descriptor (32 bytes each).
    pub delay_descriptors: Vec<usize>,
    /// File offset of each import's lookup table, imports first, then delay.
    pub lookup_tables: Vec<usize>,
    /// File offset of each DLL name, imports first, then delay.
    pub dll_names: Vec<usize>,
    /// File offset of each hint/name entry, in declaration order.
    pub hint_names: Vec<usize>,
    /// Bytes per thunk: 4 for PE32, 8 for PE32+.
    pub thunk_size: usize,
}

impl PeImage {
    /// RVA of a file offset inside the import section.
    pub fn rva(&self, file_offset: usize) -> u32 {
        self.import_section_rva + (file_offset - self.import_section_offset) as u32
    }
    /// File offset of one field of data directory `index`.
    pub fn directory(&self, index: usize) -> usize {
        self.directories_offset + 8 * index
    }
    /// File offset of section header `index` (40 bytes each).
    pub fn section_header(&self, index: usize) -> usize {
        self.section_table_offset + 40 * index
    }
}

const PE_OFFSET: usize = 0x80;
const HEADERS_SIZE: usize = 0x400;
const FILE_ALIGN: usize = 0x200;
const SECTION_ALIGN: u32 = 0x1000;
const FIRST_RVA: u32 = 0x1000;

fn align(value: usize, to: usize) -> usize {
    value.div_ceil(to) * to
}

impl Pe {
    /// An x64 PE32+ executable when `wide`, an x86 PE32 executable otherwise.
    pub fn new(wide: bool) -> Self {
        Self {
            wide,
            machine: if wide { MACHINE_X64 } else { MACHINE_X86 },
            dll: false,
            imports: Vec::new(),
            delay_imports: Vec::new(),
            sections: Vec::new(),
            clr: false,
            certificate: false,
            lookup_table: true,
            import_section_name: b".idata".to_vec(),
        }
    }

    pub fn with_imports(wide: bool, imports: Vec<Import>) -> Self {
        Self {
            imports,
            ..Self::new(wide)
        }
    }

    pub fn build(&self) -> PeImage {
        let thunk = if self.wide { 8 } else { 4 };
        let optional_size = if self.wide { 240 } else { 224 };
        let section_count = 1 + self.sections.len();
        let optional_offset = PE_OFFSET + 24;
        let section_table_offset = optional_offset + optional_size;
        assert!(section_table_offset + 40 * section_count <= HEADERS_SIZE);
        assert!(self.import_section_name.len() <= 8);

        // Lay out the import section: descriptors, thunk tables, strings.
        let all: Vec<&Import> = self.imports.iter().chain(&self.delay_imports).collect();
        let mut cursor = 0usize;
        let import_descriptors_at = cursor;
        if !self.imports.is_empty() {
            cursor += 20 * (self.imports.len() + 1);
        }
        let delay_descriptors_at = cursor;
        if !self.delay_imports.is_empty() {
            cursor += 32 * (self.delay_imports.len() + 1);
        }
        // (lookup table, address table) per import.
        let mut tables = Vec::new();
        for import in &all {
            let size = thunk * (import.symbols.len() + 1);
            tables.push((cursor, cursor + size));
            cursor += 2 * size;
        }
        let mut data = vec![0u8; cursor];
        let mut dll_names = Vec::new();
        let mut hint_names = Vec::new();
        let mut thunk_values: Vec<Vec<u64>> = Vec::new();
        for import in &all {
            dll_names.push(data.len());
            data.extend(&import.dll);
            data.push(0);
            let mut values = Vec::new();
            for symbol in &import.symbols {
                match symbol {
                    Symbol::Name(name) => {
                        if data.len() % 2 == 1 {
                            data.push(0);
                        }
                        hint_names.push(data.len());
                        values.push(u64::from(FIRST_RVA) + data.len() as u64);
                        data.extend([0, 0]); // hint
                        data.extend(name);
                        data.push(0);
                    }
                    Symbol::Ordinal(ordinal) => {
                        let flag = if self.wide { 1u64 << 63 } else { 1u64 << 31 };
                        values.push(flag | u64::from(*ordinal));
                    }
                }
            }
            thunk_values.push(values);
        }
        for (&(lookup, address), values) in tables.iter().zip(&thunk_values) {
            for table in [lookup, address] {
                for (i, value) in values.iter().enumerate() {
                    let at = table + thunk * i;
                    if self.wide {
                        put64(&mut data, at, *value);
                    } else {
                        put32(&mut data, at, *value as u32);
                    }
                }
            }
        }
        let rva = |offset: usize| FIRST_RVA + offset as u32;
        for (i, _) in self.imports.iter().enumerate() {
            let at = import_descriptors_at + 20 * i;
            let (lookup, address) = tables[i];
            if self.lookup_table {
                put32(&mut data, at, rva(lookup));
            }
            put32(&mut data, at + 12, rva(dll_names[i]));
            put32(&mut data, at + 16, rva(address));
        }
        for (i, _) in self.delay_imports.iter().enumerate() {
            let at = delay_descriptors_at + 32 * i;
            let (lookup, address) = tables[self.imports.len() + i];
            put32(&mut data, at, 1); // attributes: the fields are RVAs
            put32(&mut data, at + 4, rva(dll_names[self.imports.len() + i]));
            put32(&mut data, at + 8, rva(address)); // module handle slot
            put32(&mut data, at + 12, rva(address));
            put32(&mut data, at + 16, rva(lookup));
        }
        if data.is_empty() {
            data.push(0);
        }
        let import_raw_size = align(data.len(), FILE_ALIGN);
        data.resize(import_raw_size, 0);

        // Headers.
        let mut bytes = vec![0u8; HEADERS_SIZE];
        bytes[..2].copy_from_slice(b"MZ");
        put32(&mut bytes, 0x3c, PE_OFFSET as u32);
        bytes[PE_OFFSET..PE_OFFSET + 4].copy_from_slice(b"PE\0\0");
        let coff = PE_OFFSET + 4;
        put16(&mut bytes, coff, self.machine);
        put16(&mut bytes, coff + 2, section_count as u16);
        put16(&mut bytes, coff + 16, optional_size as u16);
        put16(
            &mut bytes,
            coff + 18,
            0x0002 | if self.dll { 0x2000 } else { 0 },
        );
        put16(
            &mut bytes,
            optional_offset,
            if self.wide { 0x20b } else { 0x10b },
        );
        put32(&mut bytes, optional_offset + 32, SECTION_ALIGN);
        put32(&mut bytes, optional_offset + 36, FILE_ALIGN as u32);
        put32(&mut bytes, optional_offset + 60, HEADERS_SIZE as u32);
        let directories_offset = optional_offset + if self.wide { 112 } else { 96 };
        put32(&mut bytes, directories_offset - 4, 16);
        if !self.imports.is_empty() {
            put32(
                &mut bytes,
                directories_offset + 8,
                rva(import_descriptors_at),
            );
            put32(
                &mut bytes,
                directories_offset + 12,
                (20 * (self.imports.len() + 1)) as u32,
            );
        }
        if !self.delay_imports.is_empty() {
            put32(
                &mut bytes,
                directories_offset + 8 * 13,
                rva(delay_descriptors_at),
            );
            put32(
                &mut bytes,
                directories_offset + 8 * 13 + 4,
                (32 * (self.delay_imports.len() + 1)) as u32,
            );
        }
        if self.clr {
            put32(&mut bytes, directories_offset + 8 * 14, FIRST_RVA);
            put32(&mut bytes, directories_offset + 8 * 14 + 4, 72);
        }

        // Section table and raw data.
        let mut raw_offset = HEADERS_SIZE;
        let mut next_rva = FIRST_RVA;
        let mut write_section =
            |bytes: &mut Vec<u8>, index: usize, name: &[u8], flags: u32, raw: &[u8]| {
                let at = section_table_offset + 40 * index;
                bytes[at..at + name.len()].copy_from_slice(name);
                put32(bytes, at + 8, raw.len() as u32); // virtual size
                put32(bytes, at + 12, next_rva);
                put32(bytes, at + 16, raw.len() as u32);
                put32(bytes, at + 20, raw_offset as u32);
                put32(bytes, at + 36, flags);
                bytes.extend(raw);
                raw_offset += raw.len();
                next_rva += align(raw.len().max(1), SECTION_ALIGN as usize) as u32;
            };
        write_section(
            &mut bytes,
            0,
            &self.import_section_name,
            SECTION_READ | SECTION_DATA,
            &data,
        );
        for (i, extra) in self.sections.iter().enumerate() {
            let mut raw = extra.data.clone();
            raw.resize(align(raw.len(), FILE_ALIGN), 0);
            write_section(&mut bytes, 1 + i, &extra.name, extra.characteristics, &raw);
        }
        if self.certificate {
            // Directory 4 holds a file offset, not an RVA.
            let at = bytes.len() as u32;
            put32(&mut bytes, directories_offset + 8 * 4, at);
            put32(&mut bytes, directories_offset + 8 * 4 + 4, 8);
            bytes.extend([8, 0, 0, 0, 0, 2, 2, 0]);
        }

        let file = |offset: usize| HEADERS_SIZE + offset;
        PeImage {
            bytes,
            pe_offset: PE_OFFSET,
            coff_offset: coff,
            optional_offset,
            directories_offset,
            section_table_offset,
            import_section_offset: HEADERS_SIZE,
            import_section_rva: FIRST_RVA,
            import_section_raw_size: import_raw_size,
            import_descriptors: (0..self.imports.len())
                .map(|i| file(import_descriptors_at + 20 * i))
                .collect(),
            delay_descriptors: (0..self.delay_imports.len())
                .map(|i| file(delay_descriptors_at + 32 * i))
                .collect(),
            lookup_tables: tables.iter().map(|&(lookup, _)| file(lookup)).collect(),
            dll_names: dll_names.into_iter().map(file).collect(),
            hint_names: hint_names.into_iter().map(file).collect(),
            thunk_size: thunk,
        }
    }
}

/// A PE32+ (or PE32) image importing `names` from one DLL.
pub fn pe_importing(wide: bool, dll: &str, names: &[&str]) -> Vec<u8> {
    Pe::with_imports(wide, vec![import(dll, names)])
        .build()
        .bytes
}

// ---------------------------------------------------------------- class

/// A class file whose constant pool the test controls entry by entry.
#[derive(Clone, Debug)]
pub struct ClassFile {
    pub major: u16,
    pool: Vec<u8>,
    /// The next free index; also the `constant_pool_count` written.
    count: u16,
}

impl Default for ClassFile {
    fn default() -> Self {
        Self::new()
    }
}

impl ClassFile {
    pub fn new() -> Self {
        Self {
            major: 61,
            pool: Vec::new(),
            count: 1,
        }
    }

    /// Any entry: its tag, its bytes and the slots it takes.
    pub fn raw(&mut self, tag: u8, body: &[u8], slots: u16) -> u16 {
        let index = self.count;
        self.pool.push(tag);
        self.pool.extend(body);
        self.count += slots;
        index
    }

    pub fn utf8(&mut self, text: &[u8]) -> u16 {
        let mut body = (text.len() as u16).to_be_bytes().to_vec();
        body.extend(text);
        self.raw(1, &body, 1)
    }

    pub fn class_at(&mut self, name_index: u16) -> u16 {
        self.raw(7, &name_index.to_be_bytes(), 1)
    }

    /// A Utf8 entry and a Class entry that names it.
    pub fn class(&mut self, name: &str) -> u16 {
        self.class_bytes(name.as_bytes())
    }

    pub fn class_bytes(&mut self, name: &[u8]) -> u16 {
        let utf8 = self.utf8(name);
        self.class_at(utf8)
    }

    /// A Long, which takes two slots.
    pub fn long(&mut self, value: u64) -> u16 {
        self.raw(5, &value.to_be_bytes(), 2)
    }

    pub fn name_and_type(&mut self, name: &str, descriptor: &str) -> u16 {
        let name = self.utf8(name.as_bytes());
        let descriptor = self.utf8(descriptor.as_bytes());
        self.name_and_type_at(name, descriptor)
    }

    pub fn name_and_type_at(&mut self, name: u16, descriptor: u16) -> u16 {
        let mut body = name.to_be_bytes().to_vec();
        body.extend(descriptor.to_be_bytes());
        self.raw(12, &body, 1)
    }

    /// A reference by pool index: tag 10 (Methodref) or 11
    /// (InterfaceMethodref), or 9 for a Fieldref.
    pub fn reference(&mut self, tag: u8, class: u16, name_and_type: u16) -> u16 {
        let mut body = class.to_be_bytes().to_vec();
        body.extend(name_and_type.to_be_bytes());
        self.raw(tag, &body, 1)
    }

    /// Methodref -> Class -> Utf8 and -> NameAndType -> Utf8.
    pub fn method(&mut self, class: &str, name: &str) -> u16 {
        let class = self.class(class);
        let name_and_type = self.name_and_type(name, "()V");
        self.reference(10, class, name_and_type)
    }

    pub fn interface_method(&mut self, class: &str, name: &str) -> u16 {
        let class = self.class(class);
        let name_and_type = self.name_and_type(name, "()V");
        self.reference(11, class, name_and_type)
    }

    /// Bytes up to and including the constant pool.
    pub fn pool_only(&self) -> Vec<u8> {
        let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0];
        bytes.extend(self.major.to_be_bytes());
        bytes.extend(self.count.to_be_bytes());
        bytes.extend(&self.pool);
        bytes
    }

    /// A whole class file: the pool, then no interfaces, fields, methods or
    /// attributes.
    pub fn build(&self) -> Vec<u8> {
        let mut bytes = self.pool_only();
        bytes.extend([0x00, 0x21]); // access flags
        bytes.extend([0, 0, 0, 0]); // this_class, super_class
        bytes.extend([0, 0, 0, 0, 0, 0, 0, 0]); // four empty tables
        bytes
    }
}

/// A class file that references each class by name.
pub fn class_referencing(classes: &[&str]) -> Vec<u8> {
    let mut class = ClassFile::new();
    for name in classes {
        class.class(name);
    }
    class.build()
}

/// A class file with one method reference.
pub fn class_calling(class_name: &str, method: &str) -> Vec<u8> {
    let mut class = ClassFile::new();
    class.method(class_name, method);
    class.build()
}

// ---------------------------------------------------------------- ZIP

/// One raw ZIP record. The writer stores `data` as it is, whatever `method`
/// says, so a test can declare an encrypted member, a compression method this
/// build cannot decode, a wrong size or a wrong checksum.
#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    pub method: u16,
    pub flags: u16,
    /// Overrides the real CRC-32.
    pub crc: Option<u32>,
    /// Overrides the real uncompressed size.
    pub declared_size: Option<u32>,
    /// Extra field, written to the local and the central header.
    pub extra: Vec<u8>,
}

/// The WinZip AE-2 extra field (id 0x9901) of an AES-256 member whose real
/// compression method is "stored". A member that declares method 99 without
/// it is not a well-formed AES member.
pub const AES_EXTRA: [u8; 11] = [0x01, 0x99, 7, 0, 2, 0, b'A', b'E', 3, 0, 0];

pub fn entry(name: &str, data: &[u8]) -> ZipEntry {
    entry_bytes(name.as_bytes(), data)
}

pub fn entry_bytes(name: &[u8], data: &[u8]) -> ZipEntry {
    ZipEntry {
        name: name.to_vec(),
        data: data.to_vec(),
        method: 0,
        flags: 0x800,
        crc: None,
        declared_size: None,
        extra: Vec::new(),
    }
}

/// A stored ZIP that starts at byte 0 of its file.
pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let entries: Vec<ZipEntry> = entries
        .iter()
        .map(|(name, data)| entry(name, data))
        .collect();
    zip_entries(&entries, 0)
}

/// A raw ZIP whose offsets are written for an archive that starts `base`
/// bytes into its file: pass the length of whatever it is appended to.
pub fn zip_entries(entries: &[ZipEntry], base: u32) -> Vec<u8> {
    let (mut out, central) = zip_records(entries, base);
    let start = base + out.len() as u32;
    let size = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

/// The same archive with a ZIP64 end record and locator: the classic end
/// record holds only the "see ZIP64" markers. It starts at byte 0 of its file.
pub fn zip64_entries(entries: &[ZipEntry]) -> Vec<u8> {
    let (mut out, central) = zip_records(entries, 0);
    let start = out.len() as u64;
    let size = central.len() as u64;
    out.extend(central);
    let record = out.len() as u64;
    out.extend(0x0606_4b50u32.to_le_bytes());
    out.extend(44u64.to_le_bytes()); // size of the rest of this record
    out.extend(45u16.to_le_bytes()); // version made by
    out.extend(45u16.to_le_bytes()); // version needed
    out.extend([0u8; 8]); // this disk, directory disk
    out.extend((entries.len() as u64).to_le_bytes());
    out.extend((entries.len() as u64).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0x0706_4b50u32.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // disk of the ZIP64 end record
    out.extend(record.to_le_bytes());
    out.extend(1u32.to_le_bytes()); // disks
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend([0xffu8; 12]); // counts, size and start: see ZIP64
    out.extend(0u16.to_le_bytes());
    out
}

/// The local records and the central directory of `entries`.
fn zip_records(entries: &[ZipEntry], base: u32) -> (Vec<u8>, Vec<u8>) {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = base + out.len() as u32;
        let crc = entry.crc.unwrap_or_else(|| crc32(&entry.data));
        let size = entry.declared_size.unwrap_or(entry.data.len() as u32);
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(20u16.to_le_bytes());
        out.extend(entry.flags.to_le_bytes());
        out.extend(entry.method.to_le_bytes());
        out.extend([0u8; 4]); // time, date
        out.extend(crc.to_le_bytes());
        out.extend((entry.data.len() as u32).to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend((entry.name.len() as u16).to_le_bytes());
        out.extend((entry.extra.len() as u16).to_le_bytes());
        out.extend(&entry.name);
        out.extend(&entry.extra);
        out.extend(&entry.data);

        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(0x0314u16.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(entry.flags.to_le_bytes());
        central.extend(entry.method.to_le_bytes());
        central.extend([0u8; 4]);
        central.extend(crc.to_le_bytes());
        central.extend((entry.data.len() as u32).to_le_bytes());
        central.extend(size.to_le_bytes());
        central.extend((entry.name.len() as u16).to_le_bytes());
        central.extend((entry.extra.len() as u16).to_le_bytes());
        central.extend([0u8; 6]); // comment, disk, internal attributes
        let directory = entry.name.ends_with(b"/") && entry.data.is_empty();
        central.extend(
            if directory {
                0x41ed_0010u32
            } else {
                0x81a4_0000
            }
            .to_le_bytes(),
        );
        central.extend(offset.to_le_bytes());
        central.extend(&entry.name);
        central.extend(&entry.extra);
    }
    (out, central)
}

/// `inner` wrapped in `layers` stored ZIPs, outermost last. `names[i]` is the
/// member name used at wrap `i` (the innermost wrap first).
pub fn nest(inner: &[u8], names: &[&str]) -> Vec<u8> {
    let mut bytes = inner.to_vec();
    for name in names {
        bytes = zip(&[(name, &bytes)]);
    }
    bytes
}

/// `host` followed by a ZIP of `entries`. With `rewritten` the ZIP's offsets
/// count from the start of the combined file, as a self-extracting archive or
/// a signed JAR stub has them; without, they still count from the ZIP's own
/// start, as after a plain `copy /b a + b`.
pub fn append_zip(host: &[u8], entries: &[ZipEntry], rewritten: bool) -> Vec<u8> {
    let base = if rewritten { host.len() as u32 } else { 0 };
    let mut out = host.to_vec();
    out.extend(zip_entries(entries, base));
    out
}

// ---------------------------------------------------------------- 7z

/// 7z coder ids. `SEVEN_COPY` stores; this build cannot decode `SEVEN_BZIP2`;
/// `SEVEN_AES` marks an encrypted block.
pub const SEVEN_COPY: &[u8] = &[0x00];
pub const SEVEN_BZIP2: &[u8] = &[0x04, 0x02, 0x02];
pub const SEVEN_AES: &[u8] = &[0x06, 0xf1, 0x07, 0x01];

/// One block of a hand-written 7z: the coder its header declares and its
/// members. The writer stores the members' bytes as they are whatever the
/// coder says, so a block that declares another coder is one the reader cannot
/// decode. Two or more members make a solid block.
#[derive(Clone, Debug)]
pub struct SevenBlock<'a> {
    pub coder: &'a [u8],
    pub files: Vec<(&'a str, &'a [u8])>,
}

/// One stored block per member.
pub fn seven_blocks<'a>(files: &[(&'a str, &'a [u8])]) -> Vec<SevenBlock<'a>> {
    files
        .iter()
        .map(|&file| SevenBlock {
            coder: SEVEN_COPY,
            files: vec![file],
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct SevenImage {
    pub bytes: Vec<u8>,
    /// File offset of the plain (not encoded) header, which runs to the end
    /// of the file. The members' bytes sit between byte 32 and this offset.
    pub header_offset: usize,
}

/// A 7z number: the count of leading one-bits in the first byte is the count
/// of little-endian bytes that follow; its other bits are the top of the value.
pub fn seven_number(value: u64, out: &mut Vec<u8>) {
    for extra in 0..8usize {
        if value < 1u64 << (7 * (extra + 1)) {
            out.push(!(0xffu8 >> extra) | (value >> (8 * extra)) as u8);
            out.extend(&value.to_le_bytes()[..extra]);
            return;
        }
    }
    out.push(0xff);
    out.extend(value.to_le_bytes());
}

/// A 7z archive with a plain header, written by hand: a source independent of
/// the `sevenz-rust2` writer. Every member needs at least one byte and every
/// block at least one member.
pub fn seven_stored(blocks: &[SevenBlock]) -> SevenImage {
    let mut bytes = vec![0u8; 32];
    let sizes: Vec<u64> = blocks
        .iter()
        .map(|block| {
            assert!(!block.files.is_empty() && !block.coder.is_empty() && block.coder.len() < 16);
            block
                .files
                .iter()
                .map(|(_, data)| {
                    assert!(!data.is_empty());
                    bytes.extend(*data);
                    data.len() as u64
                })
                .sum()
        })
        .collect();
    let header_offset = bytes.len();
    let files: Vec<&(&str, &[u8])> = blocks.iter().flat_map(|block| &block.files).collect();

    let mut header = vec![0x01, 0x04]; // header, main streams
    header.push(0x06); // pack info: position, stream count, sizes
    seven_number(0, &mut header);
    seven_number(blocks.len() as u64, &mut header);
    header.push(0x09);
    for &size in &sizes {
        seven_number(size, &mut header);
    }
    header.push(0x00);
    header.extend([0x07, 0x0b]); // unpack info: folders
    seven_number(blocks.len() as u64, &mut header);
    header.push(0x00); // not external
    for block in blocks {
        seven_number(1, &mut header); // one coder
        header.push(block.coder.len() as u8); // simple coder, no properties
        header.extend(block.coder);
    }
    header.push(0x0c); // unpack size of each folder
    for &size in &sizes {
        seven_number(size, &mut header);
    }
    header.push(0x00);
    header.extend([0x08, 0x0d]); // substreams: member count of each folder
    for block in blocks {
        seven_number(block.files.len() as u64, &mut header);
    }
    header.push(0x09); // sizes of every member but the last of each folder
    for block in blocks {
        for (_, data) in &block.files[..block.files.len() - 1] {
            seven_number(data.len() as u64, &mut header);
        }
    }
    header.extend([0x0a, 0x01]); // checksums, all defined
    for (_, data) in &files {
        header.extend(crc32(data).to_le_bytes());
    }
    header.extend([0x00, 0x00]); // end of substreams, end of streams
    header.push(0x05); // files
    seven_number(files.len() as u64, &mut header);
    let mut names = vec![0x00]; // not external
    for (name, _) in &files {
        for unit in name.encode_utf16().chain([0]) {
            names.extend(unit.to_le_bytes());
        }
    }
    header.push(0x11);
    seven_number(names.len() as u64, &mut header);
    header.extend(names);
    header.extend([0x00, 0x00]); // end of files, end of header

    bytes[..8].copy_from_slice(&[b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, 0x00, 0x04]);
    put64(&mut bytes, 12, (header_offset - 32) as u64);
    put64(&mut bytes, 20, header.len() as u64);
    bytes.extend(header);
    seven_seal(&mut bytes);
    SevenImage {
        bytes,
        header_offset,
    }
}

/// Recompute both checksums of a 7z whose header a test has changed, so the
/// change reaches the header parser instead of failing the checksum.
pub fn seven_seal(bytes: &mut [u8]) {
    let offset = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
    let header = crc32(&bytes[offset..offset + size]);
    put32(bytes, 28, header);
    let start = crc32(&bytes[12..32]);
    put32(bytes, 8, start);
}

/// A 7z around a plain header the test wrote byte by byte: `packed` at byte
/// 32, then `header`, with both checksums. For headers `seven_stored` cannot
/// express, such as a folder with several coders or explicit stream counts.
pub fn seven_with_header(packed: &[u8], header: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 32];
    bytes[..8].copy_from_slice(&[b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, 0x00, 0x04]);
    put64(&mut bytes, 12, packed.len() as u64);
    put64(&mut bytes, 20, header.len() as u64);
    bytes.extend(packed);
    bytes.extend(header);
    seven_seal(&mut bytes);
    bytes
}

// ---------------------------------------------------------------- other formats

/// A thin Mach-O header: 64-bit or 32-bit, in either byte order.
pub fn macho(wide: bool, big_endian: bool) -> Vec<u8> {
    let magic: u32 = if wide { 0xfeed_facf } else { 0xfeed_face };
    let mut bytes = if big_endian {
        magic.to_be_bytes().to_vec()
    } else {
        magic.to_le_bytes().to_vec()
    };
    bytes.extend([0u8; 28]);
    bytes
}

/// A fat Mach-O header naming `architectures` slices (no slice data).
pub fn fat_macho(architectures: u32) -> Vec<u8> {
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe];
    bytes.extend(architectures.to_be_bytes());
    bytes.extend(vec![0u8; 20 * architectures.min(8) as usize]);
    bytes
}

pub fn elf() -> Vec<u8> {
    let mut bytes = b"\x7fELF\x02\x01\x01\x00".to_vec();
    bytes.extend([0u8; 56]);
    bytes
}

/// A small deterministic generator for byte-flip tests (xorshift64*).
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound.max(1) as u64) as usize
    }
}

// ---------------------------------------------------------------- hostile archives

/// A ZIP whose directory passes a structural walk and is refused by the `zip`
/// crate (its last record declares method 99 without the AES extra field). A
/// stored member holds `ends` fake end records, each pointing at one shared
/// fake directory of `records` well-formed records followed by a refused one.
/// A reader that goes back to earlier end records after a refusal parses the
/// fake directory once per fake end record.
pub fn zip_with_fake_end_records(ends: usize, records: u16) -> Vec<u8> {
    let name = "data.bin";
    // The member's data starts right after the first local header.
    let fake_directory_at = 30 + name.len() as u32;
    let record = |method: u16| {
        let mut record = vec![0u8; 46];
        put32(&mut record, 0, 0x0201_4b50);
        put16(&mut record, 10, method);
        record
    };
    let mut data = Vec::new();
    for _ in 0..records {
        data.extend(record(0));
    }
    data.extend(record(99));
    let size = data.len() as u32;
    for _ in 0..ends {
        let mut end = vec![0u8; 22];
        put32(&mut end, 0, 0x0605_4b50);
        put16(&mut end, 8, records + 1);
        put16(&mut end, 10, records + 1);
        put32(&mut end, 12, size);
        put32(&mut end, 16, fake_directory_at);
        data.extend(end);
    }
    let refused = ZipEntry {
        method: 99,
        ..entry(
            "secret/Run.class",
            &class_calling("java/lang/Runtime", "exec"),
        )
    };
    zip_entries(&[entry(name, &data), refused], 0)
}

/// A ZIP with one local record that holds `stream` as deflate data, and
/// `count` directory records with distinct names that all point at it, each
/// declaring `declared` uncompressed bytes.
pub fn zip_with_overlapping_entries(stream: &[u8], count: usize, declared: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(0x0403_4b50u32.to_le_bytes());
    out.extend(20u16.to_le_bytes());
    out.extend(0x800u16.to_le_bytes());
    out.extend(8u16.to_le_bytes()); // deflate
    out.extend([0u8; 8]); // time, date, checksum
    out.extend((stream.len() as u32).to_le_bytes());
    out.extend(declared.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.push(b'x');
    out.extend(stream);
    let start = out.len() as u32;
    let mut central = Vec::new();
    for index in 0..count {
        let name = format!("m{index}");
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(0x0314u16.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(0x800u16.to_le_bytes());
        central.extend(8u16.to_le_bytes());
        central.extend([0u8; 8]);
        central.extend((stream.len() as u32).to_le_bytes());
        central.extend(declared.to_le_bytes());
        central.extend((name.len() as u16).to_le_bytes());
        central.extend([0u8; 8]); // extra, comment, disk, internal attributes
        central.extend(0x81a4_0000u32.to_le_bytes());
        central.extend(0u32.to_le_bytes()); // every record: the one local header
        central.extend(name.as_bytes());
    }
    let size = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((count as u16).to_le_bytes());
    out.extend((count as u16).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}
