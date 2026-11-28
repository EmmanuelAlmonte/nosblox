//! Mach-O import analysis and its mapping tables (verification-and-tips.md
//! 2.1.2, row TV7).
//!
//! Reads a thin Mach-O file (32-bit or 64-bit, either byte order) or every
//! slice of a fat one: the library load commands, and the imported symbol
//! names from three places. dyld binds from the last two, and a file can leave
//! an import out of the first (`MH_NLIST_OUTOFSYNC_WITH_DYLDINFO`), so all
//! three are read: the symbol table (`LC_SYMTAB`), the chained fixups
//! (`LC_DYLD_CHAINED_FIXUPS`) and the bind streams (`LC_DYLD_INFO`). Nothing
//! else is read: no export trie, no relocation, no Objective-C metadata and no
//! code.
//!
//! The layouts and constants are those of `mach-o/loader.h`, `nlist.h`,
//! `fat.h` and `fixup-chains.h` in the macOS SDK of Xcode on Emma's Mac
//! (macOS 26.7.2), read on 2026-11-19; no copy is kept here. All offset and
//! size maths is checked u64 arithmetic and every read goes through `slice`: a
//! wrap or a range outside the file ends that walk and keeps what was read
//! before. A slice of a fat file is parsed from its own bytes, so no read
//! leaves it.
use crate::inspect::{
    Capability, Leaf, Limits, Machine, MachoInfo, MachoKind, MachoSlice, Note, Reason, Reasons,
    Status, be16, be32, be64, escape, le16, le32, le64, slice,
};
use crate::inspect_pe::{HIGH_ENTROPY_BITS, entropy_bits};
use std::collections::BTreeSet;

/// Linking one of these libraries, by any of the five load commands. Matched
/// against the stem of the install name: the part after the last `/`, cut at
/// its first `.`, then lower-cased (the default macOS file system ignores
/// case). `/System/Library/Frameworks/CFNetwork.framework/Versions/A/CFNetwork`
/// and `/usr/lib/libcurl.4.dylib` give `cfnetwork` and `libcurl`.
///
/// Every Mach-O links libSystem, so it is not a row: its functions are
/// decided one by one in [`MACHO_SYMBOLS`].
pub const MACHO_LIBRARIES: &[(&str, Capability)] = &[
    ("cfnetwork", Capability::Network),
    ("network", Capability::Network),
    ("libnetwork", Capability::Network),
    ("libcurl", Capability::Network),
    ("libresolv", Capability::Network),
];

/// Imported symbol names, written without the one leading underscore every C
/// symbol carries in a Mach-O file, and matched exactly and case-sensitively
/// under any library. A symbol without that underscore matches no row. When
/// the whole name matches nothing, the part before its first `$` is tried
/// once: `$` starts the variant suffix of a libSystem function
/// (`_connect$UNIX2003`, `_accept$NOCANCEL`).
///
/// The counterparts of the PE rows:
/// - `network`: BSD sockets and name lookup in libSystem, DNS service
///   discovery, CoreFoundation sockets, and the Foundation URL loading classes.
/// - `process-start`: `posix_spawn`, the `exec` family, `fork`, `system`,
///   `popen`, `NSTask` and Launch Services.
/// - `process-injection`: the Mach calls that reach another task's memory or
///   threads. `ptrace` is not a row: on macOS it cannot read or write memory.
/// - `keychain-read`: the keychain read calls of Security.framework.
///   Linking Security.framework alone is not a row (it also holds TLS and
///   random numbers).
/// - `service-control`, `registry-write`: no counterpart. Their fixed texts
///   name Windows services and the Windows registry.
/// - `dynamic-code`, `native-library`: no counterpart, as for PE. Loading code
///   at run time gives the note of [`MACHO_RUNTIME_LOADERS`].
pub const MACHO_SYMBOLS: &[(&str, Capability)] = &[
    ("socket", Capability::Network),
    ("connect", Capability::Network),
    ("connectx", Capability::Network),
    ("bind", Capability::Network),
    ("listen", Capability::Network),
    ("accept", Capability::Network),
    ("send", Capability::Network),
    ("sendto", Capability::Network),
    ("sendmsg", Capability::Network),
    ("recv", Capability::Network),
    ("recvfrom", Capability::Network),
    ("recvmsg", Capability::Network),
    ("getaddrinfo", Capability::Network),
    ("getnameinfo", Capability::Network),
    ("gethostbyname", Capability::Network),
    ("gethostbyname2", Capability::Network),
    ("gethostbyaddr", Capability::Network),
    ("DNSServiceBrowse", Capability::Network),
    ("DNSServiceGetAddrInfo", Capability::Network),
    ("DNSServiceQueryRecord", Capability::Network),
    ("DNSServiceRegister", Capability::Network),
    ("DNSServiceResolve", Capability::Network),
    ("CFSocketCreate", Capability::Network),
    (
        "CFSocketCreateConnectedToSocketSignature",
        Capability::Network,
    ),
    ("CFSocketCreateWithSocketSignature", Capability::Network),
    ("CFStreamCreatePairWithSocketToHost", Capability::Network),
    ("OBJC_CLASS_$_NSURLConnection", Capability::Network),
    ("OBJC_CLASS_$_NSURLSession", Capability::Network),
    ("posix_spawn", Capability::ProcessStart),
    ("posix_spawnp", Capability::ProcessStart),
    ("execl", Capability::ProcessStart),
    ("execle", Capability::ProcessStart),
    ("execlp", Capability::ProcessStart),
    ("execv", Capability::ProcessStart),
    ("execve", Capability::ProcessStart),
    ("execvp", Capability::ProcessStart),
    ("execvP", Capability::ProcessStart),
    ("fork", Capability::ProcessStart),
    ("vfork", Capability::ProcessStart),
    ("forkpty", Capability::ProcessStart),
    ("system", Capability::ProcessStart),
    ("popen", Capability::ProcessStart),
    ("OBJC_CLASS_$_NSTask", Capability::ProcessStart),
    ("LSOpenCFURLRef", Capability::ProcessStart),
    ("LSOpenFromURLSpec", Capability::ProcessStart),
    ("task_for_pid", Capability::ProcessInjection),
    ("mach_vm_read", Capability::ProcessInjection),
    ("mach_vm_read_overwrite", Capability::ProcessInjection),
    ("mach_vm_write", Capability::ProcessInjection),
    ("vm_read", Capability::ProcessInjection),
    ("vm_read_overwrite", Capability::ProcessInjection),
    ("vm_write", Capability::ProcessInjection),
    ("thread_create_running", Capability::ProcessInjection),
    ("thread_set_state", Capability::ProcessInjection),
    ("SecItemCopyMatching", Capability::KeychainRead),
    ("SecKeychainFindGenericPassword", Capability::KeychainRead),
    ("SecKeychainFindInternetPassword", Capability::KeychainRead),
    (
        "SecKeychainItemCopyAttributesAndData",
        Capability::KeychainRead,
    ),
    ("SecKeychainItemCopyContent", Capability::KeychainRead),
    ("SecKeychainSearchCopyNext", Capability::KeychainRead),
];

