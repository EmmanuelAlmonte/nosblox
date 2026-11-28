//! Synthetic-only ports of Bridgeworks test/install-discovery.test.mjs cases.
use nosblox_core::detect::{
    default_steam_roots, discover_steam, executable_version, fingerprint, parse_steam_metadata,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = test_paths::temp_root().join(format!(
            "nosblox-detect-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Self { root };
        fs::create_dir_all(fixture.path("steamapps/common/Example")).unwrap();
        // Explicit fixture data root; detection must not create any state in it.
        fs::create_dir(fixture.path("nosblox-data")).unwrap();
        fixture.write("steamapps/appmanifest_123.acf", manifest("Example", "123"));
        fixture
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
    fn write(&self, relative: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.path(relative), bytes).unwrap();
    }
    fn scan(&self) -> nosblox_core::detect::Discovery {
        discover_steam(std::slice::from_ref(&self.root)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only our uniquely created, absolute temporary directory is removed.
        assert!(self.root.starts_with(test_paths::temp_root()));
        assert!(
            self.root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("nosblox-detect-")
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn manifest(dir: &str, id: &str) -> String {
    format!(
        r#""AppState" {{ "appid" "{id}" "name" "Example Game" "installdir" "{dir}" "buildid" "9988" }}"#
    )
}

fn quoted(path: &Path) -> String {
    path.to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[test]
fn authored_manifest_is_discovered_without_writes_or_admission_claims() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.path("steamapps/appmanifest_123.acf")).unwrap();
    let report = fixture.scan();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(report.inspected_roots, 1);
    assert_eq!(report.installations.len(), 1);
    let app = &report.installations[0];
    assert_eq!(app.source, "steam");
    assert_eq!(app.app_id, "123");
    assert_eq!(app.name, "Example Game");
    assert_eq!(app.build_id.as_deref(), Some("9988"));
    assert_eq!(
        app.install_path,
        fixture
            .path("steamapps/common/Example")
            .canonicalize()
            .unwrap()
    );
    assert_eq!(app.metadata_hash, format!("{:x}", Sha256::digest(&before)));
    assert_eq!(
        fs::read(fixture.path("steamapps/appmanifest_123.acf")).unwrap(),
        before
    );
    assert_eq!(
        fs::read_dir(fixture.path("nosblox-data")).unwrap().count(),
        0
    );
    let json = serde_json::to_value(&report).unwrap();
    for field in ["ownership", "joinable", "compatible", "file_version"] {
        assert!(json["installations"][0].get(field).is_none());
    }
}

#[test]
fn library_roots_support_old_and_new_formats_and_deduplicate() {
    let fixture = Fixture::new();
    let other = Fixture::new();
    fixture.write(
        "steamapps/libraryfolders.vdf",
        format!(
            r#""libraryfolders" {{
        "0" {{ "path" "{}" }} "1" "{}" "2" {{ "path" "{}" }}
        "TimeNextStatsReport" "ignore"
    }}"#,
            quoted(&fixture.root),
            quoted(&other.root),
            quoted(&other.root)
        ),
    );
    let report = fixture.scan();
    assert_eq!(report.inspected_roots, 2);
    assert_eq!(report.installations.len(), 2);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

#[test]
fn missing_roots_apps_and_malformed_manifest_are_handled_independently() {
    let fixture = Fixture::new();
    fixture.write("steamapps/appmanifest_456.acf", "broken");
    let report = fixture.scan();
    assert_eq!(report.installations.len(), 1);
    assert_eq!(report.diagnostics.len(), 1);
    assert!(report.diagnostics[0].contains("appmanifest_456.acf"));
    assert!(report.diagnostics[0].starts_with("INSTALLATION_UNVERIFIED"));
    let missing = discover_steam(&[fixture.path("missing")]).unwrap();
    assert!(missing.installations.is_empty());
    assert_eq!(missing.inspected_roots, 0);
    let empty = discover_steam(&[fixture.path("nosblox-data")]).unwrap();
    assert_eq!(empty.inspected_roots, 1);
    assert!(empty.diagnostics.is_empty());
}

#[test]
fn identity_traversal_oversize_and_file_installations_reject() {
    let fixture = Fixture::new();
    fixture.write("steamapps/common/file", "not a directory");
    for text in [
        manifest("../escape", "123"),
        manifest("Example", "999"),
        " ".repeat(256 * 1024 + 1),
        manifest("file", "123"),
        manifest("missing", "123"),
    ] {
        fixture.write("steamapps/appmanifest_123.acf", text);
        let report = fixture.scan();
        assert!(report.installations.is_empty());
        assert_eq!(report.diagnostics.len(), 1, "{:?}", report.diagnostics);
    }
}

#[test]
fn metadata_requires_strict_utf8_and_a_regular_file() {
    let fixture = Fixture::new();
    fixture.write("steamapps/appmanifest_123.acf", [0xff, 0xfe, 0x00]);
    assert!(fixture.scan().diagnostics[0].contains("UTF-8"));
    fs::remove_file(fixture.path("steamapps/appmanifest_123.acf")).unwrap();
    fs::create_dir(fixture.path("steamapps/appmanifest_123.acf")).unwrap();
    let report = fixture.scan();
    assert!(report.installations.is_empty());
    assert!(report.diagnostics[0].contains("regular file"));
}

#[test]
fn every_identity_and_build_bound_is_validated() {
    let fixture = Fixture::new();
    let valid = manifest("Example", "123");
    let cases = [
        valid.replace("\"appid\" \"123\"", "\"appid\" {}"),
        manifest("Example", "1234567890123"),
        manifest("Example", "abc"),
        valid.replace("Example Game", " "),
        valid.replace("Example Game", "\u{feff}"),
        valid.replace("Example Game", "Bad\nName"),
        valid.replace("Example Game", &"x".repeat(257)),
        valid.replace("\"name\" \"Example Game\"", "\"name\" {}"),
        manifest(".", "123"),
        manifest("..", "123"),
        manifest("", "123"),
        manifest("../Example", "123"),
        manifest("C:Example", "123"),
        manifest("a\\b", "123"),
        manifest("NUL", "123"),
        manifest("COM1.txt", "123"),
        manifest("Example.", "123"),
        manifest(&"x".repeat(257), "123"),
        valid.replace("\"buildid\" \"9988\"", "\"buildid\" {}"),
        valid.replace("9988", ""),
        valid.replace("9988", "build"),
        valid.replace("9988", "123456789012345678901"),
        "\"AppState\" \"not an object\"".into(),
        "\"Other\" {}".into(),
    ];
    for text in cases {
        fixture.write("steamapps/appmanifest_123.acf", &text);
        let report = fixture.scan();
        assert!(report.installations.is_empty(), "accepted {text:?}");
        assert_eq!(
            report.diagnostics.len(),
            1,
            "{text:?}: {:?}",
            report.diagnostics
        );
    }
    fixture.write(
        "steamapps/appmanifest_123.acf",
        valid.replace(" \"buildid\" \"9988\"", ""),
    );
    assert!(fixture.scan().installations[0].build_id.is_none());
}

#[test]
fn parser_rejects_duplicate_reserved_nul_and_bad_structure() {
    for text in [
        r#""x" "a" "x" "b""#,
        r#""x" {"#,
        "\"x\" \"bad\0\"",
        r#""__proto__" "bad""#,
        r#""constructor" {}"#,
        r#""prototype" "bad""#,
        r#""" "value""#,
        "}",
        "{",
        "unquoted",
        "\u{85}",
        r#""key""#,
        r#""key" }"#,
        r#""x" "unfinished"#,
        r#""outer" { "x" "1" "x" "2" }"#,
    ] {
        assert_eq!(
            parse_steam_metadata(text).unwrap_err().code,
            "INVALID_STEAM_METADATA",
            "{text:?}"
        );
    }
}

#[test]
fn parser_preserves_comments_bom_unknown_escapes_and_empty_values() {
    let parsed = parse_steam_metadata(
        "\u{feff}// comment\n \"path\" \"C:\\\\Steam\" \"empty\" \"\" \"x\" \"a\\q\\\"b\"",
    )
    .unwrap();
    assert_eq!(parsed["path"], "C:\\Steam");
    assert_eq!(parsed["empty"], "");
    assert_eq!(parsed["x"], "a\\q\"b");
    assert_eq!(
        parse_steam_metadata(" // trailing comment").unwrap(),
        serde_json::json!({})
    );
}

#[test]
fn parser_bounds_depth_tokens_characters_and_bytes() {
    let nested = |count| format!("{}{}", "\"x\" {".repeat(count), "}".repeat(count));
    assert!(parse_steam_metadata(&nested(8)).is_ok());
    assert!(parse_steam_metadata(&nested(9)).is_err());
    assert!(parse_steam_metadata(&format!("\"x\" \"{}\"", "x".repeat(4096))).is_ok());
    assert!(parse_steam_metadata(&format!("\"x\" \"{}\"", "x".repeat(4097))).is_err());
    assert!(parse_steam_metadata(&format!("\"x\" \"{}\"", "😀".repeat(2048))).is_ok());
    assert!(parse_steam_metadata(&format!("\"x\" \"{}\"", "😀".repeat(2049))).is_err());
    let tokens = (0..8000)
        .map(|i| format!("\"{i}\" \"\" "))
        .collect::<String>();
    assert!(parse_steam_metadata(&tokens).is_err());
    let tokens = (0..7999)
        .map(|i| format!("\"{i}\" \"\" "))
        .collect::<String>();
    assert!(parse_steam_metadata(&tokens).is_ok());
    assert!(parse_steam_metadata(&" ".repeat(256 * 1024)).is_ok());
    assert!(parse_steam_metadata(&" ".repeat(256 * 1024 + 1)).is_err());
    assert!(parse_steam_metadata(&"\u{2000}".repeat(90_000)).is_err());
}

#[test]
fn supplied_and_discovered_unc_device_and_relative_roots_reject() {
    for root in [
        r"\\server\share",
        "//server/share",
        r"\\?\C:\Steam",
        r"\??\C:\Steam",
        "relative",
    ] {
        assert!(discover_steam(&[PathBuf::from(root)]).is_err(), "{root}");
    }
    let fixture = Fixture::new();
    fixture.write(
        "steamapps/libraryfolders.vdf",
        r#""libraryfolders" { "0" { "path" "//server/share" } }"#,
    );
    let report = fixture.scan();
    assert_eq!(report.inspected_roots, 1);
    assert_eq!(report.installations.len(), 1);
    assert!(report.diagnostics[0].starts_with("LIBRARIES_UNREADABLE"));
    assert!(discover_steam(&vec![fixture.root.clone(); 17]).is_err());
}

#[test]
fn malformed_library_metadata_is_visible() {
    let fixture = Fixture::new();
    for text in [
        "broken",
        r#""libraryfolders" "bad""#,
        r#""libraryfolders" { "0" {} }"#,
    ] {
        fixture.write("steamapps/libraryfolders.vdf", text);
        let report = fixture.scan();
        assert_eq!(report.installations.len(), 1);
        assert!(report.diagnostics[0].starts_with("LIBRARIES_UNREADABLE"));
    }
}

#[test]
fn existing_roots_and_library_queue_are_bounded() {
    let first = Fixture::new();
    let others = (0..17).map(|_| Fixture::new()).collect::<Vec<_>>();
    let entries = others
        .iter()
        .enumerate()
        .map(|(i, f)| format!("\"{i}\" \"{}\"", quoted(&f.root)))
        .collect::<String>();
    first.write(
        "steamapps/libraryfolders.vdf",
        format!("\"libraryfolders\" {{ {entries} }}"),
    );
    let report = first.scan();
    assert_eq!(report.inspected_roots, 16);
    assert_eq!(report.installations.len(), 16);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.starts_with("ROOT_LIMIT"))
    );
    let entries = (0..40)
        .map(|i| format!("\"{i}\" \"{}\"", quoted(&first.root)))
        .collect::<String>();
    first.write(
        "steamapps/libraryfolders.vdf",
        format!("\"libraryfolders\" {{ {entries} }}"),
    );
    let report = first.scan();
    assert_eq!(report.inspected_roots, 1);
    assert_eq!(report.installations.len(), 1);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.starts_with("LIBRARY_LIMIT"))
    );
}

