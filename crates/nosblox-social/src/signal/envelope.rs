use super::message::invalid;
use super::{
    MAX_SIGNAL_CONTENT_BYTES, NOSBLOX_SIGNAL_KIND, Rejection, SignalMessage, WRAP_EXPIRATION_SECS,
};
use crate::Result;
use nostr::event::{
    Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag, UnsignedEvent,
};
use nostr::key::{Keys, PublicKey};
use nostr::nips::{nip44, nip59::GiftWrapBuilder};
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
    GiftWrapBuilder::new(*recipient, rumor)
        .expiration(Duration::from_secs(WRAP_EXPIRATION_SECS))
        .finalize(sender)
        .map_err(|_| invalid("The signaling message could not be encrypted."))
}

/// Unwrap and check the typed protocol. Wrong kinds are ignored (`NotForUs`).
/// No library error or untrusted content is included in rejection messages.
pub fn open(recipient: &Keys, wrap: &Event) -> std::result::Result<Opened, Rejection> {
    if wrap.kind != Kind::GiftWrap {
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
    if rumor.kind != Kind::Custom(NOSBLOX_SIGNAL_KIND) {
        return Err(Rejection::NotForUs);
    }
    // Match the protocol's single, unambiguous recipient tag. Do not trust the
    // relay-visible tag to authorize the encrypted message's recipient.
    let expected = Tag::public_key(recipient.public_key());
    if rumor.tags.len() != 1 || rumor.tags.iter().next() != Some(&expected) {
        return Err(Rejection::RecipientMismatch);
    }
    if rumor.content.len() > MAX_SIGNAL_CONTENT_BYTES {
        return Err(Rejection::OversizeContent);
    }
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
    Ok(Opened {
        sender: seal.pubkey,
        message,
    })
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
