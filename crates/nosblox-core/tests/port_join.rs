//! Lobby host and joiner contract (ports-m4.md slice 2, JF2 and JF3): JA5 secret
//! files, the invite and request formats, JA8 joiner refusals, JA9 joiner outcomes
//! and JA10 two sessions over real loopback sockets. Fake binaries and temp folders
//! only: this proves nosblox's plumbing, not BO2Rust's behaviour.
mod port_fixture;

use nosblox_core::{
    Result,
    ports::{
        join::{self, ClientFailure, FailureId, JoinInvite, JoinOutcome, JoinRequest, JoinTracker},
        prepared, secret,
        session::{self, LaunchReport, Phase, SessionPlan, SessionRequest, SessionState, Timeouts},
    },
    util,
};
use port_fixture::{Setup, wait_until};
use std::{
    collections::BTreeSet,
    fs,
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
    time::Duration,
};

fn quick() -> Timeouts {
    Timeouts {
        verify: Duration::from_secs(20),
        probe: Duration::from_secs(10),
        ready: Duration::from_secs(20),
        stop_grace: Duration::from_secs(5),
    }
}

fn temp(prefix: &str) -> std::path::PathBuf {
    let dir = port_fixture::temp_root().join(format!("nosblox-{prefix}-{}", util::unique_id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn invite_json(address: &str, code: &str, protocol: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"schema": "t6-join-invite/v1", "address": address, "code": code, "protocol": protocol})
}

const CODE: &str = "0123456789ABCDEFGHJK";

// --- JA5: secret files and join codes ----------------------------------------

#[test]
fn codes_are_twenty_canonical_crockford_characters_and_distinct() {
    let mut seen = BTreeSet::new();
    for _ in 0..1000 {
        let code = secret::new_join_code().unwrap();
        assert_eq!(code.len(), 20);
        // ^[0-9A-HJKMNP-TV-Z]{20}$
        assert!(
            code.bytes().all(|b| b.is_ascii_digit()
                || (b.is_ascii_uppercase() && !matches!(b, b'I' | b'L' | b'O' | b'U'))),
            "{code}"
        );
        assert!(secret::valid_join_code(&code));
        seen.insert(code);
    }
    assert_eq!(seen.len(), 1000, "1,000 draws are distinct");
    // Each symbol carries 5 bits: all 32 symbols appear in 20,000 draws.
    let symbols: BTreeSet<u8> = seen.iter().flat_map(|code| code.bytes()).collect();
    assert_eq!(symbols.len(), 32);
    for bad in [
        "0123456789abcdefghjk",
        "01234-56789-ABCDE-FGHJK",
        "0123456789ABCDEFGHJ",
        "0123456789ABCDEFGHJKM",
        "0123456789ABCDEFGHJU",
        "0123456789ABCDEFGHJI",
        "",
    ] {
        assert!(!secret::valid_join_code(bad), "{bad}");
    }
}

#[cfg(windows)]
#[test]
fn user_only_files_are_created_new_with_one_protected_entry_for_this_user() {
    let dir = temp("secret-acl");
    let path = dir.join("join-code.token");
    secret::create_user_only(&path, CODE.as_bytes()).unwrap();
    secret::check_user_only(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), CODE.as_bytes());
    // Create-new refuses an existing file and leaves it untouched.
    let error = secret::create_user_only(&path, b"other").unwrap_err();
    assert_eq!(error.code, "SECRET_FILE");
    assert!(
        error.message.contains("already exists"),
        "{}",
        error.message
    );
    assert_eq!(fs::read(&path).unwrap(), CODE.as_bytes());
    // Negative control: a file made with fs::write inherits the folder's DACL and
    // fails the same check.
    let plain = dir.join("plain.token");
    fs::write(&plain, CODE).unwrap();
    assert_eq!(
        secret::check_user_only(&plain).unwrap_err().code,
        "SECRET_UNSAFE"
    );
    fs::remove_dir_all(&dir).unwrap();
}

/// Rewrites a test file's DACL so each user-only rule can fail on its own.
#[cfg(windows)]
mod acl {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
    use windows::{
        Win32::{
            Foundation::BOOL,
            Security::{
                ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, CreateWellKnownSid,
                DACL_SECURITY_INFORMATION, GetAce, GetFileSecurityW, GetSecurityDescriptorDacl,
                InitializeAcl, InitializeSecurityDescriptor, PROTECTED_DACL_SECURITY_INFORMATION,
                PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR,
                SECURITY_DESCRIPTOR_CONTROL, SECURITY_MAX_SID_SIZE, SetFileSecurityW,
                SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
                UNPROTECTED_DACL_SECURITY_INFORMATION, WinWorldSid,
            },
            Storage::FileSystem::{FILE_ALL_ACCESS, FILE_GENERIC_READ},
        },
        core::PCWSTR,
    };