#[test]
fn directory_and_manifest_enumeration_are_bounded() {
    let fixture = Fixture::new();
    for i in 1000..3050 {
        fixture.write(
            &format!("steamapps/appmanifest_{i}.acf"),
            manifest("Example", &i.to_string()),
        );
    }
    let report = fixture.scan();
    assert_eq!(report.installations.len(), 2048);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.starts_with("MANIFEST_LIMIT"))
    );
    for i in 0..2100 {
        fixture.write(&format!("steamapps/ignore-{i}"), "");
    }
    let report = fixture.scan();
    assert!(report.installations.len() <= 2048);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.starts_with("DIRECTORY_LIMIT"))
    );
}

#[test]
fn default_roots_match_platform_defaults_without_scanning() {
    let roots = default_steam_roots();
    assert!(roots.iter().all(|root| root.is_absolute()));
    assert!(roots.iter().all(|root| {
        root.file_name().is_some_and(|name| {
            let name = name.to_string_lossy();
            name.eq_ignore_ascii_case("steam") || name == "SteamLibrary"
        })
    }));
    #[cfg(windows)]
    {
        let mut expected = Vec::new();
        for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(value) = std::env::var_os(variable) {
                let root = PathBuf::from(value).join("Steam");
                if !expected.contains(&root) {
                    expected.push(root);
                }
            }
        }
        assert_eq!(roots, expected);
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(
            roots,
            [
                PathBuf::from(&home).join("Library/Application Support/Steam"),
                PathBuf::from(home).join("Games/SteamLibrary")
            ]
        );
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(
            roots,
            [
                PathBuf::from(&home).join(".local/share/Steam"),
                PathBuf::from(home).join(".steam/steam")
            ]
        );
    }
}

