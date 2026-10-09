//! Expected wire values and limits come from multiplayer-m3.md, schema v1,
//! D1/D2/D3 and S1. No live relays or game data are used.

use nosblox_social::ErrorCode;
use nosblox_social::signal::{
    Inbox, Join, MAX_FUTURE_SKEW_SECS, MAX_INVITE_RESPONSE_TTL_SECS, MAX_INVITE_TTL_SECS,
    MAX_PRESENCE_TTL_SECS, MAX_REVOKE_TTL_SECS, MAX_SEAL_JSON_BYTES, MAX_SESSION_TTL_SECS,
    MAX_SIGNAL_CONTENT_BYTES, MAX_WRAP_CONTENT_CHARS, NOSBLOX_SIGNAL_KIND, REPLAY_CAPACITY,
    Rejection, ReplayEntry, SignalMessage, WRAP_EXPIRATION_SECS, WRAP_TIMESTAMP_TWEAK_SECS, open,
    seal,
};
use nostr::event::{
    Event, EventBuilder, EventId, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag, UnsignedEvent,
};
use nostr::filter::Filter;
use nostr::key::Keys;
use nostr::nips::{
    nip44,
    nip59::{GiftWrapBuilder, GiftWrapSealBuilder, UnwrappedGift},
};
use nostr::types::Timestamp;
use nostr_sdk::client::Client;
use nostr_sdk::local_relay::LocalRelay;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

const NOW: u64 = 1_900_000_000;
const MESSAGE_ID: &str = "0123456789abcdef0123456789abcdef";
const INVITE_ID: &str = "fedcba9876543210fedcba9876543210";
const SESSION_ID: &str = "abcdef0123456789abcdef0123456789";
const PACKAGE_HASH: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

fn presence() -> Value {
    json!({"v":1,"type":"presence","id":MESSAGE_ID,"sentAt":NOW,"expiresAt":NOW+600,
        "state":"playing","packageId":"skycraft-fixture","packageTitle":"Fixture SkyCraft"})
}

fn invite() -> Value {
    json!({"v":1,"type":"invite","id":MESSAGE_ID,"sentAt":NOW,"expiresAt":NOW+86400,
        "inviteId":INVITE_ID,"packageId":"skycraft-fixture","packageVersion":"fixture-release-0.1.2",
        "packageSha256":PACKAGE_HASH,"note":"Meet in the synthetic fixture world"})
}

fn response() -> Value {
    json!({"v":1,"type":"invite-response","id":MESSAGE_ID,"sentAt":NOW,"expiresAt":NOW+86400,
        "inviteId":INVITE_ID,"accept":true})
}

fn session() -> Value {
    json!({"v":1,"type":"session","id":MESSAGE_ID,"sentAt":NOW,"expiresAt":NOW+43200,
        "inviteId":INVITE_ID,"descriptor":{"sessionId":SESSION_ID,"packageId":"skycraft-fixture",
            "packageVersion":"fixture-release-0.1.2","packageSha256":PACKAGE_HASH,"gameVersion":"1.7.104",
            "join":{"kind":"game-link","value":"fixture-world.e4mc.link"}}})
}

fn revoke() -> Value {
    json!({"v":1,"type":"revoke","id":MESSAGE_ID,"sentAt":NOW,"expiresAt":NOW+86400,
        "inviteId":INVITE_ID,"reason":"The fixture session has ended"})
}

fn model(value: &Value) -> SignalMessage {
    serde_json::from_value(value.clone()).unwrap()
}

fn inbox(owner: &Keys, sender: &Keys) -> Inbox {
    Inbox::new(owner.clone(), HashSet::from([sender.public_key()]))
}

// Hostile events are built only in test code, through the dependency's builder.
// The nosblox library never exposes an arbitrary-event signing operation.
fn raw_content(
    sender: &Keys,
    recipient: &Keys,
    content: &str,
    time: u64,
    kind: u16,
    tags: Vec<Tag>,
) -> Event {
    let rumor = EventBuilder::new(Kind::Custom(kind), content)
        .custom_created_at(Timestamp::from_secs(time))
        .tags(tags)
        .finalize_unsigned(sender.public_key());
    if serde_json::from_str::<Value>(content).is_ok_and(|v| v["type"] == "presence") {
        let inner = GiftWrapSealBuilder::new(rumor, recipient.public_key())
            .finalize(sender)
            .unwrap();
        let ephemeral = Keys::generate();
        let content_encrypted = nip44::encrypt(
            ephemeral.secret_key(),
            &recipient.public_key(),
            inner.as_json(),
            nip44::Version::V2,
        )
        .unwrap();
        let expires = serde_json::from_str::<Value>(content).unwrap()["expiresAt"]
            .as_u64()
            .unwrap_or(NOW + 600);
        return EventBuilder::new(Kind::Custom(21059), content_encrypted)
            .custom_created_at(Timestamp::from_secs(time))
            .tag(Tag::public_key(recipient.public_key()))
            .tag(Tag::expiration(Timestamp::from_secs(expires)))
            .finalize(&ephemeral)
            .unwrap();
    }
    GiftWrapBuilder::new(recipient.public_key(), rumor)
        .expiration(Duration::from_secs(86400 + 172800))
        .finalize(sender)
        .unwrap()
}

fn raw(sender: &Keys, recipient: &Keys, value: &Value) -> Event {
    raw_content(
        sender,
        recipient,
        &value.to_string(),
        value["sentAt"].as_u64().unwrap_or(NOW),
        7470,
        vec![Tag::public_key(recipient.public_key())],
    )
}

fn rumor(sender: &Keys, recipient: &Keys) -> UnsignedEvent {
    EventBuilder::new(Kind::Custom(7470), invite().to_string())
        .custom_created_at(Timestamp::from_secs(NOW))
        .tag(Tag::public_key(recipient.public_key()))
        .finalize_unsigned(sender.public_key())
}

fn inner_seal(
    sender: &Keys,
    recipient: &Keys,
    rumor_json: &str,
    kind: Kind,
    tags: Vec<Tag>,
) -> Event {
    let encrypted = nip44::encrypt(
        sender.secret_key(),
        &recipient.public_key(),
        rumor_json,
        nip44::Version::V2,
    )
    .unwrap();
    EventBuilder::new(kind, encrypted)
        .tags(tags)
        .finalize(sender)
        .unwrap()
}

