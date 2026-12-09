//! Private, typed NIP-59 signaling (schema v1, multiplayer-m3.md).
//!
//! The envelope, inbox and flow are pure. `SignalService` adds relay I/O and
//! `signal-state.json` persistence with its own client; nothing here reads or
//! writes social state. Callers supply the follow allowlist and relays. Only typed
//! signaling messages can be sealed; game traffic is excluded.

mod envelope;
mod flow;
mod inbox;
mod internet;
mod live;
mod message;
mod service;
mod store;

pub use envelope::{MAX_SEAL_JSON_BYTES, MAX_WRAP_CONTENT_CHARS, Opened, open, seal};
pub use inbox::{Accepted, Inbox, Rejection, ReplayEntry};
pub use internet::{
    BrokerEndpoint, GameJoinCode, InternetRole, InternetRoute, InternetSeat, SeatGrant,
    TurnCredentials,
};
pub use message::{Join, PresenceState, SessionDescriptor, SignalMessage};

pub use flow::{
    Compat, FlowError, HostedInvite, HostedInviteState, INVITE_CAPACITY, InstalledPackage,
    InviteBook, PendingRevocation, ReceivedInvite, ReceivedInviteState, Transition, compat, new_id,
};

pub const NOSBLOX_SIGNAL_KIND: u16 = 7470;
/// Live-only NIP-59 envelope for presence (S5.0).
pub const NOSBLOX_PRESENCE_KIND: u16 = 21059;
pub const MAX_SIGNAL_CONTENT_BYTES: usize = 8192;
pub const MAX_FUTURE_SKEW_SECS: u64 = 300;
pub const WRAP_TIMESTAMP_TWEAK_SECS: u64 = 172800;
/// D2: identical relay-visible lifetime for every stored message type.
pub const WRAP_EXPIRATION_SECS: u64 = 86_400 + 172_800;

pub const MAX_PRESENCE_TTL_SECS: u64 = 600;
/// A sent status expires after 3 minutes; the app refreshes it every minute, so
/// a closed or disconnected app shows offline within 3 minutes (D6).
pub const PRESENCE_SEND_TTL_SECS: u64 = 180;
pub const MAX_INVITE_TTL_SECS: u64 = 86400;
pub const MAX_INVITE_RESPONSE_TTL_SECS: u64 = 86400;
pub const MAX_SESSION_TTL_SECS: u64 = 43200;
pub const MAX_REVOKE_TTL_SECS: u64 = 86400;

/// Unexpired entries are never evicted; a full inbox refuses new messages.
pub const REPLAY_CAPACITY: usize = 1024;

pub use service::{
    ContactPresence, ContactPresenceState, InboxReport, MAX_INBOX_EVENTS_PER_SYNC,
    MAX_PRESENCE_RECIPIENTS, PresenceRelay, PresenceReport, SendReport, SignalConfig,
    SignalService,
};
pub use store::{
    MAX_RECEIVED_MESSAGES, MAX_SENT_RECORDS, SIGNAL_STATE_FILE, SentRecord, StoredMessage,
};
