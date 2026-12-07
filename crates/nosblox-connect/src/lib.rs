//! Candidates and reachability checks for the host game's own networking.
//!
//! This connectivity plane never forwards, relays, proxies, or inspects game
//! bytes. It never touches Nostr keys or relays, and never calls external or
//! public services (including STUN or public-IP lookups). It depends only on
//! std. Routing lookups send no packets; TCP probes only connect and close.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// Address categories used to admit and describe candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressScope {
    Loopback,
    Private,
    SharedCgnat,
    LinkLocal,
    Public,
    Unusable,
}

/// Classify explicit address ranges, without resolving names or doing I/O.
///
/// IPv4-mapped IPv6 addresses inherit the embedded IPv4 scope, so mapping an
/// unusable IPv4 address cannot bypass admission. Broadcast means the IPv4
/// limited broadcast address; subnet-directed broadcasts need a subnet mask
/// and cannot be identified from an IP alone. `Public` is the remaining
/// category, not a promise that the address is globally routable.
pub fn classify(ip: IpAddr) -> AddressScope {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, d] = ip.octets();
            if [a, b, c, d] == [0, 0, 0, 0]
                || [a, b, c, d] == [255, 255, 255, 255]
                || (224..=239).contains(&a)
                || [a, b, c] == [192, 0, 2]
                || [a, b, c] == [198, 51, 100]
                || [a, b, c] == [203, 0, 113]
            {
                AddressScope::Unusable
            } else if a == 127 {
                AddressScope::Loopback
            } else if a == 10 || (a == 172 && (16..=31).contains(&b)) || [a, b] == [192, 168] {
                AddressScope::Private
            } else if a == 100 && (64..=127).contains(&b) {
                AddressScope::SharedCgnat
            } else if [a, b] == [169, 254] {
                AddressScope::LinkLocal
            } else {
                AddressScope::Public
            }
        }
        IpAddr::V6(ip) => {
            if let Some(ipv4) = ip.to_ipv4_mapped() {
                return classify(IpAddr::V4(ipv4));
            }
            let segments = ip.segments();
            if segments == [0; 8]
                || segments[0] & 0xff00 == 0xff00
                || segments[..2] == [0x2001, 0x0db8]
            {
                AddressScope::Unusable
            } else if segments == [0, 0, 0, 0, 0, 0, 0, 1] {
                AddressScope::Loopback
            } else if segments[0] & 0xfe00 == 0xfc00 {
                AddressScope::Private
            } else if segments[0] & 0xffc0 == 0xfe80 {
                AddressScope::LinkLocal
            } else {
                AddressScope::Public
            }
        }
    }
}

/// How an address candidate was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateSource {
    RoutingLookup,
    UserEntered,
}

/// An endpoint of the game's networking, never a nosblox forwarding endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub addr: SocketAddr,
    pub scope: AddressScope,
    pub source: CandidateSource,
}

/// An off-link documentation address (TEST-NET-1, RFC 5737). No LAN or VPN
/// route covers it, so the default route picks the IPv4 source address; a
/// split-tunnel VPN that routes only 10/8 cannot claim the lookup.
const IPV4_ROUTE_TARGET: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

/// Look up LAN candidates locally, without sending packets.
///
/// Each family may fail independently. Only private, shared-CGNAT, and
/// link-local addresses are returned, with the supplied game port.
pub fn lan_candidates(port: u16) -> Vec<Candidate> {
    // A routing lookup finds the primary outbound interface per family only,
    // not every interface. UDP connect selects a route and sends no packets.
    let routes = [
        (
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            SocketAddr::from((IPV4_ROUTE_TARGET, 9)),
        ),
        (
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
            SocketAddr::from((Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1), 9)),
        ),
    ];
    let mut candidates = Vec::new();
    for (bind, destination) in routes {
        if let Some(candidate) = routing_candidate(bind, destination, port)
            && !candidates
                .iter()
                .any(|existing: &Candidate| existing.addr == candidate.addr)
        {
            candidates.push(candidate);
        }
    }
    candidates
}

