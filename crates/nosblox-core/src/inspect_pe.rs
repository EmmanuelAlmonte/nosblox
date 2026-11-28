//! PE import analysis and its mapping table (verification-and-tips.md 2.1).
//!
//! Reads the import directory (data directory 1) and the delay-load import
//! directory (13) of a PE32 or PE32+ file through the section table. No export
//! directory is read. All RVA, size and offset maths is checked u64 arithmetic
//! and every read goes through `get`: a wrap or a range outside the file ends
//! that walk and keeps what was read before.
use crate::inspect::{
    Capability, Leaf, Limits, Machine, Note, PeInfo, PeKind, Reason, Reasons, Status, escape, le16,
    le32, le64, slice,
};

/// Any import from one of these DLLs, by name or by ordinal. Matched against
/// the base name: lower-cased, directory part removed, trailing dots removed,
/// then one trailing `.dll` removed.
pub const PE_DLLS: &[(&str, Capability)] = &[
    ("ws2_32", Capability::Network),
    ("wsock32", Capability::Network),
    ("winhttp", Capability::Network),
    ("wininet", Capability::Network),
    ("urlmon", Capability::Network),
    ("dnsapi", Capability::Network),
    ("mswsock", Capability::Network),
    ("vaultcli", Capability::CredentialStore),
];

/// Imported function names, matched exactly and case-sensitively under any DLL
/// (API-set and C runtime DLL names vary). An import by ordinal never matches.
pub const PE_FUNCTIONS: &[(&str, Capability)] = &[
    ("CreateProcessA", Capability::ProcessStart),
    ("CreateProcessW", Capability::ProcessStart),
    ("CreateProcessAsUserA", Capability::ProcessStart),
    ("CreateProcessAsUserW", Capability::ProcessStart),
    ("CreateProcessWithLogonW", Capability::ProcessStart),
    ("CreateProcessWithTokenW", Capability::ProcessStart),
    ("ShellExecuteA", Capability::ProcessStart),
    ("ShellExecuteW", Capability::ProcessStart),
    ("ShellExecuteExA", Capability::ProcessStart),
    ("ShellExecuteExW", Capability::ProcessStart),
    ("WinExec", Capability::ProcessStart),
    ("system", Capability::ProcessStart),
    ("_wsystem", Capability::ProcessStart),
    ("_spawnl", Capability::ProcessStart),
    ("_spawnle", Capability::ProcessStart),
    ("_spawnlp", Capability::ProcessStart),
    ("_spawnlpe", Capability::ProcessStart),
    ("_spawnv", Capability::ProcessStart),
    ("_spawnve", Capability::ProcessStart),
    ("_spawnvp", Capability::ProcessStart),
    ("_spawnvpe", Capability::ProcessStart),
    ("_execl", Capability::ProcessStart),
    ("_execle", Capability::ProcessStart),
    ("_execlp", Capability::ProcessStart),
    ("_execlpe", Capability::ProcessStart),
    ("_execv", Capability::ProcessStart),
    ("_execve", Capability::ProcessStart),
    ("_execvp", Capability::ProcessStart),
    ("_execvpe", Capability::ProcessStart),
    ("_wspawnl", Capability::ProcessStart),
    ("_wspawnle", Capability::ProcessStart),
    ("_wspawnlp", Capability::ProcessStart),
    ("_wspawnlpe", Capability::ProcessStart),
    ("_wspawnv", Capability::ProcessStart),
    ("_wspawnve", Capability::ProcessStart),
    ("_wspawnvp", Capability::ProcessStart),
    ("_wspawnvpe", Capability::ProcessStart),
    ("_wexecl", Capability::ProcessStart),
    ("_wexecle", Capability::ProcessStart),
    ("_wexeclp", Capability::ProcessStart),
    ("_wexeclpe", Capability::ProcessStart),
    ("_wexecv", Capability::ProcessStart),
    ("_wexecve", Capability::ProcessStart),
    ("_wexecvp", Capability::ProcessStart),
    ("_wexecvpe", Capability::ProcessStart),
    ("CreateRemoteThread", Capability::ProcessInjection),
    ("CreateRemoteThreadEx", Capability::ProcessInjection),
    ("WriteProcessMemory", Capability::ProcessInjection),
    ("ReadProcessMemory", Capability::ProcessInjection),
    ("VirtualAllocEx", Capability::ProcessInjection),
    ("NtWriteVirtualMemory", Capability::ProcessInjection),
    ("ZwWriteVirtualMemory", Capability::ProcessInjection),
    ("NtMapViewOfSection", Capability::ProcessInjection),
    ("ZwMapViewOfSection", Capability::ProcessInjection),
    ("QueueUserAPC", Capability::ProcessInjection),
    ("SetThreadContext", Capability::ProcessInjection),
    ("RtlCreateUserThread", Capability::ProcessInjection),
    ("SetWindowsHookExA", Capability::ProcessInjection),
    ("SetWindowsHookExW", Capability::ProcessInjection),
    ("CredReadA", Capability::CredentialStore),
    ("CredReadW", Capability::CredentialStore),
    ("CredReadDomainCredentialsA", Capability::CredentialStore),
    ("CredReadDomainCredentialsW", Capability::CredentialStore),
    ("CredEnumerateA", Capability::CredentialStore),
    ("CredEnumerateW", Capability::CredentialStore),
    ("CryptUnprotectData", Capability::CredentialStore),
    ("LsaRetrievePrivateData", Capability::CredentialStore),
    ("CreateServiceA", Capability::ServiceControl),
    ("CreateServiceW", Capability::ServiceControl),
    ("OpenSCManagerA", Capability::ServiceControl),
    ("OpenSCManagerW", Capability::ServiceControl),
    ("RegSetValueA", Capability::RegistryWrite),
    ("RegSetValueW", Capability::RegistryWrite),
    ("RegSetValueExA", Capability::RegistryWrite),
    ("RegSetValueExW", Capability::RegistryWrite),
    ("RegCreateKeyA", Capability::RegistryWrite),
    ("RegCreateKeyW", Capability::RegistryWrite),
    ("RegCreateKeyExA", Capability::RegistryWrite),
    ("RegCreateKeyExW", Capability::RegistryWrite),
    ("RegCreateKeyTransactedA", Capability::RegistryWrite),
    ("RegCreateKeyTransactedW", Capability::RegistryWrite),
    ("RegSetKeyValueA", Capability::RegistryWrite),
    ("RegSetKeyValueW", Capability::RegistryWrite),
];

