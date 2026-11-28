//! Mach-O import analysis (verification-and-tips.md 2.1.2, row TV7). Every
//! fixture is synthetic bytes built in the test: no real binary is read here
//! (the running test program is read by `va4_the_running_test_program_...` in
//! `inspect.rs`). Nothing is written to disk, executed or sent anywhere.
mod inspect_support;

use inspect_support::*;
use nosblox_core::inspect::{
    ANALYZER, Analysis, Capability, Format, Limits, MACHO_LIBRARIES, MACHO_REFLECTION,
    MACHO_RUNTIME_LOADERS, MACHO_SYMBOLS, Machine, MachoInfo, MachoKind, MachoSlice, Members, Note,
    Reason, Report, SCHEMA_VERSION, analyze, analyze_with,
};
use nosblox_core::util::sha256;

// ---------------------------------------------------------------- helpers

const CF_NETWORK: &str = "/System/Library/Frameworks/CFNetwork.framework/Versions/A/CFNetwork";
const SECURITY: &str = "/System/Library/Frameworks/Security.framework/Versions/A/Security";
const SYSTEM_CONNECT: &str = "/usr/lib/libSystem.B.dylib!_connect";

/// `(id, count, evidence)` of every capability, as plain values.
fn found(report: &Report) -> Vec<(&'static str, u64, Vec<&str>)> {
    report
        .capabilities
        .iter()
        .map(|c| {
            (
                c.id.id(),
                c.count,
                c.evidence.iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

fn ids(report: &Report) -> Vec<&'static str> {
    report.capabilities.iter().map(|c| c.id.id()).collect()
}

fn notes(report: &Report) -> Vec<&'static str> {
    report.notes.iter().map(|note| note.id()).collect()
}

fn has(report: &Report, note: Note) -> bool {
    report.notes.contains(&note)
}

#[track_caller]
fn assert_state(report: &Report, analysis: Analysis, reason: Option<Reason>) {
    assert_eq!(
        (report.analysis, report.reason),
        (analysis, reason),
        "notes {:?}, macho {:?}",
        notes(report),
        report.macho
    );
}

#[track_caller]
fn assert_full(report: &Report) {
    assert_state(report, Analysis::Full, None);
}

/// The invariants every report of a Mach-O file keeps, whatever the input.
#[track_caller]
fn assert_bounded(report: &Report) {
    let limits = Limits::default();
    assert_eq!(report.schema_version, SCHEMA_VERSION);
    assert_eq!(report.analyzer, ANALYZER);
    assert_eq!(report.reason.is_none(), report.analysis == Analysis::Full);
    assert_ne!(report.reason, Some(Reason::TooLarge));
    assert_eq!(report.pe, None);
    if let Some(info) = &report.macho {
        assert_eq!(report.format, Format::Macho);
        assert_ne!(report.analysis, Analysis::None);
        assert!(!info.slices.is_empty() && info.slices.len() <= 44);
        assert!(info.fat || info.slices.len() == 1);
        let libraries: u64 = info.slices.iter().map(|s| s.linked_libraries).sum();
        let symbols: u64 = info.slices.iter().map(|s| s.imported_symbols).sum();
        assert!(libraries <= limits.max_imported_dlls as u64);
        // One cap for the symbol table and the same again for the binding data.
        assert!(symbols <= 2 * limits.max_imported_functions as u64);
    } else if report.format == Format::Macho {
        assert_eq!(report.analysis, Analysis::None);
        assert_eq!(found(report), vec![]);
    }
    let mut last = None;
    for capability in &report.capabilities {
        assert!(Some(capability.id.id()) > last, "sorted by id");
        last = Some(capability.id.id());
        assert!(capability.count >= capability.evidence.len() as u64);
        assert!(capability.count > 0);
        assert!(capability.evidence.len() <= limits.max_evidence);
        assert!(
            capability
                .evidence
                .windows(2)
                .all(|pair| pair[0] <= pair[1])
        );
        for entry in &capability.evidence {
            assert!(entry.len() <= limits.max_evidence_bytes);
            assert!(
                entry.bytes().all(|b| (0x20..=0x7e).contains(&b)),
                "{entry:?}"
            );
        }
    }
    let note_ids = notes(report);
    assert!(note_ids.windows(2).all(|pair| pair[0] < pair[1]));
    // The report always serialises and reads back as itself.
    let json = serde_json::to_string(report).unwrap();
    assert_eq!(&serde_json::from_str::<Report>(&json).unwrap(), report);
}

fn info(report: &Report) -> MachoInfo {
    report.macho.clone().expect("a Mach-O block")
}

fn one_slice(report: &Report) -> MachoSlice {
    let info = info(report);
    assert!(!info.fat);
    assert_eq!(info.slices.len(), 1);
    info.slices[0].clone()
}

/// Links libSystem and Security. Imports one row of three capabilities and a
/// harmless function; defines `_main` and its own `_system`, which is not an
/// import.
fn base(wide: bool) -> MachO {
    let mut file = MachO::importing(
        wide,
        &[LIB_SYSTEM, SECURITY],
        vec![
            mach_symbol("_connect", 1),
            mach_symbol("_posix_spawn", 1),
            mach_symbol("_printf", 1),
            mach_symbol("_SecItemCopyMatching", 2),
        ],
    );
    file.defined = vec![b"_main".to_vec(), b"_system".to_vec()];
    file
}

fn base_found() -> Vec<(&'static str, u64, Vec<&'static str>)> {
    vec![
        (
            "keychain-read",
            1,
            vec![
                "/System/Library/Frameworks/Security.framework/Versions/A/Security!_SecItemCopyMatching",
            ],
        ),
        ("network", 1, vec![SYSTEM_CONNECT]),
        (
            "process-start",
            1,
            vec!["/usr/lib/libSystem.B.dylib!_posix_spawn"],
        ),
    ]
}

/// The same three findings when no library name could be attached.
fn bare_found() -> Vec<(&'static str, u64, Vec<&'static str>)> {
    vec![
        ("keychain-read", 1, vec!["_SecItemCopyMatching"]),
        ("network", 1, vec!["_connect"]),
        ("process-start", 1, vec!["_posix_spawn"]),
    ]
}

/// A file with no symbol table whose imports are in `source` only: 0 for the
/// symbol table, 1 to 3 for chained fixups of that import format, 4 for the
/// bind stream and 5 for the lazy bind stream.
fn importing_through(source: u32, wide: bool, symbols: Vec<MachSymbol>) -> MachO {
    let mut file = MachO::importing(wide, &[LIB_SYSTEM], Vec::new());
    match source {
        0 => file.undefined = symbols,
        1..=3 => {
            file.symtab = false;
            file.chained = Some((source, symbols));
        }
        4 => {
            file.symtab = false;
            file.binds = Some([bind_opcodes(&symbols), Vec::new(), Vec::new()]);
        }
        _ => {
            file.symtab = false;
            file.binds = Some([Vec::new(), Vec::new(), lazy_bind_opcodes(&symbols)]);
        }
    }
    file
}

// ---------------------------------------------------------------- reading

#[test]
fn tv7_a_known_file_gives_the_exact_report_in_every_header_form() {
    for (wide, big) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut file = base(wide);
        file.big = big;
        file.cpu = CPU_X86_64;
        let image = file.build();
        let report = analyze("x", &image.bytes);
        assert_eq!(report.format, Format::Macho, "{wide} {big}");
        assert_full(&report);
        assert_eq!(found(&report), base_found(), "{wide} {big}");
        assert_eq!(notes(&report), Vec::<&str>::new());
        assert_eq!(
            report.macho,
            Some(MachoInfo {
                fat: false,
                slices: vec![MachoSlice {
                    machine: Machine::X64,
                    kind: MachoKind::Exe,
                    linked_libraries: 2,
                    imported_symbols: 4,
                }],
            })
        );
        assert_eq!((report.pe.clone(), report.members.clone()), (None, None));
        assert_eq!(report.size, image.bytes.len() as u64);
        assert_eq!(report.sha256, sha256(&image.bytes));
        assert_bounded(&report);
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::json!({
                "schema_version": 1, "analyzer": 2, "sha256": sha256(&image.bytes), "size": image.bytes.len(),
                "format": "macho", "analysis": "full", "reason": null, "pe": null, "members": null,
                "macho": {"fat": false, "slices": [{"machine": "x64", "kind": "exe", "linked_libraries": 2, "imported_symbols": 4}]},
                "capabilities": [
                    {"id": "keychain-read", "count": 1, "evidence": ["/System/Library/Frameworks/Security.framework/Versions/A/Security!_SecItemCopyMatching"]},
                    {"id": "network", "count": 1, "evidence": [SYSTEM_CONNECT]},
                    {"id": "process-start", "count": 1, "evidence": ["/usr/lib/libSystem.B.dylib!_posix_spawn"]}
                ], "notes": []
            })
        );
    }
}

