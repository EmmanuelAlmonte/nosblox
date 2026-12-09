use super::message::invalid;
use super::{
    MAX_SIGNAL_CONTENT_BYTES, NOSBLOX_PRESENCE_KIND, NOSBLOX_SIGNAL_KIND, Rejection, SignalMessage,
    WRAP_EXPIRATION_SECS,
};
use crate::Result;
use nostr::event::{
    Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag, UnsignedEvent,
};
use nostr::key::{Keys, PublicKey};
use nostr::nips::{
    nip44,
    nip59::{GiftWrapBuilder, GiftWrapSealBuilder},
};
use nostr::types::Timestamp;
use serde_json::Value;
use std::time::Duration;

/// Standard NIP-44 v2 maximum encoded payload; do not admit the crate's extended
/// payloads (which permit plaintext up to u32::MAX).
pub const MAX_WRAP_CONTENT_CHARS: usize = 87_472;

// A legal 8192-byte JSON message expands by at most 2x when encoded as the
// rumor's content string (quotes/backslashes and JSON whitespace). Rumor
// metadata with an id, u64 timestamp, kind 7470 and one p tag is <= 290 bytes;
// reserve 512: 2 * 8192 + 512 = 16896. NIP-44 pads that to 20480 bytes
// (next power 32768, chunk 4096). Its 1-byte version, 32-byte nonce, 2-byte
// length and 32-byte MAC add 67: base64 = 4 * ceil(20547 / 3) = 27396.
const MAX_SEAL_CONTENT_CHARS: usize = 27_396;
/// The seal's base64 content needs no JSON escaping. Its id/pubkey/signature,
/// u64 timestamp, kind 13 and empty tags take <= 353 bytes; reserve 512.
/// Thus every legal message fits in 27396 + 512 = 27908 seal JSON bytes.
pub const MAX_SEAL_JSON_BYTES: usize = MAX_SEAL_CONTENT_CHARS + 512;

/// Authenticated, addressed and schema-checked, but not yet checked against the
/// caller's follow list, clock or replay history. Use `Inbox` for acceptance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub sender: PublicKey,
    pub message: SignalMessage,
}

/// Encrypt a schema-v1 message for exactly one recipient. Never publishes it.
pub fn seal(sender: &Keys, recipient: &PublicKey, message: &SignalMessage) -> Result<Event> {
    message.validate()?;
    let content = serde_json::to_string(message)
        .map_err(|_| invalid("The signaling message could not be encoded."))?;
    if content.len() > MAX_SIGNAL_CONTENT_BYTES {
        return Err(invalid("The signaling content exceeds 8 KiB."));
    }
    let rumor = EventBuilder::new(Kind::Custom(NOSBLOX_SIGNAL_KIND), content)
        .custom_created_at(Timestamp::from_secs(message.sent_at()))
        .tag(Tag::public_key(*recipient))
        .finalize_unsigned(sender.public_key());
    if matches!(message, SignalMessage::Presence { .. }) {
        let seal = GiftWrapSealBuilder::new(rumor, *recipient)
            .finalize(sender)
            .map_err(|_| invalid("The signaling message could not be encrypted."))?;
        let ephemeral = Keys::generate();
        let content = nip44::encrypt(
            ephemeral.secret_key(),
            recipient,
            seal.as_json(),
            nip44::Version::V2,
        )
        .map_err(|_| invalid("The signaling message could not be encrypted."))?;
        return EventBuilder::new(Kind::Custom(NOSBLOX_PRESENCE_KIND), content)
            .custom_created_at(Timestamp::from_secs(message.sent_at()))
            .tag(Tag::public_key(*recipient))
            .tag(Tag::expiration(Timestamp::from_secs(message.expires_at())))
            .finalize(&ephemeral)
            .map_err(|_| invalid("The signaling message could not be encrypted."));
    }
    seal_stored(sender, recipient, rumor)
}

pub(super) fn seal_stored(
    sender: &Keys,
    recipient: &PublicKey,
    rumor: UnsignedEvent,
) -> Result<Event> {
    GiftWrapBuilder::new(*recipient, rumor)
        .expiration(Duration::from_secs(WRAP_EXPIRATION_SECS))
        .finalize(sender)
        .map_err(|_| invalid("The signaling message could not be encrypted."))
}

