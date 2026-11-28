//! D5/S7.1a/S7.3 expectations from the specification, without sockets.
use nosblox_social::relays::{
    mentions_private_relay, mentions_private_relay_beside, validate_relay_entry,
    validate_relay_list, validate_relay_url,
};
use nosblox_social::snapshot::{RelayPrivacy, RelayPrivacyStore, SnapshotStore, StoredSocial};
use nosblox_social::{ErrorCode, RelayEntry, SocialConfig};
use nostr::event::{EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::Keys;
use nostr::types::Timestamp;
use serde_json::json;
use std::fs;

fn private(url: &str) -> RelayEntry {
    RelayEntry {
        private: true,
        plaintext_confirmed: true,
        ..RelayEntry::public(url, true, true)
    }
}

#[test]
fn private_mentions_match_text_and_equivalent_ip_spellings() {
    // S7.1a compares text and parsed addresses, not just URL spellings. These
    // are mention cases, not new D5 URL-admission cases.
    for (url, text, expected) in [
        ("wss://private.example.test/a", "PRIVATE.EXAMPLE.TEST", true),
        (
            "wss://private.example.test/a",
            "WSS://PRIVATE.EXAMPLE.TEST/A",
            true,
        ),
        (
            "wss://private.example.test/a",
            "prefixprivate.example.testsuffix",
            true,
        ),
        (
            "wss://private.example.test/a",
            "wss://public.example.test",
            false,
        ),
        (
            "ws://[fe80::1]:8080",
            "ws://[fe80:0:0:0:0:0:0:1]:8080",
            true,
        ),
        (
            "ws://[fe80::1]:8080",
            "[FE80:0000:0000:0000:0000:0000:0000:0001]:9090",
            true,
        ),
        ("ws://[fe80::1]:8080", "bare FE80:0:0:0:0:0:0:1 here", true),
        ("ws://[fe80::1]:8080", "ip:FE80:0:0:0:0:0:0:1", true),
        ("ws://[fe80::1]:8080", "node:FE80:0:0:0:0:0:0:1", true),
        ("ws://[fe80::1]:8080", "(fe80:0:0:0:0:0:0:1).", true),
        ("ws://[fe80::1]:8080", "fe80:0:0:0:0:0:0:1:8080", true),
        ("wss://[fe80:0:0:0:0:0:0:1]", "FE80::1", true),
        ("ws://[fe80::1]:8080", "[fe80:0:0:0:0:0:0:2]", false),
        ("ws://[fe80::1]:8080", "[fe80:0:0:0:0:0:0:10001]", false),
        ("ws://[fe80::1]:8080", "[fe80:0:0:0:0:0:1]", false),
        ("ws://192.168.1.2:8080", "192.168.1.2", true),
        ("ws://192.168.1.2:8080", "192.168.1.2:9090", true),
        (
            "ws://192.168.1.2:8080",
            "ws://[::ffff:192.168.1.2]:9090",
            true,
        ),
        ("ws://192.168.1.2:8080", "::FFFF:C0A8:0102", true),
        ("ws://192.168.1.2:8080", "ip:::FFFF:C0A8:0102", true),
        ("ws://192.168.1.2:8080", "0:0:0:0:0:ffff:c0a8:102", true),
        ("wss://[::ffff:c0a8:102]:8080", "192.168.1.2", true),
        ("wss://[::ffff:c0a8:102]:8080", "192.168.1.2:9090", true),
        (
            "wss://[::ffff:c0a8:102]:8080",
            "[0:0:0:0:0:FFFF:192.168.1.2]:9090",
            true,
        ),
        ("ws://192.168.1.2:8080", "::ffff:c0a8:103", false),
        ("wss://[::ffff:c0a8:102]:8080", "192.168.1.3:8080", false),
        ("ws://192.168.1.2:8080", "[::c0a8:102]", false),
        ("wss://[::ffff:c0a8:102]:8080", "999.168.1.2", false),
        (
            "ws://[fe80::1]:8080",
            "arbitrary 🦀 text without an address",
            false,
        ),
        ("ws://[fe80::1]:8080", "", false),
        // Other IPv4 spellings, compared as WHATWG host parses (S7.1a).
        ("ws://192.168.1.10:7777", "ws://3232235786:7777", true),
        ("ws://192.168.1.10:7777", "ws://0xc0a8010a:7777", true),
        ("ws://192.168.1.10:7777", "ws://0XC0A8010A:7777", true),
        ("ws://192.168.1.10:7777", "ws://0300.0250.1.10:7777", true),
        ("ws://192.168.1.10:7777", "ws://0300.0250.01.012:7777", true),
        ("ws://192.168.1.10:7777", "ws://192.168.266:7777", true),
        ("ws://192.168.1.10:7777", "ws://192.11010314:7777", true),
        (
            "ws://192.168.1.10:7777",
            "ws://0xc0.0xa8.0x1.0xa:7777",
            true,
        ),
        ("ws://192.168.1.10:7777", "ws://0xc0.168.1.012./", true),
        ("ws://192.168.1.10:7777", "relay at 3232235786", false),
        ("ws://192.168.1.10:7777", "user@0xc0a8010a", true),
        ("wss://[::ffff:c0a8:10a]:7777", "ws://3232235786:7777", true),
        ("ws://192.168.1.10:7777", "ws://3232235787:7777", false),
        ("ws://192.168.1.10:7777", "ws://0xc0a8010b:7777", false),
        ("ws://192.168.1.10:7777", "ws://0300.0250.1.11:7777", false),
        ("ws://192.168.1.10:7777", "ws://192.168.267:7777", false),
        (
            "ws://192.168.1.10:7777",
            "ws://0xc0a8010a.example:7777",
            false,
        ),
        ("ws://192.168.1.10:7777", "ws://0x1c0a8010a:7777", false),
        ("ws://192.168.1.10:7777", "ws://09.168.1.10:7777", false),
        (
            "ws://192.168.1.10:7777",
            "version 1.2.3.4.5 build 0xff",
            false,
        ),
    ] {
        assert_eq!(
            mentions_private_relay(text, &[private(url)]),
            expected,
            "{url}: {text}"
        );
        assert!(
            !mentions_private_relay(text, &[]),
            "no private relays: {text}"
        );
    }
    assert!(mentions_private_relay(
        "[FE80:0:0:0:0:0:0:1]",
        &[
            private("wss://unrelated.test"),
            private("ws://[fe80::1]:8080")
        ],
    ));
}

#[test]
fn private_relay_on_a_public_relays_host_is_matched_by_full_url_only() {
    let lan = [private("ws://192.168.1.5:7777")];
    let public = ["ws://192.168.1.5:7000"];
    // The public relay's own URL names the shared host but not the private relay.
    for text in [
        "ws://192.168.1.5:7000",
        "relay at 192.168.1.5",
        "ws://192.168.1.5:77770",
    ] {
        assert!(
            !mentions_private_relay_beside(text, &lan, &public),
            "{text}"
        );
        assert!(
            mentions_private_relay(text, &lan),
            "host rule without a public host: {text}"
        );
    }
    for text in [
        "ws://192.168.1.5:7777",
        "WS://192.168.1.5:7777/",
        "(ws://192.168.1.5:7777)",
    ] {
        assert!(mentions_private_relay_beside(text, &lan, &public), "{text}");
    }
    // Hosts compare as parsed addresses and case-insensitive names.
    assert!(!mentions_private_relay_beside(
        "[::ffff:192.168.1.5]",
        &lan,
        &["wss://[::ffff:c0a8:105]:443"],
    ));
    let named = [private("wss://Relay.Home.Test/private")];
    assert!(!mentions_private_relay_beside(
        "relay.home.test",
        &named,
        &["wss://relay.home.test"]
    ));
    assert!(mentions_private_relay_beside(
        "wss://relay.home.test/private",
        &named,
        &["wss://relay.home.test"],
    ));
    // Different public hosts keep the strict host rule.
    assert!(mentions_private_relay_beside(
        "relay at 192.168.1.5",
        &lan,
        &["wss://public.test"]
    ));
    // A private relay listed among the public URLs never makes its own host public.
    assert!(mentions_private_relay_beside(
        "relay at 192.168.1.5",
        &lan,
        &["ws://192.168.1.5:7777"],
    ));
}

#[test]
fn private_mention_scanner_handles_long_invalid_runs_and_unicode() {
    let private = [private("ws://[fe80::1]:8080")];
    // Event-sized malformed runs must not trigger substring parsing at every
    // offset, nor prevent a valid later candidate from being found.
    let mut text = "a".repeat(1024 * 1024);
    text.push_str(&":".repeat(1024 * 1024));
    text.push_str(" 🦀 [not:an:ip] 999.999.999.999 ");
    assert!(!mentions_private_relay(&text, &private));
    text.push_str("[FE80:0:0:0:0:0:0:1]:8080");
    assert!(mentions_private_relay(&text, &private));
}

#[test]
fn private_mention_scanner_bounds_long_numeric_runs() {
    let private = [private("ws://192.168.1.10:7777")];
    // A megabyte of digits or hex is never handed to the URL parser, and
    // does not hide a later spelling of the address.
    let mut text = "9".repeat(1024 * 1024);
    text.push(' ');
    text.push_str(&format!("0x{}", "0".repeat(1024 * 1024)));
    text.push_str(" 0.0.0.0.0 ");
    assert!(!mentions_private_relay(&text, &private));
    text.push_str("0xc0a8010a");
    assert!(mentions_private_relay(&text, &private));
}

#[test]
fn shared_url_cases_match_d5_and_raw_host_policy() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        url: String,
        private: bool,
        plaintext_confirmed: bool,
        accepted: bool,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("data/relay_url_cases.json")).unwrap();
    for case in cases {
        let relay = RelayEntry {
            private: case.private,
            plaintext_confirmed: case.plaintext_confirmed,
            ..RelayEntry::public(&case.url, true, true)
        };
        let result = validate_relay_entry(&relay, false);
        assert_eq!(result.is_ok(), case.accepted, "{}", case.url);
        if !case.accepted {
            assert_eq!(result.unwrap_err().code, ErrorCode::InvalidRelayUrl);
        }
        if case.url.trim().to_ascii_lowercase().starts_with("ws://") {
            assert!(validate_relay_url(&case.url, false).is_err());
        }
    }
}