#[test]
fn tv7_the_report_json_gains_one_member_and_other_formats_do_not() {
    let bytes = macho_importing(true, LIB_SYSTEM, &["_connect"]);
    let first = serde_json::to_string(&analyze("a", &bytes)).unwrap();
    assert_eq!(
        first,
        serde_json::to_string(&analyze("b.exe", &bytes)).unwrap()
    );
    assert_eq!(
        first,
        format!(
            "{{\"schema_version\":1,\"analyzer\":2,\"sha256\":\"{}\",\"size\":{},\
             \"format\":\"macho\",\"analysis\":\"full\",\"reason\":null,\"pe\":null,\
             \"macho\":{{\"fat\":false,\"slices\":[{{\"machine\":\"arm64\",\"kind\":\"exe\",\
             \"linked_libraries\":1,\"imported_symbols\":1}}]}},\
             \"capabilities\":[{{\"id\":\"network\",\"count\":1,\
             \"evidence\":[\"{SYSTEM_CONNECT}\"]}}],\"notes\":[],\"members\":null}}",
            sha256(&bytes),
            bytes.len()
        )
    );
    // A report that has no Mach-O block has no such member at all, and one
    // stored without it still reads.
    for other in [
        pe_importing(true, "ws2_32.dll", &["connect"]),
        class_calling("java/lang/Runtime", "exec"),
        elf(),
        zip(&[("a", b"b")]),
    ] {
        let report = analyze("x", &other);
        assert_eq!(report.macho, None);
        let json = serde_json::to_string(&report).unwrap();
        assert!(
            serde_json::from_str::<serde_json::Value>(&json)
                .unwrap()
                .get("macho")
                .is_none(),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    }
    // An unknown member inside the block is refused, like anywhere else.
    let changed = first.replacen("\"fat\":false", "\"fat\":false,\"signed\":true", 1);
    assert_ne!(changed, first);
    assert!(serde_json::from_str::<Report>(&changed).is_err());
    let changed = first.replacen("\"kind\":\"exe\"", "\"kind\":\"object\"", 1);
    assert!(serde_json::from_str::<Report>(&changed).is_err());
}

#[test]
fn tv7_machine_and_kind_come_from_the_header() {
    for (cpu, machine) in [
        (CPU_X86_64, Machine::X64),
        (CPU_X86, Machine::X86),
        (CPU_ARM64, Machine::Arm64),
        (CPU_POWERPC, Machine::Other),
        // arm64_32.
        (0x0200_000c, Machine::Other),
        (0, Machine::Other),
    ] {
        for (file_type, kind) in [
            (MH_EXECUTE, MachoKind::Exe),
            (MH_DYLIB, MachoKind::Dylib),
            (MH_BUNDLE, MachoKind::Bundle),
        ] {
            let mut file = base(true);
            file.cpu = cpu;
            file.file_type = file_type;
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            let slice = one_slice(&report);
            assert_eq!((slice.machine, slice.kind), (machine, kind));
        }
    }
}

/// Programs, libraries and bundles are read. Every other file type is
/// recognised and not analysed, whatever its symbol table holds.
#[test]
fn tv7_other_file_types_are_recognised_and_not_analysed() {
    for file_type in [
        0, MH_OBJECT, 3, 4, 5, 7, 9, MH_DSYM, 0xb, 0xc, 0xd, 0xe, 0xff,
    ] {
        for wide in [false, true] {
            let mut file = base(wide);
            file.file_type = file_type;
            let report = analyze("x", &file.build().bytes);
            assert_eq!(report.format, Format::Macho);
            assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
            assert_eq!(found(&report), vec![]);
            assert_eq!(notes(&report), Vec::<&str>::new());
            assert_eq!(report.macho, None, "{file_type}");
            assert_bounded(&report);
        }
    }
    // A header-only executable is fully read and has no imports.
    let report = analyze("x", &macho(true, false));
    assert_full(&report);
    assert_eq!(notes(&report), vec!["no-imports"]);
    // Control: the same file as a program.
    assert_full(&analyze("x", &base(true).build().bytes));
}

#[test]
fn tv7_a_file_shorter_than_its_header_is_malformed() {
    for (wide, header) in [(false, 28), (true, 32)] {
        let image = base(wide).build();
        for len in 4..header {
            let report = analyze("x", &image.bytes[..len]);
            assert_eq!(report.format, Format::Macho);
            assert_state(&report, Analysis::None, Some(Reason::Malformed));
            assert_eq!(report.macho, None);
        }
    }
}

#[test]
fn tv7_truncated_files_never_panic_and_are_never_full() {
    for (wide, big) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut file = base(wide);
        file.big = big;
        let image = file.build();
        assert_full(&analyze("x", &image.bytes));
        // The end of the string table is the last byte the analyser needs.
        let needed = image.strings + image.strings_size;
        assert!(needed <= image.bytes.len());
        for len in 0..=image.bytes.len() {
            let report = analyze("x", &image.bytes[..len]);
            assert_bounded(&report);
            if len < 4 {
                assert_eq!(report.format, Format::Unknown, "{len}");
            } else if len < image.header_size {
                assert_state(&report, Analysis::None, Some(Reason::Malformed));
                assert_eq!(report.macho, None);
            } else if len < needed {
                assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
                assert!(report.macho.is_some());
                assert!(!has(&report, Note::NoImports), "{len}");
            } else {
                assert_full(&report);
                assert_eq!(found(&report), base_found());
            }
        }
    }
}

// ---------------------------------------------------------------- load commands

#[test]
fn tv7_a_load_command_that_does_not_fit_ends_the_walk_and_keeps_what_was_read() {
    // The commands of `base` are, in order: symbol table, libSystem, Security.
    let image = base(true).build();
    assert_eq!(image.commands.len(), 3);
    for size in [0u32, 4, 7, 0x7fff_ffff, u32::MAX] {
        // The first library command: no library is read, the symbols are.
        let mut damaged = image.clone();
        damaged.put32(image.library_commands[0] + 4, size);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), bare_found(), "{size}");
        assert_eq!(one_slice(&report).linked_libraries, 0);
        assert_eq!(one_slice(&report).imported_symbols, 4);
        assert_bounded(&report);
    }
    // The last command runs 8 bytes past the commands: libSystem is read and
    // Security is not, so its import has no library name.
    let mut damaged = image.clone();
    let last = image.library_commands[1];
    let size = u32::from_le_bytes(image.bytes[last + 4..last + 8].try_into().unwrap());
    damaged.put32(last + 4, size + 8);
    let report = analyze("x", &damaged.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    let mut expected = base_found();
    expected[0].2 = vec!["_SecItemCopyMatching"];
    assert_eq!(found(&report), expected);
    assert_eq!(one_slice(&report).linked_libraries, 1);
    // The symbol table command itself: nothing is read at all.
    let mut damaged = image.clone();
    damaged.put32(image.symtab_command + 4, 4);
    let report = analyze("x", &damaged.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert!(!has(&report, Note::NoImports));
    assert_eq!(
        one_slice(&report),
        MachoSlice {
            machine: Machine::Arm64,
            kind: MachoKind::Exe,
            linked_libraries: 0,
            imported_symbols: 0,
        }
    );
}

#[test]
fn tv7_a_command_size_or_count_past_the_file_is_malformed_not_a_panic() {
    let image = base(true).build();
    // `sizeofcmds` (the sixth header field) past the end of the file: the
    // commands that are there are still read.
    for size in [image.bytes.len() as u32, 0x7fff_ffff, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(20, size);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), base_found());
        assert_bounded(&report);
    }
    // No room for any command.
    for size in [0u32, 7] {
        let mut damaged = image.clone();
        damaged.put32(20, size);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), vec![]);
        assert!(!has(&report, Note::NoImports));
    }
    // A huge `ncmds` (the fifth field): the real commands are read, then the
    // walk runs out of command bytes.
    for count in [4u32, 10_000, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(16, count);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), base_found(), "{count}");
        assert_eq!(one_slice(&report).linked_libraries, 2);
        assert_bounded(&report);
    }
    // Fewer commands than are there: only those are read.
    let mut damaged = image.clone();
    damaged.put32(16, 2);
    let report = analyze("x", &damaged.bytes);
    assert_full(&report);
    assert_eq!(one_slice(&report).linked_libraries, 1);
    // No command at all: nothing was left unread, and nothing is listed.
    let mut damaged = image.clone();
    damaged.put32(16, 0);
    let report = analyze("x", &damaged.bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["no-imports"]);
}

/// The walk is linear in `sizeofcmds`, so many commands need no count cap.
#[test]
fn tv7_ten_thousand_load_commands_are_walked() {
    let mut file = base(true);
    file.extra_commands = vec![mach_command(LC_UUID, &[7u8; 16], false); 10_000];
    file.extra_commands.push(mach_command(
        LC_LOAD_DYLIB,
        &[
            &mach32(24, false)[..],
            &[0u8; 12],
            CF_NETWORK.as_bytes(),
            &[0],
        ]
        .concat(),
        false,
    ));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(one_slice(&report).linked_libraries, 3);
    let mut expected = base_found();
    expected[1] = ("network", 2, vec![CF_NETWORK, SYSTEM_CONNECT]);
    assert_eq!(found(&report), expected);
    assert_bounded(&report);
}

#[test]
fn tv7_a_library_name_that_cannot_be_read_keeps_its_ordinal() {
    let image = base(true).build();
    let command = image.library_commands[0];
    let size = u32::from_le_bytes(image.bytes[command + 4..command + 8].try_into().unwrap());
    // Security is library 2 and still names its import.
    let mut expected = base_found();
    expected[1].2 = vec!["_connect"];
    expected[2].2 = vec!["_posix_spawn"];
    // A name offset at or past the end of the command.
    for offset in [size, size + 1, 0x7fff_ffff, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(command + 8, offset);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), expected, "{offset}");
        assert_eq!(one_slice(&report).linked_libraries, 2);
        assert_bounded(&report);
    }
    // A name with no terminator before the end of the command.
    let mut damaged = image.clone();
    for byte in &mut damaged.bytes[command + 24..command + size as usize] {
        if *byte == 0 {
            *byte = b'x';
        }
    }
    let report = analyze("x", &damaged.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(found(&report), expected);
    // A name that starts inside the fixed fields is unreadable.
    let mut damaged = image.clone();
    damaged.put32(command + 8, 23);
    let report = analyze("x", &damaged.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(one_slice(&report).linked_libraries, 2);
    assert_eq!(ids(&report), ids(&analyze("x", &image.bytes)));
    // A command too short for its fixed fields.
    let mut file = base(true);
    file.extra_commands = vec![mach_command(LC_LOAD_DYLIB, &[0u8; 8], false)];
    let report = analyze("x", &file.build().bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(found(&report), base_found());
    assert_eq!(one_slice(&report).linked_libraries, 3);
}

// ---------------------------------------------------------------- symbol table

#[test]
fn tv7_only_undefined_external_entries_are_imports() {
    let mut file = MachO::importing(
        true,
        &[LIB_SYSTEM],
        mach_symbols(&[
            "_fork", "_connect", "_system", "_popen", "_socket", "_execv",
        ]),
    );
    file.defined = vec![b"_posix_spawn".to_vec(), b"_dlopen".to_vec()];
    let image = file.build();
    let kind = |index: usize| image.symbols + index * image.symbol_size + 4;
    let mut bytes = image.bytes.clone();
    // Undefined and not external.
    bytes[kind(0)] = 0x00;
    // A debugging entry.
    bytes[kind(1)] = 0x21;
    // Prebound undefined and external: an import.
    bytes[kind(2)] = 0x0d;
    // Indirect, and absolute.
    bytes[kind(3)] = 0x0b;
    bytes[kind(4)] = 0x03;
    let report = analyze("x", &bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![(
            "process-start",
            2,
            vec![
                "/usr/lib/libSystem.B.dylib!_execv",
                "/usr/lib/libSystem.B.dylib!_system"
            ]
        )]
    );
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(one_slice(&report).imported_symbols, 2);
    // Control: untouched, all six are imports and the two defined ones are not.
    let report = analyze("x", &image.bytes);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
    assert_eq!(one_slice(&report).imported_symbols, 6);
    assert!(!has(&report, Note::LoadsLibrariesAtRuntime));
}

#[test]
fn tv7_the_library_ordinal_names_the_library_only_in_a_two_level_image() {
    let libraries = [LIB_SYSTEM, SECURITY];
    let symbols = vec![
        mach_symbol("_connect", 2),
        // Self, past the last library, dynamic lookup and the main executable.
        mach_symbol("_fork", 0),
        mach_symbol("_system", 3),
        mach_symbol("_popen", 0xfe),
        mach_symbol("_execv", 0xff),
    ];
    let file = MachO::importing(true, &libraries, symbols.clone());
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            (
                "network",
                1,
                vec!["/System/Library/Frameworks/Security.framework/Versions/A/Security!_connect"]
            ),
            (
                "process-start",
                4,
                vec!["_execv", "_fork", "_popen", "_system"]
            ),
        ]
    );
    // A flat namespace image: the same bits are not an ordinal.
    let mut flat = MachO::importing(true, &libraries, symbols);
    flat.flags = 0;
    let report = analyze("x", &flat.build().bytes);
    assert_full(&report);
    assert_eq!(found(&report)[0], ("network", 1, vec!["_connect"]));
}

