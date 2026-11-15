//! The zap request, kind 9734
//! (docs/design/verification-and-tips.md 3.5, row ZT3; NIP-57).
//!
//! One typed operation: nothing here accepts a kind, a tag list or a URL from
//! a caller. The request is never published to a relay; it travels to the
//! recipient's provider inside the callback URL, and the provider copies it
//! into the public receipt. So what goes into it is public:
//!
//! - no `e`, `a`, `k` or `P` tag: the public record names no package;
//! - a public zap names only the player's public read relays, never a
//!   private relay and never a discovery relay;
//! - an anonymous zap names the configured default relays and nothing that
//!   comes from the identity, so the receipt carries no relay choice of the
//!   player (findings 02, 09 and 31).
//!
//! Signing is passed in, so the service can supply the identity signer (a
//! local key or a NIP-46 remote signer). The signed event is serialised once:
//! those exact bytes are sent, hashed and kept.

use crate::relays::validate_relay_url;
use crate::snapshot::{RelayPrivacy, StoredSocial};
use crate::zap_lnurl::PayAddress;
use crate::zap_split::{MAX_TOTAL_SAT, MIN_TOTAL_SAT};
use crate::{ErrorCode, Result, SocialConfig, SocialError};
use nostr::event::UnsignedEvent;
use nostr::event::{Event, EventBuilder, EventId, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::types::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::future::Future;

/// Relays named in a zap request, and so watched for its receipt.
pub const MAX_ZAP_RELAYS: usize = 6;
/// Characters, for every mode.
pub const MAX_COMMENT_CHARS: usize = 280;

/// How a tip is sent, chosen per tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZapMode {
    /// A zap request signed by the player's identity; a public receipt.
    Public,
    /// A zap request signed by a one-time key; a public receipt.
    Anonymous,
    /// No zap request and no receipt.
    Private,
}

fn private_only() -> SocialError {
    SocialError::new(
        ErrorCode::ZapPrivateOnly,
        "Zaps are public. In private-only mode you can send a private tip instead.",
    )
}

fn no_relays() -> SocialError {
    SocialError::new(
        ErrorCode::ZapNoRelays,
        "This kind of zap needs a public relay to carry its receipt. You can send a private tip instead.",
    )
}

fn internal() -> SocialError {
    SocialError::new(ErrorCode::Internal, "The tip request could not be built.")
}

/// `relays` of a public zap: the entries of `effective_relays` with
/// `read && !private`, in list order, the first 6. That includes the default
/// relays when the player has no list. It is never built from the service's
/// URL helper, so discovery relays and private relays are never named.
///
/// `ZAP_PRIVATE_ONLY` in private-only mode; otherwise `ZAP_NO_RELAYS` when
/// the player has no public read relay.
pub fn public_zap_relays(
    social: &StoredSocial,
    config: &SocialConfig,
    privacy: &RelayPrivacy,
) -> Result<Vec<String>> {
    if privacy.private_only {
        return Err(private_only());
    }
    let relays: Vec<String> = social
        .effective_relays(config, privacy)
        .into_iter()
        .filter(|relay| relay.read && !relay.private)
        .map(|relay| relay.url)
        .filter(|url| !marked_private(url, config, privacy))
        .take(MAX_ZAP_RELAYS)
        .collect();
    if relays.is_empty() {
        return Err(no_relays());
    }
    Ok(relays)
}

/// `relays` of an anonymous zap: the configured default relays
/// (`SocialConfig::default_relays`), in configured order, validated as the
/// relay list is, the first 6. Never derived from the identity, its kind
/// 10002, its saved relay list or its follow list. A URL the player marked
/// private is still never named.
///
/// `ZAP_PRIVATE_ONLY` in private-only mode; otherwise `ZAP_NO_RELAYS` when no
/// default relay is left.
pub fn anonymous_zap_relays(config: &SocialConfig, privacy: &RelayPrivacy) -> Result<Vec<String>> {
    if privacy.private_only {
        return Err(private_only());
    }
    let mut relays: Vec<String> = Vec::new();
    for relay in config.default_relays.iter().filter(|relay| !relay.private) {
        let Ok(url) = validate_relay_url(&relay.url, config.allow_loopback_ws) else {
            continue;
        };
        if !marked_private(&url, config, privacy) && !relays.contains(&url) {
            relays.push(url);
        }
        if relays.len() == MAX_ZAP_RELAYS {
            break;
        }
    }
    if relays.is_empty() {
        return Err(no_relays());
    }
    Ok(relays)
}

fn marked_private(url: &str, config: &SocialConfig, privacy: &RelayPrivacy) -> bool {
    privacy.private_relays.iter().any(|relay| {
        relay.url == url
            || validate_relay_url(&relay.url, config.allow_loopback_ws)
                .is_ok_and(|normalized| normalized == url)
    })
}

/// The comment rule: at most 280 characters, and for a private tip at most
/// what the provider allows (`comment_max`, from `commentAllowed`).
/// `ZAP_COMMENT_TOO_LONG` otherwise.
pub fn check_comment(comment: &str, mode: ZapMode, comment_max: usize) -> Result<()> {
    let limit = match mode {
        ZapMode::Public | ZapMode::Anonymous => MAX_COMMENT_CHARS,
        ZapMode::Private => comment_max.min(MAX_COMMENT_CHARS),
    };
    if comment.chars().count() > limit {
        return Err(SocialError::new(
            ErrorCode::ZapCommentTooLong,
            "That comment is too long for this tip.",
        ));
    }
    Ok(())
}

