//! Relay URL and relay-list validation (task T2). Pure functions, no network.

use crate::{ErrorCode, MAX_RELAYS, RelayEntry, Result, SocialError};
use nostr::types::url::{self, Url};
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

/// [`mentions_private_relay`] for a publication sent to `public_urls`. A private
/// relay whose host is also a public URL's host is matched by its full URL only:
/// that host is already public, so naming it (for example in the public relay's
/// own tag) reveals nothing private. Other private relays keep the host check.
pub fn mentions_private_relay_beside(
    text: &str,
    private: &[RelayEntry],
    public_urls: &[&str],
) -> bool {
    // A private relay passed among the public URLs never makes its own host public.
    let is_private = |url: &str| {
        let parsed = Url::parse(url).ok();
        private.iter().any(|relay| {
            relay.url == url || (parsed.is_some() && Url::parse(&relay.url).ok() == parsed)
        })
    };
    let public_hosts: Vec<HostId> = public_urls
        .iter()
        .filter(|url| !is_private(url))
        .filter_map(|url| host_id(url))
        .collect();
    let (shared, exclusive): (Vec<RelayEntry>, Vec<RelayEntry>) = private
        .iter()
        .cloned()
        .partition(|relay| host_id(&relay.url).is_some_and(|host| public_hosts.contains(&host)));
    mentions_private_relay(text, &exclusive) || shared.iter().any(|relay| mentions_url(text, relay))
}

#[derive(PartialEq)]
enum HostId {
    Ip(IpAddr),
    Name(String),
}

fn host_id(url: &str) -> Option<HostId> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?.trim_matches(['[', ']']);
    Some(match host.parse::<IpAddr>() {
        Ok(ip) => HostId::Ip(unmap(ip)),
        Err(_) => HostId::Name(host.trim_end_matches('.').to_ascii_lowercase()),
    })
}

/// The relay's normalized URL appears in `text`, not merely as a prefix of a
/// longer port or host (`ws://h:5555` is not mentioned by `ws://h:55556`).
fn mentions_url(text: &str, relay: &RelayEntry) -> bool {
    let Ok(url) = Url::parse(&relay.url) else {
        return true;
    };
    let mut normalized = url.to_string();
    if url.path() == "/" {
        normalized.pop();
    }
    let lower = text.to_ascii_lowercase();
    let needle = normalized.to_ascii_lowercase();
    lower.match_indices(&needle).any(|(start, _)| {
        lower[start + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_')))
    })
}

/// Conservative text and parsed-IP comparison for outgoing owner content/tags.
/// The caller supplies the admitted private entries. Mapped IPv6 and IPv4 are
/// the same address here, without widening the D5 plaintext URL rules.
pub fn mentions_private_relay(text: &str, private: &[RelayEntry]) -> bool {
    if private.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let mut addresses = Vec::new();
    for relay in private {
        let Ok(url) = Url::parse(&relay.url) else {
            continue;
        };
        let Some(host) = url.host_str() else {
            continue;
        };
        let host = host.trim_matches(['[', ']']);
        let mut normalized = url.to_string();
        if url.path() == "/" {
            normalized.pop();
        }
        if lower.contains(&normalized.to_ascii_lowercase())
            || lower.contains(&host.to_ascii_lowercase())
        {
            return true;
        }
        if let Ok(ip) = host.parse::<IpAddr>() {
            addresses.push(unmap(ip));
        }
    }
    if addresses.is_empty() {
        return false;
    }
    // Runs cover bracketed and bare IPv6, including dotted mapped forms.
    // Never try arbitrary substrings of a long run: at most three bounded parses
    // per run keeps malformed/very long input linear in the text size.
    let matches_ip = |candidate: &str| {
        candidate.len() <= 45
            && candidate
                .parse::<IpAddr>()
                .is_ok_and(|ip| addresses.contains(&unmap(ip)))
    };
    for token in text.split(|c: char| !(c.is_ascii_hexdigit() || c == ':' || c == '.')) {
        let token = token.trim_matches('.');
        if matches_ip(token) {
            return true;
        }
        // A prose label such as "ip:" can abut an expanded address. Its colon
        // (and sometimes the label's final hex letters) belongs to this run.
        if let Some((_, host)) = token.split_once(':')
            && matches_ip(host)
        {
            return true;
        }
        // Also try an address followed by a port (or a prose colon). Bare
        // IPv6+port is ambiguous, so conservatively consider both readings.
        if let Some((host, _)) = token.rsplit_once(':')
            && matches_ip(host)
        {
            return true;
        }
    }
    // Numeric/dotted runs find IPv4 even when a port or hexadecimal prose
    // adjoins it; parsing rejects malformed addresses and punctuation is ignored.
    if text
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|token| matches_ip(token.trim_matches('.')))
    {
        return true;
    }
    // Other IPv4 spellings that URL parsers and inet_aton accept: decimal
    // (3232235786), hexadecimal (0xc0a8010a), octal (0300.0250.1.10), short
    // (192.168.266) and mixed parts. Compare the WHATWG host parse, the same
    // parser that normalizes relay URLs.
    let mut offset = 0;
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
        .any(|token| {
            let start = offset;
            offset += token.len()
                + text[start + token.len()..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            let parts = token.trim_matches('.');
            // Short all-decimal forms also look like versions and scores. Only
            // treat these as hosts after // or @, or immediately before :port.
            // Keep full addresses and hexadecimal/octal spellings conservative.
            let short_decimal = parts.split('.').count() <= 3
                && parts
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
            let before = &text[..start];
            let after = &text[start + token.len()..];
            let host_position = before.ends_with("//")
                || before.ends_with('@')
                || after
                    .strip_prefix(':')
                    .is_some_and(|port| port.as_bytes().first().is_some_and(u8::is_ascii_digit));
            (!short_decimal || host_position)
                && whatwg_ipv4(token).is_some_and(|ip| addresses.contains(&IpAddr::V4(ip)))
        })
}

/// The address WHATWG host parsing reads from `token`, if it is an IPv4
/// spelling. Only runs of one to four numeric parts (decimal, `0x` hex or
/// leading-zero octal, an optional final dot) are parsed, so each run costs at
/// most one bounded parse and DNS names are never parsed.
fn whatwg_ipv4(token: &str) -> Option<std::net::Ipv4Addr> {
    let token = token.trim_start_matches('.');
    let parts = token.strip_suffix('.').unwrap_or(token);
    let numeric = |part: &str| {
        let (digits, radix) = part
            .strip_prefix("0x")
            .or_else(|| part.strip_prefix("0X"))
            .map_or((part, 10), |hex| (hex, 16));
        !part.is_empty() && digits.chars().all(|c| c.is_digit(radix))
    };
    if parts.len() > 253 || parts.split('.').count() > 4 || !parts.split('.').all(numeric) {
        return None;
    }
    match Url::parse(&format!("ws://{parts}/")).ok()?.host()? {
        url::Host::Ipv4(ip) => Some(ip),
        _ => None,
    }
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(ip)),
        IpAddr::V4(_) => ip,
    }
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
            assert!(mentions_private_relay(text, &private));
        }
        assert!(!mentions_private_relay(
            "unrelated preserved content",
            &private
        ));
        assert!(!mentions_private_relay("visit PRIVATE.EXAMPLE.TEST", &[]));
        let private = [RelayEntry {
            private: true,
            ..RelayEntry::public("wss://[fe80::1]", true, true)
        }];
        assert!(mentions_private_relay("host FE80::1", &private));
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
