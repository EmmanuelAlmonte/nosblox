use nosblox_connect::{
    AddressScope, CandidateSource, MAX_PROBE_CANDIDATES, Reachability, classify, lan_candidates,
    probe_all, probe_tcp,
};
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(1);

fn listener() -> TcpListener {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

/// A non-blocking accept can report WouldBlock briefly after the peer's connect
/// returned (seen on macOS), so poll with a bounded deadline.
fn accept_within(
    listener: &TcpListener,
    deadline: Duration,
) -> io::Result<(std::net::TcpStream, SocketAddr)> {
    let start = Instant::now();
    loop {
        match listener.accept() {
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && start.elapsed() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// Waits long enough for a late connection to arrive before concluding none was made.
fn assert_no_connection(listener: &TcpListener) {
    match accept_within(listener, Duration::from_millis(200)) {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
        result => panic!("unexpected connection or accept error: {result:?}"),
    }
}

fn assert_closed_without_payload(listener: &TcpListener) {
    let (mut stream, peer) = accept_within(listener, TIMEOUT).unwrap();
    assert!(peer.ip().is_loopback());
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut byte = [0];
    match stream.read(&mut byte) {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        result => panic!("probe sent payload or failed to close: {result:?}"),
    }
}

#[test]
fn loopback_listener_is_reachable_and_receives_no_payload() {
    let listener = listener();
    let addr = listener.local_addr().unwrap();
    assert!(matches!(
        probe_tcp(addr, TIMEOUT),
        Reachability::Reachable { .. }
    ));
    assert_closed_without_payload(&listener);
    assert_no_connection(&listener);
}

#[test]
fn loopback_probe_accepts_zero_and_excessive_timeout_by_clamping() {
    let listener = listener();
    let addr = listener.local_addr().unwrap();
    for timeout in [Duration::ZERO, Duration::MAX] {
        assert!(matches!(
            probe_tcp(addr, timeout),
            Reachability::Reachable { .. }
        ));
        assert_closed_without_payload(&listener);
    }
    assert_no_connection(&listener);
}

#[test]
fn dropped_loopback_port_is_not_reachable() {
    let listener = listener();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    // Platforms may report refusal using different I/O errors.
    assert!(!matches!(
        probe_tcp(addr, TIMEOUT),
        Reachability::Reachable { .. }
    ));
}

#[test]
fn unusable_and_port_zero_targets_fail_without_connecting() {
    let listener = listener();
    let addr = listener.local_addr().unwrap();
    let mut port_zero = addr;
    port_zero.set_port(0);
    assert_eq!(
        probe_tcp(port_zero, TIMEOUT),
        Reachability::Failed("port must be between 1 and 65535".into())
    );
    assert_no_connection(&listener);

    // Unspecified addresses are rejected before TCP. The listener's live port
    // makes an accidental connection to a local wildcard address observable.
    for ip in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V6(Ipv4Addr::UNSPECIFIED.to_ipv6_mapped()),
    ] {
        assert_eq!(
            probe_tcp(SocketAddr::new(ip, addr.port()), TIMEOUT),
            Reachability::Failed("unusable address cannot be probed".into())
        );
        assert_no_connection(&listener);
    }
}

#[test]
fn over_limit_candidates_are_reported_without_connecting() {
    let allowed = listener();
    let excess = listener();
    let allowed_addr = allowed.local_addr().unwrap();
    let excess_addr = excess.local_addr().unwrap();
    assert_eq!(MAX_PROBE_CANDIDATES, 8);
    let mut candidates = vec![allowed_addr; MAX_PROBE_CANDIDATES];
    candidates.extend([excess_addr, excess_addr]);
    let results = probe_all(&candidates, TIMEOUT);
    assert_eq!(results.len(), candidates.len());
    for (index, (addr, result)) in results.into_iter().enumerate() {
        assert_eq!(addr, candidates[index]);
        if index < MAX_PROBE_CANDIDATES {
            assert!(matches!(result, Reachability::Reachable { .. }));
            assert_closed_without_payload(&allowed);
        } else {
            assert_eq!(result, Reachability::Failed("too many candidates".into()));
        }
    }
    assert_no_connection(&allowed);
    assert_no_connection(&excess);
}

#[test]
fn probe_all_preserves_input_order_and_invalid_entries_use_slots() {
    let allowed = listener();
    let excess = listener();
    let addr = allowed.local_addr().unwrap();
    let excess_addr = excess.local_addr().unwrap();
    let mut invalid = addr;
    invalid.set_port(0);
    let mut candidates = vec![invalid; MAX_PROBE_CANDIDATES - 1];
    candidates.extend([addr, excess_addr]);
    let results = probe_all(&candidates, TIMEOUT);
    assert_eq!(results.len(), candidates.len());
    for (index, (actual_addr, result)) in results.iter().enumerate() {
        assert_eq!(*actual_addr, candidates[index]);
        if index < MAX_PROBE_CANDIDATES - 1 {
            assert!(matches!(result, Reachability::Failed(message) if message.contains("port")));
        } else if index == MAX_PROBE_CANDIDATES - 1 {
            assert!(matches!(result, Reachability::Reachable { .. }));
        } else {
            assert_eq!(*result, Reachability::Failed("too many candidates".into()));
        }
    }
    assert_closed_without_payload(&allowed);
    assert_no_connection(&allowed);
    assert_no_connection(&excess);
    assert!(probe_all(&[], TIMEOUT).is_empty());
}

#[test]
fn lan_candidates_are_local_scoped_deduplicated_and_do_not_panic() {
    // These UDP routing lookups send no packets and contact no host. Every
    // actual TCP connection in this suite targets a loopback listener only.
    for port in [0, 25565, 65535] {
        let candidates = lan_candidates(port);
        assert!(candidates.len() <= 2);
        for (index, candidate) in candidates.iter().enumerate() {
            assert!(matches!(
                candidate.scope,
                AddressScope::Private | AddressScope::SharedCgnat | AddressScope::LinkLocal
            ));
            assert_eq!(candidate.scope, classify(candidate.addr.ip()));
            assert_eq!(candidate.source, CandidateSource::RoutingLookup);
            assert_eq!(candidate.addr.port(), port);
            assert!(
                candidates[..index]
                    .iter()
                    .all(|previous| previous.addr != candidate.addr)
            );
        }
    }
}