/// Importing one of these gives the note `loads-libraries-at-runtime`: the
/// import list is then not the whole picture. Matched like [`MACHO_SYMBOLS`].
pub const MACHO_RUNTIME_LOADERS: &[&str] = &[
    "dlopen",
    "dlsym",
    "NSAddImage",
    "NSCreateObjectFileImageFromFile",
    "NSCreateObjectFileImageFromMemory",
    "NSLinkModule",
    "NSLookupAndBindSymbol",
    "NSLookupSymbolInImage",
    "CFBundleGetFunctionPointerForName",
    "CFBundleLoadExecutable",
    "CFBundleLoadExecutableAndReturnError",
];

/// Importing one of these gives the note `uses-reflection`: an Objective-C
/// class looked up by name at run time leaves no `_OBJC_CLASS_$_` symbol, so
/// the class rows of [`MACHO_SYMBOLS`] cannot see it. Matched like
/// [`MACHO_SYMBOLS`].
pub const MACHO_REFLECTION: &[&str] = &[
    "objc_getClass",
    "objc_getRequiredClass",
    "objc_lookUpClass",
    "NSClassFromString",
];

const MH_EXECUTE: u32 = 0x2;
const MH_DYLIB: u32 = 0x6;
const MH_BUNDLE: u32 = 0x8;
const MH_TWOLEVEL: u32 = 0x80;
const CPU_TYPE_X86: u32 = 7;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const LC_REQ_DYLD: u32 = 0x8000_0000;
const LC_SEGMENT: u32 = 0x1;
const LC_SYMTAB: u32 = 0x2;
const LC_LOAD_DYLIB: u32 = 0xc;
const LC_LOAD_WEAK_DYLIB: u32 = 0x18 | LC_REQ_DYLD;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_REEXPORT_DYLIB: u32 = 0x1f | LC_REQ_DYLD;
const LC_LAZY_LOAD_DYLIB: u32 = 0x20;
const LC_DYLD_INFO: u32 = 0x22;
const LC_DYLD_INFO_ONLY: u32 = 0x22 | LC_REQ_DYLD;
const LC_LOAD_UPWARD_DYLIB: u32 = 0x23 | LC_REQ_DYLD;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x34 | LC_REQ_DYLD;
const VM_PROT_EXECUTE: u32 = 0x4;
const S_ATTR_PURE_INSTRUCTIONS: u32 = 0x8000_0000;
const S_ATTR_SOME_INSTRUCTIONS: u32 = 0x0000_0400;
const N_STAB: u8 = 0xe0;
const N_TYPE: u8 = 0x0e;
const N_EXT: u8 = 0x01;
const N_UNDF: u8 = 0x0;
const N_PBUD: u8 = 0xc;
/// The largest library ordinal of a symbol-table entry (`MAX_LIBRARY_ORDINAL`).
const MAX_LIBRARY_ORDINAL: u64 = 0xfd;
/// Maximum slices read from a fat file. Larger architecture counts that are
/// not class files are recognised but never walked.
const MAX_FAT_SLICES: u32 = 44;

/// `(big-endian, 64-bit)` for the four thin magics, from the start of the bytes.
fn thin_magic(bytes: &[u8]) -> Option<(bool, bool)> {
    match bytes.get(..4)? {
        [0xfe, 0xed, 0xfa, 0xce] => Some((true, false)),
        [0xfe, 0xed, 0xfa, 0xcf] => Some((true, true)),
        [0xce, 0xfa, 0xed, 0xfe] => Some((false, false)),
        [0xcf, 0xfa, 0xed, 0xfe] => Some((false, true)),
        _ => None,
    }
}

/// The bytes of one thin file or one slice, with its byte order and width.
#[derive(Clone, Copy)]
struct Image<'a> {
    bytes: &'a [u8],
    big: bool,
    wide: bool,
}

impl<'a> Image<'a> {
    fn at(&self, at: u64, len: u64) -> Option<&'a [u8]> {
        slice(self.bytes, at, len)
    }

    fn u16(&self, at: u64) -> Option<u16> {
        if self.big {
            be16(self.bytes, at)
        } else {
            le16(self.bytes, at)
        }
    }

    fn u32(&self, at: u64) -> Option<u32> {
        if self.big {
            be32(self.bytes, at)
        } else {
            le32(self.bytes, at)
        }
    }

    fn u64(&self, at: u64) -> Option<u64> {
        if self.big {
            be64(self.bytes, at)
        } else {
            le64(self.bytes, at)
        }
    }

    /// Field `index` of a run of 32-bit fields that starts at `at`.
    fn field(&self, at: u64, index: u64) -> Option<u64> {
        self.u32(at.checked_add(index.checked_mul(4)?)?)
            .map(u64::from)
    }
}