/// Importing one of these gives the note `loads-libraries-at-runtime`: the
/// import list is then not the whole picture.
pub const PE_RUNTIME_LOADERS: &[&str] = &[
    "LoadLibraryA",
    "LoadLibraryW",
    "LoadLibraryExA",
    "LoadLibraryExW",
    "GetProcAddress",
    "LdrLoadDll",
    "LdrGetProcedureAddress",
];

/// Section names that give the note `packer-section`, matched exactly and
/// case-sensitively after trailing NULs are removed. Not pinned from a source.
pub const PACKER_SECTIONS: &[&str] = &[
    "UPX0", "UPX1", "UPX2", ".aspack", ".themida", ".vmp0", ".vmp1", ".MPRESS1", ".MPRESS2",
    ".petite",
];

/// Shannon entropy, in bits per byte, at which an executable section gives the
/// note `high-entropy-section` (a nosblox threshold).
pub const HIGH_ENTROPY_BITS: f64 = 7.2;

const IMAGE_FILE_DLL: u16 = 0x2000;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const DIR_IMPORT: u64 = 1;
const DIR_CERTIFICATE: u64 = 4;
const DIR_DELAY_IMPORT: u64 = 13;
const DIR_CLR: u64 = 14;

/// `MZ`, `e_lfanew` and `PE\0\0`, from the start of the file.
pub(crate) fn is_pe(bytes: &[u8]) -> bool {
    bytes.get(..2) == Some(b"MZ")
        && le32(bytes, 0x3c).and_then(|at| slice(bytes, u64::from(at), 4)) == Some(b"PE\0\0")
}

struct Section {
    name: [u8; 8],
    virtual_address: u64,
    raw_size: u64,
    raw_pointer: u64,
    characteristics: u32,
}

