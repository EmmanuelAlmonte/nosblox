//! Capability report (docs/design/verification-and-tips.md 2.1, row TV1).
//!
//! Reads the exact bytes of an artifact and reports what its code is able to
//! do. Pure: bytes in, [`Report`] out. Nothing is executed, loaded, extracted
//! to disk, sent anywhere or shelled out, and no file is opened. A parse
//! problem is a finding inside the report, never an error and never a panic.
//!
//! The report never ranks, scores or gives a verdict. It lists capabilities
//! and the limits of the analysis; an approval stays consent.
//!
//! Files: this one holds the report types, format detection and the merge of
//! findings; `inspect_pe.rs`, `inspect_macho.rs` and `inspect_jvm.rs` hold one
//! parser and its mapping tables each; `inspect_archive.rs` walks ZIP, JAR and
//! 7z members.
use crate::util::sha256;
use crate::{inspect_jvm, inspect_macho, inspect_pe};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use crate::inspect_jvm::{
    JVM_CLASSES, JVM_METHODS, JVM_PREFIXES, JVM_REFLECTION_LOOKUP_PREFIX, JVM_REFLECTION_METHODS,
    JVM_REFLECTION_PREFIX,
};
pub use crate::inspect_macho::{
    MACHO_LIBRARIES, MACHO_REFLECTION, MACHO_RUNTIME_LOADERS, MACHO_SYMBOLS,
};
pub use crate::inspect_pe::{
    HIGH_ENTROPY_BITS, PACKER_SECTIONS, PE_DLLS, PE_FUNCTIONS, PE_RUNTIME_LOADERS,
};

/// Shape of the serialised [`Report`].
pub const SCHEMA_VERSION: u32 = 1;
/// Bumped whenever a table or parser change can alter a report. It is 2 since
/// the Mach-O import analysis (row TV7) and was 1 before it.
pub const ANALYZER: u32 = 2;

/// Every numeric bound of the analyser, so tests can lower them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The bytes passed to `analyze` are layer 1. Archives at layers 1 to
    /// `max_layers` are opened; one found deeper is recognised and not opened.
    pub max_layers: u32,
    /// Entries in one archive directory; an archive with more is not opened.
    pub max_archive_entries: usize,
    /// Decoded bytes of one archive's members.
    pub max_archive_bytes: u64,
    /// Declared size of one member.
    pub max_member_bytes: u64,
    /// Members decoded across all layers.
    pub max_members: u64,
    /// Decoded bytes across all layers.
    pub max_decoded_bytes: u64,
    /// PE sections used; more gives `partial`/`bounds`.
    pub max_sections: usize,
    /// PE import and delay-load descriptors read, together. For Mach-O, the
    /// library load commands read from every slice, together.
    pub max_imported_dlls: usize,
    /// PE thunk entries read from both directories, together. For Mach-O, the
    /// undefined symbol-table entries read from every slice, together, and
    /// separately the same number of imports read from the binding data.
    pub max_imported_functions: usize,
    /// A DLL, library, function, symbol, class or method name is cut to this
    /// many bytes.
    pub max_name_bytes: usize,
    /// How far the terminator of a PE name, or of a Mach-O name held in a
    /// string table, is searched for.
    pub max_name_scan_bytes: usize,
    /// Evidence entries kept per capability.
    pub max_evidence: usize,
    /// Bytes of one evidence entry, cut at an escape boundary.
    pub max_evidence_bytes: usize,
    /// Raw bytes an executable PE section or Mach-O segment needs before its
    /// entropy is measured.
    pub entropy_min_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_layers: 4,
            max_archive_entries: crate::components::MAX_ENTRIES,
            max_archive_bytes: crate::components::MAX_TOTAL_BYTES,
            max_member_bytes: crate::components::MAX_FILE_BYTES,
            max_members: 65_536,
            max_decoded_bytes: 1024 * 1024 * 1024,
            max_sections: 96,
            max_imported_dlls: 512,
            max_imported_functions: 16_384,
            max_name_bytes: 256,
            max_name_scan_bytes: 4_096,
            max_evidence: 8,
            max_evidence_bytes: 300,
            entropy_min_bytes: 4_096,
        }
    }
}