#[test]
fn fingerprint_synthetic_bytes_and_empty_file_are_stable_and_serializable() {
    let fixture = Fixture::new();
    for bytes in [b"synthetic executable bytes".as_slice(), b"".as_slice()] {
        fixture.write("synthetic.exe", bytes);
        let path = fixture.path("synthetic.exe");
        let before = fs::read(&path).unwrap();
        let value = fingerprint(&path).unwrap();
        assert_eq!(value.sha256, format!("{:x}", Sha256::digest(bytes)));
        assert_eq!(value.size, bytes.len() as u64);
        assert_eq!(value.file_version, None);
        assert_eq!(executable_version(&path).unwrap(), None);
        assert_eq!(
            serde_json::to_value(value.clone()).unwrap()["size"],
            bytes.len()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert!(fingerprint(&fixture.path("missing.exe")).is_err());
    assert!(fingerprint(&fixture.path("steamapps")).is_err());
    assert!(executable_version(&fixture.path("steamapps")).is_err());
}

#[cfg(unix)]
#[test]
fn metadata_content_common_apps_and_root_symlinks_reject() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let outside = Fixture::new();
    let file = fixture.path("steamapps/appmanifest_123.acf");
    fs::remove_file(&file).unwrap();
    symlink(outside.path("steamapps/appmanifest_123.acf"), &file).unwrap();
    assert!(fixture.scan().installations.is_empty());
    fs::remove_file(&file).unwrap();
    fixture.write("steamapps/appmanifest_123.acf", manifest("Alias", "123"));
    symlink(
        outside.path("steamapps/common/Example"),
        fixture.path("steamapps/common/Alias"),
    )
    .unwrap();
    assert!(fixture.scan().installations.is_empty());
    fs::remove_file(fixture.path("steamapps/common/Alias")).unwrap();
    symlink(outside.root.clone(), fixture.path("AliasRoot")).unwrap();
    assert!(
        discover_steam(&[fixture.path("AliasRoot")])
            .unwrap()
            .installations
            .is_empty()
    );
    assert!(fingerprint(&file).is_ok());
    symlink(&file, fixture.path("alias.acf")).unwrap();
    assert!(fingerprint(&fixture.path("alias.acf")).is_err());
    for relative in ["steamapps/common", "steamapps"] {
        let target = fixture.path(relative);
        fs::rename(&target, target.with_extension("original")).unwrap();
        symlink(outside.path(relative), &target).unwrap();
        assert!(fixture.scan().installations.is_empty());
        fs::remove_file(&target).unwrap();
        fs::rename(target.with_extension("original"), &target).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn fifo_manifest_and_fingerprint_do_not_block() {
    let fixture = Fixture::new();
    let pipe = fixture.path("steamapps/appmanifest_456.acf");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    // Run in a child so a blocking regression fails within two seconds.
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "fifo_child", "--ignored"])
        .env("NOSBLOX_DETECT_FIFO_FIXTURE", &fixture.root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("FIFO detection blocked");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
#[ignore = "subprocess helper for bounded FIFO inspection"]
fn fifo_child() {
    let root = PathBuf::from(std::env::var_os("NOSBLOX_DETECT_FIFO_FIXTURE").unwrap());
    let report = discover_steam(std::slice::from_ref(&root)).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.contains("appmanifest_456.acf"))
    );
    assert!(fingerprint(&root.join("steamapps/appmanifest_456.acf")).is_err());
}

#[cfg(windows)]
fn junction(target: &Path, link: &Path) {
    // New fixture junction only. No privilege changes or pre-existing links.
    // cmd's mklink treats forward separators as switches, unlike Windows file APIs.
    let target = target.to_str().unwrap().replace('/', "\\");
    let link = link.to_str().unwrap().replace('/', "\\");
    let status = std::process::Command::new("cmd.exe")
        .arg("/d")
        .arg("/c")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "Fixture junction creation failed");
}