    /// Replaces the DACL of `path` (made by `create_user_only`) with full access
    /// for the same user, plus read access for Everyone when `everyone`, marked
    /// protected or not.
    pub fn rewrite(path: &Path, everyone: bool, protected: bool) {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let name = PCWSTR(name.as_ptr());
        let mut needed = 0u32;
        unsafe {
            let _ = GetFileSecurityW(
                name,
                DACL_SECURITY_INFORMATION.0,
                PSECURITY_DESCRIPTOR(null_mut()),
                0,
                &mut needed,
            );
            let mut current = vec![0u64; (needed as usize).div_ceil(8)];
            let descriptor = PSECURITY_DESCRIPTOR(current.as_mut_ptr().cast());
            assert!(
                GetFileSecurityW(
                    name,
                    DACL_SECURITY_INFORMATION.0,
                    descriptor,
                    needed,
                    &mut needed
                )
                .as_bool()
            );
            let mut present = BOOL(0);
            let mut defaulted = BOOL(0);
            let mut dacl: *mut ACL = null_mut();
            GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted).unwrap();
            let mut ace: *mut c_void = null_mut();
            GetAce(dacl, 0, &mut ace).unwrap();
            let user = PSID(
                std::ptr::addr_of!((*(ace as *const ACCESS_ALLOWED_ACE)).SidStart) as *mut c_void,
            );
            let mut world = vec![0u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
            let world = PSID(world.as_mut_ptr().cast());
            let mut world_len = SECURITY_MAX_SID_SIZE;
            CreateWellKnownSid(WinWorldSid, PSID(null_mut()), world, &mut world_len).unwrap();
            // ACL header plus two entries of at most the largest SID each.
            let acl_len = 8 + 2 * (8 + SECURITY_MAX_SID_SIZE);
            let mut acl_buffer = vec![0u64; (acl_len as usize).div_ceil(8)];
            let acl = acl_buffer.as_mut_ptr() as *mut ACL;
            InitializeAcl(acl, acl_len, ACL_REVISION).unwrap();
            AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS.0, user).unwrap();
            if everyone {
                AddAccessAllowedAce(acl, ACL_REVISION, FILE_GENERIC_READ.0, world).unwrap();
            }
            let mut fresh = SECURITY_DESCRIPTOR::default();
            let fresh = PSECURITY_DESCRIPTOR((&mut fresh as *mut SECURITY_DESCRIPTOR).cast());
            InitializeSecurityDescriptor(fresh, 1).unwrap();
            SetSecurityDescriptorDacl(fresh, true, Some(acl), false).unwrap();
            let (bit, information) = if protected {
                (SE_DACL_PROTECTED, PROTECTED_DACL_SECURITY_INFORMATION)
            } else {
                (
                    SECURITY_DESCRIPTOR_CONTROL(0),
                    UNPROTECTED_DACL_SECURITY_INFORMATION,
                )
            };
            SetSecurityDescriptorControl(fresh, SE_DACL_PROTECTED, bit).unwrap();
            assert!(
                SetFileSecurityW(name, DACL_SECURITY_INFORMATION | information, fresh).as_bool()
            );
            drop(acl_buffer);
            drop(current);
        }
    }
}

/// Each user-only rule refuses on its own: a DACL that is not protected even
/// with only this user's entry, and a protected DACL with a second entry.
#[cfg(windows)]
#[test]
fn user_only_check_refuses_an_unprotected_or_shared_dacl() {
    let dir = temp("secret-acl-rules");
    let control = dir.join("control.token");
    secret::create_user_only(&control, CODE.as_bytes()).unwrap();
    acl::rewrite(&control, false, true);
    secret::check_user_only(&control).unwrap();

    let unprotected = dir.join("unprotected.token");
    secret::create_user_only(&unprotected, CODE.as_bytes()).unwrap();
    acl::rewrite(&unprotected, false, false);
    let error = secret::check_user_only(&unprotected).unwrap_err();
    assert_eq!(error.code, "SECRET_UNSAFE");
    assert!(error.message.contains("inherits"), "{}", error.message);

    let shared = dir.join("shared.token");
    secret::create_user_only(&shared, CODE.as_bytes()).unwrap();
    acl::rewrite(&shared, true, true);
    let error = secret::check_user_only(&shared).unwrap_err();
    assert_eq!(error.code, "SECRET_UNSAFE");
    assert!(error.message.contains("2 entries"), "{}", error.message);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_code_scan_finds_every_form_and_skips_only_the_secret_files() {
    let dir = temp("secret-scan");
    for name in secret::SECRET_FILES {
        fs::write(dir.join(name), CODE).unwrap();
    }
    fs::write(dir.join("state.json"), b"{\"phase\":\"finished\"}").unwrap();
    assert_eq!(
        secret::scan_for_code(&dir, CODE).unwrap(),
        secret::CodeScan::Clean
    );
    fs::create_dir_all(dir.join("logs/deep")).unwrap();
    fs::write(dir.join("logs/canonical.log"), format!("x{CODE}y")).unwrap();
    fs::write(dir.join("logs/deep/grouped.log"), "01234-56789-ABCDE-FGHJK").unwrap();
    fs::write(dir.join("logs/lower.log"), CODE.to_ascii_lowercase()).unwrap();
    fs::write(
        dir.join("logs/lower-grouped.log"),
        "01234-56789-abcde-fghjk\n",
    )
    .unwrap();
    // A code split across the scan's 64 KiB reads is still found.
    let mut split = vec![b'.'; 64 * 1024 - 7];
    split.extend_from_slice(CODE.as_bytes());
    fs::write(dir.join("logs/split.log"), &split).unwrap();
    // A file named with the code is reported without its name.
    fs::write(dir.join(format!("{CODE}.txt")), b"clean").unwrap();
    // A secret file name below the top is scanned like any other file.
    fs::write(dir.join("logs/join-code.token"), CODE).unwrap();
    fs::write(dir.join("logs/clean.log"), b"nothing here").unwrap();
    let scan = secret::scan_for_code(&dir, CODE).unwrap();
    assert_eq!(
        scan,
        secret::CodeScan::Found(vec![
            "<a file named with the code>".into(),
            "logs/canonical.log".into(),
            "logs/deep/grouped.log".into(),
            "logs/join-code.token".into(),
            "logs/lower-grouped.log".into(),
            "logs/lower.log".into(),
            "logs/split.log".into(),
        ])
    );
    assert!(!scan.to_string().contains(CODE));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn remove_secrets_deletes_exactly_the_three_secret_files() {
    let dir = temp("secret-remove");
    for name in secret::SECRET_FILES {
        fs::write(dir.join(name), CODE).unwrap();
    }
    fs::write(dir.join("client-a-userinfo.json"), b"{}").unwrap();
    secret::remove_secrets(&dir).unwrap();
    for name in secret::SECRET_FILES {
        assert!(!dir.join(name).exists(), "{name}");
    }
    assert!(dir.join("client-a-userinfo.json").exists());
    // Absent files are fine.
    secret::remove_secrets(&dir).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

// --- the invite and the joiner's request -------------------------------------

#[test]
fn invites_follow_launcher_join_and_nosblox_narrows_the_address() {
    let good = invite_json("192.168.1.10:28960", CODE, 43.into());
    let invite = JoinInvite::parse(&serde_json::to_vec(&good).unwrap()).unwrap();
    assert_eq!(
        invite.address(),
        "192.168.1.10:28960".parse::<SocketAddrV4>().unwrap()
    );
    assert_eq!((invite.code(), invite.protocol()), (CODE, 43));
    assert!(
        !format!("{invite:?}").contains(CODE),
        "Debug redacts the code"
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&invite.to_json().unwrap()).unwrap(),
        good
    );
    for address in ["127.0.0.1:1", "10.0.0.2:28960", "172.31.255.1:65535"] {
        JoinInvite::parse(&serde_json::to_vec(&invite_json(address, CODE, 43.into())).unwrap())
            .unwrap();
    }
    let mut cases: Vec<(String, Vec<u8>)> = vec![];
    for address in [
        "8.8.8.8:28960",
        "169.254.1.1:1",
        "100.64.0.1:28960",
        "0.0.0.0:28960",
        "224.0.0.1:1",
        "[::1]:1",
        "localhost:1",
        "192.168.1.10:0",
        "192.168.1.10",
        "192.168.001.010:1",
        " 192.168.1.10:1",
    ] {
        cases.push((
            address.into(),
            serde_json::to_vec(&invite_json(address, CODE, 43.into())).unwrap(),
        ));
    }
    for code in [
        "0123456789abcdefghjk",
        "01234-56789-ABCDE-FGHJK",
        "0123456789ABCDEFGHJ",
        "0123456789ABCDEFGHJU",
    ] {
        cases.push((
            code.into(),
            serde_json::to_vec(&invite_json("10.0.0.2:1", code, 43.into())).unwrap(),
        ));
    }
    for protocol in [0.into(), 65536.into(), "43".into(), 43.5.into()] {
        cases.push((
            format!("protocol {protocol}"),
            serde_json::to_vec(&invite_json("10.0.0.2:1", CODE, protocol)).unwrap(),
        ));
    }
    let mut extra = good.clone();
    extra["note"] = "x".into();
    cases.push(("extra key".into(), serde_json::to_vec(&extra).unwrap()));
    let mut missing = good.clone();
    missing.as_object_mut().unwrap().remove("protocol");
    cases.push(("missing key".into(), serde_json::to_vec(&missing).unwrap()));
    let mut schema = good.clone();
    schema["schema"] = "t6-join-invite/v2".into();
    cases.push(("schema".into(), serde_json::to_vec(&schema).unwrap()));
    let mut big = serde_json::to_vec(&good).unwrap();
    big.resize(4097, b' ');
    cases.push(("over 4 KiB".into(), big));
    cases.push(("not JSON".into(), format!("code {CODE}").into_bytes()));
    for (what, bytes) in cases {
        let error = JoinInvite::parse(&bytes).unwrap_err();
        assert_eq!(error.code, "INVITE_INVALID", "{what}");
        assert!(!error.message.contains(CODE), "{what}: {}", error.message);
    }
    let mut exact = serde_json::to_vec(&good).unwrap();
    exact.resize(4096, b' ');
    JoinInvite::parse(&exact).unwrap();
}

fn request_json(rev: &str, prepared: &str, invite: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"schema": "nosblox-port-join/v1", "rev": rev, "prepared": prepared, "invite": invite})
}