/// Decided by content, never by file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Pe,
    Class,
    Macho,
    Elf,
    Sevenz,
    Zip,
    Unknown,
}

impl Format {
    pub fn id(self) -> &'static str {
        match self {
            Self::Pe => "pe",
            Self::Class => "class",
            Self::Macho => "macho",
            Self::Elf => "elf",
            Self::Sevenz => "sevenz",
            Self::Zip => "zip",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Analysis {
    Full,
    Partial,
    None,
}

impl Analysis {
    pub fn id(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Partial => "partial",
            Self::None => "none",
        }
    }
}

/// Why `analysis` is not `full`. When several apply, the first of `bounds`,
/// `malformed`, `format-not-analysed` wins. `too-large` is never produced by
/// the analyser: it is kept for a caller that refuses to read an oversize file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Bounds,
    Malformed,
    FormatNotAnalysed,
    TooLarge,
    Empty,
}

impl Reason {
    pub fn id(self) -> &'static str {
        match self {
            Self::Bounds => "bounds",
            Self::Malformed => "malformed",
            Self::FormatNotAnalysed => "format-not-analysed",
            Self::TooLarge => "too-large",
            Self::Empty => "empty",
        }
    }
}

/// The closed capability set, declared in id order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    CredentialStore,
    DynamicCode,
    KeychainRead,
    NativeLibrary,
    Network,
    ProcessInjection,
    ProcessStart,
    RegistryWrite,
    ServiceControl,
}

impl Capability {
    pub const ALL: [Self; 9] = [
        Self::CredentialStore,
        Self::DynamicCode,
        Self::KeychainRead,
        Self::NativeLibrary,
        Self::Network,
        Self::ProcessInjection,
        Self::ProcessStart,
        Self::RegistryWrite,
        Self::ServiceControl,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::CredentialStore => "credential-store",
            Self::DynamicCode => "dynamic-code",
            Self::KeychainRead => "keychain-read",
            Self::NativeLibrary => "native-library",
            Self::Network => "network",
            Self::ProcessInjection => "process-injection",
            Self::ProcessStart => "process-start",
            Self::RegistryWrite => "registry-write",
            Self::ServiceControl => "service-control",
        }
    }

    /// Plain text shown to the player, after "can:".
    pub fn text(self) -> &'static str {
        match self {
            Self::CredentialStore => "read saved Windows passwords and protected data",
            Self::DynamicCode => "load more code while running",
            Self::KeychainRead => "read saved passwords and keys from the macOS keychain",
            Self::NativeLibrary => "load native libraries",
            Self::Network => "use the network",
            Self::ProcessInjection => "read or change another program's memory",
            Self::ProcessStart => "start other programs",
            Self::RegistryWrite => {
                "change Windows registry settings (one way a program can start with Windows)"
            }
            Self::ServiceControl => "install or control Windows services",
        }
    }
}

/// The closed note set, declared in id order. A note is a limit of the
/// analysis, not a capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Note {
    ArchiveAppended,
    ArchiveUnreadable,
    DelayImports,
    DuplicateMemberNames,
    HighEntropySection,
    LoadsLibrariesAtRuntime,
    ManagedCodeNotAnalysed,
    MembersSkipped,
    NestedTooDeep,
    NoImports,
    OrdinalImports,
    PackerSection,
    SignatureBlockPresent,
    Truncated,
    UsesReflection,
}

