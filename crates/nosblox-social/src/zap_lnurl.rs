//! Lightning addresses, the LNURL pay request and the callback URL
//! (docs/design/verification-and-tips.md 3.2, 3.4 and 3.5, row ZT2).
//!
//! Pinned from the LNURL documents on 2026-11-14 (LUD-06, LUD-12, LUD-16).
//! Every input here is remote text: a profile field or a provider reply. A
//! refusal has one fixed code and a fixed message; remote text (a provider's
//! error reason) is never put in a message, and nothing is `unwrap`ped.

use crate::zap_policy::{MAX_URL_BYTES, ZapUrl, validate_host};
use crate::zap_request::{MAX_COMMENT_CHARS, SignedZapRequest};
use crate::zap_split::{MAX_TOTAL_SAT, MIN_TOTAL_SAT};
use crate::{ErrorCode, MAX_METADATA_EVENT_BYTES, Result, SocialError};
use bech32::primitives::decode::CheckedHrpstring;
use bech32::{Bech32, Hrp};
use nostr::event::{Event, Kind};
use nostr::key::PublicKey;
use serde::Deserialize;
use serde_json::Value;

/// A nosblox rule; LUD-16 sets no length. With a 253-byte host the pay URL
/// stays under what Bech32 with prefix `lnurl` can encode.
pub const MAX_LUD16_USER_BYTES: usize = 64;
/// The Bech32 code length limit.
pub const MAX_LUD06_CHARS: usize = 1_023;
pub const MAX_PAY_METADATA_BYTES: usize = 8 * 1024;
const LNURL_PREFIX: &str = "lnurl";

fn address_invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ZapAddressInvalid,
        "That Lightning address is not in a form nosblox accepts.",
    )
}

fn no_address() -> SocialError {
    SocialError::new(
        ErrorCode::ZapNoAddress,
        "No Lightning address was found for this recipient.",
    )
}

fn provider_invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ZapProviderInvalid,
        "The Lightning provider sent a reply nosblox does not accept.",
    )
}

fn provider_error() -> SocialError {
    SocialError::new(
        ErrorCode::ZapProviderError,
        "The Lightning provider refused the request.",
    )
}

fn amount_range() -> SocialError {
    SocialError::new(
        ErrorCode::ZapAmountRange,
        "That amount is outside what this recipient's Lightning provider accepts.",
    )
}

/// Where a recipient is paid: resolved offline from a profile, no request made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayAddress {
    /// What the player is shown: `user@domain`, or the `lud06` string.
    pub address: String,
    /// The `lud16` domain, or the host of the decoded `lud06` URL.
    pub provider_domain: String,
    /// The pay URL to request (LUD-06 step 2).
    pub url: ZapUrl,
    /// The pay URL in Bech32 with prefix `lnurl`, lower case: the value of
    /// the `lnurl` tag and of the `lnurl` query parameter.
    pub lnurl: String,
}

/// `bech32::encode::<Bech32>` with prefix `lnurl`: lower case, Bech32 and not
/// Bech32m. A URL too long to encode is `ZAP_ADDRESS_INVALID`.
pub fn lnurl_encode(url: &str) -> Result<String> {
    bech32::encode::<Bech32>(Hrp::parse_unchecked(LNURL_PREFIX), url.as_bytes())
        .map_err(|_| address_invalid())
}

/// `<username>@<domain>` (LUD-16). The username is 1 to 64 bytes of
/// `a-z0-9-_.` and is not `.` or `..`; a `+tag` part and the `@domain`
/// shorthand are refused. The domain must pass the host policy
/// (`ZAP_HOST_REFUSED`).
pub fn parse_lud16(input: &str) -> Result<PayAddress> {
    let (user, domain) = input.split_once('@').ok_or_else(address_invalid)?;
    if user.is_empty()
        || user.len() > MAX_LUD16_USER_BYTES
        || user == "."
        || user == ".."
        || !user
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
    {
        return Err(address_invalid());
    }
    if domain.is_empty()
        || !domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
    {
        return Err(address_invalid());
    }
    let host = validate_host(domain)?;
    let url = ZapUrl::parse(&format!("https://{host}/.well-known/lnurlp/{user}"))?;
    let lnurl = lnurl_encode(url.as_str())?;
    Ok(PayAddress {
        address: format!("{user}@{host}"),
        provider_domain: host,
        url,
        lnurl,
    })
}