#[test]
fn join_requests_are_strict_bounded_and_redacted() {
    let rev = "a".repeat(40);
    let digest = "b".repeat(64);
    let good = request_json(
        &rev,
        &digest,
        invite_json("10.0.0.2:28960", CODE, 43.into()),
    );
    let request = JoinRequest::parse(&serde_json::to_vec(&good).unwrap()).unwrap();
    assert_eq!(
        (request.rev(), request.prepared()),
        (rev.as_str(), digest.as_str())
    );
    assert_eq!(request.invite().code(), CODE);
    assert!(!format!("{request:?}").contains(CODE));
    // `inviteId` is the one optional key (diagnostics.md 3, 5): the invite's ID for
    // the diagnostics trace, never part of the code check.
    let mut traced = good.clone();
    traced["inviteId"] = "c".repeat(32).into();
    let with_id = JoinRequest::parse(&serde_json::to_vec(&traced).unwrap()).unwrap();
    assert_eq!(with_id.invite_id(), Some("c".repeat(32).as_str()));
    assert_eq!(request.invite_id(), None);
    // Its bytes stay the four-key document unless the ID is set.
    assert!(
        !String::from_utf8(request.to_json().unwrap())
            .unwrap()
            .contains("inviteId")
    );
    let mut cases: Vec<(&str, Vec<u8>)> = vec![];
    let mut extra = good.clone();
    extra["note"] = "c".repeat(32).into();
    cases.push(("extra key", serde_json::to_vec(&extra).unwrap()));
    for bad in ["", "has space", "quote\"", &"c".repeat(97)] {
        let mut id = good.clone();
        id["inviteId"] = bad.into();
        cases.push(("bad inviteId", serde_json::to_vec(&id).unwrap()));
    }
    let mut id = good.clone();
    id["inviteId"] = 7.into();
    cases.push(("inviteId not a string", serde_json::to_vec(&id).unwrap()));
    let mut nested = good.clone();
    nested["invite"]["extra"] = 1.into();
    cases.push(("extra invite key", serde_json::to_vec(&nested).unwrap()));
    let mut schema = good.clone();
    schema["schema"] = "nosblox-port-join/v2".into();
    cases.push(("schema", serde_json::to_vec(&schema).unwrap()));
    let upper = request_json(&"A".repeat(40), &digest, good["invite"].clone());
    cases.push(("upper-case rev", serde_json::to_vec(&upper).unwrap()));
    let short = request_json(&rev, &"b".repeat(63), good["invite"].clone());
    cases.push(("short digest", serde_json::to_vec(&short).unwrap()));
    let public = request_json(&rev, &digest, invite_json("8.8.8.8:1", CODE, 43.into()));
    cases.push(("public address", serde_json::to_vec(&public).unwrap()));
    let mut big = serde_json::to_vec(&good).unwrap();
    big.resize(4097, b' ');
    cases.push(("over 4 KiB", big));
    cases.push(("not JSON", b"\x00\x01binary".to_vec()));
    cases.push(("empty", vec![]));
    for (what, bytes) in cases {
        let error = JoinRequest::parse(&bytes).unwrap_err();
        assert_eq!(error.code, "INVITE_INVALID", "{what}");
        assert!(!error.message.contains(CODE), "{what}");
    }
    let mut exact = serde_json::to_vec(&good).unwrap();
    exact.resize(4096, b'\n');
    JoinRequest::parse(&exact).unwrap();
}