fn wrap_seal_json(recipient: &Keys, seal_json: &str) -> Event {
    let ephemeral = Keys::generate();
    let encrypted = nip44::encrypt(
        ephemeral.secret_key(),
        &recipient.public_key(),
        seal_json,
        nip44::Version::V2,
    )
    .unwrap();
    EventBuilder::new(Kind::GiftWrap, encrypted)
        .tag(Tag::public_key(recipient.public_key()))
        .finalize(&ephemeral)
        .unwrap()
}

fn wrap_seal(recipient: &Keys, seal: &Event) -> Event {
    wrap_seal_json(recipient, &serde_json::to_string(seal).unwrap())
}

fn rejected(value: Value, expected: Rejection) {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    assert_eq!(
        inbox(&recipient, &sender).accept(&raw(&sender, &recipient, &value), NOW),
        Err(expected)
    );
}

fn round_trip(value: Value) {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let message = model(&value);
    assert_eq!(serde_json::to_value(&message).unwrap(), value);
    let wrap = seal(&sender, &recipient.public_key(), &message).unwrap();
    let inner_rumor = if value["type"] == "presence" {
        assert_eq!(wrap.kind, Kind::Custom(21059));
        let inner: Event = serde_json::from_str(
            &nip44::decrypt(recipient.secret_key(), &wrap.pubkey, &wrap.content).unwrap(),
        )
        .unwrap();
        serde_json::from_str::<UnsignedEvent>(
            &nip44::decrypt(recipient.secret_key(), &inner.pubkey, &inner.content).unwrap(),
        )
        .unwrap()
    } else {
        UnwrappedGift::from_gift_wrap(&recipient, &wrap)
            .unwrap()
            .rumor
    };
    assert_eq!(inner_rumor.kind, Kind::Custom(7470));
    assert_eq!(inner_rumor.created_at.as_secs(), NOW);
    let tags: Vec<_> = inner_rumor
        .tags
        .iter()
        .map(|tag| tag.as_slice().to_vec())
        .collect();
    assert_eq!(
        tags,
        vec![vec!["p".to_owned(), recipient.public_key().to_hex()]]
    );
    assert_eq!(
        serde_json::from_str::<Value>(&inner_rumor.content).unwrap(),
        value
    );
    let opened = open(&recipient, &wrap).unwrap();
    assert_eq!(opened.sender, sender.public_key());
    assert_eq!(opened.message, message);
    let accepted = inbox(&recipient, &sender).accept(&wrap, NOW).unwrap();
    assert_eq!(accepted.sender, sender.public_key());
    assert_eq!(accepted.message, message);
}

#[test]
fn presence_round_trips_between_two_identities() {
    round_trip(presence());
}
#[test]
fn invite_round_trips_between_two_identities() {
    round_trip(invite());
}
#[test]
fn invite_response_round_trips_between_two_identities() {
    round_trip(response());
}
#[test]
fn session_round_trips_between_two_identities() {
    round_trip(session());
}
#[test]
fn revoke_round_trips_between_two_identities() {
    round_trip(revoke());
}

#[test]
fn address_session_round_trips_between_two_identities() {
    let mut value = session();
    value["descriptor"]["join"] = json!({"kind":"address","host":"192.168.1.23","port":25565});
    round_trip(value);
}

#[test]
fn all_presence_states_match_the_schema() {
    for state in ["online", "playing", "away", "offline"] {
        let mut value = presence();
        value["state"] = json!(state);
        assert_eq!(serde_json::to_value(model(&value)).unwrap(), value);
    }
    let mut value = presence();
    value["state"] = json!("busy");
    assert!(serde_json::from_value::<SignalMessage>(value).is_err());
}

#[test]
fn optional_fields_can_be_absent_in_schema_v1() {
    for mut value in [presence(), invite(), response(), session(), revoke()] {
        let fields = value.as_object_mut().unwrap();
        for field in ["packageTitle", "packageSha256", "note", "reason"] {
            fields.remove(field);
        }
        if fields.get("type").unwrap() == "presence" {
            fields.remove("packageId");
        }
        if let Some(descriptor) = fields.get_mut("descriptor") {
            descriptor.as_object_mut().unwrap().remove("packageSha256");
            descriptor.as_object_mut().unwrap().remove("gameVersion");
        }
        round_trip(value);
    }
}

#[test]
fn third_identity_cannot_open_a_wrap() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let third = Keys::generate();
    let wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    assert_eq!(open(&third, &wrap), Err(Rejection::TamperedWrap));
}

#[test]
fn relay_visible_wrap_hides_sender_and_plaintext_fields() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let value = invite();
    let wrap = seal(&sender, &recipient.public_key(), &model(&value)).unwrap();
    assert_eq!(wrap.kind, Kind::GiftWrap);
    assert_eq!(u16::from(wrap.kind), 1059);
    assert_ne!(wrap.pubkey, sender.public_key());
    assert_eq!(
        wrap.tags.public_keys().collect::<Vec<_>>(),
        vec![recipient.public_key()]
    );
    assert!(wrap.verify().is_ok());
    let visible = serde_json::to_string(&wrap).unwrap();
    for field in [
        "type",
        "id",
        "inviteId",
        "packageId",
        "packageVersion",
        "packageSha256",
        "note",
    ] {
        assert!(
            !visible.contains(value[field].as_str().unwrap()),
            "plaintext {field}"
        );
    }
    for field in ["sentAt", "expiresAt"] {
        assert!(
            !visible.contains(&value[field].as_u64().unwrap().to_string()),
            "plaintext {field}"
        );
    }
    assert!(!visible.contains(&sender.public_key().to_hex()));
}

#[test]
fn tampered_wrap_is_rejected_without_a_panic() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    wrap.content.push('!');
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW),
        Err(Rejection::TamperedWrap)
    );
}

#[test]
fn invalid_ciphertext_with_a_valid_outer_signature_is_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = EventBuilder::new(Kind::GiftWrap, "not encrypted content")
        .tag(Tag::public_key(recipient.public_key()))
        .finalize(&sender)
        .unwrap();
    assert_eq!(open(&recipient, &wrap), Err(Rejection::TamperedWrap));
}

