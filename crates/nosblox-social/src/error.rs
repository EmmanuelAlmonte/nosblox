use serde::Serialize;
use std::fmt;

/// Stable error codes. The desktop UI matches on the `CODE:` prefix of
/// `SocialError`'s `Display`, so never rename a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// create/import while an identity is already stored.
    IdentityExists,
    /// An operation needs an identity and none is stored.
    IdentityMissing,
    /// A signing operation on a watch-only (public key) identity.
    IdentityReadOnly,
    /// identity.json is unreadable, malformed, or its secret does not match its public key.
    IdentityCorrupt,
    /// Input is not a valid nsec / hex secret / npub / nprofile / ncryptsec.
    InvalidKey,
    /// Backup password too short, or ncryptsec decryption failed.
    InvalidPassword,
    /// The OS secret protection (DPAPI) failed.
    ProtectFailed,
    /// macOS: the login keychain is locked or refused the nosblox item (a denied
    /// prompt, no user session). Retryable; the stored identity is kept.
    KeychainUnavailable,
    /// Relay URL is not wss:// (or loopback ws:// when allowed), or is malformed.
    InvalidRelayUrl,
    /// Relay list empty, over the limit, or lacks a read or a write relay.
    InvalidRelayList,
    /// No relay answered a fetch.
    RelayUnreachable,
    /// The current follow list could not be confirmed, so editing it could erase follows.
    FollowsUnknown,
    /// No relay accepted a published event.
    PublishFailed,
    /// Following yourself.
    SelfFollow,
    /// Follow list would exceed MAX_CONTACTS.
    TooManyFollows,
    /// Profile edit exceeds a field limit or contains control characters.
    ProfileInvalid,
    /// Filesystem error in the data directory.
    Io,
    /// Unexpected internal failure (a bug).
    Internal,
    /// Not a valid `bunker://` connection string, or its relays are not allowed.
    InvalidSignerUri,
    /// The signer did not answer in time, or none of its relays was reachable.
    RemoteSignerUnreachable,
    /// The player or the signer refused the request.
    RemoteSignerRejected,
    /// The signer reported a different user key, or returned an event that is
    /// not exactly the one requested.
    RemoteSignerMismatch,
    /// An operation that needs a local secret (backup or signaling encryption) on a signer-app identity.
    IdentityRemote,
    /// An outgoing signaling message failed validation.
    SignalInvalid,
    /// The signaling recipient is not on the current follow allowlist.
    SignalNotContact,
    /// Signaling state is malformed, unsupported, or belongs to another owner.
    SignalStateCorrupt,
    /// An outgoing owner event mentions a private relay and would reach a public relay.
    PrivateRelayMentioned,
    /// An invite operation is refused by the consent/state rules.
    SignalFlow,
    /// Per relay (S7.2): the relay requires NIP-42 sign-in that was not given
    /// (not a relay the player added, or this identity cannot sign in). Other
    /// relays are unaffected. Also the whole operation's code when every relay
    /// failed on sign-in (S8.1 wave 2).
    RelayAuthRequired,
    /// Per relay (S8.1 wave 2): nosblox signed in with the player's key, so the
    /// relay saw the identity, but it refused the sign-in or never confirmed it.
    RelayAuthRefused,
    /// Per relay: the relay answered but refuses this account (NIP-01
    /// `restricted:` or `blocked:`, such as a whitelist that lacks the
    /// player's key). Also the whole operation's code when no relay accepted
    /// the request and at least one refused the account this way.
    RelayRestricted,
    /// Per relay: the relay answered NIP-01 `rate-limited:` (it counts requests
    /// per IP address, so apps behind one router share its budget). Also the
    /// whole operation's code when no relay answered and one was rate-limited.
    /// Background work backs off and retries; it is not an outage.
    RelayRateLimited,
    /// The PC clock is more than the allowed skew behind the saved signaling
    /// clock floor, so every recipient would refuse a message stamped now.
    SignalClockBehind,
    // ---- Zap tips (docs/design/verification-and-tips.md 3.13) -------------
    // A closed set. The window shows a fixed message per code; remote text
    // (a provider's error reason, a profile field) is never put in a message.
    /// A contact that is not in the follow list, or an unknown package id.
    ZapTargetRefused,
    /// A package's `tipRecipients` fails the tip-side checks.
    ZapRecipientsInvalid,
    /// A package with an empty or absent `tipRecipients`.
    ZapNoRecipients,
    /// Package target: one recipient cannot be resolved. Names the index.
    ZapRecipientUnavailable,
    /// No relay completed, no valid kind 0, or neither `lud16` nor `lud06`.
    ZapNoAddress,
    /// The selected kind 0 is older than the cached one.
    ZapProfileStale,
    /// `lud16` charset, length or form; `lud06` decode; any bech32 error.
    ZapAddressInvalid,
    /// A URL, host or address rule, on the first host or the callback.
    ZapHostRefused,
    /// DNS, connect, TLS or the deadline.
    ZapProviderUnreachable,
    /// Redirect, non-200, oversize, content encoding, not JSON, any bad
    /// field, or a reply without a string `pr`.
    ZapProviderInvalid,
    /// The provider answered `status: ERROR`. Its reason is never shown.
    ZapProviderError,
    /// No whole-sat amount fits the provider's range.
    ZapRangeEmpty,
    /// Review or prepare before a successful resolve.
    ZapNotResolved,
    /// Prepare before a successful review, or out of index order.
    ZapNotReviewed,
    /// A total outside 1 to 1,000,000 sats, or a one-recipient share outside
    /// its provider's range.
    ZapAmountRange,
    /// A split share below 1 sat or outside its recipient's range.
    ZapSplitInvalid,
    /// A comment over 280 characters, or over the provider's limit for a
    /// private tip.
    ZapCommentTooLong,
    /// A zap mode in private-only mode.
    ZapPrivateOnly,
    /// A zap mode whose `relays` list is empty.
    ZapNoRelays,
    /// A mode that is not offered for any other reason.
    ZapModeUnavailable,
    /// A fourth prepare for one recipient in one session.
    ZapPrepareLimit,
    /// Invoice checks 1 and 2: form, network, signature.
    ZapInvoiceInvalid,
    /// Invoice checks 3 and 4: amount, description hash.
    ZapInvoiceMismatch,
    /// Invoice check 5, or a wallet handoff of an expired invoice.
    ZapInvoiceExpired,
    /// No live session, the session limit passed, or the identity changed.
    ZapSessionExpired,
    /// The wallet handoff failed.
    ZapOpenFailed,
    /// The local tip history could not be read or saved, so no invoice is
    /// shown. A fixed sentence: never the operating system's error text.
    ZapHistoryFailed,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IdentityExists => "IDENTITY_EXISTS",
            Self::IdentityMissing => "IDENTITY_MISSING",
            Self::IdentityReadOnly => "IDENTITY_READ_ONLY",
            Self::IdentityCorrupt => "IDENTITY_CORRUPT",
            Self::InvalidKey => "INVALID_KEY",
            Self::InvalidPassword => "INVALID_PASSWORD",
            Self::ProtectFailed => "PROTECT_FAILED",
            Self::KeychainUnavailable => "KEYCHAIN_UNAVAILABLE",
            Self::InvalidRelayUrl => "INVALID_RELAY_URL",
            Self::InvalidRelayList => "INVALID_RELAY_LIST",
            Self::RelayUnreachable => "RELAY_UNREACHABLE",
            Self::FollowsUnknown => "FOLLOWS_UNKNOWN",
            Self::PublishFailed => "PUBLISH_FAILED",
            Self::SelfFollow => "SELF_FOLLOW",
            Self::TooManyFollows => "TOO_MANY_FOLLOWS",
            Self::ProfileInvalid => "PROFILE_INVALID",
            Self::Io => "IO",
            Self::Internal => "INTERNAL",
            Self::InvalidSignerUri => "INVALID_SIGNER_URI",
            Self::RemoteSignerUnreachable => "REMOTE_SIGNER_UNREACHABLE",
            Self::RemoteSignerRejected => "REMOTE_SIGNER_REJECTED",
            Self::RemoteSignerMismatch => "REMOTE_SIGNER_MISMATCH",
            Self::IdentityRemote => "IDENTITY_REMOTE",
            Self::SignalInvalid => "SIGNAL_INVALID",
            Self::SignalNotContact => "SIGNAL_NOT_CONTACT",
            Self::SignalStateCorrupt => "SIGNAL_STATE_CORRUPT",
            Self::PrivateRelayMentioned => "PRIVATE_RELAY_MENTIONED",
            Self::SignalFlow => "SIGNAL_FLOW",
            Self::RelayAuthRequired => "RELAY_AUTH_REQUIRED",
            Self::RelayAuthRefused => "RELAY_AUTH_REFUSED",
            Self::RelayRestricted => "RELAY_RESTRICTED",
            Self::RelayRateLimited => "RELAY_RATE_LIMITED",
            Self::SignalClockBehind => "SIGNAL_CLOCK_BEHIND",
            Self::ZapTargetRefused => "ZAP_TARGET_REFUSED",
            Self::ZapRecipientsInvalid => "ZAP_RECIPIENTS_INVALID",
            Self::ZapNoRecipients => "ZAP_NO_RECIPIENTS",
            Self::ZapRecipientUnavailable => "ZAP_RECIPIENT_UNAVAILABLE",
            Self::ZapNoAddress => "ZAP_NO_ADDRESS",
            Self::ZapProfileStale => "ZAP_PROFILE_STALE",
            Self::ZapAddressInvalid => "ZAP_ADDRESS_INVALID",
            Self::ZapHostRefused => "ZAP_HOST_REFUSED",
            Self::ZapProviderUnreachable => "ZAP_PROVIDER_UNREACHABLE",
            Self::ZapProviderInvalid => "ZAP_PROVIDER_INVALID",
            Self::ZapProviderError => "ZAP_PROVIDER_ERROR",
            Self::ZapRangeEmpty => "ZAP_RANGE_EMPTY",
            Self::ZapNotResolved => "ZAP_NOT_RESOLVED",
            Self::ZapNotReviewed => "ZAP_NOT_REVIEWED",
            Self::ZapAmountRange => "ZAP_AMOUNT_RANGE",
            Self::ZapSplitInvalid => "ZAP_SPLIT_INVALID",
            Self::ZapCommentTooLong => "ZAP_COMMENT_TOO_LONG",
            Self::ZapPrivateOnly => "ZAP_PRIVATE_ONLY",
            Self::ZapNoRelays => "ZAP_NO_RELAYS",
            Self::ZapModeUnavailable => "ZAP_MODE_UNAVAILABLE",
            Self::ZapPrepareLimit => "ZAP_PREPARE_LIMIT",
            Self::ZapInvoiceInvalid => "ZAP_INVOICE_INVALID",
            Self::ZapInvoiceMismatch => "ZAP_INVOICE_MISMATCH",
            Self::ZapInvoiceExpired => "ZAP_INVOICE_EXPIRED",
            Self::ZapSessionExpired => "ZAP_SESSION_EXPIRED",
            Self::ZapOpenFailed => "ZAP_OPEN_FAILED",
            Self::ZapHistoryFailed => "ZAP_HISTORY_FAILED",
        }
    }
}

/// `Display` is `"CODE: message"`. Messages are plain English for the player and
/// must never contain secret key material or passwords.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialError {
    pub code: ErrorCode,
    pub message: String,
}

impl SocialError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for SocialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for SocialError {}

impl From<std::io::Error> for SocialError {
    fn from(e: std::io::Error) -> Self {
        Self::new(ErrorCode::Io, e.to_string())
    }
}