/// A Bech32 string with prefix `lnurl` that decodes to a URL (LUD-06). Bech32
/// only (`CheckedHrpstring::new::<Bech32>`; Bech32m is refused), not mixed
/// case, at most 1,023 characters, canonical padding. The decoded bytes must
/// be an ASCII URL that passes the URL policy (`ZAP_HOST_REFUSED`).
pub fn parse_lud06(input: &str) -> Result<PayAddress> {
    if input.len() > MAX_LUD06_CHARS || !input.is_ascii() {
        return Err(address_invalid());
    }
    if input.bytes().any(|b| b.is_ascii_uppercase())
        && input.bytes().any(|b| b.is_ascii_lowercase())
    {
        return Err(address_invalid());
    }
    let checked = CheckedHrpstring::new::<Bech32>(input).map_err(|_| address_invalid())?;
    if checked.hrp().to_lowercase() != LNURL_PREFIX {
        return Err(address_invalid());
    }
    let bytes: Vec<u8> = checked.byte_iter().collect();
    if bytes.len() > MAX_URL_BYTES || !bytes.is_ascii() {
        return Err(address_invalid());
    }
    let text = String::from_utf8(bytes).map_err(|_| address_invalid())?;
    let lnurl = input.to_ascii_lowercase();
    // The tag nosblox signs must be the recipient's own string, so only the
    // canonical encoding of the decoded URL is accepted.
    if lnurl_encode(&text)? != lnurl {
        return Err(address_invalid());
    }
    let url = ZapUrl::parse(&text)?;
    Ok(PayAddress {
        address: lnurl.clone(),
        provider_domain: url.host().to_owned(),
        url,
        lnurl,
    })
}

/// `lud16`, or else `lud06`: the second is used only when the first is absent
/// (an empty string counts as absent). Neither is `ZAP_NO_ADDRESS`. A present
/// but refused `lud16` is an error; it never falls back to `lud06`.
pub fn pay_address(lud16: Option<&str>, lud06: Option<&str>) -> Result<PayAddress> {
    match (
        lud16.filter(|value| !value.is_empty()),
        lud06.filter(|value| !value.is_empty()),
    ) {
        (Some(lud16), _) => parse_lud16(lud16),
        (None, Some(lud06)) => parse_lud06(lud06),
        (None, None) => Err(no_address()),
    }
}

/// The kind 0 a tip uses, and the address it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipProfile {
    pub event: Event,
    pub address: PayAddress,
}

/// Selects the recipient's kind 0 for a tip. A pure function over the events
/// fetched from the relays that completed the request (finding 41).
///
/// An event is a candidate only when nosblox itself confirms all of: kind 0,
/// `pubkey` equal to the recipient, JSON at most `MAX_METADATA_EVENT_BYTES`,
/// and a valid id and signature. The relay client is not relied on for any of
/// them: it does not check that an event matches the filter. Among candidates
/// the greatest `created_at` wins; on a tie, the lower event id.
///
/// `ZAP_NO_ADDRESS`: no candidate, or no usable `lud16` or `lud06`.
/// `ZAP_PROFILE_STALE`: the profile cache holds a newer `created_at`
/// (`cached_created_at`) than the selected event.
pub fn select_tip_profile(
    recipient: &PublicKey,
    events: &[Event],
    cached_created_at: Option<u64>,
) -> Result<TipProfile> {
    let mut best: Option<&Event> = None;
    for event in events {
        if event.kind != Kind::Metadata
            || event.pubkey != *recipient
            || event.as_json().len() > MAX_METADATA_EVENT_BYTES
            || event.verify().is_err()
        {
            continue;
        }
        let better = best.is_none_or(|current| {
            event.created_at > current.created_at
                || (event.created_at == current.created_at && event.id < current.id)
        });
        if better {
            best = Some(event);
        }
    }
    let event = best.ok_or_else(no_address)?;
    if cached_created_at.is_some_and(|cached| cached > event.created_at.as_secs()) {
        return Err(SocialError::new(
            ErrorCode::ZapProfileStale,
            "The relays returned an older profile than the one nosblox already has. Try again later.",
        ));
    }
    let metadata: Value = serde_json::from_str(&event.content).map_err(|_| no_address())?;
    if !metadata.is_object() {
        return Err(no_address());
    }
    // A field that is not a string (`null`, a number) counts as absent.
    let field = |name: &str| metadata.get(name).and_then(Value::as_str);
    let address = pay_address(field("lud16"), field("lud06"))?;
    Ok(TipProfile {
        event: event.clone(),
        address,
    })
}