#[test]
fn wrap_size_is_checked_before_signature_verification_or_decryption() {
    let signer = Keys::generate();
    let recipient = Keys::generate();
    for (size, expected) in [
        (87_472, Rejection::TamperedWrap),
        (87_473, Rejection::OversizeWrap),
    ] {
        // Invalid base64 cannot decrypt, even with a valid signature.
        let mut wrap = EventBuilder::new(Kind::GiftWrap, "!".repeat(size))
            .tag(Tag::public_key(recipient.public_key()))
            .finalize(&signer)
            .unwrap();
        assert!(wrap.verify().is_ok());
        assert_eq!(open(&recipient, &wrap), Err(expected));
        // The oversize rejection must also precede the signature check.
        wrap.created_at = Timestamp::from_secs(0);
        assert!(wrap.verify().is_err());
        assert_eq!(open(&recipient, &wrap), Err(expected));
    }
}

#[test]
fn odd_outer_tags_are_checked_before_signature_verification_or_decryption() {
    let signer = Keys::generate();
    let recipient = Keys::generate();
    let p = Tag::public_key(recipient.public_key());
    let expiry = Tag::expiration(Timestamp::from_secs(NOW + 259_200));
    for tags in [
        vec![],
        vec![expiry.clone()],
        vec![p.clone(), p.clone()],
        vec![p.clone(), expiry.clone(), expiry.clone()],
        vec![p.clone(), Tag::parse(["x", "unexpected"]).unwrap()],
        vec![Tag::parse(["p"]).unwrap()],
        vec![p.clone(), Tag::parse(["expiration"]).unwrap()],
        vec![Tag::parse(["p", &recipient.public_key().to_hex(), "extra"]).unwrap()],
        vec![p.clone(), Tag::parse(["expiration", "1", "extra"]).unwrap()],
        vec![Tag::parse(["p", &"a".repeat(65)]).unwrap()],
        vec![
            p.clone(),
            Tag::parse(["expiration", &"1".repeat(65)]).unwrap(),
        ],
        vec![p.clone(), Tag::parse([&"x".repeat(65), "value"]).unwrap()],
    ] {
        let mut wrap = EventBuilder::new(Kind::GiftWrap, "not base64")
            .tags(tags)
            .finalize(&signer)
            .unwrap();
        assert_eq!(open(&recipient, &wrap), Err(Rejection::OversizeWrap));
        wrap.created_at = Timestamp::from_secs(0);
        assert!(wrap.verify().is_err());
        assert_eq!(open(&recipient, &wrap), Err(Rejection::OversizeWrap));
    }
}

#[test]
fn legal_outer_tags_allow_optional_expiration_in_either_order() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let seal = inner_seal(
        &sender,
        &recipient,
        &serde_json::to_string(&rumor(&sender, &recipient)).unwrap(),
        Kind::Seal,
        vec![],
    );
    for tags in [
        vec![Tag::public_key(recipient.public_key())],
        vec![
            Tag::public_key(recipient.public_key()),
            Tag::expiration(Timestamp::from_secs(NOW + 259_200)),
        ],
        vec![
            Tag::expiration(Timestamp::from_secs(NOW + 259_200)),
            Tag::public_key(recipient.public_key()),
        ],
    ] {
        let ephemeral = Keys::generate();
        let content = nip44::encrypt(
            ephemeral.secret_key(),
            &recipient.public_key(),
            serde_json::to_string(&seal).unwrap(),
            nip44::Version::V2,
        )
        .unwrap();
        let wrap = EventBuilder::new(Kind::GiftWrap, content)
            .tags(tags)
            .finalize(&ephemeral)
            .unwrap();
        assert_eq!(open(&recipient, &wrap).unwrap().message, model(&invite()));
    }
}

#[test]
fn decrypted_seal_json_is_bounded_before_parsing() {
    let recipient = Keys::generate();
    for (size, expected) in [
        (27_908, Rejection::TamperedWrap),
        (27_909, Rejection::OversizeWrap),
    ] {
        let wrap = wrap_seal_json(&recipient, &"!".repeat(size));
        assert!(wrap.content.len() <= 87_472);
        assert_eq!(open(&recipient, &wrap), Err(expected));
    }
}

#[test]
fn seal_content_is_bounded_before_its_signature_check_or_decryption() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for (size, expected) in [
        (27_396, Rejection::TamperedWrap),
        (27_397, Rejection::OversizeWrap),
    ] {
        let mut seal = EventBuilder::new(Kind::Seal, "!".repeat(size))
            .finalize(&sender)
            .unwrap();
        assert!(seal.verify().is_ok());
        assert_eq!(
            open(&recipient, &wrap_seal(&recipient, &seal)),
            Err(expected)
        );
        seal.created_at = Timestamp::from_secs(0);
        assert!(seal.verify().is_err());
        assert_eq!(
            open(&recipient, &wrap_seal(&recipient, &seal)),
            Err(expected)
        );
    }
}

#[test]
fn validly_signed_wrong_kind_seal_is_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let seal = inner_seal(
        &sender,
        &recipient,
        &serde_json::to_string(&rumor(&sender, &recipient)).unwrap(),
        Kind::TextNote,
        vec![],
    );
    assert!(seal.verify().is_ok());
    assert_eq!(
        open(&recipient, &wrap_seal(&recipient, &seal)),
        Err(Rejection::TamperedWrap)
    );
}

#[test]
fn validly_signed_seal_with_tags_is_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let seal = inner_seal(
        &sender,
        &recipient,
        &serde_json::to_string(&rumor(&sender, &recipient)).unwrap(),
        Kind::Seal,
        vec![Tag::public_key(recipient.public_key())],
    );
    assert!(seal.verify().is_ok());
    assert_eq!(
        open(&recipient, &wrap_seal(&recipient, &seal)),
        Err(Rejection::TamperedWrap)
    );
}

#[test]
fn forged_rumor_author_is_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let impersonated = Keys::generate();
    let wrap = GiftWrapBuilder::new(recipient.public_key(), rumor(&impersonated, &recipient))
        .finalize(&sender)
        .unwrap();
    assert!(wrap.verify().is_ok());
    assert_eq!(open(&recipient, &wrap), Err(Rejection::TamperedWrap));
}

#[test]
fn invalid_inner_signature_with_a_valid_seal_id_is_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut seal = inner_seal(
        &sender,
        &recipient,
        &serde_json::to_string(&rumor(&sender, &recipient)).unwrap(),
        Kind::Seal,
        vec![],
    );
    let unrelated = EventBuilder::new(Kind::TextNote, "unrelated")
        .finalize(&sender)
        .unwrap();
    seal.sig = unrelated.sig;
    assert!(seal.verify_id());
    assert!(!seal.verify_signature());
    let wrap = wrap_seal(&recipient, &seal);
    assert!(wrap.verify().is_ok());
    assert_eq!(open(&recipient, &wrap), Err(Rejection::TamperedWrap));
}