#[test]
fn lan_addresses_are_private_or_loopback_dotted_quads() {
    for good in ["10.0.0.2", "172.16.0.1", "192.168.1.10", "127.0.0.1"] {
        assert_eq!(
            join::lan_address(good).unwrap(),
            good.parse::<Ipv4Addr>().unwrap()
        );
    }
    for bad in [
        "8.8.8.8",
        "169.254.1.1",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "localhost",
        "192.168.1.010",
        "192.168.1.10:0",
    ] {
        assert_eq!(
            join::lan_address(bad).unwrap_err().code,
            "LAN_ADDRESS",
            "{bad}"
        );
    }
}

#[test]
fn protocol_probe_output_is_exactly_one_line() {
    assert_eq!(join::parse_protocol(b"T6_PROTOCOL 43\n"), Some(43));
    assert_eq!(join::parse_protocol(b"T6_PROTOCOL 43\r\n"), Some(43));
    assert_eq!(join::parse_protocol(b"T6_PROTOCOL 65535"), Some(65535));
    for bad in [
        &b"T6_PROTOCOL 0\n"[..],
        b"T6_PROTOCOL 65536\n",
        b"T6_PROTOCOL 043\n",
        b"T6_PROTOCOL +43\n",
        b"T6_PROTOCOL 43\nmore\n",
        b"T6_PROTOCOL 43\n\n",
        b"protocol 43\n",
        b" T6_PROTOCOL 43\n",
        b"",
    ] {
        assert_eq!(
            join::parse_protocol(bad),
            None,
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn client_lines_map_to_the_closed_set_and_hostile_arguments_are_dropped() {
    let parse = |line: &[u8]| join::parse_client_line(line);
    let failure = |id, arg: Option<&str>| {
        Some(ClientFailure {
            id,
            arg: arg.map(str::to_owned),
        })
    };
    assert_eq!(
        parse(b"CLIENT_JOIN FAILED BAD_CODE:19"),
        failure(FailureId::BadCode, Some("19"))
    );
    assert_eq!(
        parse(b"CLIENT_JOIN FAILED HOST_NOT_RUNNING\r"),
        failure(FailureId::HostNotRunning, None)
    );
    assert_eq!(
        parse(b"CLIENT_JOIN FAILED DIFFERENT_BUILD:world_sha256 mismatch"),
        failure(FailureId::DifferentBuild, Some("world_sha256 mismatch"))
    );
    for (id, expected) in [
        ("HOST_UNREACHABLE", FailureId::HostUnreachable),
        ("LOCKED_OUT", FailureId::LockedOut),
        ("FULL", FailureId::Full),
        ("HOST_LEFT", FailureId::HostLeft),
        ("OTHER", FailureId::Other),
    ] {
        assert_eq!(
            parse(format!("CLIENT_JOIN FAILED {id}").as_bytes()),
            failure(expected, None)
        );
    }
    // Unknown IDs (BO2Rust's GAME_ENDED, RULES_REJECTED, ADDR_FORMAT included) read
    // as OTHER and lose their argument; so does CANCELLED, a final-only outcome.
    for line in [
        &b"CLIENT_JOIN FAILED GAME_ENDED"[..],
        b"CLIENT_JOIN FAILED RULES_REJECTED:score_limit",
        b"CLIENT_JOIN FAILED CANCELLED",
        b"CLIENT_JOIN FAILED \xff\xfe:1",
        b"CLIENT_JOIN FAILED",
        b"CLIENT_JOIN FAILED ",
    ] {
        assert_eq!(parse(line), failure(FailureId::Other, None));
    }
    let longest = "x".repeat(128);
    assert_eq!(
        parse(format!("CLIENT_JOIN FAILED HOST_LEFT:{longest}").as_bytes()),
        failure(FailureId::HostLeft, Some(&longest))
    );
    for arg in [
        "x".repeat(129),
        "x".repeat(10 * 1024),
        "1\u{7}".into(),
        "\u{1b}[31mred".into(),
        "tab\there".into(),
        "caf\u{e9}".into(),
        String::new(),
    ] {
        assert_eq!(
            parse(format!("CLIENT_JOIN FAILED BAD_CODE:{arg}").as_bytes()),
            failure(FailureId::BadCode, None),
            "{arg:?}"
        );
    }
    for other in [
        &b"CLIENT_JOIN FAILEDX"[..],
        b"client_join failed BAD_CODE:19",
        b"note: CLIENT_JOIN FAILED BAD_CODE:19",
        b"JOIN_FAILED BAD_CODE:19",
        b"",
    ] {
        assert_eq!(parse(other), None);
    }
}

#[test]
fn the_tracker_keeps_admission_and_the_latest_failure() {
    let bad = ClientFailure {
        id: FailureId::BadCode,
        arg: Some("19".into()),
    };
    let failed = |failure: &str| JoinOutcome::Failed {
        failure: failure.into(),
    };
    let mut tracker = JoinTracker::default();
    assert_eq!(tracker.current(), JoinOutcome::Joining);
    assert_eq!(tracker.finish(), failed("CANCELLED"));
    tracker.failure(bad.clone());
    assert_eq!(tracker.current(), failed("BAD_CODE:19"));
    tracker.failure(ClientFailure {
        id: FailureId::HostLeft,
        arg: None,
    });
    assert_eq!(tracker.finish(), failed("HOST_LEFT"), "the latest wins");
    tracker.admitted();
    assert_eq!(tracker.current(), JoinOutcome::Admitted);
    tracker.failure(bad);
    assert_eq!(
        tracker.finish(),
        JoinOutcome::Admitted,
        "later failures do not undo it"
    );
    assert_eq!(
        serde_json::to_value(failed("BAD_CODE:19")).unwrap(),
        serde_json::json!({"state": "failed", "failure": "BAD_CODE:19"})
    );
    assert_eq!(
        serde_json::to_value(JoinOutcome::Joining).unwrap(),
        serde_json::json!({"state": "joining"})
    );
}

#[test]
fn connected_markers_read_player_and_server_only() {
    let marker = join::parse_connected(
        br#"{"schema":"t6-client/connected-v1","player":1,"server":"127.0.0.1:5","baseline":{}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (marker.player, marker.server),
        (1, "127.0.0.1:5".parse().unwrap())
    );
    assert!(
        join::parse_connected(br#"{"schema":"t6-client/connected-v1","pla"#)
            .unwrap()
            .is_none(),
        "a truncated marker is still being written"
    );
    assert!(join::parse_connected(b"").unwrap().is_none());
    for bad in [
        &br#"{"schema":"t6-client/connected-v2","player":1,"server":"127.0.0.1:5"}"#[..],
        br#"{"schema":"t6-client/connected-v1","player":-1,"server":"127.0.0.1:5"}"#,
        br#"{"schema":"t6-client/connected-v1","player":1,"server":"localhost:5"}"#,
        br#"{"schema":"t6-client/connected-v1","server":"127.0.0.1:5"}"#,
        b"[]",
    ] {
        assert_eq!(
            join::parse_connected(bad).unwrap_err().code,
            "CONNECTED_MALFORMED"
        );
    }
}

// --- joiner sessions on fixture processes --------------------------------------

fn digest(setup: &Setup) -> String {
    prepared::prepared_digest(&prepared::read_imported(&setup.layout()).unwrap().receipt)
}

/// A request for `setup`'s own rev and digest; the address is a loopback port that
/// only scripted joiners use.
fn request_for(setup: &Setup, address: &str, code: &str, protocol: u16) -> JoinRequest {
    let invite = JoinInvite::new(address.parse().unwrap(), code, protocol).unwrap();
    JoinRequest::new(&setup.rev(), &digest(setup), invite).unwrap()
}

fn plan_joiner(setup: &Setup, request: &JoinRequest, timeouts: Timeouts) -> Result<SessionPlan> {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::Joiner { request },
        timeouts,
    )
}

fn plan_host(setup: &Setup) -> SessionPlan {
    session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &SessionRequest::LobbyHost {
            lan: Ipv4Addr::LOCALHOST,
        },
        quick(),
    )
    .unwrap()
}

type Spawn = Box<dyn FnOnce(&Path) -> Result<session::HostProbe>>;

/// The session host runs in a thread here; the CLI runs it as its own process.
fn in_thread(setup: &Setup) -> Spawn {
    let data = setup.data.clone();
    Box::new(move |dir: &Path| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished()
                .then(|| "host thread finished".to_owned())
        }) as session::HostProbe)
    })
}

