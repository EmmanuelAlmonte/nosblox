//! Relay URL and relay-list validation (task T2). Pure functions, no network.

use crate::{ErrorCode, MAX_RELAYS, RelayEntry, Result, SocialError};
use nostr::types::url::Url;

/// Returns the normalized URL (lowercase scheme and host, no trailing slash on an
/// empty path, no userinfo/query/fragment). Accepts `wss://` only, plus
/// `ws://127.0.0.1`, `ws://localhost` and `ws://[::1]` (any port) when
/// `allow_loopback_ws`. Otherwise `INVALID_RELAY_URL`.
pub fn validate_relay_url(url: &str, allow_loopback_ws: bool) -> Result<String> {
    let invalid = || {
        SocialError::new(
            ErrorCode::InvalidRelayUrl,
            "Enter a secure relay URL (wss://).",
        )
    };
    let input = url.trim();
    let parsed = Url::parse(input).map_err(|_| invalid())?;
    let authority = input
        .split_once("://")
        .ok_or_else(invalid)?
        .1
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let raw_host = if authority.starts_with('[') {
        authority
            .split_once(']')
            .map(|(host, _)| format!("{host}]"))
    } else {
        Some(
            authority
                .split(':')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase(),
        )
    };
    if authority.is_empty()
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || authority.contains('@')
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !(parsed.scheme() == "wss"
            || (parsed.scheme() == "ws"
                && allow_loopback_ws
                && matches!(
                    raw_host.as_deref(),
                    Some("127.0.0.1" | "localhost" | "[::1]")
                )))
    {
        return Err(invalid());
    }
    let mut normalized = parsed.to_string();
    if parsed.path() == "/" {
        normalized.pop();
    }
    Ok(normalized)
}

/// Normalizes each URL, merges duplicates (OR of read/write flags, first position
/// kept), drops entries with neither flag. `INVALID_RELAY_LIST` if the result is
/// empty, longer than MAX_RELAYS, or has no read relay or no write relay.
pub fn validate_relay_list(
    relays: &[RelayEntry],
    allow_loopback_ws: bool,
) -> Result<Vec<RelayEntry>> {
    let mut result: Vec<RelayEntry> = Vec::new();
    for relay in relays {
        let url = validate_relay_url(&relay.url, allow_loopback_ws)?;
        if !relay.read && !relay.write {
            continue;
        }
        if let Some(existing) = result.iter_mut().find(|r| r.url == url) {
            existing.read |= relay.read;
            existing.write |= relay.write;
        } else {
            result.push(RelayEntry {
                url,
                read: relay.read,
                write: relay.write,
            });
        }
    }
    if result.is_empty()
        || result.len() > MAX_RELAYS
        || !result.iter().any(|r| r.read)
        || !result.iter().any(|r| r.write)
    {
        return Err(SocialError::new(
            ErrorCode::InvalidRelayList,
            "Choose up to 16 relays, including a read relay and a write relay.",
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_table() {
        for (input, expected) in [
            ("wss://example.com", "wss://example.com"),
            (" WSS://EXAMPLE.COM:443/ ", "wss://example.com"),
            ("wss://example.com/path/", "wss://example.com/path/"),
        ] {
            assert_eq!(validate_relay_url(input, false).unwrap(), expected);
        }
        for input in ["ws://127.0.0.1:8080/", "ws://localhost", "ws://[::1]:99"] {
            assert!(validate_relay_url(input, true).is_ok());
            assert!(validate_relay_url(input, false).is_err());
        }
        for input in [
            "",
            "wss://",
            "wss:///example.com",
            "https://example.com",
            "ws://example.com",
            "ws://127.0.0.2",
            "ws://127.1",
            "wss://u@example.com",
            "wss://@example.com",
            "wss://example.com?",
            "wss://example.com#x",
        ] {
            assert_eq!(
                validate_relay_url(input, true).unwrap_err().code,
                ErrorCode::InvalidRelayUrl
            );
        }
    }

    #[test]
    fn list_validation() {
        let entry = |url: &str, read, write| RelayEntry {
            url: url.into(),
            read,
            write,
        };
        let merged = validate_relay_list(
            &[
                entry("wss://A/", true, false),
                entry("wss://b", false, false),
                entry("wss://a", false, true),
                entry("wss://c", true, true),
            ],
            false,
        )
        .unwrap();
        assert_eq!(
            merged,
            vec![entry("wss://a", true, true), entry("wss://c", true, true)]
        );
        for list in [
            vec![],
            vec![entry("wss://a", true, false)],
            vec![entry("wss://a", false, true)],
            vec![entry("wss://a", false, false)],
            (0..17)
                .map(|i| entry(&format!("wss://r{i}.example"), true, true))
                .collect(),
        ] {
            assert_eq!(
                validate_relay_list(&list, false).unwrap_err().code,
                ErrorCode::InvalidRelayList
            );
        }
    }
}
