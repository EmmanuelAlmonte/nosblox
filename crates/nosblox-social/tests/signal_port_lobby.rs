//! JA12: schema v1 / D8 wire contract. Synthetic descriptors, no network.
use nosblox_social::ErrorCode;
use nosblox_social::signal::{
    Inbox, Join, NOSBLOX_SIGNAL_KIND, Rejection, SignalMessage, open, seal,
};
use nostr::event::{EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::key::Keys;
use nostr::nips::nip59::GiftWrapBuilder;
use nostr::types::Timestamp;
use serde_json::{Value, json};
use std::collections::HashSet;

const NOW: u64 = 1_900_000_000;
const CODE: &str = "0123456789ABCDEFGHJK";

fn join() -> Value {
    json!({"kind":"port-lobby", "host":"192.168.1.20", "port":7777,
        "code":CODE, "protocol":1, "rev":"abcdef0123".repeat(4),
        "prepared":"abcdef0123456789".repeat(4)})
}

fn session(join: Value) -> Value {
    json!({"v":1, "type":"session", "id":"1".repeat(32),
        "sentAt":NOW, "expiresAt":NOW+43200, "inviteId":"2".repeat(32),
        "descriptor":{"sessionId":"3".repeat(32), "packageId":"bo2rust",
            "packageVersion":"0.2.0", "join":join}})
}

fn message(value: Value) -> SignalMessage {
    serde_json::from_value(value).unwrap()
}

// Bypass outgoing validation to exercise the authenticated incoming pre-check.
fn incoming(value: &Value) -> Result<SignalMessage, Rejection> {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let rumor = EventBuilder::new(Kind::Custom(NOSBLOX_SIGNAL_KIND), value.to_string())
        .custom_created_at(Timestamp::from_secs(NOW))
        .tag(Tag::public_key(recipient.public_key()))
        .finalize_unsigned(sender.public_key());
    let wrap = GiftWrapBuilder::new(recipient.public_key(), rumor)
        .finalize(&sender)
        .unwrap();
    open(&recipient, &wrap).map(|opened| opened.message)
}

#[test]
fn port_lobby_round_trip_is_schema_v1_and_gift_wrapped() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let value = session(join());
    let message = message(value.clone());
    message.validate().unwrap();
    assert_eq!(serde_json::to_value(&message).unwrap(), value);
    let wrap = seal(&sender, &recipient.public_key(), &message).unwrap();
    assert_eq!(wrap.kind, Kind::GiftWrap);
    assert!(!wrap.content.contains(CODE));
    let mut inbox = Inbox::new(recipient, HashSet::from([sender.public_key()]));
    let accepted = inbox.accept(&wrap, NOW).unwrap();
    assert_eq!(accepted.sender, sender.public_key());
    assert_eq!(accepted.message, message);
}

#[test]
fn port_lobby_all_rfc1918_boundaries_and_numeric_limits_pass() {
    for host in [
        "10.0.0.0",
        "10.255.255.255",
        "172.16.0.0",
        "172.31.255.255",
        "192.168.0.0",
        "192.168.255.255",
    ] {
        for limit in [1, 65535] {
            let mut join = join();
            join["host"] = json!(host);
            join["port"] = json!(limit);
            join["protocol"] = json!(limit);
            let value = session(join);
            message(value.clone()).validate().unwrap();
            assert_eq!(incoming(&value).unwrap(), message(value));
        }
    }
    // Every character in the canonical alphabet is accepted, including U's
    // neighbours T and V; I, L, O and U are deliberately absent.
    for ch in "0123456789ABCDEFGHJKMNPQRSTVWXYZ".chars() {
        let mut join = join();
        join["code"] = json!(ch.to_string().repeat(20));
        message(session(join)).validate().unwrap();
    }
}

fn refused_fields() -> Vec<(&'static str, Value)> {
    let mut cases = vec![];
    for host in [
        "127.0.0.1",
        "127.255.255.255",
        "169.254.1.2",
        "100.64.0.1",
        "100.127.255.255",
        "8.8.8.8",
        "0.0.0.0",
        "255.255.255.255",
        "9.255.255.255",
        "11.0.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "192.167.255.255",
        "192.169.0.0",
        "::1",
        "fe80::1",
        "fc00::1",
        "::ffff:192.168.1.20",
        "host.local",
        "192.168.001.20",
        "192.168.1",
        "3232235796",
        "192.168.1.20:7777",
        " 192.168.1.20",
        "192.168.1.20\n",
        "192.168.1.256",
        "",
    ] {
        cases.push(("host", json!(host)));
    }
    for field in ["port", "protocol"] {
        for value in [
            json!(0),
            json!(-1),
            json!(65536),
            json!(1.5),
            json!("1"),
            json!(true),
            json!(null),
        ] {
            cases.push((field, value));
        }
    }
    for code in [
        CODE.to_lowercase(),
        CODE[..19].into(),
        format!("{CODE}0"),
        "00000-00000-00000-00000".into(),
        "".into(),
        format!("{}\n", &CODE[..19]),
        format!("{}é", &CODE[..18]),
    ] {
        cases.push(("code", json!(code)));
    }
    for ch in ['I', 'L', 'O', 'U', 'i', 'l', 'o', 'u', '-', ' ', '!'] {
        cases.push(("code", json!(format!("{}{ch}", &CODE[..19]))));
    }
    for (field, len) in [("rev", 40), ("prepared", 64)] {
        for value in [
            "a".repeat(len - 1),
            "a".repeat(len + 1),
            "A".repeat(len),
            "g".repeat(len),
            "é".repeat(len / 2),
            "".into(),
        ] {
            cases.push((field, json!(value)));
        }
    }
    cases
}