fn start_joiner(setup: &Setup, plan: &SessionPlan, request: &JoinRequest) -> Result<LaunchReport> {
    session::start_joiner(plan, &setup.data, request.invite(), in_thread(setup))
}

fn final_state(plan: &SessionPlan) -> SessionState {
    let mut state = None;
    wait_until("terminal session state", 30_000, || {
        state = session::read_state(&plan.session_dir).ok().flatten();
        state
            .as_ref()
            .is_some_and(|state| matches!(state.phase, Phase::Finished | Phase::Failed))
    });
    state.unwrap()
}

fn roles(state: &SessionState) -> Vec<&str> {
    state
        .processes
        .iter()
        .map(|process| process.role.as_str())
        .collect()
}

fn no_secret_files(dir: &Path) {
    for name in secret::SECRET_FILES {
        assert!(!dir.join(name).exists(), "{name} left in {}", dir.display());
    }
}

#[test]
fn joiner_rev_and_digest_must_match_before_anything_starts() {
    let setup = Setup::ready_to_launch("join-refuse");
    let good = request_for(&setup, "127.0.0.1:9", CODE, 43);
    let plan = plan_joiner(&setup, &good, quick()).unwrap();
    assert_eq!(plan.kind, session::SessionKind::Joiner);
    let join = plan.join.as_ref().unwrap();
    assert_eq!(join.address, "127.0.0.1:9".parse::<SocketAddrV4>().unwrap());
    assert_eq!(join.protocol, 43);
    assert_eq!(
        join.join_code_file,
        plan.session_dir.join("join-code.token")
    );
    // The plan holds the code file's path only.
    let text = serde_json::to_string(&plan).unwrap() + &plan.describe().join("\n");
    assert!(!port_fixture::holds_code(text.as_bytes(), CODE));
    assert!(
        plan.server
            .args
            .windows(2)
            .any(|w| w == ["--identity-only", "true"])
    );
    assert!(plan.clients[0].args.contains(&"--join-on-start".to_owned()));
    assert_eq!(plan.userinfo[0].name, "Guest");
    assert_eq!(plan.probe.as_ref().unwrap().args, ["--protocol-version"]);

    let other_rev =
        JoinRequest::new(&"c".repeat(40), &digest(&setup), good.invite().clone()).unwrap();
    let error = plan_joiner(&setup, &other_rev, quick()).unwrap_err();
    assert_eq!(error.code, "REV_MISMATCH");
    assert!(error.message.contains(&"c".repeat(40)) && error.message.contains(&setup.rev()));
    let other_digest =
        JoinRequest::new(&setup.rev(), &"d".repeat(64), good.invite().clone()).unwrap();
    assert_eq!(
        plan_joiner(&setup, &other_digest, quick())
            .unwrap_err()
            .code,
        "PREPARED_MISMATCH"
    );
    // Negative control for the digest check: a copy of the folder elsewhere has the
    // same digest, so the request built from it plans.
    let copy = setup.source("copy");
    let copied = prepared::prepared_digest(&prepared::read_folder(&copy).unwrap().receipt);
    let same = JoinRequest::new(&setup.rev(), &copied, good.invite().clone()).unwrap();
    plan_joiner(&setup, &same, quick()).unwrap();
    assert!(!setup.layout().sessions_dir().exists(), "nothing written");
    // start() refuses a joiner plan: only start_joiner writes its code file.
    assert_eq!(
        session::start(&plan, &setup.data, in_thread(&setup))
            .unwrap_err()
            .code,
        "PORT_CONTRACT"
    );
    // An invite that differs from the planned one is refused before anything is written.
    let other = JoinInvite::new("127.0.0.1:10".parse().unwrap(), CODE, 43).unwrap();
    assert_eq!(
        session::start_joiner(&plan, &setup.data, &other, in_thread(&setup))
            .unwrap_err()
            .code,
        "INVITE_INVALID"
    );
    assert!(!setup.layout().sessions_dir().exists());
}