#[test]
fn plaintext_needs_both_flags_and_valid_url_syntax() {
    for host in [
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.1.1",
        "[fe80::1]",
    ] {
        for (is_private, confirmed) in [(false, false), (true, false), (false, true)] {
            let mut relay = private(&format!("ws://{host}"));
            relay.private = is_private;
            relay.plaintext_confirmed = confirmed;
            assert_eq!(
                validate_relay_entry(&relay, false).unwrap_err().code,
                ErrorCode::InvalidRelayUrl
            );
        }
    }
    for url in [
        "ws://u@10.0.0.1",
        "ws://@10.0.0.1",
        "ws://10.0.0.1?",
        "ws://10.0.0.1#x",
        "ws:///10.0.0.1",
    ] {
        assert_eq!(
            validate_relay_entry(&private(url), false).unwrap_err().code,
            ErrorCode::InvalidRelayUrl
        );
    }
    assert_eq!(
        validate_relay_entry(&private(" WS://10.0.0.1:80/ "), false).unwrap(),
        "ws://10.0.0.1"
    );
    for url in ["ws://127.0.0.1", "ws://localhost", "ws://[::1]"] {
        assert!(validate_relay_entry(&RelayEntry::public(url, true, true), true).is_ok());
        assert!(validate_relay_entry(&private(url), false).is_err());
    }
}