#[test]
fn port_lobby_every_field_refusal_is_typed_incoming_and_outgoing() {
    for (field, value) in refused_fields() {
        let mut join = join();
        join[field] = value;
        let value = session(join);
        assert_eq!(
            incoming(&value),
            Err(Rejection::InvalidMessage),
            "field {field}"
        );
        // Numeric range/type errors are refused by serde before a Rust value
        // can exist; semantic failures also refuse outgoing seal/validation.
        if let Ok(message) = serde_json::from_value::<SignalMessage>(value) {
            assert_eq!(
                message.validate().unwrap_err().code,
                ErrorCode::SignalInvalid
            );
            assert_eq!(
                seal(&Keys::generate(), &Keys::generate().public_key(), &message)
                    .unwrap_err()
                    .code,
                ErrorCode::SignalInvalid
            );
        }
    }
}

#[test]
fn port_lobby_exact_fields_required_and_types_closed() {
    for field in [
        "kind", "host", "port", "code", "protocol", "rev", "prepared",
    ] {
        let mut missing = join();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            incoming(&session(missing)),
            Err(Rejection::InvalidMessage),
            "missing {field}"
        );
        for wrong_type in [json!({}), json!([]), json!(false), json!(null), json!(1.5)] {
            let mut changed = join();
            changed[field] = wrong_type;
            assert_eq!(
                incoming(&session(changed)),
                Err(Rejection::InvalidMessage),
                "type {field}"
            );
        }
    }
}

#[test]
fn port_lobby_unknown_key_is_unknown_field() {
    for key in ["extra", "value", "token", "gameplay", "Code"] {
        let mut join = join();
        join[key] = json!("unexpected");
        // This exact typed rejection depends on the envelope's port-lobby key
        // list. Serde alone would return InvalidMessage, not UnknownField.
        assert_eq!(
            incoming(&session(join.clone())),
            Err(Rejection::UnknownField)
        );
        assert!(serde_json::from_value::<Join>(join).is_err());
    }
}

#[test]
fn port_lobby_duplicate_fields_refused_by_serde() {
    for field in ["host", "port", "code", "protocol", "rev", "prepared"] {
        let value = join();
        let original = value.to_string();
        let duplicate = format!("{{\"{field}\":{},{}", value[field], &original[1..]);
        assert!(serde_json::from_str::<Join>(&duplicate).is_err());
    }
}

#[test]
fn port_lobby_debug_redacts_code_at_every_level() {
    let message = message(session(join()));
    let SignalMessage::Session { descriptor, .. } = &message else {
        unreachable!()
    };
    for rendered in [
        format!("{:?}", descriptor.join),
        format!("{:#?}", descriptor.join),
        format!("{descriptor:?}"),
        format!("{descriptor:#?}"),
        format!("{message:?}"),
        format!("{message:#?}"),
    ] {
        assert!(!rendered.contains(CODE));
        assert!(rendered.contains("[REDACTED]"));
        assert!(rendered.contains("192.168.1.20"));
    }
}

#[test]
fn existing_join_kinds_keep_wire_values_validation_and_debug() {
    for join in [
        json!({"kind":"game-link", "value":"fixture.e4mc.link"}),
        json!({"kind":"address", "host":"example.org", "port":443}),
        json!({"kind":"address", "host":"127.0.0.1", "port":1}),
        json!({"kind":"address", "host":"::1", "port":65535}),
        json!({"kind":"address", "host":"8.8.8.8", "port":53}),
    ] {
        let value = session(join);
        let message = message(value.clone());
        message.validate().unwrap();
        assert_eq!(serde_json::to_value(&message).unwrap(), value);
        assert_eq!(incoming(&value).unwrap(), message);
    }
    let game_link = Join::GameLink {
        value: "fixture.e4mc.link".into(),
    };
    assert_eq!(
        format!("{game_link:?}"),
        "GameLink { value: \"fixture.e4mc.link\" }"
    );
    let address = Join::Address {
        host: "127.0.0.1".into(),
        port: 1,
    };
    assert_eq!(
        format!("{address:?}"),
        "Address { host: \"127.0.0.1\", port: 1 }"
    );
}