#[test]
fn tv7_a_symbol_table_outside_the_file_is_malformed_and_libraries_are_kept() {
    let file = MachO::importing(
        true,
        &[LIB_SYSTEM, CF_NETWORK],
        mach_symbols(&["_fork", "_printf"]),
    );
    let image = file.build();
    let len = image.bytes.len() as u32;
    let libraries_only = vec![("network", 1, vec![CF_NETWORK])];
    // `symoff` at or past the end of the file: no entry is read.
    for offset in [len, len + 1, 0x7fff_ffff, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(image.symtab_command + 8, offset);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), libraries_only, "{offset}");
        assert_eq!(one_slice(&report).linked_libraries, 2);
        assert!(!has(&report, Note::NoImports));
        assert_bounded(&report);
    }
    // `nsyms` past the end of the file: the entries that are there are read.
    for count in [1_000u32, 0x1000_0000, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(image.symtab_command + 12, count);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert!(ids(&report).contains(&"process-start"), "{count}");
        assert_bounded(&report);
    }
    // `stroff` past the end of the file: no name can be read.
    for offset in [len, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(image.symtab_command + 16, offset);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), libraries_only);
        assert_eq!(one_slice(&report).imported_symbols, 0);
    }
    // `strsize` past the end of the file: the names are still read.
    for size in [image.strings_size as u32 + 64, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(image.symtab_command + 20, size);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["network", "process-start"]);
        assert_eq!(one_slice(&report).imported_symbols, 2);
    }
    // One name offset outside the string table: that entry only.
    for offset in [image.strings_size as u32, u32::MAX] {
        let mut damaged = image.clone();
        damaged.put32(image.symbols, offset);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), libraries_only);
        assert_eq!(one_slice(&report).imported_symbols, 1);
    }
    // A command too short for its fields.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_fork"]));
    file.extra_commands = vec![mach_command(LC_SYMTAB, &[0u8; 8], false)];
    let report = analyze("x", &file.build().bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
}

