use super::{MAX_FUTURE_SKEW_SECS, Opened, REPLAY_CAPACITY, SignalMessage, open};
use nostr::event::{Event, EventId};
use nostr::key::{Keys, PublicKey};
use std::collections::HashSet;
use std::fmt;

/// Typed incoming outcomes. `NotForUs` means ignore an unrelated event kind.
/// Decryption/authentication failures share one outcome to avoid an oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    TamperedWrap,
    NotForUs,
    OversizeWrap,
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
    ReplayCapacity,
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
            Self::OversizeWrap => (
                "SIGNAL_OVERSIZE_WRAP",
                "The signaling envelope exceeds its size or outer tag limits.",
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
            Self::ReplayCapacity => (
                "SIGNAL_REPLAY_CAPACITY",
                "The inbox replay history is full of unexpired messages.",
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

/// Replay state for S2 to persist separately from social state. Keep the whole
/// entry until expires_at, including entries from no-longer-followed senders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayEntry {
    pub sender: PublicKey,
    pub message_id: String,
    pub wrap_id: EventId,
    pub expires_at: u64,
}

/// In-memory policy only. No key-formatting Debug implementation, social state,
/// disk reads/writes, networking or implicit clock reads.
pub struct Inbox {
    owner: Keys,
    allowlist: HashSet<PublicKey>,
    message_ids: HashSet<(PublicKey, String)>,
    wrap_ids: HashSet<EventId>,
    replay: Vec<ReplayEntry>,
}

impl Inbox {
    pub fn new(owner: Keys, allowlist: HashSet<PublicKey>) -> Self {
        Self {
            owner,
            allowlist,
            message_ids: HashSet::new(),
            wrap_ids: HashSet::new(),
            replay: Vec::new(),
        }
    }

    /// Restore saved replay state without dropping any entry. Oversized or
    /// ambiguous snapshots are refused; expiry is pruned at the next accept.
    pub fn with_replay_entries(
        owner: Keys,
        allowlist: HashSet<PublicKey>,
        entries: Vec<ReplayEntry>,
    ) -> std::result::Result<Self, Rejection> {
        if entries.len() > REPLAY_CAPACITY {
            return Err(Rejection::ReplayCapacity);
        }
        let mut inbox = Self::new(owner, allowlist);
        for entry in entries {
            if !inbox
                .message_ids
                .insert((entry.sender, entry.message_id.clone()))
                || !inbox.wrap_ids.insert(entry.wrap_id)
            {
                return Err(Rejection::Duplicate);
            }
            inbox.replay.push(entry);
        }
        Ok(inbox)
    }

    pub fn owner(&self) -> PublicKey {
        self.owner.public_key()
    }

    /// The caller supplies the current follow list; no social-plane access.
    pub fn set_allowlist(&mut self, allowlist: HashSet<PublicKey>) {
        self.allowlist = allowlist;
    }

    pub fn replay_len(&self) -> usize {
        self.replay.len()
    }

    /// A snapshot for persistence. Entries expire only when accept receives a
    /// caller-supplied clock; reading this snapshot never reads the system clock.
    pub fn replay_entries(&self) -> Vec<ReplayEntry> {
        self.replay.clone()
    }

    fn prune_expired(&mut self, now: u64) {
        self.replay.retain(|entry| {
            if now >= entry.expires_at {
                self.message_ids
                    .remove(&(entry.sender, entry.message_id.clone()));
                self.wrap_ids.remove(&entry.wrap_id);
                false
            } else {
                true
            }
        });
    }

    /// Release an accepted message whose effect could not be applied for a
    /// temporary reason, so the same wrap is accepted again later.
    pub(super) fn forget(&mut self, sender: &PublicKey, message_id: &str) {
        self.replay.retain(|entry| {
            if entry.sender == *sender && entry.message_id == message_id {
                self.message_ids
                    .remove(&(entry.sender, entry.message_id.clone()));
                self.wrap_ids.remove(&entry.wrap_id);
                false
            } else {
                true
            }
        });
    }

    /// `now` is Unix seconds (production callers use `crate::util::unix_now`).
    /// Rejected input never consumes replay capacity.
    pub fn accept(&mut self, wrap: &Event, now: u64) -> std::result::Result<Accepted, Rejection> {
        self.prune_expired(now);
        // Authenticate even previously accepted event IDs: Event is mutable, so
        // an attacker could present altered content under a remembered ID.
        let opened = open(&self.owner, wrap)?;
        self.accept_opened(wrap.id, opened, now)
    }

    /// `accept`, also returning the sender and message of a wrap that opened
    /// but was refused (diagnostics only: who sent what, and why it was not
    /// taken). Opens the wrap once, like `accept`.
    pub(crate) fn accept_traced(
        &mut self,
        wrap: &Event,
        now: u64,
    ) -> (
        std::result::Result<Accepted, Rejection>,
        Option<(PublicKey, SignalMessage)>,
    ) {
        self.prune_expired(now);
        let opened = match open(&self.owner, wrap) {
            Ok(opened) => opened,
            Err(rejection) => return (Err(rejection), None),
        };
        let peek = (opened.sender, opened.message.clone());
        match self.accept_opened(wrap.id, opened, now) {
            Ok(accepted) => (Ok(accepted), None),
            Err(rejection) => (Err(rejection), Some(peek)),
        }
    }

    /// The sender, expiry and clock checks of `accept_opened`, without touching
    /// replay state. Live presence keeps its own per-sender replay state.
    pub(super) fn check_opened(
        &self,
        opened: &Opened,
        now: u64,
    ) -> std::result::Result<(), Rejection> {
        if !self.allowlist.contains(&opened.sender) {
            return Err(Rejection::SenderNotAllowed);
        }
        if now >= opened.message.expires_at() {
            return Err(Rejection::Expired);
        }
        if opened.message.sent_at().saturating_sub(now) > MAX_FUTURE_SKEW_SECS {
            return Err(Rejection::FutureMessage);
        }
        if matches!(opened.message, SignalMessage::Presence { .. })
            && now.saturating_sub(opened.message.sent_at()) > MAX_FUTURE_SKEW_SECS
        {
            return Err(Rejection::Expired);
        }
        Ok(())
    }

    /// Never call this with an unauthenticated rumor.
    fn accept_opened(
        &mut self,
        wrap_id: EventId,
        opened: Opened,
        now: u64,
    ) -> std::result::Result<Accepted, Rejection> {
        self.prune_expired(now);
        self.check_opened(&opened, now)?;
        let message_key = (opened.sender, opened.message.id().to_owned());
        if self.message_ids.contains(&message_key) || self.wrap_ids.contains(&wrap_id) {
            return Err(Rejection::Duplicate);
        }
        if self.replay.len() >= REPLAY_CAPACITY {
            return Err(Rejection::ReplayCapacity);
        }
        self.replay.push(ReplayEntry {
            sender: opened.sender,
            message_id: message_key.1.clone(),
            wrap_id,
            expires_at: opened.message.expires_at(),
        });
        self.message_ids.insert(message_key);
        self.wrap_ids.insert(wrap_id);
        Ok(Accepted {
            sender: opened.sender,
            message: opened.message,
        })
    }
}
