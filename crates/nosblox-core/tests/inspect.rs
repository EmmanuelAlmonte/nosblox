//! Capability analyser acceptance (verification-and-tips.md section 6: VA1,
//! VA2, VA3, VA4, VA11, VA12, VA13). Fixtures are synthetic bytes built in the
//! test. Nothing is written to disk, executed or sent anywhere. One test reads
//! one file: `va4_the_running_test_program_is_read_as_its_platform_format`
//! reads the test program itself, as a check the fixture builder cannot bias.
mod inspect_support;

use inspect_support::*;
use nosblox_core::inspect::{
    self, ANALYZER, Analysis, Capability, CapabilityFinding, Format, Limits, Machine, MachoKind,
    Members, Note, PeKind, Reason, Report, SCHEMA_VERSION, analyze, analyze_with,
};
use nosblox_core::util::sha256;
use std::io::{Cursor, Write};

// ---------------------------------------------------------------- helpers

fn finding(report: &Report, id: Capability) -> Option<&CapabilityFinding> {
    report.capabilities.iter().find(|found| found.id == id)
}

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
        "notes {:?}, members {:?}",
        notes(report),
        report.members
    );
}

#[track_caller]
fn assert_full(report: &Report) {
    assert_state(report, Analysis::Full, None);
}

/// The invariants every report keeps, whatever the input.
#[track_caller]
fn assert_bounded(report: &Report) {
    let limits = Limits::default();
    assert_eq!(report.schema_version, SCHEMA_VERSION);
    assert_eq!(report.analyzer, ANALYZER);
    assert_eq!(report.reason.is_none(), report.analysis == Analysis::Full);
    assert_ne!(report.reason, Some(Reason::TooLarge));
    if let Some(pe) = &report.pe {
        assert_eq!(report.format, Format::Pe);
        assert!(pe.imported_dlls <= limits.max_imported_dlls as u64);
        assert!(pe.imported_functions <= limits.max_imported_functions as u64);
    }
    if let Some(macho) = &report.macho {
        assert_eq!(report.format, Format::Macho);
        assert_ne!(report.analysis, Analysis::None);
        assert!(!macho.slices.is_empty() && macho.slices.len() <= 44);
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
    if let Some(members) = &report.members {
        assert_eq!(members.analysed + members.skipped, members.total);
        assert_eq!(members.truncated, has(report, Note::Truncated));
        assert_eq!(members.skipped > 0, has(report, Note::MembersSkipped));
        if members.skipped > 0 || members.truncated {
            assert_ne!(report.analysis, Analysis::Full);
        }
    } else {
        assert!(!has(report, Note::Truncated));
    }
    // The report always serialises and reads back as itself.
    let json = serde_json::to_string(report).unwrap();
    assert_eq!(&serde_json::from_str::<Report>(&json).unwrap(), report);
}

/// A 7z written by `sevenz-rust2` with its default method, one block per
/// member. A name that ends in `/` is written as a directory entry.
fn seven_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    push_seven_entries(&mut writer, entries);
    writer.finish().unwrap().into_inner()
}

fn push_seven_entries(
    writer: &mut sevenz_rust2::ArchiveWriter<Cursor<Vec<u8>>>,
    entries: &[(&str, &[u8])],
) {
    for &(name, bytes) in entries {
        if let Some(directory) = name.strip_suffix('/') {
            let entry = sevenz_rust2::ArchiveEntry::new_directory(directory);
            writer
                .push_archive_entry(entry, None::<Cursor<&[u8]>>)
                .unwrap();
        } else {
            let entry = sevenz_rust2::ArchiveEntry::new_file(name);
            writer
                .push_archive_entry(entry, Some(Cursor::new(bytes)))
                .unwrap();
        }
    }
}

/// A 7z whose members are stored (the COPY coder), so the packed data, which
/// starts at byte 32, is the members' own bytes one after another and a test
/// can change one byte of one member. `solid` packs them all into one block.
fn stored_seven_zip(entries: &[(&str, &[u8])], solid: bool) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![sevenz_rust2::EncoderMethod::COPY.into()]);
    if solid {
        let files = entries
            .iter()
            .map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name))
            .collect();
        let readers = entries
            .iter()
            .map(|&(_, bytes)| sevenz_rust2::SourceReader::new(Cursor::new(bytes)))
            .collect();
        writer.push_archive_entries(files, readers).unwrap();
    } else {
        push_seven_entries(&mut writer, entries);
    }
    writer.finish().unwrap().into_inner()
}

/// A ZIP written by the `zip` crate itself, deflated: a source independent of
/// the raw writer in `inspect_support`.
fn deflate_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for &(name, bytes) in entries {
        if name.ends_with('/') {
            writer.add_directory(name, options).unwrap();
        } else {
            writer.start_file(name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

fn socket_class() -> Vec<u8> {
    class_referencing(&["java/lang/Object", "java/net/Socket"])
}

fn exec_class() -> Vec<u8> {
    class_calling("java/lang/Runtime", "exec")
}

fn network_pe() -> Vec<u8> {
    pe_importing(true, "ws2_32.dll", &["connect"])
}

/// The accepted PE function names, written out from the 2.1 expansions and not
/// taken from the table under test.
fn expected_pe_functions() -> Vec<(String, Capability)> {
    let mut names: Vec<(String, Capability)> = Vec::new();
    let mut add = |capability: Capability, list: &[&str]| {
        names.extend(list.iter().map(|name| (name.to_string(), capability)));
    };
    add(
        Capability::ProcessStart,
        &[
            "CreateProcessA",
            "CreateProcessW",
            "CreateProcessAsUserA",
            "CreateProcessAsUserW",
            "CreateProcessWithLogonW",
            "CreateProcessWithTokenW",
            "ShellExecuteA",
            "ShellExecuteW",
            "ShellExecuteExA",
            "ShellExecuteExW",
            "WinExec",
            "system",
            "_wsystem",
        ],
    );
    add(
        Capability::ProcessInjection,
        &[
            "CreateRemoteThread",
            "CreateRemoteThreadEx",
            "WriteProcessMemory",
            "ReadProcessMemory",
            "VirtualAllocEx",
            "NtWriteVirtualMemory",
            "ZwWriteVirtualMemory",
            "NtMapViewOfSection",
            "ZwMapViewOfSection",
            "QueueUserAPC",
            "SetThreadContext",
            "RtlCreateUserThread",
            "SetWindowsHookExA",
            "SetWindowsHookExW",
        ],
    );
    add(
        Capability::CredentialStore,
        &[
            "CredReadA",
            "CredReadW",
            "CredReadDomainCredentialsA",
            "CredReadDomainCredentialsW",
            "CredEnumerateA",
            "CredEnumerateW",
            "CryptUnprotectData",
            "LsaRetrievePrivateData",
        ],
    );
    add(
        Capability::ServiceControl,
        &[
            "CreateServiceA",
            "CreateServiceW",
            "OpenSCManagerA",
            "OpenSCManagerW",
        ],
    );
    add(
        Capability::RegistryWrite,
        &[
            "RegSetValueA",
            "RegSetValueW",
            "RegSetValueExA",
            "RegSetValueExW",
            "RegCreateKeyA",
            "RegCreateKeyW",
            "RegCreateKeyExA",
            "RegCreateKeyExW",
            "RegCreateKeyTransactedA",
            "RegCreateKeyTransactedW",
            "RegSetKeyValueA",
            "RegSetKeyValueW",
        ],
    );
    for prefix in ["_spawn", "_exec", "_wspawn", "_wexec"] {
        for suffix in ["l", "le", "lp", "lpe", "v", "ve", "vp", "vpe"] {
            names.push((format!("{prefix}{suffix}"), Capability::ProcessStart));
        }
    }
    names
}

const EXPECTED_PE_DLLS: [(&str, Capability); 8] = [
    ("ws2_32", Capability::Network),
    ("wsock32", Capability::Network),
    ("winhttp", Capability::Network),
    ("wininet", Capability::Network),
    ("urlmon", Capability::Network),
    ("dnsapi", Capability::Network),
    ("mswsock", Capability::Network),
    ("vaultcli", Capability::CredentialStore),
];

const EXPECTED_LOADERS: [&str; 7] = [
    "LoadLibraryA",
    "LoadLibraryW",
    "LoadLibraryExA",
    "LoadLibraryExW",
    "GetProcAddress",
    "LdrLoadDll",
    "LdrGetProcedureAddress",
];

const EXPECTED_PACKERS: [&str; 10] = [
    "UPX0", "UPX1", "UPX2", ".aspack", ".themida", ".vmp0", ".vmp1", ".MPRESS1", ".MPRESS2",
    ".petite",
];

const EXPECTED_JVM_CLASSES: [(&str, Capability); 7] = [
    ("java/net/Socket", Capability::Network),
    ("java/net/ServerSocket", Capability::Network),
    ("java/net/DatagramSocket", Capability::Network),
    ("java/net/HttpURLConnection", Capability::Network),
    ("java/nio/channels/SocketChannel", Capability::Network),
    ("java/lang/ProcessBuilder", Capability::ProcessStart),
    ("java/net/URLClassLoader", Capability::DynamicCode),
];

const EXPECTED_JVM_PREFIXES: [(&str, Capability); 5] = [
    ("java/net/http/", Capability::Network),
    ("io/netty/", Capability::Network),
    ("javax/script/", Capability::DynamicCode),
    ("com/sun/jna/", Capability::NativeLibrary),
    ("java/lang/foreign/", Capability::NativeLibrary),
];

const EXPECTED_JVM_METHODS: [(&str, &str, Capability); 13] = [
    ("java/net/URL", "openConnection", Capability::Network),
    ("java/net/URL", "openStream", Capability::Network),
    ("java/lang/Runtime", "exec", Capability::ProcessStart),
    (
        "java/lang/ClassLoader",
        "defineClass",
        Capability::DynamicCode,
    ),
    (
        "java/lang/invoke/MethodHandles$Lookup",
        "defineClass",
        Capability::DynamicCode,
    ),
    ("sun/misc/Unsafe", "defineClass", Capability::DynamicCode),
    (
        "sun/misc/Unsafe",
        "defineAnonymousClass",
        Capability::DynamicCode,
    ),
    (
        "jdk/internal/misc/Unsafe",
        "defineClass",
        Capability::DynamicCode,
    ),
    (
        "jdk/internal/misc/Unsafe",
        "defineAnonymousClass",
        Capability::DynamicCode,
    ),
    ("java/lang/System", "load", Capability::NativeLibrary),
    ("java/lang/System", "loadLibrary", Capability::NativeLibrary),
    ("java/lang/Runtime", "load", Capability::NativeLibrary),
    (
        "java/lang/Runtime",
        "loadLibrary",
        Capability::NativeLibrary,
    ),
];

// ---------------------------------------------------------------- VA1

#[test]
fn va1_known_import_table_gives_exact_report_for_pe32_and_pe32_plus() {
    for wide in [false, true] {
        let mut pe = Pe::with_imports(
            wide,
            vec![
                import("KERNEL32.dll", &["CreateProcessW", "GetLastError", "Sleep"]),
                import("WS2_32.dll", &["send", "connect"]),
                import("ADVAPI32.dll", &["RegSetValueExW", "RegQueryValueExW"]),
            ],
        );
        pe.dll = wide;
        let report = analyze("fixture.bin", &pe.build().bytes);
        assert_eq!(report.format, Format::Pe);
        assert_full(&report);
        let info = report.pe.clone().unwrap();
        assert_eq!(info.machine, if wide { Machine::X64 } else { Machine::X86 });
        assert_eq!(info.kind, if wide { PeKind::Dll } else { PeKind::Exe });
        assert_eq!((info.imported_dlls, info.imported_functions), (3, 7));
        assert_eq!(
            found(&report),
            vec![
                ("network", 2, vec!["ws2_32.dll!connect", "ws2_32.dll!send"]),
                ("process-start", 1, vec!["kernel32.dll!CreateProcessW"]),
                ("registry-write", 1, vec!["advapi32.dll!RegSetValueExW"]),
            ]
        );
        assert_eq!(notes(&report), Vec::<&str>::new());
        assert_eq!(report.members, None);
        assert_bounded(&report);
    }
}

#[test]
fn va1_machine_and_kind_come_from_the_coff_header() {
    for (machine, expected) in [
        (MACHINE_X64, Machine::X64),
        (MACHINE_X86, Machine::X86),
        (MACHINE_ARM64, Machine::Arm64),
        (0x01c4, Machine::Other),
    ] {
        let mut pe = Pe::with_imports(true, vec![import("a.dll", &["f"])]);
        pe.machine = machine;
        let report = analyze("x", &pe.build().bytes);
        assert_eq!(report.pe.unwrap().machine, expected);
    }
}

#[test]
fn va1_delay_load_imports_are_read_and_noted() {
    for wide in [false, true] {
        let mut pe = Pe::with_imports(wide, vec![import("kernel32.dll", &["Sleep"])]);
        pe.delay_imports = vec![
            import("WININET.dll", &["InternetOpenW"]),
            import("shell32.dll", &["ShellExecuteExW", "SHGetFolderPathW"]),
        ];
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![
                ("network", 1, vec!["wininet.dll!InternetOpenW"]),
                ("process-start", 1, vec!["shell32.dll!ShellExecuteExW"]),
            ]
        );
        assert_eq!(notes(&report), vec!["delay-imports"]);
        let info = report.pe.unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (3, 4));

        // Only a delay-load directory, no import directory.
        let mut only = Pe::new(wide);
        only.delay_imports = vec![import("ws2_32.dll", &["connect"])];
        let report = analyze("x", &only.build().bytes);
        assert_full(&report);
        assert_eq!(ids(&report), vec!["network"]);
        assert_eq!(notes(&report), vec!["delay-imports"]);
    }
}

#[test]
fn va1_ordinal_imports_match_dll_rows_only() {
    for wide in [false, true] {
        let pe = Pe::with_imports(
            wide,
            vec![
                import_ordinals("WS2_32.dll", &[115, 3]),
                import_ordinals("kernel32.dll", &[7]),
                Import {
                    dll: b"vaultcli.dll".to_vec(),
                    symbols: vec![
                        Symbol::Ordinal(65535),
                        Symbol::Name(b"VaultOpenVault".to_vec()),
                    ],
                },
            ],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![
                (
                    "credential-store",
                    2,
                    vec!["vaultcli.dll!VaultOpenVault", "vaultcli.dll#65535"]
                ),
                ("network", 2, vec!["ws2_32.dll#115", "ws2_32.dll#3"]),
            ]
        );
        assert_eq!(notes(&report), vec!["ordinal-imports"]);
        assert_eq!(report.pe.unwrap().imported_functions, 5);
    }
}

#[test]
fn va1_names_are_read_through_first_thunk_when_there_is_no_lookup_table() {
    for wide in [false, true] {
        let mut pe = Pe::with_imports(wide, vec![import("kernel32.dll", &["WinExec"])]);
        pe.lookup_table = false;
        let image = pe.build();
        assert_eq!(get32(&image.bytes, image.import_descriptors[0]), 0);
        let report = analyze("x", &image.bytes);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![("process-start", 1, vec!["kernel32.dll!WinExec"])]
        );
    }
}

#[test]
fn va1_the_function_table_is_exactly_the_documented_expansions() {
    let mut expected = expected_pe_functions();
    assert_eq!(expected.len(), 83);
    let mut table: Vec<(String, Capability)> = inspect::PE_FUNCTIONS
        .iter()
        .map(|&(name, capability)| (name.to_string(), capability))
        .collect();
    expected.sort();
    table.sort();
    assert_eq!(table, expected);
    assert_eq!(inspect::PE_DLLS, EXPECTED_PE_DLLS);
    assert_eq!(inspect::PE_RUNTIME_LOADERS, EXPECTED_LOADERS);
    assert_eq!(inspect::PACKER_SECTIONS, EXPECTED_PACKERS);
}

#[test]
fn va1_every_accepted_function_name_gives_its_capability_under_any_dll() {
    for (index, (name, capability)) in expected_pe_functions().into_iter().enumerate() {
        let wide = index % 2 == 0;
        let report = analyze("x", &pe_importing(wide, "some-other.dll", &[&name]));
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![(
                capability.id(),
                1,
                vec![format!("some-other.dll!{name}").as_str()]
            )],
            "{name}"
        );
        assert_eq!(notes(&report), Vec::<&str>::new(), "{name}");
        // Matching is case-sensitive and exact: a changed case, a longer name
        // and a shorter name all miss.
        for near in [
            name.to_ascii_uppercase(),
            name.to_ascii_lowercase(),
            format!("{name}X"),
            name[..name.len() - 1].to_string(),
        ] {
            if expected_pe_functions()
                .iter()
                .any(|(listed, _)| *listed == near)
            {
                continue;
            }
            let report = analyze("x", &pe_importing(wide, "some-other.dll", &[&near]));
            assert_eq!(found(&report), vec![], "{near}");
        }
    }
}

#[test]
fn va1_every_dll_row_matches_any_import_by_name_or_ordinal() {
    for (dll, capability) in EXPECTED_PE_DLLS {
        let recorded = format!("{}.DLL", dll.to_ascii_uppercase());
        let pe = Pe::with_imports(
            true,
            vec![Import {
                dll: recorded.clone().into_bytes(),
                symbols: vec![Symbol::Name(b"AnyFunction".to_vec()), Symbol::Ordinal(9)],
            }],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![(
                capability.id(),
                2,
                vec![
                    format!("{dll}.dll!AnyFunction").as_str(),
                    format!("{dll}.dll#9").as_str()
                ]
            )],
            "{dll}"
        );
        // A name that only looks like the row misses.
        for near in [
            format!("{dll}x.dll"),
            format!("x{dll}.dll"),
            format!("{dll}.dll.dll"),
            format!("{dll}.exe"),
        ] {
            let report = analyze("x", &pe_importing(true, &near, &["AnyFunction"]));
            assert_eq!(found(&report), vec![], "{near}");
        }
    }
}

#[test]
fn va1_dll_rows_match_the_base_name_and_evidence_keeps_the_recorded_name() {
    let report = analyze("x", &pe_importing(true, "WS2_32", &["connect"]));
    assert_eq!(found(&report), vec![("network", 1, vec!["ws2_32!connect"])]);
    for (recorded, shown) in [
        (
            "C:\\Windows\\System32\\WinHTTP.dll",
            "c:\\x5cwindows\\x5csystem32\\x5cwinhttp.dll",
        ),
        ("lib/URLMON.DLL", "lib/urlmon.dll"),
        ("dnsapi.dll...", "dnsapi.dll..."),
        ("MSWSOCK.", "mswsock."),
    ] {
        let report = analyze("x", &pe_importing(false, recorded, &["F"]));
        assert_eq!(
            found(&report),
            vec![("network", 1, vec![format!("{shown}!F").as_str()])],
            "{recorded}"
        );
    }
}

#[test]
fn va1_api_set_zw_and_loader_names() {
    let report = analyze(
        "x",
        &pe_importing(
            true,
            "api-ms-win-core-processthreads-l1-1-0.dll",
            &["CreateProcessW"],
        ),
    );
    assert_eq!(
        found(&report),
        vec![(
            "process-start",
            1,
            vec!["api-ms-win-core-processthreads-l1-1-0.dll!CreateProcessW"]
        )]
    );
    let report = analyze(
        "x",
        &pe_importing(true, "ntdll.dll", &["ZwWriteVirtualMemory"]),
    );
    assert_eq!(
        found(&report),
        vec![(
            "process-injection",
            1,
            vec!["ntdll.dll!ZwWriteVirtualMemory"]
        )]
    );
    let report = analyze("x", &pe_importing(true, "ntdll.dll", &["LdrLoadDll"]));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["loads-libraries-at-runtime"]);
}