struct Headers {
    machine: u16,
    characteristics: u16,
    wide: bool,
    /// File offset of data directory 0.
    directories: u64,
    directory_count: u64,
    declared_sections: usize,
    sections: Vec<Section>,
}

/// The COFF header, the optional header and the section table. `None` when one
/// of them cannot be read: the report is then `none`/`malformed` with no `pe`.
fn headers(bytes: &[u8], limits: &Limits) -> Option<Headers> {
    let coff = u64::from(le32(bytes, 0x3c)?).checked_add(4)?;
    let machine = le16(bytes, coff)?;
    let declared_sections = usize::from(le16(bytes, coff.checked_add(2)?)?);
    let optional_size = u64::from(le16(bytes, coff.checked_add(16)?)?);
    let characteristics = le16(bytes, coff.checked_add(18)?)?;
    let optional = coff.checked_add(20)?;
    let (wide, count_at, first_directory) = match le16(bytes, optional)? {
        0x10b => (false, 92, 96),
        0x20b => (true, 108, 112),
        _ => return None,
    };
    let directory_count = u64::from(le32(bytes, optional.checked_add(count_at)?)?);
    // Too short for the directories it declares, or not inside the file.
    let needed = directory_count
        .checked_mul(8)?
        .checked_add(first_directory)?;
    if optional_size < needed {
        return None;
    }
    slice(bytes, optional, optional_size)?;
    let table = optional.checked_add(optional_size)?;
    let used = declared_sections.min(limits.max_sections);
    let mut sections = Vec::with_capacity(used);
    for index in 0..used as u64 {
        let record = slice(bytes, table.checked_add(index.checked_mul(40)?)?, 40)?;
        sections.push(Section {
            name: record.get(..8)?.try_into().ok()?,
            virtual_address: u64::from(le32(record, 12)?),
            raw_size: u64::from(le32(record, 16)?),
            raw_pointer: u64::from(le32(record, 20)?),
            characteristics: le32(record, 36)?,
        });
    }
    Some(Headers {
        machine,
        characteristics,
        wide,
        directories: optional.checked_add(first_directory)?,
        directory_count,
        declared_sections,
        sections,
    })
}

/// True when the section table can map an RVA to other file bytes than the
/// Windows loader would. nosblox keeps its own rule (`Imports::offset`) and
/// does not model the loader; it only refuses to call such a file `full`.
/// Two layouts count, both for a section with raw data: its raw size reaches
/// past the address of a later section (a loader ends a section at its
/// virtual size, so the later section's bytes are read there), or its raw
/// pointer is not a multiple of 512 (a loader rounds it down). Linker output
/// has neither.
fn ambiguous_mapping(sections: &[Section]) -> bool {
    sections
        .iter()
        .filter(|section| section.raw_size != 0)
        .any(|section| {
            let end = section.virtual_address.saturating_add(section.raw_size);
            section.raw_pointer % 512 != 0
                || sections.iter().any(|later| {
                    later.virtual_address > section.virtual_address && end > later.virtual_address
                })
        })
}

/// How one directory walk ended.
enum Walked {
    Normal,
    Stopped(Reason),
}

struct Imports<'a> {
    bytes: &'a [u8],
    headers: &'a Headers,
    limits: &'a Limits,
    dlls: u64,
    functions: u64,
    leaf: Leaf,
}

