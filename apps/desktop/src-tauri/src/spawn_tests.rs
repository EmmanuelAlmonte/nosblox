use super::*;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn quoted(arg: &str) -> String {
    let mut out = Vec::new();
    quote_arg(&wide(arg), &mut out).unwrap();
    String::from_utf16(&out).unwrap()
}

/// (argument, exact quoted form). Backslashes are literal except before a quote
/// or the closing quote, where they are doubled; a literal quote is `\"`.
const QUOTING: &[(&str, &str)] = &[
    ("", r#""""#),
    ("skycraft", r#""skycraft""#),
    ("--expect-plan", r#""--expect-plan""#),
    ("two words", r#""two words""#),
    ("  padded  ", r#""  padded  ""#),
    ("tab\there", "\"tab\there\""),
    ("new\nline", "\"new\nline\""),
    (r#"say "hi""#, r#""say \"hi\"""#),
    (r#"""#, r#""\"""#),
    (r#""""#, r#""\"\"""#),
    (r"C:\Games\Skyrim", r#""C:\Games\Skyrim""#),
    (r"trailing\", r#""trailing\\""#),
    (r"two\\", r#""two\\\\""#),
    (
        r"C:\Program Files\Some Dir\",
        r#""C:\Program Files\Some Dir\\""#,
    ),
    (r"mid\\dle", r#""mid\\dle""#),
    (r#"back\"quote"#, r#""back\\\"quote""#),
    (r#"two\\"quote"#, r#""two\\\\\"quote""#),
    (r#"\""#, r#""\\\"""#),
    (r"\\server\share\", r#""\\server\share\\""#),
    (
        "C:\\Users\\Zoë\\日本語 フォルダ\\🎮 game.exe",
        "\"C:\\Users\\Zoë\\日本語 フォルダ\\🎮 game.exe\"",
    ),
    ("%PATH% & | > < ^ !", "\"%PATH% & | > < ^ !\""),
];

#[test]
fn argument_quoting_table() {
    for (arg, expected) in QUOTING {
        assert_eq!(quoted(arg), *expected, "argument {arg:?}");
    }
}

#[test]
fn command_line_quotes_program_without_escapes_then_each_argument() {
    let line = command_line(
        &wide(r"C:\Program Files\nosblox\nosblox.exe"),
        &[wide("--catalog-dir"), wide(r"C:\cat dir\"), wide("")],
    )
    .unwrap();
    assert_eq!(line.last(), Some(&0));
    assert_eq!(
        String::from_utf16(&line[..line.len() - 1]).unwrap(),
        r#""C:\Program Files\nosblox\nosblox.exe" "--catalog-dir" "C:\cat dir\\" """#
    );
}

#[test]
fn command_line_refuses_quotes_nul_and_oversized_lines() {
    let program = wide(r"C:\nosblox\nosblox.exe");
    assert!(command_line(&wide(r#"C:\a"b\nosblox.exe"#), &[])
        .unwrap_err()
        .starts_with("CLI_BINARY"));
    assert!(command_line(&[], &[])
        .unwrap_err()
        .starts_with("CLI_BINARY"));
    assert!(command_line(&wide("C:\\x\0.exe"), &[])
        .unwrap_err()
        .starts_with("CLI_BINARY"));
    assert!(command_line(&program, &[wide("a\0b")])
        .unwrap_err()
        .starts_with("CLI_ARGUMENT"));
    assert!(
        command_line(&program, &[vec![b'a' as u16; MAX_COMMAND_LINE]])
            .unwrap_err()
            .contains("limit")
    );
    assert!(command_line(&program, &[vec![b'a' as u16; 1000]]).is_ok());
}

#[test]
fn environment_block_is_sorted_validated_and_double_nul_terminated() {
    let entry = |key: &str, value: &str| (wide(key), wide(value));
    let block = environment_block(vec![
        entry("b_lower", "2"),
        entry("A_UPPER", "1"),
        entry("=C:", r"C:\work"),
        entry("Path", r"C:\Windows;C:\Zoë"),
    ])
    .unwrap();
    assert_eq!(
        String::from_utf16(&block).unwrap(),
        "=C:=C:\\work\0A_UPPER=1\0b_lower=2\0Path=C:\\Windows;C:\\Zoë\0\0"
    );
    assert_eq!(environment_block(Vec::new()).unwrap(), vec![0, 0]);
    for bad in [
        entry("", "x"),
        entry("A=B", "x"),
        entry("A\0", "x"),
        entry("A", "x\0y"),
    ] {
        assert!(environment_block(vec![bad])
            .unwrap_err()
            .starts_with("CLI_ENVIRONMENT"));
    }
}

#[test]
fn child_environment_strips_fixture_overrides_case_insensitively() {
    let vars = [
        ("NOSBLOX_DATA_DIR", "C:\\fixture\\data"),
        ("nosblox_steam_root", "C:\\fixture\\steam"),
        ("Nosblox_Data_Dir", "C:\\fixture\\other"),
        ("NOSBLOX_DOWNLOADS_DIR", "C:\\fixture\\downloads"),
        ("nosblox_downloads_dir", "C:\\fixture\\other-downloads"),
        ("NOSBLOX_CLI", "C:\\nosblox.exe"),
        ("NOSBLOX_CATALOG_DIR", "C:\\catalog"),
        ("LOCALAPPDATA", "C:\\Users\\x\\AppData\\Local"),
        ("NOSBLOX_DATA_DIR_EXTRA", "kept: not an exact name"),
    ]
    .map(|(key, value)| (OsString::from(key), OsString::from(value)));
    let kept: Vec<String> = child_environment(vars)
        .into_iter()
        .map(|(key, _)| key.into_string().unwrap())
        .collect();
    assert_eq!(
        kept,
        [
            "NOSBLOX_CLI",
            "NOSBLOX_CATALOG_DIR",
            "LOCALAPPDATA",
            "NOSBLOX_DATA_DIR_EXTRA"
        ]
    );
}

/// docs/design/diagnostics.md: the diagnostics settings reach the CLI unchanged; the
/// operation is the bridge's per run, never one the desktop inherited.
#[test]
fn cli_environment_passes_diagnostics_settings_and_sets_this_runs_op() {
    let vars = [
        ("NOSBLOX_DIAG", "debug"),
        ("NOSBLOX_DIAG_DIR", "C:\\diag"),
        ("NOSBLOX_DIAG_HOST", "PC-1"),
        ("NOSBLOX_DIAG_OP", "inherited-op"),
        ("nosblox_diag_op", "inherited-lower"),
        ("NOSBLOX_DATA_DIR", "C:\\fixture\\data"),
        ("PATH", "C:\\bin"),
    ]
    .map(|(key, value)| (OsString::from(key), OsString::from(value)));
    let pairs = |op: Option<&str>| -> Vec<(String, String)> {
        cli_environment(vars.clone(), op)
            .into_iter()
            .map(|(key, value)| (key.into_string().unwrap(), value.into_string().unwrap()))
            .collect()
    };
    let expected_base = [
        ("NOSBLOX_DIAG", "debug"),
        ("NOSBLOX_DIAG_DIR", "C:\\diag"),
        ("NOSBLOX_DIAG_HOST", "PC-1"),
        ("PATH", "C:\\bin"),
    ]
    .map(|(key, value)| (key.to_string(), value.to_string()));
    assert_eq!(pairs(None), expected_base);
    let mut with_op = expected_base.to_vec();
    with_op.push(("NOSBLOX_DIAG_OP".into(), "ui-18f-2a-7".into()));
    assert_eq!(pairs(Some("ui-18f-2a-7")), with_op);
    // An op that is not env-safe is not passed.
    assert_eq!(pairs(Some("bad op\n")), expected_base);
    assert!(is_stripped(OsStr::new("Nosblox_Diag_Op")));
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, path::Path};

    #[link(name = "shell32")]
    extern "system" {
        fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    /// Independent check against the system parser (shell32's CommandLineToArgvW).
    #[test]
    fn command_line_round_trips_through_command_line_to_argv_w() {
        let program = wide("C:\\Program Files\\Zoë 日本\\nosblox.exe");
        let mut args: Vec<Vec<u16>> = QUOTING.iter().map(|(arg, _)| wide(arg)).collect();
        args.push(vec![0xD800, b'x' as u16]); // unpaired surrogate passes through
        let line = command_line(&program, &args).unwrap();
        let mut count = 0;
        let argv = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
        assert!(!argv.is_null());
        let parsed: Vec<Vec<u16>> = (0..count as usize)
            .map(|index| unsafe {
                let arg = *argv.add(index);
                let len = (0..).take_while(|&i| *arg.add(i) != 0).count();
                std::slice::from_raw_parts(arg, len).to_vec()
            })
            .collect();
        unsafe { LocalFree(argv.cast()) };
        assert_eq!(parsed[0], program);
        assert_eq!(parsed[1..], args[..]);
    }

    #[test]
    fn run_captured_refuses_nul_arguments_and_reports_missing_binaries() {
        let missing = std::env::temp_dir().join("nosblox-desktop-missing-cli\\nosblox.exe");
        assert!(!missing.exists());
        let error = run_captured(&missing, &[OsString::from("a\0b")])
            .err()
            .unwrap();
        assert!(error.starts_with("CLI_ARGUMENT"), "{error}");
        let error = run_captured(&missing, &[OsString::from("status")])
            .err()
            .unwrap();
        assert!(error.starts_with("CLI_START"), "{error}");
        // A bare name is never searched for on PATH: lpApplicationName is literal.
        let error = run_captured(Path::new("cmd.exe"), &[]).err().unwrap();
        assert!(error.starts_with("CLI_START"), "{error}");
    }
}
