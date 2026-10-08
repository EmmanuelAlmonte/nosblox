//! NIP-46 connection setup (task S1). Contract fixed by the coordinator.
#![allow(unused_variables, dead_code)] // remove when implemented

use crate::{RemoteIdentity, Result, SocialConfig};
use nostr_connect::client::NostrConnect;
use std::sync::Arc;

/// Receives approval URLs (`auth_url`) the signer asks the player to open.
/// Implementations must not open the URL themselves; they only surface it.
pub trait AuthUrlSink: Send + Sync {
    fn auth_url(&self, url: String);
}

/// Parses `uri` (trimmed; `bunker://` only, else `INVALID_SIGNER_URI`), validates
/// its relays with `relays::validate_relay_url(url, config.allow_loopback_ws)`
/// (1..=MAX_SIGNER_RELAYS valid relays, else `INVALID_SIGNER_URI`), generates
/// fresh client keys, connects with `config.signer_timeout`, forwards https `auth_url`s
/// to `auth` (others are dropped), and asks the signer for the user's public key.
/// Errors: timeout/unreachable → `REMOTE_SIGNER_UNREACHABLE`; refusal →
/// `REMOTE_SIGNER_REJECTED`. The connect secret is never stored or logged.
pub async fn connect(
    uri: &str,
    config: &SocialConfig,
    auth: Option<Arc<dyn AuthUrlSink>>,
) -> Result<RemoteIdentity> {
    todo!("S1")
}

/// Builds a client for an already-connected signer (no connect secret), sets the
/// stored user key only after the signer confirms it: the first call to
/// `get_public_key` must equal `remote.user`, else `REMOTE_SIGNER_MISMATCH`.
pub fn session(
    remote: &RemoteIdentity,
    config: &SocialConfig,
    auth: Option<Arc<dyn AuthUrlSink>>,
) -> Result<NostrConnect> {
    todo!("S1")
}