#[test]
fn duplicates_merge_flags_but_cannot_pool_plaintext_consent() {
    let mut a = RelayEntry::public("wss://EXAMPLE.test/", true, false);
    a.plaintext_confirmed = true;
    let mut b = RelayEntry::public("wss://example.test", false, true);
    b.private = true;
    let merged = validate_relay_list(&[a, b], false).unwrap();
    assert_eq!(merged, vec![private("wss://example.test")]);
    let mut a = private("ws://10.0.0.1");
    a.plaintext_confirmed = false;
    let mut b = private("ws://10.0.0.1");
    b.private = false;
    assert_eq!(
        validate_relay_list(&[a, b], false).unwrap_err().code,
        ErrorCode::InvalidRelayUrl
    );
    // Both portions may satisfy read/write for validation of the whole list.
    let public = RelayEntry::public("wss://public.test", true, false);
    let mut local = private("ws://10.0.0.1");
    local.read = false;
    assert!(validate_relay_list(&[public, local], false).is_ok());
}

#[test]
fn old_snapshot_files_load_with_public_defaults() {
    let owner = Keys::generate().public_key();
    let legacy = json!({
        "version": 1, "owner": owner.to_hex(), "contactsEvent": null,
        "metadataEvent": null, "relayListEvent": null, "profiles": {}, "syncedAt": null,
        "localRelays": [{"url":"wss://old.test","read":true,"write":true}]
    });
    let dir = std::env::temp_dir().join(format!(
        "nosblox-relay-legacy-{}-{}",
        std::process::id(),
        owner.to_hex()
    ));
    fs::create_dir(&dir).unwrap();
    let store = SnapshotStore::new(&dir);
    fs::write(
        dir.join("social-snapshot.json"),
        serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    let loaded = store.load(&owner);
    fs::remove_dir_all(&dir).unwrap();
    let loaded = loaded.unwrap();
    assert_eq!(
        loaded.local_relays.unwrap(),
        vec![RelayEntry::public("wss://old.test", true, true)]
    );
}

#[test]
fn relay_ipc_flags_default_and_serialize_in_camel_case() {
    let old: RelayEntry =
        serde_json::from_value(json!({ "url": "wss://old.test", "read": true, "write": true }))
            .unwrap();
    assert_eq!(old, RelayEntry::public("wss://old.test", true, true));
    assert_eq!(
        serde_json::to_value(private("ws://10.0.0.1")).unwrap(),
        json!({
            "url": "ws://10.0.0.1", "read": true, "write": true,
            "private": true, "plaintextConfirmed": true
        })
    );
}

#[test]
fn privacy_loading_defaults_only_when_missing_and_rejects_invalid_entries() {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let dir = TempDir(std::env::temp_dir().join(format!(
        "nosblox-relay-privacy-{}-{}",
        std::process::id(),
        Keys::generate().public_key().to_hex()
    )));
    fs::create_dir(&dir.0).unwrap();
    let store = RelayPrivacyStore::new(&dir.0);
    assert_eq!(store.load(false).unwrap(), RelayPrivacy::default());
    let path = dir.0.join(nosblox_social::snapshot::RELAY_PRIVACY_FILE);
    let valid =
        json!({ "version": 1, "privateOnly": true, "privateRelays": [private("ws://10.0.0.1")] });
    let mut wrong_version = valid.clone();
    wrong_version["version"] = 2.into();
    let mut not_private = valid.clone();
    not_private["privateRelays"][0]["private"] = false.into();
    let mut unconfirmed = valid.clone();
    unconfirmed["privateRelays"][0]["plaintextConfirmed"] = false.into();
    let mut invalid_url = valid.clone();
    invalid_url["privateRelays"][0]["url"] = "ws://[fe80::\t1]".into();
    let mut inactive = valid.clone();
    inactive["privateRelays"][0]["read"] = false.into();
    inactive["privateRelays"][0]["write"] = false.into();
    for value in [
        wrong_version,
        not_private,
        unconfirmed,
        invalid_url,
        inactive,
        json!({}),
        json!({"version": 1, "privateOnly": false}),
        json!({"version": 1, "privateOnly": true, "privateRelays": []}),
    ] {
        let bytes = serde_json::to_vec(&value).unwrap();
        fs::write(&path, &bytes).unwrap();
        let error = store.load(false).unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        assert!(
            error
                .message
                .contains("relay privacy settings could not be read")
        );
        assert!(error.message.contains("nothing was contacted"));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::write(&path, "invalid").unwrap();
    assert_eq!(store.load(false).unwrap_err().code, ErrorCode::Io);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(store.load(false).unwrap_err().code, ErrorCode::Io);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, serde_json::to_vec(&valid).unwrap()).unwrap();
    assert!(store.load(false).unwrap().private_only);
}

#[cfg(unix)]
#[test]
fn dangling_privacy_symlink_is_present_and_unreadable() {
    let dir = std::env::temp_dir().join(format!(
        "nosblox-privacy-symlink-{}-{}",
        std::process::id(),
        Keys::generate().public_key().to_hex()
    ));
    fs::create_dir(&dir).unwrap();
    std::os::unix::fs::symlink(
        dir.join("missing.json"),
        dir.join(nosblox_social::snapshot::RELAY_PRIVACY_FILE),
    )
    .unwrap();
    let result = RelayPrivacyStore::new(&dir).load(false);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::Io);
}