impl Note {
    pub const ALL: [Self; 15] = [
        Self::ArchiveAppended,
        Self::ArchiveUnreadable,
        Self::DelayImports,
        Self::DuplicateMemberNames,
        Self::HighEntropySection,
        Self::LoadsLibrariesAtRuntime,
        Self::ManagedCodeNotAnalysed,
        Self::MembersSkipped,
        Self::NestedTooDeep,
        Self::NoImports,
        Self::OrdinalImports,
        Self::PackerSection,
        Self::SignatureBlockPresent,
        Self::Truncated,
        Self::UsesReflection,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::ArchiveAppended => "archive-appended",
            Self::ArchiveUnreadable => "archive-unreadable",
            Self::DelayImports => "delay-imports",
            Self::DuplicateMemberNames => "duplicate-member-names",
            Self::HighEntropySection => "high-entropy-section",
            Self::LoadsLibrariesAtRuntime => "loads-libraries-at-runtime",
            Self::ManagedCodeNotAnalysed => "managed-code-not-analysed",
            Self::MembersSkipped => "members-skipped",
            Self::NestedTooDeep => "nested-too-deep",
            Self::NoImports => "no-imports",
            Self::OrdinalImports => "ordinal-imports",
            Self::PackerSection => "packer-section",
            Self::SignatureBlockPresent => "signature-block-present",
            Self::Truncated => "truncated",
            Self::UsesReflection => "uses-reflection",
        }
    }

    /// Fixed text for the notes line (audit gap G40; the coordinator owns the
    /// wording).
    pub fn text(self) -> &'static str {
        match self {
            Self::ArchiveAppended => "another archive is attached to this file and was read too",
            Self::ArchiveUnreadable => "an attached or nested archive could not be read",
            Self::DelayImports => "loads some imports only when first used",
            Self::DuplicateMemberNames => "files inside share a name and not all were read",
            Self::HighEntropySection => "has code that looks compressed or encrypted",
            Self::LoadsLibrariesAtRuntime => {
                "loads libraries while running, so the import list is not the whole picture"
            }
            Self::ManagedCodeNotAnalysed => "holds .NET code, which nosblox does not read yet",
            Self::MembersSkipped => "some files inside could not be read",
            Self::NestedTooDeep => "an archive nested too deep was not opened",
            Self::NoImports => "lists no imports, which does not show what it can do",
            Self::OrdinalImports => "imports some functions by number, which nosblox cannot name",
            Self::PackerSection => "has a section name that packers use",
            Self::SignatureBlockPresent => "has a signature block, which nosblox does not check",
            Self::Truncated => "nosblox stopped at its size limit",
            Self::UsesReflection => {
                "uses reflection, so the reference list is not the whole picture"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Machine {
    X64,
    X86,
    Arm64,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PeKind {
    Exe,
    Dll,
}

/// Describes only the file itself; null unless its `format` is `pe` and its
/// headers could be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeInfo {
    pub machine: Machine,
    pub kind: PeKind,
    /// Descriptors read from the import and the delay-load directory together.
    pub imported_dlls: u64,
    /// Thunk entries read from both, by name or by ordinal.
    pub imported_functions: u64,
}

/// The Mach-O file types that are analysed (`filetype` 2, 6 and 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachoKind {
    Exe,
    Dylib,
    Bundle,
}

/// One slice of a Mach-O file whose header could be read and whose file type
/// is analysed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachoSlice {
    pub machine: Machine,
    pub kind: MachoKind,
    /// Library load commands read, of every kind (a library named twice
    /// counts twice).
    pub linked_libraries: u64,
    /// Distinct imported symbol names read from the symbol table and the
    /// binding data, together.
    pub imported_symbols: u64,
}

/// Describes only the file itself; absent unless its `format` is `macho` and
/// at least one slice was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachoInfo {
    /// True for a fat (universal) file, whatever its slice count.
    pub fat: bool,
    /// The slices that were read, in file order; a thin file has one.
    pub slices: Vec<MachoSlice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityFinding {
    pub id: Capability,
    /// Evidence entries found, before the cap and the cut of `evidence`.
    pub count: u64,
    /// The first entries in byte order, escaped.
    pub evidence: Vec<String>,
}

/// Counts over every layer below the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Members {
    /// File members listed by each opened archive's directory.
    pub total: u64,
    /// `total` minus `skipped`.
    pub analysed: u64,
    /// Decoded members whose format is `pe`.
    pub pe: u64,
    /// Decoded members whose format is `macho`.
    pub macho: u64,
    /// Decoded members whose format is `elf`.
    pub elf: u64,
    /// Decoded members whose format is `class`.
    pub class: u64,
    /// Decoded members in which an archive was found and opened.
    pub archives: u64,
    /// Members that were not decoded, and members holding an archive that was
    /// not opened.
    pub skipped: u64,
    /// A cross-layer budget left a member undecoded.
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema_version: u32,
    pub analyzer: u32,
    pub sha256: String,
    pub size: u64,
    pub format: Format,
    pub analysis: Analysis,
    pub reason: Option<Reason>,
    pub pe: Option<PeInfo>,
    /// Left out of the JSON when it is `None`, so the report of a file that
    /// is not Mach-O keeps exactly the members it had before row TV7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macho: Option<MachoInfo>,
    pub capabilities: Vec<CapabilityFinding>,
    pub notes: Vec<Note>,
    pub members: Option<Members>,
}