#[test]
fn va1_every_runtime_loader_name_gives_the_note_and_no_capability() {
    for (index, name) in EXPECTED_LOADERS.into_iter().enumerate() {
        let wide = index % 2 == 0;
        // By name, under any DLL, in the import or the delay-load directory.
        let report = analyze("x", &pe_importing(wide, "some-other.dll", &[name]));
        assert_full(&report);
        assert_eq!(found(&report), vec![], "{name}");
        assert_eq!(notes(&report), vec!["loads-libraries-at-runtime"], "{name}");
        let mut delayed = Pe::with_imports(wide, vec![import("kernel32.dll", &["Sleep"])]);
        delayed.delay_imports = vec![import("api-ms-win-core-libraryloader-l1-2-0.dll", &[name])];
        let report = analyze("x", &delayed.build().bytes);
        assert_full(&report);
        assert_eq!(
            notes(&report),
            vec!["delay-imports", "loads-libraries-at-runtime"],
            "{name}"
        );
        // Exact and case-sensitive.
        for near in [
            name.to_ascii_uppercase(),
            name.to_ascii_lowercase(),
            format!("{name}X"),
            name[..name.len() - 1].to_string(),
        ] {
            if EXPECTED_LOADERS.contains(&near.as_str()) {
                continue;
            }
            let report = analyze("x", &pe_importing(wide, "kernel32.dll", &[&near]));
            assert_full(&report);
            assert_eq!(notes(&report), Vec::<&str>::new(), "{near}");
        }
    }
    // Control: imports that only look like a loader.
    let report = analyze(
        "x",
        &pe_importing(
            true,
            "kernel32.dll",
            &[
                "LoadLibraryExX",
                "GetProcAddressForCaller",
                "FreeLibrary",
                "LdrUnloadDll",
            ],
        ),
    );
    assert_full(&report);
    assert_eq!(notes(&report), Vec::<&str>::new());
    // An import by ordinal from the loader's DLL names no function.
    let report = analyze(
        "x",
        &Pe::with_imports(true, vec![import_ordinals("kernel32.dll", &[1])])
            .build()
            .bytes,
    );
    assert_eq!(notes(&report), vec!["ordinal-imports"]);
}

#[test]
fn va1_one_import_can_match_a_function_row_and_a_dll_row() {
    let report = analyze("x", &pe_importing(true, "wininet.dll", &["CreateProcessA"]));
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["wininet.dll!CreateProcessA"]),
            ("process-start", 1, vec!["wininet.dll!CreateProcessA"]),
        ]
    );
}

#[test]
fn va1_control_near_miss_imports_report_no_capability() {
    for wide in [false, true] {
        let pe = Pe::with_imports(
            wide,
            vec![
                import(
                    "api-ms-win-crt-runtime-l1-1-0.dll",
                    &["_execute_onexit_table", "_initialize_onexit_table"],
                ),
                import("ADVAPI32.dll", &["RegQueryValueExW"]),
                import("KERNEL32.dll", &["CreateProcessorGroupX"]),
            ],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        assert_eq!(found(&report), vec![]);
        assert_eq!(notes(&report), Vec::<&str>::new());
        assert_eq!(report.pe.unwrap().imported_functions, 4);
    }
}

// ---------------------------------------------------------------- VA2

fn hostile_base(wide: bool) -> Pe {
    Pe::with_imports(
        wide,
        vec![
            import("kernel32.dll", &["CreateProcessW", "GetLastError"]),
            import("ws2_32.dll", &["connect"]),
        ],
    )
}

#[test]
fn va2_truncated_files_never_panic_and_are_never_full() {
    for wide in [false, true] {
        let image = hostile_base(wide).build();
        assert_full(&analyze("x", &image.bytes));
        // The last name's terminator is the last byte the analyser needs.
        let needed = image.bytes.iter().rposition(|&b| b != 0).unwrap() + 2;
        let table_end = image.section_table_offset + 40;
        for len in 0..image.bytes.len() {
            let report = analyze("x", &image.bytes[..len]);
            assert_bounded(&report);
            if len < image.pe_offset + 4 {
                assert_ne!(report.format, Format::Pe, "{len}");
                assert_eq!(report.analysis, Analysis::None, "{len}");
            } else if len < table_end {
                assert_eq!(report.format, Format::Pe);
                assert_state(&report, Analysis::None, Some(Reason::Malformed));
                assert_eq!(report.pe, None);
                assert_eq!(found(&report), vec![]);
            } else if len < needed {
                assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
                assert!(report.pe.is_some());
                assert!(!has(&report, Note::NoImports), "{len}");
            } else {
                assert_full(&report);
            }
        }
    }
}

#[test]
fn va2_unreadable_headers_give_none_with_no_pe_block() {
    let image = hostile_base(true).build();
    // An optional-header magic that is neither PE32 nor PE32+.
    let mut bytes = image.bytes.clone();
    put16(&mut bytes, image.optional_offset, 0x107);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Pe);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(report.pe, None);
    // More data directories than the optional header has room for.
    for count in [17u32, 0x1000, u32::MAX] {
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, image.directories_offset - 4, count);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::None, Some(Reason::Malformed));
        assert_eq!(report.pe, None);
    }
    // An optional header that runs past the end of the file.
    let mut bytes = image.bytes.clone();
    put16(&mut bytes, image.coff_offset + 16, 0xffff);
    assert_state(
        &analyze("x", &bytes),
        Analysis::None,
        Some(Reason::Malformed),
    );
    // `e_lfanew` near the top of the u32 range: not a PE at all, no wrap.
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, 0x3c, 0xffff_fffe);
    assert_eq!(analyze("x", &bytes).format, Format::Unknown);
    // Control.
    assert_full(&analyze("x", &image.bytes));
}

#[test]
fn va2_a_directory_index_past_the_declared_count_is_absent() {
    let image = hostile_base(true).build();
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.directories_offset - 4, 1);
    let report = analyze("x", &bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["no-imports"]);
}

#[test]
fn va2_out_of_range_rvas_end_the_walk_and_keep_what_was_read() {
    for wide in [false, true] {
        let image = hostile_base(wide).build();
        // The import directory maps to no section.
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, image.directory(1), 0x0090_0000);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), vec![]);
        assert_eq!(report.pe.clone().unwrap().imported_dlls, 0);
        assert!(!has(&report, Note::NoImports));

        // The second DLL name maps to no section: the first DLL is kept.
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, image.import_descriptors[1] + 12, 0x7000_0000);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["process-start"]);
        let info = report.pe.unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (1, 2));

        // The second thunk of the first DLL points outside: the first is kept.
        let mut bytes = image.bytes.clone();
        let thunk = image.lookup_tables[0] + image.thunk_size;
        put32(&mut bytes, thunk, 0x7000_0000);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["process-start"]);
        let info = report.pe.unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (1, 1));

        // A thunk table at RVA 0 (both table fields zero).
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, image.import_descriptors[0], 0);
        put32(&mut bytes, image.import_descriptors[0] + 16, 0);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_bounded(&report);
    }
}

#[test]
fn va2_wrapping_rvas_and_offsets_are_refused_without_a_panic() {
    let image = hostile_base(true).build();
    // A PE32+ thunk with every bit below the ordinal flag set.
    let mut bytes = image.bytes.clone();
    put64(&mut bytes, image.lookup_tables[0], 0x7fff_ffff_ffff_ffff);
    let report = analyze("x", &bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(report.pe.unwrap().imported_functions, 0);

    for wide in [false, true] {
        let image = hostile_base(wide).build();
        // A section whose virtual range and raw pointer sit at the top of the
        // u32 range: `address + size` and `pointer + delta` both pass 2^32.
        let mut bytes = image.bytes.clone();
        let header = image.section_header(0);
        put32(&mut bytes, header + 12, 0xffff_f000);
        put32(&mut bytes, header + 16, 0xffff_ffff);
        put32(&mut bytes, header + 20, 0xffff_fff0);
        put32(&mut bytes, image.directory(1), 0xffff_fff8);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(found(&report), vec![]);

        // A name RVA of u32::MAX inside a section that covers everything.
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, header + 12, 0);
        put32(&mut bytes, header + 16, 0xffff_ffff);
        put32(&mut bytes, header + 20, 0);
        put32(
            &mut bytes,
            image.directory(1),
            image.import_descriptors[0] as u32,
        );
        put32(&mut bytes, image.import_descriptors[0] + 12, u32::MAX);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_bounded(&report);
    }
}

/// A PE whose import directory is `copies` identical descriptors in a second
/// section, all pointing at one thunk table, then one all-zero descriptor.
/// The terminator is written out because 512 descriptors are 10,240 bytes, an
/// exact multiple of the file alignment, so the section gets no zero padding.
fn looping_descriptors(copies: usize) -> Vec<u8> {
    let base = Pe::with_imports(true, vec![import("kernel32.dll", &["WinExec", "Sleep"])]);
    let first = base.build();
    let at = first.import_descriptors[0];
    let descriptor = first.bytes[at..at + 20].to_vec();
    let mut table = descriptor.repeat(copies);
    table.extend([0u8; 20]);
    let mut pe = base;
    pe.sections = vec![section(".loop", SECTION_READ, table)];
    let mut image = pe.build();
    let rva = get32(&image.bytes, image.section_header(1) + 12);
    let directory = image.directory(1);
    put32(&mut image.bytes, directory, rva);
    image.bytes
}

#[test]
fn va2_looping_descriptors_stop_at_the_dll_bound() {
    // Control: 512 descriptors, then the all-zero one ends the walk.
    let report = analyze("x", &looping_descriptors(512));
    assert_full(&report);
    let info = report.pe.clone().unwrap();
    assert_eq!((info.imported_dlls, info.imported_functions), (512, 1024));
    assert_eq!(
        found(&report),
        vec![("process-start", 1, vec!["kernel32.dll!WinExec"])]
    );
    // A 513th descriptor: the walk stops, what was read is kept.
    for copies in [513, 600, 5000] {
        let report = analyze("x", &looping_descriptors(copies));
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        let info = report.pe.clone().unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (512, 1024));
        assert_eq!(ids(&report), vec!["process-start"]);
        assert_bounded(&report);
    }
    // A descriptor table that runs off the end of its section with no
    // terminator: the walk ends as malformed and keeps what it read.
    let mut image = {
        let base = Pe::with_imports(true, vec![import("kernel32.dll", &["WinExec"])]);
        let first = base.build();
        let at = first.import_descriptors[0];
        let descriptor = first.bytes[at..at + 20].to_vec();
        let mut pe = base;
        // 128 descriptors are 2,560 bytes: five whole 512-byte blocks.
        pe.sections = vec![section(".loop", SECTION_READ, descriptor.repeat(128))];
        pe.build()
    };
    let rva = get32(&image.bytes, image.section_header(1) + 12);
    let directory = image.directory(1);
    put32(&mut image.bytes, directory, rva);
    let report = analyze("x", &image.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    let info = report.pe.clone().unwrap();
    assert_eq!((info.imported_dlls, info.imported_functions), (128, 128));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert!(!has(&report, Note::NoImports));
}

/// Structures that point back at themselves cannot make a walk loop: every
/// table is read forwards only. Here each descriptor's DLL name and thunk
/// table are the descriptor table itself, so the bytes read as names and
/// thunks are descriptor fields. The walk ends within the stated bounds.
#[test]
fn va2_descriptors_that_point_at_themselves_terminate() {
    for wide in [false, true] {
        let image = hostile_base(wide).build();
        let mut bytes = image.bytes.clone();
        let table = image.rva(image.import_descriptors[0]);
        for descriptor in &image.import_descriptors {
            put32(&mut bytes, *descriptor, table);
            put32(&mut bytes, *descriptor + 12, table);
            put32(&mut bytes, *descriptor + 16, table);
        }
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Pe);
        assert_eq!(found(&report), vec![]);
        assert_bounded(&report);
    }
}

/// A PE with one DLL whose lookup table is `thunks` copies of one entry in a
/// second section.
fn looping_thunks(wide: bool, thunks: usize) -> Vec<u8> {
    let base = Pe::with_imports(wide, vec![import("kernel32.dll", &["WinExec"])]);
    let first = base.build();
    let at = first.lookup_tables[0];
    let thunk = first.bytes[at..at + first.thunk_size].to_vec();
    let mut pe = base;
    pe.sections = vec![section(".thunks", SECTION_READ, thunk.repeat(thunks))];
    let mut image = pe.build();
    let rva = get32(&image.bytes, image.section_header(1) + 12);
    let descriptor = image.import_descriptors[0];
    put32(&mut image.bytes, descriptor, rva);
    image.bytes
}

#[test]
fn va2_a_16385th_function_is_bounds_and_earlier_imports_are_kept() {
    for wide in [false, true] {
        // Thunk counts that are not a multiple of the 512-byte padding, so the
        // section's own zero padding is the terminator.
        let report = analyze("x", &looping_thunks(wide, 16_383));
        assert_full(&report);
        assert_eq!(report.pe.clone().unwrap().imported_functions, 16_383);
        for thunks in [16_385, 16_447, 40_001] {
            let report = analyze("x", &looping_thunks(wide, thunks));
            assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
            assert_eq!(report.pe.clone().unwrap().imported_functions, 16_384);
            assert_eq!(
                found(&report),
                vec![("process-start", 1, vec!["kernel32.dll!WinExec"])]
            );
            assert_bounded(&report);
        }
    }
    // Exactly 16,384 real, distinct imports stay `full`; one more does not.
    let names: Vec<String> = (0..16_385).map(|i| format!("Function{i:05}")).collect();
    let mut refs: Vec<&str> = names.iter().map(String::as_str).collect();
    refs[0] = "CreateProcessW";
    let report = analyze("x", &pe_importing(true, "big.dll", &refs[..16_384]));
    assert_full(&report);
    assert_eq!(report.pe.clone().unwrap().imported_functions, 16_384);
    let report = analyze("x", &pe_importing(true, "big.dll", &refs));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(report.pe.clone().unwrap().imported_functions, 16_384);
    assert_eq!(ids(&report), vec!["process-start"]);
}

#[test]
fn va2_the_function_bound_covers_both_directories_together() {
    let limits = Limits {
        max_imported_functions: 3,
        max_imported_dlls: 2,
        ..Limits::default()
    };
    let mut pe = Pe::with_imports(true, vec![import("a.dll", &["WinExec", "f2"])]);
    pe.delay_imports = vec![import("b.dll", &["f3"])];
    assert_full(&analyze_with("x", &pe.build().bytes, &limits));
    pe.delay_imports = vec![import("b.dll", &["f3", "system"])];
    let report = analyze_with("x", &pe.build().bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(report.pe.clone().unwrap().imported_functions, 3);
    assert_eq!(
        found(&report),
        vec![("process-start", 1, vec!["a.dll!WinExec"])]
    );
    // A third descriptor, in the delay-load directory, passes the DLL bound.
    pe.delay_imports = vec![import("b.dll", &["f3"]), import("c.dll", &[])];
    let report = analyze_with("x", &pe.build().bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(report.pe.unwrap().imported_dlls, 2);
}

#[test]
fn va2_ten_thousand_sections_use_the_first_96_and_keep_the_imports() {
    let mut pe = hostile_base(true);
    // Enough bytes after the headers for 96 section records.
    pe.sections = vec![section(".pad", SECTION_READ, vec![0; 0x1000])];
    let image = pe.build();
    assert_full(&analyze("x", &image.bytes));
    for count in [97u16, 10_000, u16::MAX] {
        let mut bytes = image.bytes.clone();
        put16(&mut bytes, image.coff_offset + 2, count);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(ids(&report), vec!["network", "process-start"]);
        assert_eq!(report.pe.clone().unwrap().imported_functions, 3);
        assert_bounded(&report);
    }
    // The same count in a file too short for 96 records: no section table.
    let short = hostile_base(true).build();
    let mut bytes = short.bytes.clone();
    put16(&mut bytes, short.coff_offset + 2, 10_000);
    let report = analyze("x", &bytes);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(report.pe, None);
}

#[test]
fn va2_names_without_a_terminator_end_the_walk() {
    for wide in [false, true] {
        // The file ends inside the last name.
        let image = hostile_base(wide).build();
        let end = image.bytes.iter().rposition(|&b| b != 0).unwrap() + 1;
        let report = analyze("x", &image.bytes[..end]);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(ids(&report), vec!["process-start"]);

        // No terminator within 4,096 bytes of the name's start.
        let long = "A".repeat(5_000);
        let pe = Pe::with_imports(
            wide,
            vec![import(
                "kernel32.dll",
                &["WinExec", &long, "CreateProcessW"],
            )],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(
            found(&report),
            vec![("process-start", 1, vec!["kernel32.dll!WinExec"])]
        );
        assert_eq!(report.pe.unwrap().imported_functions, 1);

        // Control: 4,095 bytes and a terminator are within the scan.
        let fits = "A".repeat(4_095);
        let pe = Pe::with_imports(
            wide,
            vec![import(
                "kernel32.dll",
                &["WinExec", &fits, "CreateProcessW"],
            )],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        assert_eq!(finding(&report, Capability::ProcessStart).unwrap().count, 2);
    }
}

#[test]
fn va2_an_over_long_name_is_cut_and_the_walk_continues() {
    for wide in [false, true] {
        let long = "B".repeat(337);
        let pe = Pe::with_imports(
            wide,
            vec![
                import("tomlplusplus-3.dll", &[&long, "ordinary"]),
                import("shell32.dll", &["ShellExecuteExW"]),
                import("ws2_32.dll", &[&long]),
            ],
        );
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        let info = report.pe.clone().unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (3, 4));
        assert_eq!(
            found(&report),
            vec![
                (
                    "network",
                    1,
                    vec![format!("ws2_32.dll!{}", "B".repeat(256)).as_str()]
                ),
                ("process-start", 1, vec!["shell32.dll!ShellExecuteExW"]),
            ]
        );
    }
}

#[test]
fn va2_a_clr_header_gives_partial_and_native_imports_are_still_reported() {
    for wide in [false, true] {
        let mut pe = Pe::with_imports(
            wide,
            vec![
                import("mscoree.dll", &["_CorExeMain"]),
                import("kernel32.dll", &["CreateProcessW"]),
            ],
        );
        assert_full(&analyze("x", &pe.build().bytes));
        pe.clr = true;
        let report = analyze("x", &pe.build().bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
        assert_eq!(notes(&report), vec!["managed-code-not-analysed"]);
        assert_eq!(
            found(&report),
            vec![("process-start", 1, vec!["kernel32.dll!CreateProcessW"])]
        );
    }
}

#[test]
fn va2_delay_descriptors_that_hold_addresses_are_not_analysed() {
    let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["WinExec"])]);
    pe.delay_imports = vec![import("ws2_32.dll", &["connect"])];
    let image = pe.build();
    assert_full(&analyze("x", &image.bytes));
    // Attribute bit 0 clear: an old-style descriptor.
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.delay_descriptors[0], 0);
    let report = analyze("x", &bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(notes(&report), vec!["delay-imports"]);
    // No name table: the delay walk cannot name anything.
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.delay_descriptors[0] + 16, 0);
    let report = analyze("x", &bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
}

#[test]
fn va2_several_reasons_report_bounds_first_then_malformed() {
    let mut pe = hostile_base(true);
    pe.clr = true;
    pe.sections = vec![section(".pad", SECTION_READ, vec![0; 0x1000])];
    let image = pe.build();
    assert_state(
        &analyze("x", &image.bytes),
        Analysis::Partial,
        Some(Reason::FormatNotAnalysed),
    );
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.import_descriptors[1] + 12, 0x7000_0000);
    assert_state(
        &analyze("x", &bytes),
        Analysis::Partial,
        Some(Reason::Malformed),
    );
    put16(&mut bytes, image.coff_offset + 2, 200);
    assert_state(
        &analyze("x", &bytes),
        Analysis::Partial,
        Some(Reason::Bounds),
    );
}