#[cfg(windows)]
#[test]
fn junctions_cannot_escape_installation_common_apps_or_root() {
    let fixture = Fixture::new();
    let outside = Fixture::new();
    let alias = fixture.path("steamapps/common/Alias");
    junction(&outside.path("steamapps/common/Example"), &alias);
    fixture.write("steamapps/appmanifest_123.acf", manifest("Alias", "123"));
    let report = fixture.scan();
    assert!(report.installations.is_empty());
    assert!(
        report.diagnostics[0].contains("PATH_ESCAPE"),
        "{:?}",
        report.diagnostics
    );
    fs::remove_dir(&alias).unwrap();
    assert!(outside.path("steamapps/common/Example").exists());
    fixture.write("steamapps/appmanifest_123.acf", manifest("Example", "123"));
    for relative in ["steamapps/common", "steamapps"] {
        let target = fixture.path(relative);
        fs::rename(&target, target.with_extension("original")).unwrap();
        junction(&outside.path(relative), &target);
        assert!(fixture.scan().installations.is_empty());
        fs::remove_dir(&target).unwrap();
        fs::rename(target.with_extension("original"), &target).unwrap();
    }
    let root_alias = fixture.path("RootAlias");
    junction(&outside.root, &root_alias);
    assert!(
        discover_steam(std::slice::from_ref(&root_alias))
            .unwrap()
            .installations
            .is_empty()
    );
    assert!(fingerprint(&root_alias.join("steamapps/appmanifest_123.acf")).is_err());
    assert!(
        discover_steam(&[root_alias.join("missing")])
            .unwrap()
            .diagnostics[0]
            .contains("PATH_ESCAPE")
    );
    fs::remove_dir(&root_alias).unwrap();
}