/// Never fails and never panics. `name` is only a label for the caller's
/// messages: it never enters the report and never selects a parser.
pub fn analyze(name: &str, bytes: &[u8]) -> Report {
    analyze_with(name, bytes, &Limits::default())
}

pub fn analyze_with(_name: &str, bytes: &[u8], limits: &Limits) -> Report {
    let mut walk = Walk::new(limits);
    let top = walk.file(bytes, 1, "");
    if let Some(Status::Partial(reason) | Status::None(reason)) = top.own {
        walk.reasons.add(reason);
    }
    let read_something =
        matches!(top.own, Some(Status::Full | Status::Partial(_))) || top.archive_opened;
    let (analysis, reason) = if !read_something {
        (
            Analysis::None,
            Some(walk.reasons.first().unwrap_or(Reason::FormatNotAnalysed)),
        )
    } else {
        match walk.reasons.first() {
            Some(reason) => (Analysis::Partial, Some(reason)),
            None => (Analysis::Full, None),
        }
    };
    let mut capabilities: Vec<CapabilityFinding> = walk
        .evidence
        .into_iter()
        .map(|(id, found)| CapabilityFinding {
            id,
            count: found.count,
            evidence: found
                .smallest
                .iter()
                .map(|entry| cut_escaped(entry, limits.max_evidence_bytes).to_owned())
                .collect(),
        })
        .collect();
    capabilities.sort_by(|a, b| a.id.id().cmp(b.id.id()));
    let mut notes: Vec<Note> = walk.notes.into_iter().collect();
    notes.sort_by(|a, b| a.id().cmp(b.id()));
    let mut members = walk.members;
    members.analysed = members.total.saturating_sub(members.skipped);
    Report {
        schema_version: SCHEMA_VERSION,
        analyzer: ANALYZER,
        sha256: sha256(bytes),
        size: bytes.len() as u64,
        format: top.format,
        analysis,
        reason,
        pe: top.pe,
        macho: top.macho,
        capabilities,
        notes,
        members: top.archive_found.then_some(members),
    }
}

/// Outcome of reading one file's own format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Full,
    Partial(Reason),
    None(Reason),
}

/// The reasons that apply to a file, kept as flags so the fixed order wins.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reasons {
    bounds: bool,
    malformed: bool,
    not_analysed: bool,
    empty: bool,
}

impl Reasons {
    pub(crate) fn add(&mut self, reason: Reason) {
        match reason {
            // The analyser never produces `too-large`; a count or size cap is `bounds`.
            Reason::Bounds | Reason::TooLarge => self.bounds = true,
            Reason::Malformed => self.malformed = true,
            Reason::FormatNotAnalysed => self.not_analysed = true,
            Reason::Empty => self.empty = true,
        }
    }

    pub(crate) fn first(&self) -> Option<Reason> {
        if self.bounds {
            Some(Reason::Bounds)
        } else if self.malformed {
            Some(Reason::Malformed)
        } else if self.not_analysed {
            Some(Reason::FormatNotAnalysed)
        } else if self.empty {
            Some(Reason::Empty)
        } else {
            None
        }
    }

    pub(crate) fn status(&self) -> Status {
        match self.first() {
            Some(reason) => Status::Partial(reason),
            None => Status::Full,
        }
    }
}

/// What one parser found in one file. Evidence entries are escaped and carry
/// no member path yet; the set makes them distinct and sorted.
#[derive(Debug)]
pub(crate) struct Leaf {
    pub(crate) status: Status,
    pub(crate) evidence: BTreeMap<Capability, BTreeSet<String>>,
    pub(crate) notes: BTreeSet<Note>,
    pub(crate) pe: Option<PeInfo>,
    pub(crate) macho: Option<MachoInfo>,
}

impl Leaf {
    pub(crate) fn new(status: Status) -> Self {
        Self {
            status,
            evidence: BTreeMap::new(),
            notes: BTreeSet::new(),
            pe: None,
            macho: None,
        }
    }