#[test]
fn tv7_a_string_table_without_a_terminator_is_malformed() {
    let file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_fork", "_connect"]));
    let image = file.build();
    // The table ends one byte early, on the last name's terminator.
    let mut damaged = image.clone();
    damaged.put32(image.symtab_command + 20, image.strings_size as u32 - 1);
    let report = analyze("x", &damaged.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(one_slice(&report).imported_symbols, 1);
    // The same with the file cut there.
    let cut = image.strings + image.strings_size - 1;
    let report = analyze("x", &image.bytes[..cut]);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    // The terminator overwritten: the name runs into nothing.
    let mut damaged = image.clone();
    damaged.bytes[cut] = b'x';
    let report = analyze("x", &damaged.bytes[..cut + 1]);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_bounded(&report);
    // Control.
    let report = analyze("x", &image.bytes);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
}

#[test]
fn tv7_the_name_scan_ends_at_4096_bytes_and_a_name_is_cut_at_256() {
    let long = |length: usize| format!("_{}", "a".repeat(length - 1));
    // 4,095 name bytes: the terminator is the last byte searched.
    let symbols = mach_symbols(&[&long(4_095), "_connect"]);
    let report = analyze(
        "x",
        &MachO::importing(true, &[LIB_SYSTEM], symbols).build().bytes,
    );
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(one_slice(&report).imported_symbols, 2);
    // 4,096 name bytes: no terminator is found; the walk goes on.
    let symbols = mach_symbols(&[&long(4_096), "_connect"]);
    let report = analyze(
        "x",
        &MachO::importing(true, &[LIB_SYSTEM], symbols).build().bytes,
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(one_slice(&report).imported_symbols, 1);
    // Two names that agree on their first 256 bytes are one import, and a row
    // followed by more bytes past the cut never matches.
    let padded = format!("_connect{}", "x".repeat(300));
    let symbols = mach_symbols(&[&long(300), &long(301), &padded, "_fork"]);
    let report = analyze(
        "x",
        &MachO::importing(true, &[LIB_SYSTEM], symbols).build().bytes,
    );
    assert_full(&report);
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(one_slice(&report).imported_symbols, 3);
    assert_bounded(&report);
}

// ---------------------------------------------------------------- bounds

#[test]
fn tv7_a_16385th_symbol_is_bounds_and_earlier_imports_are_kept() {
    let names: Vec<String> = (0..16_383).map(|n| format!("_f{n}")).collect();
    let mut symbols: Vec<MachSymbol> = names.iter().map(|name| mach_symbol(name, 1)).collect();
    symbols.push(mach_symbol("_fork", 1));
    // Exactly at the bound.
    let report = analyze(
        "x",
        &MachO::importing(true, &[LIB_SYSTEM], symbols.clone())
            .build()
            .bytes,
    );
    assert_full(&report);
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(one_slice(&report).imported_symbols, 16_384);
    // One more: it is not read.
    symbols.push(mach_symbol("_connect", 1));
    let report = analyze(
        "x",
        &MachO::importing(true, &[LIB_SYSTEM], symbols.clone())
            .build()
            .bytes,
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(one_slice(&report).imported_symbols, 16_384);
    assert_bounded(&report);
    // The same through chained fixups and through a bind stream.
    for source in 1..=5 {
        let control = analyze(
            "x",
            &importing_through(source, true, symbols[..16_384].to_vec())
                .build()
                .bytes,
        );
        assert_full(&control);
        assert_eq!(one_slice(&control).imported_symbols, 16_384);
        let report = analyze(
            "x",
            &importing_through(source, true, symbols.clone())
                .build()
                .bytes,
        );
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(ids(&report), vec!["process-start"], "{source}");
        assert_eq!(one_slice(&report).imported_symbols, 16_384);
        assert_bounded(&report);
    }
}

#[test]
fn tv7_the_symbol_bound_is_separate_for_the_table_and_the_binding_data() {
    let limits = Limits {
        max_imported_functions: 3,
        ..Limits::default()
    };
    let three = mach_symbols(&["_printf", "_puts", "_connect"]);
    let four = mach_symbols(&["_printf", "_puts", "_exit", "_connect"]);
    // Three in the table and the same three in the chained fixups.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], three.clone());
    file.chained = Some((1, three.clone()));
    let report = analyze_with("x", &file.build().bytes, &limits);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(one_slice(&report).imported_symbols, 3);
    // A fourth in the table only, then in the chained fixups only: the other
    // source still shows it.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], four.clone());
    file.chained = Some((1, three.clone()));
    let report = analyze_with("x", &file.build().bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    let mut file = MachO::importing(true, &[LIB_SYSTEM], three);
    file.chained = Some((1, four.clone()));
    let report = analyze_with("x", &file.build().bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    // In neither: it is not seen.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], four.clone());
    file.chained = Some((1, four));
    let report = analyze_with("x", &file.build().bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![]);
    assert_eq!(one_slice(&report).imported_symbols, 3);
}

/// One symbol bound at many addresses is read once.
#[test]
fn tv7_a_symbol_bound_many_times_counts_once() {
    let mut stream = vec![0x11, 0x40];
    stream.extend(b"_connect\0");
    stream.push(0x51);
    for _ in 0..500 {
        stream.extend([0x72, 0x08, 0x90]);
    }
    stream.push(0x00);
    let mut file = MachO::importing(true, &[LIB_SYSTEM], Vec::new());
    file.binds = Some([stream, Vec::new(), Vec::new()]);
    let limits = Limits {
        max_imported_functions: 1,
        ..Limits::default()
    };
    let report = analyze_with("x", &file.build().bytes, &limits);
    assert_full(&report);
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    assert_eq!(one_slice(&report).imported_symbols, 1);
}

#[test]
fn tv7_a_513th_library_is_bounds_and_the_bound_covers_every_slice() {
    let mut names: Vec<String> = (0..512).map(|n| format!("@rpath/lib{n}.dylib")).collect();
    let listed: Vec<&str> = names.iter().map(String::as_str).collect();
    let report = analyze(
        "x",
        &MachO::importing(true, &listed, mach_symbols(&["_fork"]))
            .build()
            .bytes,
    );
    assert_full(&report);
    assert_eq!(one_slice(&report).linked_libraries, 512);
    names.push(CF_NETWORK.to_owned());
    let listed: Vec<&str> = names.iter().map(String::as_str).collect();
    let report = analyze(
        "x",
        &MachO::importing(true, &listed, mach_symbols(&["_fork"]))
            .build()
            .bytes,
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(one_slice(&report).linked_libraries, 512);
    assert_bounded(&report);
    // Two slices with two libraries each, and room for three.
    let limits = Limits {
        max_imported_dlls: 3,
        ..Limits::default()
    };
    let slice = MachO::importing(true, &[LIB_SYSTEM, CF_NETWORK], Vec::new())
        .build()
        .bytes;
    let (fat, _) = fat_of(&[(CPU_ARM64, &slice), (CPU_X86_64, &slice)]);
    let report = analyze_with("x", &fat, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    let libraries: Vec<u64> = info(&report)
        .slices
        .iter()
        .map(|slice| slice.linked_libraries)
        .collect();
    assert_eq!(libraries, vec![2, 1]);
    assert_full(&analyze("x", &fat));
}

/// Two more `LC_SYMTAB` commands that name the same table: the table is
/// larger than half the file, so the walks stop at one pass over the file.
#[test]
fn tv7_tables_are_walked_for_at_most_the_size_of_the_file() {
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_connect"]));
    file.defined = (0..1_000).map(|n| format!("_d{n}").into_bytes()).collect();
    file.extra_commands = vec![mach_command(LC_SYMTAB, &[0u8; 16], false); 2];
    let mut image = file.build();
    assert_full(&analyze("x", &image.bytes));
    let table = 16 * 1_001;
    assert!(2 * table > image.bytes.len() && 3 * table > image.bytes.len());
    let real = image.bytes[image.symtab_command..image.symtab_command + 24].to_vec();
    for index in [image.commands.len() - 2, image.commands.len() - 1] {
        let at = image.commands[index];
        image.bytes[at..at + 24].copy_from_slice(&real);
    }
    let report = analyze("x", &image.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    assert_bounded(&report);
}

// ---------------------------------------------------------------- chained fixups

#[test]
fn tv7_imports_that_are_only_in_the_chained_fixups_are_read() {
    let symbols = vec![
        mach_symbol("_connect", 1),
        mach_symbol("_posix_spawn", 1),
        mach_symbol("_printf", 1),
        mach_symbol("_SecItemCopyMatching", 2),
    ];
    for format in [1, 2, 3] {
        for wide in [false, true] {
            // No symbol table at all.
            let mut file = MachO::importing(wide, &[LIB_SYSTEM, SECURITY], Vec::new());
            file.symtab = false;
            file.chained = Some((format, symbols.clone()));
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            assert_eq!(found(&report), base_found(), "{format} {wide}");
            assert_eq!(notes(&report), Vec::<&str>::new());
            assert_eq!(one_slice(&report).imported_symbols, 4);
            assert_bounded(&report);
        }
        // A symbol table that lists only a harmless import.
        let mut file = MachO::importing(true, &[LIB_SYSTEM, SECURITY], mach_symbols(&["_printf"]));
        file.chained = Some((format, symbols.clone()));
        let report = analyze("x", &file.build().bytes);
        assert_full(&report);
        assert_eq!(found(&report), base_found());
        assert_eq!(one_slice(&report).imported_symbols, 4);
    }
    // The same import in both places is one import and one evidence entry.
    let mut file = base(true);
    file.chained = Some((1, symbols));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(found(&report), base_found());
    assert_eq!(one_slice(&report).imported_symbols, 4);
}

#[test]
fn tv7_special_chained_ordinals_name_no_library() {
    // Past the last library, and the special values of each import format.
    for (format, ordinals) in [
        (1, [0u16, 2, 0xf1, 0xfe, 0xff]),
        (2, [0, 2, 0xf1, 0xfd, 0xff]),
        (3, [0, 2, 0xfff1, 0xfffe, 0xffff]),
    ] {
        for ordinal in ordinals {
            let file = importing_through(format, true, vec![mach_symbol("_connect", ordinal)]);
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            assert_eq!(
                found(&report),
                vec![("network", 1, vec!["_connect"])],
                "{format} {ordinal}"
            );
        }
        let file = importing_through(format, true, vec![mach_symbol("_connect", 1)]);
        let report = analyze("x", &file.build().bytes);
        assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    }
    // A 16-bit ordinal reaches a library past the 255th.
    let names: Vec<String> = (0..300).map(|n| format!("@rpath/lib{n}.dylib")).collect();
    let listed: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut file = MachO::importing(true, &listed, Vec::new());
    file.symtab = false;
    file.chained = Some((3, vec![mach_symbol("_connect", 300)]));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![("network", 1, vec!["@rpath/lib299.dylib!_connect"])]
    );
}

#[test]
fn tv7_chained_fixups_that_cannot_be_read_are_never_full() {
    let symbols = mach_symbols(&["_fork", "_connect"]);
    let image = importing_through(1, true, symbols.clone()).build();
    let report = analyze("x", &image.bytes);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
    let header = image.chained;
    let patched = |at: usize, value: u32| {
        let mut damaged = image.clone();
        damaged.put32(at, value);
        analyze("x", &damaged.bytes)
    };
    // Another version, an unknown import format, compressed symbol strings.
    for (field, value) in [(0, 1), (20, 0), (20, 4), (20, u32::MAX), (24, 1)] {
        let report = patched(header + field, value);
        assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
        assert_eq!(found(&report), vec![], "{field} {value}");
        assert!(!has(&report, Note::NoImports));
        assert_bounded(&report);
    }
    // The data, the imports table or the symbol strings outside the file or
    // the data.
    let len = image.bytes.len() as u32;
    for (at, value) in [
        (image.chained_command + 8, len),
        (image.chained_command + 8, u32::MAX),
        (image.chained_command + 12, image.chained_size as u32 + 64),
        (image.chained_command + 12, u32::MAX),
        (image.chained_command + 12, 27),
        (header + 8, image.chained_size as u32),
        (header + 8, u32::MAX),
        (header + 12, image.chained_size as u32),
        (header + 12, u32::MAX),
    ] {
        let report = patched(at, value);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), vec![], "{at} {value}");
        assert_bounded(&report);
    }
    // More imports declared than the data holds: those that are there are read.
    for count in [3u32, 0x1000_0000, u32::MAX] {
        let report = patched(header + 16, count);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert!(ids(&report).contains(&"process-start"), "{count}");
        assert_bounded(&report);
    }
    // One name outside the strings: that import only. The name offset is the
    // high 23 bits of the import.
    let report = patched(header + 32, 1 | (0x7f_ffff << 9));
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["network"]);
    // The last name without its terminator.
    let report = patched(image.chained_command + 12, image.chained_size as u32 - 1);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    // A command too short for its fields.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_fork"]));
    file.extra_commands = vec![mach_command(LC_DYLD_CHAINED_FIXUPS, &[], false)];
    let report = analyze("x", &file.build().bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    // A big-endian file: the bit fields are not read.
    let mut file = importing_through(1, true, symbols);
    file.big = true;
    let report = analyze("x", &file.build().bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
    assert_eq!(found(&report), vec![]);
}

// ---------------------------------------------------------------- bind streams

#[test]
fn tv7_imports_that_are_only_in_the_bind_streams_are_read() {
    for wide in [false, true] {
        for big in [false, true] {
            let mut weak = vec![0x40];
            weak.extend(b"_popen\0");
            weak.extend([0x51, 0x72, 0x00, 0x90, 0x00]);
            let mut file = MachO::importing(wide, &[LIB_SYSTEM, SECURITY], Vec::new());
            file.big = big;
            file.symtab = false;
            file.binds = Some([
                bind_opcodes(&[
                    mach_symbol("_connect", 1),
                    mach_symbol("_SecItemCopyMatching", 2),
                ]),
                weak,
                lazy_bind_opcodes(&[mach_symbol("_posix_spawn", 1), mach_symbol("_printf", 1)]),
            ]);
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            let mut expected = base_found();
            // The weak stream names no library.
            expected[2] = (
                "process-start",
                2,
                vec!["/usr/lib/libSystem.B.dylib!_posix_spawn", "_popen"],
            );
            assert_eq!(found(&report), expected, "{wide} {big}");
            assert_eq!(one_slice(&report).imported_symbols, 5);
            assert_bounded(&report);
        }
    }
    // A symbol table that lists only a harmless import, and `LC_DYLD_INFO`
    // without the bit that makes it required.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
    file.binds = Some([
        bind_opcodes(&mach_symbols(&["_connect"])),
        Vec::new(),
        Vec::new(),
    ]);
    let mut image = file.build();
    assert_eq!(
        found(&analyze("x", &image.bytes)),
        vec![("network", 1, vec![SYSTEM_CONNECT])]
    );
    image.put32(image.dyld_info_command, LC_DYLD_INFO);
    let report = analyze("x", &image.bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    assert_eq!(one_slice(&report).imported_symbols, 2);
}

#[test]
fn tv7_bind_opcodes_with_operands_are_stepped_over() {
    let mut stream = vec![0x11, 0x40];
    stream.extend(b"_puts\0");
    // Set type, set segment and offset, set addend (two bytes), add address,
    // do bind and add an address.
    stream.extend([0x51, 0x72, 0x00, 0x60, 0x85, 0x01, 0x80, 0x08, 0xa0, 0x10]);
    stream.push(0x40);
    stream.extend(b"_connect\0");
    // Do bind and add a scaled address.
    stream.push(0xb2);
    stream.push(0x40);
    stream.extend(b"_fork\0");
    // Do bind several times, skipping.
    stream.extend([0xc0, 0x02, 0x08]);
    // Threaded: set the ordinal table size, a bind, apply.
    stream.extend([0xd0, 0x04, 0x40]);
    stream.extend(b"_system\0");
    stream.extend([0x90, 0xd1, 0x00]);
    let with = |stream: Vec<u8>, libraries: &[&str]| {
        let mut file = MachO::importing(true, libraries, Vec::new());
        file.symtab = false;
        file.binds = Some([stream, Vec::new(), Vec::new()]);
        analyze("x", &file.build().bytes)
    };
    let report = with(stream, &[LIB_SYSTEM]);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec![SYSTEM_CONNECT]),
            (
                "process-start",
                2,
                vec![
                    "/usr/lib/libSystem.B.dylib!_fork",
                    "/usr/lib/libSystem.B.dylib!_system"
                ]
            ),
        ]
    );
    assert_eq!(one_slice(&report).imported_symbols, 4);

    // A library ordinal as a ULEB128 value, and the special ordinals.
    let names: Vec<String> = (0..200).map(|n| format!("@rpath/lib{n}.dylib")).collect();
    let listed: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut stream = vec![0x20];
    stream.extend(uleb(200));
    stream.push(0x40);
    stream.extend(b"_connect\0");
    stream.push(0x90);
    // Flat lookup.
    stream.extend([0x3e, 0x40]);
    stream.extend(b"_fork\0");
    stream.push(0x90);
    // The same symbol from another library is another entry.
    stream.extend([0x12, 0x90, 0x00]);
    let report = with(stream, &listed);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["@rpath/lib199.dylib!_connect"]),
            ("process-start", 2, vec!["@rpath/lib1.dylib!_fork", "_fork"]),
        ]
    );
    assert_eq!(one_slice(&report).imported_symbols, 2);

    // A symbol that is named and never bound (a weak definition) is not an
    // import; `DONE` between entries does not end the walk.
    let mut stream = vec![0x11, 0x48];
    stream.extend(b"_system\0");
    stream.extend([0x00, 0x00, 0x40]);
    stream.extend(b"_connect\0");
    stream.extend([0x90, 0x00]);
    let report = with(stream, &[LIB_SYSTEM]);
    assert_full(&report);
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    assert_eq!(one_slice(&report).imported_symbols, 1);
}

#[test]
fn tv7_a_bind_stream_that_cannot_be_read_is_malformed_and_keeps_earlier_binds() {
    let good = bind_opcodes(&mach_symbols(&["_fork"]));
    let analysed = |tail: &[u8]| {
        let mut stream = good.clone();
        // Drop the final `DONE`, then add the tail.
        stream.pop();
        stream.extend(tail);
        let mut file = MachO::importing(true, &[LIB_SYSTEM], Vec::new());
        file.symtab = false;
        file.binds = Some([stream, Vec::new(), Vec::new()]);
        analyze("x", &file.build().bytes)
    };
    let mut unterminated = vec![0x40];
    unterminated.extend(b"_connect");
    let mut endless = vec![0x72];
    endless.extend([0xff; 11]);
    for tail in [
        // Unknown opcodes and an unknown threaded sub-opcode.
        &[0xe0][..],
        &[0xf5],
        &[0xd2],
        &[0xdf],
        // A symbol with no terminator, a value that ends early, one that never ends.
        &unterminated,
        &[0x20],
        &[0x72, 0x80],
        &[0xc0, 0x01],
        &endless,
    ] {
        let report = analysed(tail);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["process-start"], "{tail:?}");
        assert!(!has(&report, Note::NoImports));
        assert_bounded(&report);
    }
    // What follows the bad opcode is not read.
    let mut tail = vec![0xe0, 0x40];
    tail.extend(b"_connect\0");
    tail.push(0x90);
    assert_eq!(ids(&analysed(&tail)), vec!["process-start"]);
    // Control: the same tail without the bad opcode.
    let report = analysed(&tail[1..]);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);

    // A stream that starts or ends outside the file.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], Vec::new());
    file.symtab = false;
    file.binds = Some([good.clone(), Vec::new(), Vec::new()]);
    let image = file.build();
    let len = image.bytes.len() as u32;
    for (field, value, kept) in [
        (16, len, false),
        (16, u32::MAX, false),
        (20, len, true),
        (20, u32::MAX, true),
    ] {
        let mut damaged = image.clone();
        damaged.put32(image.dyld_info_command + field, value);
        let report = analyze("x", &damaged.bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report).contains(&"process-start"), kept, "{field}");
        assert_bounded(&report);
    }
    // A command too short for its fields.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_fork"]));
    file.extra_commands = vec![mach_command(LC_DYLD_INFO_ONLY, &[0u8; 32], false)];
    let report = analyze("x", &file.build().bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
}