fn routing_candidate(bind: SocketAddr, destination: SocketAddr, port: u16) -> Option<Candidate> {
    let socket = UdpSocket::bind(bind).ok()?;
    socket.connect(destination).ok()?;
    let mut addr = socket.local_addr().ok()?;
    // A full-tunnel VPN owns the default route: its point-to-point address is
    // private too, but no other PC on the LAN can reach it (LX9, 2026-11-30: a Mac
    // with an IPsec VPN hosted at 10.99.0.147 instead of its Wi-Fi 10.0.0.118).
    // Use the broadcast LAN interface's private IPv4 instead.
    if let IpAddr::V4(ip) = addr.ip()
        && let Some(lan) = interfaces::lan_instead_of_tunnel(ip)
    {
        addr.set_ip(IpAddr::V4(lan));
    }
    let scope = classify(addr.ip());
    if !matches!(
        scope,
        AddressScope::Private | AddressScope::SharedCgnat | AddressScope::LinkLocal
    ) {
        return None;
    }
    addr.set_port(port);
    Some(Candidate {
        addr,
        scope,
        source: CandidateSource::RoutingLookup,
    })
}

mod interfaces {
    use super::{AddressScope, classify};
    use std::net::{IpAddr, Ipv4Addr};

    /// When `routed` sits on a point-to-point (tunnel) interface, the private IPv4
    /// of the first up, running, broadcast, non-loopback interface (by name), if
    /// any. `None` keeps the routed address.
    #[cfg(unix)]
    #[allow(unsafe_code)]
    pub(super) fn lan_instead_of_tunnel(routed: Ipv4Addr) -> Option<Ipv4Addr> {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `list` with a linked list we free below; every
        // pointer is read only while the list is alive.
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return None;
        }
        let mut entries = vec![];
        let mut cursor = list;
        while !cursor.is_null() {
            // SAFETY: `cursor` is a node of the list returned above.
            let entry = unsafe { &*cursor };
            cursor = entry.ifa_next;
            if entry.ifa_addr.is_null() {
                continue;
            }
            // SAFETY: ifa_addr is non-null and points at a sockaddr.
            let family = unsafe { (*entry.ifa_addr).sa_family } as i32;
            if family != libc::AF_INET {
                continue;
            }
            // SAFETY: AF_INET means the sockaddr is a sockaddr_in.
            let sin = unsafe { &*(entry.ifa_addr as *const libc::sockaddr_in) };
            let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
            // SAFETY: ifa_name is a NUL-terminated C string owned by the list.
            let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }
                .to_string_lossy()
                .into_owned();
            entries.push((name, entry.ifa_flags, ip));
        }
        // SAFETY: frees the list getifaddrs allocated; no pointer outlives it.
        unsafe { libc::freeifaddrs(list) };
        choose(routed, &entries)
    }

    #[cfg(not(unix))]
    pub(super) fn lan_instead_of_tunnel(_routed: Ipv4Addr) -> Option<Ipv4Addr> {
        None
    }

    /// The pure rule behind [`lan_instead_of_tunnel`] (`flags` are `IFF_*` bits).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn choose(
        routed: Ipv4Addr,
        entries: &[(String, u32, Ipv4Addr)],
    ) -> Option<Ipv4Addr> {
        const UP: u32 = 0x1;
        const BROADCAST: u32 = 0x2;
        const LOOPBACK: u32 = 0x8;
        const POINTOPOINT: u32 = 0x10;
        const RUNNING: u32 = 0x40;
        let tunnel = entries
            .iter()
            .any(|(_, flags, ip)| *ip == routed && flags & POINTOPOINT != 0);
        if !tunnel {
            return None;
        }
        let mut lan: Vec<_> = entries
            .iter()
            .filter(|(_, flags, ip)| {
                flags & (UP | RUNNING | BROADCAST) == UP | RUNNING | BROADCAST
                    && flags & (LOOPBACK | POINTOPOINT) == 0
                    && classify(IpAddr::V4(*ip)) == AddressScope::Private
            })
            .collect();
        lan.sort_by(|a, b| a.0.cmp(&b.0));
        lan.first().map(|(_, _, ip)| *ip)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn e(name: &str, flags: u32, ip: [u8; 4]) -> (String, u32, Ipv4Addr) {
            (name.into(), flags, Ipv4Addr::from(ip))
        }

        #[test]
        fn a_tunnel_route_uses_the_lan_interface() {
            let entries = [
                e("lo0", 0x1 | 0x8 | 0x40, [127, 0, 0, 1]),
                e("en0", 0x1 | 0x2 | 0x40, [10, 0, 0, 118]),
                e("ipsec0", 0x1 | 0x10 | 0x40, [10, 99, 0, 147]),
            ];
            assert_eq!(
                choose(Ipv4Addr::new(10, 99, 0, 147), &entries),
                Some(Ipv4Addr::new(10, 0, 0, 118))
            );
        }

        #[test]
        fn a_lan_route_is_kept_and_no_lan_means_no_change() {
            let entries = [
                e("en0", 0x1 | 0x2 | 0x40, [192, 168, 1, 5]),
                e("utun3", 0x1 | 0x10 | 0x40, [100, 64, 0, 2]),
            ];
            assert_eq!(choose(Ipv4Addr::new(192, 168, 1, 5), &entries), None);
            let only_tunnel = [e("ipsec0", 0x1 | 0x10 | 0x40, [10, 99, 0, 147])];
            assert_eq!(choose(Ipv4Addr::new(10, 99, 0, 147), &only_tunnel), None);
            let down_lan = [
                e("en0", 0x2, [10, 0, 0, 118]),
                e("ipsec0", 0x1 | 0x10 | 0x40, [10, 99, 0, 147]),
            ];
            assert_eq!(choose(Ipv4Addr::new(10, 99, 0, 147), &down_lan), None);
        }
    }
}