    pub(crate) fn add(&mut self, capability: Capability, entry: String) {
        self.evidence.entry(capability).or_default().insert(entry);
    }
}

#[derive(Debug, Default)]
struct Found {
    count: u64,
    /// The first `max_evidence` entries seen so far, in byte order.
    smallest: BTreeSet<String>,
}

/// What `Walk::file` learned about one file.
pub(crate) struct Seen {
    pub(crate) format: Format,
    /// The file's own analysis; `None` when the file is only an archive.
    pub(crate) own: Option<Status>,
    pub(crate) pe: Option<PeInfo>,
    pub(crate) macho: Option<MachoInfo>,
    /// A ZIP end record, exact or with bytes after it, or the 7z signature
    /// was found.
    pub(crate) archive_found: bool,
    /// At least one archive found in it was opened.
    pub(crate) archive_opened: bool,
    /// At least one archive found in it was not opened.
    pub(crate) archive_failed: bool,
}

/// One analysis run: the flat findings of the file and of every member below.
pub(crate) struct Walk<'a> {
    pub(crate) limits: &'a Limits,
    evidence: BTreeMap<Capability, Found>,
    notes: BTreeSet<Note>,
    pub(crate) members: Members,
    pub(crate) members_left: u64,
    pub(crate) bytes_left: u64,
    pub(crate) reasons: Reasons,
}

impl<'a> Walk<'a> {
    fn new(limits: &'a Limits) -> Self {
        Self {
            limits,
            evidence: BTreeMap::new(),
            notes: BTreeSet::new(),
            members: Members::default(),
            members_left: limits.max_members,
            bytes_left: limits.max_decoded_bytes,
            reasons: Reasons::default(),
        }
    }

    pub(crate) fn note(&mut self, note: Note) {
        self.notes.insert(note);
    }

    /// The one place that decides why a container is `partial`: any skipped
    /// member, spent budget, archive nested too deep or duplicated name is
    /// `bounds` (audit gap G39, critics 08 and 26).
    pub(crate) fn container_bounds(&mut self) {
        self.reasons.add(Reason::Bounds);
    }

    /// A member that was not decoded, or one holding an archive that was not
    /// opened.
    pub(crate) fn skip(&mut self) {
        self.members.skipped += 1;
        self.note(Note::MembersSkipped);
        self.container_bounds();
    }

    /// A cross-layer budget left something unread.
    pub(crate) fn truncate(&mut self) {
        self.members.truncated = true;
        self.note(Note::Truncated);
        self.container_bounds();
    }

    fn merge(&mut self, prefix: &str, leaf: Leaf) {
        let keep = self.limits.max_evidence;
        for (capability, entries) in leaf.evidence {
            let found = self.evidence.entry(capability).or_default();
            found.count += entries.len() as u64;
            // Entries of one file share the prefix, so only its first `keep`
            // can be among the first `keep` overall.
            for entry in entries.into_iter().take(keep) {
                found.smallest.insert(format!("{prefix}{entry}"));
                if found.smallest.len() > keep {
                    found.smallest.pop_last();
                }
            }
        }
        self.notes.extend(leaf.notes);
    }