#[test]
fn rumor_id_must_match_when_present_and_may_be_absent() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for id in [
        None,
        Some(rumor(&sender, &recipient).compute_id()),
        Some(EventId::from_byte_array([0; 32])),
    ] {
        let mut rumor = rumor(&sender, &recipient);
        rumor.id = id;
        let seal = inner_seal(
            &sender,
            &recipient,
            &serde_json::to_string(&rumor).unwrap(),
            Kind::Seal,
            vec![],
        );
        let result = open(&recipient, &wrap_seal(&recipient, &seal));
        if id == Some(EventId::from_byte_array([0; 32])) {
            assert_eq!(result, Err(Rejection::TamperedWrap));
        } else {
            assert_eq!(result.unwrap().message, model(&invite()));
        }
    }
}

#[test]
fn malformed_seal_and_rumor_json_share_the_authentication_rejection() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for content in [
        "".to_owned(),
        "{".to_owned(),
        "[]".to_owned(),
        "null".to_owned(),
        format!("{}0{}", "[".repeat(200), "]".repeat(200)),
    ] {
        // NIP-44 cannot encrypt empty plaintext; a space is equally invalid JSON.
        let content = if content.is_empty() { " " } else { &content };
        assert_eq!(
            open(&recipient, &wrap_seal_json(&recipient, content)),
            Err(Rejection::TamperedWrap)
        );
        let seal = inner_seal(&sender, &recipient, content, Kind::Seal, vec![]);
        assert_eq!(
            open(&recipient, &wrap_seal(&recipient, &seal)),
            Err(Rejection::TamperedWrap)
        );
    }
}

#[test]
fn unrelated_rumor_kind_is_ignored_before_parsing_content() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = raw_content(
        &sender,
        &recipient,
        "not JSON",
        NOW,
        1,
        vec![Tag::public_key(recipient.public_key())],
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW),
        Err(Rejection::NotForUs)
    );
}

#[test]
fn unrelated_outer_kind_is_ignored() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let event = EventBuilder::new(Kind::TextNote, "unrelated")
        .finalize(&sender)
        .unwrap();
    assert_eq!(open(&recipient, &event), Err(Rejection::NotForUs));
}

#[test]
fn content_over_eight_kib_is_rejected_before_json_parsing() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = raw_content(
        &sender,
        &recipient,
        &"x".repeat(8193),
        NOW,
        7470,
        vec![Tag::public_key(recipient.public_key())],
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW),
        Err(Rejection::OversizeContent)
    );
}

#[test]
fn unknown_message_version_has_a_typed_rejection() {
    let mut value = invite();
    value["v"] = json!(2);
    rejected(value, Rejection::UnknownVersion);
}

#[test]
fn unknown_message_type_has_a_typed_rejection() {
    let mut value = invite();
    value["type"] = json!("gameplay");
    rejected(value, Rejection::UnknownType);
}

#[test]
fn unknown_fields_are_rejected_for_every_message_type() {
    for mut value in [presence(), invite(), response(), session(), revoke()] {
        value["unexpected"] = json!(true);
        assert!(serde_json::from_value::<SignalMessage>(value.clone()).is_err());
        rejected(value, Rejection::UnknownField);
    }
}

#[test]
fn fields_from_another_message_type_are_rejected() {
    let mut value = response();
    value["note"] = json!("not a response field");
    rejected(value, Rejection::UnknownField);
}

#[test]
fn unknown_descriptor_fields_are_rejected() {
    let mut value = session();
    value["descriptor"]["token"] = json!("foreign service token");
    assert!(serde_json::from_value::<SignalMessage>(value.clone()).is_err());
    rejected(value, Rejection::UnknownField);
}

#[test]
fn unknown_join_fields_are_rejected_for_both_join_kinds() {
    for join in [
        json!({"kind":"game-link","value":"fixture.e4mc.link","token":"unexpected"}),
        json!({"kind":"address","host":"localhost","port":25565,"token":"unexpected"}),
    ] {
        let mut value = session();
        value["descriptor"]["join"] = join;
        assert!(serde_json::from_value::<SignalMessage>(value.clone()).is_err());
        rejected(value, Rejection::UnknownField);
    }
}

#[test]
fn send_time_must_equal_the_encrypted_rumor_timestamp() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = raw_content(
        &sender,
        &recipient,
        &invite().to_string(),
        NOW + 1,
        7470,
        vec![Tag::public_key(recipient.public_key())],
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW),
        Err(Rejection::SentAtMismatch)
    );
}

#[test]
fn expired_rumor_is_rejected_even_when_the_wrap_expiration_is_fresh() {
    let mut value = presence();
    value["sentAt"] = json!(NOW - 601);
    value["expiresAt"] = json!(NOW - 1);
    rejected(value, Rejection::Expired);
}

#[test]
fn expiration_is_exclusive_at_the_exact_expiry_second() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut value = presence();
    value["expiresAt"] = json!(NOW + 300);
    let wrap = seal(&sender, &recipient.public_key(), &model(&value)).unwrap();
    assert!(inbox(&recipient, &sender).accept(&wrap, NOW + 299).is_ok());
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW + 300),
        Err(Rejection::Expired)
    );
}

#[test]
fn each_type_rejects_a_ttl_one_second_over_its_schema_maximum() {
    for (mut value, max) in [
        (presence(), 600),
        (invite(), 86400),
        (response(), 86400),
        (session(), 43200),
        (revoke(), 86400),
    ] {
        value["expiresAt"] = json!(NOW + max + 1);
        assert_eq!(
            model(&value).validate().unwrap_err().code,
            ErrorCode::SignalInvalid
        );
        rejected(value, Rejection::TtlTooLong);
    }
}

#[test]
fn future_time_is_allowed_up_to_five_minutes_and_rejected_after() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for (skew, expected) in [(300, None), (301, Some(Rejection::FutureMessage))] {
        let mut value = presence();
        value["sentAt"] = json!(NOW + skew);
        value["expiresAt"] = json!(NOW + skew + 600);
        let result = inbox(&recipient, &sender).accept(&raw(&sender, &recipient, &value), NOW);
        match expected {
            None => assert!(result.is_ok()),
            Some(reason) => assert_eq!(result, Err(reason)),
        }
    }
}

