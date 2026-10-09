use super::{MAX_FUTURE_SKEW_SECS, REPLAY_CAPACITY, SignalMessage, open};
use nostr::event::{Event, EventId};
use nostr::key::{Keys, PublicKey};
use std::collections::{HashSet, VecDeque};
use std::fmt;

/// Typed incoming outcomes. `NotForUs` means ignore an unrelated event kind.
/// Decryption/authentication failures share one outcome to avoid an oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    TamperedWrap,
    NotForUs,
    OversizeContent,
    UnknownVersion,
    UnknownType,
    UnknownField,
    InvalidMessage,
    SentAtMismatch,
    Expired,
    TtlTooLong,
    FutureMessage,
    RecipientMismatch,
    SenderNotAllowed,
    Duplicate,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (code, message) = match self {
            Self::TamperedWrap => (
                "SIGNAL_TAMPERED_WRAP",
                "The wrap could not be authenticated or decrypted.",
            ),
            Self::NotForUs => (
                "SIGNAL_NOT_FOR_US",
                "This event kind is not nosblox signaling.",
            ),
            Self::OversizeContent => (
                "SIGNAL_OVERSIZE_CONTENT",
                "The signaling content exceeds 8 KiB.",
            ),
            Self::UnknownVersion => (
                "SIGNAL_UNKNOWN_VERSION",
                "The signaling version is unsupported.",
            ),
            Self::UnknownType => (
                "SIGNAL_UNKNOWN_TYPE",
                "The signaling message type is unsupported.",
            ),
            Self::UnknownField => (
                "SIGNAL_UNKNOWN_FIELD",
                "The signaling message has an unknown field.",
            ),
            Self::InvalidMessage => (
                "SIGNAL_INVALID_MESSAGE",
                "The signaling message does not match schema v1.",
            ),
            Self::SentAtMismatch => (
                "SIGNAL_SENT_AT_MISMATCH",
                "The send time does not match the encrypted event time.",
            ),
            Self::Expired => ("SIGNAL_EXPIRED", "The signaling message has expired."),
            Self::TtlTooLong => (
                "SIGNAL_TTL_TOO_LONG",
                "The signaling lifetime exceeds this message type's limit.",
            ),
            Self::FutureMessage => (
                "SIGNAL_FUTURE_MESSAGE",
                "The send time is more than five minutes in the future.",
            ),
            Self::RecipientMismatch => (
                "SIGNAL_RECIPIENT_MISMATCH",
                "The encrypted recipient tag does not address this inbox.",
            ),
            Self::SenderNotAllowed => (
                "SIGNAL_SENDER_NOT_ALLOWED",
                "The sender is not on the current follow allowlist.",
            ),
            Self::Duplicate => (
                "SIGNAL_DUPLICATE",
                "This signaling message or wrap has already been accepted.",
            ),
        };
        write!(f, "{code}: {message}")
    }
}

impl std::error::Error for Rejection {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub sender: PublicKey,
    pub message: SignalMessage,
}

/// In-memory policy only. No key-formatting Debug implementation, social state,
/// disk reads/writes, networking or implicit clock reads.
pub struct Inbox {
    owner: Keys,
    allowlist: HashSet<PublicKey>,
    message_ids: HashSet<String>,
    wrap_ids: HashSet<EventId>,
    oldest: VecDeque<(String, EventId)>,
}

impl Inbox {
    pub fn new(owner: Keys, allowlist: HashSet<PublicKey>) -> Self {
        Self {
            owner,
            allowlist,
            message_ids: HashSet::new(),
            wrap_ids: HashSet::new(),
            oldest: VecDeque::new(),
        }
    }

    pub fn owner(&self) -> PublicKey {
        self.owner.public_key()
    }

    /// The caller supplies the current follow list; no social-plane access.
    pub fn set_allowlist(&mut self, allowlist: HashSet<PublicKey>) {
        self.allowlist = allowlist;
    }

    pub fn replay_len(&self) -> usize {
        self.oldest.len()
    }

    /// `now` is Unix seconds (production callers use `crate::util::unix_now`).
    /// Rejected input never consumes replay capacity.
    pub fn accept(&mut self, wrap: &Event, now: u64) -> std::result::Result<Accepted, Rejection> {
        // Authenticate even previously accepted event IDs: Event is mutable, so
        // an attacker could present altered content under a remembered ID.
        let opened = open(&self.owner, wrap)?;
        if !self.allowlist.contains(&opened.sender) {
            return Err(Rejection::SenderNotAllowed);
        }
        if now >= opened.message.expires_at() {
            return Err(Rejection::Expired);
        }
        if opened.message.sent_at().saturating_sub(now) > MAX_FUTURE_SKEW_SECS {
            return Err(Rejection::FutureMessage);
        }
        if self.message_ids.contains(opened.message.id()) || self.wrap_ids.contains(&wrap.id) {
            return Err(Rejection::Duplicate);
        }
        if self.oldest.len() >= REPLAY_CAPACITY
            && let Some((message_id, wrap_id)) = self.oldest.pop_front()
        {
            self.message_ids.remove(&message_id);
            self.wrap_ids.remove(&wrap_id);
        }
        let id = opened.message.id().to_owned();
        self.message_ids.insert(id.clone());
        self.wrap_ids.insert(wrap.id);
        self.oldest.push_back((id, wrap.id));
        Ok(Accepted {
            sender: opened.sender,
            message: opened.message,
        })
    }
}