    /// Analyse one file: its own format, then every archive found in it.
    /// `layer` is 1 for the bytes passed to `analyze`. `prefix` is the escaped
    /// path of every enclosing member, each followed by ` > `.
    pub(crate) fn file(&mut self, bytes: &[u8], layer: u32, prefix: &str) -> Seen {
        let end_record = crate::inspect_archive::zip_end_record(bytes);
        let format = detect(bytes, end_record.is_some());
        let mut seen = Seen {
            format,
            own: None,
            pe: None,
            macho: None,
            archive_found: false,
            archive_opened: false,
            archive_failed: false,
        };
        match format {
            Format::Pe => {
                let mut leaf = inspect_pe::analyse(bytes, self.limits);
                seen.own = Some(leaf.status);
                seen.pe = leaf.pe.take();
                self.merge(prefix, leaf);
            }
            Format::Class => {
                let leaf = inspect_jvm::analyse(bytes, self.limits);
                seen.own = Some(leaf.status);
                self.merge(prefix, leaf);
            }
            Format::Macho => {
                let mut leaf = inspect_macho::analyse(bytes, self.limits);
                seen.own = Some(leaf.status);
                seen.macho = leaf.macho.take();
                self.merge(prefix, leaf);
            }
            Format::Elf => {
                seen.own = Some(Status::None(Reason::FormatNotAnalysed));
            }
            Format::Unknown => {
                seen.own = Some(Status::None(if bytes.is_empty() {
                    Reason::Empty
                } else {
                    Reason::FormatNotAnalysed
                }));
            }
            Format::Sevenz | Format::Zip => {}
        }
        if format == Format::Sevenz {
            seen.archive_found = true;
            if self.may_open(layer) {
                let opened = self.open_seven(bytes, layer, prefix);
                self.opened(&mut seen, opened, false);
            } else {
                seen.archive_failed = true;
            }
        }
        // Every file is also tested for a ZIP end record, whatever its format.
        if let Some(end) = end_record {
            seen.archive_found = true;
            if self.may_open(layer) {
                let opened = self.open_zip(bytes, end, layer, prefix);
                self.opened(&mut seen, opened, format != Format::Zip);
            } else {
                seen.archive_failed = true;
            }
        } else if crate::inspect_archive::zip_loose_end_record(bytes) {
            // Bytes follow the end record: the exact rule refuses it and
            // other readers may not. It is an archive that was not read.
            seen.archive_found = true;
            self.opened(&mut seen, Err(Reason::Malformed), false);
        }
        seen
    }

    /// False, with its note and reason recorded, when an archive found at
    /// `layer` must stay closed: too deep, or the member budget is spent.
    fn may_open(&mut self, layer: u32) -> bool {
        if layer > self.limits.max_layers {
            self.note(Note::NestedTooDeep);
            self.container_bounds();
            return false;
        }
        if self.members_left == 0 {
            self.truncate();
            return false;
        }
        true
    }

    fn opened(&mut self, seen: &mut Seen, opened: Result<(), Reason>, appended: bool) {
        match opened {
            Ok(()) => {
                seen.archive_opened = true;
                if appended {
                    self.note(Note::ArchiveAppended);
                }
            }
            Err(reason) => {
                seen.archive_failed = true;
                self.note(Note::ArchiveUnreadable);
                self.reasons.add(reason);
            }
        }
    }

    /// One decoded member of an archive at `layer - 1`.
    pub(crate) fn member(&mut self, bytes: &[u8], layer: u32, prefix: &str, name: &[u8]) {
        let mut path = String::with_capacity(prefix.len() + name.len().min(64) + 3);
        path.push_str(prefix);
        escape_label(name, self.limits.max_evidence_bytes, &mut path);
        path.push_str(" > ");
        let seen = self.file(bytes, layer, &path);
        match seen.format {
            Format::Pe => self.members.pe += 1,
            Format::Class => self.members.class += 1,
            Format::Macho => self.members.macho += 1,
            Format::Elf => self.members.elf += 1,
            _ => {}
        }
        // A member recognised as code that is not `full` lowers the container;
        // a member of unknown format does not.
        if matches!(
            seen.format,
            Format::Pe | Format::Class | Format::Macho | Format::Elf
        ) && let Some(Status::Partial(reason) | Status::None(reason)) = seen.own
        {
            self.reasons.add(reason);
        }
        if seen.archive_failed {
            self.skip();
        } else if seen.archive_found {
            self.members.archives += 1;
        }
    }
}

/// The rows of the format table, tested in table order. `zip_end_record` says
/// whether the file holds a ZIP end record (`inspect_archive::zip_end_record`).
pub(crate) fn detect(bytes: &[u8], zip_end_record: bool) -> Format {
    if inspect_pe::is_pe(bytes) {
        return Format::Pe;
    }
    let magic = bytes.get(..4);
    if magic == Some(&[0xca, 0xfe, 0xba, 0xbe]) {
        // A class file and a fat Mach-O share this magic. The class major
        // version is the u16 at 6; the fat architecture count is the u32 at 4.
        if be16(bytes, 6).is_some_and(|major| major >= 45) {
            return Format::Class;
        }
        return Format::Macho;
    }
    if matches!(
        magic,
        Some(
            [0xfe, 0xed, 0xfa, 0xce]
                | [0xfe, 0xed, 0xfa, 0xcf]
                | [0xce, 0xfa, 0xed, 0xfe]
                | [0xcf, 0xfa, 0xed, 0xfe]
                | [0xca, 0xfe, 0xba, 0xbf]
        )
    ) {
        return Format::Macho;
    }
    if magic == Some(b"\x7fELF") {
        return Format::Elf;
    }
    if bytes.get(..6) == Some(b"7z\xbc\xaf\x27\x1c") {
        return Format::Sevenz;
    }
    if zip_end_record {
        return Format::Zip;
    }
    Format::Unknown
}

