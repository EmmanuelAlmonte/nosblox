//! D5/S7.1a/S7.3 expectations from the specification, without sockets.
use nosblox_social::relays::{validate_relay_entry, validate_relay_list, validate_relay_url};
use nosblox_social::snapshot::{SnapshotStore, StoredSocial};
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
fn d5_address_boundaries() {
    for (host, allowed) in [
        ("9.255.255.255", false),
        ("10.0.0.0", true),
        ("10.255.255.255", true),
        ("11.0.0.0", false),
        ("172.15.255.255", false),
        ("172.16.0.0", true),
        ("172.31.255.255", true),
        ("172.32.0.0", false),
        ("192.167.255.255", false),
        ("192.168.0.0", true),
        ("192.168.255.255", true),
        ("192.169.0.0", false),
        ("169.253.255.255", false),
        ("169.254.0.0", true),
        ("169.254.255.255", true),
        ("169.255.0.0", false),
        ("[fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff]", false),
        ("[fe80::]", true),
        ("[febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff]", true),
        ("[fec0::]", false),
        ("relay.lan", false),
        ("localhost", false),
        ("[fe80::1%25en0]", false),
        ("[fe80::1%en0]", false),
        ("100.64.0.0", false),
        ("100.127.255.255", false),
        ("[fc00::]", false),
        ("[fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff]", false),
        ("8.8.8.8", false),
        ("[2001:4860::8888]", false),
        ("192.0.2.1", false),
        ("198.51.100.1", false),
        ("203.0.113.1", false),
        ("[2001:db8::1]", false),
        ("127.0.0.1", false),
        ("[::1]", false),
        ("10.1", false),
        ("0x0a000001", false),
        ("167772161", false),
        ("010.0.0.1", false),
        ("[::ffff:10.0.0.1]", false),
    ] {
        let url = format!("ws://{host}:8080");
        let result = validate_relay_list(&[private(&url)], false);
        assert_eq!(result.is_ok(), allowed, "{host}");
        if !allowed {
            assert_eq!(
                result.unwrap_err().code,
                ErrorCode::InvalidRelayUrl,
                "{host}"
            );
        }
        // This API must keep its original policy even for D5 LAN addresses.
        assert!(validate_relay_url(&url, false).is_err(), "{host}");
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
    assert!(!loaded.private_only);
    assert!(loaded.private_relays.is_empty());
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
fn effective_order_private_wins_and_new_public_list_keeps_private() {
    let keys = Keys::generate();
    let mut state = StoredSocial::empty(&keys.public_key());
    let mut config = SocialConfig::production(std::env::temp_dir());
    config.default_relays = vec![RelayEntry::public("wss://default.test", true, true)];
    let mut shared = private("wss://shared.test");
    shared.read = false;
    let lan = private("ws://192.168.1.1");
    state.private_relays = vec![shared.clone(), lan.clone()];
    assert_eq!(
        state.effective_relays(&config),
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
        state.effective_relays(&config),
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
        assert_eq!(state.private_relays, vec![shared.clone(), lan.clone()]);
        assert_eq!(
            state.effective_relays(&config),
            vec![
                RelayEntry::public(public_url, true, true),
                shared.clone(),
                lan.clone()
            ]
        );
    }
    let reloaded: StoredSocial =
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    assert_eq!(reloaded.private_relays, vec![shared, lan]);
    assert_eq!(
        reloaded.effective_relays(&config),
        state.effective_relays(&config)
    );
}