#[test]
fn effective_order_private_wins_and_new_public_list_keeps_private() {
    let keys = Keys::generate();
    let mut state = StoredSocial::empty(&keys.public_key());
    let mut config = SocialConfig::production(std::env::temp_dir());
    config.default_relays = vec![RelayEntry::public("wss://default.test", true, true)];
    let mut shared = private("wss://shared.test");
    shared.read = false;
    let lan = private("ws://192.168.1.1");
    let privacy = RelayPrivacy {
        private_relays: vec![shared.clone(), lan.clone()],
        ..Default::default()
    };
    assert_eq!(
        state.effective_relays(&config, &privacy),
        vec![
            config.default_relays[0].clone(),
            shared.clone(),
            lan.clone()
        ]
    );
    let local = RelayEntry::public("wss://local.test", true, true);
    state.local_relays = Some(vec![
        RelayEntry::public(&shared.url, true, false),
        local.clone(),
    ]);
    assert_eq!(
        state.effective_relays(&config, &privacy),
        vec![local, shared.clone(), lan.clone()]
    );
    for (time, public_url) in [(1, "wss://first.test"), (2, "wss://later.test")] {
        let event = EventBuilder::new(Kind::RelayList, "")
            .tags([
                Tag::parse(["r", &shared.url, "read"]).unwrap(),
                Tag::parse(["r", public_url]).unwrap(),
                Tag::parse(["r", &lan.url]).unwrap(),
            ])
            .custom_created_at(Timestamp::from_secs(time))
            .finalize(&keys)
            .unwrap();
        assert!(state.offer(&event));
        assert_eq!(privacy.private_relays, vec![shared.clone(), lan.clone()]);
        assert_eq!(
            state.effective_relays(&config, &privacy),
            vec![
                RelayEntry::public(public_url, true, true),
                shared.clone(),
                lan.clone()
            ]
        );
    }
    let reloaded: StoredSocial =
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let reloaded_privacy: RelayPrivacy =
        serde_json::from_slice(&serde_json::to_vec(&privacy).unwrap()).unwrap();
    assert_eq!(reloaded_privacy.private_relays, vec![shared, lan]);
    assert_eq!(
        reloaded.effective_relays(&config, &reloaded_privacy),
        state.effective_relays(&config, &privacy)
    );
}