/// A checked range of `bytes`; `None` on a wrap or a range outside the file.
pub(crate) fn slice(bytes: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    let end = at.checked_add(len)?;
    bytes.get(usize::try_from(at).ok()?..usize::try_from(end).ok()?)
}

pub(crate) fn le16(bytes: &[u8], at: u64) -> Option<u16> {
    Some(u16::from_le_bytes(slice(bytes, at, 2)?.try_into().ok()?))
}

pub(crate) fn le32(bytes: &[u8], at: u64) -> Option<u32> {
    Some(u32::from_le_bytes(slice(bytes, at, 4)?.try_into().ok()?))
}

pub(crate) fn le64(bytes: &[u8], at: u64) -> Option<u64> {
    Some(u64::from_le_bytes(slice(bytes, at, 8)?.try_into().ok()?))
}

pub(crate) fn be16(bytes: &[u8], at: u64) -> Option<u16> {
    Some(u16::from_be_bytes(slice(bytes, at, 2)?.try_into().ok()?))
}

pub(crate) fn be32(bytes: &[u8], at: u64) -> Option<u32> {
    Some(u32::from_be_bytes(slice(bytes, at, 4)?.try_into().ok()?))
}

pub(crate) fn be64(bytes: &[u8], at: u64) -> Option<u64> {
    Some(u64::from_be_bytes(slice(bytes, at, 8)?.try_into().ok()?))
}

fn push_escaped(byte: u8, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    if (0x20..=0x7e).contains(&byte) && byte != b'\\' {
        out.push(byte as char);
    } else {
        out.push_str("\\x");
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
}

/// A string taken from a file, made printable: each byte outside 0x20-0x7E,
/// and the backslash, becomes `\xNN` with two lower-case hex digits. The result
/// is display data only, never a path, a command or a URL.
pub fn escape(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len());
    for &byte in raw {
        push_escaped(byte, &mut out);
    }
    out
}

/// Escape a member path for use in an evidence entry, stopping at the first
/// escape boundary at or after `max` bytes. An entry is cut to `max` bytes
/// anyway, so the bytes dropped here could never be shown, and one long name
/// must not cost its whole length for every entry below it.
fn escape_label(raw: &[u8], max: usize, out: &mut String) {
    let start = out.len();
    for &byte in raw {
        if out.len() - start >= max {
            break;
        }
        push_escaped(byte, out);
    }
}

/// `raw` escaped and cut to at most `max` bytes at an escape boundary, as an
/// evidence entry is (a signer name of `signature.rs`).
pub(crate) fn escape_bounded(raw: &[u8], max: usize) -> String {
    let mut out = String::new();
    escape_label(raw, max, &mut out);
    cut_escaped(&out, max).to_owned()
}