// ---------------------------------------------------------------- fat files

#[test]
fn tv7_a_fat_file_reports_every_slice() {
    let arm = macho_importing(true, LIB_SYSTEM, &["_connect", "_printf"]);
    let mut intel = MachO::importing(
        true,
        &[LIB_SYSTEM, SECURITY],
        mach_symbols(&["_connect", "_fork", "_dlopen"]),
    );
    intel.cpu = CPU_X86_64;
    intel.file_type = MH_DYLIB;
    let intel = intel.build().bytes;
    let mut old = MachO::importing(false, &[LIB_SYSTEM], mach_symbols(&["_connect$UNIX2003"]));
    old.big = true;
    old.cpu = CPU_POWERPC;
    let old = old.build().bytes;
    let (bytes, _) = fat_of(&[(CPU_ARM64, &arm), (CPU_X86_64, &intel), (CPU_POWERPC, &old)]);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Macho);
    assert_full(&report);
    // The same import in two slices is one entry.
    assert_eq!(
        found(&report),
        vec![
            (
                "network",
                2,
                vec![
                    SYSTEM_CONNECT,
                    "/usr/lib/libSystem.B.dylib!_connect$UNIX2003"
                ]
            ),
            ("process-start", 1, vec!["/usr/lib/libSystem.B.dylib!_fork"]),
        ]
    );
    assert_eq!(notes(&report), vec!["loads-libraries-at-runtime"]);
    let slice = |machine, kind, linked_libraries, imported_symbols| MachoSlice {
        machine,
        kind,
        linked_libraries,
        imported_symbols,
    };
    assert_eq!(
        report.macho,
        Some(MachoInfo {
            fat: true,
            slices: vec![
                slice(Machine::Arm64, MachoKind::Exe, 1, 2),
                slice(Machine::X64, MachoKind::Dylib, 2, 3),
                slice(Machine::Other, MachoKind::Exe, 1, 1),
            ],
        })
    );
    assert_bounded(&report);
    // One slice is still a fat file.
    let (bytes, _) = fat_of(&[(CPU_ARM64, &arm)]);
    let report = analyze("x", &bytes);
    assert_full(&report);
    assert_eq!(
        report.macho,
        Some(MachoInfo {
            fat: true,
            slices: vec![slice(Machine::Arm64, MachoKind::Exe, 1, 2)],
        })
    );
    // A slice with no import sets the note even when another slice has some.
    let empty = MachO::importing(true, &[LIB_SYSTEM], Vec::new())
        .build()
        .bytes;
    let (bytes, _) = fat_of(&[(CPU_ARM64, &arm), (CPU_X86_64, &empty)]);
    let report = analyze("x", &bytes);
    assert_full(&report);
    assert_eq!(notes(&report), vec!["no-imports"]);
    assert_eq!(ids(&report), vec!["network"]);
}

#[test]
fn tv7_a_hostile_architecture_count_or_table_is_bounded() {
    let arm = macho_importing(true, LIB_SYSTEM, &["_connect"]);
    let intel = macho_importing(true, LIB_SYSTEM, &["_fork"]);
    let (bytes, offsets) = fat_of(&[(CPU_ARM64, &arm), (CPU_X86_64, &intel)]);
    assert_full(&analyze("x", &bytes));
    // No architecture.
    for empty in [fat_macho(0), {
        let mut none = bytes.clone();
        none[4..8].copy_from_slice(&0u32.to_be_bytes());
        none
    }] {
        let report = analyze("x", &empty);
        assert_eq!(report.format, Format::Macho);
        assert_state(&report, Analysis::None, Some(Reason::Malformed));
        assert_eq!(report.macho, None);
        assert_bounded(&report);
    }
    // More architectures than the table holds: the entries after the second
    // are slice bytes, read as offsets that lead nowhere.
    for count in [3u32, 44] {
        let mut more = bytes.clone();
        more[4..8].copy_from_slice(&count.to_be_bytes());
        let report = analyze("x", &more);
        assert_eq!(report.format, Format::Macho);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["network", "process-start"], "{count}");
        assert_eq!(info(&report).slices.len(), 2);
        assert_bounded(&report);
    }
    // A table that the file ends inside.
    for count in [2u32, 44] {
        let report = analyze("x", &fat_macho(count));
        assert_eq!(report.format, Format::Macho);
        assert_state(&report, Analysis::None, Some(Reason::Malformed));
        assert_eq!(report.macho, None);
    }
    let cut = &bytes[..8 + 20 + 10];
    assert_state(&analyze("x", cut), Analysis::None, Some(Reason::Malformed));
    // 45 or more is a class file by the format rule, never a fat file.
    let mut class = bytes.clone();
    class[4..8].copy_from_slice(&45u32.to_be_bytes());
    assert_eq!(analyze("x", &class).format, Format::Class);

    // A slice outside the file: the other slice is kept.
    let len = bytes.len() as u32;
    for (field, value) in [
        (8, len),
        (8, u32::MAX),
        (12, len),
        (12, u32::MAX),
        (8, offsets[0] as u32 + 1),
    ] {
        let mut damaged = bytes.clone();
        damaged[8 + field..8 + field + 4].copy_from_slice(&value.to_be_bytes());
        let report = analyze("x", &damaged);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["process-start"], "{field} {value}");
        assert_eq!(info(&report).slices.len(), 1);
        assert_bounded(&report);
    }
    // A slice cut short reads what it holds.
    let mut damaged = bytes.clone();
    damaged[8 + 12..8 + 16].copy_from_slice(&40u32.to_be_bytes());
    let report = analyze("x", &damaged);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(info(&report).slices.len(), 2);
    assert_eq!(ids(&report), vec!["process-start"]);
}

#[test]
fn tv7_a_slice_that_is_not_a_thin_mach_o_is_not_read() {
    let arm = macho_importing(true, LIB_SYSTEM, &["_connect"]);
    let (inner, _) = fat_of(&[(CPU_ARM64, &arm)]);
    let mut object = MachO::importing(true, &[], mach_symbols(&["_fork"]));
    object.file_type = MH_OBJECT;
    let object = object.build().bytes;
    let mut library = b"!<arch>\n".to_vec();
    library.extend([b' '; 60]);
    for (other, reason) in [
        // A static library and an object file: known kinds that are not read.
        (library.as_slice(), Reason::FormatNotAnalysed),
        (object.as_slice(), Reason::FormatNotAnalysed),
        // A fat file inside a fat file, other bytes, a bare magic, nothing.
        (inner.as_slice(), Reason::Malformed),
        (
            &b"plain text, long enough to hold a header if it were one"[..],
            Reason::Malformed,
        ),
        (&[0xcf, 0xfa, 0xed, 0xfe][..], Reason::Malformed),
        (&[][..], Reason::Malformed),
    ] {
        let (bytes, _) = fat_of(&[(CPU_ARM64, &arm), (CPU_X86_64, other)]);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(reason));
        assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
        assert_eq!(info(&report).slices.len(), 1);
        assert_bounded(&report);
        // Alone, nothing is read.
        let (bytes, _) = fat_of(&[(CPU_X86_64, other)]);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::None, Some(reason));
        assert_eq!(report.macho, None);
        assert_eq!(found(&report), vec![]);
        assert_bounded(&report);
    }
}

/// 44 architectures that all name the same slice: the symbol table is walked
/// for at most the size of the file, not 44 times.
#[test]
fn tv7_overlapping_slices_are_bounded_by_the_size_of_the_file() {
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_connect"]));
    file.defined = (0..400).map(|n| format!("_d{n}").into_bytes()).collect();
    let slice = file.build().bytes;
    let data_at = 8 + 20 * 44usize;
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe];
    bytes.extend(44u32.to_be_bytes());
    for _ in 0..44 {
        for value in [CPU_ARM64, 0, data_at as u32, slice.len() as u32, 0] {
            bytes.extend(value.to_be_bytes());
        }
    }
    bytes.extend(&slice);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Macho);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    let info = info(&report);
    assert_eq!(info.slices.len(), 44);
    // The first slice was read whole; the last had no budget left.
    assert_eq!(info.slices[0].imported_symbols, 1);
    assert_eq!(info.slices[43].imported_symbols, 0);
    assert_bounded(&report);
    // Control: two such entries fit the budget.
    let (two, _) = fat_of(&[(CPU_ARM64, &slice), (CPU_ARM64, &slice)]);
    assert_full(&analyze("x", &two));
}

// ---------------------------------------------------------------- tables

/// The accepted names, written out here and not taken from the tables.
fn expected_symbols() -> Vec<(&'static str, Capability)> {
    let mut names = Vec::new();
    let mut add = |capability: Capability, list: &[&'static str]| {
        names.extend(list.iter().map(|name| (*name, capability)));
    };
    add(
        Capability::Network,
        &[
            "socket",
            "connect",
            "connectx",
            "bind",
            "listen",
            "accept",
            "send",
            "sendto",
            "sendmsg",
            "recv",
            "recvfrom",
            "recvmsg",
            "getaddrinfo",
            "getnameinfo",
            "gethostbyname",
            "gethostbyname2",
            "gethostbyaddr",
            "DNSServiceBrowse",
            "DNSServiceGetAddrInfo",
            "DNSServiceQueryRecord",
            "DNSServiceRegister",
            "DNSServiceResolve",
            "CFSocketCreate",
            "CFSocketCreateConnectedToSocketSignature",
            "CFSocketCreateWithSocketSignature",
            "CFStreamCreatePairWithSocketToHost",
            "OBJC_CLASS_$_NSURLConnection",
            "OBJC_CLASS_$_NSURLSession",
        ],
    );
    add(
        Capability::ProcessStart,
        &[
            "posix_spawn",
            "posix_spawnp",
            "execl",
            "execle",
            "execlp",
            "execv",
            "execve",
            "execvp",
            "execvP",
            "fork",
            "vfork",
            "forkpty",
            "system",
            "popen",
            "OBJC_CLASS_$_NSTask",
            "LSOpenCFURLRef",
            "LSOpenFromURLSpec",
        ],
    );
    add(
        Capability::ProcessInjection,
        &[
            "task_for_pid",
            "mach_vm_read",
            "mach_vm_read_overwrite",
            "mach_vm_write",
            "vm_read",
            "vm_read_overwrite",
            "vm_write",
            "thread_create_running",
            "thread_set_state",
        ],
    );
    add(
        Capability::KeychainRead,
        &[
            "SecItemCopyMatching",
            "SecKeychainFindGenericPassword",
            "SecKeychainFindInternetPassword",
            "SecKeychainItemCopyAttributesAndData",
            "SecKeychainItemCopyContent",
            "SecKeychainSearchCopyNext",
        ],
    );
    names
}