/// A session host that cannot start leaves no join code behind.
#[test]
fn a_joiner_whose_host_cannot_start_leaves_no_code_file() {
    let setup = Setup::ready_to_launch("join-no-host");
    let request = request_for(&setup, "127.0.0.1:9", CODE, 43);
    let plan = plan_joiner(&setup, &request, quick()).unwrap();
    let error = session::start_joiner(&plan, &setup.data, request.invite(), |dir: &Path| {
        assert!(
            dir.join("join-code.token").is_file(),
            "written before the host"
        );
        secret::check_user_only(&dir.join("join-code.token")).unwrap();
        Err(nosblox_core::Error::new("PROCESS_START", "fixture refusal"))
    })
    .unwrap_err();
    assert_eq!(error.code, "PROCESS_START");
    no_secret_files(&plan.session_dir);
    let state = session::read_state(&plan.session_dir).unwrap().unwrap();
    assert_eq!(state.phase, Phase::Failed);
}

/// Starts a joiner that fails before its window; returns the final state.
fn refused_joiner(setup: &Setup, timeouts: Timeouts, expected: &str) -> (SessionState, String) {
    let request = request_for(setup, "127.0.0.1:9", CODE, 43);
    let plan = plan_joiner(setup, &request, timeouts).unwrap();
    let error = start_joiner(setup, &plan, &request).unwrap_err();
    assert_eq!(error.code, expected, "{}", error.message);
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.error.as_ref().unwrap().code, expected);
    assert!(state.join.is_none(), "no window started");
    assert!(!plan.launch_file.exists());
    no_secret_files(&plan.session_dir);
    assert_eq!(state.code_scan.as_deref(), Some("clean"));
    (state, error.message)
}

#[test]
fn a_failing_verify_stops_the_joiner_before_the_probe() {
    let setup = Setup::ready_to_launch("join-verify");
    let scene = setup.layout().assets_dir().join("mp_raid/scene.json");
    let mut bytes = fs::read(&scene).unwrap();
    bytes[0] ^= 1;
    fs::write(&scene, &bytes).unwrap();
    let (state, _) = refused_joiner(&setup, quick(), "PREPARED_VERIFY_FAILED");
    assert_eq!(roles(&state), ["prepare-verify"]);
}

#[test]
fn a_protocol_mismatch_stops_the_joiner_before_the_identity_build() {
    let setup = Setup::ready_to_launch("join-protocol");
    setup.behave("probe-44");
    let (state, message) = refused_joiner(&setup, quick(), "DIFFERENT_BUILD");
    assert_eq!(message, "protocol host=43 local=44");
    assert_eq!(roles(&state), ["prepare-verify", "protocol-probe"]);
}

#[test]
fn a_probe_that_hangs_or_prints_anything_else_fails_the_joiner() {
    let setup = Setup::ready_to_launch("join-probe-hang");
    setup.behave("probe-hang");
    let (state, message) = refused_joiner(
        &setup,
        Timeouts {
            probe: Duration::from_millis(1500),
            ..quick()
        },
        "PROTOCOL_PROBE_FAILED",
    );
    assert!(message.contains("did not finish"), "{message}");
    assert!(state.processes[1].terminated);
    for behavior in ["probe-garbage", "probe-fail"] {
        let setup = Setup::ready_to_launch("join-probe-bad");
        setup.behave(behavior);
        let (state, _) = refused_joiner(&setup, quick(), "PROTOCOL_PROBE_FAILED");
        assert_eq!(
            roles(&state),
            ["prepare-verify", "protocol-probe"],
            "{behavior}"
        );
    }
}

#[test]
fn an_identity_timeout_failure_or_malformed_file_fails_the_joiner() {
    let setup = Setup::ready_to_launch("join-identity-hang");
    setup.behave("identity-hang");
    let (state, _) = refused_joiner(
        &setup,
        Timeouts {
            ready: Duration::from_millis(1500),
            ..quick()
        },
        "IDENTITY_TIMEOUT",
    );
    assert_eq!(
        roles(&state),
        ["prepare-verify", "protocol-probe", "server-identity-only"]
    );
    assert!(state.processes[2].terminated);
    for (behavior, expected) in [
        ("identity-garbage", "IDENTITY_MALFORMED"),
        ("identity-exit-2", "IDENTITY_FAILED"),
    ] {
        let setup = Setup::ready_to_launch("join-identity-bad");
        setup.behave(behavior);
        let (state, _) = refused_joiner(&setup, quick(), expected);
        assert_eq!(state.processes.len(), 3, "{behavior}: no window");
    }
    // The identity's world passes the readiness world checks.
    let setup = Setup::ready_to_launch("join-identity-world");
    let mut identity = port_fixture::identity_doc();
    identity["world"]["world_kind"] = "synthetic_aabb".into();
    fs::write(
        setup.layout().assets_dir().join("fixture-identity.json"),
        serde_json::to_vec(&identity).unwrap(),
    )
    .unwrap();
    refused_joiner(&setup, quick(), "READINESS_WORLD");
}