struct Header {
    cpu: u32,
    file_type: u32,
    commands: u32,
    commands_size: u64,
    flags: u32,
}

/// `mach_header` (28 bytes) or `mach_header_64` (32 bytes). `None` when the
/// file is shorter than its header.
fn header(image: Image<'_>, size: u64) -> Option<Header> {
    image.at(0, size)?;
    Some(Header {
        cpu: image.u32(4)?,
        file_type: image.u32(12)?,
        commands: image.u32(16)?,
        commands_size: u64::from(image.u32(20)?),
        flags: image.u32(24)?,
    })
}

/// The load commands, one after another from the end of the header: at most
/// `left` of them, each with at least its two header fields and all of it
/// before `end`. `broken` is set when a command does not fit.
struct Commands<'a> {
    image: Image<'a>,
    at: u64,
    end: u64,
    left: u32,
    broken: bool,
}

impl Commands<'_> {
    fn read(&self) -> Option<(u32, u64, u64)> {
        if self.at.checked_add(8)? > self.end {
            return None;
        }
        let command = self.image.u32(self.at)?;
        let size = self.image.field(self.at, 1)?;
        let next = self.at.checked_add(size)?;
        (size >= 8 && next <= self.end).then_some((command, self.at, size))
    }
}

impl Iterator for Commands<'_> {
    /// The command value, its file offset and its `cmdsize`.
    type Item = (u32, u64, u64);

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 || self.broken {
            return None;
        }
        let Some(found) = self.read() else {
            self.broken = true;
            return None;
        };
        self.left -= 1;
        self.at += found.2;
        Some(found)
    }
}

/// What one slice has given so far.
struct Slice<'a> {
    image: Image<'a>,
    flags: u32,
    /// The escaped install name of each library load command, in command
    /// order: ordinal `n` is entry `n - 1`. `None` for a name that could not
    /// be read.
    libraries: Vec<Option<String>>,
    linked: u64,
    /// Imported symbol names, raw and cut to the name bound.
    imports: BTreeSet<Vec<u8>>,
}

/// What the rows say about one symbol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rows {
    capability: Option<Capability>,
    loader: bool,
    reflection: bool,
}

fn rows(name: &[u8]) -> Rows {
    let listed = |list: &[&str]| list.iter().any(|row| row.as_bytes() == name);
    Rows {
        capability: MACHO_SYMBOLS
            .iter()
            .find(|(row, _)| row.as_bytes() == name)
            .map(|&(_, capability)| capability),
        loader: listed(MACHO_RUNTIME_LOADERS),
        reflection: listed(MACHO_REFLECTION),
    }
}

/// The rows of a symbol as the file records it, leading underscore included.
fn symbol_rows(symbol: &[u8]) -> Rows {
    let Some(name) = symbol.strip_prefix(b"_") else {
        return Rows::default();
    };
    let exact = rows(name);
    if exact != Rows::default() {
        return exact;
    }
    match name.iter().position(|&byte| byte == b'$') {
        Some(at) => rows(&name[..at]),
        None => exact,
    }
}

/// The capability of a library row, matched on the stem of the install name.
fn library_row(name: &[u8]) -> Option<Capability> {
    let base = name.rsplit(|&byte| byte == b'/').next().unwrap_or(name);
    let stem = base.split(|&byte| byte == b'.').next().unwrap_or(base);
    let stem = stem.to_ascii_lowercase();
    MACHO_LIBRARIES
        .iter()
        .find(|(row, _)| row.as_bytes() == stem)
        .map(|&(_, capability)| capability)
}