#[test]
fn va2_random_damage_never_panics_or_passes_a_bound() {
    let mut rng = Rng(0x5eed_1234_abcd_ef01);
    for wide in [false, true] {
        let mut pe = hostile_base(wide);
        pe.delay_imports = vec![import("wininet.dll", &["InternetOpenW"])];
        pe.sections = vec![section("UPX0", SECTION_EXECUTE, vec![0x90; 0x1200])];
        let image = pe.build();
        let damage_end = image.import_section_offset + image.import_section_raw_size;
        for _ in 0..1_500 {
            let mut bytes = image.bytes.clone();
            for _ in 0..1 + rng.below(6) {
                let at = rng.below(damage_end);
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

/// Every byte of the headers and of the import section, changed three ways
/// (one bit at a time, to 0x00 and to 0xff): a bounded report each time.
#[test]
fn va2_every_single_byte_change_gives_a_bounded_report() {
    for wide in [false, true] {
        let mut pe = hostile_base(wide);
        pe.delay_imports = vec![import("wininet.dll", &["InternetOpenW"])];
        let image = pe.build();
        assert_full(&analyze("x", &image.bytes));
        // The headers up to the end of the section table, then every byte the
        // import structures use (the rest of the section is zero padding).
        let headers = 0..image.section_table_offset + 40;
        let used = image.bytes.iter().rposition(|&b| b != 0).unwrap() + 2;
        let imports = image.import_section_offset..used;
        let mut still_pe = 0u32;
        for at in headers.chain(imports) {
            let original = image.bytes[at];
            let values = (0..8).map(|bit| original ^ (1 << bit)).chain([0x00, 0xff]);
            for value in values.filter(|&value| value != original) {
                let mut bytes = image.bytes.clone();
                bytes[at] = value;
                let report = analyze("x", &bytes);
                assert_bounded(&report);
                still_pe += u32::from(report.format == Format::Pe);
            }
        }
        assert!(still_pe > 5_000, "{still_pe}");
    }
}

// ---------------------------------------------------------------- VA3

#[test]
fn va3_the_jvm_tables_are_exactly_the_documented_names() {
    assert_eq!(inspect::JVM_CLASSES, EXPECTED_JVM_CLASSES);
    assert_eq!(inspect::JVM_PREFIXES, EXPECTED_JVM_PREFIXES);
    assert_eq!(inspect::JVM_METHODS, EXPECTED_JVM_METHODS);
    assert_eq!(inspect::JVM_REFLECTION_PREFIX, "java/lang/reflect/");
    assert_eq!(
        inspect::JVM_REFLECTION_METHODS,
        [
            ("java/lang/Class", "forName"),
            ("java/lang/ClassLoader", "loadClass")
        ]
    );
    assert_eq!(
        inspect::JVM_REFLECTION_LOOKUP_PREFIX,
        ("java/lang/invoke/MethodHandles$Lookup", "find")
    );
}

#[test]
fn va3_every_accepted_class_name_gives_its_capability() {
    for (name, capability) in EXPECTED_JVM_CLASSES {
        let report = analyze("x", &class_referencing(&["java/lang/Object", name]));
        assert_eq!(report.format, Format::Class);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![(capability.id(), 1, vec![name])],
            "{name}"
        );
        assert_eq!(notes(&report), Vec::<&str>::new());
        assert_eq!(report.pe, None);
        assert_eq!(report.members, None);
        // Exact and case-sensitive: a longer name, a shorter name, a changed
        // case, an array of it and a nested class of it all miss.
        for near in [
            format!("{name}X"),
            name[..name.len() - 1].to_string(),
            name.to_ascii_lowercase(),
            format!("[L{name};"),
            format!("{name}$Inner"),
            format!("x/{name}"),
        ] {
            let report = analyze("x", &class_referencing(&[&near]));
            assert_full(&report);
            assert_eq!(found(&report), vec![], "{near}");
        }
    }
}

#[test]
fn va3_every_accepted_prefix_matches_any_class_below_it() {
    for (prefix, capability) in EXPECTED_JVM_PREFIXES {
        let inside = format!("{prefix}some/Deep$Class");
        let report = analyze("x", &class_referencing(&[&inside]));
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![(capability.id(), 1, vec![inside.as_str()])],
            "{prefix}"
        );
        // The package name without its slash, and a sibling package, miss.
        let bare = prefix.trim_end_matches('/');
        for near in [
            bare.to_string(),
            format!("{bare}x/A"),
            format!("x/{prefix}A"),
        ] {
            let report = analyze("x", &class_referencing(&[&near]));
            assert_eq!(found(&report), vec![], "{near}");
        }
    }
}

#[test]
fn va3_every_accepted_method_gives_its_capability_for_both_reference_tags() {
    for (class, method, capability) in EXPECTED_JVM_METHODS {
        let expected = format!("{class}.{method}");
        for interface in [false, true] {
            let mut file = ClassFile::new();
            if interface {
                file.interface_method(class, method);
            } else {
                file.method(class, method);
            }
            let report = analyze("x", &file.build());
            assert_full(&report);
            assert_eq!(
                found(&report),
                vec![(capability.id(), 1, vec![expected.as_str()])],
                "{expected}"
            );
        }
        // Another method of the class, the method on another class, and a
        // longer method name all miss.
        for (near_class, near_method) in [
            (class.to_string(), format!("{method}X")),
            (class.to_string(), "toString".to_string()),
            (format!("{class}X"), method.to_string()),
        ] {
            if EXPECTED_JVM_METHODS
                .iter()
                .any(|(c, m, _)| *c == near_class && *m == near_method)
            {
                continue;
            }
            let report = analyze("x", &class_calling(&near_class, &near_method));
            assert_eq!(found(&report), vec![], "{near_class}.{near_method}");
        }
        // A field reference (tag 9) to the same names is not a method reference.
        let mut file = ClassFile::new();
        let class_index = file.class(class);
        let name_and_type = file.name_and_type(method, "I");
        file.reference(9, class_index, name_and_type);
        assert_eq!(found(&analyze("x", &file.build())), vec![], "{expected}");
    }
}

#[test]
fn va3_a_class_file_and_a_jar_give_the_expected_capabilities() {
    let mut file = ClassFile::new();
    file.class("java/lang/Object");
    file.method("java/lang/Runtime", "exec");
    file.method("java/net/URL", "openStream");
    file.class("java/net/Socket");
    file.class("java/net/URLClassLoader");
    file.method("java/lang/System", "loadLibrary");
    file.method("java/lang/System", "currentTimeMillis");
    let class = file.build();
    let report = analyze("Main.class", &class);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("dynamic-code", 1, vec!["java/net/URLClassLoader"]),
            ("native-library", 1, vec!["java/lang/System.loadLibrary"]),
            (
                "network",
                2,
                vec!["java/net/Socket", "java/net/URL.openStream"]
            ),
            ("process-start", 1, vec!["java/lang/Runtime.exec"]),
        ]
    );

    for jar in [
        zip(&[
            ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\n"),
            ("com/example/Main.class", &class),
        ]),
        deflate_zip(&[
            ("META-INF/", b""),
            ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\n"),
            ("com/example/Main.class", &class),
        ]),
    ] {
        let report = analyze("mod.jar", &jar);
        assert_eq!(report.format, Format::Zip);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![
                (
                    "dynamic-code",
                    1,
                    vec!["com/example/Main.class > java/net/URLClassLoader"]
                ),
                (
                    "native-library",
                    1,
                    vec!["com/example/Main.class > java/lang/System.loadLibrary"]
                ),
                (
                    "network",
                    2,
                    vec![
                        "com/example/Main.class > java/net/Socket",
                        "com/example/Main.class > java/net/URL.openStream"
                    ]
                ),
                (
                    "process-start",
                    1,
                    vec!["com/example/Main.class > java/lang/Runtime.exec"]
                ),
            ]
        );
        assert_eq!(
            report.members,
            Some(Members {
                total: 2,
                analysed: 2,
                pe: 0,
                macho: 0,
                elf: 0,
                class: 1,
                archives: 0,
                skipped: 0,
                truncated: false
            })
        );
        assert_eq!(report.pe, None);
        assert_bounded(&report);
    }
}

#[test]
fn va3_a_long_before_a_methodref_keeps_the_names_correct() {
    let mut file = ClassFile::new();
    file.utf8(b"padding");
    file.long(0x0102_0304_0506_0708);
    file.raw(6, &1.5f64.to_be_bytes(), 2); // Double
    file.method("java/lang/Runtime", "exec");
    file.long(7);
    file.class("java/net/ServerSocket");
    let report = analyze("x", &file.build());
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["java/net/ServerSocket"]),
            ("process-start", 1, vec!["java/lang/Runtime.exec"]),
        ]
    );
}

#[test]
fn va3_entries_that_are_only_sized_do_not_lower_the_analysis() {
    let mut file = ClassFile::new();
    file.raw(3, &[0; 4], 1); // Integer
    file.raw(4, &[0; 4], 1); // Float
    file.raw(8, &[0xff, 0xff], 1); // String with an index outside the pool
    file.raw(9, &[0, 0, 0xff, 0xff], 1); // Fieldref with bad indexes
    file.raw(15, &[1, 0xff, 0xff], 1); // MethodHandle
    file.raw(16, &[0, 0], 1); // MethodType
    file.raw(17, &[0, 0, 0, 0], 1); // Dynamic
    file.raw(18, &[0, 0, 0, 0], 1); // InvokeDynamic
    file.raw(19, &[0, 0], 1); // Module
    file.raw(20, &[0, 0], 1); // Package
    file.name_and_type_at(0, 0); // never followed: no Methodref names it
    file.class("java/net/Socket");
    let report = analyze("x", &file.build());
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network"]);
}

#[test]
fn va3_hostile_constant_pools_are_partial_without_a_panic() {
    type Damage = fn(&mut ClassFile);
    let cases: [(&str, Damage); 14] = [
        ("a Long as the last entry", |f| {
            f.raw(5, &[0; 8], 1);
        }),
        ("a Double as the last entry", |f| {
            f.raw(6, &[0; 8], 1);
        }),
        ("an unknown tag", |f| {
            f.raw(2, &[], 1);
        }),
        ("tag 13", |f| {
            f.raw(13, &[0, 0], 1);
        }),
        ("tag 0", |f| {
            f.raw(0, &[], 1);
        }),
        ("tag 21", |f| {
            f.raw(21, &[0, 0], 1);
        }),
        ("a class name index of 0", |f| {
            f.class_at(0);
        }),
        ("a class name index outside the pool", |f| {
            f.class_at(999);
        }),
        ("a class name index to a Class", |f| {
            let class = f.class("a/B");
            f.class_at(class);
        }),
        ("a class name index to the second slot of a Long", |f| {
            let long = f.long(1);
            f.class_at(long + 1);
        }),
        ("a method whose class index is a Utf8", |f| {
            let utf8 = f.utf8(b"java/lang/Runtime");
            let name_and_type = f.name_and_type("exec", "()V");
            f.reference(10, utf8, name_and_type);
        }),
        ("a method whose name-and-type index is a Class", |f| {
            let class = f.class("java/lang/Runtime");
            f.reference(10, class, class);
        }),
        ("a name-and-type whose name index is a Class", |f| {
            let class = f.class("java/lang/Runtime");
            let bad = f.name_and_type_at(class, class);
            f.reference(11, class, bad);
        }),
        ("a method with indexes outside the pool", |f| {
            f.reference(10, 0xffff, 0xfffe);
        }),
    ];
    for (label, damage) in cases {
        // Control: the same file without the defect is `full`.
        let mut file = ClassFile::new();
        file.class("java/net/Socket");
        assert_full(&analyze("x", &file.build()));
        damage(&mut file);
        let report = analyze("x", &file.build());
        assert_eq!(report.format, Format::Class, "{label}");
        assert_eq!(
            (report.analysis, report.reason),
            (Analysis::Partial, Some(Reason::Malformed)),
            "{label}"
        );
        // What was read before the defect is kept.
        assert_eq!(
            found(&report),
            vec![("network", 1, vec!["java/net/Socket"])],
            "{label}"
        );
        assert_bounded(&report);
    }
}

#[test]
fn va3_a_utf8_length_past_the_end_and_a_truncated_pool() {
    // A Utf8 that declares 65,535 bytes and holds one.
    let mut file = ClassFile::new();
    file.class("java/net/Socket");
    file.raw(1, &[0xff, 0xff, b'a'], 1);
    let report = analyze("x", &file.pool_only());
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["network"]);

    // Every cut inside the constant pool.
    let mut file = ClassFile::new();
    file.class("java/net/Socket");
    file.long(9);
    file.method("java/lang/Runtime", "exec");
    file.class("java/lang/ProcessBuilder");
    let pool = file.pool_only();
    assert_full(&analyze("x", &pool));
    assert_full(&analyze("x", &file.build()));
    for len in 0..pool.len() {
        let report = analyze("x", &pool[..len]);
        assert_bounded(&report);
        if len < 8 {
            assert_ne!(report.format, Format::Class);
        } else {
            assert_eq!(report.format, Format::Class);
            assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        }
    }
    // The first class is complete well before the end: it is kept.
    let report = analyze("x", &pool[..pool.len() - 4]);
    assert!(ids(&report).contains(&"network"));

    // A pool count of 0 or 1 holds no entry.
    let mut empty = ClassFile::new().pool_only();
    assert_full(&analyze("x", &empty));
    empty[8] = 0;
    empty[9] = 0;
    assert_state(
        &analyze("x", &empty),
        Analysis::Partial,
        Some(Reason::Malformed),
    );
}

#[test]
fn va3_reflection_gives_its_note() {
    let cases: [(Vec<u8>, bool); 9] = [
        (class_calling("java/lang/reflect/Method", "invoke"), true),
        (class_referencing(&["java/lang/reflect/Field"]), true),
        (class_calling("java/lang/Class", "forName"), true),
        (class_calling("java/lang/ClassLoader", "loadClass"), true),
        (
            class_calling("java/lang/invoke/MethodHandles$Lookup", "findVirtual"),
            true,
        ),
        (
            class_calling("java/lang/invoke/MethodHandles$Lookup", "find"),
            true,
        ),
        // Controls.
        (
            class_calling("java/lang/invoke/MethodHandles$Lookup", "lookupClass"),
            false,
        ),
        (class_calling("java/lang/Class", "getName"), false),
        (
            class_referencing(&["java/lang/reflection/X", "java/lang/Object"]),
            false,
        ),
    ];
    for (index, (bytes, expected)) in cases.into_iter().enumerate() {
        let report = analyze("x", &bytes);
        assert_full(&report);
        assert_eq!(has(&report, Note::UsesReflection), expected, "case {index}");
        assert_eq!(found(&report), vec![], "case {index}");
    }
    // `find` is a prefix rule on that one class only.
    let report = analyze("x", &class_calling("java/lang/Object", "findVirtual"));
    assert!(!has(&report, Note::UsesReflection));
}

#[test]
fn va3_control_near_miss_references_report_no_capability() {
    let report = analyze(
        "x",
        &class_referencing(&[
            "java/net/SocketAddress",
            "java/net/SocketException",
            "java/lang/ProcessBuilderX",
        ]),
    );
    assert_eq!(report.format, Format::Class);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), Vec::<&str>::new());
}

#[test]
fn va3_random_damage_to_a_class_file_never_panics() {
    let mut file = ClassFile::new();
    file.class("java/net/Socket");
    file.long(3);
    file.method("java/lang/Runtime", "exec");
    file.interface_method("java/lang/reflect/Method", "invoke");
    file.class("io/netty/channel/Channel");
    let base = file.build();
    let mut rng = Rng(0x0dd_ba11_cafe_f00d);
    for _ in 0..3_000 {
        let mut bytes = base.clone();
        for _ in 0..1 + rng.below(4) {
            // Keep the magic and version so the file stays a class file.
            let at = 8 + rng.below(bytes.len() - 8);
            bytes[at] = rng.next_u64() as u8;
        }
        if rng.below(6) == 0 {
            bytes.truncate(8 + rng.below(bytes.len() - 7));
        }
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Class);
        assert_bounded(&report);
    }
}

/// Every value of every constant-pool byte: a bounded report each time, and
/// never `full` with a reference the file does not hold.
#[test]
fn va3_every_single_byte_change_gives_a_bounded_report() {
    let mut file = ClassFile::new();
    file.class("java/net/Socket");
    file.long(3);
    file.method("java/lang/Runtime", "exec");
    file.interface_method("java/lang/reflect/Method", "invoke");
    let base = file.pool_only();
    assert_full(&analyze("x", &base));
    // From the pool count on; the magic and version stay.
    for at in 8..base.len() {
        for value in 0..=255u8 {
            if value == base[at] {
                continue;
            }
            let mut bytes = base.clone();
            bytes[at] = value;
            let report = analyze("x", &bytes);
            assert_eq!(report.format, Format::Class);
            assert_bounded(&report);
            // No change of one byte can add a capability this file lacks.
            for capability in &report.capabilities {
                assert!(
                    matches!(
                        capability.id,
                        Capability::Network | Capability::ProcessStart
                    ),
                    "byte {at} = {value:#04x}: {:?}",
                    capability
                );
            }
        }
    }
}

// ---------------------------------------------------------------- VA4

#[test]
fn va4_the_same_bytes_give_byte_identical_json() {
    let pe = network_pe();
    let first = serde_json::to_string(&analyze("one.dll", &pe)).unwrap();
    let again = serde_json::to_string(&analyze("another-name.bin", &pe)).unwrap();
    assert_eq!(first, again, "the name never enters the report");
    assert_eq!(
        first,
        format!(
            "{{\"schema_version\":1,\"analyzer\":2,\"sha256\":\"{}\",\"size\":{},\
             \"format\":\"pe\",\"analysis\":\"full\",\"reason\":null,\
             \"pe\":{{\"machine\":\"x64\",\"kind\":\"exe\",\"imported_dlls\":1,\
             \"imported_functions\":1}},\
             \"capabilities\":[{{\"id\":\"network\",\"count\":1,\
             \"evidence\":[\"ws2_32.dll!connect\"]}}],\"notes\":[],\"members\":null}}",
            sha256(&pe),
            pe.len()
        )
    );

    // A container, many times over: member order and sets are stable.
    let archive = zip(&[
        ("b/two.class", &exec_class()),
        ("a/one.class", &socket_class()),
        ("c/app.dll", &pe),
        ("d/libx.so", &elf()),
    ]);
    let first = serde_json::to_string(&analyze("x", &archive)).unwrap();
    for _ in 0..5 {
        assert_eq!(
            serde_json::to_string(&analyze("x", &archive)).unwrap(),
            first
        );
    }
    assert_eq!(
        first,
        format!(
            "{{\"schema_version\":1,\"analyzer\":2,\"sha256\":\"{}\",\"size\":{},\
             \"format\":\"zip\",\"analysis\":\"partial\",\"reason\":\"format-not-analysed\",\
             \"pe\":null,\
             \"capabilities\":[{{\"id\":\"network\",\"count\":2,\
             \"evidence\":[\"a/one.class > java/net/Socket\",\"c/app.dll > ws2_32.dll!connect\"]}},\
             {{\"id\":\"process-start\",\"count\":1,\
             \"evidence\":[\"b/two.class > java/lang/Runtime.exec\"]}}],\"notes\":[],\
             \"members\":{{\"total\":4,\"analysed\":4,\"pe\":1,\"macho\":0,\"elf\":1,\"class\":2,\"archives\":0,\
             \"skipped\":0,\"truncated\":false}}}}",
            sha256(&archive),
            archive.len()
        )
    );
}