/// Whole-sat range from the provider's millisatoshi range, in u64 with no
/// addition that can overflow: `minSat = max(1, ceil(min / 1000))` and
/// `maxSat = min(1_000_000, floor(max / 1000))`. An empty range is
/// `ZAP_RANGE_EMPTY`.
pub fn sat_range(min_sendable: u64, max_sendable: u64) -> Result<(u64, u64)> {
    let min_sat = min_sendable.div_ceil(1000).max(MIN_TOTAL_SAT);
    let max_sat = (max_sendable / 1000).min(MAX_TOTAL_SAT);
    if min_sat > max_sat {
        return Err(SocialError::new(
            ErrorCode::ZapRangeEmpty,
            "This recipient's Lightning provider accepts no whole-sat amount nosblox can send.",
        ));
    }
    Ok((min_sat, max_sat))
}

/// A checked LUD-06 pay request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayRequest {
    /// Passed the URL policy. Its host may differ from the first host.
    pub callback: ZapUrl,
    /// Millisatoshi, as the provider sent them.
    pub min_sendable: u64,
    pub max_sendable: u64,
    /// Whole sats, cut to 1 to 1,000,000.
    pub min_sat: u64,
    pub max_sat: u64,
    /// LUD-12; 0 when absent.
    pub comment_allowed: u64,
    /// `Some` only when `allowsNostr` is `true` and `nostrPubkey` is a valid
    /// public key (NIP-57). Otherwise only a private tip is possible.
    pub nostr_pubkey: Option<PublicKey>,
}

/// Field values are taken as raw JSON and checked by hand. A repeated key is
/// a parse error; unknown keys are ignored.
#[derive(Deserialize)]
struct RawPayRequest {
    status: Option<Value>,
    tag: Option<Value>,
    callback: Option<Value>,
    #[serde(rename = "minSendable")]
    min_sendable: Option<Value>,
    #[serde(rename = "maxSendable")]
    max_sendable: Option<Value>,
    metadata: Option<Value>,
    #[serde(rename = "commentAllowed")]
    comment_allowed: Option<Value>,
    #[serde(rename = "allowsNostr")]
    allows_nostr: Option<Value>,
    #[serde(rename = "nostrPubkey")]
    nostr_pubkey: Option<Value>,
}

#[derive(Deserialize)]
struct RawInvoiceReply {
    status: Option<Value>,
    pr: Option<Value>,
}

fn is_object(body: &[u8]) -> bool {
    body.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{')
}

fn is_error(status: &Option<Value>) -> bool {
    status
        .as_ref()
        .and_then(Value::as_str)
        .is_some_and(|status| status.eq_ignore_ascii_case("ERROR"))
}

/// Checks the reply to the pay URL (LUD-06 step 3).
///
/// `ZAP_PROVIDER_ERROR`: `status` is `ERROR`. `ZAP_HOST_REFUSED`: the
/// `callback` fails the URL policy. `ZAP_RANGE_EMPTY`: no whole-sat amount
/// fits. `ZAP_PROVIDER_INVALID`: anything else that is not exactly a JSON
/// object with `tag` `payRequest`, a string `callback`, integer
/// `minSendable` and `maxSendable` that fit u64 with `1 <= min <= max`, a
/// string `metadata` of at most 8 KiB and, when present, an integer
/// `commentAllowed`.
pub fn parse_pay_request(body: &[u8]) -> Result<PayRequest> {
    if !is_object(body) {
        return Err(provider_invalid());
    }
    let raw: RawPayRequest = serde_json::from_slice(body).map_err(|_| provider_invalid())?;
    if is_error(&raw.status) {
        return Err(provider_error());
    }
    if raw.tag.as_ref().and_then(Value::as_str) != Some("payRequest") {
        return Err(provider_invalid());
    }
    let callback = raw
        .callback
        .as_ref()
        .and_then(Value::as_str)
        .ok_or_else(provider_invalid)?;
    let callback = ZapUrl::parse(callback)?;
    let integer = |value: &Option<Value>| value.as_ref().and_then(Value::as_u64);
    let min_sendable = integer(&raw.min_sendable).ok_or_else(provider_invalid)?;
    let max_sendable = integer(&raw.max_sendable).ok_or_else(provider_invalid)?;
    if min_sendable < 1 || min_sendable > max_sendable {
        return Err(provider_invalid());
    }
    match raw.metadata.as_ref().and_then(Value::as_str) {
        Some(metadata) if metadata.len() <= MAX_PAY_METADATA_BYTES => {}
        _ => return Err(provider_invalid()),
    }
    let comment_allowed = match &raw.comment_allowed {
        None => 0,
        Some(value) => value.as_u64().ok_or_else(provider_invalid)?,
    };
    let nostr_pubkey = match (&raw.allows_nostr, &raw.nostr_pubkey) {
        (Some(Value::Bool(true)), Some(Value::String(key)))
            if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            // `from_hex` accepts any 32 bytes; `xonly` is the curve check.
            PublicKey::from_hex(key)
                .ok()
                .filter(|key| key.xonly().is_ok())
        }
        _ => None,
    };
    let (min_sat, max_sat) = sat_range(min_sendable, max_sendable)?;
    Ok(PayRequest {
        callback,
        min_sendable,
        max_sendable,
        min_sat,
        max_sat,
        comment_allowed,
        nostr_pubkey,
    })
}