/// One ULEB128 or SLEB128 value of a bind stream: at most 10 bytes. Bits past
/// the 64th are dropped; the only value used is a library ordinal.
fn leb(stream: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for index in 0..10 {
        let byte = *stream.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// One analysis: the counts and budgets that every slice of the file shares.
struct Run<'a> {
    limits: &'a Limits,
    /// Library load commands read.
    libraries: u64,
    /// Undefined symbol-table entries read.
    table_imports: u64,
    /// Imports read from chained fixups and bind streams.
    bind_imports: u64,
    /// Bytes of symbol tables, import tables and bind streams left to walk.
    /// It starts at the file size, so slices that overlap in a hostile fat
    /// file cannot make the walks cost more than one pass over the file.
    scan_budget: u64,
    /// Load-command bytes left across both passes and every slice.
    command_budget: u64,
    #[cfg(test)]
    command_bytes: u64,
    #[cfg(test)]
    table_bytes: u64,
    #[cfg(test)]
    entropy_bytes: u64,
    /// The same for the entropy pass.
    entropy_budget: u64,
    reasons: Reasons,
    /// False once the slice being read has recorded a reason.
    clean: bool,
    leaf: Leaf,
}

impl<'a> Run<'a> {
    fn new(size: u64, limits: &'a Limits) -> Self {
        Self {
            limits,
            libraries: 0,
            table_imports: 0,
            bind_imports: 0,
            scan_budget: size,
            command_budget: size.saturating_mul(2),
            entropy_budget: size,
            #[cfg(test)]
            command_bytes: 0,
            #[cfg(test)]
            table_bytes: 0,
            #[cfg(test)]
            entropy_bytes: 0,
            reasons: Reasons::default(),
            clean: true,
            leaf: Leaf::new(Status::Full),
        }
    }

    fn command(&mut self, size: u64) -> bool {
        if size > self.command_budget {
            self.stop(Reason::Bounds);
            return false;
        }
        self.command_budget -= size;
        true
    }

    fn stop(&mut self, reason: Reason) {
        self.reasons.add(reason);
        self.clean = false;
    }

    /// A NUL-terminated name in a string table. `None` when the offset is
    /// outside the table or no terminator is found within the scan bound.
    fn table_name<'b>(&self, strings: &'b [u8], offset: u64) -> Option<&'b [u8]> {
        let rest = strings.get(usize::try_from(offset).ok()?..)?;
        let window = rest.get(..self.limits.max_name_scan_bytes).unwrap_or(rest);
        let length = window.iter().position(|&byte| byte == 0)?;
        window.get(..length)
    }

    /// Take `wanted` records of `record` bytes each from the scan budget;
    /// fewer when it runs out.
    fn charge(&mut self, wanted: u64, record: u64) -> u64 {
        let allowed = self.scan_budget / record;
        let taken = wanted.min(allowed);
        if taken < wanted {
            self.stop(Reason::Bounds);
        }
        self.scan_budget -= taken * record;
        #[cfg(test)]
        {
            self.table_bytes += taken * record;
        }
        taken
    }

    /// One imported symbol, with the 1-based ordinal of the library it is
    /// bound to when the file names one.
    fn import(&mut self, state: &mut Slice<'_>, raw: &[u8], ordinal: Option<u64>) {
        let name = raw.get(..self.limits.max_name_bytes).unwrap_or(raw);
        if name.is_empty() {
            return;
        }
        if !state.imports.contains(name) {
            state.imports.insert(name.to_vec());
        }
        let found = symbol_rows(name);
        if found.loader {
            self.leaf.notes.insert(Note::LoadsLibrariesAtRuntime);
        }
        if found.reflection {
            self.leaf.notes.insert(Note::UsesReflection);
        }
        if let Some(capability) = found.capability {
            let library = ordinal
                .and_then(|ordinal| usize::try_from(ordinal.checked_sub(1)?).ok())
                .and_then(|index| state.libraries.get(index)?.as_deref());
            let entry = match library {
                Some(library) => format!("{library}!{}", escape(name)),
                None => escape(name),
            };
            self.leaf.add(capability, entry);
        }
    }

    /// `dylib_command`: the name is a NUL-terminated string inside the
    /// command, at an offset from the command's start.
    fn library(&mut self, state: &mut Slice<'_>, at: u64, size: u64) {
        if self.libraries >= self.limits.max_imported_dlls as u64 {
            self.stop(Reason::Bounds);
            return;
        }
        self.libraries += 1;
        state.linked += 1;
        let image = state.image;
        // The fixed fields take 24 bytes; the name offset is the third.
        let offset = image
            .field(at, 2)
            .filter(|&offset| size >= 24 && offset >= 24 && offset < size);
        let name = offset
            .and_then(|offset| {
                image.at(
                    at.checked_add(offset)?,
                    (size - offset).min(self.limits.max_name_scan_bytes as u64),
                )
            })
            .and_then(|text| text.get(..text.iter().position(|&byte| byte == 0)?));
        let Some(name) = name else {
            // The command still takes its ordinal.
            state.libraries.push(None);
            self.stop(Reason::Malformed);
            return;
        };
        let shown = escape(name.get(..self.limits.max_name_bytes).unwrap_or(name));
        // The row is matched on the whole name, so a long folder cannot push
        // the stem past the cut.
        if let Some(capability) = library_row(name) {
            self.leaf.add(capability, shown.clone());
        }
        state.libraries.push(Some(shown));
    }

    /// `segment_command` or `segment_command_64`, followed by its section
    /// headers: the entropy of the code of a segment that is mapped
    /// executable. A `__TEXT` segment also holds constants and strings, so
    /// only the sections marked as instructions are measured. A segment with
    /// no such section is measured whole.
    fn segment(&mut self, image: Image<'_>, at: u64, size: u64, wide: bool) {
        // The bytes of the command's fixed fields and of one section header.
        let (fixed, record): (u64, u64) = if wide { (72, 80) } else { (56, 68) };
        // `fileoff`, `filesize`, `initprot` and `nsects`.
        let fields = if size < fixed {
            None
        } else if wide {
            at.checked_add(40).and_then(|range| {
                Some((
                    image.u64(range)?,
                    image.u64(range.checked_add(8)?)?,
                    image.field(at, 15)?,
                    image.field(at, 16)?,
                ))
            })
        } else {
            image
                .field(at, 8)
                .zip(image.field(at, 9))
                .zip(image.field(at, 11).zip(image.field(at, 12)))
                .map(|((offset, length), (protection, sections))| {
                    (offset, length, protection, sections)
                })
        };
        let Some((offset, length, protection, sections)) = fields else {
            self.stop(Reason::Malformed);
            return;
        };
        if protection & u64::from(VM_PROT_EXECUTE) == 0 {
            return;
        }
        let mut code = false;
        for index in 0..sections {
            // A header is read only when all of it is inside the command.
            let header = index
                .checked_mul(record)
                .and_then(|skip| fixed.checked_add(skip))
                .filter(|start| start.checked_add(record).is_some_and(|end| end <= size))
                .and_then(|start| at.checked_add(start));
            // `size`, `offset` and `flags` of `section_64` or `section`.
            let fields = header.and_then(|header| {
                if wide {
                    Some((
                        image.u64(header.checked_add(40)?)?,
                        image.field(header, 12)?,
                        image.field(header, 16)?,
                    ))
                } else {
                    Some((
                        image.field(header, 9)?,
                        image.field(header, 10)?,
                        image.field(header, 14)?,
                    ))
                }
            });
            let Some((length, offset, flags)) = fields else {
                self.stop(Reason::Malformed);
                break;
            };
            if flags & u64::from(S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS) != 0 {
                code = true;
                self.measure(image, offset, length);
            }
        }
        if !code {
            self.measure(image, offset, length);
        }
    }

    /// The entropy of one range of file bytes, cut to the file. Each byte of
    /// the file is measured at most once in total.
    fn measure(&mut self, image: Image<'_>, offset: u64, length: u64) {
        let end = image.bytes.len() as u64;
        let start = offset.min(end);
        let length = offset.saturating_add(length).min(end) - start;
        if length < self.limits.entropy_min_bytes {
            return;
        }
        if length > self.entropy_budget {
            self.stop(Reason::Bounds);
            return;
        }
        self.entropy_budget -= length;
        #[cfg(test)]
        {
            self.entropy_bytes += length;
        }
        if let Some(data) = image.at(start, length)
            && entropy_bits(data) >= HIGH_ENTROPY_BITS
        {
            self.leaf.notes.insert(Note::HighEntropySection);
        }
    }

    /// `symtab_command`: every entry of the symbol table is read, and each
    /// undefined external one is an import. The ranges of `LC_DYSYMTAB` are
    /// not used: an entry outside them is still seen.
    fn symbol_table(&mut self, state: &mut Slice<'_>, at: u64, size: u64) {
        let image = state.image;
        let fields = if size >= 24 {
            image
                .field(at, 2)
                .zip(image.field(at, 3))
                .zip(image.field(at, 4).zip(image.field(at, 5)))
        } else {
            None
        };
        let Some(((table, declared), (strings_at, strings_size))) = fields else {
            self.stop(Reason::Malformed);
            return;
        };
        let end = image.bytes.len() as u64;
        // The part of the string table that is inside the file.
        let inside = strings_size.min(end.saturating_sub(strings_at));
        if inside < strings_size {
            self.stop(Reason::Malformed);
        }
        let strings = image.at(strings_at, inside).unwrap_or(&[]);
        let record: u64 = if image.wide { 16 } else { 12 };
        let fit = end.saturating_sub(table) / record;
        if declared > fit {
            self.stop(Reason::Malformed);
        }
        let count = self.charge(declared.min(fit), record);
        for index in 0..count {
            // Inside the file by the `fit` rule above.
            let entry = table + index * record;
            let Some(((name, kind), description)) = image
                .field(entry, 0)
                .zip(
                    image
                        .at(entry + 4, 1)
                        .and_then(|byte| byte.first().copied()),
                )
                .zip(image.u16(entry + 6))
            else {
                self.stop(Reason::Malformed);
                return;
            };
            let undefined = matches!(kind & N_TYPE, N_UNDF | N_PBUD);
            if kind & N_STAB != 0 || kind & N_EXT == 0 || !undefined {
                continue;
            }
            if self.table_imports >= self.limits.max_imported_functions as u64 {
                self.stop(Reason::Bounds);
                return;
            }
            self.table_imports += 1;
            let Some(name) = self.table_name(strings, name) else {
                self.stop(Reason::Malformed);
                continue;
            };
            // The library ordinal is the high byte of `n_desc`, in a
            // two-level namespace image only.
            let ordinal = u64::from(description >> 8);
            let bound = state.flags & MH_TWOLEVEL != 0 && ordinal <= MAX_LIBRARY_ORDINAL;
            self.import(state, name, bound.then_some(ordinal));
        }
    }

    /// `dyld_info_command`: the bind, weak bind and lazy bind streams.
    fn bind_streams(&mut self, state: &mut Slice<'_>, at: u64, size: u64) {
        if size < 48 {
            self.stop(Reason::Malformed);
            return;
        }
        // `bind_off`, `weak_bind_off` and `lazy_bind_off`, each followed by
        // its size.
        for field in [4, 6, 8] {
            let Some((offset, length)) = state
                .image
                .field(at, field)
                .zip(state.image.field(at, field + 1))
            else {
                self.stop(Reason::Malformed);
                return;
            };
            if length != 0 {
                self.bind_stream(state, offset, length);
            }
        }
    }

    /// One stream of bind opcodes. A symbol is an import when an opcode that
    /// binds follows its name. `BIND_OPCODE_DONE` does not end the walk: it
    /// separates the entries of a lazy stream and pads the others.
    fn bind_stream(&mut self, state: &mut Slice<'_>, offset: u64, length: u64) {
        let image = state.image;
        let fit = (image.bytes.len() as u64).saturating_sub(offset);
        if length > fit {
            self.stop(Reason::Malformed);
        }
        let length = self.charge(length.min(fit), 1);
        let Some(stream) = image.at(offset, length) else {
            self.stop(Reason::Malformed);
            return;
        };
        let mut at = 0usize;
        let mut ordinal: Option<u64> = None;
        let mut symbol: Option<&[u8]> = None;
        // The current symbol and library have not been recorded yet.
        let mut pending = false;
        while let Some(&byte) = stream.get(at) {
            at += 1;
            let immediate = byte & 0x0f;
            let opcode = byte & 0xf0;
            // The ULEB128 or SLEB128 operands to step over.
            let operands = match opcode {
                // Done, set type, do bind, do bind and add a scaled address.
                0x00 | 0x50 | 0x90 | 0xb0 => 0,
                0x10 => {
                    ordinal = Some(u64::from(immediate));
                    pending = true;
                    0
                }
                0x20 => {
                    let Some(value) = leb(stream, &mut at) else {
                        self.stop(Reason::Malformed);
                        return;
                    };
                    ordinal = Some(value);
                    pending = true;
                    0
                }
                // Self, main executable, flat lookup or weak lookup.
                0x30 => {
                    ordinal = None;
                    pending = true;
                    0
                }
                0x40 => {
                    let name = self.table_name(stream, at as u64);
                    let Some(name) = name else {
                        self.stop(Reason::Malformed);
                        return;
                    };
                    at += name.len() + 1;
                    symbol = Some(name);
                    pending = true;
                    0
                }
                // Set addend, set segment and offset, add address, do bind
                // and add an address.
                0x60 | 0x70 | 0x80 | 0xa0 => 1,
                // Do bind several times, skipping.
                0xc0 => 2,
                // Threaded: set the ordinal table size, or apply.
                0xd0 if immediate == 0 => 1,
                0xd0 if immediate == 1 => 0,
                _ => {
                    self.stop(Reason::Malformed);
                    return;
                }
            };
            for _ in 0..operands {
                if leb(stream, &mut at).is_none() {
                    self.stop(Reason::Malformed);
                    return;
                }
            }
            if matches!(opcode, 0x90 | 0xa0 | 0xb0 | 0xc0)
                && pending
                && let Some(name) = symbol
            {
                if self.bind_imports >= self.limits.max_imported_functions as u64 {
                    self.stop(Reason::Bounds);
                    return;
                }
                self.bind_imports += 1;
                self.import(state, name, ordinal);
                pending = false;
            }
        }
    }

    /// `linkedit_data_command` of the chained fixups: the imports table and
    /// its symbol strings. The fixup chains themselves are not followed.
    fn chained_fixups(&mut self, state: &mut Slice<'_>, at: u64, size: u64) {
        let image = state.image;
        let data = if size >= 16 {
            image
                .field(at, 2)
                .zip(image.field(at, 3))
                .and_then(|(offset, length)| image.at(offset, length))
        } else {
            None
        };
        let Some(data) = data else {
            self.stop(Reason::Malformed);
            return;
        };
        // An import is a C bit field, written here as a little-endian file
        // holds it. No big-endian file with chained fixups is known.
        if image.big {
            self.stop(Reason::FormatNotAnalysed);
            return;
        }
        let table = Image {
            bytes: data,
            big: false,
            wide: image.wide,
        };
        // `dyld_chained_fixups_header`: version, starts, imports, symbols,
        // import count, import format, symbol format.
        let header = table
            .field(0, 0)
            .zip(table.field(0, 2).zip(table.field(0, 3)))
            .zip(
                table
                    .field(0, 4)
                    .zip(table.field(0, 5).zip(table.field(0, 6))),
            );
        let Some(((version, (imports, symbols)), (declared, (format, compression)))) = header
        else {
            self.stop(Reason::Malformed);
            return;
        };
        // Import, import with addend, import with 64-bit addend.
        let record: u64 = match format {
            1 => 4,
            2 => 8,
            3 => 16,
            _ => 0,
        };
        // Another version, an unknown import format or compressed symbol
        // strings: the names cannot be read.
        if version != 0 || compression != 0 || record == 0 {
            self.stop(Reason::FormatNotAnalysed);
            return;
        }
        let strings = usize::try_from(symbols)
            .ok()
            .and_then(|start| data.get(start..))
            .unwrap_or(&[]);
        let fit = (data.len() as u64).saturating_sub(imports) / record;
        if declared > fit {
            self.stop(Reason::Malformed);
        }
        let count = self.charge(declared.min(fit), record);
        for index in 0..count {
            // Inside the table by the `fit` rule above.
            let entry = imports + index * record;
            // The library ordinal is the low 8 bits and the name offset the
            // high 23 bits of a 32-bit import; the low 16 and the high 32 of
            // a 64-bit one. Ordinals above the last value are special.
            let fields = if record == 16 {
                table
                    .u64(entry)
                    .map(|raw| (raw & 0xffff, raw >> 32, 0xfff0))
            } else {
                table
                    .u32(entry)
                    .map(|raw| (u64::from(raw & 0xff), u64::from(raw >> 9), 0xf0))
            };
            let Some((ordinal, name, last)) = fields else {
                self.stop(Reason::Malformed);
                return;
            };
            if self.bind_imports >= self.limits.max_imported_functions as u64 {
                self.stop(Reason::Bounds);
                return;
            }
            self.bind_imports += 1;
            let Some(name) = self.table_name(strings, name) else {
                self.stop(Reason::Malformed);
                continue;
            };
            self.import(state, name, (ordinal <= last).then_some(ordinal));
        }
    }

    /// One thin file or one slice. `None`, with the reason recorded, when its
    /// header cannot be read or its file type is not analysed.
    fn thin(&mut self, bytes: &[u8]) -> Option<MachoSlice> {
        let (big, wide) = thin_magic(bytes)?;
        let image = Image { bytes, big, wide };
        let header_size: u64 = if wide { 32 } else { 28 };
        let Some(header) = header(image, header_size) else {
            self.reasons.add(Reason::Malformed);
            return None;
        };
        // Programs, libraries and bundles are what dyld loads. An object
        // file, a core file, a debug companion and the rest are recognised
        // and not analysed.
        let kind = match header.file_type {
            MH_EXECUTE => MachoKind::Exe,
            MH_DYLIB => MachoKind::Dylib,
            MH_BUNDLE => MachoKind::Bundle,
            _ => {
                self.reasons.add(Reason::FormatNotAnalysed);
                return None;
            }
        };
        self.clean = true;
        let mut end = header_size + header.commands_size;
        if end > bytes.len() as u64 {
            end = bytes.len() as u64;
            self.stop(Reason::Malformed);
        }
        let commands = || Commands {
            image,
            at: header_size,
            end,
            left: header.commands,
            broken: false,
        };
        let mut state = Slice {
            image,
            flags: header.flags,
            libraries: Vec::new(),
            linked: 0,
            imports: BTreeSet::new(),
        };
        // First the libraries, so that every ordinal has its name; then the
        // symbols. The commands are walked twice and never stored.
        let mut walk = commands();
        for (command, at, size) in walk.by_ref() {
            if !self.command(size) {
                break;
            }
            #[cfg(test)]
            {
                self.command_bytes += size;
            }
            match command {
                LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LOAD_UPWARD_DYLIB => {
                    self.library(&mut state, at, size)
                }
                LC_LAZY_LOAD_DYLIB => {
                    self.leaf.notes.insert(Note::DelayImports);
                    self.library(&mut state, at, size);
                }
                LC_CODE_SIGNATURE => {
                    self.leaf.notes.insert(Note::SignatureBlockPresent);
                }
                LC_SEGMENT => self.segment(image, at, size, false),
                LC_SEGMENT_64 => self.segment(image, at, size, true),
                _ => {}
            }
        }
        if walk.broken {
            self.stop(Reason::Malformed);
        }
        for (command, at, size) in commands() {
            if !self.command(size) {
                break;
            }
            #[cfg(test)]
            {
                self.command_bytes += size;
            }
            match command {
                LC_SYMTAB => self.symbol_table(&mut state, at, size),
                LC_DYLD_INFO | LC_DYLD_INFO_ONLY => self.bind_streams(&mut state, at, size),
                LC_DYLD_CHAINED_FIXUPS => self.chained_fixups(&mut state, at, size),
                _ => {}
            }
        }
        if self.clean && state.imports.is_empty() {
            self.leaf.notes.insert(Note::NoImports);
        }
        Some(MachoSlice {
            machine: match header.cpu {
                CPU_TYPE_X86_64 => Machine::X64,
                CPU_TYPE_X86 => Machine::X86,
                CPU_TYPE_ARM64 => Machine::Arm64,
                _ => Machine::Other,
            },
            kind,
            linked_libraries: state.linked,
            imported_symbols: state.imports.len() as u64,
        })
    }

    /// `fat_header` and its `fat_arch` entries (20 bytes each, big-endian):
    /// every slice is read as a thin file.
    fn fat(&mut self, bytes: &[u8], slices: &mut Vec<MachoSlice>) {
        let declared = be32(bytes, 4).unwrap_or(0);
        if declared == 0 {
            self.reasons.add(Reason::Malformed);
            return;
        }
        if declared > MAX_FAT_SLICES {
            self.reasons.add(Reason::Bounds);
            return;
        }
        for index in 0..u64::from(declared.min(MAX_FAT_SLICES)) {
            // `offset` and `size` are fields 2 and 3 of the entry.
            let entry = 8 + 20 * index;
            let Some((offset, size)) = be32(bytes, entry + 8).zip(be32(bytes, entry + 12)) else {
                // The table ends early: no later entry can be read either.
                self.reasons.add(Reason::Malformed);
                return;
            };
            let Some(data) = slice(bytes, u64::from(offset), u64::from(size)) else {
                self.reasons.add(Reason::Malformed);
                continue;
            };
            if thin_magic(data).is_some() {
                slices.extend(self.thin(data));
            } else if data.starts_with(b"!<arch>\n") {
                // A static library: an archive of object files.
                self.reasons.add(Reason::FormatNotAnalysed);
            } else {
                self.reasons.add(Reason::Malformed);
            }
        }
    }
}