#[test]
fn encrypted_recipient_tag_must_address_the_owner() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let third = Keys::generate();
    let wrap = raw_content(
        &sender,
        &recipient,
        &invite().to_string(),
        NOW,
        7470,
        vec![Tag::public_key(third.public_key())],
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, NOW),
        Err(Rejection::RecipientMismatch)
    );
}

#[test]
fn missing_and_ambiguous_recipient_tags_are_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let third = Keys::generate();
    for tags in [
        vec![],
        vec![
            Tag::public_key(recipient.public_key()),
            Tag::public_key(third.public_key()),
        ],
        vec![
            Tag::public_key(recipient.public_key()),
            Tag::public_key(recipient.public_key()),
        ],
    ] {
        let wrap = raw_content(&sender, &recipient, &invite().to_string(), NOW, 7470, tags);
        assert_eq!(open(&recipient, &wrap), Err(Rejection::RecipientMismatch));
    }
}

#[test]
fn sender_must_be_on_the_current_follow_allowlist() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    let mut inbox = Inbox::new(recipient.clone(), HashSet::new());
    assert_eq!(inbox.owner(), recipient.public_key());
    assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::SenderNotAllowed));
    inbox.set_allowlist(HashSet::from([sender.public_key()]));
    assert!(inbox.accept(&wrap, NOW).is_ok());
    inbox.set_allowlist(HashSet::new());
    assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::SenderNotAllowed));
}

#[test]
fn the_same_wrap_is_accepted_only_once() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    let mut inbox = inbox(&recipient, &sender);
    assert!(inbox.accept(&wrap, NOW).is_ok());
    assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::Duplicate));
    assert_eq!(inbox.replay_len(), 1);
}

#[test]
fn the_same_message_id_in_a_new_wrap_is_accepted_only_once() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let message = model(&invite());
    let first = seal(&sender, &recipient.public_key(), &message).unwrap();
    let second = seal(&sender, &recipient.public_key(), &message).unwrap();
    assert_ne!(first.id, second.id);
    let mut inbox = inbox(&recipient, &sender);
    assert!(inbox.accept(&first, NOW).is_ok());
    assert_eq!(inbox.accept(&second, NOW), Err(Rejection::Duplicate));
}

#[test]
fn tampering_with_an_already_seen_wrap_is_still_authenticated() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    let mut inbox = inbox(&recipient, &sender);
    assert!(inbox.accept(&wrap, NOW).is_ok());
    wrap.content.push('!');
    assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::TamperedWrap));
}

#[test]
fn replay_history_refuses_new_messages_at_capacity_without_forgetting_live_entries() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut inbox = inbox(&recipient, &sender);
    let mut first = None;
    for i in 0..REPLAY_CAPACITY {
        let mut value = invite();
        value["id"] = json!(format!("{i:032x}"));
        let wrap = seal(&sender, &recipient.public_key(), &model(&value)).unwrap();
        assert!(inbox.accept(&wrap, NOW).is_ok());
        assert!(inbox.replay_len() <= REPLAY_CAPACITY);
        if i == 0 {
            first = Some(wrap.clone());
        }
    }
    assert_eq!(inbox.replay_len(), REPLAY_CAPACITY);
    let before = inbox.replay_entries();
    let mut extra = invite();
    extra["id"] = json!("f".repeat(32));
    let extra_wrap = seal(&sender, &recipient.public_key(), &model(&extra)).unwrap();
    assert_eq!(
        inbox.accept(&extra_wrap, NOW),
        Err(Rejection::ReplayCapacity)
    );
    assert_eq!(inbox.replay_entries(), before);
    assert_eq!(
        inbox.accept(&first.unwrap(), NOW),
        Err(Rejection::Duplicate)
    );
    assert_eq!(inbox.replay_len(), REPLAY_CAPACITY);
}

#[test]
fn two_senders_may_each_use_the_same_message_id() {
    let sender = Keys::generate();
    let other = Keys::generate();
    let recipient = Keys::generate();
    let mut inbox = Inbox::new(
        recipient.clone(),
        HashSet::from([sender.public_key(), other.public_key()]),
    );
    let message = model(&invite());
    for sender in [&sender, &other] {
        let wrap = seal(sender, &recipient.public_key(), &message).unwrap();
        assert_eq!(
            inbox.accept(&wrap, NOW).unwrap().sender,
            sender.public_key()
        );
        assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::Duplicate));
        let rewrapped = seal(sender, &recipient.public_key(), &message).unwrap();
        assert_eq!(inbox.accept(&rewrapped, NOW), Err(Rejection::Duplicate));
    }
    assert_eq!(inbox.replay_len(), 2);
}

#[test]
fn replay_entry_is_forgotten_only_at_its_message_expiry() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut inbox = inbox(&recipient, &sender);
    let wrap = seal(&sender, &recipient.public_key(), &model(&presence())).unwrap();
    assert!(inbox.accept(&wrap, NOW).is_ok());
    assert_eq!(
        inbox.replay_entries(),
        vec![ReplayEntry {
            sender: sender.public_key(),
            message_id: MESSAGE_ID.into(),
            wrap_id: wrap.id,
            expires_at: NOW + 600,
        }]
    );
    assert_eq!(inbox.accept(&wrap, NOW + 300), Err(Rejection::Duplicate));
    assert_eq!(inbox.replay_len(), 1);
    // Live presence is refused after the 300-second skew limit, but its replay
    // entry is retained until the schema's 600-second expiry.
    assert_eq!(inbox.accept(&wrap, NOW + 599), Err(Rejection::Expired));
    assert_eq!(inbox.replay_len(), 1);
    assert_eq!(inbox.accept(&wrap, NOW + 600), Err(Rejection::Expired));
    assert_eq!(inbox.replay_len(), 0);
    let mut fresh = presence();
    fresh["sentAt"] = json!(NOW + 600);
    fresh["expiresAt"] = json!(NOW + 1200);
    let fresh_wrap = seal(&sender, &recipient.public_key(), &model(&fresh)).unwrap();
    assert!(inbox.accept(&fresh_wrap, NOW + 600).is_ok());
}