/// Checks the reply to the callback (LUD-06 step 6) and returns its `pr`
/// string, which is still unchecked text: `check_invoice` comes next.
/// `ZAP_PROVIDER_ERROR` for `status` `ERROR`; `ZAP_PROVIDER_INVALID` for
/// anything that is not a JSON object with a string `pr`.
pub fn parse_invoice_reply(body: &[u8]) -> Result<String> {
    if !is_object(body) {
        return Err(provider_invalid());
    }
    let raw: RawInvoiceReply = serde_json::from_slice(body).map_err(|_| provider_invalid())?;
    if is_error(&raw.status) {
        return Err(provider_error());
    }
    match raw.pr {
        Some(Value::String(pr)) => Ok(pr),
        _ => Err(provider_invalid()),
    }
}

impl PayRequest {
    /// Whether the provider supports Nostr zaps.
    pub fn can_zap(&self) -> bool {
        self.nostr_pubkey.is_some()
    }

    /// The longest comment, in characters, a private tip may carry here.
    pub fn comment_max(&self) -> usize {
        usize::try_from(self.comment_allowed)
            .unwrap_or(usize::MAX)
            .min(MAX_COMMENT_CHARS)
    }

    /// The callback's host, shown to the player when it differs from the
    /// provider domain.
    pub fn callback_domain(&self) -> &str {
        self.callback.host()
    }

    pub fn accepts(&self, amount_sat: u64) -> bool {
        (self.min_sat..=self.max_sat).contains(&amount_sat)
    }

    /// Zap modes: `<callback><? or &>amount=<msat>&nostr=<event JSON>&lnurl=<bech32>`.
    /// The amount is the one inside the signed request; the JSON is the exact
    /// bytes that were hashed.
    pub fn zap_callback(&self, request: &SignedZapRequest) -> Result<ZapUrl> {
        if !self.can_zap() {
            return Err(SocialError::new(
                ErrorCode::ZapModeUnavailable,
                "This recipient's Lightning provider does not support zaps.",
            ));
        }
        let amount_msat = request.amount_msat();
        if !amount_msat.is_multiple_of(1000) || !self.accepts(amount_msat / 1000) {
            return Err(amount_range());
        }
        self.callback.with_query(&[
            ("amount", &amount_msat.to_string()),
            ("nostr", request.json()),
            ("lnurl", request.lnurl()),
        ])
    }

    /// Private tip: `amount` and, when the comment is not empty, `comment`
    /// (LUD-12). No `nostr` and no `lnurl`. A comment longer than the
    /// provider allows is `ZAP_COMMENT_TOO_LONG`.
    pub fn private_callback(&self, amount_sat: u64, comment: &str) -> Result<ZapUrl> {
        if !self.accepts(amount_sat) {
            return Err(amount_range());
        }
        let amount_msat = amount_sat.checked_mul(1000).ok_or_else(amount_range)?;
        if comment.chars().count() > self.comment_max() {
            return Err(SocialError::new(
                ErrorCode::ZapCommentTooLong,
                "That comment is longer than this recipient's Lightning provider accepts.",
            ));
        }
        let amount = amount_msat.to_string();
        let mut parameters = vec![("amount", amount.as_str())];
        if !comment.is_empty() {
            parameters.push(("comment", comment));
        }
        self.callback.with_query(&parameters)
    }
}