/// Everything a zap request is made from. The amount is in whole sats; the
/// millisatoshi value is computed once, here.
#[derive(Debug, Clone, Copy)]
pub struct ZapRequestParts<'a> {
    pub recipient: PublicKey,
    /// From `public_zap_relays` or `anonymous_zap_relays`.
    pub relays: &'a [String],
    pub amount_sat: u64,
    /// The recipient's resolved address; its `lnurl` goes into the tag.
    pub address: &'a PayAddress,
    pub comment: &'a str,
    /// Unix seconds.
    pub created_at: u64,
}

/// A signed zap request, serialised once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedZapRequest {
    json: String,
    sha256: [u8; 32],
    id: EventId,
    author: PublicKey,
    recipient: PublicKey,
    created_at: u64,
    amount_msat: u64,
    lnurl: String,
    relays: Vec<String>,
}

impl SignedZapRequest {
    /// The exact bytes sent as the `nostr` query value.
    pub fn json(&self) -> &str {
        &self.json
    }
    /// SHA-256 of `json()`: what the invoice's `h` field must equal.
    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }
    pub fn id(&self) -> EventId {
        self.id
    }
    /// The identity for a public zap, a one-time key for an anonymous one.
    pub fn author(&self) -> PublicKey {
        self.author
    }
    pub fn recipient(&self) -> PublicKey {
        self.recipient
    }
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
    /// The `amount` tag, the `amount` query value and the invoice amount.
    pub fn amount_msat(&self) -> u64 {
        self.amount_msat
    }
    /// The `lnurl` tag and the `lnurl` query value.
    pub fn lnurl(&self) -> &str {
        &self.lnurl
    }
    /// The `relays` tag: the relays to watch for the receipt.
    pub fn relays(&self) -> &[String] {
        &self.relays
    }
}

fn amount_msat(parts: &ZapRequestParts<'_>) -> Result<u64> {
    if !(MIN_TOTAL_SAT..=MAX_TOTAL_SAT).contains(&parts.amount_sat) {
        return Err(SocialError::new(
            ErrorCode::ZapAmountRange,
            "Enter a whole amount from 1 to 1,000,000 sats.",
        ));
    }
    parts.amount_sat.checked_mul(1000).ok_or_else(internal)
}

/// Kind 9734 with exactly these tags, in this order: `relays`, `amount`
/// (millisatoshi as a string), `lnurl`, `p`. `content` is the comment.
pub fn unsigned_zap_request(
    parts: &ZapRequestParts<'_>,
    author: PublicKey,
) -> Result<UnsignedEvent> {
    let amount_msat = amount_msat(parts)?;
    if parts.relays.is_empty() {
        return Err(no_relays());
    }
    if parts.relays.len() > MAX_ZAP_RELAYS {
        return Err(internal());
    }
    check_comment(parts.comment, ZapMode::Public, MAX_COMMENT_CHARS)?;
    let mut relays = vec!["relays".to_owned()];
    relays.extend(parts.relays.iter().cloned());
    let tags = [
        relays,
        vec!["amount".to_owned(), amount_msat.to_string()],
        vec!["lnurl".to_owned(), parts.address.lnurl.clone()],
        vec!["p".to_owned(), parts.recipient.to_hex()],
    ]
    .into_iter()
    .map(|tag| Tag::parse(tag).map_err(|_| internal()))
    .collect::<Result<Vec<Tag>>>()?;
    Ok(EventBuilder::new(Kind::ZapRequest, parts.comment)
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(parts.created_at))
        .finalize_unsigned(author))
}

/// Checks that `event` is exactly `unsigned`, signed by `author`, and seals
/// it. The signer is not trusted to have returned what was asked.
fn seal(
    parts: &ZapRequestParts<'_>,
    author: PublicKey,
    unsigned: &UnsignedEvent,
    event: Event,
) -> Result<SignedZapRequest> {
    if event.pubkey != author
        || event.pubkey != unsigned.pubkey
        || event.kind != unsigned.kind
        || event.content != unsigned.content
        || event.tags != unsigned.tags
        || event.created_at != unsigned.created_at
        || event.verify().is_err()
    {
        return Err(SocialError::new(
            ErrorCode::RemoteSignerMismatch,
            "The signer returned a different identity or update. Reconnect your signer app.",
        ));
    }
    let json = event.as_json();
    let sha256 = Sha256::digest(json.as_bytes()).into();
    Ok(SignedZapRequest {
        json,
        sha256,
        id: event.id,
        author,
        recipient: parts.recipient,
        created_at: parts.created_at,
        amount_msat: amount_msat(parts)?,
        lnurl: parts.address.lnurl.clone(),
        relays: parts.relays.to_vec(),
    })
}

/// A public zap request. `sign` is the identity signer (a local key or a
/// remote signer); whatever it returns is checked against the request before
/// it is used: same author, kind, content, tags and time, and a valid
/// signature. Anything else is `REMOTE_SIGNER_MISMATCH`.
pub async fn public_zap_request<F, Fut>(
    parts: &ZapRequestParts<'_>,
    author: PublicKey,
    sign: F,
) -> Result<SignedZapRequest>
where
    F: FnOnce(UnsignedEvent) -> Fut,
    Fut: Future<Output = Result<Event>>,
{
    let unsigned = unsigned_zap_request(parts, author)?;
    let event = sign(unsigned.clone()).await?;
    seal(parts, author, &unsigned, event)
}

/// An anonymous zap request: signed by a key generated here, used once and
/// dropped. It never takes the identity or its signer.
pub fn anonymous_zap_request(parts: &ZapRequestParts<'_>) -> Result<SignedZapRequest> {
    let keys = Keys::generate();
    let author = keys.public_key();
    let unsigned = unsigned_zap_request(parts, author)?;
    let event = unsigned.clone().finalize(&keys).map_err(|_| internal())?;
    seal(parts, author, &unsigned, event)
}
