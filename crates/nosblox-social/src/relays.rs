//! Relay URL and relay-list validation (task T2). Pure functions, no network.

use crate::{ErrorCode, MAX_RELAYS, RelayEntry, Result, SocialError};
use nostr::types::url::Url;
use std::net::IpAddr;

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
    let (scheme, rest) = input.split_once("://").ok_or_else(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Validate spelling before WHATWG normalization can discard controls or
    // decode host escapes. Paths may still contain URL-encoded characters.
    if !(scheme.eq_ignore_ascii_case("ws") || scheme.eq_ignore_ascii_case("wss"))
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\u{feff}')
        || authority.contains(['%', '\\'])
    {
        return Err(invalid());
    }
    let parsed = Url::parse(input).map_err(|_| invalid())?;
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

/// Preserved kind-10002 content is never rewritten to hide a private address.
pub(crate) fn validate_relay_list_content(
    content: &str,
    private_relays: &[RelayEntry],
) -> Result<()> {
    let text = content.to_ascii_lowercase();
    for relay in private_relays {
        let url = Url::parse(&relay.url).map_err(|_| {
            SocialError::new(
                ErrorCode::InvalidRelayList,
                "The private relay URL is invalid.",
            )
        })?;
        let mentions_host = url
            .host_str()
            .is_some_and(|host| text.contains(&host.trim_matches(['[', ']']).to_ascii_lowercase()));
        if mentions_host || text.contains(&relay.url.to_ascii_lowercase()) {
            return Err(SocialError::new(
                ErrorCode::InvalidRelayList,
                "Your published relay list contains text that mentions a private relay, so it was not published. Remove that text with another Nostr app, or mark the relay public.",
            ));
        }
    }
    Ok(())
}

/// Entry-level D5 exception. URL-only validation intentionally remains strict.
/// LAN plaintext requires both local-only and per-relay confirmation flags.
pub fn validate_relay_entry(relay: &RelayEntry, allow_loopback_ws: bool) -> Result<String> {
    let original = validate_relay_url(&relay.url, allow_loopback_ws);
    if original.is_ok() || !relay.private || !relay.plaintext_confirmed {
        return original;
    }
    let input = relay.url.trim();
    let Some((scheme, rest)) = input.split_once("://") else {
        return original;
    };
    if !scheme.eq_ignore_ascii_case("ws") {
        return original;
    }
    // Validate the unchanged authority/path under the existing secure URL rules.
    // Parse the raw host as well: URL parsers can normalize non-literal IPv4 forms.
    validate_relay_url(&format!("wss://{rest}"), false)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split_once(']').map(|(host, _)| host)
    } else {
        authority.split(':').next()
    };
    let lan = match host.and_then(|host| host.parse::<IpAddr>().ok()) {
        Some(IpAddr::V4(ip)) => {
            let [a, b, _, _] = ip.octets();
            a == 10
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 168)
                || (a == 169 && b == 254)
        }
        Some(IpAddr::V6(ip)) => ip.segments()[0] & 0xffc0 == 0xfe80,
        None => false,
    };
    if !lan {
        return original;
    }
    // The secure validation above already checked all syntax and URL exclusions.
    let parsed = Url::parse(input).map_err(|_| {
        SocialError::new(
            ErrorCode::InvalidRelayUrl,
            "Enter a secure relay URL (wss://).",
        )
    })?;
    let mut normalized = parsed.to_string();
    if parsed.path() == "/" {
        normalized.pop();
    }
    Ok(normalized)
}

/// Normalizes each URL, merges duplicates (OR of all flags, first position
/// kept), drops entries with neither flag. `INVALID_RELAY_LIST` if the result is
/// empty, longer than MAX_RELAYS, or has no read relay or no write relay.
pub fn validate_relay_list(
    relays: &[RelayEntry],
    allow_loopback_ws: bool,
) -> Result<Vec<RelayEntry>> {
    let mut result: Vec<RelayEntry> = Vec::new();
    for relay in relays {
        let url = validate_relay_entry(relay, allow_loopback_ws)?;
        if !relay.read && !relay.write {
            continue;
        }
        if let Some(existing) = result.iter_mut().find(|r| r.url == url) {
            existing.read |= relay.read;
            existing.write |= relay.write;
            existing.private |= relay.private;
            existing.plaintext_confirmed |= relay.plaintext_confirmed;
            validate_relay_entry(existing, allow_loopback_ws)?;
        } else {
            result.push(RelayEntry {
                url,
                read: relay.read,
                write: relay.write,
                private: relay.private,
                plaintext_confirmed: relay.plaintext_confirmed,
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
    fn preserved_content_refuses_private_host_substrings_case_insensitively() {
        let private = [RelayEntry {
            private: true,
            ..RelayEntry::public("wss://private.example.test/a", true, true)
        }];
        for text in [
            "visit PRIVATE.EXAMPLE.TEST",
            "prefixprivate.example.testsuffix",
            "WSS://PRIVATE.EXAMPLE.TEST/A",
        ] {
            assert_eq!(
                validate_relay_list_content(text, &private)
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidRelayList
            );
        }
        assert!(validate_relay_list_content("unrelated preserved content", &private).is_ok());
        assert!(validate_relay_list_content("visit PRIVATE.EXAMPLE.TEST", &[]).is_ok());
        let private = [RelayEntry {
            private: true,
            ..RelayEntry::public("wss://[fe80::1]", true, true)
        }];
        assert!(validate_relay_list_content("host FE80::1", &private).is_err());
    }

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
        let entry = |url: &str, read, write| RelayEntry::public(url, read, write);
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
