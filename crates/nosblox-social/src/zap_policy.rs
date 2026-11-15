//! URL, host name and address policy for LNURL requests
//! (docs/design/verification-and-tips.md 3.3, row ZT1).
//!
//! Every URL nosblox requests for a tip is chosen by someone else: the
//! recipient's profile or the recipient's provider. This module decides,
//! offline, which of them may be requested at all, and which resolved
//! addresses may be connected to. It does no I/O.

use crate::{ErrorCode, Result, SocialError};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// A `lud16` pay URL, a decoded `lud06` and a provider `callback` are each at
/// most this long.
pub const MAX_URL_BYTES: usize = 2_048;
/// A callback with the query nosblox appends (the percent-encoded zap request)
/// is longer than `MAX_URL_BYTES`; this bounds the request line.
pub const MAX_REQUEST_TARGET_BYTES: usize = 16 * 1024;
pub const MAX_HOST_BYTES: usize = 253;
const MAX_LABEL_BYTES: usize = 63;
/// A name that is one of these, or ends in a dot plus one of these, is refused.
const REFUSED_SUFFIXES: [&str; 6] = [
    "local",
    "localhost",
    "internal",
    "lan",
    "home.arpa",
    "onion",
];

fn refused() -> SocialError {
    SocialError::new(
        ErrorCode::ZapHostRefused,
        "nosblox will not contact that Lightning provider address.",
    )
}

/// An `https` URL that passed the policy. It is parsed once: `host` is the
/// only name resolved, validated, connected to and used as the TLS server
/// name, and `target` is the only request target sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZapUrl {
    url: String,
    host: String,
    target: String,
}

impl ZapUrl {
    /// Scheme `https` only, written in lower case. No userinfo, no fragment.
    /// Port absent or 443. Visible ASCII only, so the request line cannot be
    /// split. Every refusal is `ZAP_HOST_REFUSED`.
    pub fn parse(input: &str) -> Result<Self> {
        if input.len() > MAX_URL_BYTES || !input.bytes().all(url_byte) {
            return Err(refused());
        }
        let rest = input.strip_prefix("https://").ok_or_else(refused)?;
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let name = match authority.rsplit_once(':') {
            Some((name, "443")) => name,
            Some(_) => return Err(refused()),
            None => authority,
        };
        let host = validate_host(name)?;
        let target = match tail.as_bytes().first() {
            None => "/".to_owned(),
            Some(b'?') => format!("/{tail}"),
            Some(_) => tail.to_owned(),
        };
        Ok(Self {
            url: input.to_owned(),
            host,
            target,
        })
    }

    /// The exact text that was parsed. The `lnurl` value is made from it.
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// Lower case, no trailing dot.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Path and query, starting with `/`.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Appends query parameters nosblox builds itself (LUD-06 step 5): `?`
    /// when the URL has no query, `&` when it has. Every byte of a value
    /// outside the unreserved set is percent-encoded. Names are fixed ASCII
    /// words chosen by the caller. The host never changes, and the result is
    /// not parsed again.
    pub fn with_query(&self, parameters: &[(&str, &str)]) -> Result<Self> {
        let mut target = self.target.clone();
        for (name, value) in parameters {
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase()) {
                return Err(SocialError::new(
                    ErrorCode::Internal,
                    "The tip request could not be built.",
                ));
            }
            target.push(if target.contains('?') { '&' } else { '?' });
            target.push_str(name);
            target.push('=');
            target.push_str(&percent_encode(value));
        }
        if target.len() > MAX_REQUEST_TARGET_BYTES {
            return Err(SocialError::new(
                ErrorCode::ZapProviderInvalid,
                "The Lightning provider's address is too long to use.",
            ));
        }
        Ok(Self {
            url: format!("https://{}{}", self.host, target),
            host: self.host.clone(),
            target,
        })
    }
}