#[test]
fn expiry_pruning_is_not_fifo_and_runs_even_for_rejected_input() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut inbox = inbox(&recipient, &sender);
    let long = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    let mut short = presence();
    short["id"] = json!("a".repeat(32));
    let short = seal(&sender, &recipient.public_key(), &model(&short)).unwrap();
    assert!(inbox.accept(&long, NOW).is_ok());
    assert!(inbox.accept(&short, NOW).is_ok());
    let unrelated = EventBuilder::new(Kind::TextNote, "unrelated")
        .finalize(&sender)
        .unwrap();
    assert_eq!(
        inbox.accept(&unrelated, NOW + 600),
        Err(Rejection::NotForUs)
    );
    assert_eq!(inbox.replay_len(), 1);
    assert_eq!(inbox.replay_entries().first().unwrap().wrap_id, long.id);
    assert_eq!(inbox.accept(&long, NOW + 600), Err(Rejection::Duplicate));
}

#[test]
fn saved_replay_entries_restore_both_replay_keys() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut original = inbox(&recipient, &sender);
    let message = model(&invite());
    let first = seal(&sender, &recipient.public_key(), &message).unwrap();
    assert!(original.accept(&first, NOW).is_ok());
    let saved = original.replay_entries();
    let mut restored = Inbox::with_replay_entries(
        recipient.clone(),
        HashSet::from([sender.public_key()]),
        saved.clone(),
    )
    .unwrap();
    assert_eq!(restored.replay_entries(), saved);
    assert_eq!(restored.accept(&first, NOW), Err(Rejection::Duplicate));
    let second = seal(&sender, &recipient.public_key(), &message).unwrap();
    assert_eq!(restored.accept(&second, NOW), Err(Rejection::Duplicate));
    // Isolate the wrap-id key: even a saved entry with another message id
    // must refuse this same authenticated wrap.
    let mut wrap_only = saved;
    wrap_only.first_mut().unwrap().message_id = "a".repeat(32);
    let mut restored = Inbox::with_replay_entries(
        recipient.clone(),
        HashSet::from([sender.public_key()]),
        wrap_only,
    )
    .unwrap();
    assert_eq!(restored.accept(&first, NOW), Err(Rejection::Duplicate));
    assert!(restored.accept(&second, NOW).is_ok());
}

#[test]
fn restored_entries_prune_by_expiry_and_free_capacity() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let entries: Vec<_> = (0..REPLAY_CAPACITY)
        .map(|i| ReplayEntry {
            sender: sender.public_key(),
            message_id: format!("{i:032x}"),
            wrap_id: EventId::from_hex(&format!("{i:064x}")).unwrap(),
            expires_at: if i == 1 { NOW + 600 } else { NOW + 86400 },
        })
        .collect();
    let mut inbox = Inbox::with_replay_entries(
        recipient.clone(),
        HashSet::from([sender.public_key()]),
        entries,
    )
    .unwrap();
    let wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    assert_eq!(
        inbox.accept(&wrap, NOW + 599),
        Err(Rejection::ReplayCapacity)
    );
    assert!(inbox.accept(&wrap, NOW + 600).is_ok());
    assert_eq!(inbox.replay_len(), REPLAY_CAPACITY);
    assert!(
        inbox
            .replay_entries()
            .iter()
            .any(|entry| entry.message_id == format!("{:032x}", 0))
    );
    assert!(
        !inbox
            .replay_entries()
            .iter()
            .any(|entry| entry.message_id == format!("{:032x}", 1))
    );
}

#[test]
fn restoring_oversized_or_ambiguous_replay_state_fails_without_eviction() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let entry = ReplayEntry {
        sender: sender.public_key(),
        message_id: MESSAGE_ID.into(),
        wrap_id: EventId::from_byte_array([0; 32]),
        expires_at: NOW + 86400,
    };
    let too_many = vec![entry.clone(); REPLAY_CAPACITY + 1];
    assert!(matches!(
        Inbox::with_replay_entries(recipient.clone(), HashSet::new(), too_many),
        Err(Rejection::ReplayCapacity)
    ));
    assert!(matches!(
        Inbox::with_replay_entries(
            recipient.clone(),
            HashSet::new(),
            vec![entry.clone(), entry.clone()]
        ),
        Err(Rejection::Duplicate)
    ));
    let mut same_wrap = entry.clone();
    same_wrap.message_id = "a".repeat(32);
    assert!(matches!(
        Inbox::with_replay_entries(
            recipient.clone(),
            HashSet::new(),
            vec![entry.clone(), same_wrap]
        ),
        Err(Rejection::Duplicate)
    ));
    let mut same_message = entry.clone();
    same_message.wrap_id = EventId::from_byte_array([1; 32]);
    assert!(matches!(
        Inbox::with_replay_entries(recipient, HashSet::new(), vec![entry, same_message]),
        Err(Rejection::Duplicate)
    ));
}

#[test]
fn rejected_messages_do_not_consume_replay_history() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut inbox = Inbox::new(recipient.clone(), HashSet::new());
    let wrap = seal(&sender, &recipient.public_key(), &model(&invite())).unwrap();
    assert_eq!(inbox.accept(&wrap, NOW), Err(Rejection::SenderNotAllowed));
    assert_eq!(inbox.replay_len(), 0);
    inbox.set_allowlist(HashSet::from([sender.public_key()]));
    assert!(inbox.accept(&wrap, NOW).is_ok());
}

#[test]
fn wrap_expiration_matches_stored_and_live_presence_lifetimes() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for value in [presence(), invite(), response(), session(), revoke()] {
        let wrap = seal(&sender, &recipient.public_key(), &model(&value)).unwrap();
        if value["type"] == "presence" {
            assert_eq!(wrap.created_at.as_secs(), NOW);
            assert_eq!(wrap.tags.expiration().unwrap().as_secs(), NOW + 600);
        } else {
            assert_eq!(
                wrap.tags.expiration().unwrap().as_secs(),
                wrap.created_at.as_secs() + 259_200
            );
        }
    }
}

#[test]
fn constants_match_the_schema_and_freshness_decision() {
    assert_eq!(NOSBLOX_SIGNAL_KIND, 7470);
    assert_eq!(MAX_SIGNAL_CONTENT_BYTES, 8192);
    assert_eq!(MAX_FUTURE_SKEW_SECS, 300);
    assert_eq!(WRAP_TIMESTAMP_TWEAK_SECS, 172800);
    assert_eq!(WRAP_EXPIRATION_SECS, 259_200);
    assert_eq!(MAX_WRAP_CONTENT_CHARS, 87_472);
    assert_eq!(MAX_SEAL_JSON_BYTES, 27_908);
    assert_eq!(MAX_PRESENCE_TTL_SECS, 600);
    assert_eq!(MAX_INVITE_TTL_SECS, 86400);
    assert_eq!(MAX_INVITE_RESPONSE_TTL_SECS, 86400);
    assert_eq!(MAX_SESSION_TTL_SECS, 43200);
    assert_eq!(MAX_REVOKE_TTL_SECS, 86400);
}