/// Unwrap and check the typed protocol. Wrong kinds are ignored (`NotForUs`).
/// No library error or untrusted content is included in rejection messages.
pub fn open(recipient: &Keys, wrap: &Event) -> std::result::Result<Opened, Rejection> {
    let (rumor, presence_wrap) = open_rumor(recipient, wrap, Kind::Custom(NOSBLOX_SIGNAL_KIND))?;
    let message = parse_message(&rumor.content)?;
    if message.sent_at() != rumor.created_at.as_secs() {
        return Err(Rejection::SentAtMismatch);
    }
    let ttl = message
        .expires_at()
        .checked_sub(message.sent_at())
        .filter(|ttl| *ttl > 0)
        .ok_or(Rejection::InvalidMessage)?;
    if ttl > message.max_ttl_secs() {
        return Err(Rejection::TtlTooLong);
    }
    message.validate().map_err(|_| Rejection::InvalidMessage)?;
    if presence_wrap != matches!(message, SignalMessage::Presence { .. }) {
        return Err(Rejection::NotForUs);
    }
    if presence_wrap
        && (wrap.created_at.as_secs() != message.sent_at()
            || wrap.tags.expiration().map(|t| t.as_secs()) != Some(message.expires_at()))
    {
        return Err(Rejection::InvalidMessage);
    }
    Ok(Opened {
        sender: rumor.pubkey,
        message,
    })
}

pub(super) fn open_rumor(
    recipient: &Keys,
    wrap: &Event,
    expected_kind: Kind,
) -> std::result::Result<(UnsignedEvent, bool), Rejection> {
    let presence_wrap = wrap.kind == Kind::Custom(NOSBLOX_PRESENCE_KIND);
    if wrap.kind != Kind::GiftWrap && !presence_wrap {
        return Err(Rejection::NotForUs);
    }
    // Bound all attacker-controlled outer fields before hashing, signature
    // verification, base64 decoding or decryption. Tags are checked without
    // computing any standardized-tag cache or iterating an unbounded string.
    if wrap.content.len() > MAX_WRAP_CONTENT_CHARS || !bounded_outer_tags(wrap) {
        return Err(Rejection::OversizeWrap);
    }
    wrap.verify().map_err(|_| Rejection::TamperedWrap)?;
    let seal_json = nip44::decrypt(recipient.secret_key(), &wrap.pubkey, &wrap.content)
        .map_err(|_| Rejection::TamperedWrap)?;
    if seal_json.len() > MAX_SEAL_JSON_BYTES {
        return Err(Rejection::OversizeWrap);
    }
    let seal: Event = serde_json::from_str(&seal_json).map_err(|_| Rejection::TamperedWrap)?;
    if seal.content.len() > MAX_SEAL_CONTENT_CHARS {
        return Err(Rejection::OversizeWrap);
    }
    seal.verify().map_err(|_| Rejection::TamperedWrap)?;
    if seal.kind != Kind::Seal || !seal.tags.is_empty() {
        return Err(Rejection::TamperedWrap);
    }
    let rumor_json = nip44::decrypt(recipient.secret_key(), &seal.pubkey, &seal.content)
        .map_err(|_| Rejection::TamperedWrap)?;
    let rumor: UnsignedEvent =
        serde_json::from_str(&rumor_json).map_err(|_| Rejection::TamperedWrap)?;
    if rumor.pubkey != seal.pubkey {
        return Err(Rejection::TamperedWrap);
    }
    rumor.verify_id().map_err(|_| Rejection::TamperedWrap)?;
    if rumor.kind != expected_kind {
        return Err(Rejection::NotForUs);
    }
    // Match the protocol's single, unambiguous recipient tag. Do not trust the
    // relay-visible tag to authorize the encrypted message's recipient.
    let expected = Tag::public_key(recipient.public_key());
    if rumor.tags.len() != 1 || rumor.tags.iter().next() != Some(&expected) {
        return Err(Rejection::RecipientMismatch);
    }
    if presence_wrap && !wrap.tags.iter().any(|tag| tag == &expected) {
        return Err(Rejection::RecipientMismatch);
    }
    if rumor.content.len() > MAX_SIGNAL_CONTENT_BYTES {
        return Err(Rejection::OversizeContent);
    }
    Ok((rumor, presence_wrap))
}

fn bounded_outer_tags(wrap: &Event) -> bool {
    if !(1..=2).contains(&wrap.tags.len()) {
        return false;
    }
    let mut recipient = false;
    let mut expiration = false;
    for tag in wrap.tags.iter() {
        let [name, value] = tag.as_slice() else {
            return false;
        };
        if name.chars().take(65).count() > 64 || value.chars().take(65).count() > 64 {
            return false;
        }
        match name.as_str() {
            "p" if !recipient => recipient = true,
            "expiration" if !expiration => expiration = true,
            _ => return false,
        }
    }
    recipient
}