#[test]
fn va4_a_one_byte_change_in_an_import_changes_the_report() {
    let image = Pe::with_imports(true, vec![import("ws2_32.dll", &["connect"])]).build();
    let before = analyze("x", &image.bytes);
    // The last letter of the function name.
    let mut bytes = image.bytes.clone();
    let name = image.hint_names[0] + 2;
    assert_eq!(&bytes[name..name + 7], b"connect");
    bytes[name + 6] = b'u';
    let after = analyze("x", &bytes);
    assert_ne!(before.sha256, after.sha256);
    assert_eq!(
        found(&before),
        vec![("network", 1, vec!["ws2_32.dll!connect"])]
    );
    assert_eq!(
        found(&after),
        vec![("network", 1, vec!["ws2_32.dll!connecu"])]
    );
    // One letter of the DLL name: the capability goes.
    let mut bytes = image.bytes.clone();
    let dll = image.dll_names[0];
    assert_eq!(&bytes[dll..dll + 10], b"ws2_32.dll");
    bytes[dll] = b'x';
    let after = analyze("x", &bytes);
    assert_eq!(found(&after), vec![]);
    assert_ne!(
        serde_json::to_string(&before).unwrap(),
        serde_json::to_string(&after).unwrap()
    );
}

#[test]
fn va4_a_stored_report_with_an_unknown_field_is_refused() {
    let report = analyze("x", &zip(&[("a.class", &socket_class())]));
    let json = serde_json::to_string(&report).unwrap();
    assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    for (from, to) in [
        (
            "{\"schema_version\"",
            "{\"level\":\"reviewed\",\"schema_version\"",
        ),
        ("\"total\":1", "\"total\":1,\"extra\":0"),
        ("\"count\":1", "\"count\":1,\"score\":0"),
        ("\"format\":\"zip\"", "\"format\":\"msi\""),
        ("\"analysis\":\"full\"", "\"analysis\":\"ok\""),
        ("\"id\":\"network\"", "\"id\":\"harmless\""),
    ] {
        assert!(json.contains(from), "{from}");
        let changed = json.replacen(from, to, 1);
        assert!(serde_json::from_str::<Report>(&changed).is_err(), "{to}");
    }
    let pe = serde_json::to_string(&analyze("x", &network_pe())).unwrap();
    let changed = pe.replacen("\"kind\":\"exe\"", "\"kind\":\"exe\",\"signed\":true", 1);
    assert_ne!(changed, pe);
    assert!(serde_json::from_str::<Report>(&changed).is_err());
}

#[test]
fn va4_the_default_limits_are_the_documented_bounds() {
    let limits = Limits::default();
    assert_eq!(limits.max_layers, 4);
    assert_eq!(limits.max_archive_entries, 16_384);
    assert_eq!(limits.max_archive_bytes, 512 * 1024 * 1024);
    assert_eq!(limits.max_member_bytes, 128 * 1024 * 1024);
    assert_eq!(limits.max_members, 65_536);
    assert_eq!(limits.max_decoded_bytes, 1024 * 1024 * 1024);
    assert_eq!(limits.max_sections, 96);
    assert_eq!(limits.max_imported_dlls, 512);
    assert_eq!(limits.max_imported_functions, 16_384);
    assert_eq!(limits.max_name_bytes, 256);
    assert_eq!(limits.max_name_scan_bytes, 4_096);
    assert_eq!(limits.max_evidence, 8);
    assert_eq!(limits.max_evidence_bytes, 300);
    assert_eq!(limits.entropy_min_bytes, 4_096);
    let bytes = network_pe();
    assert_eq!(analyze("x", &bytes), analyze_with("x", &bytes, &limits));
}

/// One check that does not share the builder's idea of the layout: the running
/// test program, produced by the real linker.
#[test]
fn va4_the_running_test_program_is_read_as_its_platform_format() {
    let path = std::env::current_exe().unwrap();
    let bytes = std::fs::read(path).unwrap();
    let report = analyze("self", &bytes);
    assert_bounded(&report);
    assert_eq!(report.size, bytes.len() as u64);
    assert_eq!(report.sha256, sha256(&bytes));
    if cfg!(windows) {
        assert_eq!(report.format, Format::Pe);
        assert_full(&report);
        let info = report.pe.clone().unwrap();
        assert_eq!(info.kind, PeKind::Exe);
        assert_eq!(
            info.machine,
            if cfg!(target_arch = "x86_64") {
                Machine::X64
            } else if cfg!(target_arch = "aarch64") {
                Machine::Arm64
            } else if cfg!(target_arch = "x86") {
                Machine::X86
            } else {
                Machine::Other
            }
        );
        assert!(info.imported_dlls >= 2, "{info:?}");
        assert!(info.imported_functions >= 20, "{info:?}");
        assert!(!has(&report, Note::NoImports));
        assert!(!has(&report, Note::PackerSection));
        assert!(!has(&report, Note::ManagedCodeNotAnalysed));
    } else if cfg!(target_os = "macos") {
        // A thin program for the architecture the tests were built for, with
        // a large symbol table ahead of its imports (row TV7).
        assert_eq!(report.format, Format::Macho);
        assert_full(&report);
        let info = report.macho.clone().unwrap();
        assert!(!info.fat);
        assert_eq!(info.slices.len(), 1);
        let slice = &info.slices[0];
        assert_eq!(slice.kind, MachoKind::Exe);
        assert_eq!(
            slice.machine,
            if cfg!(target_arch = "aarch64") {
                Machine::Arm64
            } else if cfg!(target_arch = "x86_64") {
                Machine::X64
            } else {
                Machine::Other
            }
        );
        assert!(slice.linked_libraries >= 1, "{slice:?}");
        assert!(slice.imported_symbols >= 20, "{slice:?}");
        assert!(!has(&report, Note::NoImports));
        assert!(!has(&report, Note::HighEntropySection));
    } else {
        assert_eq!(report.format, Format::Elf);
        assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
    }
}

// ---------------------------------------------------------------- VA11

/// Header-only executables are full in all four forms; ELF stays unanalysed.
#[test]
fn va11_macho_headers_are_full_and_elf_is_not_analysed() {
    for wide in [false, true] {
        for big in [false, true] {
            let report = analyze("x", &macho(wide, big));
            assert_eq!(report.format, Format::Macho);
            assert_full(&report);
            assert_eq!(notes(&report), vec!["no-imports"]);
            assert_eq!(found(&report), vec![]);
            assert_eq!(report.macho.unwrap().slices.len(), 1);
        }
    }
    for (bytes, format, reason) in [
        (fat_macho(2), Format::Macho, Reason::Malformed),
        (elf(), Format::Elf, Reason::FormatNotAnalysed),
    ] {
        let report = analyze("x", &bytes);
        assert_eq!(report.format, format);
        assert_state(&report, Analysis::None, Some(reason));
        assert_eq!(report.macho, None);
        assert_eq!(found(&report), vec![]);
    }
    assert_eq!(
        analyze("x", &[0xcf, 0xfa, 0xed, 0xfe]).format,
        Format::Macho
    );
    assert_eq!(analyze("x", b"\x7fELF").format, Format::Elf);
    assert_eq!(analyze("x", b"\x7fEL").format, Format::Unknown);
}

#[test]
fn va11_cafebabe_is_macho_below_45_and_class_from_45() {
    let report = analyze("x", &fat_macho(44));
    assert_eq!(report.format, Format::Macho);
    // The fixture's architecture table ends early and names no slice.
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    // The same eight bytes with 45: a class file of major version 45.
    let report = analyze("x", &fat_macho(45));
    assert_eq!(report.format, Format::Class);
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 44]).format,
        Format::Macho
    );
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 45]).format,
        Format::Class
    );
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 0]).format,
        Format::Macho
    );
    // A minor version makes the count far above 45 and the major is below 45.
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 3, 0, 44]).format,
        Format::Macho
    );
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 3, 0, 45]).format,
        Format::Class
    );
    // Too short to hold either field.
    assert_eq!(
        analyze("x", &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0]).format,
        Format::Macho
    );
    // A real class file from the builder.
    let mut modern = ClassFile::new();
    modern.major = 65;
    modern.class("java/lang/Object");
    assert_eq!(analyze("x", &modern.build()).format, Format::Class);
}

#[test]
fn va11_empty_input_and_other_bytes_are_unknown() {
    let report = analyze("x", &[]);
    assert_eq!(report.format, Format::Unknown);
    assert_state(&report, Analysis::None, Some(Reason::Empty));
    assert_eq!(report.size, 0);
    assert_eq!(
        report.sha256,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_bounded(&report);

    let mut rng = Rng(42);
    let random: Vec<u8> = (0..4096).map(|_| rng.next_u64() as u8).collect();
    for bytes in [
        random.as_slice(),
        b"plain text\n",
        b"MZ",
        b"MZ this is a DOS program with no PE header at all, padded past 0x40 bytes....",
        b"PK\x03\x04 a local header with no end record",
        b"7z",
        &[0u8; 100],
    ] {
        let report = analyze("x", bytes);
        assert_eq!(
            report.format,
            Format::Unknown,
            "{:?}",
            &bytes[..2.min(bytes.len())]
        );
        assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
        assert_eq!(report.members, None);
        assert_bounded(&report);
    }
}

#[test]
fn va11_a_bare_end_record_signature_is_not_a_zip() {
    // The signature with a comment length that does not end at the end of the file.
    let mut bytes = b"junk".to_vec();
    bytes.extend(zip_entries(&[], 4));
    assert_eq!(analyze("x", &bytes).format, Format::Zip);
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(analyze("x", &longer).format, Format::Unknown);
    let mut shorter = bytes.clone();
    shorter.pop();
    assert_eq!(analyze("x", &shorter).format, Format::Unknown);
    // A comment that does end at the end of the file is fine.
    let mut commented = bytes.clone();
    let at = commented.len() - 2;
    put16(&mut commented, at, 5);
    commented.extend(b"hello");
    let report = analyze("x", &commented);
    assert_eq!(report.format, Format::Zip);
    assert_full(&report);
}

#[test]
fn va11_a_pe_with_a_jar_appended_and_offsets_rewritten_reports_both() {
    for wide in [false, true] {
        let pe = pe_importing(wide, "kernel32.dll", &["CreateProcessW"]);
        let bytes = append_zip(
            &pe,
            &[
                entry("pkg/Net.class", &socket_class()),
                entry("readme.txt", b"hi"),
            ],
            true,
        );
        let report = analyze("setup.exe", &bytes);
        assert_eq!(report.format, Format::Pe);
        assert_full(&report);
        assert_eq!(
            found(&report),
            vec![
                ("network", 1, vec!["pkg/Net.class > java/net/Socket"]),
                ("process-start", 1, vec!["kernel32.dll!CreateProcessW"]),
            ]
        );
        assert_eq!(notes(&report), vec!["archive-appended"]);
        assert_eq!(
            report.members,
            Some(Members {
                total: 2,
                analysed: 2,
                pe: 0,
                macho: 0,
                elf: 0,
                class: 1,
                archives: 0,
                skipped: 0,
                truncated: false
            })
        );
        assert_eq!(report.pe.clone().unwrap().imported_functions, 1);
        assert_bounded(&report);
    }
}

#[test]
fn va11_a_pe_followed_by_a_bare_empty_end_record_still_reports_its_imports() {
    let pe = pe_importing(true, "kernel32.dll", &["CreateProcessW"]);
    let expected = vec![("process-start", 1, vec!["kernel32.dll!CreateProcessW"])];
    // The directory offset points at the end record itself: an empty archive.
    let report = analyze("x", &append_zip(&pe, &[], true));
    assert_eq!(report.format, Format::Pe);
    assert_full(&report);
    assert_eq!(found(&report), expected);
    assert_eq!(notes(&report), vec!["archive-appended"]);
    assert_eq!(report.members, Some(Members::default()));
    // The directory offset is 0, which is not where the end record is.
    let report = analyze("x", &append_zip(&pe, &[], false));
    assert_eq!(report.format, Format::Pe);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(found(&report), expected);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
}

#[test]
fn va11_a_pe_with_a_jar_appended_and_offsets_not_rewritten_is_unreadable() {
    let pe = pe_importing(true, "kernel32.dll", &["CreateProcessW"]);
    let bytes = append_zip(&pe, &[entry("pkg/Net.class", &socket_class())], false);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Pe);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(
        found(&report),
        vec![("process-start", 1, vec!["kernel32.dll!CreateProcessW"])]
    );
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);
    // Control: the JAR on its own, with the same offsets, is read.
    let jar = zip_entries(&[entry("pkg/Net.class", &socket_class())], 0);
    let report = analyze("x", &jar);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network"]);
}

#[test]
fn va11_a_7z_with_a_zip_appended_has_the_members_of_both_analysed() {
    let seven = seven_zip(&[("inner/app.dll", &network_pe()), ("notes.txt", b"hello")]);
    let report = analyze("x", &seven);
    assert_eq!(report.format, Format::Sevenz);
    assert_full(&report);
    assert_eq!(notes(&report), Vec::<&str>::new());

    let bytes = append_zip(&seven, &[entry("Run.class", &exec_class())], true);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Sevenz);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["inner/app.dll > ws2_32.dll!connect"]),
            (
                "process-start",
                1,
                vec!["Run.class > java/lang/Runtime.exec"]
            ),
        ]
    );
    assert_eq!(notes(&report), vec!["archive-appended"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 3,
            analysed: 3,
            pe: 1,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 0,
            truncated: false
        })
    );
    assert_bounded(&report);
}

#[test]
fn va11_other_start_formats_with_a_zip_appended_keep_their_format() {
    for (host, format) in [
        (macho(true, false), Format::Macho),
        (elf(), Format::Elf),
        (socket_class(), Format::Class),
    ] {
        let bytes = append_zip(&host, &[entry("Run.class", &exec_class())], true);
        let report = analyze("x", &bytes);
        assert_eq!(report.format, format);
        assert!(has(&report, Note::ArchiveAppended));
        assert!(ids(&report).contains(&"process-start"));
        assert_eq!(report.members.clone().unwrap().total, 1);
        if format == Format::Class {
            assert_full(&report);
            assert_eq!(ids(&report), vec!["network", "process-start"]);
        } else if format == Format::Macho {
            assert_full(&report);
            assert!(has(&report, Note::NoImports));
        } else {
            // The members were read; the file's own code was not.
            assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
        }
        assert_bounded(&report);
    }
}

#[test]
fn va11_control_the_name_never_decides_the_format() {
    let report = analyze("x.dll", &elf());
    assert_eq!(report.format, Format::Elf);
    assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
    assert_eq!(analyze("x.jar", &network_pe()).format, Format::Pe);
    assert_eq!(analyze("x.exe", &socket_class()).format, Format::Class);
    assert_eq!(analyze("x.txt", &zip(&[("a", b"b")])).format, Format::Zip);
    assert_eq!(
        analyze("x.zip", &seven_zip(&[("a", b"b")])).format,
        Format::Sevenz
    );
    assert_eq!(analyze("x.class", b"text").format, Format::Unknown);
}

// ---------------------------------------------------------------- VA12

#[test]
fn va12_a_7z_and_a_zip_holding_the_same_files_give_the_same_findings() {
    let pe = network_pe();
    let class = exec_class();
    let files: [(&str, &[u8]); 5] = [
        ("bin/app.dll", &pe),
        ("lib/Run.class", &class),
        ("docs/readme.txt", b"just text"),
        ("empty.bin", b""),
        ("lib/native.so", &elf()),
    ];
    let reports = [
        analyze("x", &zip(&files)),
        analyze("x", &deflate_zip(&files)),
        analyze("x", &seven_zip(&files)),
    ];
    let expected = Members {
        total: 5,
        analysed: 5,
        pe: 1,
        macho: 0,
        elf: 1,
        class: 1,
        archives: 0,
        skipped: 0,
        truncated: false,
    };
    for report in &reports {
        assert_eq!(report.members, Some(expected.clone()));
        assert_eq!(
            found(report),
            vec![
                ("network", 1, vec!["bin/app.dll > ws2_32.dll!connect"]),
                (
                    "process-start",
                    1,
                    vec!["lib/Run.class > java/lang/Runtime.exec"]
                ),
            ]
        );
        // The ELF member is recognised and not analysed.
        assert_state(report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
        assert_eq!(notes(report), Vec::<&str>::new());
        assert_bounded(report);
    }
    assert_eq!(reports[0].capabilities, reports[2].capabilities);
    assert_eq!(reports[0].format, Format::Zip);
    assert_eq!(reports[2].format, Format::Sevenz);
}

#[test]
fn va12_control_a_clean_archive_is_full_with_no_note() {
    let files: [(&str, &[u8]); 4] = [
        ("dir/", b""),
        ("dir/app.dll", &network_pe()),
        ("dir/readme.txt", b"just text"),
        ("dir/zero", b""),
    ];
    for bytes in [zip(&files), deflate_zip(&files)] {
        let report = analyze("x", &bytes);
        assert_full(&report);
        assert_eq!(notes(&report), Vec::<&str>::new());
        // The directory entry is not a member; the 0-byte file is.
        assert_eq!(
            report.members,
            Some(Members {
                total: 3,
                analysed: 3,
                pe: 1,
                macho: 0,
                elf: 0,
                class: 0,
                archives: 0,
                skipped: 0,
                truncated: false
            })
        );
    }
    // A 7z directory entry is not a member either.
    let seven = seven_zip(&files);
    assert_eq!(
        seven,
        seven_zip(&files),
        "the fixture writer is deterministic"
    );
    let report = analyze("x", &seven);
    assert_full(&report);
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(
        report.members,
        Some(Members {
            total: 3,
            analysed: 3,
            pe: 1,
            macho: 0,
            elf: 0,
            class: 0,
            archives: 0,
            skipped: 0,
            truncated: false
        })
    );
    assert_eq!(report.capabilities, analyze("x", &zip(&files)).capabilities);
    // An archive with no member at all.
    let report = analyze("x", &zip(&[]));
    assert_eq!(report.format, Format::Zip);
    assert_full(&report);
    assert_eq!(report.members, Some(Members::default()));
}

#[test]
fn va12_archives_at_layers_1_to_4_are_opened_and_the_fifth_is_not() {
    let class = socket_class();
    // zip(1) > zip(2) > zip(3) > jar(4) > class
    let four = nest(&class, &["Net.class", "mods/inner.jar", "l3.zip", "l2.zip"]);
    let report = analyze("x", &four);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![(
            "network",
            1,
            vec!["l2.zip > l3.zip > mods/inner.jar > Net.class > java/net/Socket"]
        )]
    );
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(
        report.members,
        Some(Members {
            total: 4,
            analysed: 4,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 3,
            skipped: 0,
            truncated: false
        })
    );

    // One more level: the JAR is now inside a layer-4 archive.
    let five = nest(
        &class,
        &["Net.class", "mods/inner.jar", "l4.zip", "l3.zip", "l2.zip"],
    );
    let report = analyze("x", &five);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["members-skipped", "nested-too-deep"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 4,
            analysed: 3,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 0,
            archives: 3,
            skipped: 1,
            truncated: false
        })
    );
    assert_bounded(&report);

    // A file that is not an archive is still analysed inside a layer-4 archive
    // whatever sits beside it, and a 7z found too deep is recognised too.
    let seven = seven_zip(&[("a.class", &class)]);
    let pe = network_pe();
    let layer4 = zip(&[("deep.7z", &seven), ("app.dll", &pe)]);
    let bytes = nest(&layer4, &["l4.zip", "l3.zip", "l2.zip"]);
    let report = analyze("x", &bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(
        found(&report),
        vec![(
            "network",
            1,
            vec!["l2.zip > l3.zip > l4.zip > app.dll > ws2_32.dll!connect"]
        )]
    );
    assert_eq!(notes(&report), vec!["members-skipped", "nested-too-deep"]);
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.skipped, members.archives, members.pe),
        (5, 1, 3, 1)
    );

    // The layer limit is a field of `Limits`.
    let limits = Limits {
        max_layers: 5,
        ..Limits::default()
    };
    let report = analyze_with("x", &five, &limits);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network"]);
    let limits = Limits {
        max_layers: 1,
        ..Limits::default()
    };
    let report = analyze_with(
        "x",
        &zip(&[("inner.jar", &zip(&[("a.class", &class)]))]),
        &limits,
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert!(has(&report, Note::NestedTooDeep));
    assert_eq!(found(&report), vec![]);
}