/// At most `max` bytes of an escaped string, never ending inside a `\xNN`.
fn cut_escaped(escaped: &str, max: usize) -> &str {
    let bytes = escaped.as_bytes();
    let mut end = 0;
    while end < bytes.len() {
        // In an escaped string a backslash only ever starts a four-byte escape.
        let unit = if bytes[end] == b'\\' { 4 } else { 1 };
        if end + unit > max || end + unit > bytes.len() {
            break;
        }
        end += unit;
    }
    escaped.get(..end).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_covers_controls_high_bytes_and_backslash() {
        assert_eq!(escape(b"a b~"), "a b~");
        assert_eq!(escape(b"\x1b[31m"), "\\x1b[31m");
        assert_eq!(escape(b"a\\b"), "a\\x5cb");
        assert_eq!(escape(&[0x00, 0x7f, 0xff, 0x1f]), "\\x00\\x7f\\xff\\x1f");
    }

    #[test]
    fn cut_never_splits_an_escape() {
        let escaped = escape(&[b'a', 0x01, 0x02, b'b']);
        assert_eq!(escaped, "a\\x01\\x02b");
        assert_eq!(cut_escaped(&escaped, 0), "");
        assert_eq!(cut_escaped(&escaped, 1), "a");
        for max in 2..5 {
            assert_eq!(cut_escaped(&escaped, max), "a");
        }
        assert_eq!(cut_escaped(&escaped, 5), "a\\x01");
        assert_eq!(cut_escaped(&escaped, 8), "a\\x01");
        assert_eq!(cut_escaped(&escaped, 9), "a\\x01\\x02");
        assert_eq!(cut_escaped(&escaped, 10), escaped);
        assert_eq!(cut_escaped(&escaped, 999), escaped);
    }

    #[test]
    fn a_label_stops_at_the_first_boundary_past_the_cap() {
        let mut out = String::from("p > ");
        escape_label(&[0x01; 100], 10, &mut out);
        assert_eq!(out, format!("p > {}", "\\x01".repeat(3)));
        let mut short = String::new();
        escape_label(b"abc", 10, &mut short);
        assert_eq!(short, "abc");
    }

    #[test]
    fn reason_order_is_bounds_then_malformed_then_format() {
        let mut reasons = Reasons::default();
        assert_eq!(reasons.first(), None);
        reasons.add(Reason::FormatNotAnalysed);
        assert_eq!(reasons.first(), Some(Reason::FormatNotAnalysed));
        reasons.add(Reason::Malformed);
        assert_eq!(reasons.first(), Some(Reason::Malformed));
        reasons.add(Reason::Bounds);
        assert_eq!(reasons.first(), Some(Reason::Bounds));
    }

    #[test]
    fn closed_sets_are_in_id_order_and_serialise_as_their_id() {
        let ids: Vec<&str> = Capability::ALL.iter().map(|c| c.id()).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        for capability in Capability::ALL {
            assert_eq!(
                serde_json::to_string(&capability).unwrap(),
                format!("\"{}\"", capability.id())
            );
        }
        let ids: Vec<&str> = Note::ALL.iter().map(|n| n.id()).collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        for note in Note::ALL {
            assert_eq!(
                serde_json::to_string(&note).unwrap(),
                format!("\"{}\"", note.id())
            );
        }
        for reason in [
            Reason::Bounds,
            Reason::Malformed,
            Reason::FormatNotAnalysed,
            Reason::TooLarge,
            Reason::Empty,
        ] {
            assert_eq!(
                serde_json::to_string(&reason).unwrap(),
                format!("\"{}\"", reason.id())
            );
        }
        for format in [
            Format::Pe,
            Format::Class,
            Format::Macho,
            Format::Elf,
            Format::Sevenz,
            Format::Zip,
            Format::Unknown,
        ] {
            assert_eq!(
                serde_json::to_string(&format).unwrap(),
                format!("\"{}\"", format.id())
            );
        }
        for analysis in [Analysis::Full, Analysis::Partial, Analysis::None] {
            assert_eq!(
                serde_json::to_string(&analysis).unwrap(),
                format!("\"{}\"", analysis.id())
            );
        }
    }

    /// Rule 1.5 and VA17: no fixed text of this surface reads as a verdict.
    #[test]
    fn fixed_texts_hold_no_verdict_word() {
        fn banned(text: &str) -> Option<&'static str> {
            const WORDS: [&str; 12] = [
                "safe", "clean", "clear", "verified", "trusted", "malware", "virus", "ok", "pass",
                "passed", "secure", "harmless",
            ];
            let lower = text.to_ascii_lowercase();
            if lower.contains("no capabilities") {
                return Some("no capabilities");
            }
            lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .find_map(|word| WORDS.iter().copied().find(|banned| *banned == word))
        }
        for capability in Capability::ALL {
            assert_eq!(banned(capability.text()), None, "{}", capability.id());
            assert!(!capability.text().is_empty());
        }
        for note in Note::ALL {
            assert_eq!(banned(note.text()), None, "{}", note.id());
            assert!(!note.text().is_empty());
        }
        // Control: the check does find a banned word.
        assert_eq!(banned("this file is clean"), Some("clean"));
        assert_eq!(banned("No capabilities found"), Some("no capabilities"));
    }
}
