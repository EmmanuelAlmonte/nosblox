//! Nostr identity, friends and private signaling for nosblox.
//!
//! Design: `docs/design/social-m2.md`. The secret key never leaves this crate
//! except as a NIP-49 `ncryptsec` backup the user asked for. Callers get typed
//! operations only; there is no "sign arbitrary event" entry point.

pub mod auth;
pub mod error;
pub mod identity;
pub mod relays;
pub mod remote;
pub mod service;
pub mod signal;
pub mod signer;
pub mod snapshot;
mod transport;
pub mod types;
pub mod util;

pub use auth::{AuthOutcome, AuthRecord, RelayAuthReport};
pub use error::{ErrorCode, SocialError};
pub use identity::{IdentityStore, SecretProtector};
pub use service::SocialService;
pub use types::*;

pub type Result<T> = std::result::Result<T, SocialError>;

pub use signal::{
    ContactPresence, ContactPresenceState, InboxReport, PresenceReport, SendReport, SentRecord,
    SignalConfig, SignalService, StoredMessage,
};