/// Stable parsing error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    InvalidAddress,
    UnusableAddress,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidAddress => "INVALID_ADDRESS",
            Self::UnusableAddress => "UNUSABLE_ADDRESS",
        }
    }
}

/// An address admission error, displayed as `CODE: message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError {
    pub code: ErrorCode,
    pub message: String,
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for ConnectError {}

/// Parse `ipv4:port` or `[ipv6]:port` with port 1..=65535.
///
/// DNS names, whitespace, URLs, scope suffixes, and unusable IPs are rejected.
/// Parsing never performs a network lookup.
pub fn parse_user_address(input: &str) -> Result<SocketAddr, ConnectError> {
    let addr = input
        .parse::<SocketAddr>()
        .ok()
        .filter(|_| !input.contains('%'))
        .ok_or_else(|| ConnectError {
            code: ErrorCode::InvalidAddress,
            message: "enter an IP address and port as ip:port or [ipv6]:port".into(),
        })?;
    if addr.port() == 0 {
        return Err(ConnectError {
            code: ErrorCode::InvalidAddress,
            message: "port must be between 1 and 65535".into(),
        });
    }
    if classify(addr.ip()) == AddressScope::Unusable {
        return Err(ConnectError {
            code: ErrorCode::UnusableAddress,
            message: "this IP address cannot be used as a game endpoint".into(),
        });
    }
    Ok(addr)
}

/// Result of a TCP handshake only; this does not verify a game protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reachability {
    Reachable { elapsed_ms: u64 },
    Refused,
    TimedOut,
    Failed(String),
}

/// Connect once, then immediately shut down and drop the stream without writing.
///
/// Rejects port zero and unusable IPs before any connection attempt. The timeout
/// is clamped to 100 ms..=10 s. The caller supplies the game's endpoint; no
/// external discovery service is used.
pub fn probe_tcp(addr: SocketAddr, timeout: Duration) -> Reachability {
    if addr.port() == 0 {
        return Reachability::Failed("port must be between 1 and 65535".into());
    }
    if classify(addr.ip()) == AddressScope::Unusable {
        return Reachability::Failed("unusable address cannot be probed".into());
    }
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, clamp_timeout(timeout)) {
        Ok(stream) => {
            let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = stream.shutdown(Shutdown::Both);
            drop(stream);
            Reachability::Reachable { elapsed_ms }
        }
        Err(error) => reachability_error(error),
    }
}

fn clamp_timeout(timeout: Duration) -> Duration {
    timeout.clamp(Duration::from_millis(100), Duration::from_secs(10))
}

fn reachability_error(error: io::Error) -> Reachability {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => Reachability::Refused,
        io::ErrorKind::TimedOut => Reachability::TimedOut,
        _ => Reachability::Failed(error.to_string()),
    }
}