#[test]
fn outgoing_ids_are_exactly_32_lowercase_hex_characters() {
    for field in ["id", "inviteId"] {
        for bad in [
            "a".repeat(31),
            "a".repeat(33),
            "A".repeat(32),
            "g".repeat(32),
            "é".repeat(16),
        ] {
            let mut value = invite();
            value[field] = json!(bad);
            let error = model(&value).validate().unwrap_err();
            assert_eq!(error.code, ErrorCode::SignalInvalid);
            assert!(error.to_string().contains("32 lowercase hexadecimal"));
        }
    }
    let mut value = session();
    value["descriptor"]["sessionId"] = json!("A".repeat(32));
    assert!(
        model(&value)
            .validate()
            .unwrap_err()
            .to_string()
            .contains("32 lowercase hexadecimal")
    );
}

#[test]
fn package_hashes_are_exactly_64_lowercase_hex_characters() {
    for mut value in [invite(), session()] {
        let hash = if value["type"] == "session" {
            &mut value["descriptor"]["packageSha256"]
        } else {
            &mut value["packageSha256"]
        };
        *hash = json!("a".repeat(64));
        assert!(model(&value).validate().is_ok());
        for bad in [
            "a".repeat(63),
            "a".repeat(65),
            "g".repeat(64),
            "A".repeat(64),
        ] {
            let mut invalid = value.clone();
            if invalid["type"] == "session" {
                invalid["descriptor"]["packageSha256"] = json!(bad);
            } else {
                invalid["packageSha256"] = json!(bad);
            }
            let error = model(&invalid).validate().unwrap_err();
            assert!(error.to_string().contains("64 lowercase hexadecimal"));
            rejected(invalid, Rejection::InvalidMessage);
        }
    }
}

#[test]
fn text_limits_count_unicode_characters_rather_than_bytes() {
    for (mut value, field, max) in [
        (presence(), "packageId", 64),
        (presence(), "packageTitle", 64),
        (invite(), "note", 140),
        (revoke(), "reason", 140),
    ] {
        value[field] = json!("é".repeat(max));
        assert!(model(&value).validate().is_ok());
        value[field] = json!("é".repeat(max + 1));
        assert!(model(&value).validate().is_err());
    }
    let mut value = session();
    value["descriptor"]["join"]["value"] = json!("é".repeat(512));
    assert!(model(&value).validate().is_ok());
    value["descriptor"]["join"]["value"] = json!("é".repeat(513));
    assert!(model(&value).validate().is_err());
}

#[test]
fn controls_are_rejected_in_every_free_text_field() {
    for control in ["\n", "\r", "\t", "\u{0}", "\u{7f}", "\u{85}"] {
        for (fixture, fields) in [
            (presence(), vec!["packageId", "packageTitle"]),
            (invite(), vec!["packageId", "packageVersion", "note"]),
            (revoke(), vec!["reason"]),
        ] {
            for field in fields {
                let mut value = fixture.clone();
                value[field] = json!(format!("before{control}after"));
                assert!(model(&value).validate().is_err(), "control in {field}");
            }
        }
        for field in ["packageId", "packageVersion", "gameVersion"] {
            let mut value = session();
            value["descriptor"][field] = json!(format!("before{control}after"));
            assert!(model(&value).validate().is_err());
        }
        let mut value = session();
        value["descriptor"]["join"]["value"] = json!(format!("before{control}after"));
        assert!(model(&value).validate().is_err());
        assert!(
            Join::Address {
                host: format!("host{control}.test"),
                port: 25565
            }
            .validate()
            .is_err()
        );
    }
}

#[test]
fn address_ports_and_hosts_obey_schema_bounds() {
    for port in [1, 65535] {
        assert!(
            Join::Address {
                host: "localhost".into(),
                port
            }
            .validate()
            .is_ok()
        );
    }
    assert!(
        Join::Address {
            host: "localhost".into(),
            port: 0
        }
        .validate()
        .is_err()
    );
    assert!(
        serde_json::from_value::<Join>(json!({"kind":"address","host":"localhost","port":65536}))
            .is_err()
    );
    for host in [
        "127.0.0.1",
        "::1",
        "2001:db8::1",
        "game.example.test",
        "game.example.test.",
    ] {
        assert!(
            Join::Address {
                host: host.into(),
                port: 25565
            }
            .validate()
            .is_ok()
        );
    }
    let max_host = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(max_host.len(), 253);
    assert!(
        Join::Address {
            host: max_host.clone(),
            port: 25565
        }
        .validate()
        .is_ok()
    );
    for host in [
        "",
        " ",
        "https://game.test",
        "a..test",
        "-host.test",
        "host-.test",
        "[::1]",
        &"a".repeat(64),
        &format!("{max_host}e"),
    ] {
        assert!(
            Join::Address {
                host: host.into(),
                port: 25565
            }
            .validate()
            .is_err(),
            "host shape"
        );
    }
}

#[test]
fn expiration_must_be_strictly_after_send_time_without_overflow() {
    for expires in [0, NOW - 1, NOW] {
        let mut value = invite();
        value["expiresAt"] = json!(expires);
        assert!(model(&value).validate().is_err());
        rejected(value, Rejection::InvalidMessage);
    }
    let mut value = presence();
    value["sentAt"] = json!(u64::MAX - 1);
    value["expiresAt"] = json!(u64::MAX);
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let wrap = seal(&sender, &recipient.public_key(), &model(&value)).unwrap();
    assert!(
        inbox(&recipient, &sender)
            .accept(&wrap, u64::MAX - 300)
            .is_ok()
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, 0),
        Err(Rejection::FutureMessage)
    );
    assert_eq!(
        inbox(&recipient, &sender).accept(&wrap, u64::MAX),
        Err(Rejection::Expired)
    );
}