/// The characters RFC 3986 allows in a URL, minus `#` (no fragment), `[` and
/// `]` (IP literals) and `@` in the authority (checked by the host rule).
/// Space, control bytes, quotes, `<>\^`{|}` and every non-ASCII byte are out.
fn url_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~%!$&'()*+,;=:@/?".contains(&byte)
}

/// Percent-encodes every byte outside the unreserved set
/// (`A-Z a-z 0-9 - . _ ~`).
pub fn percent_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

/// Returns the name lower-cased with one trailing dot removed, or
/// `ZAP_HOST_REFUSED`. A DNS name only: at most 253 bytes, at least two
/// labels, each 1 to 63 ASCII letters, digits and hyphens with no hyphen at
/// either end; the last label starts with a letter (so it is never all
/// digits and never a number an address parser would accept). No IP literal,
/// no `localhost`, and none of the local or special-use suffixes.
pub fn validate_host(name: &str) -> Result<String> {
    let lower = name.to_ascii_lowercase();
    let name = lower.strip_suffix('.').unwrap_or(&lower);
    if name.is_empty() || name.len() > MAX_HOST_BYTES {
        return Err(refused());
    }
    let labels: Vec<&str> = name.split('.').collect();
    if labels.len() < 2 {
        return Err(refused());
    }
    for label in &labels {
        let bytes = label.as_bytes();
        if bytes.is_empty()
            || bytes.len() > MAX_LABEL_BYTES
            || !bytes
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
            || bytes.first() == Some(&b'-')
            || bytes.last() == Some(&b'-')
        {
            return Err(refused());
        }
    }
    let last = labels[labels.len() - 1].as_bytes();
    if !last.first().is_some_and(u8::is_ascii_lowercase) {
        return Err(refused());
    }
    for suffix in REFUSED_SUFFIXES {
        if name == suffix
            || name
                .strip_suffix(suffix)
                .is_some_and(|head| head.ends_with('.'))
        {
            return Err(refused());
        }
    }
    Ok(name.to_owned())
}

/// Public unicast only. IPv4 is a refusal list; IPv6 is an allowlist.
pub fn is_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let refused = a == 0 // 0.0.0.0/8, the unspecified address included
        || a == 10 // RFC 1918
        || (a == 100 && (b & 0xc0) == 64) // CGNAT 100.64.0.0/10
        || a == 127 // loopback
        || (a == 169 && b == 254) // link-local
        || (a == 172 && (b & 0xf0) == 16) // RFC 1918
        || (a == 192 && b == 0 && c == 0) // 192.0.0.0/24
        || (a == 192 && b == 0 && c == 2) // 192.0.2.0/24
        || (a == 192 && b == 168) // RFC 1918
        || (a == 198 && (b & 0xfe) == 18) // 198.18.0.0/15
        || (a == 198 && b == 51 && c == 100) // 198.51.100.0/24
        || (a == 203 && b == 0 && c == 113) // 203.0.113.0/24
        || a >= 224; // multicast, 240.0.0.0/4 and broadcast
    !refused
}

fn public_v6(address: Ipv6Addr) -> bool {
    let segments = address.segments();
    let (first, second) = (segments[0], segments[1]);
    // Inside 2000::/3 ...
    (first & 0xe000) == 0x2000
        // ... and outside 2001::/23, 2001:db8::/32 and 2002::/16.
        && !(first == 0x2001 && second < 0x0200)
        && !(first == 0x2001 && second == 0x0db8)
        && first != 0x2002
}

/// Refuses unless **every** resolved address is public unicast, so a name
/// that resolves to one public and one private address is refused as a
/// whole. No address at all is `ZAP_PROVIDER_UNREACHABLE` (DNS).
pub fn check_addresses(addresses: &[IpAddr]) -> Result<()> {
    if addresses.is_empty() {
        return Err(SocialError::new(
            ErrorCode::ZapProviderUnreachable,
            "The Lightning provider could not be reached.",
        ));
    }
    if addresses.iter().all(|address| is_public_address(*address)) {
        Ok(())
    } else {
        Err(refused())
    }
}