#[test]
fn va12_a_name_never_decides_whether_a_member_is_analysed() {
    let entries = [
        entry("Aux.class", &class_referencing(&["java/net/Socket"])),
        entry("a.class", &class_calling("java/lang/Runtime", "exec")),
        entry("A.class", &class_referencing(&["java/net/URLClassLoader"])),
        entry_bytes(
            b"\x1b[2J\x1b[31mred.class",
            &class_calling("java/lang/System", "loadLibrary"),
        ),
        entry(
            "../../outside/CON.dll",
            &pe_importing(true, "advapi32.dll", &["RegSetValueExW"]),
        ),
        entry(
            "x/",
            &pe_importing(true, "advapi32.dll", &["CreateServiceW"]),
        ),
        entry(
            "C:\\abs\\trailing. ",
            &pe_importing(true, "k.dll", &["WriteProcessMemory"]),
        ),
        // A name that is not UTF-8, without the UTF-8 flag.
        ZipEntry {
            flags: 0,
            ..entry_bytes(
                b"\xff\xfe.bin",
                &pe_importing(true, "advapi32.dll", &["CredReadW"]),
            )
        },
    ];
    let report = analyze("x", &zip_entries(&entries, 0));
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            (
                "credential-store",
                1,
                vec!["\\xff\\xfe.bin > advapi32.dll!CredReadW"]
            ),
            ("dynamic-code", 1, vec!["A.class > java/net/URLClassLoader"]),
            (
                "native-library",
                1,
                vec!["\\x1b[2J\\x1b[31mred.class > java/lang/System.loadLibrary"]
            ),
            ("network", 1, vec!["Aux.class > java/net/Socket"]),
            (
                "process-injection",
                1,
                vec!["C:\\x5cabs\\x5ctrailing.  > k.dll!WriteProcessMemory"]
            ),
            ("process-start", 1, vec!["a.class > java/lang/Runtime.exec"]),
            (
                "registry-write",
                1,
                vec!["../../outside/CON.dll > advapi32.dll!RegSetValueExW"]
            ),
            (
                "service-control",
                1,
                vec!["x/ > advapi32.dll!CreateServiceW"]
            ),
        ]
    );
    assert_eq!(notes(&report), Vec::<&str>::new());
    let members = report.members.clone().unwrap();
    assert_eq!(
        (members.total, members.analysed, members.skipped),
        (8, 8, 0)
    );
    assert_eq!((members.pe, members.class), (4, 4));
    assert_bounded(&report);
}

#[test]
fn va12_two_members_with_the_same_name_are_partial() {
    let entries = [
        entry("pkg/A.class", &socket_class()),
        entry("pkg/B.class", &class_referencing(&["java/lang/Object"])),
        entry("pkg/A.class", &exec_class()),
    ];
    let report = analyze("x", &zip_entries(&entries, 0));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(
        notes(&report),
        vec!["duplicate-member-names", "members-skipped"]
    );
    let members = report.members.clone().unwrap();
    assert_eq!(
        (members.total, members.analysed, members.skipped),
        (3, 2, 1)
    );
    // One of the two is read; the report never claims both.
    assert_eq!(report.capabilities.len(), 1);
    assert_bounded(&report);
    // Control: distinct names.
    let mut distinct = entries.to_vec();
    distinct[2].name = b"pkg/C.class".to_vec();
    let report = analyze("x", &zip_entries(&distinct, 0));
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
}

#[test]
fn va12_encrypted_and_unsupported_members_are_skipped_and_the_rest_analysed() {
    let good = entry("good/Net.class", &socket_class());
    let encrypted = ZipEntry {
        flags: 0x801,
        ..entry("secret/Run.class", &exec_class())
    };
    let unsupported = ZipEntry {
        method: 12, // bzip2: not built into this crate
        ..entry("packed/app.dll", &network_pe())
    };
    let also_good = entry(
        "good/app.dll",
        &pe_importing(true, "kernel32.dll", &["WinExec"]),
    );
    let all = [
        good.clone(),
        encrypted.clone(),
        unsupported.clone(),
        also_good.clone(),
    ];
    let report = analyze("x", &zip_entries(&all, 0));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(notes(&report), vec!["members-skipped"]);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["good/Net.class > java/net/Socket"]),
            (
                "process-start",
                1,
                vec!["good/app.dll > kernel32.dll!WinExec"]
            ),
        ]
    );
    assert_eq!(
        report.members,
        Some(Members {
            total: 4,
            analysed: 2,
            pe: 1,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 2,
            truncated: false
        })
    );
    assert_bounded(&report);

    // Each kind alone, including the other encryption marks. The data of every
    // one of these is a readable class or PE that would report a capability,
    // so a member read by mistake would show.
    let strong = ZipEntry {
        flags: 0x840,
        ..entry("secret/Run.class", &exec_class())
    };
    // A well-formed AES member: bit 0, method 99 and the AE-x extra field.
    let aes = ZipEntry {
        flags: 0x801,
        method: 99,
        extra: AES_EXTRA.to_vec(),
        ..entry("secret/Run.class", &exec_class())
    };
    // The same without bit 0: only method 99 marks it.
    let aes_by_method = ZipEntry {
        flags: 0x800,
        ..aes.clone()
    };
    // The AE-x extra field alone, on a member that declares "stored".
    let aes_by_extra = ZipEntry {
        extra: AES_EXTRA.to_vec(),
        ..entry("secret/Run.class", &exec_class())
    };
    let zstd = ZipEntry {
        method: 93,
        ..entry("packed/app.dll", &network_pe())
    };
    let lzma = ZipEntry {
        method: 14,
        ..entry("packed/app.dll", &network_pe())
    };
    for (label, bad) in [
        ("ZipCrypto bit", encrypted),
        ("bzip2", unsupported),
        ("strong-encryption bit", strong),
        ("AES", aes),
        ("AES by method", aes_by_method),
        ("AES by extra field", aes_by_extra),
        ("zstd", zstd),
        ("lzma", lzma),
    ] {
        for entries in [[good.clone(), bad.clone()], [bad, good.clone()]] {
            let report = analyze("x", &zip_entries(&entries, 0));
            assert_eq!(
                (report.analysis, report.reason),
                (Analysis::Partial, Some(Reason::Bounds)),
                "{label}: {:?}",
                notes(&report)
            );
            assert_eq!(notes(&report), vec!["members-skipped"], "{label}");
            assert_eq!(ids(&report), vec!["network"], "{label}");
            let members = report.members.unwrap();
            assert_eq!(
                (members.total, members.analysed, members.skipped),
                (2, 1, 1),
                "{label}"
            );
        }
    }
    // Control.
    let report = analyze("x", &zip_entries(&[good, also_good], 0));
    assert_full(&report);
}

/// Method 99 without the AE-x extra field is not a well-formed AES member: the
/// `zip` crate refuses the whole directory, so the archive is not opened.
#[test]
fn va12_a_method_99_member_without_its_extra_field_closes_the_archive() {
    let good = entry("good/Net.class", &socket_class());
    let broken = ZipEntry {
        method: 99,
        ..entry("secret/Run.class", &exec_class())
    };
    let bytes = zip_entries(&[good.clone(), broken.clone()], 0);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Zip);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);
    // Nested, the parent counts it as skipped and reads the rest.
    let class = class_calling("java/lang/System", "loadLibrary");
    let report = analyze("x", &zip(&[("inner.jar", &bytes), ("ok.class", &class)]));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["native-library"]);
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.analysed, members.skipped),
        (2, 1, 1)
    );
    // Control: with the extra field the archive opens and one member is skipped.
    let whole = ZipEntry {
        extra: AES_EXTRA.to_vec(),
        ..broken
    };
    let report = analyze("x", &zip_entries(&[good, whole], 0));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(notes(&report), vec!["members-skipped"]);
}

#[test]
fn va12_a_wrong_size_or_checksum_skips_that_member_only() {
    let good = entry("good.class", &socket_class());
    let wrong_crc = ZipEntry {
        crc: Some(0xdead_beef),
        ..entry("crc.class", &exec_class())
    };
    let longer = ZipEntry {
        declared_size: Some(exec_class().len() as u32 + 10),
        ..entry("long.class", &exec_class())
    };
    let shorter = ZipEntry {
        declared_size: Some(10),
        ..entry("short.class", &exec_class())
    };
    for bad in [wrong_crc, longer, shorter] {
        let label = String::from_utf8_lossy(&bad.name).to_string();
        let report = analyze("x", &zip_entries(&[bad, good.clone()], 0));
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(notes(&report), vec!["members-skipped"], "{label}");
        assert_eq!(ids(&report), vec!["network"], "{label}");
        let members = report.members.unwrap();
        assert_eq!((members.total, members.skipped), (2, 1), "{label}");
    }
}

#[test]
fn va12_a_budget_leaves_members_undecoded_and_sets_truncated() {
    let class = socket_class();
    let pe = pe_importing(true, "kernel32.dll", &["WinExec"]);
    let archive = zip(&[("a/Net.class", &class), ("b/app.dll", &pe)]);
    // Control: both fit.
    let roomy = Limits {
        max_decoded_bytes: (class.len() + pe.len()) as u64,
        ..Limits::default()
    };
    let report = analyze_with("x", &archive, &roomy);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);

    // The byte budget holds the first member only.
    let tight = Limits {
        max_decoded_bytes: (class.len() + pe.len() - 1) as u64,
        ..Limits::default()
    };
    let report = analyze_with("x", &archive, &tight);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 1,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 1,
            truncated: true
        })
    );

    // The member budget: one member, then the rest is listed and skipped.
    let one = Limits {
        max_members: 1,
        ..Limits::default()
    };
    let report = analyze_with("x", &archive, &one);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.skipped, members.truncated),
        (2, 1, true)
    );

    // The same budgets on a 7z.
    let seven = seven_zip(&[("a/Net.class", &class), ("b/app.dll", &pe)]);
    assert_full(&analyze_with("x", &seven, &roomy));
    for limits in [&tight, &one] {
        let report = analyze_with("x", &seven, limits);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
        let members = report.members.unwrap();
        assert_eq!(
            (members.total, members.skipped, members.truncated),
            (2, 1, true)
        );
        assert_eq!(report.capabilities.len(), 1);
    }
}

#[test]
fn va12_a_nested_archive_past_the_budget_is_not_decoded() {
    let class = socket_class();
    let inner = zip(&[("Net.class", &class)]);
    let outer = zip(&[("first.txt", b"0123456789"), ("lib/inner.jar", &inner)]);
    // Control.
    let roomy = Limits {
        max_decoded_bytes: (10 + inner.len() + class.len()) as u64,
        ..Limits::default()
    };
    assert_full(&analyze_with("x", &outer, &roomy));

    // The nested archive's declared size exceeds what is left: not decoded.
    let limits = Limits {
        max_decoded_bytes: (10 + inner.len() - 1) as u64,
        ..Limits::default()
    };
    let report = analyze_with("x", &outer, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 1,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 0,
            archives: 0,
            skipped: 1,
            truncated: true
        })
    );

    // The nested archive fits; its member does not.
    let limits = Limits {
        max_decoded_bytes: (10 + inner.len()) as u64,
        ..Limits::default()
    };
    let report = analyze_with("x", &outer, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 3,
            analysed: 2,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 0,
            archives: 1,
            skipped: 1,
            truncated: true
        })
    );

    // Once the member budget is spent no further archive is opened.
    let limits = Limits {
        max_members: 2,
        ..Limits::default()
    };
    let report = analyze_with("x", &outer, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 1,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 0,
            archives: 0,
            skipped: 1,
            truncated: true
        })
    );
}

#[test]
fn va12_size_bounds_skip_a_member_without_truncating() {
    let class = socket_class();
    let pe = pe_importing(true, "kernel32.dll", &["WinExec"]);
    assert!(pe.len() > class.len());
    let archive = zip(&[("a/Net.class", &class), ("b/app.dll", &pe)]);
    for limits in [
        // The per-member bound.
        Limits {
            max_member_bytes: class.len() as u64,
            ..Limits::default()
        },
        // The per-archive total.
        Limits {
            max_archive_bytes: (class.len() + pe.len() - 1) as u64,
            ..Limits::default()
        },
    ] {
        let report = analyze_with("x", &archive, &limits);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(ids(&report), vec!["network"]);
        assert_eq!(notes(&report), vec!["members-skipped"]);
        let members = report.members.clone().unwrap();
        assert_eq!(
            (members.total, members.skipped, members.truncated),
            (2, 1, false)
        );
        assert_bounded_with_note_rules(&report);
    }
    // The same two bounds on a 7z.
    let seven = seven_zip(&[("a/Net.class", &class), ("b/app.dll", &pe)]);
    for limits in [
        Limits {
            max_member_bytes: class.len() as u64,
            ..Limits::default()
        },
        Limits {
            max_archive_bytes: (class.len() + pe.len() - 1) as u64,
            ..Limits::default()
        },
    ] {
        let report = analyze_with("x", &seven, &limits);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(notes(&report), vec!["members-skipped"]);
        let members = report.members.clone().unwrap();
        assert_eq!(
            (members.total, members.skipped, members.truncated),
            (2, 1, false)
        );
    }
}

/// `assert_bounded` without the checks that assume the default limits.
#[track_caller]
fn assert_bounded_with_note_rules(report: &Report) {
    let members = report.members.clone().unwrap();
    assert_eq!(members.analysed + members.skipped, members.total);
    assert_eq!(members.truncated, has(report, Note::Truncated));
    assert_eq!(members.skipped > 0, has(report, Note::MembersSkipped));
}

#[test]
fn va12_an_archive_over_the_entry_limit_is_not_opened() {
    let limits = Limits {
        max_archive_entries: 2,
        ..Limits::default()
    };
    let class = socket_class();
    let three = zip(&[("a.class", &class), ("b.txt", b"b"), ("c.txt", b"c")]);
    let two = zip(&[("a.class", &class), ("b.txt", b"b")]);
    assert_full(&analyze_with("x", &two, &limits));
    for (bytes, format) in [
        (three.clone(), Format::Zip),
        (
            seven_zip(&[("a.class", &class), ("b.txt", b"b"), ("c.txt", b"c")]),
            Format::Sevenz,
        ),
    ] {
        // At layer 1 nothing was read.
        let report = analyze_with("x", &bytes, &limits);
        assert_eq!(report.format, format);
        assert_state(&report, Analysis::None, Some(Reason::Bounds));
        assert_eq!(found(&report), vec![]);
        assert_eq!(notes(&report), vec!["archive-unreadable"]);
        assert_eq!(report.members, Some(Members::default()));
        // Nested, the parent counts it as skipped and reads the rest.
        let outer = zip(&[("big.bin", &bytes), ("ok.class", &class)]);
        let report = analyze_with("x", &outer, &limits);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(ids(&report), vec!["network"]);
        assert_eq!(
            notes(&report),
            vec!["archive-unreadable", "members-skipped"]
        );
        assert_eq!(
            report.members,
            Some(Members {
                total: 2,
                analysed: 1,
                pe: 0,
                macho: 0,
                elf: 0,
                class: 1,
                archives: 0,
                skipped: 1,
                truncated: false
            })
        );
    }
}

#[test]
fn va12_a_malformed_or_encrypted_directory_is_not_opened() {
    let class = socket_class();
    let good = zip(&[("a.class", &class), ("b.txt", b"b")]);
    assert_full(&analyze("x", &good));
    let central = good.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    let end = good.len() - 22;

    let mut bad_signature = good.clone();
    bad_signature[central + 1] = b'X';
    let mut encrypted_directory = good.clone();
    put16(&mut encrypted_directory, central + 8, 0x2800);
    let mut wrong_start = good.clone();
    put32(&mut wrong_start, end + 16, central as u32 + 1);
    let mut wrong_size = good.clone();
    let size = get32(&good, end + 12);
    put32(&mut wrong_size, end + 12, size - 1);
    let mut wrong_count = good.clone();
    put16(&mut wrong_count, end + 8, 3);
    put16(&mut wrong_count, end + 10, 3);
    let mut fewer = good.clone();
    put16(&mut fewer, end + 8, 1);
    put16(&mut fewer, end + 10, 1);
    let mut multi_disk = good.clone();
    put16(&mut multi_disk, end + 4, 1);
    let mut name_past_directory = good.clone();
    put16(&mut name_past_directory, central + 28, 0xffff);
    let mut zip64_without_locator = good.clone();
    put32(&mut zip64_without_locator, end + 16, 0xffff_ffff);

    for (label, bytes) in [
        ("central signature", bad_signature),
        ("encrypted directory", encrypted_directory),
        ("directory start", wrong_start),
        ("directory size", wrong_size),
        ("more records declared", wrong_count),
        ("fewer records declared", fewer),
        ("multi-disk", multi_disk),
        ("name past the directory", name_past_directory),
        ("zip64 marker without a locator", zip64_without_locator),
    ] {
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Zip, "{label}");
        assert_eq!(
            (report.analysis, report.reason),
            (Analysis::None, Some(Reason::Malformed)),
            "{label}"
        );
        assert_eq!(found(&report), vec![], "{label}");
        assert_eq!(notes(&report), vec!["archive-unreadable"], "{label}");
        assert_eq!(report.members, Some(Members::default()), "{label}");
        assert_bounded(&report);
        // Nested: the parent counts it as skipped.
        let report = analyze("x", &zip(&[("inner.jar", &bytes), ("ok.class", &class)]));
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(
            notes(&report),
            vec!["archive-unreadable", "members-skipped"],
            "{label}"
        );
        assert_eq!(ids(&report), vec!["network"], "{label}");
    }
}

#[test]
fn va12_a_zip64_end_record_is_followed_or_the_archive_is_not_opened() {
    let class = socket_class();
    let pe = pe_importing(true, "kernel32.dll", &["WinExec"]);
    let entries = [entry("a/Net.class", &class), entry("b/app.dll", &pe)];
    let good = zip64_entries(&entries);
    let report = analyze("x", &good);
    assert_eq!(report.format, Format::Zip);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["a/Net.class > java/net/Socket"]),
            ("process-start", 1, vec!["b/app.dll > kernel32.dll!WinExec"]),
        ]
    );
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 2,
            pe: 1,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 0,
            truncated: false
        })
    );
    // Same findings as the classic end record.
    assert_eq!(
        analyze("x", &zip_entries(&entries, 0)).capabilities,
        report.capabilities
    );

    // The ZIP64 record is 56 bytes, the locator 20 and the end record 22.
    let record = good.len() - 22 - 20 - 56;
    let locator = good.len() - 22 - 20;
    assert_eq!(get32(&good, record), 0x0606_4b50);
    assert_eq!(get32(&good, locator), 0x0706_4b50);
    let mut bad_locator = good.clone();
    put32(&mut bad_locator, locator, 0x0706_4b51);
    let mut locator_elsewhere = good.clone();
    put64(&mut locator_elsewhere, locator + 8, record as u64 + 1);
    let mut locator_past_the_file = good.clone();
    put64(&mut locator_past_the_file, locator + 8, u64::MAX - 8);
    let mut two_disks = good.clone();
    put32(&mut two_disks, locator + 16, 2);
    let mut bad_record = good.clone();
    put32(&mut bad_record, record, 0x0606_4b51);
    let mut short_record = good.clone();
    put64(&mut short_record, record + 4, 43);
    let mut counts_disagree = good.clone();
    put64(&mut counts_disagree, record + 24, 1);
    let mut wrong_start = good.clone();
    put64(&mut wrong_start, record + 48, 1);
    let mut wrapping_size = good.clone();
    put64(&mut wrapping_size, record + 40, u64::MAX);
    for (label, bytes) in [
        ("locator signature", bad_locator),
        ("locator points elsewhere", locator_elsewhere),
        ("locator points past the file", locator_past_the_file),
        ("two disks", two_disks),
        ("record signature", bad_record),
        ("record too short", short_record),
        ("counts disagree", counts_disagree),
        ("directory start", wrong_start),
        ("directory size wraps", wrapping_size),
    ] {
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Zip, "{label}");
        assert_eq!(
            (report.analysis, report.reason),
            (Analysis::None, Some(Reason::Malformed)),
            "{label}"
        );
        assert_eq!(notes(&report), vec!["archive-unreadable"], "{label}");
        assert_eq!(found(&report), vec![], "{label}");
        assert_bounded(&report);
    }
    // A ZIP64 record that declares more entries than the bound, with no
    // directory behind the claim: refused on the count alone.
    let mut too_many = good.clone();
    put64(&mut too_many, record + 24, 1 << 40);
    put64(&mut too_many, record + 32, 1 << 40);
    let report = analyze("x", &too_many);
    assert_state(&report, Analysis::None, Some(Reason::Bounds));
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
}