const EXPECTED_LOADERS: [&str; 11] = [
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
const EXPECTED_REFLECTION: [&str; 4] = [
    "objc_getClass",
    "objc_getRequiredClass",
    "objc_lookUpClass",
    "NSClassFromString",
];
const EXPECTED_LIBRARIES: [&str; 5] =
    ["cfnetwork", "network", "libnetwork", "libcurl", "libresolv"];

#[test]
fn tv7_the_tables_are_exactly_the_documented_names() {
    let sorted = |mut names: Vec<(&'static str, Capability)>| {
        names.sort();
        names
    };
    assert_eq!(sorted(MACHO_SYMBOLS.to_vec()), sorted(expected_symbols()));
    assert_eq!(MACHO_SYMBOLS.len(), 60);
    let sorted = |mut names: Vec<&'static str>| {
        names.sort_unstable();
        names
    };
    assert_eq!(
        sorted(MACHO_RUNTIME_LOADERS.to_vec()),
        sorted(EXPECTED_LOADERS.to_vec())
    );
    assert_eq!(
        sorted(MACHO_REFLECTION.to_vec()),
        sorted(EXPECTED_REFLECTION.to_vec())
    );
    // Every library row gives `network`: libSystem is not a row.
    let libraries: Vec<&str> = MACHO_LIBRARIES.iter().map(|(name, _)| *name).collect();
    assert_eq!(sorted(libraries), sorted(EXPECTED_LIBRARIES.to_vec()));
    assert!(
        MACHO_LIBRARIES
            .iter()
            .all(|(_, capability)| *capability == Capability::Network)
    );
    // Capabilities with no Mach-O row.
    for absent in [
        Capability::DynamicCode,
        Capability::NativeLibrary,
        Capability::RegistryWrite,
        Capability::ServiceControl,
    ] {
        assert!(MACHO_SYMBOLS.iter().all(|(_, found)| *found != absent));
    }
}

#[test]
fn tv7_every_accepted_symbol_gives_its_capability_from_every_source() {
    for (name, capability) in expected_symbols() {
        let symbol = format!("_{name}");
        let entry = format!("{LIB_SYSTEM}!{symbol}");
        for source in 0..=5 {
            for wide in [false, true] {
                let file = importing_through(source, wide, mach_symbols(&[&symbol, "_printf"]));
                let report = analyze("x", &file.build().bytes);
                assert_full(&report);
                assert_eq!(
                    found(&report),
                    vec![(capability.id(), 1, vec![entry.as_str()])],
                    "{name} from {source}"
                );
                assert_eq!(notes(&report), Vec::<&str>::new());
            }
            // Without the underscore it is not that function.
            let file = importing_through(source, true, mach_symbols(&[name]));
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            assert_eq!(found(&report), vec![], "{name} from {source}");
        }
    }
}

#[test]
fn tv7_a_variant_suffix_matches_the_function_it_belongs_to() {
    let cases = [
        ("_connect$UNIX2003", Some("network")),
        ("_accept$NOCANCEL", Some("network")),
        ("_recvfrom$NOCANCEL$UNIX2003", Some("network")),
        ("_system$UNIX2003", Some("process-start")),
        ("_fork$", Some("process-start")),
        // The whole name is a row, so its stem is never tried.
        ("_OBJC_CLASS_$_NSTask", Some("process-start")),
        ("_OBJC_CLASS_$_NSURLSession", Some("network")),
        ("_OBJC_CLASS_$_NSTaskHelper", None),
        ("_OBJC_CLASS_$_NSString", None),
        ("_OBJC_METACLASS_$_NSTask", None),
        // Only the part before the first `$` is tried, and only once.
        ("_x$connect", None),
        ("_$connect", None),
        ("_connectx$y", Some("network")),
        ("_connecty$z", None),
        ("connect$UNIX2003", None),
    ];
    for (symbol, expected) in cases {
        for source in [0, 1, 4] {
            let file = importing_through(source, true, mach_symbols(&[symbol]));
            let report = analyze("x", &file.build().bytes);
            assert_full(&report);
            let expected: Vec<&str> = expected.into_iter().collect();
            assert_eq!(ids(&report), expected, "{symbol} from {source}");
            if let Some(found) = report.capabilities.first() {
                assert_eq!(found.evidence, vec![format!("{LIB_SYSTEM}!{symbol}")]);
            }
        }
    }
}

#[test]
fn tv7_every_library_row_matches_in_every_form_and_load_command() {
    for row in EXPECTED_LIBRARIES {
        let proper = match row {
            "cfnetwork" => "CFNetwork",
            "network" => "Network",
            other => other,
        };
        let forms = [
            format!("/System/Library/Frameworks/{proper}.framework/Versions/A/{proper}"),
            format!("/usr/lib/{proper}.4.dylib"),
            format!("@rpath/{proper}.dylib"),
            proper.to_owned(),
            proper.to_ascii_uppercase(),
            format!("/USR/LIB/{}.DYLIB", proper.to_ascii_uppercase()),
        ];
        for form in &forms {
            for command in [
                LC_LOAD_DYLIB,
                LC_LOAD_WEAK_DYLIB,
                LC_REEXPORT_DYLIB,
                LC_LAZY_LOAD_DYLIB,
                LC_LOAD_UPWARD_DYLIB,
            ] {
                let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
                file.libraries.push((command, form.as_bytes().to_vec()));
                let report = analyze("x", &file.build().bytes);
                assert_full(&report);
                // Evidence keeps the recorded name unchanged.
                assert_eq!(
                    found(&report),
                    vec![("network", 1, vec![form.as_str()])],
                    "{form} {command:#x}"
                );
                assert_eq!(
                    has(&report, Note::DelayImports),
                    command == LC_LAZY_LOAD_DYLIB
                );
                assert_eq!(one_slice(&report).linked_libraries, 2);
            }
        }
    }
    // The file's own name (`LC_ID_DYLIB`) is not a linked library.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
    file.file_type = MH_DYLIB;
    file.libraries
        .push((LC_ID_DYLIB, CF_NETWORK.as_bytes().to_vec()));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    assert_eq!(one_slice(&report).linked_libraries, 1);
    // A load command value without the bit that makes it required is another
    // command.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
    file.libraries.push((0x18, CF_NETWORK.as_bytes().to_vec()));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
}

#[test]
fn tv7_a_long_folder_cannot_hide_a_library_row() {
    let name = format!("/{}/CFNetwork.framework/CFNetwork", "d".repeat(400));
    let file = MachO::importing(true, &[LIB_SYSTEM, &name], mach_symbols(&["_connect"]));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    let network = &report.capabilities[0];
    assert_eq!((network.id, network.count), (Capability::Network, 2));
    // The recorded name is cut to 256 bytes.
    assert_eq!(network.evidence[0], name[..256]);
    assert_eq!(network.evidence[1], SYSTEM_CONNECT);
    // As the library of an import, the name is cut the same way and the
    // entry is then cut to 300 bytes.
    let file = MachO::importing(true, &[&name], mach_symbols(&["_printf", "_fork"]));
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec![&name[..256]]),
            (
                "process-start",
                1,
                vec![&format!("{}!_fork", &name[..256])[..]]
            ),
        ]
    );
    assert_bounded(&report);
}

#[test]
fn tv7_strings_from_the_file_are_escaped() {
    let library = b"/tmp/\x1b[31mlib\\\xff.dylib".to_vec();
    let mut file = MachO::importing(true, &[], Vec::new());
    file.libraries = vec![
        (LC_LOAD_DYLIB, library),
        (LC_LOAD_DYLIB, b"/x/\x07/CFNetwork".to_vec()),
    ];
    file.undefined = vec![MachSymbol {
        name: b"_connect$\x00x".to_vec(),
        ordinal: 1,
    }];
    // The builder ends a name at its first NUL, so the suffix is `$` alone.
    let report = analyze("x", &file.build().bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![(
            "network",
            2,
            vec![
                "/tmp/\\x1b[31mlib\\x5c\\xff.dylib!_connect$",
                "/x/\\x07/CFNetwork"
            ]
        )]
    );
    assert_bounded(&report);
}

#[test]
fn tv7_every_runtime_loader_and_reflection_name_gives_its_note_and_no_capability() {
    for (names, note, other) in [
        (
            &EXPECTED_LOADERS[..],
            Note::LoadsLibrariesAtRuntime,
            Note::UsesReflection,
        ),
        (
            &EXPECTED_REFLECTION[..],
            Note::UsesReflection,
            Note::LoadsLibrariesAtRuntime,
        ),
    ] {
        for name in names {
            let symbol = format!("_{name}");
            for source in 0..=5 {
                let file = importing_through(source, true, mach_symbols(&[&symbol, "_printf"]));
                let report = analyze("x", &file.build().bytes);
                assert_full(&report);
                assert_eq!(found(&report), vec![], "{name}");
                assert_eq!(notes(&report), vec![note.id()], "{name} from {source}");
                assert!(!has(&report, other));
            }
            // Without the underscore, and with more letters, it is another name.
            for near in [name.to_string(), format!("_{name}x"), format!("__{name}")] {
                let file = importing_through(0, true, mach_symbols(&[&near]));
                let report = analyze("x", &file.build().bytes);
                assert_full(&report);
                assert_eq!(notes(&report), Vec::<&str>::new(), "{near}");
            }
        }
    }
}

/// A file that links only libSystem and imports harmless and near-miss names
/// reports no capability and no note.
#[test]
fn tv7_control_libsystem_and_near_miss_names_report_no_capability() {
    let harmless = [
        "_printf",
        "_malloc",
        "_free",
        "_exit",
        "_strlen",
        "_memcpy",
        "_open",
        "_read",
        "_write",
        "_close",
        "_pthread_create",
        "___stack_chk_fail",
        "dyld_stub_binder",
    ];
    let near = [
        "_connection",
        "_connects",
        "_Connect",
        "_CONNECT",
        "__connect",
        "connect",
        "_socketpair",
        "_sockets",
        "_binder",
        "_forked",
        "_forkx",
        "__system",
        "_systemd",
        "system",
        "_execute",
        "_execvpe",
        "_posix_spawn_file_actions_init",
        "_posix_spawnattr_init",
        "_ptrace",
        "_task_for_pid_np",
        "_mach_vm_protect",
        "_mach_vm_allocate",
        "_thread_get_state",
        "_SecItemAdd",
        "_SecRandomCopyBytes",
        "_SecKeychainOpen",
        "_dlclose",
        "_dlopen_preflight",
        "_dladdr",
        "_objc_msgSend",
        "_objc_getClassList",
        "_NSStringFromClass",
        "_OBJC_CLASS_$_NSObject",
        "_OBJC_CLASS_$_NSURL",
        "_getaddrinfo_async_start",
        "_gethostname",
        "_CFSocketGetNative",
        "_DNSServiceRefDeallocate",
    ];
    let all: Vec<&str> = harmless.iter().chain(&near).copied().collect();
    for source in 0..=5 {
        for wide in [false, true] {
            let file = importing_through(source, wide, mach_symbols(&all));
            let report = analyze("x", &file.build().bytes);
            assert_eq!(report.format, Format::Macho);
            assert_full(&report);
            assert_eq!(found(&report), vec![], "from {source}");
            assert_eq!(notes(&report), Vec::<&str>::new());
            assert_eq!(one_slice(&report).imported_symbols, all.len() as u64);
            assert_bounded(&report);
        }
    }
    // Libraries that only look like a row.
    let libraries = [
        LIB_SYSTEM,
        SECURITY,
        "/usr/lib/libcurl-gnutls.4.dylib",
        "/usr/lib/libcurlx.dylib",
        "/usr/lib/xlibcurl.dylib",
        "/usr/lib/libresolver.dylib",
        "/x/CFNetworkExtras.framework/CFNetworkExtras",
        "/x/CFNetwork.framework/Helpers/Tool",
        "/x/NetworkExtension.framework/NetworkExtension",
        "/x/libcurl.4.dylib/",
        "/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation",
    ];
    let report = analyze(
        "x",
        &MachO::importing(true, &libraries, mach_symbols(&["_printf"]))
            .build()
            .bytes,
    );
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(one_slice(&report).linked_libraries, libraries.len() as u64);
}