/// Analyse a file already recognised as Mach-O by format detection: one of
/// the four thin magics, `CAFEBABE` that is not a class, or `CAFEBABF`.
pub(crate) fn analyse(bytes: &[u8], limits: &Limits) -> Leaf {
    if bytes.starts_with(&[0xca, 0xfe, 0xba, 0xbf]) {
        return Leaf::new(Status::None(Reason::FormatNotAnalysed));
    }
    let mut run = Run::new(bytes.len() as u64, limits);
    let fat = thin_magic(bytes).is_none();
    let mut slices = Vec::new();
    if fat {
        run.fat(bytes, &mut slices);
    } else {
        slices.extend(run.thin(bytes));
    }
    let mut leaf = run.leaf;
    if slices.is_empty() {
        // No header could be read, or no slice has a file type that is
        // analysed: the report lists nothing.
        leaf.status = Status::None(run.reasons.first().unwrap_or(Reason::Malformed));
    } else {
        leaf.status = run.reasons.status();
        leaf.macho = Some(MachoInfo { fat, slices });
    }
    leaf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_rows_match_the_lower_cased_stem_only() {
        let network = Some(Capability::Network);
        assert_eq!(
            library_row(b"/System/Library/Frameworks/CFNetwork.framework/Versions/A/CFNetwork"),
            network
        );
        assert_eq!(
            library_row(b"/System/Library/Frameworks/Network.framework/Versions/A/Network"),
            network
        );
        assert_eq!(library_row(b"/usr/lib/libcurl.4.dylib"), network);
        assert_eq!(library_row(b"@rpath/libcurl.dylib"), network);
        assert_eq!(library_row(b"libresolv.9.dylib"), network);
        assert_eq!(library_row(b"/usr/lib/libnetwork.dylib"), network);
        assert_eq!(library_row(b"/USR/LIB/LIBCURL.4.DYLIB"), network);
        assert_eq!(library_row(b"cfnetwork"), network);
        assert_eq!(library_row(b"/usr/lib/libSystem.B.dylib"), None);
        assert_eq!(library_row(b"/usr/lib/libcurl-gnutls.4.dylib"), None);
        assert_eq!(library_row(b"/usr/lib/libcurlx.dylib"), None);
        assert_eq!(library_row(b"/usr/lib/xlibcurl.dylib"), None);
        assert_eq!(library_row(b"CFNetworkExtras"), None);
        // The stem is taken from the last path component only.
        assert_eq!(library_row(b"/opt/CFNetwork.framework/Helper"), None);
        assert_eq!(library_row(b"/opt/libcurl.4.dylib/"), None);
        assert_eq!(library_row(b""), None);
    }

    #[test]
    fn symbol_rows_need_the_underscore_and_try_the_variant_stem_once() {
        let of = |symbol: &str| symbol_rows(symbol.as_bytes()).capability;
        assert_eq!(of("_connect"), Some(Capability::Network));
        assert_eq!(of("connect"), None);
        assert_eq!(of("__connect"), None);
        assert_eq!(of("_Connect"), None);
        assert_eq!(of("_connect$UNIX2003"), Some(Capability::Network));
        assert_eq!(of("_accept$NOCANCEL$UNIX2003"), Some(Capability::Network));
        assert_eq!(of("_connection"), None);
        assert_eq!(of("_connect_"), None);
        assert_eq!(of("_$connect"), None);
        assert_eq!(of("_"), None);
        assert_eq!(of(""), None);
        // A name with `$` that is itself a row is matched whole.
        assert_eq!(of("_OBJC_CLASS_$_NSTask"), Some(Capability::ProcessStart));
        assert_eq!(of("_OBJC_CLASS_$_NSTaskHelper"), None);
        assert_eq!(of("_OBJC_METACLASS_$_NSTask"), None);
        assert!(symbol_rows(b"_dlopen").loader);
        assert!(!symbol_rows(b"dlopen").loader);
        assert!(symbol_rows(b"_objc_getClass").reflection);
        assert_eq!(symbol_rows(b"_dlopen").capability, None);
    }

    #[test]
    fn a_leb_value_ends_within_ten_bytes() {
        let read = |bytes: &[u8]| {
            let mut at = 0;
            leb(bytes, &mut at).map(|value| (value, at))
        };
        assert_eq!(read(&[0x00]), Some((0, 1)));
        assert_eq!(read(&[0x7f, 0xff]), Some((0x7f, 1)));
        assert_eq!(read(&[0xe5, 0x8e, 0x26]), Some((624_485, 3)));
        assert_eq!(read(&[0x80]), None);
        assert_eq!(read(&[]), None);
        let mut long = [0xff; 10];
        assert_eq!(read(&long), None);
        long[9] = 0x01;
        assert_eq!(read(&long), Some((u64::MAX, 10)));
        assert_eq!(read(&[0xff; 32]), None);
    }

    #[test]
    fn every_table_entry_is_shorter_than_the_name_cut_and_listed_once() {
        let limit = Limits::default().max_name_bytes;
        let mut names: Vec<&str> = MACHO_SYMBOLS.iter().map(|(name, _)| *name).collect();
        names.extend(MACHO_RUNTIME_LOADERS);
        names.extend(MACHO_REFLECTION);
        // One byte is left for the leading underscore.
        assert!(names.iter().all(|name| name.len() + 1 < limit));
        assert!(names.iter().all(|name| !name.starts_with('_')));
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        // No row is the variant stem of another row.
        for name in &names {
            if let Some((stem, _)) = name.split_once('$') {
                assert!(!names.contains(&stem), "{name}");
            }
        }
        let mut libraries: Vec<&str> = MACHO_LIBRARIES.iter().map(|(name, _)| *name).collect();
        assert!(libraries.iter().all(|name| {
            *name == name.to_ascii_lowercase() && !name.contains(['.', '/']) && !name.is_empty()
        }));
        let count = libraries.len();
        libraries.sort_unstable();
        libraries.dedup();
        assert_eq!(libraries.len(), count);
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    // One thin image repeated by 44 fat entries. The payload has a symbol
    // table and executable segment; padding makes command work dominate.
    fn overlapping(padding: usize, records: usize, code: usize) -> Vec<u8> {
        let command_size = 24 + 72 + padding;
        let table = 32 + command_size;
        let text = table + records * 16;
        let mut thin = vec![0u8; text + code];
        let put = |bytes: &mut [u8], at: usize, value: u32| {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes())
        };
        for (at, value) in [
            (0, 0xfeed_facf),
            (12, MH_EXECUTE),
            (16, if padding == 0 { 2 } else { 3 }),
            (20, command_size as u32),
            (32, LC_SYMTAB),
            (36, 24),
            (40, table as u32),
            (44, records as u32),
            (48, text as u32),
            (56, LC_SEGMENT_64),
            (60, 72),
            (56 + 40, text as u32),
            (56 + 48, code as u32),
            (56 + 60, VM_PROT_EXECUTE),
        ] {
            put(&mut thin, at, value);
        }
        if padding != 0 {
            put(&mut thin, 128 + 4, padding as u32);
        }
        let offset = 8 + 44 * 20;
        let mut fat = vec![0xca, 0xfe, 0xba, 0xbe];
        fat.extend(44u32.to_be_bytes());
        for _ in 0..44 {
            for value in [CPU_TYPE_ARM64, 0, offset, thin.len() as u32, 0] {
                fat.extend(value.to_be_bytes());
            }
        }
        fat.extend(thin);
        fat
    }

    #[test]
    fn va22_counters_bound_commands_tables_and_entropy_across_all_44_slices() {
        let limits = Limits::default();
        for (padding, records, code) in [(4096, 0, 0), (0, 1024, 0), (0, 0, 4096)] {
            let bytes = overlapping(padding, records, code);
            let size = bytes.len() as u64;
            let mut run = Run::new(size, &limits);
            let mut slices = Vec::new();
            run.fat(&bytes, &mut slices);
            assert_eq!(slices.len(), 44);
            assert_eq!(run.reasons.status(), Status::Partial(Reason::Bounds));
            assert!(run.command_bytes <= 2 * size);
            assert!(run.table_bytes <= size);
            assert!(run.entropy_bytes <= size);
            assert_eq!(run.command_bytes + run.command_budget, 2 * size);
            assert_eq!(run.table_bytes + run.scan_budget, size);
            assert_eq!(run.entropy_bytes + run.entropy_budget, size);
            if padding != 0 {
                assert!(run.command_bytes > 2 * size - padding as u64);
            }
            if records != 0 {
                assert!(run.table_bytes > size - 16);
            }
            if code != 0 {
                assert!(run.entropy_bytes > size - code as u64);
            }
        }
    }
}