/// A 7z member that fails its checksum is skipped with every later member of
/// its block; members of other blocks are still read.
#[test]
fn va12_a_7z_member_that_fails_its_checksum_ends_its_block() {
    let a = network_pe();
    let b = exec_class();
    let c = class_referencing(&["java/net/URLClassLoader"]);
    let files: [(&str, &[u8]); 3] = [("a.dll", &a), ("b.class", &b), ("c.class", &c)];
    for solid in [true, false] {
        let good = stored_seven_zip(&files, solid);
        let b_at = 32 + a.len();
        assert_eq!(&good[32..b_at], a.as_slice());
        assert_eq!(&good[b_at..b_at + b.len()], b.as_slice());
        let report = analyze("x", &good);
        assert_eq!(report.format, Format::Sevenz);
        assert_full(&report);
        assert_eq!(
            ids(&report),
            vec!["dynamic-code", "network", "process-start"],
            "solid {solid}"
        );
        assert_eq!(report.members.clone().unwrap().total, 3);

        // The last byte of `b` is padding the class parser never reads: only
        // the checksum can tell that the member changed.
        let mut bad = good.clone();
        bad[b_at + b.len() - 1] ^= 0xff;
        let report = analyze("x", &bad);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(notes(&report), vec!["members-skipped"], "solid {solid}");
        let members = report.members.clone().unwrap();
        if solid {
            assert_eq!(ids(&report), vec!["network"]);
            assert_eq!(
                (members.total, members.analysed, members.skipped),
                (3, 1, 2)
            );
        } else {
            assert_eq!(ids(&report), vec!["dynamic-code", "network"]);
            assert_eq!(
                (members.total, members.analysed, members.skipped),
                (3, 2, 1)
            );
        }
        assert_bounded(&report);
    }
}

/// One stored 7z block holding `files`.
fn stored_block<'a>(files: &[(&'a str, &'a [u8])]) -> SevenBlock<'a> {
    SevenBlock {
        coder: SEVEN_COPY,
        files: files.to_vec(),
    }
}

/// The hand-written 7z of `inspect_support` (plain header, stored members) is
/// read like one from the `sevenz-rust2` writer: as one block per member, as
/// one solid block and as a mix of both.
#[test]
fn va12_a_hand_written_7z_is_read_as_blocks_and_as_a_solid_block() {
    let a = network_pe();
    let b = exec_class();
    let c = class_referencing(&["java/net/URLClassLoader"]);
    let files: [(&str, &[u8]); 3] = [("bin/a.dll", &a), ("b.class", &b), ("c.class", &c)];
    let expected = analyze("x", &seven_zip(&files));
    assert_full(&expected);
    assert_eq!(
        found(&expected),
        vec![
            ("dynamic-code", 1, vec!["c.class > java/net/URLClassLoader"]),
            ("network", 1, vec!["bin/a.dll > ws2_32.dll!connect"]),
            ("process-start", 1, vec!["b.class > java/lang/Runtime.exec"]),
        ]
    );
    let separate = seven_stored(&seven_blocks(&files));
    let solid = seven_stored(&[stored_block(&files)]);
    let mixed = seven_stored(&[stored_block(&files[..2]), stored_block(&files[2..])]);
    for (label, image) in [
        ("separate", &separate),
        ("solid", &solid),
        ("mixed", &mixed),
    ] {
        assert_eq!(&image.bytes[32..32 + a.len()], a.as_slice());
        let report = analyze("x", &image.bytes);
        assert_eq!(report.format, Format::Sevenz, "{label}");
        assert_full(&report);
        assert_eq!(report.capabilities, expected.capabilities, "{label}");
        assert_eq!(report.members, expected.members, "{label}");
        assert_eq!(report.notes, expected.notes, "{label}");
        assert_bounded(&report);
    }
}

/// A 7z block whose coder this build cannot decode is abandoned: its members
/// count as skipped and the other blocks are still read (audit gap G10).
#[test]
fn va12_a_7z_block_with_an_unsupported_coder_is_abandoned() {
    let a = network_pe();
    let b = exec_class();
    let c = class_referencing(&["java/net/URLClassLoader"]);
    for coder in [SEVEN_BZIP2, &[0x7f], &[0x21, 0x21]] {
        let blocks = |middle: &'static [u8]| {
            vec![
                SevenBlock {
                    coder: SEVEN_COPY,
                    files: vec![("a.dll", a.as_slice())],
                },
                SevenBlock {
                    coder: middle,
                    files: vec![("b.class", b.as_slice()), ("b2.class", b.as_slice())],
                },
                SevenBlock {
                    coder: SEVEN_COPY,
                    files: vec![("c.class", c.as_slice())],
                },
            ]
        };
        let report = analyze("x", &seven_stored(&blocks(coder)).bytes);
        assert_eq!(report.format, Format::Sevenz);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(notes(&report), vec!["members-skipped"], "{coder:02x?}");
        assert_eq!(
            ids(&report),
            vec!["dynamic-code", "network"],
            "{coder:02x?}"
        );
        assert_eq!(
            report.members,
            Some(Members {
                total: 4,
                analysed: 2,
                pe: 1,
                macho: 0,
                elf: 0,
                class: 1,
                archives: 0,
                skipped: 2,
                truncated: false
            }),
            "{coder:02x?}"
        );
        assert_bounded(&report);
        // Control: the same blocks, all stored.
        let report = analyze("x", &seven_stored(&blocks(SEVEN_COPY)).bytes);
        assert_full(&report);
        assert_eq!(
            ids(&report),
            vec!["dynamic-code", "network", "process-start"]
        );
        assert_eq!(report.members.unwrap().total, 4);
    }
}

/// An AES-coded block: the shared header guard refuses the whole archive, so
/// it is not opened (audit gap G10).
#[test]
fn va12_a_7z_with_an_encrypted_block_is_not_opened() {
    let a = network_pe();
    let b = exec_class();
    let blocks = |second: &'static [u8]| {
        vec![
            SevenBlock {
                coder: SEVEN_COPY,
                files: vec![("a.dll", a.as_slice())],
            },
            SevenBlock {
                coder: second,
                files: vec![("b.class", b.as_slice())],
            },
        ]
    };
    let encrypted = seven_stored(&blocks(SEVEN_AES)).bytes;
    let report = analyze("x", &encrypted);
    assert_eq!(report.format, Format::Sevenz);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);
    // Nested, the parent counts it as skipped and reads the rest.
    let class = socket_class();
    let report = analyze(
        "x",
        &zip(&[("locked.7z", &encrypted), ("ok.class", &class)]),
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );
    assert_eq!(ids(&report), vec!["network"]);
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.analysed, members.skipped),
        (2, 1, 1)
    );
    // Control.
    let report = analyze("x", &seven_stored(&blocks(SEVEN_COPY)).bytes);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
}

/// Damage to a 7z header that still passes both checksums reaches the header
/// guard, the `sevenz-rust2` parser and its block decoder. Every value of
/// every header byte, then pairs of changes: a report each time, never a
/// panic, and never more members than the header can name.
#[test]
fn va12_damage_to_a_checksummed_7z_header_never_panics() {
    let a = network_pe();
    let b = exec_class();
    let c = class_referencing(&["java/net/URLClassLoader"]);
    let image = seven_stored(&[
        SevenBlock {
            coder: SEVEN_COPY,
            files: vec![("a.dll", a.as_slice()), ("b.class", b.as_slice())],
        },
        SevenBlock {
            coder: SEVEN_COPY,
            files: vec![("c.class", c.as_slice())],
        },
    ]);
    assert_full(&analyze("x", &image.bytes));
    let header = image.header_offset..image.bytes.len();
    let mut opened = 0u32;
    let mut check = |bytes: &mut Vec<u8>| {
        seven_seal(bytes);
        let report = analyze("x", bytes);
        assert_eq!(report.format, Format::Sevenz);
        assert_bounded(&report);
        if !has(&report, Note::ArchiveUnreadable) {
            opened += 1;
        }
    };
    for at in header.clone() {
        for value in 0..=255u8 {
            if value == image.bytes[at] {
                continue;
            }
            let mut bytes = image.bytes.clone();
            bytes[at] = value;
            check(&mut bytes);
        }
    }
    let mut rng = Rng(0x7a7a_0001);
    for _ in 0..4_000 {
        let mut bytes = image.bytes.clone();
        for _ in 0..2 + rng.below(2) {
            let at = header.start + rng.below(header.len());
            bytes[at] = match rng.below(3) {
                0 => bytes[at] ^ (1 << rng.below(8)),
                1 => rng.below(0x20) as u8,
                _ => rng.next_u64() as u8,
            };
        }
        check(&mut bytes);
    }
    // The damage did not all stop at the guard: many damaged headers opened.
    assert!(opened > 500, "{opened}");
}

/// Damage to a compressed 7z after its signature (the start header, the LZMA2
/// member streams and the LZMA-encoded header) reaches the decoders. Each
/// damaged file gives a bounded report, never a panic. `variants` picks the
/// values each byte is changed to from its position and its own value.
fn compressed_7z_damage(files: &[(&str, &[u8])], variants: fn(usize, u8) -> Vec<u8>) {
    let good = seven_zip(files);
    assert_full(&analyze("x", &good));
    let mut opened = 0u32;
    let mut tried = 0u32;
    for at in 6..good.len() {
        let original = good[at];
        for value in variants(at, original) {
            if value == original {
                continue;
            }
            let mut bytes = good.clone();
            bytes[at] = value;
            let report = analyze("x", &bytes);
            assert_eq!(report.format, Format::Sevenz);
            assert_bounded(&report);
            tried += 1;
            opened += u32::from(!has(&report, Note::ArchiveUnreadable));
        }
    }
    // Damage to a member stream leaves the header intact: the archive opens
    // and the member is skipped or, when the change is not seen, still read.
    assert!(opened * 10 > tried, "{opened} of {tried}");
}

/// One bit of every byte, the bit chosen by the byte's position.
#[test]
fn va12_a_changed_bit_in_every_byte_of_a_compressed_7z_gives_a_bounded_report() {
    compressed_7z_damage(&[("a.class", &exec_class())], |at, original| {
        vec![original ^ (1 << (at % 8))]
    });
}

/// Every bit of every byte, and 0x00 and 0xff, with three members. Passed on
/// 2026-11-15; about two minutes in a debug build, so it is not run by default.
#[test]
#[ignore = "slow: about two minutes in a debug build"]
fn va12_every_single_byte_change_to_a_compressed_7z_gives_a_bounded_report() {
    compressed_7z_damage(
        &[
            ("a.class", &socket_class()),
            ("b.class", &exec_class()),
            ("c.txt", b"some text some text some text some text"),
        ],
        |_, original| {
            (0..8)
                .map(|bit| original ^ (1 << bit))
                .chain([0x00, 0xff])
                .collect()
        },
    );
}

#[test]
fn va12_a_broken_7z_is_not_opened_and_never_panics() {
    let class = socket_class();
    let good = seven_zip(&[("a.class", &class), ("b.txt", b"hello hello hello")]);
    assert_full(&analyze("x", &good));
    // The signature and nothing usable after it.
    let mut junk = b"7z\xbc\xaf\x27\x1c".to_vec();
    junk.extend([0xffu8; 64]);
    for bytes in [
        junk,
        good[..good.len() - 5].to_vec(),
        good[..40].to_vec(),
        good[..6].to_vec(),
    ] {
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Sevenz);
        assert_eq!(report.analysis, Analysis::None);
        assert!(matches!(
            report.reason,
            Some(Reason::Malformed | Reason::Bounds)
        ));
        assert_eq!(notes(&report), vec!["archive-unreadable"]);
        assert_eq!(report.members, Some(Members::default()));
        assert_bounded(&report);
    }
    // Damage anywhere: a report, never a panic.
    let mut rng = Rng(77);
    for _ in 0..400 {
        let mut bytes = good.clone();
        for _ in 0..1 + rng.below(3) {
            let at = 6 + rng.below(bytes.len() - 6);
            bytes[at] = rng.next_u64() as u8;
        }
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Sevenz);
        assert_bounded(&report);
    }
}

#[test]
fn va12_random_damage_to_a_zip_never_panics() {
    let good = deflate_zip(&[
        ("a/Net.class", &socket_class()),
        ("b/app.dll", &network_pe()),
        ("c/inner.jar", &zip(&[("Run.class", &exec_class())])),
    ]);
    let report = analyze("x", &good);
    assert_full(&report);
    assert_eq!(report.members.clone().unwrap().total, 4);
    let mut rng = Rng(0xfeed_5eed);
    for _ in 0..800 {
        let mut bytes = good.clone();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(bytes.len());
            bytes[at] = rng.next_u64() as u8;
        }
        if rng.below(10) == 0 {
            bytes.truncate(rng.below(bytes.len() + 1));
        }
        assert_bounded(&analyze("x", &bytes));
    }
}

/// Every byte of a small stored ZIP (local headers, a nested JAR, an extra
/// field, the central directory and the end record), changed one bit at a
/// time and to 0x00 and 0xff: a bounded report each time, never a panic.
#[test]
fn va12_every_single_byte_change_to_a_zip_gives_a_bounded_report() {
    let class = socket_class();
    let inner = zip(&[("Run.class", &exec_class())]);
    let entries = [
        entry("a/Net.class", &class),
        entry("c/inner.jar", &inner),
        ZipEntry {
            // An extended-timestamp field: one the `zip` crate parses.
            extra: vec![0x55, 0x54, 5, 0, 1, 0, 0, 0, 0],
            ..entry("d/timed.class", &class)
        },
        entry("dir/", b""),
    ];
    let good = zip_entries(&entries, 0);
    let report = analyze("x", &good);
    assert_full(&report);
    assert_eq!(report.members.clone().unwrap().total, 4);
    assert_eq!(ids(&report), vec!["network", "process-start"]);
    let mut opened = 0u32;
    for at in 0..good.len() {
        let original = good[at];
        let values = (0..8).map(|bit| original ^ (1 << bit)).chain([0x00, 0xff]);
        for value in values.filter(|&value| value != original) {
            let mut bytes = good.clone();
            bytes[at] = value;
            let report = analyze("x", &bytes);
            assert_bounded(&report);
            opened += u32::from(!has(&report, Note::ArchiveUnreadable));
        }
    }
    assert!(opened > 1_000, "{opened}");
}

#[test]
fn va12_members_recognised_as_code_lower_the_container_and_others_do_not() {
    let class = socket_class();
    // Unknown members do not lower it.
    let report = analyze(
        "x",
        &zip(&[("a.class", &class), ("notes.txt", b"text"), ("z", b"")]),
    );
    assert_full(&report);
    // An ELF member is recognised and not analysed.
    let native = elf();
    let report = analyze("x", &zip(&[("a.class", &class), ("lib/native", &native)]));
    assert_state(&report, Analysis::Partial, Some(Reason::FormatNotAnalysed));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(notes(&report), Vec::<&str>::new());
    // A member that is itself partial passes its reason up, through any depth.
    let truncated_pe = {
        let image = hostile_base(true).build();
        let end = image.bytes.iter().rposition(|&b| b != 0).unwrap() + 1;
        image.bytes[..end].to_vec()
    };
    let inner = zip(&[("broken.dll", &truncated_pe)]);
    let report = analyze(
        "x",
        &zip(&[("a.class", &class), ("deep/inner.zip", &inner)]),
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["network", "process-start"]);
    assert_eq!(report.pe, None, "`pe` describes only the file itself");
    // With a skipped member too, `bounds` wins.
    let encrypted = ZipEntry {
        flags: 0x801,
        ..entry("secret", b"x")
    };
    let report = analyze(
        "x",
        &zip_entries(&[entry("broken.dll", &truncated_pe), encrypted], 0),
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
}

#[test]
fn va12_a_member_that_is_a_start_format_and_a_zip_counts_under_both() {
    let class = socket_class();
    let pe = pe_importing(true, "kernel32.dll", &["WinExec"]);
    let both = append_zip(&class, &[entry("app.dll", &pe)], true);
    let report = analyze("x", &zip(&[("Both.class", &both)]));
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![
            ("network", 1, vec!["Both.class > java/net/Socket"]),
            (
                "process-start",
                1,
                vec!["Both.class > app.dll > kernel32.dll!WinExec"]
            ),
        ]
    );
    assert_eq!(notes(&report), vec!["archive-appended"]);
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 2,
            pe: 1,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 1,
            skipped: 0,
            truncated: false
        })
    );
    // The same member with offsets that were not rewritten: its own code is
    // still read, and it counts as skipped.
    let broken = append_zip(&class, &[entry("app.dll", &pe)], false);
    let report = analyze("x", &zip(&[("Both.class", &broken)]));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );
    assert_eq!(
        report.members,
        Some(Members {
            total: 1,
            analysed: 0,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 1,
            truncated: false
        })
    );
}

#[test]
fn va12_many_members_are_counted_and_the_first_eight_entries_kept() {
    let class = socket_class();
    let names: Vec<String> = (0..2_000).map(|i| format!("pkg/C{i:04}.class")).collect();
    let entries: Vec<(&str, &[u8])> = names
        .iter()
        .rev()
        .map(|name| (name.as_str(), class.as_slice()))
        .collect();
    let report = analyze("x", &zip(&entries));
    assert_full(&report);
    let network = finding(&report, Capability::Network).unwrap();
    assert_eq!(network.count, 2_000);
    let expected: Vec<String> = (0..8)
        .map(|i| format!("pkg/C{i:04}.class > java/net/Socket"))
        .collect();
    assert_eq!(network.evidence, expected);
    let members = report.members.clone().unwrap();
    assert_eq!(
        (members.total, members.class, members.skipped),
        (2_000, 2_000, 0)
    );
    assert_bounded(&report);
}

// ---------------------------------------------------------------- VA13