// ---------------------------------------------------------------- notes

#[test]
fn tv7_each_mach_o_note_has_a_fixture_that_sets_it_and_one_that_does_not() {
    let plain = || MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
    let report = analyze("x", &plain().build().bytes);
    assert_full(&report);
    assert_eq!(notes(&report), Vec::<&str>::new());

    let mut file = plain();
    file.signature = true;
    assert_eq!(
        notes(&analyze("x", &file.build().bytes)),
        vec!["signature-block-present"]
    );

    let mut file = plain();
    file.libraries
        .push((LC_LAZY_LOAD_DYLIB, b"@rpath/libextra.dylib".to_vec()));
    assert_eq!(
        notes(&analyze("x", &file.build().bytes)),
        vec!["delay-imports"]
    );

    // No import: with and without a symbol table, and with defined symbols only.
    let mut none = MachO::importing(true, &[LIB_SYSTEM], Vec::new());
    assert_eq!(
        notes(&analyze("x", &none.build().bytes)),
        vec!["no-imports"]
    );
    none.defined = vec![b"_main".to_vec()];
    assert_eq!(
        notes(&analyze("x", &none.build().bytes)),
        vec!["no-imports"]
    );
    none.symtab = false;
    let report = analyze("x", &none.build().bytes);
    assert_full(&report);
    assert_eq!(notes(&report), vec!["no-imports"]);
    // An import through any source clears it.
    for source in 0..=5 {
        let file = importing_through(source, true, mach_symbols(&["_printf"]));
        assert_eq!(
            notes(&analyze("x", &file.build().bytes)),
            Vec::<&str>::new()
        );
    }

    let mut file = plain();
    file.undefined
        .extend(mach_symbols(&["_dlopen", "_objc_getClass"]));
    assert_eq!(
        notes(&analyze("x", &file.build().bytes)),
        vec!["loads-libraries-at-runtime", "uses-reflection"]
    );
}

#[test]
fn tv7_entropy_needs_an_executable_segment_of_4096_bytes() {
    let ramp = |length: usize| (0..length).map(|i| i as u8).collect::<Vec<u8>>();
    let with = |wide: bool, segments: Vec<MachSegment>| {
        let mut file = MachO::importing(wide, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
        file.segments = segments;
        analyze("x", &file.build().bytes)
    };
    let execute = VM_PROT_READ | VM_PROT_EXECUTE;
    for wide in [false, true] {
        // A repeated 0..=255 ramp is 8.0 bits per byte; one value is 0.
        let report = with(wide, vec![mach_segment("__TEXT", execute, ramp(4_096))]);
        assert_full(&report);
        assert_eq!(notes(&report), vec!["high-entropy-section"], "{wide}");
        for (protection, data) in [
            (execute, vec![0x90; 8_192]),
            (execute, ramp(4_095)),
            (VM_PROT_READ, ramp(8_192)),
            (VM_PROT_READ | 2, ramp(8_192)),
        ] {
            let report = with(wide, vec![mach_segment("__DATA", protection, data)]);
            assert_full(&report);
            assert_eq!(notes(&report), Vec::<&str>::new(), "{wide} {protection}");
        }
        // Several segments: one is enough.
        let report = with(
            wide,
            vec![
                mach_segment("__TEXT", execute, vec![0x90; 4_096]),
                mach_segment("__DATA", VM_PROT_READ, ramp(4_096)),
                mach_segment("__PACKED", execute, ramp(8_192)),
            ],
        );
        assert_full(&report);
        assert_eq!(notes(&report), vec!["high-entropy-section"]);
    }
    // A lower bound from the limits.
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
    file.segments = vec![mach_segment("__TEXT", execute, ramp(512))];
    let bytes = file.build().bytes;
    assert_eq!(notes(&analyze("x", &bytes)), Vec::<&str>::new());
    let limits = Limits {
        entropy_min_bytes: 512,
        ..Limits::default()
    };
    assert_eq!(
        notes(&analyze_with("x", &bytes, &limits)),
        vec!["high-entropy-section"]
    );
}

/// An executable `__TEXT` segment also holds constants. A program that keeps
/// a compressed table there (`/usr/bin/curl` holds its manual that way) has
/// no compressed code: only the sections marked as instructions are measured.
#[test]
fn tv7_only_the_instruction_sections_of_an_executable_segment_are_measured() {
    let ramp = |length: usize| (0..length).map(|i| i as u8).collect::<Vec<u8>>();
    let execute = VM_PROT_READ | VM_PROT_EXECUTE;
    let build = |wide: bool, data: Vec<u8>, sections: Vec<MachSection>| {
        let mut segment = mach_segment("__TEXT", execute, data);
        segment.sections = sections;
        let mut file = MachO::importing(wide, &[LIB_SYSTEM], mach_symbols(&["_printf"]));
        file.segments = vec![segment];
        file.build()
    };
    let with = |wide: bool, data: Vec<u8>, sections: Vec<MachSection>| {
        analyze("x", &build(wide, data, sections).bytes)
    };
    // 4,096 bytes of one value, then 8,192 bytes of a ramp.
    let mut mixed = vec![0x90u8; 4_096];
    mixed.extend(ramp(8_192));
    for wide in [false, true] {
        // The ramp is a constant.
        let report = with(
            wide,
            mixed.clone(),
            vec![
                mach_section("__text", S_CODE, 0, 4_096),
                mach_section("__const", 0, 4_096, 8_192),
            ],
        );
        assert_full(&report);
        assert_eq!(notes(&report), Vec::<&str>::new(), "{wide}");
        // The ramp is code, by either attribute.
        for flags in [S_CODE, S_SOME_CODE, 0x8000_0000] {
            let report = with(
                wide,
                mixed.clone(),
                vec![
                    mach_section("__const", 0, 0, 4_096),
                    mach_section("__packed", flags, 4_096, 8_192),
                ],
            );
            assert_full(&report);
            assert_eq!(notes(&report), vec!["high-entropy-section"], "{flags:#x}");
        }
        // A code section of 4,095 bytes is not measured.
        let report = with(
            wide,
            mixed.clone(),
            vec![mach_section("__text", S_CODE, 4_096, 4_095)],
        );
        assert_full(&report);
        assert_eq!(notes(&report), Vec::<&str>::new());
        // No section is marked as instructions: the segment is measured whole.
        let report = with(
            wide,
            ramp(12_288),
            vec![mach_section("__const", 0, 0, 12_288)],
        );
        assert_full(&report);
        assert_eq!(notes(&report), vec!["high-entropy-section"]);
        // Control: the mixed segment as a whole is below the threshold.
        let report = with(wide, mixed.clone(), Vec::new());
        assert_full(&report);
        assert_eq!(notes(&report), Vec::<&str>::new());

        // More sections declared than the command holds (`nsects` is the
        // field before the last of the fixed ones).
        let image = build(
            wide,
            mixed.clone(),
            vec![mach_section("__packed", S_CODE, 4_096, 8_192)],
        );
        let sections = image.segment_commands[0] + if wide { 64 } else { 48 };
        for count in [2u32, 1_000, u32::MAX] {
            let mut damaged = image.clone();
            damaged.put32(sections, count);
            let report = analyze("x", &damaged.bytes);
            assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
            assert_eq!(notes(&report), vec!["high-entropy-section"], "{count}");
            assert_bounded(&report);
        }
        // A section outside the file is cut to the file.
        let offset = image.segment_commands[0] + if wide { 72 + 48 } else { 56 + 40 };
        for value in [image.bytes.len() as u32, u32::MAX] {
            let mut damaged = image.clone();
            damaged.put32(offset, value);
            let report = analyze("x", &damaged.bytes);
            assert_full(&report);
            assert_eq!(notes(&report), Vec::<&str>::new());
        }
    }
}

#[test]
fn tv7_a_segment_that_cannot_be_read_or_is_measured_twice_is_never_full() {
    let ramp: Vec<u8> = (0..8_192).map(|i| i as u8).collect();
    let execute = VM_PROT_READ | VM_PROT_EXECUTE;
    let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_connect"]));
    file.segments = vec![mach_segment("__TEXT", execute, ramp)];
    // A second command for the same bytes, filled in below.
    file.extra_commands = vec![mach_command(LC_SEGMENT_64, &[0u8; 64], false)];
    let mut image = file.build();
    let report = analyze("x", &image.bytes);
    // The empty command is not executable and is not measured.
    assert_full(&report);
    assert_eq!(notes(&report), vec!["high-entropy-section"]);
    let real = image.bytes[image.segment_commands[0]..image.segment_commands[0] + 72].to_vec();
    let copy = *image.commands.last().unwrap();
    image.bytes[copy..copy + 72].copy_from_slice(&real);
    let report = analyze("x", &image.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(notes(&report), vec!["high-entropy-section"]);
    assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    // A segment whose range is outside the file is cut to the file.
    let mut damaged = image.clone();
    damaged.bytes[copy..copy + 72].copy_from_slice(&[0u8; 72]);
    damaged.put32(copy, LC_SEGMENT_64);
    damaged.put32(copy + 4, 72);
    let segment = image.segment_commands[0];
    for (field, value) in [
        (40, u32::MAX),
        (44, u32::MAX),
        (48, u32::MAX),
        (52, u32::MAX),
    ] {
        let mut wild = damaged.clone();
        wild.put32(segment + field, value);
        let report = analyze("x", &wild.bytes);
        assert_bounded(&report);
        assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    }
    // A segment command too short for its fields.
    for (command, body) in [(LC_SEGMENT_64, 56), (LC_SEGMENT, 40), (LC_SEGMENT, 0)] {
        let mut file = MachO::importing(true, &[LIB_SYSTEM], mach_symbols(&["_connect"]));
        file.extra_commands = vec![mach_command(command, &vec![0u8; body], false)];
        let report = analyze("x", &file.build().bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), vec![("network", 1, vec![SYSTEM_CONNECT])]);
    }
}

// ---------------------------------------------------------------- containers

#[test]
fn tv7_a_mach_o_member_is_analysed_and_its_evidence_is_prefixed() {
    let tool = macho_importing(true, LIB_SYSTEM, &["_connect"]);
    let report = analyze("x", &zip(&[("bin/tool", &tool), ("readme.txt", b"hi")]));
    assert_eq!(report.format, Format::Zip);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![(
            "network",
            1,
            vec!["bin/tool > /usr/lib/libSystem.B.dylib!_connect"]
        )]
    );
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 2,
            pe: 0,
            macho: 1,
            elf: 0,
            class: 0,
            archives: 0,
            skipped: 0,
            truncated: false
        })
    );
    assert_eq!(report.macho, None, "`macho` describes only the file itself");
    // A member that is not `full` lowers the container with its reason.
    let image = base(true).build();
    let cut = &image.bytes[..image.strings + 2];
    let report = analyze("x", &zip(&[("bin/tool", cut), ("lib/a.dylib", &tool)]));
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert!(ids(&report).contains(&"network"));
    // A member of a file type that is not analysed does too.
    let mut object = base(true);
    object.file_type = MH_OBJECT;
    let report = analyze(
        "x",
        &zip(&[("a.o", &object.build().bytes), ("bin/tool", &tool)]),
    );
    assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
    assert_eq!(ids(&report), vec!["network"]);
    // A Mach-O with a ZIP appended reports both.
    let both = append_zip(
        &tool,
        &[entry(
            "Run.class",
            &class_calling("java/lang/Runtime", "exec"),
        )],
        true,
    );
    let report = analyze("x", &both);
    assert_eq!(report.format, Format::Macho);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec![SYSTEM_CONNECT]),
            (
                "process-start",
                1,
                vec!["Run.class > java/lang/Runtime.exec"]
            ),
        ]
    );
    assert_eq!(notes(&report), vec!["archive-appended"]);
    assert!(report.macho.is_some());
}

