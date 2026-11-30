//! Nostr identity, friends and private signaling for nosblox.
//!
//! Design: `docs/design/social-m2.md`. The secret key never leaves this crate
//! except as a NIP-49 `ncryptsec` backup the user asked for. Callers get typed
//! operations only; there is no "sign arbitrary event" entry point.

pub mod auth;
mod busy;
/// Diagnostics records (docs/design/diagnostics.md); `with_op` tags a caller's work.
pub mod diag;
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
// Zap tips (docs/design/verification-and-tips.md section 3). `zap` is the
// flow on the service (one session per open tip); `zap_*` are its building
// blocks.
pub mod zap;
pub mod zap_history;
pub mod zap_http;
pub mod zap_invoice;
#[cfg(feature = "zap-lab")]
pub mod zap_lab;
pub mod zap_lnurl;
pub mod zap_policy;
pub mod zap_receipt;
pub mod zap_request;
pub mod zap_split;

pub use auth::{AuthOutcome, AuthRecord, RelayAuthReport};
#[doc(hidden)]
pub use busy::set_backoff_base_for_tests;
pub use error::{ErrorCode, SocialError};
pub use identity::{IdentityStore, SecretProtector};
pub use service::SocialService;
pub use types::*;

pub type Result<T> = std::result::Result<T, SocialError>;

pub use signal::{
    ContactPresence, ContactPresenceState, InboxReport, PresenceRelay, PresenceReport, SendReport,
    SentRecord, SignalConfig, SignalService, StoredMessage,
};