/// One fixture that sets each note and one, as close as possible, that does not.
#[test]
fn va13_each_note_has_a_fixture_that_sets_it_and_one_that_does_not() {
    let class = socket_class();
    let pe = network_pe();
    let ramp: Vec<u8> = (0..8192u32).map(|i| i as u8).collect();
    let limits = Limits::default();
    let tight = Limits {
        max_members: 1,
        ..Limits::default()
    };
    let two = zip(&[("a.class", &class), ("b.dll", &pe)]);

    let with = |build: &dyn Fn(&mut Pe)| {
        let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
        build(&mut pe);
        pe.build().bytes
    };
    let plain = with(&|_| {});

    let cases: Vec<(Note, Vec<u8>, Vec<u8>, &Limits)> = vec![
        (
            Note::ArchiveAppended,
            append_zip(&pe, &[entry("a.class", &class)], true),
            pe.clone(),
            &limits,
        ),
        (
            Note::ArchiveUnreadable,
            append_zip(&pe, &[entry("a.class", &class)], false),
            append_zip(&pe, &[entry("a.class", &class)], true),
            &limits,
        ),
        (
            Note::DelayImports,
            with(&|pe| pe.delay_imports = vec![import("user32.dll", &["MessageBoxW"])]),
            plain.clone(),
            &limits,
        ),
        (
            Note::DuplicateMemberNames,
            zip(&[("a.class", &class), ("a.class", &class)]),
            zip(&[("a.class", &class), ("b.class", &class)]),
            &limits,
        ),
        (
            Note::HighEntropySection,
            with(&|pe| pe.sections = vec![section(".text", SECTION_EXECUTE, ramp.clone())]),
            with(&|pe| pe.sections = vec![section(".text", SECTION_EXECUTE, vec![0x90; 8192])]),
            &limits,
        ),
        (
            Note::LoadsLibrariesAtRuntime,
            with(&|pe| pe.imports = vec![import("kernel32.dll", &["GetProcAddress"])]),
            with(&|pe| pe.imports = vec![import("kernel32.dll", &["GetProcAddressForCaller"])]),
            &limits,
        ),
        (
            Note::ManagedCodeNotAnalysed,
            with(&|pe| pe.clr = true),
            plain.clone(),
            &limits,
        ),
        (
            Note::MembersSkipped,
            zip_entries(
                &[
                    entry("a.class", &class),
                    ZipEntry {
                        flags: 0x801,
                        ..entry("b.class", &class)
                    },
                ],
                0,
            ),
            two.clone(),
            &limits,
        ),
        (
            Note::NestedTooDeep,
            nest(&class, &["a.class", "5.jar", "4.zip", "3.zip", "2.zip"]),
            nest(&class, &["a.class", "4.jar", "3.zip", "2.zip"]),
            &limits,
        ),
        (
            Note::NoImports,
            with(&|pe| pe.imports.clear()),
            plain.clone(),
            &limits,
        ),
        (
            Note::OrdinalImports,
            with(&|pe| pe.imports = vec![import_ordinals("kernel32.dll", &[1])]),
            plain.clone(),
            &limits,
        ),
        (
            Note::PackerSection,
            with(&|pe| pe.sections = vec![section("UPX1", SECTION_READ, vec![1; 16])]),
            with(&|pe| pe.sections = vec![section(".data", SECTION_READ, vec![1; 16])]),
            &limits,
        ),
        (
            Note::SignatureBlockPresent,
            with(&|pe| pe.certificate = true),
            plain.clone(),
            &limits,
        ),
        (Note::Truncated, two.clone(), two.clone(), &tight),
        (
            Note::UsesReflection,
            class_calling("java/lang/reflect/Method", "invoke"),
            class_calling("java/lang/Object", "toString"),
            &limits,
        ),
    ];
    let covered: Vec<Note> = cases.iter().map(|case| case.0).collect();
    assert_eq!(covered, Note::ALL, "one case per note of the closed set");
    for (note, sets, does_not, limits) in cases {
        let report = analyze_with("x", &sets, limits);
        assert!(
            has(&report, note),
            "{} is set: {:?}",
            note.id(),
            notes(&report)
        );
        // `truncated` uses one fixture and two budgets.
        let control_limits = if note == Note::Truncated {
            &Limits::default()
        } else {
            limits
        };
        let control = analyze_with("x", &does_not, control_limits);
        assert!(
            !has(&control, note),
            "{} is not set: {:?}",
            note.id(),
            notes(&control)
        );
    }
}

#[test]
fn va13_no_imports_needs_both_walks_to_end_normally_with_no_entry() {
    // No import directory at all, PE32 and PE32+.
    for wide in [false, true] {
        let report = analyze("x", &Pe::new(wide).build().bytes);
        assert_full(&report);
        assert_eq!(notes(&report), vec!["no-imports"]);
        let info = report.pe.unwrap();
        assert_eq!((info.imported_dlls, info.imported_functions), (0, 0));
    }
    // A DLL descriptor with no function is still no import.
    let report = analyze(
        "x",
        &Pe::with_imports(true, vec![import("ws2_32.dll", &[])])
            .build()
            .bytes,
    );
    assert_full(&report);
    assert_eq!(notes(&report), vec!["no-imports"]);
    assert_eq!(found(&report), vec![]);
    // A walk that failed does not say "no imports".
    let image = Pe::with_imports(true, vec![import("a.dll", &["f"])]).build();
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.directory(1), 0x0090_0000);
    let report = analyze("x", &bytes);
    assert_eq!(notes(&report), Vec::<&str>::new());
    // Only a delay-load import: not "no imports".
    let mut pe = Pe::new(true);
    pe.delay_imports = vec![import("a.dll", &["f"])];
    assert_eq!(
        notes(&analyze("x", &pe.build().bytes)),
        vec!["delay-imports"]
    );
}

#[test]
fn va13_each_packer_section_name_has_a_test() {
    for name in EXPECTED_PACKERS {
        for wide in [false, true] {
            let mut pe = Pe::with_imports(wide, vec![import("kernel32.dll", &["Sleep"])]);
            pe.sections = vec![section(name, SECTION_READ, vec![1; 32])];
            let report = analyze("x", &pe.build().bytes);
            assert_full(&report);
            assert_eq!(notes(&report), vec!["packer-section"], "{name}");
            // The first section can carry the name too.
            let mut pe = Pe::with_imports(wide, vec![import("kernel32.dll", &["Sleep"])]);
            pe.import_section_name = name.as_bytes().to_vec();
            assert_eq!(
                notes(&analyze("x", &pe.build().bytes)),
                vec!["packer-section"]
            );
        }
        // Exact and case-sensitive.
        let mut near = vec![
            name.to_ascii_lowercase(),
            name.to_ascii_uppercase(),
            name[..name.len() - 1].to_string(),
        ];
        if name.len() < 8 {
            near.push(format!("{name}x"));
            near.push(format!("{name} "));
        }
        for near in near {
            if EXPECTED_PACKERS.contains(&near.as_str()) {
                continue;
            }
            let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
            pe.sections = vec![section(&near, SECTION_READ, vec![1; 32])];
            assert_eq!(
                notes(&analyze("x", &pe.build().bytes)),
                Vec::<&str>::new(),
                "{near:?}"
            );
        }
    }
    for near in ["UPX3", "UPX", ".vmp2", ".text", ".rsrc", "upx0"] {
        let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
        pe.sections = vec![section(near, SECTION_READ, vec![1; 32])];
        assert_eq!(
            notes(&analyze("x", &pe.build().bytes)),
            Vec::<&str>::new(),
            "{near}"
        );
    }
}

#[test]
fn va13_entropy_needs_an_executable_section_of_4096_bytes() {
    let ramp = |len: usize| -> Vec<u8> { (0..len).map(|i| i as u8).collect() };
    let run = |name: &str, flags: u32, data: Vec<u8>| {
        let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
        pe.sections = vec![section(name, flags, data)];
        let report = analyze("x", &pe.build().bytes);
        assert_full(&report);
        has(&report, Note::HighEntropySection)
    };
    // A repeated 0..=255 ramp is 8.0 bits per byte.
    assert!(run(".text", SECTION_EXECUTE, ramp(4096)));
    assert!(run(".text", SECTION_EXECUTE | SECTION_READ, ramp(65_536)));
    // One repeated byte is 0.
    assert!(!run(".text", SECTION_EXECUTE, vec![0xcc; 4096]));
    assert!(!run(".text", SECTION_EXECUTE, vec![0; 65_536]));
    // Not executable.
    assert!(!run(".rdata", SECTION_READ, ramp(65_536)));
    // Fewer than 4,096 raw bytes.
    assert!(!run(".text", SECTION_EXECUTE, ramp(3584)));
    // Ordinary code-like bytes: sixteen values are 4.0 bits per byte.
    let low: Vec<u8> = (0..8192).map(|i| (i % 16) as u8 * 3).collect();
    assert!(!run(".text", SECTION_EXECUTE, low));

    // Raw data that the file does not hold is not counted.
    let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
    pe.sections = vec![section(".text", SECTION_EXECUTE, ramp(8192))];
    let image = pe.build();
    let cut = image.bytes.len() - 8192 + 2048;
    let report = analyze("x", &image.bytes[..cut]);
    assert!(!has(&report, Note::HighEntropySection));
    assert_bounded(&report);

    // Ninety-six sections that all claim the same bytes are measured once.
    let mut pe = Pe::with_imports(true, vec![import("kernel32.dll", &["Sleep"])]);
    pe.sections = (0..10)
        .map(|i| section(&format!(".t{i}"), SECTION_EXECUTE, ramp(4096)))
        .collect();
    let mut image = pe.build();
    let first_pointer = get32(&image.bytes, image.section_header(1) + 20);
    for index in 2..11 {
        let header = image.section_header(index);
        put32(&mut image.bytes, header + 20, 0);
        let whole = image.bytes.len() as u32;
        put32(&mut image.bytes, header + 16, whole);
    }
    assert!(first_pointer > 0);
    let report = analyze("x", &image.bytes);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_bounded(&report);
}

#[test]
fn va13_nine_matching_imports_give_count_9_and_8_sorted_entries() {
    let names = [
        "send",
        "recv",
        "connect",
        "bind",
        "listen",
        "accept",
        "socket",
        "closesocket",
        "WSAStartup",
    ];
    for wide in [false, true] {
        let report = analyze("x", &pe_importing(wide, "WS2_32.dll", &names));
        assert_full(&report);
        let network = finding(&report, Capability::Network).unwrap();
        assert_eq!(network.count, 9);
        // Byte order: upper case sorts before lower case; the ninth is cut off.
        assert_eq!(
            network.evidence,
            vec![
                "ws2_32.dll!WSAStartup",
                "ws2_32.dll!accept",
                "ws2_32.dll!bind",
                "ws2_32.dll!closesocket",
                "ws2_32.dll!connect",
                "ws2_32.dll!listen",
                "ws2_32.dll!recv",
                "ws2_32.dll!send",
            ]
        );
        assert_eq!(report.capabilities.len(), 1);
    }
    // The same import through two descriptors is one entry.
    let pe = Pe::with_imports(
        true,
        vec![
            import("ws2_32.dll", &["connect", "connect"]),
            import("WS2_32.DLL", &["connect"]),
        ],
    );
    let report = analyze("x", &pe.build().bytes);
    assert_eq!(
        found(&report),
        vec![("network", 1, vec!["ws2_32.dll!connect"])]
    );
    assert_eq!(report.pe.unwrap().imported_functions, 3);
    // Across members the count adds up and the first eight are kept.
    let a = pe_importing(true, "ws2_32.dll", &names[..5]);
    let b = pe_importing(true, "ws2_32.dll", &names[4..]);
    let report = analyze("x", &zip(&[("b.dll", &b), ("a.dll", &a)]));
    let network = finding(&report, Capability::Network).unwrap();
    assert_eq!(network.count, 10);
    assert_eq!(
        network.evidence,
        vec![
            "a.dll > ws2_32.dll!bind",
            "a.dll > ws2_32.dll!connect",
            "a.dll > ws2_32.dll!listen",
            "a.dll > ws2_32.dll!recv",
            "a.dll > ws2_32.dll!send",
            "b.dll > ws2_32.dll!WSAStartup",
            "b.dll > ws2_32.dll!accept",
            "b.dll > ws2_32.dll!closesocket",
        ]
    );
}

/// The entry a full, uncut evidence string is cut to: the longest prefix of at
/// most 300 bytes that does not end inside a `\xNN`.
fn expected_cut(full: &str) -> &str {
    let bytes = full.as_bytes();
    let mut end = 0;
    while end < bytes.len() {
        let unit = if bytes[end] == b'\\' { 4 } else { 1 };
        if end + unit > 300 {
            break;
        }
        end += unit;
    }
    &full[..end]
}

#[test]
fn va13_no_entry_exceeds_300_bytes_and_none_is_cut_inside_an_escape() {
    // A 256-byte class name with bytes that need escaping, inside a nested
    // member path that needs escaping too. Shifting the outer name by one byte
    // at a time moves the 300-byte mark across every position of an escape.
    let mut class_name = b"io/netty/".to_vec();
    while class_name.len() < 256 {
        class_name.extend([0x01, b'a', 0xff, b'\\']);
    }
    class_name.truncate(256);
    let mut class = ClassFile::new();
    class.class_bytes(&class_name);
    let class = class.build();

    for shift in 0..12 {
        let mut jar_name = vec![b'j'; shift];
        jar_name.extend(b"\x1b[31mmods/\x7f\x00lib.jar");
        let member_name = b"com/x/\x1b\x1bY.class".to_vec();
        let jar = zip_entries(&[entry_bytes(&member_name, &class)], 0);
        let outer = zip_entries(&[entry_bytes(&jar_name, &jar)], 0);
        let report = analyze("x", &outer);
        assert_full(&report);
        let full = format!(
            "{} > {} > {}",
            escaped(&jar_name),
            escaped(&member_name),
            escaped(&class_name)
        );
        assert!(full.len() > 600);
        let network = finding(&report, Capability::Network).unwrap();
        assert_eq!(network.count, 1);
        assert_eq!(network.evidence, vec![expected_cut(&full)], "shift {shift}");
        let entry = &network.evidence[0];
        assert!(entry.len() <= 300 && entry.len() >= 297, "{}", entry.len());
        assert_bounded(&report);
    }

    // A member path far longer than an entry: still cut to the same rule.
    for shift in 0..5 {
        let mut long_name = vec![b'd'; shift];
        long_name.extend([0x07u8; 700]);
        long_name.extend(b"/x.class");
        let jar = zip_entries(&[entry_bytes(&long_name, &socket_class())], 0);
        let report = analyze("x", &zip(&[("outer.jar", &jar)]));
        assert_full(&report);
        let full = format!("outer.jar > {} > java/net/Socket", escaped(&long_name));
        let network = finding(&report, Capability::Network).unwrap();
        assert_eq!(network.evidence, vec![expected_cut(&full)], "shift {shift}");
        assert!(network.evidence[0].ends_with("\\x07"));
        assert_bounded(&report);
    }

    // PE names: a 256-byte DLL name and a 256-byte function name.
    let dll = format!("{}.dll", "W".repeat(252));
    let function = "\u{1}".repeat(300);
    let pe = Pe::with_imports(
        true,
        vec![Import {
            dll: dll.clone().into_bytes(),
            symbols: vec![Symbol::Name(function.into_bytes())],
        }],
    );
    let mut bytes = pe.build().bytes;
    // Make it a network DLL row by name: the cut name must still be matched
    // raw, so use a listed function instead.
    let report = analyze("x", &bytes);
    assert_full(&report);
    assert_eq!(found(&report), vec![]);
    bytes = Pe::with_imports(
        true,
        vec![Import {
            dll: b"ws2_32.dll".to_vec(),
            symbols: vec![Symbol::Name(vec![0x01; 300])],
        }],
    )
    .build()
    .bytes;
    let report = analyze("x", &bytes);
    assert_full(&report);
    let network = finding(&report, Capability::Network).unwrap();
    let full = format!("ws2_32.dll!{}", "\\x01".repeat(256));
    assert_eq!(network.evidence, vec![expected_cut(&full)]);
    assert_eq!(network.evidence[0].len(), 11 + 4 * 72);
    let _ = dll;
}

// ---------------------------------------------------------------- review of 2026-11-15
// Findings analyser-1 to analyser-8. Each test fails on the code as it was
// reviewed, except the boundary tests of analyser-8.

/// The plain 7z header of one folder and one file `a`. `folder` is the coder
/// count, the coder records and whatever follows them (bind pairs, packed
/// stream indexes); every pack stream and every unpack size is 1 byte.
fn seven_folder_header(packs: u8, folder: &[u8], unpack_sizes: u8) -> Vec<u8> {
    let mut header = vec![0x01, 0x04, 0x06, 0x00, packs, 0x09];
    header.extend(std::iter::repeat_n(0x01, usize::from(packs)));
    header.extend([0x00, 0x07, 0x0b, 0x01, 0x00]);
    header.extend(folder);
    header.push(0x0c);
    header.extend(std::iter::repeat_n(0x01, usize::from(unpack_sizes)));
    // End of the unpack info, default substreams, end of the streams.
    header.extend([0x00, 0x08, 0x00, 0x00]);
    // One file named `a`.
    header.extend([
        0x05, 0x01, 0x11, 0x05, 0x00, b'a', 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    header
}

/// analyser-1: `sevenz-rust2` keeps one unpack size per output stream and was
/// asked for one per coder, so a coder with no output stream indexed past the
/// list and panicked. The shared header guard refuses a coder without an
/// input or an output stream.
#[test]
fn va12_a_7z_coder_without_an_output_or_input_stream_is_not_opened() {
    // Two COPY coders with explicit stream counts, 1 in / 1 out and 1 in / 0
    // out, then the two packed stream indexes.
    let no_output = seven_folder_header(2, &[2, 0x11, 0, 1, 1, 0x11, 0, 1, 0, 0, 1], 1);
    // 2 in / 1 out and 0 in / 1 out, then one bind pair.
    let no_input = seven_folder_header(1, &[2, 0x11, 0, 2, 1, 0x11, 0, 0, 1, 0, 1], 2);
    let class = socket_class();
    for (label, header, packed) in [
        ("no output", &no_output, &b"xy"[..]),
        ("no input", &no_input, &b"x"[..]),
    ] {
        let bytes = seven_with_header(packed, header);
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Sevenz, "{label}");
        assert_eq!(
            (report.analysis, report.reason),
            (Analysis::None, Some(Reason::Malformed)),
            "{label}"
        );
        assert_eq!(notes(&report), vec!["archive-unreadable"], "{label}");
        assert_eq!(report.members, Some(Members::default()), "{label}");
        assert_bounded(&report);
        // Nested, the parent counts it as skipped and reads the rest.
        let report = analyze("x", &zip(&[("bad.7z", &bytes), ("ok.class", &class)]));
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        assert_eq!(ids(&report), vec!["network"], "{label}");
        assert_eq!(
            notes(&report),
            vec!["archive-unreadable", "members-skipped"],
            "{label}"
        );
    }
    // Control: one coder with the explicit counts 1 in / 1 out is read.
    let plain = seven_folder_header(1, &[1, 0x11, 0, 1, 1], 1);
    let report = analyze("x", &seven_with_header(b"x", &plain));
    assert_eq!(report.format, Format::Sevenz);
    assert_full(&report);
    assert_eq!(report.members.unwrap().total, 1);
}

/// analyser-2: a JAR or ZIP with bytes after its end record fails the exact
/// end-record rule, yet other readers open it. It is reported as an archive
/// that could not be read, never passed over as an unknown file.
#[test]
fn va11_an_archive_with_bytes_after_its_end_record_is_unreadable_not_unknown() {
    let mut jar = zip(&[("Run.class", &exec_class())]);
    let whole = analyze("x", &jar);
    assert_full(&whole);
    assert_eq!(ids(&whole), vec!["process-start"]);
    jar.push(0);

    // At layer 1 nothing was read.
    let report = analyze("x", &jar);
    assert_eq!(report.format, Format::Unknown);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);

    // Nested, the parent counts it as skipped and is not `full`.
    let ok = socket_class();
    let report = analyze("x", &zip(&[("mods/evil.jar", &jar), ("ok.class", &ok)]));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["network"]);
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );
    assert_eq!(
        report.members,
        Some(Members {
            total: 2,
            analysed: 1,
            pe: 0,
            macho: 0,
            elf: 0,
            class: 1,
            archives: 0,
            skipped: 1,
            truncated: false
        })
    );
    assert_bounded(&report);

    // Appended to a PE: the imports are still reported, the file is not `full`.
    let pe = pe_importing(true, "kernel32.dll", &["CreateProcessW"]);
    let mut appended = append_zip(&pe, &[entry("pkg/Net.class", &ok)], true);
    appended.extend(b"tail");
    let report = analyze("x", &appended);
    assert_eq!(report.format, Format::Pe);
    assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);

    // Many bytes after the end record, still inside the search window.
    let mut padded = zip(&[("Run.class", &exec_class())]);
    padded.extend(vec![b' '; 60_000]);
    assert!(has(&analyze("x", &padded), Note::ArchiveUnreadable));

    // Controls. An end record past the search window is not looked for; the
    // signature alone, with no directory record where it points, is no archive.
    let mut far = zip(&[("Run.class", &exec_class())]);
    far.extend(vec![b' '; 65_536]);
    let report = analyze("x", &far);
    assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
    assert_eq!(report.members, None);
    let mut bare = b"some text PK\x05\x06".to_vec();
    bare.extend([0u8; 18]);
    bare.extend(b"more text");
    let report = analyze("x", &bare);
    assert_eq!(report.format, Format::Unknown);
    assert_state(&report, Analysis::None, Some(Reason::FormatNotAnalysed));
    assert_eq!(notes(&report), Vec::<&str>::new());
    assert_eq!(report.members, None);
}