impl Imports<'_> {
    /// The address field of a data directory when it is present: its index is
    /// below `NumberOfRvaAndSizes` and its address is not 0.
    fn directory(&self, index: u64) -> Option<u64> {
        if index >= self.headers.directory_count {
            return None;
        }
        let at = self
            .headers
            .directories
            .checked_add(index.checked_mul(8)?)?;
        le32(self.bytes, at)
            .map(u64::from)
            .filter(|&address| address != 0)
    }

    /// The file offset of an RVA, through the first section in table order
    /// whose range holds it. `ambiguous_mapping` names the layouts in which a
    /// loader would read other bytes.
    fn offset(&self, rva: u64) -> Option<u64> {
        self.headers.sections.iter().find_map(|section| {
            let end = section.virtual_address.checked_add(section.raw_size)?;
            if rva < section.virtual_address || rva >= end {
                return None;
            }
            section
                .raw_pointer
                .checked_add(rva - section.virtual_address)
        })
    }

    fn at(&self, rva: u64, len: u64) -> Option<&[u8]> {
        slice(self.bytes, self.offset(rva)?, len)
    }

    /// A NUL-terminated name, cut to the name bound. `None` when the RVA maps
    /// to no section or no terminator is found within the scan bound.
    fn name(&self, rva: u64) -> Option<&[u8]> {
        let start = usize::try_from(self.offset(rva)?).ok()?;
        let rest = self.bytes.get(start..)?;
        let window = rest.get(..self.limits.max_name_scan_bytes).unwrap_or(rest);
        let length = window.iter().position(|&byte| byte == 0)?;
        window.get(..length.min(self.limits.max_name_bytes))
    }

    /// The import directory: 20-byte descriptors up to an all-zero one.
    fn import_directory(&mut self, start: u64) -> Walked {
        let mut rva = start;
        loop {
            let Some(descriptor) = self.at(rva, 20) else {
                return Walked::Stopped(Reason::Malformed);
            };
            if descriptor.iter().all(|&byte| byte == 0) {
                return Walked::Normal;
            }
            if self.dlls >= self.limits.max_imported_dlls as u64 {
                return Walked::Stopped(Reason::Bounds);
            }
            let (Some(lookup), Some(name), Some(first_thunk)) = (
                le32(descriptor, 0),
                le32(descriptor, 12),
                le32(descriptor, 16),
            ) else {
                return Walked::Stopped(Reason::Malformed);
            };
            let Some(dll) = self.name(u64::from(name)) else {
                return Walked::Stopped(Reason::Malformed);
            };
            let dll = dll.to_ascii_lowercase();
            self.dlls += 1;
            // Names are read through the import lookup table; when it is 0,
            // through the address table.
            let table = if lookup != 0 { lookup } else { first_thunk };
            if let Walked::Stopped(reason) = self.thunks(u64::from(table), &dll) {
                return Walked::Stopped(reason);
            }
            let Some(next) = rva.checked_add(20) else {
                return Walked::Stopped(Reason::Malformed);
            };
            rva = next;
        }
    }

    /// The delay-load directory: 32-byte descriptors up to an all-zero one.
    fn delay_directory(&mut self, start: u64) -> Walked {
        let mut rva = start;
        loop {
            let Some(descriptor) = self.at(rva, 32) else {
                return Walked::Stopped(Reason::Malformed);
            };
            if descriptor.iter().all(|&byte| byte == 0) {
                return Walked::Normal;
            }
            if self.dlls >= self.limits.max_imported_dlls as u64 {
                return Walked::Stopped(Reason::Bounds);
            }
            let (Some(attributes), Some(name), Some(names)) = (
                le32(descriptor, 0),
                le32(descriptor, 4),
                le32(descriptor, 16),
            ) else {
                return Walked::Stopped(Reason::Malformed);
            };
            // Without attribute bit 0 the fields are addresses, not RVAs.
            if attributes & 1 == 0 {
                return Walked::Stopped(Reason::FormatNotAnalysed);
            }
            let Some(dll) = self.name(u64::from(name)) else {
                return Walked::Stopped(Reason::Malformed);
            };
            let dll = dll.to_ascii_lowercase();
            self.dlls += 1;
            // The delay-load address table holds code addresses, so names can
            // only come from the name table.
            if names == 0 {
                return Walked::Stopped(Reason::Malformed);
            }
            if let Walked::Stopped(reason) = self.thunks(u64::from(names), &dll) {
                return Walked::Stopped(reason);
            }
            let Some(next) = rva.checked_add(32) else {
                return Walked::Stopped(Reason::Malformed);
            };
            rva = next;
        }
    }

    /// One thunk table: 4 bytes per entry for PE32 and 8 for PE32+, up to a
    /// zero entry. The top bit marks an import by ordinal (low 16 bits).
    fn thunks(&mut self, table: u64, dll: &[u8]) -> Walked {
        let (width, ordinal_bit) = if self.headers.wide {
            (8, 1u64 << 63)
        } else {
            (4, 1u64 << 31)
        };
        let dll_text = escape(dll);
        let dll_capability = dll_row(dll);
        let mut rva = table;
        loop {
            let value = if self.headers.wide {
                self.offset(rva).and_then(|at| le64(self.bytes, at))
            } else {
                self.offset(rva)
                    .and_then(|at| le32(self.bytes, at))
                    .map(u64::from)
            };
            let Some(value) = value else {
                return Walked::Stopped(Reason::Malformed);
            };
            if value == 0 {
                return Walked::Normal;
            }
            if self.functions >= self.limits.max_imported_functions as u64 {
                return Walked::Stopped(Reason::Bounds);
            }
            if value & ordinal_bit != 0 {
                self.functions += 1;
                self.leaf.notes.insert(Note::OrdinalImports);
                if let Some(capability) = dll_capability {
                    self.leaf
                        .add(capability, format!("{dll_text}#{}", value & 0xffff));
                }
            } else {
                // The entry is the RVA of a hint (2 bytes) and a name.
                let Some(function) = value.checked_add(2).and_then(|at| self.name(at)) else {
                    return Walked::Stopped(Reason::Malformed);
                };
                let function = function.to_vec();
                self.functions += 1;
                if PE_RUNTIME_LOADERS
                    .iter()
                    .any(|name| name.as_bytes() == function)
                {
                    self.leaf.notes.insert(Note::LoadsLibrariesAtRuntime);
                }
                let by_name = PE_FUNCTIONS
                    .iter()
                    .find(|(name, _)| name.as_bytes() == function)
                    .map(|&(_, capability)| capability);
                // A function row and a DLL row can both match one import.
                let matched = [by_name, dll_capability.filter(|&row| Some(row) != by_name)];
                if matched.iter().any(Option::is_some) {
                    let entry = format!("{dll_text}!{}", escape(&function));
                    for capability in matched.into_iter().flatten() {
                        self.leaf.add(capability, entry.clone());
                    }
                }
            }
            let Some(next) = rva.checked_add(width) else {
                return Walked::Stopped(Reason::Malformed);
            };
            rva = next;
        }
    }
}