/// Maximum connection attempts made by one [`probe_all`] call.
pub const MAX_PROBE_CANDIDATES: usize = 8;

/// Probe sequentially in input order, preserving a result for every input.
///
/// Entries beyond the first eight are reported as `Failed("too many candidates")`
/// without attempting a connection. Invalid entries within the first eight
/// still occupy a slot, so the bound does not depend on candidate validity.
pub fn probe_all(candidates: &[SocketAddr], timeout: Duration) -> Vec<(SocketAddr, Reachability)> {
    candidates
        .iter()
        .enumerate()
        .map(|(index, &addr)| {
            let result = if index < MAX_PROBE_CANDIDATES {
                probe_tcp(addr, timeout)
            } else {
                Reachability::Failed("too many candidates".into())
            };
            (addr, result)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_scope(address: &str, expected: AddressScope) {
        assert_eq!(classify(address.parse().unwrap()), expected, "{address}");
    }

    #[test]
    fn ipv4_route_lookup_targets_an_off_link_documentation_address() {
        // A private target such as 10.255.255.254 lets a VPN route for 10/8
        // choose the source address instead of the default route.
        assert_eq!(
            classify(IpAddr::V4(IPV4_ROUTE_TARGET)),
            AddressScope::Unusable
        );
    }

    #[test]
    fn ipv4_range_boundaries() {
        use AddressScope::*;
        for (before, first, last, after, scope) in [
            (
                "9.255.255.255",
                "10.0.0.0",
                "10.255.255.255",
                "11.0.0.0",
                Private,
            ),
            (
                "172.15.255.255",
                "172.16.0.0",
                "172.31.255.255",
                "172.32.0.0",
                Private,
            ),
            (
                "192.167.255.255",
                "192.168.0.0",
                "192.168.255.255",
                "192.169.0.0",
                Private,
            ),
            (
                "100.63.255.255",
                "100.64.0.0",
                "100.127.255.255",
                "100.128.0.0",
                SharedCgnat,
            ),
            (
                "169.253.255.255",
                "169.254.0.0",
                "169.254.255.255",
                "169.255.0.0",
                LinkLocal,
            ),
            (
                "126.255.255.255",
                "127.0.0.0",
                "127.255.255.255",
                "128.0.0.0",
                Loopback,
            ),
            (
                "192.0.1.255",
                "192.0.2.0",
                "192.0.2.255",
                "192.0.3.0",
                Unusable,
            ),
            (
                "198.51.99.255",
                "198.51.100.0",
                "198.51.100.255",
                "198.51.101.0",
                Unusable,
            ),
            (
                "203.0.112.255",
                "203.0.113.0",
                "203.0.113.255",
                "203.0.114.0",
                Unusable,
            ),
            (
                "223.255.255.255",
                "224.0.0.0",
                "239.255.255.255",
                "240.0.0.0",
                Unusable,
            ),
        ] {
            assert_scope(before, Public);
            assert_scope(first, scope);
            assert_scope(last, scope);
            assert_scope(after, Public);
        }
    }

    #[test]
    fn ipv4_unspecified_and_broadcast_boundaries() {
        assert_scope("0.0.0.0", AddressScope::Unusable);
        assert_scope("0.0.0.1", AddressScope::Public);
        assert_scope("255.255.255.254", AddressScope::Public);
        assert_scope("255.255.255.255", AddressScope::Unusable);
    }

    #[test]
    fn ipv6_range_boundaries() {
        use AddressScope::*;
        for (before, first, last, after, scope) in [
            (
                "fbff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fc00::",
                "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fe00::",
                Private,
            ),
            (
                "fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fe80::",
                "febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fec0::",
                LinkLocal,
            ),
            (
                "2001:db7:ffff:ffff:ffff:ffff:ffff:ffff",
                "2001:db8::",
                "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff",
                "2001:db9::",
                Unusable,
            ),
        ] {
            assert_scope(before, Public);
            assert_scope(first, scope);
            assert_scope(last, scope);
            assert_scope(after, Public);
        }
        assert_scope("feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Public);
        assert_scope("ff00::", Unusable);
        assert_scope("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Unusable);
    }

    #[test]
    fn ipv6_unspecified_and_loopback_boundaries() {
        assert_scope("::", AddressScope::Unusable);
        assert_scope("::1", AddressScope::Loopback);
        assert_scope("::2", AddressScope::Public);
    }

    #[test]
    fn ipv4_mapped_ipv6_inherits_scope() {
        for address in [
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.0",
            "239.255.255.255",
            "192.0.2.0",
            "198.51.100.255",
            "203.0.113.1",
            "127.0.0.1",
            "10.0.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "100.64.0.0",
            "169.254.0.1",
            "8.8.8.8",
        ] {
            let ipv4: Ipv4Addr = address.parse().unwrap();
            assert_eq!(
                classify(ipv4.to_ipv6_mapped().into()),
                classify(ipv4.into()),
                "{address}"
            );
        }
    }

    #[test]
    fn parse_accepts_only_literal_socket_addresses_with_valid_ports() {
        for input in [
            "127.0.0.1:1",
            "10.0.0.1:65535",
            "100.64.0.1:25565",
            "169.254.1.2:80",
            "8.8.8.8:80",
            "[::1]:1",
            "[fd00::1]:65535",
            "[fe80::1]:25565",
            "[2001:4860::1]:80",
            "[::ffff:127.0.0.1]:80",
        ] {
            assert_eq!(
                parse_user_address(input).unwrap(),
                input.parse::<SocketAddr>().unwrap()
            );
        }
    }

    #[test]
    fn parse_rejects_invalid_syntax_and_ports_without_dns() {
        for input in [
            "",
            "localhost:80",
            "example.com:443",
            "127.0.0.1",
            "[::1]",
            "::1:80",
            "127.0.0.1:0",
            "[::1]:0",
            "127.0.0.1:65536",
            "127.0.0.1:-1",
            "127.0.0.1:+1",
            "127.0.0.1:http",
            "127.0.0.1:1:2",
            "[127.0.0.1]:80",
            "http://127.0.0.1:80",
            " 127.0.0.1:80",
            "127.0.0.1:80 ",
            "127.0.0.1:80\n",
            "[fe80::1%0]:80",
            "[fe80::1%3]:80",
            "[fe80::1%eth0]:80",
        ] {
            let error = parse_user_address(input).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidAddress, "{input:?}");
            assert!(error.to_string().starts_with("INVALID_ADDRESS: "));
        }
    }

    #[test]
    fn parse_rejects_unusable_addresses() {
        for input in [
            "0.0.0.0:80",
            "255.255.255.255:80",
            "224.0.0.0:80",
            "239.255.255.255:80",
            "192.0.2.1:80",
            "198.51.100.1:80",
            "203.0.113.1:80",
            "[::]:80",
            "[ff00::]:80",
            "[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff]:80",
            "[2001:db8::1]:80",
            "[::ffff:0.0.0.0]:80",
            "[::ffff:192.0.2.1]:80",
        ] {
            let error = parse_user_address(input).unwrap_err();
            assert_eq!(error.code, ErrorCode::UnusableAddress, "{input}");
            assert!(error.to_string().starts_with("UNUSABLE_ADDRESS: "));
        }
    }

    #[test]
    fn timeout_is_clamped_at_both_boundaries() {
        for (input, expected) in [
            (Duration::ZERO, Duration::from_millis(100)),
            (Duration::from_millis(99), Duration::from_millis(100)),
            (Duration::from_millis(100), Duration::from_millis(100)),
            (Duration::from_secs(1), Duration::from_secs(1)),
            (Duration::from_secs(10), Duration::from_secs(10)),
            (Duration::from_millis(10_001), Duration::from_secs(10)),
            (Duration::MAX, Duration::from_secs(10)),
        ] {
            assert_eq!(clamp_timeout(input), expected);
        }
    }

    #[test]
    fn io_error_kinds_map_to_reachability() {
        assert_eq!(
            reachability_error(io::ErrorKind::ConnectionRefused.into()),
            Reachability::Refused
        );
        assert_eq!(
            reachability_error(io::ErrorKind::TimedOut.into()),
            Reachability::TimedOut
        );
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::AddrNotAvailable,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::Other,
        ] {
            let error = io::Error::from(kind);
            let message = error.to_string();
            assert_eq!(reachability_error(error), Reachability::Failed(message));
        }
    }
}