// ---------------------------------------------------------------- damage

/// A file with every structure the analyser reads.
fn rich(wide: bool, big: bool) -> MachO {
    let symbols = vec![
        mach_symbol("_connect", 1),
        mach_symbol("_dlopen", 1),
        mach_symbol("_SecItemCopyMatching", 2),
    ];
    let mut file = base(wide);
    file.big = big;
    file.libraries
        .push((LC_LAZY_LOAD_DYLIB, CF_NETWORK.as_bytes().to_vec()));
    file.binds = Some([
        bind_opcodes(&symbols),
        bind_opcodes(&[mach_symbol("__ZdlPv", 0)]),
        lazy_bind_opcodes(&[mach_symbol("_fork", 1)]),
    ]);
    if !big {
        file.chained = Some((if wide { 3 } else { 1 }, symbols));
    }
    file.signature = true;
    let mut text = mach_segment("__TEXT", VM_PROT_READ | VM_PROT_EXECUTE, vec![0x90; 64]);
    text.sections = vec![
        mach_section("__text", S_CODE, 0, 48),
        mach_section("__const", 0, 48, 16),
    ];
    file.segments = vec![text];
    file
}

#[test]
fn tv7_random_damage_never_panics_or_passes_a_bound() {
    let mut rng = Rng(0x7e57_0fa7_c0de_5eed);
    for (wide, big) in [(true, false), (false, false), (true, true), (false, true)] {
        let image = rich(wide, big).build();
        assert_full(&analyze("x", &image.bytes));
        let (fat, _) = fat_of(&[(CPU_ARM64, &image.bytes), (CPU_X86_64, &image.bytes)]);
        assert_full(&analyze("x", &fat));
        for original in [&image.bytes, &fat] {
            for _ in 0..1_500 {
                let mut bytes = original.clone();
                for _ in 0..1 + rng.below(6) {
                    let at = rng.below(bytes.len());
                    bytes[at] = match rng.below(4) {
                        0 => 0x00,
                        1 => 0xff,
                        _ => rng.next_u64() as u8,
                    };
                }
                if rng.below(8) == 0 {
                    bytes.truncate(rng.below(bytes.len() + 1));
                }
                assert_bounded(&analyze("x", &bytes));
            }
        }
    }
}

/// Every byte of a thin file and of a fat file, changed ten ways (one bit at
/// a time, to 0x00 and to 0xff): a bounded report each time.
#[test]
fn tv7_every_single_byte_change_gives_a_bounded_report() {
    for (wide, big) in [(true, false), (false, false), (true, true), (false, true)] {
        let image = rich(wide, big).build();
        let small = macho_importing(wide, LIB_SYSTEM, &["_connect"]);
        let (fat, _) = fat_of(&[(CPU_ARM64, &small), (CPU_X86_64, &small)]);
        for original in [&image.bytes, &fat] {
            let mut still_macho = 0u32;
            for at in 0..original.len() {
                let old = original[at];
                let values = (0..8).map(|bit| old ^ (1 << bit)).chain([0x00, 0xff]);
                for value in values.filter(|&value| value != old) {
                    let mut bytes = original.clone();
                    bytes[at] = value;
                    let report = analyze("x", &bytes);
                    assert_bounded(&report);
                    still_macho += u32::from(report.format == Format::Macho);
                }
            }
            // Only a change to the magic or to the architecture count can
            // make it another format.
            assert!(still_macho as usize > 8 * original.len(), "{still_macho}");
        }
    }
}

#[test]
fn tv7_the_same_bytes_give_the_same_report_under_any_limits() {
    let image = rich(true, false).build();
    let first = serde_json::to_string(&analyze("x", &image.bytes)).unwrap();
    for _ in 0..5 {
        assert_eq!(
            serde_json::to_string(&analyze("other", &image.bytes)).unwrap(),
            first
        );
    }
    assert_eq!(
        analyze("x", &image.bytes),
        analyze_with("x", &image.bytes, &Limits::default())
    );
    // Lower bounds give a bounded report too.
    for functions in 0..6 {
        for libraries in 0..4 {
            let limits = Limits {
                max_imported_functions: functions,
                max_imported_dlls: libraries,
                max_name_bytes: 8,
                max_name_scan_bytes: 16,
                ..Limits::default()
            };
            let report = analyze_with("x", &image.bytes, &limits);
            assert_eq!(report.format, Format::Macho);
            assert_ne!(report.analysis, Analysis::None);
            assert_bounded(&report);
        }
    }
}

#[test]
fn va22_unreadable_library_commands_count_toward_the_cap() {
    for command in [
        LC_LOAD_DYLIB,
        LC_LOAD_WEAK_DYLIB,
        LC_REEXPORT_DYLIB,
        LC_LOAD_UPWARD_DYLIB,
        LC_LAZY_LOAD_DYLIB,
    ] {
        for count in [512, 513] {
            let mut file = MachO::importing(true, &[], Vec::new());
            file.symtab = false;
            // No name field: every command is unreadable but takes an ordinal.
            file.extra_commands = vec![mach_command(command, &[], false); count];
            let report = analyze("x", &file.build().bytes);
            assert_state(
                &report,
                Analysis::Partial,
                Some(if count == 512 {
                    Reason::Malformed
                } else {
                    Reason::Bounds
                }),
            );
            assert_eq!(one_slice(&report).linked_libraries, 512);
            assert_bounded(&report);
        }
    }
    // Readable commands exactly at the cap stay full.
    let names = vec![LIB_SYSTEM; 512];
    assert_full(&analyze(
        "x",
        &MachO::importing(true, &names, Vec::new()).build().bytes,
    ));
}

#[test]
fn va22_fat64_and_large_fat_counts_keep_their_format_and_reason() {
    for count in [65_536u32, 65_580, 0xffff_0000] {
        let thin = macho(true, false);
        let (mut fat, _) = fat_of(&[(CPU_ARM64, &thin)]);
        fat[4..8].copy_from_slice(&count.to_be_bytes());
        let report = analyze("x", &fat);
        assert_eq!(report.format, Format::Macho);
        assert_state(&report, Analysis::None, Some(Reason::Bounds));
        assert_eq!(report.macho, None);
    }
    // The low u16 is the class version, even with a large high u16.
    assert_eq!(analyze("x", &fat_macho(65_581)).format, Format::Class);
    for len in [4, 8, 64] {
        let mut fat64 = vec![0; len];
        fat64[..4].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbf]);
        let report = analyze("x", &fat64);
        assert_eq!(report.format, Format::Macho);
        assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
        assert_eq!(report.macho, None);
    }
}

#[test]
fn va22_library_and_bind_name_scans_stop_at_the_name_bound() {
    for length in [4095, 4096] {
        let library = "a".repeat(length);
        let bytes = MachO::importing(true, &[&library], Vec::new())
            .build()
            .bytes;
        let report = analyze("x", &bytes);
        if length == 4095 {
            assert_full(&report);
        } else {
            assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        }
        let symbol = format!("_{}", "a".repeat(length - 1));
        let bytes = importing_through(4, true, mach_symbols(&[&symbol]))
            .build()
            .bytes;
        let report = analyze("x", &bytes);
        if length == 4095 {
            assert_full(&report);
        } else {
            assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        }
    }
    let limits = Limits {
        max_name_scan_bytes: 8,
        ..Limits::default()
    };
    let bytes = MachO::importing(true, &["12345678"], Vec::new())
        .build()
        .bytes;
    assert_state(
        &analyze_with("x", &bytes, &limits),
        Analysis::Partial,
        Some(Reason::Malformed),
    );
}

#[test]
fn va21_macho_and_elf_members_are_counted_even_when_not_full() {
    let mut object = MachO::importing(true, &[], Vec::new());
    object.file_type = MH_OBJECT;
    let executable = macho(true, false);
    let object = object.build().bytes;
    let elf = elf();
    let nested = zip(&[
        ("tool", executable.as_slice()),
        ("a.o", &object),
        ("lib.so", &elf),
    ]);
    let report = analyze("x", &zip(&[("inner.zip", &nested)]));
    let members = report.members.unwrap();
    assert_eq!(
        (
            members.total,
            members.analysed,
            members.macho,
            members.elf,
            members.archives,
            members.skipped
        ),
        (4, 4, 2, 1, 1, 0)
    );
    assert_eq!((members.pe, members.class), (0, 0));
    assert_eq!(report.analysis, Analysis::Partial);
}

#[test]
fn va23_keychain_reads_are_distinct_from_windows_credentials() {
    let mac = analyze(
        "x",
        &macho_importing(true, SECURITY, &["_SecItemCopyMatching"]),
    );
    assert_full(&mac);
    assert_eq!(ids(&mac), vec!["keychain-read"]);
    assert_eq!(
        Capability::KeychainRead.text(),
        "read saved passwords and keys from the macOS keychain"
    );
    let pe = analyze("x", &pe_importing(true, "advapi32.dll", &["CredReadW"]));
    assert_eq!(ids(&pe), vec!["credential-store"]);
}