#[test]
fn d5_entry_rule_holds_at_range_boundaries_and_against_bypass_spellings() {
    // S8.1 review soundness check (S7.3): RFC1918/link-local ws:// needs both
    // flags; every other spelling of a host is refused even with both.
    let entry = |url: &str, private: bool, confirmed: bool| RelayEntry {
        private,
        plaintext_confirmed: confirmed,
        ..RelayEntry::public(url, true, true)
    };
    let accepted = [
        "ws://10.0.0.0",
        "ws://10.255.255.255",
        "ws://172.16.0.0",
        "ws://172.31.255.255",
        "ws://192.168.0.0",
        "ws://192.168.255.255",
        "ws://169.254.0.0",
        "ws://169.254.255.255",
        "ws://[fe80::]",
        "ws://[febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff]",
        "WS://10.0.0.1:7777/",
        "ws://[FE80::1]:7777",
    ];
    let refused = [
        "ws://9.255.255.255",
        "ws://11.0.0.0",
        "ws://172.15.255.255",
        "ws://172.32.0.0",
        "ws://192.167.255.255",
        "ws://192.169.0.0",
        "ws://169.253.255.255",
        "ws://169.255.0.0",
        "ws://[fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff]",
        "ws://[fec0::]",
        "ws://100.64.0.1",
        "ws://100.127.255.255",
        "ws://[fc00::1]",
        "ws://[fd12:3456::1]",
        "ws://127.0.0.1",
        "ws://localhost",
        "ws://8.8.8.8",
        "ws://lan.local",
        "ws://router",
        "ws://10.0.0.1.",
        "ws://0x0a.0.0.1",
        "ws://0xa000001",
        "ws://012.0.0.1",
        "ws://10.00.0.1",
        "ws://167772161",
        "ws://10.1",
        "ws://10.0.1",
        "ws://[::ffff:10.0.0.1]",
        "ws://[::ffff:a00:1]",
        "ws://[::10.0.0.1]",
        "ws://[fe80::1%25eth0]",
        "ws://user@10.0.0.1",
        "ws://10.0.0.1@evil.example",
        "ws://:pw@10.0.0.1",
        "ws://evil.example#@10.0.0.1",
        "ws://10.0.0.1\\@evil.example",
        "ws://10.0.0.1%2f@evil.example",
        "ws://\u{ff11}\u{ff10}.0.0.1",
        "ws://10.0.0.1?x",
        "ws://10.0.0.1:99999",
        "ws://10.0.0.1 /",
        "ws:10.0.0.1",
        "ws:/10.0.0.1",
        "ws:\\\\10.0.0.1",
        "wss+ws://10.0.0.1",
    ];
    let mut failures = vec![];
    for url in accepted {
        if validate_relay_entry(&entry(url, true, true), false).is_err() {
            failures.push(format!("expected accept: {url}"));
        }
        if validate_relay_entry(&entry(url, true, false), false).is_ok()
            || validate_relay_entry(&entry(url, false, true), false).is_ok()
        {
            failures.push(format!("accepted without both flags: {url}"));
        }
    }
    for url in refused {
        if let Ok(normalized) = validate_relay_entry(&entry(url, true, true), false) {
            failures.push(format!("bypass accepted {url:?} -> {normalized}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn short_decimal_private_mentions_require_host_position() {
    for (host, text) in [
        ("10.0.0.15", "macOS 10.15"),
        ("10.0.0.5", "version 10.5"),
        ("10.0.0.1", "167772161 points"),
        ("10.0.0.0", "ratio 10.0"),
    ] {
        assert!(
            !mentions_private_relay(text, &[private(&format!("ws://{host}:7777"))]),
            "{text}"
        );
    }
    // 167772161 is 10.0.0.1; 167772175 is 10.0.0.15.
    assert!(mentions_private_relay(
        "//167772161/",
        &[private("ws://10.0.0.1:7777")]
    ));
    let relays = [private("ws://10.0.0.15:7777")];
    assert!(!mentions_private_relay("//167772161/", &relays));
    for text in [
        "ws://10.15:7777",
        "@10.15",
        "10.15:7777",
        "10.0.0.15",
        "🦀 //10.15/",
        "//167772175/",
        "full 10.0.0.15 here",
    ] {
        assert!(mentions_private_relay(text, &relays), "{text}");
    }
}