#[cfg(windows)]
#[test]
fn junction_metadata_rejects_without_opening_a_directory_as_file() {
    let fixture = Fixture::new();
    let outside = Fixture::new();
    let file = fixture.path("steamapps/appmanifest_123.acf");
    fs::remove_file(&file).unwrap();
    junction(&outside.root, &file);
    let report = fixture.scan();
    assert!(report.installations.is_empty());
    assert!(
        report.diagnostics[0].contains("PATH_ESCAPE"),
        "{:?}",
        report.diagnostics
    );
    fs::remove_dir(&file).unwrap();
}

#[cfg(windows)]
#[test]
fn writable_files_are_not_fingerprinted_as_stable() {
    let fixture = Fixture::new();
    fixture.write("synthetic.exe", "synthetic");
    let path = fixture.path("synthetic.exe");
    let writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
    assert!(fingerprint(&path).is_err());
    drop(writer);
    assert!(fingerprint(&path).is_ok());
}

#[cfg(windows)]
#[test]
fn fixed_version_resource_uses_file_version_from_synthetic_pe() {
    // Author a minimal PE with one RT_VERSION resource, never execute it.
    fn put16(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put32(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut bytes = vec![0_u8; 0x600];
    bytes[..2].copy_from_slice(b"MZ");
    put32(&mut bytes, 0x3c, 0x80);
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    put16(&mut bytes, 0x84, 0x8664); // AMD64
    put16(&mut bytes, 0x86, 1); // one section
    put16(&mut bytes, 0x94, 240); // PE32+ optional header
    put16(&mut bytes, 0x96, 0x22);
    let optional = 0x98;
    put16(&mut bytes, optional, 0x20b);
    put32(&mut bytes, optional + 32, 0x1000); // section alignment
    put32(&mut bytes, optional + 36, 0x200); // file alignment
    put16(&mut bytes, optional + 40, 6); // OS version
    put16(&mut bytes, optional + 48, 6); // subsystem version
    put32(&mut bytes, optional + 56, 0x2000); // image size
    put32(&mut bytes, optional + 60, 0x200); // headers size
    put16(&mut bytes, optional + 68, 3); // console subsystem
    put32(&mut bytes, optional + 108, 16); // directory count
    put32(&mut bytes, optional + 128, 0x1000); // resource RVA
    put32(&mut bytes, optional + 132, 0x400);
    let section = optional + 240;
    bytes[section..section + 5].copy_from_slice(b".rsrc");
    put32(&mut bytes, section + 8, 0x400);
    put32(&mut bytes, section + 12, 0x1000);
    put32(&mut bytes, section + 16, 0x400);
    put32(&mut bytes, section + 20, 0x200);
    put32(&mut bytes, section + 36, 0x40000040);
    for (offset, id, next) in [
        (0, 16, 0x80000020),
        (0x20, 1, 0x80000040),
        (0x40, 1033, 0x60),
    ] {
        put16(&mut bytes, 0x200 + offset + 14, 1);
        put32(&mut bytes, 0x200 + offset + 16, id);
        put32(&mut bytes, 0x200 + offset + 20, next);
    }
    put32(&mut bytes, 0x260, 0x1100); // version data RVA
    put32(&mut bytes, 0x264, 92);
    put16(&mut bytes, 0x300, 92);
    put16(&mut bytes, 0x302, 52); // VS_FIXEDFILEINFO byte size
    for (i, unit) in "VS_VERSION_INFO\0".encode_utf16().enumerate() {
        put16(&mut bytes, 0x306 + i * 2, unit);
    }
    for (i, value) in [
        0xfeef04bd, 0x10000, 0x00010007, 0x00680000, 0x00090009, 0x00090009, 0x3f, 0, 0x40004, 1,
        0, 0, 0,
    ]
    .into_iter()
    .enumerate()
    {
        put32(&mut bytes, 0x328 + i * 4, value);
    }
    let fixture = Fixture::new();
    fixture.write("versioned.exe", &bytes);
    let path = fixture.path("versioned.exe");
    assert_eq!(
        executable_version(&path).unwrap().as_deref(),
        Some("1.7.104.0")
    );
    let print = fingerprint(&path).unwrap();
    assert_eq!(print.file_version.as_deref(), Some("1.7.104.0"));
    assert_eq!(print.sha256, format!("{:x}", Sha256::digest(&bytes)));
}

#[path = "test_paths.rs"]
mod test_paths;