/// The capability of a DLL row, matched on the base name of the recorded
/// (lower-cased) DLL name.
fn dll_row(dll: &[u8]) -> Option<Capability> {
    let base = dll
        .rsplit(|&byte| byte == b'/' || byte == b'\\')
        .next()
        .unwrap_or(dll);
    let mut end = base.len();
    while end > 0 && base[end - 1] == b'.' {
        end -= 1;
    }
    let base = &base[..end];
    let base = base.strip_suffix(b".dll").unwrap_or(base);
    PE_DLLS
        .iter()
        .find(|(name, _)| name.as_bytes() == base)
        .map(|&(_, capability)| capability)
}

pub(crate) fn entropy_bits(data: &[u8]) -> f64 {
    let mut counts = [0u64; 256];
    for &byte in data {
        counts[byte as usize] += 1;
    }
    let total = data.len() as f64;
    counts
        .iter()
        .filter(|&&count| count != 0)
        .map(|&count| {
            let share = count as f64 / total;
            -share * share.log2()
        })
        .sum()
}

/// Analyse a file already recognised by [`is_pe`].
pub(crate) fn analyse(bytes: &[u8], limits: &Limits) -> Leaf {
    let Some(headers) = headers(bytes, limits) else {
        return Leaf::new(Status::None(Reason::Malformed));
    };
    let mut reasons = Reasons::default();
    let mut imports = Imports {
        bytes,
        headers: &headers,
        limits,
        dlls: 0,
        functions: 0,
        leaf: Leaf::new(Status::Full),
    };
    // With more sections than the bound only the first ones are used; the
    // import walks still run.
    if headers.declared_sections > limits.max_sections {
        reasons.add(Reason::Bounds);
    }
    if ambiguous_mapping(&headers.sections) {
        reasons.add(Reason::Malformed);
    }
    let mut normal = true;
    if let Some(start) = imports.directory(DIR_IMPORT)
        && let Walked::Stopped(reason) = imports.import_directory(start)
    {
        reasons.add(reason);
        normal = false;
    }
    if let Some(start) = imports.directory(DIR_DELAY_IMPORT) {
        imports.leaf.notes.insert(Note::DelayImports);
        if let Walked::Stopped(reason) = imports.delay_directory(start) {
            reasons.add(reason);
            normal = false;
        }
    }
    if normal && imports.functions == 0 {
        imports.leaf.notes.insert(Note::NoImports);
    }
    if imports.directory(DIR_CERTIFICATE).is_some() {
        imports.leaf.notes.insert(Note::SignatureBlockPresent);
    }
    if imports.directory(DIR_CLR).is_some() {
        // The .NET analysis is not built: native imports are still reported.
        imports.leaf.notes.insert(Note::ManagedCodeNotAnalysed);
        reasons.add(Reason::FormatNotAnalysed);
    }
    // Sections may overlap in a hostile file. The entropy pass reads each
    // file byte at most once in total, so it stays linear in the file size.
    let mut entropy_budget = bytes.len() as u64;
    for section in &headers.sections {
        let trimmed = section
            .name
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(&section.name[..0], |last| &section.name[..=last]);
        if PACKER_SECTIONS
            .iter()
            .any(|name| name.as_bytes() == trimmed)
        {
            imports.leaf.notes.insert(Note::PackerSection);
        }
        if section.characteristics & IMAGE_SCN_MEM_EXECUTE == 0 {
            continue;
        }
        let start = section.raw_pointer.min(bytes.len() as u64);
        let end = section
            .raw_pointer
            .saturating_add(section.raw_size)
            .min(bytes.len() as u64);
        let length = end - start;
        if length < limits.entropy_min_bytes {
            continue;
        }
        if length > entropy_budget {
            reasons.add(Reason::Bounds);
            continue;
        }
        entropy_budget -= length;
        if let Some(data) = slice(bytes, start, length)
            && entropy_bits(data) >= HIGH_ENTROPY_BITS
        {
            imports.leaf.notes.insert(Note::HighEntropySection);
        }
    }
    let mut leaf = imports.leaf;
    leaf.status = reasons.status();
    leaf.pe = Some(PeInfo {
        machine: match headers.machine {
            0x8664 => Machine::X64,
            0x014c => Machine::X86,
            0xaa64 => Machine::Arm64,
            _ => Machine::Other,
        },
        kind: if headers.characteristics & IMAGE_FILE_DLL != 0 {
            PeKind::Dll
        } else {
            PeKind::Exe
        },
        imported_dlls: imports.dlls,
        imported_functions: imports.functions,
    });
    leaf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dll_rows_match_the_base_name_only() {
        assert_eq!(dll_row(b"ws2_32.dll"), Some(Capability::Network));
        assert_eq!(dll_row(b"ws2_32"), Some(Capability::Network));
        assert_eq!(dll_row(b"ws2_32.dll..."), Some(Capability::Network));
        assert_eq!(dll_row(b"ws2_32."), Some(Capability::Network));
        assert_eq!(
            dll_row(b"c:\\windows/system32\\wininet.dll"),
            Some(Capability::Network)
        );
        assert_eq!(dll_row(b"vaultcli.dll"), Some(Capability::CredentialStore));
        assert_eq!(dll_row(b"ws2_32.dll.dll"), None);
        assert_eq!(dll_row(b"xws2_32.dll"), None);
        assert_eq!(dll_row(b"ws2_32x.dll"), None);
        assert_eq!(dll_row(b"ws2_32.exe"), None);
        assert_eq!(dll_row(b"kernel32.dll"), None);
        assert_eq!(dll_row(b""), None);
    }

    #[test]
    fn entropy_is_zero_for_one_value_and_eight_for_a_ramp() {
        assert_eq!(entropy_bits(&[7u8; 4096]), 0.0);
        let ramp: Vec<u8> = (0..4096u32).map(|i| i as u8).collect();
        assert!((entropy_bits(&ramp) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn every_table_entry_is_shorter_than_the_name_cut_and_listed_once() {
        let limit = Limits::default().max_name_bytes;
        let mut names: Vec<&str> = PE_FUNCTIONS.iter().map(|(name, _)| *name).collect();
        names.extend(PE_RUNTIME_LOADERS);
        assert!(names.iter().all(|name| name.len() < limit));
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
