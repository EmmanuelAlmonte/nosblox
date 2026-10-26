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
    /// The PC clock is more than the allowed skew behind the saved signaling
    /// clock floor, so every recipient would refuse a message stamped now.
    SignalClockBehind,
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
            Self::SignalClockBehind => "SIGNAL_CLOCK_BEHIND",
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