/// A scripted joiner window; returns its plan and final state after `finish`.
fn scripted(prefix: &str, script: &[u8]) -> (Setup, SessionPlan, SessionState) {
    let setup = Setup::ready_to_launch(prefix);
    setup.join_script(script);
    let request = request_for(&setup, "127.0.0.1:9", CODE, 43);
    let plan = plan_joiner(&setup, &request, quick()).unwrap();
    let report = start_joiner(&setup, &plan, &request).unwrap();
    assert_eq!(report.server, "127.0.0.1:9");
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished, "{:?}", state.error);
    no_secret_files(&plan.session_dir);
    (setup, plan, state)
}

fn failed(failure: &str) -> Option<JoinOutcome> {
    Some(JoinOutcome::Failed {
        failure: failure.into(),
    })
}

#[test]
fn a_marker_admits_and_stop_ends_the_joiner_at_once() {
    let setup = Setup::ready_to_launch("join-admitted");
    setup.join_script(b"marker\nwait\n");
    let request = request_for(&setup, "127.0.0.1:9", CODE, 43);
    let plan = plan_joiner(&setup, &request, quick()).unwrap();
    start_joiner(&setup, &plan, &request).unwrap();
    wait_until("joiner admitted", 10_000, || {
        session::port_status(&setup.package, &setup.data, None)
            .unwrap()
            .session
            .join
            == Some(JoinOutcome::Admitted)
    });
    let status = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert_eq!(
        serde_json::to_value(&status.session).unwrap(),
        serde_json::json!({"running": true, "id": plan.session_id, "kind": "join", "address": "127.0.0.1:9", "host": null, "join": {"state": "admitted"}, "codeScan": null, "connection": null, "lobby": null})
    );
    // What the window was given: the invite address, its own baseline, Guest, and
    // the code only by file.
    let launch: serde_json::Value =
        serde_json::from_slice(&fs::read(&plan.launch_file).unwrap()).unwrap();
    assert_eq!(launch["server"], "127.0.0.1:9");
    assert_eq!(
        launch["world_sha256"],
        port_fixture::identity_doc()["baseline"]["world_sha256"]
    );
    let args = fs::read_to_string(plan.session_dir.join("joiner-args.txt")).unwrap();
    assert!(args.lines().any(|line| line == "--join-on-start"));
    assert!(args.contains("join-code.token"));
    assert!(!port_fixture::holds_code(args.as_bytes(), CODE));
    let identity = fs::read_to_string(plan.session_dir.join("identity-args.txt")).unwrap();
    assert!(!identity.contains("--bind") && !identity.contains("--shutdown"));
    let userinfo: Vec<serde_json::Value> =
        port_fixture::session_files(&plan.session_dir, ".userinfo.txt")
            .iter()
            .map(|path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap())
            .collect();
    assert_eq!(
        userinfo,
        [serde_json::json!({"schema": "t6-userinfo/v1", "name": "Guest"})]
    );
    secret::check_user_only(&plan.session_dir.join("join-code.token")).unwrap();
    secret::check_user_only(&plan.session_dir.join("client-a-userinfo.json")).unwrap();

    let started = std::time::Instant::now();
    let stopped = session::stop(&setup.package, &setup.data).unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(plan.stop_grace_ms),
        "no grace period for a joiner"
    );
    let exits: Vec<_> = stopped
        .exits
        .iter()
        .map(|exit| (exit.role.as_str(), exit.code))
        .collect();
    assert_eq!(
        exits,
        [
            ("prepare-verify", Some(0)),
            ("protocol-probe", Some(0)),
            ("server-identity-only", Some(0)),
            (
                "client-joiner",
                Some(port_fixture::stopped_window(session::TERMINATED_EXIT_CODE))
            )
        ]
    );
    let state = final_state(&plan);
    assert_eq!(state.phase, Phase::Finished);
    assert_eq!(state.join, Some(JoinOutcome::Admitted));
    // Windows ends the Job; on Unix the window's close request (SIGTERM) ends it.
    assert_eq!(
        state.processes[3].terminated,
        cfg!(windows),
        "stopped by nosblox"
    );
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("Stopped by nosblox"))
    );
    assert_eq!(state.code_scan.as_deref(), Some("clean"));
    no_secret_files(&plan.session_dir);
    let status = session::port_status(&setup.package, &setup.data, None).unwrap();
    assert!(!status.session.running);
    assert_eq!(status.session.join, Some(JoinOutcome::Admitted));
    assert_eq!(status.session.code_scan.as_deref(), Some("clean"));
}

#[test]
fn a_failure_line_then_an_exit_without_a_marker_is_that_failure() {
    let (_, _, state) = scripted(
        "join-bad-code",
        b"print fixture noise\nprint CLIENT_JOIN FAILED BAD_CODE:19\nexit 0\n",
    );
    assert_eq!(state.join, failed("BAD_CODE:19"));
}

#[test]
fn a_failure_then_a_marker_is_admitted() {
    let (_, _, state) = scripted(
        "join-retry",
        b"print CLIENT_JOIN FAILED HOST_UNREACHABLE\nsleep 300\nmarker\nsleep 300\nexit 0\n",
    );
    assert_eq!(state.join, Some(JoinOutcome::Admitted));
}

