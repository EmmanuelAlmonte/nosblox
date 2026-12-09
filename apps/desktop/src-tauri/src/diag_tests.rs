//! Pure parts of the desktop's diagnostics. The one test that starts the global sink
//! and reads the files is in ports_tests.rs (`diag_files_never_hold_secrets…`).
use super::*;

fn os(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn sha256_matches_the_standard_vectors() {
    let hash = |data: &[u8]| {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hasher.hex()
    };
    assert_eq!(
        hash(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hash(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // One million `a`, fed in uneven pieces across block boundaries.
    let mut hasher = Sha256::new();
    let data = vec![b'a'; 1_000_000];
    for piece in data.chunks(997) {
        hasher.update(piece);
    }
    assert_eq!(
        hasher.hex(),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
    // A file is hashed the same way.
    let dir = std::env::temp_dir().join(nosblox_diag::new_id("nosblox-desktop-sha"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("abc.bin");
    std::fs::write(&file, b"abc").unwrap();
    assert_eq!(
        sha256_file(&file).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(sha256_file(&dir.join("missing")), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ops_and_correlation_ids_are_bounded_and_env_safe() {
    assert!(valid_op("ui-19ad3f2c1b0-4-17"));
    assert!(valid_op(&nosblox_diag::new_id("cli")));
    for bad in ["", "a b", "x=y", "op\n", "ü", &"a".repeat(97)] {
        assert!(!valid_op(bad), "{bad:?}");
    }
    assert!(valid_corr(&"8b".repeat(16)));
    assert!(!valid_corr(&"a".repeat(65)));
    assert!(!valid_corr("a:b"));
}

#[test]
fn redaction_removes_private_keys_signer_uris_invoices_and_long_hex() {
    let secret = "a1".repeat(32);
    let text = format!(
        "nsec1qqqqqzz and ncryptsec1abc bunker://x?secret=y lnbc10u1pabc nostr+walletconnect://w key={secret} id={} ok",
        "8b".repeat(16)
    );
    let out = redact(&text);
    for gone in [
        "nsec1",
        "ncryptsec1",
        "bunker://",
        "secret=y",
        "lnbc10u",
        "walletconnect",
        &secret,
        &secret[..16],
    ] {
        assert!(!out.contains(gone), "{gone} in {out}");
    }
    assert!(out.contains("key=[hex]"), "{out}");
    // Invite IDs (32 hex) and ordinary words stay.
    assert!(out.contains(&"8b".repeat(16)), "{out}");
    assert!(out.ends_with(" ok"), "{out}");
    assert_eq!(redact("PORT_BUSY: wait"), "PORT_BUSY: wait");
    assert!(redact(&"x".repeat(5000)).chars().count() <= nosblox_diag::MAX_TEXT + 1);
}

#[test]
fn cli_arguments_keep_names_and_drop_secret_values() {
    assert_eq!(
        cli_args(&os(&["port-switch", "bo2rust", "--join", "--json"])),
        ["port-switch", "bo2rust", "--join", "--json"]
    );
    assert_eq!(
        cli_args(&os(&["x", "--code", "7K3M9", "--token=abc", "--yes"])),
        ["x", "--code", "[redacted]", "--token=[redacted]", "--yes"]
    );
    let key = "f".repeat(64);
    assert_eq!(cli_args(&os(&["show", &key])), ["show", "[hex]"]);
}

#[test]
fn window_records_are_admitted_only_as_bounded_ui_events() {
    let ok = admit_ui(map(&[
        ("ev", "ui.action"),
        ("op", "ui-1-2-3"),
        ("corr", &"8b".repeat(16)),
        ("name", "Accept"),
        ("code", "SIGNAL_FLOW"),
        ("token", "abc"),
        ("nsec_hint", "x"),
        ("private_key", "y"),
        ("Bad-Key", "z"),
        ("ts", "spoof"),
        ("text", "paste nsec1secretvalue here"),
    ]))
    .unwrap();
    assert_eq!(ok.event, "ui.action");
    assert_eq!(ok.level, Level::Info);
    assert_eq!(ok.op.as_deref(), Some("ui-1-2-3"));
    assert_eq!(ok.corr.as_deref(), Some("8b".repeat(16).as_str()));
    assert_eq!(
        ok.fields.keys().map(String::as_str).collect::<Vec<_>>(),
        ["code", "name", "text"]
    );
    assert_eq!(ok.fields["text"], "paste [redacted] here");
    // Not a ui. event, or none at all: refused.
    assert_eq!(admit_ui(map(&[("ev", "port.action")])), None);
    assert_eq!(admit_ui(map(&[("name", "x")])), None);
    // A code that is not an error code (a join code) is dropped; a bad op too.
    let toast = admit_ui(map(&[
        ("ev", "ui.toast"),
        ("code", "7K3M9PQRSTVWXYZ0ABCD"),
        ("op", "has space"),
        ("lvl", "warn"),
    ]))
    .unwrap();
    assert!(!toast.fields.contains_key("code"));
    assert_eq!(toast.op, None);
    assert_eq!(toast.level, Level::Warn);
    // Default levels: errors are errors, state is debug.
    assert_eq!(
        admit_ui(map(&[("ev", "ui.error")])).unwrap().level,
        Level::Error
    );
    assert_eq!(
        admit_ui(map(&[("ev", "ui.state")])).unwrap().level,
        Level::Debug
    );
    // At most 24 fields.
    let mut many = map(&[("ev", "ui.nav")]);
    for n in 0..40 {
        many.insert(format!("f{n:02}"), "v".into());
    }
    assert_eq!(admit_ui(many).unwrap().fields.len(), 24);
    // Without a started sink nothing is written, but records are still admitted.
    assert_eq!(
        ui_records(vec![map(&[("ev", "ui.nav")]), map(&[("ev", "nope")])]),
        1
    );
}

#[test]
fn window_and_port_status_disagreements_are_named() {
    let port = |running: bool, window: Option<&str>, session: Option<&str>| PortSeen {
        running,
        session: session.map(str::to_owned),
        window: window.map(str::to_owned),
        ..PortSeen::default()
    };
    let ui = |running: bool, window: Option<&str>, session: Option<&str>| PortUi {
        running,
        window: window.map(str::to_owned),
        session: session.map(str::to_owned),
    };
    assert_eq!(
        ui_disagrees(
            &ui(true, Some("own"), Some("s1")),
            &port(true, Some("own"), Some("s1"))
        ),
        None
    );
    assert_eq!(
        ui_disagrees(&ui(false, None, None), &port(false, None, None)),
        None
    );
    assert!(
        ui_disagrees(&ui(true, None, None), &port(false, None, None))
            .unwrap()
            .contains("port-status none")
    );
    assert!(ui_disagrees(&ui(false, None, None), &port(true, None, Some("s1"))).is_some());
    assert!(ui_disagrees(
        &ui(true, Some("own"), Some("s1")),
        &port(true, Some("own"), Some("s2"))
    )
    .unwrap()
    .contains("another session"));
    assert!(ui_disagrees(
        &ui(true, Some("own"), None),
        &port(true, Some("remote"), None)
    )
    .unwrap()
    .contains("own/remote/menu"));
    // Unknown on one side is not a disagreement.
    assert_eq!(
        ui_disagrees(
            &ui(true, None, None),
            &port(true, Some("remote"), Some("s1"))
        ),
        None
    );
    // A lasting discrepancy is written once per period.
    let reason = nosblox_diag::new_id("test-reason");
    assert!(discrepancy_due(&reason));
    assert!(!discrepancy_due(&reason));
}

#[test]
fn the_inventory_tracks_game_cli_and_desktop_processes_only() {
    assert_eq!(
        tracked(r"C:\nosblox\ports\bo2rust\active\t6-client.exe").as_deref(),
        Some("t6-client")
    );
    assert_eq!(
        tracked("/Users/x/nosblox/T6-Server").as_deref(),
        Some("t6-server")
    );
    assert_eq!(tracked(r"C:\a\nosblox.exe").as_deref(), Some("nosblox"));
    assert_eq!(
        tracked("/Applications/nosblox.app/Contents/MacOS/nosblox-desktop").as_deref(),
        Some("nosblox-desktop")
    );
    for other in [
        r"C:\Windows\explorer.exe",
        "/usr/bin/t6",
        "nosblox-helper",
        "",
    ] {
        assert_eq!(tracked(other), None, "{other}");
    }
    let ps = "  101      01:05     /Users/x/ports/bo2rust/active/t6-client\n\
              202 1-02:03:04 /bin/zsh\n\
              303 2-00:00:00 /Applications/nosblox.app/Contents/MacOS/nosblox-desktop\n\
              404 bad /usr/local/bin/nosblox\n\
              garbage line\n";
    let now = 1_796_057_568_000; // 2026-11-30T16:52:48.000Z
    let procs = parse_ps(ps, now);
    assert_eq!(
        procs
            .iter()
            .map(|proc| (proc.pid, proc.name.as_str()))
            .collect::<Vec<_>>(),
        [
            (101, "t6-client"),
            (303, "nosblox-desktop"),
            (404, "nosblox")
        ]
    );
    // Start = now minus the elapsed time, in UTC; an unreadable one is unknown.
    assert_eq!(
        procs
            .iter()
            .map(|proc| proc.started.map(nosblox_diag::rfc3339_ms))
            .collect::<Vec<_>>(),
        [
            Some("2026-11-30T16:51:43.000Z".to_string()),
            Some("2026-11-28T16:52:48.000Z".to_string()),
            None
        ]
    );
    assert_eq!(etime_secs("1-02:03:04"), Some(93_784));
    assert_eq!(etime_secs("59"), None);
    assert_eq!(procs[0].exe, "/Users/x/ports/bo2rust/active/t6-client");
    // The live listing runs and keeps only tracked names (the test binary is not one).
    assert!(processes().iter().all(|proc| tracked(&proc.exe).is_some()));
}

#[test]
fn the_data_folder_follows_the_clis_rule() {
    let local = if cfg!(target_os = "macos") {
        "HOME"
    } else if cfg!(target_os = "linux") {
        "XDG_DATA_HOME"
    } else {
        "LOCALAPPDATA"
    };
    let root = std::env::temp_dir();
    let at =
        |name: &str| -> Option<OsString> { (name == local).then(|| root.clone().into_os_string()) };
    let expected = if cfg!(target_os = "macos") {
        root.join("Library/Application Support").join("nosblox")
    } else {
        root.join("nosblox")
    };
    assert_eq!(data_dir_with(at), Some(expected));
    let fixture = root.join("fixture-data");
    let with_override = |name: &str| -> Option<OsString> {
        match name {
            "NOSBLOX_DATA_DIR" => Some(fixture.clone().into_os_string()),
            _ => at(name),
        }
    };
    // Debug builds (tests) honour the fixture override, as the CLI bridge does.
    assert_eq!(data_dir_with(with_override), Some(fixture.clone()));
    assert_eq!(data_dir_with(|_| None), None);
}

#[test]
fn error_codes_are_read_from_messages() {
    assert_eq!(code_of("PORT_BUSY: wait"), "PORT_BUSY");
    assert_eq!(code_of("something broke"), "OTHER");
    assert_eq!(code_of("CLI_FAILED: x"), "CLI_FAILED");
}

/// SL6 item 5: the desktop installs the panic hook first thing in `main`, before the
/// sink starts (`init("desktop", …)` in [`start`]), so a panic is an `app.panic`
/// record of the desktop component. The hook itself is tested in nosblox-diag.
#[test]
fn the_panic_hook_is_installed_first_in_main() {
    let main = include_str!("main.rs");
    let body = &main[main.find("fn main() {").unwrap()..];
    let hook = body.find("nosblox_diag::install_panic_hook();").unwrap();
    assert!(hook < body.find("diag::start();").unwrap());
    assert!(
        !body[..hook].contains(';'),
        "the hook is the first statement"
    );
    assert_eq!(main.matches("install_panic_hook();").count(), 1);
}
