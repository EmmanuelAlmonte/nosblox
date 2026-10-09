use super::message::invalid;
use super::{
    MAX_SIGNAL_CONTENT_BYTES, NOSBLOX_SIGNAL_KIND, Rejection, SignalMessage,
    WRAP_TIMESTAMP_TWEAK_SECS,
};
use crate::Result;
use nostr::event::{Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip59::{GiftWrapBuilder, UnwrappedGift};
use nostr::types::Timestamp;
use serde_json::Value;
use std::time::Duration;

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
    // Validation guarantees positive, bounded subtraction and addition.
    let ttl = message.expires_at() - message.sent_at();
    let rumor = EventBuilder::new(Kind::Custom(NOSBLOX_SIGNAL_KIND), content)
        .custom_created_at(Timestamp::from_secs(message.sent_at()))
        .tag(Tag::public_key(*recipient))
        .finalize_unsigned(sender.public_key());
    GiftWrapBuilder::new(*recipient, rumor)
        .expiration(Duration::from_secs(ttl + WRAP_TIMESTAMP_TWEAK_SECS))
        .finalize(sender)
        .map_err(|_| invalid("The signaling message could not be encrypted."))
}

/// Unwrap and check the typed protocol. Wrong kinds are ignored (`NotForUs`).
/// No library error or untrusted content is included in rejection messages.
pub fn open(recipient: &Keys, wrap: &Event) -> std::result::Result<Opened, Rejection> {
    if wrap.kind != Kind::GiftWrap {
        return Err(Rejection::NotForUs);
    }
    let gift =
        UnwrappedGift::from_gift_wrap(recipient, wrap).map_err(|_| Rejection::TamperedWrap)?;
    let rumor = gift.rumor;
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
        sender: gift.sender,
        message,
    })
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