#[test]
fn an_exit_with_nothing_is_cancelled() {
    let (_, _, state) = scripted("join-cancel", b"exit 0\n");
    assert_eq!(state.join, failed("CANCELLED"));
    // A marker naming another server does not admit.
    let (_, _, state) = scripted("join-other-marker", b"marker-other\nexit 0\n");
    assert_eq!(state.join, failed("CANCELLED"));
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("another server"))
    );
}

#[test]
fn an_unknown_id_reads_as_other() {
    let (_, _, state) = scripted(
        "join-unknown",
        b"print CLIENT_JOIN FAILED GAME_ENDED:whatever\nexit 0\n",
    );
    assert_eq!(state.join, failed("OTHER"));
}

#[test]
fn hostile_arguments_are_dropped() {
    let mut long = b"print CLIENT_JOIN FAILED HOST_LEFT:".to_vec();
    long.extend(std::iter::repeat_n(b'A', 10 * 1024));
    long.extend_from_slice(b"\nexit 0\n");
    let (_, _, state) = scripted("join-long-arg", &long);
    assert_eq!(state.join, failed("HOST_LEFT"));
    let (_, _, state) = scripted(
        "join-control-arg",
        b"print CLIENT_JOIN FAILED BAD_CODE:1\x07\x1b[31m\nexit 0\n",
    );
    assert_eq!(state.join, failed("BAD_CODE"));
    // A line longer than nosblox reads is skipped whole; the next line still counts.
    let mut flood = b"print CLIENT_JOIN FAILED FULL:".to_vec();
    flood.extend(std::iter::repeat_n(b'B', 40 * 1024));
    flood.extend_from_slice(b"\nprint CLIENT_JOIN FAILED LOCKED_OUT\nexit 0\n");
    let (_, _, state) = scripted("join-flood-arg", &flood);
    assert_eq!(state.join, failed("LOCKED_OUT"));
}

/// Negative control for the joiner's code scan and the argument filter: a window
/// that prints the code in a failure line.
#[test]
fn a_window_that_prints_the_code_is_found_by_the_scan_and_kept_out_of_state() {
    let (_setup, plan, state) = scripted("join-leak", b"print-code\nexit 0\n");
    assert_eq!(state.join, failed("BAD_CODE"), "the argument held the code");
    assert!(
        state
            .notes
            .iter()
            .any(|note| note.contains("held the join code"))
    );
    assert_eq!(
        state.code_scan.as_deref(),
        Some("found: logs/client-joiner-1.stdout.log")
    );
    let recorded = fs::read(plan.session_dir.join("state.json")).unwrap();
    assert!(!port_fixture::holds_code(&recorded, CODE));
}

// --- JA10: a lobby host and a joiner over real loopback sockets --------------------

fn start_host(setup: &Setup) -> (SessionPlan, session::PortInvite) {
    let plan = plan_host(setup);
    session::start(&plan, &setup.data, in_thread(setup)).unwrap();
    let invite = session::port_invite(&setup.package, &setup.data).unwrap();
    (plan, invite)
}

fn join_with(setup: &Setup, request: &JoinRequest) -> SessionPlan {
    let plan = plan_joiner(setup, request, quick()).unwrap();
    start_joiner(setup, &plan, request).unwrap();
    plan
}

#[test]
fn two_sessions_over_loopback_admit_the_joiner_with_the_hosts_code() {
    let host = Setup::ready_to_launch("ja10-host");
    let friend = Setup::ready_to_launch("ja10-friend");
    let (host_plan, invite) = start_host(&host);
    assert_eq!(invite.rev, friend.rev());
    assert_eq!(
        invite.prepared,
        digest(&friend),
        "byte copies share a digest"
    );
    let request = JoinRequest::new(&invite.rev, &invite.prepared, invite.invite.clone()).unwrap();
    let plan = join_with(&friend, &request);
    wait_until("joiner admitted by the fake lobby", 15_000, || {
        session::read_state(&plan.session_dir)
            .ok()
            .flatten()
            .is_some_and(|state| state.join == Some(JoinOutcome::Admitted))
    });
    let marker = session::read_connected(&plan.join.as_ref().unwrap().connected_file)
        .unwrap()
        .unwrap();
    assert_eq!(marker.player, 1);
    assert_eq!(
        marker.server.to_string(),
        invite.invite.address().to_string()
    );
    session::stop(&friend.package, &friend.data).unwrap();
    session::stop(&host.package, &host.data).unwrap();
    for plan in [&plan, &host_plan] {
        let state = final_state(plan);
        assert_eq!(state.code_scan.as_deref(), Some("clean"));
        no_secret_files(&plan.session_dir);
    }
}

#[test]
fn a_wrong_code_is_refused_by_the_host_with_bad_code_19() {
    let host = Setup::ready_to_launch("ja10-bad-host");
    let friend = Setup::ready_to_launch("ja10-bad-friend");
    let (_, invite) = start_host(&host);
    let mut other = secret::new_join_code().unwrap();
    while other == invite.invite.code() {
        other = secret::new_join_code().unwrap();
    }
    let wrong = JoinInvite::new(invite.invite.address(), &other, invite.invite.protocol()).unwrap();
    let request = JoinRequest::new(&invite.rev, &invite.prepared, wrong).unwrap();
    let plan = join_with(&friend, &request);
    let state = final_state(&plan);
    assert_eq!(state.join, failed("BAD_CODE:19"));
    assert_eq!(state.code_scan.as_deref(), Some("clean"));
    session::stop(&host.package, &host.data).unwrap();
}

#[test]
fn a_host_that_stopped_first_reads_as_host_not_running() {
    let host = Setup::ready_to_launch("ja10-gone-host");
    let friend = Setup::ready_to_launch("ja10-gone-friend");
    let (_, invite) = start_host(&host);
    session::stop(&host.package, &host.data).unwrap();
    let request = JoinRequest::new(&invite.rev, &invite.prepared, invite.invite.clone()).unwrap();
    let plan = join_with(&friend, &request);
    let state = final_state(&plan);
    assert_eq!(state.join, failed("HOST_NOT_RUNNING"));
}