#[test]
fn outgoing_content_size_is_measured_in_serialized_utf8_bytes() {
    let mut value = invite();
    value["packageId"] = json!("");
    let base = value.to_string().len();
    value["packageId"] = json!("a".repeat(8192 - base));
    assert_eq!(value.to_string().len(), 8192);
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let message = model(&value);
    assert!(message.validate().is_ok());
    assert!(seal(&sender, &recipient.public_key(), &message).is_ok());
    value["packageId"] = json!("a".repeat(8193 - base));
    let error = seal(&sender, &recipient.public_key(), &model(&value)).unwrap_err();
    assert_eq!(error.code, ErrorCode::SignalInvalid);
    assert_eq!(error.code.as_str(), "SIGNAL_INVALID");
    assert!(error.to_string().starts_with("SIGNAL_INVALID: "));
}

#[test]
fn maximal_legal_escaped_eight_kib_messages_seal_and_open() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for mut value in [invite(), session()] {
        // Exercise u64 metadata widths and each bounded text field's maximum.
        value["sentAt"] = json!(u64::MAX - 86400);
        value["expiresAt"] = json!(
            u64::MAX - 86400
                + if value["type"] == "invite" {
                    86400
                } else {
                    43200
                }
        );
        let package = if value["type"] == "invite" {
            value["note"] = json!("\"".repeat(140));
            &mut value
        } else {
            value["descriptor"]["join"] = json!({"kind":"game-link", "value":"\"".repeat(512)});
            value["descriptor"]["gameVersion"] = json!("\\".repeat(140));
            &mut value["descriptor"]
        };
        package["packageVersion"] = json!("\\".repeat(140));
        package["packageId"] = json!("");
        let remaining = 8192 - value.to_string().len();
        // Quotes cost two serialized bytes and escape again in rumor JSON.
        // An ASCII byte fills an odd remainder; no schema limit is exceeded.
        let padding = format!(
            "{}{}",
            "\"".repeat(remaining / 2),
            if remaining % 2 == 1 { "a" } else { "" }
        );
        if value["type"] == "invite" {
            value["packageId"] = json!(padding);
        } else {
            value["descriptor"]["packageId"] = json!(padding);
        }
        assert_eq!(value.to_string().len(), 8192);
        let message = model(&value);
        assert!(message.validate().is_ok());
        assert_eq!(serde_json::to_string(&message).unwrap().len(), 8192);
        let wrap = seal(&sender, &recipient.public_key(), &message).unwrap();
        assert!(wrap.content.len() <= 87_472);
        let opened = open(&recipient, &wrap).unwrap();
        assert_eq!(opened.sender, sender.public_key());
        assert_eq!(opened.message, message);
        assert_eq!(
            inbox(&recipient, &sender)
                .accept(&wrap, u64::MAX - 86400)
                .unwrap()
                .message,
            message
        );
    }
}

#[test]
fn outgoing_unknown_version_is_refused_before_encryption() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let mut message = model(&invite());
    if let SignalMessage::Invite { v, .. } = &mut message {
        *v = 2;
    }
    assert_eq!(
        seal(&sender, &recipient.public_key(), &message)
            .unwrap_err()
            .code,
        ErrorCode::SignalInvalid
    );
    let mut value = invite();
    value["v"] = json!(2);
    assert!(serde_json::from_value::<SignalMessage>(value).is_err());
}

#[test]
fn malformed_and_deeply_nested_json_are_rejected_without_panics() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    for content in [
        "".to_owned(),
        "{".to_owned(),
        "[]".to_owned(),
        "null".to_owned(),
        format!("{}0{}", "[".repeat(200), "]".repeat(200)),
    ] {
        let wrap = raw_content(
            &sender,
            &recipient,
            &content,
            NOW,
            7470,
            vec![Tag::public_key(recipient.public_key())],
        );
        assert_eq!(
            inbox(&recipient, &sender).accept(&wrap, NOW),
            Err(Rejection::InvalidMessage)
        );
    }
}

#[test]
fn duplicate_known_fields_are_rejected() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let original = invite().to_string();
    let content = format!("{{\"sentAt\":{NOW},{}", &original[1..]);
    let wrap = raw_content(
        &sender,
        &recipient,
        &content,
        NOW,
        7470,
        vec![Tag::public_key(recipient.public_key())],
    );
    assert_eq!(open(&recipient, &wrap), Err(Rejection::InvalidMessage));
}

#[test]
fn incoming_schema_violations_have_a_typed_rejection() {
    for (field, value) in [
        ("id", json!("invalid")),
        ("inviteId", json!("A".repeat(32))),
        ("packageSha256", json!("bad")),
        ("packageSha256", json!("A".repeat(64))),
        ("note", json!("line\nbreak")),
        ("note", json!("a".repeat(141))),
        ("sentAt", json!(-1)),
        ("accept", json!("yes")),
    ] {
        let mut message = if field == "accept" {
            response()
        } else {
            invite()
        };
        message[field] = value;
        rejected(message, Rejection::InvalidMessage);
    }
}

#[tokio::test]
async fn local_relay_publishes_fetches_by_recipient_and_accepts_a_wrap() {
    // The SDK's automatic port picker retries forever if sandbox policy denies
    // all binds. Fail promptly in that environment rather than hang the suite.
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("The LocalRelay fixture requires permission to bind a loopback listener.");
    drop(probe);
    tokio::time::timeout(Duration::from_secs(15), local_relay_round_trip())
        .await
        .expect("The LocalRelay signaling round trip must finish within 15 seconds.");
}

async fn local_relay_round_trip() {
    let relay = LocalRelay::new();
    relay.run().await.unwrap();
    let client = Client::default();
    client
        .add_relay(relay.url().await)
        .and_connect()
        .await
        .unwrap();
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let mut value = invite();
    value["sentAt"] = json!(now);
    value["expiresAt"] = json!(now + 86400);
    let message = model(&value);
    let wrap = seal(&sender, &recipient.public_key(), &message).unwrap();
    client.send_event(&wrap).await.unwrap();
    let got = client
        .fetch_events(
            Filter::new()
                .kind(Kind::GiftWrap)
                .pubkey(recipient.public_key()),
        )
        .timeout(Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    let fetched = got.iter().next().unwrap();
    assert_eq!(fetched.id, wrap.id);
    let accepted = inbox(&recipient, &sender).accept(fetched, now).unwrap();
    assert_eq!(accepted.sender, sender.public_key());
    assert_eq!(accepted.message, message);
    client.shutdown().await;
}