fn parse_message(content: &str) -> std::result::Result<SignalMessage, Rejection> {
    let value: Value = serde_json::from_str(content).map_err(|_| Rejection::InvalidMessage)?;
    let fields = value.as_object().ok_or(Rejection::InvalidMessage)?;
    let version = fields.get("v").ok_or(Rejection::InvalidMessage)?;
    if version.as_u64() != Some(1) {
        return Err(Rejection::UnknownVersion);
    }
    let kind = fields.get("type").ok_or(Rejection::InvalidMessage)?;
    let extra: &[&str] = match kind.as_str() {
        Some("presence") => &["state", "packageId", "packageTitle"],
        Some("invite") => &[
            "inviteId",
            "packageId",
            "packageVersion",
            "packageSha256",
            "note",
        ],
        Some("invite-response") => &["inviteId", "accept"],
        Some("session") => &["inviteId", "descriptor"],
        Some("revoke") => &["inviteId", "reason"],
        _ => return Err(Rejection::UnknownType),
    };
    if fields.keys().any(|key| {
        !["v", "type", "id", "sentAt", "expiresAt"].contains(&key.as_str())
            && !extra.contains(&key.as_str())
    }) {
        return Err(Rejection::UnknownField);
    }
    if kind.as_str() == Some("session") {
        let descriptor = fields
            .get("descriptor")
            .and_then(Value::as_object)
            .ok_or(Rejection::InvalidMessage)?;
        if descriptor.keys().any(|key| {
            ![
                "sessionId",
                "packageId",
                "packageVersion",
                "packageSha256",
                "gameVersion",
                "join",
            ]
            .contains(&key.as_str())
        }) {
            return Err(Rejection::UnknownField);
        }
        let join = descriptor
            .get("join")
            .and_then(Value::as_object)
            .ok_or(Rejection::InvalidMessage)?;
        let allowed: &[&str] = match join.get("kind").and_then(Value::as_str) {
            Some("game-link") => &["kind", "value"],
            Some("address") => &["kind", "host", "port"],
            Some("port-lobby") => &[
                "kind", "host", "port", "code", "protocol", "rev", "prepared",
            ],
            _ => return Err(Rejection::InvalidMessage),
        };
        if join.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err(Rejection::UnknownField);
        }
    }
    // Parse the original bytes again rather than the Value: serde's typed
    // deserializer also rejects duplicate known fields and invalid field types.
    serde_json::from_str(content).map_err(|_| Rejection::InvalidMessage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{Inbox, PresenceState};
    use std::collections::HashSet;

    fn presence(time: u64) -> SignalMessage {
        SignalMessage::Presence {
            v: 1,
            id: "11111111111111111111111111111111".into(),
            sent_at: time,
            expires_at: time + 600,
            state: PresenceState::Online,
            package_id: None,
            package_title: None,
        }
    }

    #[test]
    fn presence_outer_kind_recipient_time_and_expiration_are_required() {
        let sender = Keys::generate();
        let owner = Keys::generate();
        let time = 200_000;
        let wrap = seal(&sender, &owner.public_key(), &presence(time)).unwrap();
        let seal_json = nip44::decrypt(owner.secret_key(), &wrap.pubkey, &wrap.content).unwrap();
        for (kind, recipient, timestamp, expiration, expected) in [
            (
                Kind::GiftWrap,
                owner.public_key(),
                time,
                Some(time + 600),
                Rejection::NotForUs,
            ),
            (
                Kind::Custom(21059),
                sender.public_key(),
                time,
                Some(time + 600),
                Rejection::RecipientMismatch,
            ),
            (
                Kind::Custom(21059),
                owner.public_key(),
                time - 1,
                Some(time + 600),
                Rejection::InvalidMessage,
            ),
            (
                Kind::Custom(21059),
                owner.public_key(),
                time,
                None,
                Rejection::InvalidMessage,
            ),
            (
                Kind::Custom(21059),
                owner.public_key(),
                time,
                Some(time + 601),
                Rejection::InvalidMessage,
            ),
        ] {
            let ephemeral = Keys::generate();
            let content = nip44::encrypt(
                ephemeral.secret_key(),
                &owner.public_key(),
                &seal_json,
                nip44::Version::V2,
            )
            .unwrap();
            let mut builder = EventBuilder::new(kind, content)
                .tag(Tag::public_key(recipient))
                .custom_created_at(Timestamp::from_secs(timestamp));
            if let Some(expiration) = expiration {
                builder = builder.tag(Tag::expiration(Timestamp::from_secs(expiration)));
            }
            let changed = builder.finalize(&ephemeral).unwrap();
            assert_eq!(open(&owner, &changed), Err(expected));
        }
    }

    #[test]
    fn live_presence_skew_is_inclusive_at_plus_and_minus_300_seconds() {
        let sender = Keys::generate();
        let owner = Keys::generate();
        let now = 200_000;
        for (sent_at, expected) in [
            (now - 301, Some(Rejection::Expired)),
            (now - 300, None),
            (now + 300, None),
            (now + 301, Some(Rejection::FutureMessage)),
        ] {
            let event = seal(&sender, &owner.public_key(), &presence(sent_at)).unwrap();
            let mut inbox = Inbox::new(owner.clone(), HashSet::from([sender.public_key()]));
            let result = inbox.accept(&event, now);
            if let Some(expected) = expected {
                assert_eq!(result, Err(expected));
            } else {
                assert!(result.is_ok());
            }
        }
    }
}