/// One import descriptor for PE32+, its thunk table and its strings, laid out
/// to sit at RVA `base`.
fn import_table_at(base: u32, dll: &str, function: &str) -> Vec<u8> {
    // Descriptor, all-zero descriptor, one thunk and its terminator.
    let mut table = vec![0u8; 56];
    let dll_at = table.len() as u32;
    table.extend(dll.as_bytes());
    table.push(0);
    if table.len() % 2 == 1 {
        table.push(0);
    }
    let hint_at = table.len() as u32;
    table.extend([0, 0]);
    table.extend(function.as_bytes());
    table.push(0);
    put32(&mut table, 0, base + 40);
    put32(&mut table, 12, base + dll_at);
    put32(&mut table, 16, base + 40);
    put64(&mut table, 40, u64::from(base + hint_at));
    table
}

/// analyser-3: the reading rule stays "first section in table order", and a
/// layout in which that rule and the Windows loader can disagree is never
/// `full`. Here the first section's raw size reaches over the second
/// section's addresses, where the import directory is.
#[test]
fn va2_a_section_whose_raw_data_covers_a_later_sections_addresses_is_never_full() {
    // The second section is at RVA 0x2000 and file offset 0x600. It starts
    // with the table a loader would read. The first section starts at RVA
    // 0x1000 and file offset 0x400, so once its raw size passes 0x1000 it maps
    // RVA 0x2000 to file offset 0x1400: 0xe00 into the second section's data.
    let real = import_table_at(0x2000, "ws2_32.dll", "connect");
    let decoy = import_table_at(0x2000, "kernel32.dll", "Sleep");
    let mut data = real.clone();
    data.resize(0xe00, 0);
    data.extend(&decoy);
    let mut pe = Pe::new(true);
    pe.sections = vec![section(".rdata", SECTION_READ | SECTION_DATA, data)];
    let mut image = pe.build();
    let directory = image.directory(1);
    put32(&mut image.bytes, directory, 0x2000);
    put32(&mut image.bytes, directory + 4, 40);
    assert_eq!(get32(&image.bytes, image.section_header(1) + 12), 0x2000);
    assert_eq!(get32(&image.bytes, image.section_header(1) + 20), 0x600);

    // Control: the sections do not overlap and the real table is read.
    let report = analyze("x", &image.bytes);
    assert_full(&report);
    assert_eq!(
        found(&report),
        vec![("network", 1, vec!["ws2_32.dll!connect"])]
    );

    // Control: raw data that ends exactly at the next section's address.
    let mut touching = image.bytes.clone();
    put32(&mut touching, image.section_header(0) + 16, 0x1000);
    assert_full(&analyze("x", &touching));

    // One byte further, and well over.
    for raw_size in [0x1001u32, 0x1400] {
        let mut bytes = image.bytes.clone();
        put32(&mut bytes, image.section_header(0) + 16, raw_size);
        let report = analyze("x", &bytes);
        assert_eq!(report.format, Format::Pe);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert!(report.pe.is_some());
        assert_bounded(&report);
        if raw_size == 0x1400 {
            // The reading rule is unchanged: this is the decoy table.
            assert_eq!(found(&report), vec![]);
            assert_eq!(report.pe.unwrap().imported_functions, 1);
        }
    }

    // The later section needs no raw data of its own to be covered.
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.section_header(0) + 16, 0x1400);
    put32(&mut bytes, image.section_header(1) + 16, 0);
    assert_state(
        &analyze("x", &bytes),
        Analysis::Partial,
        Some(Reason::Malformed),
    );

    // Control: a section with no raw data covers nothing, whatever its size.
    let mut bytes = image.bytes.clone();
    put32(&mut bytes, image.section_header(0) + 8, 0x5000);
    put32(&mut bytes, image.section_header(0) + 16, 0);
    assert_full(&analyze("x", &bytes));
}

/// analyser-3, second layout: a raw pointer that is not a multiple of 512. A
/// loader rounds it down; nosblox reads from it as written and says so.
#[test]
fn va2_a_raw_pointer_that_is_not_a_multiple_of_512_is_never_full() {
    for wide in [false, true] {
        let image = Pe::with_imports(wide, vec![import("ws2_32.dll", &["connect"])]).build();
        assert_full(&analyze("x", &image.bytes));
        let pointer = image.section_header(0) + 20;
        assert_eq!(get32(&image.bytes, pointer), 0x400);
        // The data really is one byte later, so the imports are still read.
        let mut bytes = image.bytes.clone();
        bytes.insert(image.import_section_offset, 0);
        put32(&mut bytes, pointer, 0x401);
        let report = analyze("x", &bytes);
        assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
        assert_eq!(
            found(&report),
            vec![("network", 1, vec!["ws2_32.dll!connect"])]
        );
        assert_bounded(&report);
        // The pointer alone, with the data left where it was.
        for value in [0x3ffu32, 0x401, 0x4ff, 0x500] {
            let mut bytes = image.bytes.clone();
            put32(&mut bytes, pointer, value);
            let report = analyze("x", &bytes);
            assert_eq!(report.analysis, Analysis::Partial, "{value:#x}");
            assert_eq!(report.reason, Some(Reason::Malformed), "{value:#x}");
        }
        // Control: a section without raw data is not read, so its pointer
        // decides nothing.
        let mut pe = Pe::with_imports(wide, vec![import("ws2_32.dll", &["connect"])]);
        pe.sections = vec![section(".bss", SECTION_READ, vec![0; 0x200])];
        let mut image = pe.build();
        let header = image.section_header(1);
        put32(&mut image.bytes, header + 16, 0);
        put32(&mut image.bytes, header + 20, 0x401);
        assert_full(&analyze("x", &image.bytes));
    }
}

/// analyser-4: after the `zip` crate refuses a directory it searches the whole
/// file for an earlier end record and parses that one, again and again. The
/// directory parse has a byte allowance, so the archive is refused after the
/// first directory. Without it this file costs one parse of the fake directory
/// per fake end record (`inspect_archive.rs` has the test that counts bytes).
#[test]
fn va12_a_zip_with_many_earlier_end_records_is_refused_after_the_first() {
    let bytes = zip_with_fake_end_records(2_000, 2_000);
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Zip);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);
    // Nested, the parent counts it as skipped and reads the rest.
    let report = analyze(
        "x",
        &zip(&[("inner.zip", &bytes), ("Run.class", &exec_class())]),
    );
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );
    let members = report.members.unwrap();
    assert_eq!((members.total, members.skipped), (2, 1));
}

/// analyser-5: a member is charged the larger of its declared size and its
/// compressed size, so directory records that all point at one long deflate
/// stream cannot have it read again and again for one byte of budget each.
#[test]
fn va12_members_are_charged_their_compressed_size_when_it_is_larger() {
    // Empty stored deflate blocks: input that produces no output.
    let stream: Vec<u8> = [0x00u8, 0x00, 0x00, 0xff, 0xff].repeat(1_000);
    let bytes = zip_with_overlapping_entries(&stream, 10, 1);
    // Every member fails to decode and is skipped, with or without a budget.
    let report = analyze("x", &bytes);
    assert_eq!(report.format, Format::Zip);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(notes(&report), vec!["members-skipped"]);
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.skipped, members.truncated),
        (10, 10, false)
    );
    // A budget of three streams: the fourth member is not decoded at all.
    let limits = Limits {
        max_decoded_bytes: 3 * stream.len() as u64,
        ..Limits::default()
    };
    let report = analyze_with("x", &bytes, &limits);
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(notes(&report), vec!["members-skipped", "truncated"]);
    let members = report.members.unwrap();
    assert_eq!(
        (members.total, members.skipped, members.truncated),
        (10, 10, true)
    );
    // An honest deflate member whose compressed form is the longer one: the
    // charge is the compressed size, at every bound that takes a size.
    let honest = deflate_zip(&[("a.txt", b"a")]);
    let record = honest
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    let compressed = u64::from(get32(&honest, record + 20));
    assert_eq!(get32(&honest, record + 24), 1);
    assert!(compressed > 1, "{compressed}");
    let limits = |charge: u64| {
        [
            Limits {
                max_decoded_bytes: charge,
                ..Limits::default()
            },
            Limits {
                max_member_bytes: charge,
                ..Limits::default()
            },
            Limits {
                max_archive_bytes: charge,
                ..Limits::default()
            },
        ]
    };
    for limits in limits(compressed) {
        assert_full(&analyze_with("x", &honest, &limits));
    }
    for (index, limits) in limits(compressed - 1).iter().enumerate() {
        let report = analyze_with("x", &honest, limits);
        assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
        let members = report.members.unwrap();
        // Only the cross-layer budget sets `truncated`.
        assert_eq!(
            (members.total, members.skipped, members.truncated),
            (1, 1, index == 0),
            "{index}"
        );
    }
}

/// analyser-6: the `zip` crate takes sizes and the header offset from a ZIP64
/// extra block of 24 bytes or more even when the 32-bit fields hold real
/// values, so it can read other bytes than a reader that honours those
/// fields. Such a directory is refused.
#[test]
fn va12_a_zip64_block_beside_real_32_bit_fields_closes_the_archive() {
    let decoy = class_referencing(&["java/lang/Object"]);
    let real = exec_class();
    let block = |uncompressed: u64, compressed: u64, offset: u64| {
        let mut block = vec![0x01, 0x00, 24, 0];
        block.extend(uncompressed.to_le_bytes());
        block.extend(compressed.to_le_bytes());
        block.extend(offset.to_le_bytes());
        block
    };
    // X.class has real 32-bit fields that point at a class calling
    // Runtime.exec, the checksum of the decoy, and a block that points at the
    // decoy's record (the first in the file).
    let size = decoy.len() as u64;
    let hostile = zip_entries(
        &[
            entry("Decoy.class", &decoy),
            ZipEntry {
                extra: block(size, size, 0),
                crc: Some(crc32(&decoy)),
                ..entry("X.class", &real)
            },
        ],
        0,
    );
    let report = analyze("x", &hostile);
    assert_eq!(report.format, Format::Zip);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(found(&report), vec![]);
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    assert_eq!(report.members, Some(Members::default()));
    assert_bounded(&report);
    // Nested, the parent counts it as skipped.
    let report = analyze("x", &zip(&[("lib.jar", &hostile)]));
    assert_state(&report, Analysis::Partial, Some(Reason::Bounds));
    assert_eq!(
        notes(&report),
        vec!["archive-unreadable", "members-skipped"]
    );

    // The honest form: the block holds the record's own values and the 32-bit
    // fields hold the ZIP64 marker.
    let first = 30 + "Decoy.class".len() + decoy.len();
    let honest = zip_entries(
        &[
            entry("Decoy.class", &decoy),
            ZipEntry {
                extra: block(real.len() as u64, real.len() as u64, first as u64),
                ..entry("X.class", &real)
            },
        ],
        0,
    );
    let record = honest
        .windows(4)
        .rposition(|window| window == b"PK\x01\x02")
        .unwrap();
    assert_eq!(get32(&honest, record + 42), first as u32);
    // As written the 32-bit fields are real, so even equal values are refused.
    assert_state(
        &analyze("x", &honest),
        Analysis::None,
        Some(Reason::Malformed),
    );
    // One real field is enough.
    let mut offset_only = honest.clone();
    put32(&mut offset_only, record + 20, 0xffff_ffff);
    put32(&mut offset_only, record + 24, 0xffff_ffff);
    assert_state(
        &analyze("x", &offset_only),
        Analysis::None,
        Some(Reason::Malformed),
    );
    // Control: all three are the marker, and the archive is read.
    let mut marked = offset_only.clone();
    put32(&mut marked, record + 42, 0xffff_ffff);
    let report = analyze("x", &marked);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["process-start"]);
    assert_eq!(report.members.unwrap().total, 2);
    // Two blocks beside marker fields: the crate uses the last one, a reader
    // that stops at the first reads other bytes.
    let mut blocks = block(real.len() as u64, real.len() as u64, first as u64);
    blocks.extend(block(size, size, 0));
    let mut doubled = zip_entries(
        &[
            entry("Decoy.class", &decoy),
            ZipEntry {
                extra: blocks,
                crc: Some(crc32(&decoy)),
                ..entry("X.class", &real)
            },
        ],
        0,
    );
    let record = doubled
        .windows(4)
        .rposition(|window| window == b"PK")
        .unwrap();
    for field in [20, 24, 42] {
        put32(&mut doubled, record + field, 0xffff_ffff);
    }
    let report = analyze("x", &doubled);
    assert_state(&report, Analysis::None, Some(Reason::Malformed));
    assert_eq!(notes(&report), vec!["archive-unreadable"]);
    // Control: a shorter block is only used for marker fields.
    let short = zip_entries(
        &[ZipEntry {
            extra: vec![0x01, 0x00, 8, 0, 0xee, 0xee, 0xee, 0xee, 0, 0, 0, 0],
            ..entry("X.class", &real)
        }],
        0,
    );
    let report = analyze("x", &short);
    assert_full(&report);
    assert_eq!(ids(&report), vec!["process-start"]);
}

/// analyser-8: 96 declared sections are all used and the file stays `full`;
/// the 97th is the first over the bound.
#[test]
fn va2_ninety_six_sections_are_within_the_bound_and_ninety_seven_are_not() {
    let image = hostile_base(true).build();
    // Room for 97 section records before the first section's data: the
    // records after the real one are all zero, so they describe no section.
    let at = image.import_section_offset;
    let mut bytes = image.bytes[..at].to_vec();
    bytes.extend(vec![0u8; 0x1000]);
    bytes.extend(&image.bytes[at..]);
    put32(&mut bytes, image.section_header(0) + 20, at as u32 + 0x1000);
    assert!(image.section_header(98) <= at + 0x1000);
    assert_full(&analyze("x", &bytes));
    for (count, state) in [
        (95u16, None),
        (96, None),
        (97, Some(Reason::Bounds)),
        (98, Some(Reason::Bounds)),
    ] {
        let mut bytes = bytes.clone();
        put16(&mut bytes, image.coff_offset + 2, count);
        let report = analyze("x", &bytes);
        assert_eq!(report.reason, state, "{count}");
        assert_eq!(
            report.analysis,
            if state.is_some() {
                Analysis::Partial
            } else {
                Analysis::Full
            },
            "{count}"
        );
        assert_eq!(ids(&report), vec!["network", "process-start"], "{count}");
        assert_eq!(report.pe.unwrap().imported_functions, 3, "{count}");
    }
    // The bound is a field of `Limits`: with 1, a second section is one over.
    let one = Limits {
        max_sections: 1,
        ..Limits::default()
    };
    put16(&mut bytes, image.coff_offset + 2, 2);
    assert_state(
        &analyze_with("x", &bytes, &one),
        Analysis::Partial,
        Some(Reason::Bounds),
    );
    put16(&mut bytes, image.coff_offset + 2, 1);
    assert_full(&analyze_with("x", &bytes, &one));
}

/// analyser-8: the terminator of a name is searched for in its first 4,096
/// bytes: a name of 4,095 bytes is read, one of 4,096 is not.
#[test]
fn va2_the_name_scan_ends_at_exactly_4096_bytes() {
    for wide in [false, true] {
        for (length, read) in [
            (4_094usize, true),
            (4_095, true),
            (4_096, false),
            (4_097, false),
        ] {
            let name = "A".repeat(length);
            let pe = Pe::with_imports(
                wide,
                vec![import(
                    "kernel32.dll",
                    &["WinExec", &name, "CreateProcessW"],
                )],
            );
            let report = analyze("x", &pe.build().bytes);
            let functions = report.pe.clone().unwrap().imported_functions;
            if read {
                assert_full(&report);
                assert_eq!(functions, 3, "{length}");
            } else {
                assert_state(&report, Analysis::Partial, Some(Reason::Malformed));
                assert_eq!(functions, 1, "{length}");
            }
        }
    }
}

/// analyser-8: a name is cut to exactly 256 bytes. One of 256 bytes is kept
/// whole; one of 257 loses its last byte.
#[test]
fn va2_a_name_is_cut_at_exactly_256_bytes() {
    for wide in [false, true] {
        for (length, kept) in [(255usize, 255usize), (256, 256), (257, 256), (258, 256)] {
            // The last byte differs, so a cut one byte early or late shows.
            let name = format!("{}C", "B".repeat(length - 1));
            let pe = Pe::with_imports(wide, vec![import("ws2_32.dll", &[&name])]);
            let report = analyze("x", &pe.build().bytes);
            assert_full(&report);
            let expected = format!("ws2_32.dll!{}", &name[..kept]);
            assert_eq!(
                found(&report),
                vec![("network", 1, vec![expected.as_str()])],
                "{length}"
            );
        }
    }
}

/// analyser-8: the header-damage test above has one simple coder per folder,
/// so it never reaches a folder with several coders. This one damages two:
/// a COPY chain with a bind pair, written with simple coder records and with
/// explicit stream counts. Every value of every header byte, then pairs and
/// triples of changes: a bounded report each time, never a panic.
#[test]
fn va12_damage_to_a_7z_header_with_two_coders_never_panics() {
    let simple = seven_folder_header(1, &[2, 0x01, 0, 0x01, 0, 0, 1], 2);
    let explicit = seven_folder_header(1, &[2, 0x11, 0, 1, 1, 0x11, 0, 1, 1, 0, 1], 2);
    let mut rng = Rng(0x7a7a_0002);
    for header in [simple, explicit] {
        let good = seven_with_header(b"x", &header);
        let report = analyze("x", &good);
        assert_eq!(report.format, Format::Sevenz);
        assert_full(&report);
        assert_eq!(report.members.unwrap().total, 1);
        let start = good.len() - header.len();
        let mut opened = 0u32;
        let mut check = |bytes: &mut Vec<u8>| {
            seven_seal(bytes);
            let report = analyze("x", bytes);
            assert_eq!(report.format, Format::Sevenz);
            assert_bounded(&report);
            opened += u32::from(!has(&report, Note::ArchiveUnreadable));
        };
        for at in start..good.len() {
            for value in 0..=255u8 {
                if value != good[at] {
                    let mut bytes = good.clone();
                    bytes[at] = value;
                    check(&mut bytes);
                }
            }
        }
        for _ in 0..6_000 {
            let mut bytes = good.clone();
            for _ in 0..2 + rng.below(2) {
                let at = start + rng.below(header.len());
                bytes[at] = match rng.below(3) {
                    0 => bytes[at] ^ (1 << rng.below(8)),
                    1 => rng.below(5) as u8,
                    _ => rng.next_u64() as u8,
                };
            }
            check(&mut bytes);
        }
        // The damage did not all stop at the guard.
        assert!(opened > 100, "{opened}");
    }
}
