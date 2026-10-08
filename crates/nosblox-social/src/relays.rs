//! Relay URL and relay-list validation (task T2). Pure functions, no network.
#![allow(unused_variables)] // remove when implemented

use crate::{RelayEntry, Result};

/// Returns the normalized URL (lowercase scheme and host, no trailing slash on an
/// empty path, no userinfo/query/fragment). Accepts `wss://` only, plus
/// `ws://127.0.0.1`, `ws://localhost` and `ws://[::1]` (any port) when
/// `allow_loopback_ws`. Otherwise `INVALID_RELAY_URL`.
pub fn validate_relay_url(url: &str, allow_loopback_ws: bool) -> Result<String> {
    todo!("T2")
}

/// Normalizes each URL, merges duplicates (OR of read/write flags, first position
/// kept), drops entries with neither flag. `INVALID_RELAY_LIST` if the result is
/// empty, longer than MAX_RELAYS, or has no read relay or no write relay.
pub fn validate_relay_list(
    relays: &[RelayEntry],
    allow_loopback_ws: bool,
) -> Result<Vec<RelayEntry>> {
    todo!("T2")
}
