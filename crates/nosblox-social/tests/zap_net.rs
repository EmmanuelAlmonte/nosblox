//! Zap rows that need a socket: the address policy at connect time (ZA1), the
//! bounded HTTPS client (ZA2), the production TLS configuration (ZA2b) and the
//! source scans of the test seam (ZA2b d, ZA10 a for this crate).
//!
//! Nothing leaves this PC. Every server is a loopback listener. The fake
//! resolver answers with public-looking addresses only because the client
//! refuses everything else; no test connects to them: the test dialers record
//! the address they were handed and connect to the loopback listener instead.
//! `ZapClient::production()` is never asked to make a request here.
//!
//! The 5-second deadline is fixed in the client and the dev `tokio` has no
//! paused clock, so the stall cases run in real time, side by side.

use lightning_invoice::{Currency, InvoiceBuilder, PayeePubKey, PaymentSecret};
use nosblox_social::zap_http::{
    DialError, MAX_BODY_BYTES, MAX_HEADER_BYTES, TlsDialer, ZAP_CONNECT_BUDGET, ZAP_DEADLINE,
    ZapClient, ZapClock, ZapDialer, ZapResolver, ZapStream, tls_client_config,
};
use nosblox_social::zap_invoice::{InvoiceBinding, ZapNetwork};
use nosblox_social::zap_lnurl::parse_lud16;
use nosblox_social::zap_policy::ZapUrl;
use nosblox_social::zap_receipt::ReceiptExpectation;
use nosblox_social::zap_request::{ZapRequestParts, anonymous_zap_request};
use nosblox_social::{ErrorCode, SocialError};
use nostr::key::Keys;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{CertificateError, ProtocolVersion, RootCertStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsAcceptor;

// ---- Shared parts -----------------------------------------------------------

/// A fixed "now" for the invoice checks: 2027-01-15.
const NOW: u64 = 1_800_000_000;
/// A refusal must come well before the 5-second deadline, while the peer
/// still holds the connection open: it is the client's decision, not a
/// timeout and not an end of stream.
const QUICK: Duration = Duration::from_secs(3);
/// No test waits longer than this for the client.
const GUARD: Duration = Duration::from_secs(20);
/// How long a server keeps a finished connection open for the client.
const HOLD: Duration = Duration::from_secs(12);

/// Public unicast addresses, used only as resolver answers. Nothing connects
/// to them.
const PUBLIC_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const PUBLIC_V4_B: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 35));
const PUBLIC_V6: IpAddr = IpAddr::V6(Ipv6Addr::new(0x2606, 0x2800, 0x220, 1, 0, 0, 0, 0x1946));

const PAY_URL: &str = "https://pay.example.test/.well-known/lnurlp/alice";

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

fn code<T: std::fmt::Debug>(result: Result<T, SocialError>) -> ErrorCode {
    result.expect_err("expected a refusal").code
}

async fn guarded<T>(future: impl Future<Output = T>) -> T {
    timeout(GUARD, future)
        .await
        .expect("the client did not return")
}

#[derive(Clone)]
enum Answer {
    Addresses(Vec<IpAddr>),
    Fail,
    Stall,
}

/// Answers from a list: call `n` gets entry `n`, and the last entry repeats.
struct FakeResolver {
    answers: Vec<Answer>,
    hosts: Mutex<Vec<String>>,
}

impl FakeResolver {
    fn new(answers: Vec<Answer>) -> Arc<Self> {
        assert!(!answers.is_empty());
        Arc::new(Self {
            answers,
            hosts: Mutex::new(Vec::new()),
        })
    }

    fn hosts(&self) -> Vec<String> {
        self.hosts.lock().unwrap().clone()
    }
}

impl ZapResolver for FakeResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> Boxed<'a, std::io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let call = {
                let mut hosts = self.hosts.lock().unwrap();
                hosts.push(host.to_owned());
                hosts.len() - 1
            };
            match &self.answers[call.min(self.answers.len() - 1)] {
                Answer::Addresses(addresses) => Ok(addresses.clone()),
                Answer::Fail => Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no such host",
                )),
                Answer::Stall => std::future::pending().await,
            }
        })
    }
}

/// Plain TCP to the loopback listener, whatever address it is handed. It
/// records what the client asked for.
struct LoopbackDialer {
    target: SocketAddr,
    dials: Mutex<Vec<(SocketAddr, String)>>,
    /// This many of the first dials fail without a connection.
    failing: Mutex<usize>,
    /// Never completes a dial.
    stall: bool,
}

impl LoopbackDialer {
    fn new(target: SocketAddr, failing: usize, stall: bool) -> Arc<Self> {
        Arc::new(Self {
            target,
            dials: Mutex::new(Vec::new()),
            failing: Mutex::new(failing),
            stall,
        })
    }

    fn dials(&self) -> Vec<(SocketAddr, String)> {
        self.dials.lock().unwrap().clone()
    }
}

impl ZapDialer for LoopbackDialer {
    fn dial<'a>(
        &'a self,
        address: SocketAddr,
        host: &'a str,
    ) -> Boxed<'a, Result<ZapStream, DialError>> {
        Box::pin(async move {
            self.dials.lock().unwrap().push((address, host.to_owned()));
            if self.stall {
                std::future::pending::<()>().await;
            }
            let fail = {
                let mut left = self.failing.lock().unwrap();
                let fail = *left > 0;
                *left = left.saturating_sub(1);
                fail
            };
            if fail {
                return Err(DialError::Io(std::io::Error::from(
                    std::io::ErrorKind::ConnectionRefused,
                )));
            }
            let stream = TcpStream::connect(self.target)
                .await
                .map_err(DialError::Io)?;
            Ok(Box::new(stream) as ZapStream)
        })
    }
}

struct FixedClock(u64);

impl ZapClock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

// ---- Loopback HTTP server (the style of `Server::raw`, transport_limits.rs) ---

#[derive(Clone)]
enum Step {
    Send(Vec<u8>),
    Pause(Duration),
    /// End the connection here instead of holding it open.
    Close,
}

type Routes = Arc<Vec<(String, Vec<Step>)>>;

/// Reads the whole request head, plays the script of the first route whose
/// prefix matches the request target, then holds the connection open until
/// the client drops it. A test that wants an end of stream says so with
/// `Step::Close`; otherwise a refusal is never caused by the server leaving.
async fn serve<S>(mut socket: S, routes: Routes, requests: Arc<Mutex<Vec<String>>>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    while !request.windows(4).any(|four| four == b"\r\n\r\n") {
        match socket.read(&mut buffer).await {
            Ok(read) if read > 0 && request.len() < 64 * 1024 => {
                request.extend_from_slice(&buffer[..read]);
            }
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let target = request.split(' ').nth(1).unwrap_or_default().to_owned();
    requests.lock().unwrap().push(request);
    let script = routes
        .iter()
        .find(|(prefix, _)| target.starts_with(prefix.as_str()))
        .map(|(_, script)| script.clone())
        .unwrap_or_default();
    for step in script {
        match step {
            // The client may already have refused and gone: that is the
            // expected end of the exchange.
            Step::Send(bytes) => {
                if socket.write_all(&bytes).await.is_err() {
                    return;
                }
                let _ = socket.flush().await;
            }
            Step::Pause(pause) => tokio::time::sleep(pause).await,
            Step::Close => {
                let _ = socket.shutdown().await;
                return;
            }
        }
    }
    let _ = timeout(HOLD, async {
        while matches!(socket.read(&mut buffer).await, Ok(read) if read > 0) {}
    })
    .await;
}

struct Server {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl Server {
    async fn start(script: Vec<Step>) -> Self {
        Self::routed(vec![("/", script)]).await
    }

    async fn routed(routes: Vec<(&str, Vec<Step>)>) -> Self {
        let routes: Routes = Arc::new(
            routes
                .into_iter()
                .map(|(prefix, script)| (prefix.to_owned(), script))
                .collect(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (count, seen) = (connections.clone(), requests.clone());
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(serve(socket, routes.clone(), seen.clone()));
            }
        });
        Self {
            address,
            connections,
            requests,
            task,
        }
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A client built with test parts, its parts, and the server behind it.
struct Harness {
    client: ZapClient,
    resolver: Arc<FakeResolver>,
    dialer: Arc<LoopbackDialer>,
    server: Server,
}

impl Harness {
    async fn new(script: Vec<Step>) -> Self {
        Self::with(Server::start(script).await, vec![PUBLIC_V4], 0)
    }

    fn with(server: Server, addresses: Vec<IpAddr>, failing: usize) -> Self {
        Self::build(server, vec![Answer::Addresses(addresses)], failing, false)
    }

    fn build(server: Server, answers: Vec<Answer>, failing: usize, stall_dial: bool) -> Self {
        let resolver = FakeResolver::new(answers);
        let dialer = LoopbackDialer::new(server.address, failing, stall_dial);
        let client = ZapClient::with_test_parts(
            dialer.clone(),
            resolver.clone(),
            Arc::new(FixedClock(NOW)),
            ZapNetwork::Mainnet,
        );
        Self {
            client,
            resolver,
            dialer,
            server,
        }
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>, SocialError> {
        guarded(self.client.get(&ZapUrl::parse(url).unwrap())).await
    }
}

/// One GET of `PAY_URL` against a server that plays `script`.
async fn fetch(script: Vec<Step>) -> Result<Vec<u8>, SocialError> {
    Harness::new(script).await.get(PAY_URL).await
}

/// The same, for a reply the client must refuse on its own: before the
/// deadline, with exactly one connection made.
async fn refusal(script: Vec<Step>) -> ErrorCode {
    let harness = Harness::new(script).await;
    let started = Instant::now();
    let result = harness.get(PAY_URL).await;
    assert!(
        started.elapsed() < QUICK,
        "the refusal took {:?}: the deadline, not a bound",
        started.elapsed()
    );
    assert_eq!(harness.server.connections(), 1);
    assert_eq!(harness.resolver.hosts().len(), 1);
    code(result)
}

fn head(status: &str, headers: &[(&str, &str)]) -> Vec<u8> {
    let mut text = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    text.into_bytes()
}

fn with_length(status: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len().to_string();
    let mut bytes = head(
        status,
        &[
            ("Content-Type", "application/json"),
            ("Content-Length", &length),
        ],
    );
    bytes.extend_from_slice(body);
    bytes
}

fn ok(body: &[u8]) -> Vec<Step> {
    vec![Step::Send(with_length("200 OK", body))]
}

fn chunked_head() -> Vec<u8> {
    head("200 OK", &[("Transfer-Encoding", "chunked")])
}

fn chunked(chunks: &[&[u8]]) -> Vec<u8> {
    let mut bytes = chunked_head();
    for chunk in chunks {
        bytes.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        bytes.extend_from_slice(chunk);
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(b"0\r\n\r\n");
    bytes
}

fn chunked_raw(framing: &[u8]) -> Vec<Step> {
    let mut bytes = chunked_head();
    bytes.extend_from_slice(framing);
    vec![Step::Send(bytes)]
}

// ---- ZA2: one bounded GET ---------------------------------------------------

#[tokio::test]
async fn za2_one_get_with_fixed_headers_to_the_validated_address() {
    let harness = Harness::new(ok(b"{\"ok\":true}")).await;
    assert_eq!(harness.get(PAY_URL).await.unwrap(), b"{\"ok\":true}");
    // Resolved once, by the parsed host.
    assert_eq!(harness.resolver.hosts(), ["pay.example.test"]);
    // Dialled once: the validated address, port 443, the same host as the
    // server name.
    assert_eq!(
        harness.dialer.dials(),
        [(
            SocketAddr::new(PUBLIC_V4, 443),
            "pay.example.test".to_owned()
        )]
    );
    assert_eq!(harness.server.connections(), 1);
    // The exact request: one GET, the four fixed headers and nothing else.
    // No `Accept-Encoding`, no cookie, nothing about the player or the app.
    assert_eq!(
        harness.server.requests(),
        ["GET /.well-known/lnurlp/alice HTTP/1.1\r\n\
          Host: pay.example.test\r\n\
          User-Agent: lnurl-pay-client\r\n\
          Accept: application/json\r\n\
          Connection: close\r\n\r\n"]
    );

    // The host is normalised once, and that one form is resolved, dialled
    // and sent; the query is kept as written.
    let harness = Harness::with(
        Server::start(ok(b"{}")).await,
        vec![PUBLIC_V6, PUBLIC_V4],
        0,
    );
    harness
        .get("https://Pay.Example.TEST.:443/cb?session=a%20b&x=1")
        .await
        .unwrap();
    assert_eq!(harness.resolver.hosts(), ["pay.example.test"]);
    assert_eq!(
        harness.dialer.dials(),
        [(
            SocketAddr::new(PUBLIC_V6, 443),
            "pay.example.test".to_owned()
        )]
    );
    let requests = harness.server.requests();
    assert!(
        requests[0].starts_with("GET /cb?session=a%20b&x=1 HTTP/1.1\r\nHost: pay.example.test\r\n"),
        "{requests:?}"
    );
}

// ---- ZA1 at connect time: every resolved address must be public -------------

#[tokio::test]
async fn za1_a_refused_address_is_never_dialled() {
    let v4 = |a, b, c, d| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
    let v6 = |text: &str| IpAddr::V6(text.parse::<Ipv6Addr>().unwrap());
    let refused = [
        v4(0, 0, 0, 0),
        v4(0, 1, 2, 3),
        v4(10, 0, 0, 1),
        v4(100, 64, 0, 1),
        v4(127, 0, 0, 1),
        v4(169, 254, 169, 254),
        v4(172, 16, 0, 1),
        v4(192, 0, 0, 1),
        v4(192, 0, 2, 1),
        v4(192, 168, 1, 1),
        v4(198, 18, 0, 1),
        v4(198, 51, 100, 1),
        v4(203, 0, 113, 1),
        v4(224, 0, 0, 1),
        v4(240, 0, 0, 1),
        v4(255, 255, 255, 255),
        v6("::"),
        v6("::1"),
        v6("fc00::1"),
        v6("fd12:3456::1"),
        v6("fe80::1"),
        v6("ff02::1"),
        v6("64:ff9b::7f00:1"),
        v6("::ffff:127.0.0.1"),
        // An IPv4-mapped address is refused even when the IPv4 one is public.
        v6("::ffff:93.184.216.34"),
        v6("2001::1"),
        v6("2001:db8::1"),
        v6("2002:7f00:1::1"),
    ];
    let server = Server::start(ok(b"{}")).await;
    let url = ZapUrl::parse(PAY_URL).unwrap();
    for bad in refused {
        // Alone, after a public address, and before one: a name that
        // resolves to one public and one private address is refused whole.
        for answer in [vec![bad], vec![PUBLIC_V4, bad], vec![bad, PUBLIC_V6]] {
            let resolver = FakeResolver::new(vec![Answer::Addresses(answer.clone())]);
            let dialer = LoopbackDialer::new(server.address, 0, false);
            let client = ZapClient::with_test_parts(
                dialer.clone(),
                resolver.clone(),
                Arc::new(FixedClock(NOW)),
                ZapNetwork::Mainnet,
            );
            assert_eq!(
                code(guarded(client.get(&url)).await),
                ErrorCode::ZapHostRefused,
                "{answer:?}"
            );
            assert_eq!(resolver.hosts().len(), 1, "{answer:?}");
            assert!(dialer.dials().is_empty(), "{answer:?} was dialled");
        }
    }
    assert_eq!(server.connections(), 0);

    // No address, or no answer: unreachable, and still nothing dialled.
    for answer in [Answer::Addresses(Vec::new()), Answer::Fail] {
        let harness = Harness::build(Server::start(ok(b"{}")).await, vec![answer], 0, false);
        assert_eq!(
            code(harness.get(PAY_URL).await),
            ErrorCode::ZapProviderUnreachable
        );
        assert!(harness.dialer.dials().is_empty());
        assert_eq!(harness.server.connections(), 0);
    }

    // Control: the same fixture with public addresses only is dialled.
    let harness = Harness::with(
        Server::start(ok(b"{}")).await,
        vec![PUBLIC_V4, PUBLIC_V6],
        0,
    );
    assert_eq!(harness.get(PAY_URL).await.unwrap(), b"{}");
    assert_eq!(harness.dialer.dials().len(), 1);
    assert_eq!(harness.server.connections(), 1);
}

#[tokio::test]
async fn za2_the_name_is_resolved_once_and_never_again() {
    // A rebinding resolver: public addresses the first time, loopback after.
    // The client never asks a second time, so it never learns the second
    // answer, and it connects only to addresses it validated.
    let rebinding = vec![
        Answer::Addresses(vec![PUBLIC_V4, PUBLIC_V6, PUBLIC_V4_B]),
        Answer::Addresses(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
    ];
    // The first dial fails: the next validated address is tried, without a
    // new resolution.
    let harness = Harness::build(Server::start(ok(b"{}")).await, rebinding.clone(), 1, false);
    assert_eq!(harness.get(PAY_URL).await.unwrap(), b"{}");
    assert_eq!(harness.resolver.hosts(), ["pay.example.test"]);
    assert_eq!(
        harness.dialer.dials(),
        [
            (
                SocketAddr::new(PUBLIC_V4, 443),
                "pay.example.test".to_owned()
            ),
            (
                SocketAddr::new(PUBLIC_V6, 443),
                "pay.example.test".to_owned()
            ),
        ]
    );
    assert_eq!(harness.server.connections(), 1);

    // Every dial fails: a bounded number of attempts, each to a validated
    // address in resolver order, one resolution, then unreachable.
    let many: Vec<IpAddr> = (1..=9)
        .map(|last| IpAddr::V4(Ipv4Addr::new(93, 184, 216, last)))
        .collect();
    let harness = Harness::with(Server::start(ok(b"{}")).await, many.clone(), usize::MAX);
    assert_eq!(
        code(harness.get(PAY_URL).await),
        ErrorCode::ZapProviderUnreachable
    );
    assert_eq!(harness.resolver.hosts().len(), 1);
    let dials = harness.dialer.dials();
    assert_eq!(dials.len(), 4);
    for (dial, expected) in dials.iter().zip(&many) {
        assert_eq!(dial.0, SocketAddr::new(*expected, 443));
    }
    assert_eq!(harness.server.connections(), 0);

    // Each request resolves its own host once: a second GET is a new request.
    let harness = Harness::build(Server::start(ok(b"{}")).await, rebinding, 0, false);
    harness.get(PAY_URL).await.unwrap();
    assert_eq!(
        code(harness.get(PAY_URL).await),
        ErrorCode::ZapHostRefused,
        "the second request's own answer is validated too"
    );
    assert_eq!(harness.dialer.dials().len(), 1);
    assert_eq!(harness.server.connections(), 1);
}

/// Never completes a dial to one address family; connects the other to the
/// loopback listener. It records the addresses the client asked for.
struct FamilyDialer {
    target: SocketAddr,
    /// Dials to an IPv6 address stall when true, to an IPv4 address when false.
    stall_v6: bool,
    dials: Mutex<Vec<SocketAddr>>,
}

impl ZapDialer for FamilyDialer {
    fn dial<'a>(
        &'a self,
        address: SocketAddr,
        _host: &'a str,
    ) -> Boxed<'a, Result<ZapStream, DialError>> {
        Box::pin(async move {
            self.dials.lock().unwrap().push(address);
            if address.is_ipv6() == self.stall_v6 {
                std::future::pending::<()>().await;
            }
            let stream = TcpStream::connect(self.target)
                .await
                .map_err(DialError::Io)?;
            Ok(Box::new(stream) as ZapStream)
        })
    }
}

#[tokio::test]
async fn za2_a_stalled_address_family_does_not_hide_the_other_one() {
    // All connect attempts together leave at least one second of the deadline
    // for the request and the reply.
    assert!(ZAP_CONNECT_BUDGET + Duration::from_secs(1) <= ZAP_DEADLINE);
    let v4 = |last: u8| IpAddr::V4(Ipv4Addr::new(93, 184, 216, last));
    let v6 = |last: u16| IpAddr::V6(Ipv6Addr::new(0x2606, 0x2800, 0x220, 1, 0, 0, 0, last));
    let dialled = |addresses: &[IpAddr]| -> Vec<SocketAddr> {
        addresses
            .iter()
            .map(|address| SocketAddr::new(*address, 443))
            .collect()
    };

    // One family is silently dropped (a PC with an IPv6 address and no IPv6
    // route): its first address stalls, then the other family's first address
    // is tried, wherever the resolver listed it.
    let cases: Vec<(&str, Vec<IpAddr>, bool, Vec<IpAddr>)> = vec![
        (
            "two and two, IPv6 first",
            vec![v6(1), v6(2), v4(1), v4(2)],
            true,
            vec![v6(1), v4(1)],
        ),
        // As many stalled addresses as there are attempts, listed first.
        (
            "four IPv6 before the one IPv4",
            vec![v6(1), v6(2), v6(3), v6(4), v4(1)],
            true,
            vec![v6(1), v4(1)],
        ),
        // The order starts with the resolver's first family, whichever it is.
        (
            "four IPv4 before the one IPv6",
            vec![v4(1), v4(2), v4(3), v4(4), v6(1)],
            false,
            vec![v4(1), v6(1)],
        ),
    ];
    let run = |name: &'static str, answer: Vec<IpAddr>, stall_v6: bool, expected: Vec<IpAddr>| async move {
        let server = Server::start(ok(b"{}")).await;
        let resolver = FakeResolver::new(vec![Answer::Addresses(answer)]);
        let dialer = Arc::new(FamilyDialer {
            target: server.address,
            stall_v6,
            dials: Mutex::new(Vec::new()),
        });
        let client = ZapClient::with_test_parts(
            dialer.clone(),
            resolver.clone(),
            Arc::new(FixedClock(NOW)),
            ZapNetwork::Mainnet,
        );
        let started = Instant::now();
        let result = guarded(client.get(&ZapUrl::parse(PAY_URL).unwrap())).await;
        let elapsed = started.elapsed();
        assert_eq!(result.as_deref(), Ok(&b"{}"[..]), "{name}");
        assert_eq!(*dialer.dials.lock().unwrap(), dialled(&expected), "{name}");
        assert_eq!(resolver.hosts().len(), 1, "{name}");
        assert_eq!(server.connections(), 1, "{name}");
        // Four addresses to try: the stalled one got a quarter of the connect
        // budget, and the working one was reached with most of the deadline
        // left.
        assert!(
            elapsed >= ZAP_CONNECT_BUDGET / 4 - Duration::from_millis(200)
                && elapsed < ZAP_DEADLINE - Duration::from_secs(2),
            "{name}: {elapsed:?}"
        );
    };
    let mut running = Vec::new();
    for (name, answer, stall_v6, expected) in cases {
        running.push(run(name, answer, stall_v6, expected));
    }
    futures::future::join_all(running).await;

    // The order itself, with every dial refused at once: the families
    // alternate, each in resolver order, and when one runs out the other
    // follows. Still at most four attempts and one resolution.
    for (answer, expected) in [
        (
            vec![v6(1), v6(2), v6(3), v4(1), v4(2)],
            vec![v6(1), v4(1), v6(2), v4(2)],
        ),
        (
            vec![v4(1), v6(1), v6(2), v6(3), v6(4)],
            vec![v4(1), v6(1), v6(2), v6(3)],
        ),
        (vec![v4(1), v4(2), v6(1)], vec![v4(1), v6(1), v4(2)]),
    ] {
        let harness = Harness::with(Server::start(ok(b"{}")).await, answer.clone(), usize::MAX);
        assert_eq!(
            code(harness.get(PAY_URL).await),
            ErrorCode::ZapProviderUnreachable,
            "{answer:?}"
        );
        let dials: Vec<SocketAddr> = harness
            .dialer
            .dials()
            .into_iter()
            .map(|(address, _)| address)
            .collect();
        assert_eq!(dials, dialled(&expected), "{answer:?}");
        assert_eq!(harness.resolver.hosts().len(), 1);
        assert_eq!(harness.server.connections(), 0);
    }
}

#[tokio::test]
async fn za2_redirects_are_never_followed() {
    for status in [
        "300 Multiple Choices",
        "301 Moved Permanently",
        "302 Found",
        "303 See Other",
        "307 Temporary Redirect",
        "308 Permanent Redirect",
    ] {
        let body = b"{\"tag\":\"payRequest\"}";
        let mut reply = head(
            status,
            &[
                (
                    "Location",
                    "https://other.example.test/.well-known/lnurlp/alice",
                ),
                ("Content-Length", &body.len().to_string()),
            ],
        );
        reply.extend_from_slice(body);
        let harness = Harness::new(vec![Step::Send(reply)]).await;
        let started = Instant::now();
        assert_eq!(
            code(harness.get(PAY_URL).await),
            ErrorCode::ZapProviderInvalid,
            "{status}"
        );
        assert!(started.elapsed() < QUICK, "{status}");
        // No second request of any kind: one resolution, one dial, one
        // connection, and the other host was never looked up.
        assert_eq!(harness.resolver.hosts(), ["pay.example.test"], "{status}");
        assert_eq!(harness.dialer.dials().len(), 1, "{status}");
        assert_eq!(harness.server.connections(), 1, "{status}");
        assert_eq!(harness.server.requests().len(), 1, "{status}");
    }
    // A redirect to the same URL, or one with no `Location`, is still an error.
    let same = head(
        "302 Found",
        &[("Location", PAY_URL), ("Content-Length", "0")],
    );
    assert_eq!(
        refusal(vec![Step::Send(same)]).await,
        ErrorCode::ZapProviderInvalid
    );
    let bare = head("301 Moved Permanently", &[("Content-Length", "0")]);
    assert_eq!(
        refusal(vec![Step::Send(bare)]).await,
        ErrorCode::ZapProviderInvalid
    );
}

#[tokio::test]
async fn za2_only_status_200_is_accepted() {
    for status in [
        "100 Continue",
        "101 Switching Protocols",
        "201 Created",
        "202 Accepted",
        "203 Non-Authoritative Information",
        "204 No Content",
        "206 Partial Content",
        "400 Bad Request",
        "401 Unauthorized",
        "403 Forbidden",
        "404 Not Found",
        "429 Too Many Requests",
        "500 Internal Server Error",
        "503 Service Unavailable",
    ] {
        assert_eq!(
            refusal(vec![Step::Send(with_length(status, b"{}"))]).await,
            ErrorCode::ZapProviderInvalid,
            "{status}"
        );
    }
    // Not HTTP at all.
    for reply in [
        &b"SSH-2.0-OpenSSH_9.6\r\n\r\n"[..],
        b"HTTP/2 200\r\nContent-Length: 2\r\n\r\n{}",
        b"200 OK\r\nContent-Length: 2\r\n\r\n{}",
        b"\r\n\r\n",
        b"{\"tag\":\"payRequest\"}\r\n\r\n",
    ] {
        assert_eq!(
            refusal(vec![Step::Send(reply.to_vec())]).await,
            ErrorCode::ZapProviderInvalid,
            "{:?}",
            String::from_utf8_lossy(reply)
        );
    }
    // Control: 200 with the same builder, with or without a reason phrase.
    assert_eq!(
        fetch(vec![Step::Send(with_length("200 OK", b"{}"))])
            .await
            .unwrap(),
        b"{}"
    );
    assert_eq!(
        fetch(vec![Step::Send(with_length("200", b"{}"))])
            .await
            .unwrap(),
        b"{}"
    );
}

/// A 200 reply whose head (status line to the blank line) is exactly
/// `head_bytes` long, followed by `body`.
fn padded_reply(head_bytes: usize, body: &[u8]) -> Vec<u8> {
    let length = body.len().to_string();
    let fixed = head("200 OK", &[("Content-Length", &length), ("X-Pad", "")]).len();
    let pad = "p".repeat(head_bytes - fixed);
    let mut reply = head("200 OK", &[("Content-Length", &length), ("X-Pad", &pad)]);
    assert_eq!(reply.len(), head_bytes);
    reply.extend_from_slice(body);
    reply
}

#[tokio::test]
async fn za2_header_block_is_capped_at_8_kib() {
    assert_eq!(MAX_HEADER_BYTES, 8 * 1024);
    // Exactly 8 KiB of headers passes; one byte more is refused.
    assert_eq!(
        fetch(vec![Step::Send(padded_reply(MAX_HEADER_BYTES, b"{}"))])
            .await
            .unwrap(),
        b"{}"
    );
    assert_eq!(
        refusal(vec![Step::Send(padded_reply(MAX_HEADER_BYTES + 1, b"{}"))]).await,
        ErrorCode::ZapProviderInvalid
    );
    assert_eq!(
        refusal(vec![Step::Send(padded_reply(60 * 1024, b"{}"))]).await,
        ErrorCode::ZapProviderInvalid
    );
    // Headers that never end: refused at the cap while the server keeps the
    // connection open and has more to send. The client does not wait.
    let mut endless = b"HTTP/1.1 200 OK\r\n".to_vec();
    while endless.len() < 3 * MAX_HEADER_BYTES {
        endless.extend_from_slice(b"X-More: yes\r\n");
    }
    assert_eq!(
        refusal(vec![Step::Send(endless)]).await,
        ErrorCode::ZapProviderInvalid
    );
    // Headers cut off by an end of stream.
    assert_eq!(
        refusal(vec![
            Step::Send(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n".to_vec()),
            Step::Close,
        ])
        .await,
        ErrorCode::ZapProviderInvalid
    );

    // At most 64 header lines.
    let lines = |count: usize| {
        let mut headers = vec![("Content-Length", "2")];
        headers.resize(count, ("X-Line", "1"));
        let mut reply = head("200 OK", &headers);
        reply.extend_from_slice(b"{}");
        reply
    };
    assert_eq!(fetch(vec![Step::Send(lines(64))]).await.unwrap(), b"{}");
    assert_eq!(
        refusal(vec![Step::Send(lines(65))]).await,
        ErrorCode::ZapProviderInvalid
    );
}

#[tokio::test]
async fn za2_body_is_capped_at_64_kib_with_content_length() {
    assert_eq!(MAX_BODY_BYTES, 64 * 1024);
    // Exactly 64 KiB passes and is returned whole.
    let full = vec![b'a'; MAX_BODY_BYTES];
    assert_eq!(
        fetch(vec![Step::Send(with_length("200 OK", &full))])
            .await
            .unwrap(),
        full
    );
    // One byte more is refused on the header alone: the server sends no
    // body at all and keeps the connection open.
    for length in [
        "65537",
        "70000",
        "99999999",
        "4294967296",
        "18446744073709551616",
    ] {
        assert_eq!(
            refusal(vec![Step::Send(head(
                "200 OK",
                &[("Content-Length", length)]
            ))])
            .await,
            ErrorCode::ZapProviderInvalid,
            "{length}"
        );
    }
    // The same when the oversize body really follows.
    let over = vec![b'a'; MAX_BODY_BYTES + 1];
    assert_eq!(
        refusal(vec![Step::Send(with_length("200 OK", &over))]).await,
        ErrorCode::ZapProviderInvalid
    );
    // A body shorter than declared, then the end of the stream.
    let mut short = head("200 OK", &[("Content-Length", "10")]);
    short.extend_from_slice(b"{\"a\"");
    assert_eq!(
        refusal(vec![Step::Send(short), Step::Close]).await,
        ErrorCode::ZapProviderInvalid
    );
    // Bytes after the declared length are never returned.
    let mut long = head("200 OK", &[("Content-Length", "2")]);
    long.extend_from_slice(b"{}{\"pr\":\"extra\"}");
    assert_eq!(fetch(vec![Step::Send(long)]).await.unwrap(), b"{}");
    // An empty body is a body.
    assert_eq!(
        fetch(vec![Step::Send(head("200 OK", &[("Content-Length", "0")]))])
            .await
            .unwrap(),
        b""
    );
}

#[tokio::test]
async fn za2_chunked_body_is_decoded_and_capped() {
    // Several chunks, sent in pieces; sizes in either hex case; trailers are
    // not read.
    let mut reply = chunked_head();
    reply.extend_from_slice(b"5\r\n{\"a\":\r\nA\r\n0123456789\r\n1\r\n}\r\n");
    let script = vec![
        Step::Send(reply),
        Step::Pause(Duration::from_millis(50)),
        Step::Send(b"a\r\nabcdefghij\r\n0\r\nX-Trailer: 1\r\n\r\n".to_vec()),
    ];
    assert_eq!(
        fetch(script).await.unwrap(),
        b"{\"a\":0123456789}abcdefghij"
    );
    assert_eq!(
        fetch(vec![Step::Send(chunked(&[b"{}"]))]).await.unwrap(),
        b"{}"
    );
    assert_eq!(fetch(vec![Step::Send(chunked(&[]))]).await.unwrap(), b"");

    // Exactly 64 KiB decoded passes; one byte more is refused.
    let piece = vec![b'c'; 4096];
    let pieces: Vec<&[u8]> = vec![piece.as_slice(); MAX_BODY_BYTES / 4096];
    let body = fetch(vec![Step::Send(chunked(&pieces))]).await.unwrap();
    assert_eq!(body.len(), MAX_BODY_BYTES);
    let mut over = pieces.clone();
    over.push(b"x");
    assert_eq!(
        refusal(vec![Step::Send(chunked(&over))]).await,
        ErrorCode::ZapProviderInvalid
    );
    // One chunk that declares more than the cap is refused on its size line:
    // the server sends no chunk data and keeps the connection open.
    assert_eq!(
        refusal(chunked_raw(b"10001\r\n")).await,
        ErrorCode::ZapProviderInvalid
    );
    // The remaining room counts: 64 KiB, then one more one-byte chunk.
    let mut reply = chunked_head();
    reply.extend_from_slice(b"10000\r\n");
    reply.resize(reply.len() + MAX_BODY_BYTES, b'c');
    reply.extend_from_slice(b"\r\n1\r\n");
    assert_eq!(
        refusal(vec![Step::Send(reply)]).await,
        ErrorCode::ZapProviderInvalid
    );
}

#[tokio::test]
async fn za2_chunk_framing_rules() {
    let zeros = |count: usize| "0".repeat(count);
    let bad: Vec<Vec<u8>> = [
        // A chunk-size line over 32 bytes, with and without its line end.
        // Without one the client refuses at 32 bytes and does not wait.
        format!("{}5\r\nhello\r\n0\r\n\r\n", zeros(40)),
        zeros(40),
        format!("5;name={}\r\nhello\r\n0\r\n\r\n", "a".repeat(40)),
        // 30 digits and the line end are exactly 32 bytes: the line fits,
        // but a size is at most six hex digits.
        format!("{}5\r\nhello\r\n0\r\n\r\n", zeros(29)),
        format!("{}5\r\nhello\r\n0\r\n\r\n", zeros(6)),
        // No chunk extension, sign, prefix, space or other text.
        "5;x\r\nhello\r\n0\r\n\r\n".to_owned(),
        "+5\r\nhello\r\n0\r\n\r\n".to_owned(),
        "-5\r\nhello\r\n0\r\n\r\n".to_owned(),
        "0x5\r\nhello\r\n0\r\n\r\n".to_owned(),
        " 5\r\nhello\r\n0\r\n\r\n".to_owned(),
        "5 \r\nhello\r\n0\r\n\r\n".to_owned(),
        "five\r\nhello\r\n0\r\n\r\n".to_owned(),
        "\r\nhello\r\n0\r\n\r\n".to_owned(),
        // Chunk data must end in CRLF.
        "5\r\nhelloXX0\r\n\r\n".to_owned(),
        "5\r\nhello\n0\r\n\r\n".to_owned(),
        // Lines end in CRLF: a bare LF or a bare CR never ends one, so the
        // size line runs past 32 bytes.
        "5\nhello\n".repeat(5),
        "5\rhello\r".repeat(5),
    ]
    .into_iter()
    .map(String::into_bytes)
    .collect();
    for framing in &bad {
        assert_eq!(
            refusal(chunked_raw(framing)).await,
            ErrorCode::ZapProviderInvalid,
            "{:?}",
            String::from_utf8_lossy(framing)
        );
    }
    // An end of stream inside a chunk, after a chunk, or before the last one.
    for framing in [&b"5\r\nhel"[..], b"5\r\nhello", b"5\r\nhello\r\n", b"5"] {
        let mut script = chunked_raw(framing);
        script.push(Step::Close);
        assert_eq!(
            refusal(script).await,
            ErrorCode::ZapProviderInvalid,
            "{:?}",
            String::from_utf8_lossy(framing)
        );
    }
    // Control: the same builder with correct framing, and six hex digits.
    assert_eq!(
        fetch(chunked_raw(b"5\r\nhello\r\n0\r\n\r\n"))
            .await
            .unwrap(),
        b"hello"
    );
    assert_eq!(
        fetch(chunked_raw(b"000005\r\nhello\r\n000000\r\n\r\n"))
            .await
            .unwrap(),
        b"hello"
    );
}

#[tokio::test]
async fn za2_socket_cap_is_80_kib_in_total() {
    // One-byte chunks cost six bytes each on the wire, so the framing passes
    // the 80 KiB socket cap long before the decoded body nears 64 KiB.
    let one_byte_chunks = |count: usize| {
        let pieces: Vec<&[u8]> = vec![b"x"; count];
        chunked(&pieces)
    };
    let fits = one_byte_chunks(13_000);
    assert!(fits.len() < 80 * 1024);
    assert_eq!(fetch(vec![Step::Send(fits)]).await.unwrap().len(), 13_000);
    let over = one_byte_chunks(14_000);
    assert!(over.len() > 80 * 1024);
    assert_eq!(
        refusal(vec![Step::Send(over)]).await,
        ErrorCode::ZapProviderInvalid
    );
    // The cap covers headers and body together: 8 KiB of headers and a
    // 64 KiB body are 72 KiB and pass.
    let largest = padded_reply(MAX_HEADER_BYTES, &vec![b'b'; MAX_BODY_BYTES]);
    assert_eq!(largest.len(), 72 * 1024);
    assert_eq!(
        fetch(vec![Step::Send(largest)]).await.unwrap().len(),
        MAX_BODY_BYTES
    );
}

#[tokio::test]
async fn za2_framing_and_encoding_headers() {
    let reply = |headers: &[(&str, &str)], body: &[u8]| {
        let mut bytes = head("200 OK", headers);
        bytes.extend_from_slice(body);
        vec![Step::Send(bytes)]
    };
    let chunked_body = b"2\r\n{}\r\n0\r\n\r\n";
    let refused: Vec<(&str, Vec<Step>)> = vec![
        // A content encoding other than `identity`.
        (
            "gzip",
            reply(
                &[("Content-Encoding", "gzip"), ("Content-Length", "2")],
                b"{}",
            ),
        ),
        (
            "br",
            reply(
                &[("Content-Length", "2"), ("Content-Encoding", "br")],
                b"{}",
            ),
        ),
        (
            "deflate, chunked",
            reply(
                &[
                    ("Content-Encoding", "deflate"),
                    ("Transfer-Encoding", "chunked"),
                ],
                chunked_body,
            ),
        ),
        (
            "identity, gzip",
            reply(
                &[
                    ("Content-Encoding", "identity, gzip"),
                    ("Content-Length", "2"),
                ],
                b"{}",
            ),
        ),
        (
            "empty encoding",
            reply(&[("Content-Encoding", ""), ("Content-Length", "2")], b"{}"),
        ),
        // Exactly one of `Content-Length` and `Transfer-Encoding: chunked`.
        (
            "both",
            reply(
                &[("Content-Length", "2"), ("Transfer-Encoding", "chunked")],
                chunked_body,
            ),
        ),
        (
            "neither",
            reply(&[("Content-Type", "application/json")], b"{}"),
        ),
        (
            "two lengths",
            reply(&[("Content-Length", "2"), ("Content-Length", "2")], b"{}"),
        ),
        (
            "two transfer encodings",
            reply(
                &[
                    ("Transfer-Encoding", "chunked"),
                    ("Transfer-Encoding", "chunked"),
                ],
                chunked_body,
            ),
        ),
        (
            "gzip transfer encoding",
            reply(&[("Transfer-Encoding", "gzip, chunked")], chunked_body),
        ),
        (
            "identity transfer encoding",
            reply(&[("Transfer-Encoding", "identity")], b"{}"),
        ),
        // A length that is not plain decimal digits.
        ("signed length", reply(&[("Content-Length", "+2")], b"{}")),
        ("negative length", reply(&[("Content-Length", "-2")], b"{}")),
        ("hex length", reply(&[("Content-Length", "0x2")], b"{}")),
        ("list length", reply(&[("Content-Length", "2, 2")], b"{}")),
        ("spaced length", reply(&[("Content-Length", "2 2")], b"{}")),
        ("empty length", reply(&[("Content-Length", "")], b"{}")),
        (
            "long length",
            reply(&[("Content-Length", "000000002")], b"{}"),
        ),
    ];
    for (name, script) in refused {
        assert_eq!(
            refusal(script).await,
            ErrorCode::ZapProviderInvalid,
            "{name}"
        );
    }
    // A reply with neither framing header is refused even when the server
    // closes the connection after the body.
    let mut closed = reply(&[("Content-Type", "application/json")], b"{}");
    closed.push(Step::Close);
    assert_eq!(refusal(closed).await, ErrorCode::ZapProviderInvalid);

    // Controls: `identity` in any case, header names in any case, spaces
    // around a value.
    for script in [
        reply(
            &[("Content-Encoding", "identity"), ("Content-Length", "2")],
            b"{}",
        ),
        reply(
            &[("content-encoding", "IDENTITY"), ("content-length", " 2 ")],
            b"{}",
        ),
        reply(
            &[
                ("CONTENT-ENCODING", "Identity"),
                ("TRANSFER-ENCODING", "Chunked"),
            ],
            chunked_body,
        ),
    ] {
        assert_eq!(fetch(script).await.unwrap(), b"{}");
    }
}

#[tokio::test]
async fn za2_slow_and_stalled_replies_end_at_the_one_deadline() {
    assert_eq!(ZAP_DEADLINE, Duration::from_secs(5));
    // Every case would take 12 seconds or for ever without the deadline.
    let half_body = {
        let mut bytes = head("200 OK", &[("Content-Length", "100")]);
        bytes.extend_from_slice(&[b'a'; 50]);
        bytes
    };
    let mut drip = vec![Step::Send(head("200 OK", &[("Content-Length", "64")]))];
    for _ in 0..64 {
        drip.push(Step::Pause(Duration::from_millis(250)));
        drip.push(Step::Send(b"a".to_vec()));
    }
    let mut slow_chunks = vec![Step::Send(chunked_head())];
    for _ in 0..64 {
        slow_chunks.push(Step::Pause(Duration::from_millis(250)));
        slow_chunks.push(Step::Send(b"1\r\na\r\n".to_vec()));
    }
    slow_chunks.push(Step::Send(b"0\r\n\r\n".to_vec()));
    let slow_headers = vec![
        Step::Send(b"HTTP/1.1 200 OK\r\n".to_vec()),
        Step::Pause(Duration::from_secs(12)),
        Step::Send(b"Content-Length: 2\r\n\r\n{}".to_vec()),
    ];
    let scripts: Vec<(&str, Vec<Step>)> = vec![
        ("no reply", Vec::new()),
        ("slow headers", slow_headers),
        ("half a body", vec![Step::Send(half_body)]),
        ("a dripped body", drip),
        ("dripped chunks", slow_chunks),
    ];
    let timed = |name: &'static str, harness: Harness| async move {
        let started = Instant::now();
        let result = harness.get(PAY_URL).await;
        (name, code(result), started.elapsed(), harness)
    };
    let mut cases = Vec::new();
    for (name, script) in scripts {
        cases.push(timed(name, Harness::new(script).await));
    }
    // A resolver that never answers, and a dialer that never connects (three
    // validated addresses: the attempts share the connect budget and end
    // with it, a second before the deadline).
    let stalled_resolver = Harness::build(
        Server::start(ok(b"{}")).await,
        vec![Answer::Stall],
        0,
        false,
    );
    cases.push(timed("no DNS answer", stalled_resolver));
    let stalled_dialer = Harness::build(
        Server::start(ok(b"{}")).await,
        vec![Answer::Addresses(vec![PUBLIC_V4, PUBLIC_V6, PUBLIC_V4_B])],
        0,
        true,
    );
    cases.push(timed("no connection", stalled_dialer));

    for (name, code, elapsed, harness) in futures::future::join_all(cases).await {
        assert_eq!(code, ErrorCode::ZapProviderUnreachable, "{name}");
        if name == "no connection" {
            // Every validated address was tried, and the attempts ended with
            // the connect budget: before the deadline, not because of it.
            assert_eq!(harness.dialer.dials().len(), 3, "{name}");
            assert!(
                elapsed >= ZAP_CONNECT_BUDGET - Duration::from_millis(200)
                    && elapsed < ZAP_DEADLINE - Duration::from_millis(100),
                "{name}: {elapsed:?}"
            );
        } else {
            assert!(
                elapsed >= ZAP_DEADLINE - Duration::from_millis(200)
                    && elapsed < ZAP_DEADLINE + Duration::from_secs(4),
                "{name}: {elapsed:?}"
            );
        }
        // One resolution, and never a second connection to try again.
        assert_eq!(harness.resolver.hosts().len(), 1, "{name}");
        assert!(harness.server.connections() <= 1, "{name}");
    }

    // Control: a short pause inside the deadline is fine.
    let patient = vec![
        Step::Pause(Duration::from_millis(300)),
        Step::Send(head("200 OK", &[("Content-Length", "2")])),
        Step::Pause(Duration::from_millis(300)),
        Step::Send(b"{}".to_vec()),
    ];
    assert_eq!(fetch(patient).await.unwrap(), b"{}");
}

// ---- The building blocks over the wire --------------------------------------

/// `bitcoin::secp256k1::PublicKey`, named through a public projection because
/// `bitcoin` is not a direct dependency of this crate.
type NodePublicKey = <PayeePubKey as Deref>::Target;

/// The private key of the published BOLT 11 examples: a synthetic test key.
/// It guards nothing and is used only to sign fixture invoices here.
const NODE_SECRET_HEX: &str = "e126f68f7eafcc8b74f54d269fe206be715000f94dac067d1c04a8ca3b2db734";

/// A fixture invoice signed in the test. `description_hash` is the zap
/// request hash; `None` gives a plain description (a private tip).
fn build_invoice(
    currency: Currency,
    amount_msat: u64,
    description_hash: Option<[u8; 32]>,
) -> String {
    let secp = Default::default();
    let secret = NODE_SECRET_HEX.parse().unwrap();
    let _node: NodePublicKey = NodePublicKey::from_secret_key(&secp, &secret);
    let builder = InvoiceBuilder::new(currency).amount_milli_satoshis(amount_msat);
    let builder = match description_hash {
        Some(hash) => {
            let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
            builder.description_hash(hex.parse().unwrap())
        }
        None => builder.description("tip".to_owned()),
    };
    builder
        .payment_hash("11".repeat(32).parse().unwrap())
        .payment_secret(PaymentSecret([7; 32]))
        .duration_since_epoch(Duration::from_secs(NOW))
        .min_final_cltv_expiry_delta(144)
        .build_signed(|hash| secp.sign_ecdsa_recoverable(hash, &secret))
        .unwrap()
        .to_string()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
            out.push(u8::from_str_radix(pair, 16).unwrap());
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// The request target of a captured request.
fn target_of(request: &str) -> &str {
    request.split(' ').nth(1).unwrap()
}

fn query_value<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn pay_request_body(provider: &Keys, callback: &str) -> Vec<u8> {
    json!({
        "tag": "payRequest",
        "callback": callback,
        "minSendable": 1000,
        "maxSendable": 100_000_000u64,
        "metadata": "[[\"text/plain\",\"tip alice\"]]",
        "commentAllowed": 100,
        "allowsNostr": true,
        "nostrPubkey": provider.public_key().to_hex(),
    })
    .to_string()
    .into_bytes()
}

fn invoice_body(pr: &str) -> Vec<u8> {
    json!({ "pr": pr, "routes": [] }).to_string().into_bytes()
}

#[tokio::test]
async fn zap_flow_over_the_wire_sends_the_bytes_it_hashed() {
    let provider = Keys::generate();
    let recipient = Keys::generate().public_key();
    let address = parse_lud16("alice@pay.example.test").unwrap();
    let relays = vec!["wss://relay.example.test".to_owned()];
    // The request is built first, so the scripted provider can answer with
    // an invoice that commits to it, as a real provider would.
    let comment = "thanks & <more> \u{1F44D} \"quoted\"";
    let request = anonymous_zap_request(&ZapRequestParts {
        recipient,
        relays: &relays,
        amount_sat: 21,
        address: &address,
        comment,
        created_at: NOW,
    })
    .unwrap();
    let pr = build_invoice(Currency::Bitcoin, 21_000, Some(*request.sha256()));
    let server = Server::routed(vec![
        (
            "/.well-known/lnurlp/alice",
            ok(&pay_request_body(
                &provider,
                "https://cb.example.test/lnurlp/callback?session=1",
            )),
        ),
        ("/lnurlp/callback", ok(&invoice_body(&pr))),
    ])
    .await;
    let harness = Harness::with(server, vec![PUBLIC_V4], 0);

    // LUD-06 steps 2 and 3.
    let pay = guarded(harness.client.pay_request(&address)).await.unwrap();
    assert!(pay.can_zap());
    assert_eq!(pay.nostr_pubkey, Some(provider.public_key()));
    assert_eq!((pay.min_sat, pay.max_sat), (1, 100_000));
    assert_eq!(pay.callback_domain(), "cb.example.test");

    // Steps 5 and 6, and the invoice checks.
    let callback = pay.zap_callback(&request).unwrap();
    let invoice = guarded(harness.client.invoice(
        &callback,
        request.amount_msat(),
        InvoiceBinding::ZapRequest(request.sha256()),
    ))
    .await
    .unwrap();
    assert_eq!(invoice.as_str(), pr);
    assert_eq!(invoice.amount_msat(), 21_000);
    assert!(invoice.qr().is_some());
    ReceiptExpectation::new(&pay, &address, &request, &invoice).unwrap();

    // Two requests, each to its own host, each resolved once and validated.
    assert_eq!(
        harness.resolver.hosts(),
        ["pay.example.test", "cb.example.test"]
    );
    let hosts: Vec<String> = harness
        .dialer
        .dials()
        .into_iter()
        .map(|(_, host)| host)
        .collect();
    assert_eq!(hosts, ["pay.example.test", "cb.example.test"]);
    let requests = harness.server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].contains("\r\nHost: cb.example.test\r\n"));

    // The callback: the provider's own query kept, then `amount`, `nostr`
    // and `lnurl`, every value percent-encoded down to the unreserved set.
    let target = target_of(&requests[1]);
    assert!(
        target.starts_with("/lnurlp/callback?session=1&amount=21000&nostr=%7B%22"),
        "{target}"
    );
    let appended = target.strip_prefix("/lnurlp/callback?session=1&").unwrap();
    assert!(
        appended
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~%=&".contains(&b)),
        "{appended}"
    );
    let names: Vec<&str> = appended
        .split('&')
        .map(|pair| pair.split_once('=').unwrap().0)
        .collect();
    assert_eq!(names, ["amount", "nostr", "lnurl"]);
    // The bytes hashed are the bytes sent: what the provider received
    // decodes to exactly the serialised request, whose SHA-256 is the
    // invoice's description hash.
    let sent = percent_decode(query_value(target, "nostr").unwrap());
    assert_eq!(sent, request.json());
    let hash: [u8; 32] = Sha256::digest(sent.as_bytes()).into();
    assert_eq!(&hash, request.sha256());
    let event: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(event["kind"], json!(9734));
    assert_eq!(event["content"], json!(comment));
    assert_eq!(query_value(target, "lnurl"), Some(address.lnurl.as_str()));
    assert_eq!(query_value(target, "amount"), Some("21000"));
}

/// One character of the data part changed: the checksum no longer holds.
fn altered(pr: &str) -> String {
    let mut bytes = pr.as_bytes().to_vec();
    let index = bytes.len() / 2;
    bytes[index] = if bytes[index] == b'q' { b'p' } else { b'q' };
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
async fn an_invoice_that_fails_a_check_is_never_returned() {
    let callback = ZapUrl::parse("https://pay.example.test/lnurlp/callback?amount=21000").unwrap();
    let hash = [0x5a; 32];
    let valid = build_invoice(Currency::Bitcoin, 21_000, Some(hash));
    let regtest = build_invoice(Currency::Regtest, 21_000, Some(hash));
    let cases: Vec<(&str, Vec<u8>, ErrorCode)> = vec![
        (
            "another amount",
            invoice_body(&build_invoice(Currency::Bitcoin, 42_000, Some(hash))),
            ErrorCode::ZapInvoiceMismatch,
        ),
        (
            "another request",
            invoice_body(&build_invoice(Currency::Bitcoin, 21_000, Some([0x11; 32]))),
            ErrorCode::ZapInvoiceMismatch,
        ),
        (
            "a description instead of the hash",
            invoice_body(&build_invoice(Currency::Bitcoin, 21_000, None)),
            ErrorCode::ZapInvoiceMismatch,
        ),
        (
            "regtest",
            invoice_body(&regtest),
            ErrorCode::ZapInvoiceInvalid,
        ),
        (
            "not an invoice",
            invoice_body("lnbc210n1notaninvoice"),
            ErrorCode::ZapInvoiceInvalid,
        ),
        (
            "an altered invoice",
            invoice_body(&altered(&valid)),
            ErrorCode::ZapInvoiceInvalid,
        ),
        (
            "no pr",
            b"{\"routes\":[]}".to_vec(),
            ErrorCode::ZapProviderInvalid,
        ),
        (
            "pr is not a string",
            b"{\"pr\":21000}".to_vec(),
            ErrorCode::ZapProviderInvalid,
        ),
        (
            "not json",
            b"<html>".to_vec(),
            ErrorCode::ZapProviderInvalid,
        ),
        (
            "an error reply",
            b"{\"status\":\"ERROR\",\"reason\":\"<b>pay me elsewhere</b>\"}".to_vec(),
            ErrorCode::ZapProviderError,
        ),
    ];
    for (name, body, expected) in cases {
        let harness = Harness::new(ok(&body)).await;
        let error = guarded(harness.client.invoice(
            &callback,
            21_000,
            InvoiceBinding::ZapRequest(&hash),
        ))
        .await
        .expect_err(name);
        assert_eq!(error.code, expected, "{name}");
        assert_eq!(harness.server.connections(), 1, "{name}");
        // A fixed message: nothing the provider wrote is in it.
        assert!(!error.message.contains("pay me elsewhere"), "{name}");
        assert!(!error.message.contains('<'), "{name}");
    }

    // Control: the same route with the valid invoice.
    let harness = Harness::new(ok(&invoice_body(&valid))).await;
    let invoice = guarded(harness.client.invoice(
        &callback,
        21_000,
        InvoiceBinding::ZapRequest(&hash),
    ))
    .await
    .unwrap();
    assert_eq!(invoice.as_str(), valid);
    assert_eq!(invoice.expires_at(), NOW + 3600);

    // ZA10 (c) over the wire: only a client built with test parts for that
    // network takes the regtest invoice the mainnet client refused above.
    let server = Server::start(ok(&invoice_body(&regtest))).await;
    let client = ZapClient::with_test_parts(
        LoopbackDialer::new(server.address, 0, false),
        FakeResolver::new(vec![Answer::Addresses(vec![PUBLIC_V4])]),
        Arc::new(FixedClock(NOW)),
        ZapNetwork::Regtest,
    );
    let invoice = guarded(client.invoice(&callback, 21_000, InvoiceBinding::ZapRequest(&hash)))
        .await
        .unwrap();
    assert_eq!(invoice.as_str(), regtest);
}

#[tokio::test]
async fn a_private_tip_sends_amount_and_comment_only() {
    let provider = Keys::generate();
    let address = parse_lud16("alice@pay.example.test").unwrap();
    // A private tip's invoice carries a plain description: it is not bound
    // to a zap request, because there is none.
    let pr = build_invoice(Currency::Bitcoin, 21_000, None);
    let server = Server::routed(vec![
        (
            "/.well-known/lnurlp/alice",
            ok(&pay_request_body(
                &provider,
                "https://pay.example.test/lnurlp/callback",
            )),
        ),
        ("/lnurlp/callback", ok(&invoice_body(&pr))),
    ])
    .await;
    let harness = Harness::with(server, vec![PUBLIC_V4], 0);
    let pay = guarded(harness.client.pay_request(&address)).await.unwrap();
    let url = pay.private_callback(21, "hi there").unwrap();
    let invoice = guarded(
        harness
            .client
            .invoice(&url, 21_000, InvoiceBinding::PrivateTip),
    )
    .await
    .unwrap();
    assert_eq!(invoice.as_str(), pr);
    let requests = harness.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        target_of(&requests[1]),
        "/lnurlp/callback?amount=21000&comment=hi%20there"
    );
    assert!(!requests[1].contains("nostr="));
    assert!(!requests[1].contains("lnurl="));
    // Control: the same invoice is refused when a zap request must be bound.
    assert_eq!(
        code(
            guarded(
                harness
                    .client
                    .invoice(&url, 21_000, InvoiceBinding::ZapRequest(&[0x5a; 32]))
            )
            .await
        ),
        ErrorCode::ZapInvoiceMismatch
    );
}

#[tokio::test]
async fn the_callback_host_is_under_the_same_policy() {
    let provider = Keys::generate();
    let address = parse_lud16("alice@pay.example.test").unwrap();
    let server = Server::routed(vec![(
        "/.well-known/lnurlp/alice",
        ok(&pay_request_body(
            &provider,
            "https://cb.example.test/lnurlp/callback",
        )),
    )])
    .await;
    // The first host resolves to a public address; the callback host, which
    // the provider chose, resolves to this PC.
    let harness = Harness::build(
        server,
        vec![
            Answer::Addresses(vec![PUBLIC_V4]),
            Answer::Addresses(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
        ],
        0,
        false,
    );
    let pay = guarded(harness.client.pay_request(&address)).await.unwrap();
    let url = pay.private_callback(21, "").unwrap();
    assert_eq!(
        code(
            guarded(
                harness
                    .client
                    .invoice(&url, 21_000, InvoiceBinding::PrivateTip)
            )
            .await
        ),
        ErrorCode::ZapHostRefused
    );
    assert_eq!(
        harness.resolver.hosts(),
        ["pay.example.test", "cb.example.test"]
    );
    // Only the pay request was ever dialled.
    assert_eq!(harness.dialer.dials().len(), 1);
    assert_eq!(harness.server.connections(), 1);

    // A callback URL that fails the offline rules is refused before any
    // request: the pay request itself is refused.
    for callback in [
        "http://cb.example.test/callback",
        "https://127.0.0.1/callback",
        "https://localhost/callback",
        "https://cb.example.test:8443/callback",
        "https://user@cb.example.test/callback",
    ] {
        let server = Server::start(ok(&pay_request_body(&provider, callback))).await;
        let harness = Harness::with(server, vec![PUBLIC_V4], 0);
        assert_eq!(
            code(guarded(harness.client.pay_request(&address)).await),
            ErrorCode::ZapHostRefused,
            "{callback}"
        );
        assert_eq!(harness.server.connections(), 1, "{callback}");
    }
}

// ---- ZA2b: the production TLS configuration ----------------------------------

/// What the TLS test server saw of one connection.
#[derive(Debug, Clone, PartialEq)]
enum Handshake {
    Completed {
        version: Option<ProtocolVersion>,
        server_name: Option<String>,
        alpn: Option<Vec<u8>>,
    },
    Failed,
}

/// A loopback TLS 1.3 server that presents the synthetic leaf for
/// `pay.example.test`, then serves like `Server`. Built with the `ring`
/// provider explicitly, as the client is; no process default is installed.
struct TlsServer {
    address: SocketAddr,
    handshakes: Arc<Mutex<Vec<Handshake>>>,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl TlsServer {
    async fn start(script: Vec<Step>) -> Self {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(TEST_LEAF_DER.to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_LEAF_KEY_DER.to_vec())),
            )
            .unwrap();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let routes: Routes = Arc::new(vec![("/".to_owned(), script)]);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let handshakes = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (seen, served) = (handshakes.clone(), requests.clone());
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (acceptor, routes) = (acceptor.clone(), routes.clone());
                let (seen, served) = (seen.clone(), served.clone());
                tokio::spawn(async move {
                    match acceptor.accept(socket).await {
                        Ok(stream) => {
                            let connection = stream.get_ref().1;
                            seen.lock().unwrap().push(Handshake::Completed {
                                version: connection.protocol_version(),
                                server_name: connection.server_name().map(str::to_owned),
                                alpn: connection.alpn_protocol().map(<[u8]>::to_vec),
                            });
                            serve(stream, routes, served).await;
                        }
                        Err(_) => seen.lock().unwrap().push(Handshake::Failed),
                    }
                });
            }
        });
        Self {
            address,
            handshakes,
            requests,
            task,
        }
    }

    /// Waits for the server side of the handshakes to be recorded.
    async fn handshakes(&self, count: usize) -> Vec<Handshake> {
        let started = Instant::now();
        loop {
            let seen = self.handshakes.lock().unwrap().clone();
            if seen.len() >= count || started.elapsed() > QUICK {
                return seen;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn test_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(TEST_CA_DER.to_vec()))
        .unwrap();
    roots
}

/// A dial through the real TLS dialer, bounded by the test.
async fn tls_dial(
    dialer: &TlsDialer,
    address: SocketAddr,
    host: &str,
) -> Result<ZapStream, DialError> {
    timeout(QUICK, dialer.dial(address, host))
        .await
        .expect("the TLS dial timed out instead of failing")
}

fn dial_error(result: Result<ZapStream, DialError>) -> DialError {
    match result {
        Ok(_) => panic!("the dial succeeded"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn za2b_production_dialer_fails_tls_against_a_plain_tcp_server() {
    // A plain server: it reads what the client sends first and answers in
    // clear text, then keeps the connection open.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut first = [0u8; 1024];
        let read = socket.read(&mut first).await.unwrap();
        let _ = socket
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            .await;
        let mut rest = [0u8; 1024];
        let _ = timeout(HOLD, socket.read(&mut rest)).await;
        first[..read].to_vec()
    });
    let dialer = TlsDialer::production();
    let started = Instant::now();
    let error = dial_error(tls_dial(&dialer, address, "pay.example.test").await);
    // A TLS error, at once: not a timeout and not a completed connection.
    assert!(matches!(error, DialError::Tls(_)), "{error:?}");
    assert!(started.elapsed() < QUICK);
    // What the client sent first was a TLS handshake record, not a request.
    let first = timeout(GUARD, server).await.unwrap().unwrap();
    assert_eq!(first.first(), Some(&0x16), "{first:?}");
    assert!(!first.windows(4).any(|four| four == b"GET "));

    // Through the client the same failure is `ZAP_PROVIDER_UNREACHABLE`, and
    // the HTTP request is never written in clear text.
    let plain = Server::start(ok(b"{}")).await;
    let client = ZapClient::with_test_parts(
        Arc::new(RedirectedTls::new(TlsDialer::production(), plain.address)),
        FakeResolver::new(vec![Answer::Addresses(vec![PUBLIC_V4])]),
        Arc::new(FixedClock(NOW)),
        ZapNetwork::Mainnet,
    );
    let result = guarded(client.get(&ZapUrl::parse(PAY_URL).unwrap())).await;
    assert_eq!(code(result), ErrorCode::ZapProviderUnreachable);
    assert_eq!(plain.connections(), 1);
    assert!(
        plain
            .requests()
            .iter()
            .all(|request| !request.contains("GET "))
    );
}

#[tokio::test]
async fn za2b_production_dialer_refuses_a_certificate_from_an_unknown_ca() {
    let server = TlsServer::start(ok(b"{}")).await;
    let dialer = TlsDialer::production();
    let error = dial_error(tls_dial(&dialer, server.address, "pay.example.test").await);
    // The leaf is for the right name and is signed by the synthetic CA,
    // which the bundled web roots do not hold.
    assert!(
        matches!(
            error,
            DialError::Tls(rustls::Error::InvalidCertificate(
                CertificateError::UnknownIssuer
            ))
        ),
        "{error:?}"
    );
    assert_eq!(server.handshakes(1).await, [Handshake::Failed]);
    assert!(server.requests.lock().unwrap().is_empty());

    // A host that is not a DNS name is refused before any connection.
    for host in ["127.0.0.1", "::1", "[::1]", ""] {
        let error = dial_error(tls_dial(&dialer, server.address, host).await);
        assert!(matches!(error, DialError::ServerName), "{host}: {error:?}");
    }
    assert_eq!(server.handshakes(1).await.len(), 1);
}

/// The real TLS dialer, pointed at the loopback TLS server whatever address
/// it is handed. The host, and so the server name, is the client's.
struct RedirectedTls {
    inner: TlsDialer,
    target: SocketAddr,
    dials: Mutex<Vec<(SocketAddr, String)>>,
}

impl RedirectedTls {
    fn new(inner: TlsDialer, target: SocketAddr) -> Self {
        Self {
            inner,
            target,
            dials: Mutex::new(Vec::new()),
        }
    }
}

impl ZapDialer for RedirectedTls {
    fn dial<'a>(
        &'a self,
        address: SocketAddr,
        host: &'a str,
    ) -> Boxed<'a, Result<ZapStream, DialError>> {
        self.dials.lock().unwrap().push((address, host.to_owned()));
        self.inner.dial(self.target, host)
    }
}

#[tokio::test]
async fn za2b_the_same_config_with_the_test_ca_completes_for_the_right_name_only() {
    let server = TlsServer::start(ok(b"{\"tls\":true}")).await;
    // Control for the two refusals above: the same dialer, its configuration
    // built by the same function, with the synthetic CA as the only root.
    let dialer = TlsDialer::with_test_roots(test_roots());
    let stream = match tls_dial(&dialer, server.address, "pay.example.test").await {
        Ok(stream) => stream,
        Err(error) => panic!("the handshake failed: {error:?}"),
    };
    // The stream is kept until the server has recorded its side.
    assert_eq!(
        server.handshakes(1).await,
        [Handshake::Completed {
            version: Some(ProtocolVersion::TLSv1_3),
            server_name: Some("pay.example.test".to_owned()),
            alpn: Some(b"http/1.1".to_vec()),
        }]
    );
    drop(stream);

    // The server name is checked: the same certificate under another name.
    for host in [
        "other.example.test",
        "example.test",
        "pay.example.test.evil.test",
    ] {
        let error = dial_error(tls_dial(&dialer, server.address, host).await);
        assert!(
            matches!(
                error,
                DialError::Tls(rustls::Error::InvalidCertificate(
                    CertificateError::NotValidForName
                        | CertificateError::NotValidForNameContext { .. }
                ))
            ),
            "{host}: {error:?}"
        );
    }

    // A whole GET over real TLS 1.3 through the client.
    let server = TlsServer::start(ok(b"{\"tls\":true}")).await;
    let redirected = Arc::new(RedirectedTls::new(
        TlsDialer::with_test_roots(test_roots()),
        server.address,
    ));
    let resolver = FakeResolver::new(vec![Answer::Addresses(vec![PUBLIC_V4])]);
    let client = ZapClient::with_test_parts(
        redirected.clone(),
        resolver.clone(),
        Arc::new(FixedClock(NOW)),
        ZapNetwork::Mainnet,
    );
    let body = guarded(client.get(&ZapUrl::parse(PAY_URL).unwrap()))
        .await
        .unwrap();
    assert_eq!(body, b"{\"tls\":true}");
    assert_eq!(
        *redirected.dials.lock().unwrap(),
        [(
            SocketAddr::new(PUBLIC_V4, 443),
            "pay.example.test".to_owned()
        )]
    );
    assert_eq!(
        server.handshakes(1).await,
        [Handshake::Completed {
            version: Some(ProtocolVersion::TLSv1_3),
            server_name: Some("pay.example.test".to_owned()),
            alpn: Some(b"http/1.1".to_vec()),
        }]
    );
    let requests = server.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /.well-known/lnurlp/alice HTTP/1.1\r\n"));

    // The same client asked for a host the certificate does not name: the
    // handshake fails and nothing is sent.
    let other = ZapUrl::parse("https://other.example.test/.well-known/lnurlp/alice").unwrap();
    assert_eq!(
        code(guarded(client.get(&other)).await),
        ErrorCode::ZapProviderUnreachable
    );
    assert_eq!(server.requests.lock().unwrap().len(), 1);

    // The configuration itself: HTTP/1.1 by ALPN, the `ring` provider with
    // TLS 1.3 suites only, no session resumption state to carry over.
    let config = tls_client_config(test_roots()).unwrap();
    assert_eq!(config.alpn_protocols, [b"http/1.1".to_vec()]);
    assert!(!config.crypto_provider().cipher_suites.is_empty());
    for suite in &config.crypto_provider().cipher_suites {
        assert!(suite.tls13().is_some(), "{suite:?}");
    }
    assert!(!config.enable_early_data);
}

// ---- Source scans: ZA2b (d) and ZA10 (a) for this crate ----------------------

fn source_files(dir: &Path, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            source_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// Every `.rs` file under `crates/nosblox-social/src`, comments included.
fn sources() -> Vec<(String, String)> {
    let mut out = Vec::new();
    source_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    assert!(out.len() > 20, "the scan found only {} files", out.len());
    out
}

/// The same files without their whole-line comments.
fn code_only(sources: &[(String, String)]) -> Vec<(String, String)> {
    sources
        .iter()
        .map(|(name, text)| {
            let code: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            (name.clone(), code.join("\n"))
        })
        .collect()
}

/// The files that hold `needle`, once per occurrence.
fn holders(sources: &[(String, String)], needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (name, text) in sources {
        for _ in text.matches(needle) {
            found.push(name.clone());
        }
    }
    found
}

#[test]
fn za2b_no_custom_verifier_and_one_caller_of_the_tls_config_function() {
    let sources = sources();
    // No way around certificate checks anywhere in the crate.
    for needle in [
        "dangerous(",
        "danger::",
        "ServerCertVerifier",
        "with_custom_certificate_verifier",
        "set_certificate_verifier",
    ] {
        assert_eq!(holders(&sources, needle), [""; 0], "{needle}");
    }
    // The default-provider builder is never used (section 4, rule 3).
    assert_eq!(holders(&sources, "ClientConfig::builder()"), [""; 0]);
    // One function builds the configuration: its definition and one caller,
    // both in the client's file. The bundled web roots are named once.
    assert_eq!(
        holders(&sources, "tls_client_config("),
        ["zap_http.rs", "zap_http.rs"]
    );
    assert_eq!(
        holders(&sources, "pub fn tls_client_config("),
        ["zap_http.rs"]
    );
    assert_eq!(holders(&sources, "TLS_SERVER_ROOTS"), ["zap_http.rs"]);
    assert_eq!(
        holders(&sources, "ClientConfig::builder_with_provider("),
        ["zap_http.rs"]
    );
    // TLS 1.3 is the only version named.
    assert_eq!(holders(&sources, "rustls::version::TLS13"), ["zap_http.rs"]);
    assert_eq!(holders(&sources, "TLS12"), [""; 0]);
}

#[test]
fn za10a_the_test_seam_is_named_only_where_it_is_defined() {
    // Comments may explain the seam; only code can use it.
    let sources = code_only(&sources());
    // Each test-only constructor appears once in `src`: its definition.
    // Nothing in the crate calls it, in any build profile.
    for (name, definition) in [
        ("with_test_parts", "pub fn with_test_parts("),
        ("with_test_roots", "pub fn with_test_roots("),
    ] {
        assert_eq!(holders(&sources, name), ["zap_http.rs"], "{name}");
        assert_eq!(holders(&sources, definition), ["zap_http.rs"], "{name}");
    }
    // The production constructor hard-codes its four parts.
    let (_, http) = sources
        .iter()
        .find(|(name, _)| name == "zap_http.rs")
        .unwrap();
    let production = http
        .split("pub fn production() -> Self {")
        .nth(2)
        .expect("ZapClient::production comes after TlsDialer::production");
    let production = &production[..production.find("\n    }").unwrap()];
    for part in [
        "TlsDialer::production()",
        "SystemResolver",
        "SystemClock",
        "ZapNetwork::Mainnet",
    ] {
        assert!(production.contains(part), "{part} is missing: {production}");
    }
    // No configuration, environment variable or build profile reaches the
    // client, the policy, the invoice checks or the LNURL code.
    for file in [
        "zap_http.rs",
        "zap_policy.rs",
        "zap_invoice.rs",
        "zap_lnurl.rs",
    ] {
        let (_, text) = sources.iter().find(|(name, _)| name == file).unwrap();
        for needle in [
            "std::env",
            "env::var",
            "env!(",
            "debug_assertions",
            "cfg!(",
            "allow_loopback",
            "SocialConfig",
            "NOSBLOX_",
            // Nor a file: nothing on disk can switch a check either.
            "std::fs",
            "File::",
            "Path::new",
            "read_to_string",
            ".exists()",
        ] {
            assert!(!text.contains(needle), "{file} holds {needle}");
        }
    }
    // Control: the scan reads the files and finds what is there.
    assert_eq!(holders(&sources, "pub fn production() -> Self {").len(), 2);
    assert!(!holders(&sources, "allow_loopback_ws").is_empty());
}

// ---- Regtest lab (3.15): ZL1 and ZL2 -----------------------------------------

/// ZL2, every build: the lab parts exist only behind the cargo feature, the
/// feature is off by default, and the one variable a lab build reads is named
/// in the lab module alone.
#[test]
fn zl2_the_lab_client_exists_only_behind_its_feature() {
    let sources = code_only(&sources());
    // The module is declared once, in `lib.rs`, on the line after its gate.
    let (_, lib) = sources.iter().find(|(name, _)| name == "lib.rs").unwrap();
    assert_eq!(lib.matches("zap_lab").count(), 1);
    assert!(lib.contains("#[cfg(feature = \"zap-lab\")]\npub mod zap_lab;"));
    // Outside the module itself, only the client's file names it, and every
    // line that does sits directly under the feature gate.
    let mut named: Vec<&str> = sources
        .iter()
        .filter(|(_, text)| text.contains("zap_lab"))
        .map(|(name, _)| name.as_str())
        .collect();
    named.sort_unstable();
    assert_eq!(named, ["lib.rs", "zap_http.rs"]);
    let (_, http) = sources
        .iter()
        .find(|(name, _)| name == "zap_http.rs")
        .unwrap();
    let lines: Vec<&str> = http.lines().collect();
    let gate = "#[cfg(feature = \"zap-lab\")]";
    let mut uses = 0;
    for (index, line) in lines.iter().enumerate() {
        if line.contains("zap_lab::") {
            uses += 1;
            let gated = (1..=12).any(|back| index >= back && lines[index - back].trim() == gate);
            assert!(
                gated,
                "line {} is not behind the feature: {line}",
                index + 1
            );
        }
    }
    assert_eq!(
        uses, 4,
        "for_build, the resolver, the address rule and the port"
    );
    // The lab constructor: one definition, gated, and one caller (`for_build`).
    assert_eq!(holders(&sources, "pub fn lab("), ["zap_http.rs"]);
    assert!(http.contains(&format!(
        "{gate}\n    #[doc(hidden)]\n    pub fn lab(roots: RootCertStore) -> Self {{"
    )));
    assert_eq!(holders(&sources, "Self::lab("), ["zap_http.rs"]);
    assert!(http.contains(&format!(
        "{gate}\n        let client = Self::lab(crate::zap_lab::roots());"
    )));
    // The only other address rule than `check_addresses` is the lab's.
    assert_eq!(holders(&sources, "addresses: check_addresses,").len(), 2);
    assert_eq!(
        holders(&sources, "addresses: crate::zap_lab::lab_addresses,"),
        ["zap_http.rs"]
    );
    // The port: the normal constructors dial the fixed 443, and only the
    // gated lab constructor takes the lab's port (8443 off Windows).
    assert!(http.contains("const HTTPS_PORT: u16 = 443;"));
    assert_eq!(http.matches("port: HTTPS_PORT,").count(), 2);
    assert_eq!(
        holders(&sources, "port: crate::zap_lab::LAB_HTTPS_PORT,"),
        ["zap_http.rs"]
    );
    assert_eq!(holders(&sources, "self.port").len(), 1);
    assert_eq!(holders(&sources, "LAB_HTTPS_PORT").len(), 2);
    // The variable a lab build reads is named in the lab module only, and no
    // other zap file reads the environment (ZA10 a covers the four files).
    assert_eq!(holders(&sources, "NOSBLOX_ZAP_LAB_DIR"), ["zap_lab.rs"]);
    // The client's file names the regtest network twice, both times behind
    // the gate: the lab constructor and the lab branch of `build_network`.
    assert_eq!(http.matches("ZapNetwork::Regtest").count(), 2);
    // No other source file names a test network as a value at all.
    assert_eq!(holders(&sources, "ZapNetwork::Regtest").len(), 2);
    assert_eq!(holders(&sources, "ZapNetwork::Testnet"), [""; 0]);
    assert_eq!(holders(&sources, "ZapNetwork::Signet"), [""; 0]);
    // The lab relay rule (relay sockets on this PC only) is compiled only
    // behind the gate: its definition and its two callers.
    let mut relay_rule = 0;
    for (name, text) in &sources {
        // The rule's own unit tests sit in a module that is gated as a whole.
        let text = text
            .split("#[cfg(all(test, feature = \"zap-lab\"))]")
            .next()
            .unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if line.contains("lab_relay(") {
                relay_rule += 1;
                let gated = (1..=4).any(|back| index >= back && lines[index - back].trim() == gate);
                assert!(gated, "{name} line {}: {line}", index + 1);
            }
        }
    }
    assert_eq!(
        relay_rule, 3,
        "transport.rs (the rule and the dial) and remote.rs"
    );
    assert!(http.contains(&format!(
        "{gate}
        let network = ZapNetwork::Regtest;"
    )));
    // The feature is declared, and it is not a default feature.
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    assert!(manifest.contains("\n[features]\ndefault = []\n"));
    assert!(manifest.contains("\nzap-lab = []\n"));
    // Nothing else in the manifest turns it on.
    assert_eq!(manifest.matches("zap-lab").count(), 1, "{manifest}");
}

#[cfg(feature = "zap-lab")]
mod lab {
    use super::*;
    use nosblox_social::zap_lab::{
        LAB_CA_FILE, LAB_HOST, LabResolver, lab_addresses, roots_from_dir,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "nosblox-zap-lab-{tag}-{}-{}",
                std::process::id(),
                Keys::generate().public_key().to_hex()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// ZL1: the lab resolver knows one name and never asks DNS.
    #[tokio::test]
    async fn zl1_the_lab_resolver_knows_one_name() {
        assert_eq!(LAB_HOST, "pay.nosblox-lab.test");
        assert_eq!(
            LabResolver.resolve(LAB_HOST).await.unwrap(),
            [IpAddr::V4(Ipv4Addr::LOCALHOST)]
        );
        for host in [
            "pay.example.com",
            "nosblox-lab.test",
            "x.pay.nosblox-lab.test",
            "pay.nosblox-lab.test.example.com",
            "localhost",
            "",
        ] {
            assert!(LabResolver.resolve(host).await.is_err(), "{host}");
        }
    }

    /// ZL1: the lab address rule accepts 127.0.0.1 alone.
    #[test]
    fn zl1_the_lab_address_rule_accepts_one_loopback_address() {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(lab_addresses(&[loopback]).is_ok());
        for refused in [
            vec![],
            vec![PUBLIC_V4],
            vec![loopback, PUBLIC_V4],
            vec![loopback, loopback],
            vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))],
            vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))],
            vec![IpAddr::V6(Ipv6Addr::LOCALHOST)],
        ] {
            assert_eq!(
                code(lab_addresses(&refused)),
                ErrorCode::ZapHostRefused,
                "{refused:?}"
            );
        }
    }

    /// ZL1: a lab client asks for no other host. The refusal is the
    /// resolver's, so it comes at once and no socket is opened.
    #[tokio::test]
    async fn zl1_the_lab_client_requests_no_other_host() {
        let client = ZapClient::lab(RootCertStore::empty());
        for url in [
            "https://pay.example.com/.well-known/lnurlp/tips",
            "https://nosblox-lab.test/x",
        ] {
            let started = Instant::now();
            let result = client.get(&ZapUrl::parse(url).unwrap()).await;
            assert_eq!(code(result), ErrorCode::ZapProviderUnreachable, "{url}");
            assert!(started.elapsed() < QUICK, "{url}");
        }
    }

    /// ZL1: the lab roots are the one CA file or nothing. No failure falls
    /// back to any other root.
    #[test]
    fn zl1_the_lab_roots_are_one_file_or_empty() {
        let dir = TempDir::new("roots");
        // No file.
        assert!(roots_from_dir(&dir.0).is_empty());
        // Not a certificate.
        std::fs::write(dir.0.join(LAB_CA_FILE), b"not a certificate").unwrap();
        assert!(roots_from_dir(&dir.0).is_empty());
        // Too large to be one.
        std::fs::write(dir.0.join(LAB_CA_FILE), vec![0x30; 16 * 1024 + 1]).unwrap();
        assert!(roots_from_dir(&dir.0).is_empty());
        // A CA certificate: exactly one root.
        std::fs::write(dir.0.join(LAB_CA_FILE), TEST_CA_DER).unwrap();
        assert_eq!(roots_from_dir(&dir.0).len(), 1);
        // A folder that does not exist.
        assert!(roots_from_dir(&dir.0.join("absent")).is_empty());
    }
}

// ---- Synthetic TLS test keys --------------------------------------------------
//
// SYNTHETIC TEST KEYS. They guard nothing, name no real host and are used only
// by the ZA2b tests above. Made once, offline, on 2026-11-15 with the OpenSSL
// 3.2.4 that ships with Git for Windows (ECDSA P-256, SHA-256):
//
// - `TEST_CA_DER`: a self-signed CA, "nosblox synthetic test CA (not a real
//   authority)", `CA:TRUE`, valid 2026-11-15 to 2127-01-30. Its private key
//   was deleted after signing the leaf, so no other certificate can be issued
//   under it.
// - `TEST_LEAF_DER`: a server certificate for `DNS:pay.example.test` only
//   (`.test` is reserved and never resolves), `serverAuth`, signed by that CA,
//   valid 2026-11-15 to 2127-01-30.
// - `TEST_LEAF_KEY_DER`: the leaf's private key, PKCS#8.
const TEST_CA_DER: [u8; 448] = [
    0x30, 0x82, 0x01, 0xbc, 0x30, 0x82, 0x01, 0x62, 0xa0, 0x03, 0x02, 0x01, 0x02, 0x02, 0x14, 0x4d,
    0xcc, 0xa9, 0x70, 0x73, 0xac, 0xe0, 0xe7, 0xcc, 0xf8, 0x53, 0x5c, 0xec, 0xfc, 0x12, 0x52, 0x9f,
    0xb1, 0xa4, 0x06, 0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x30,
    0x3b, 0x31, 0x39, 0x30, 0x37, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x30, 0x6e, 0x6f, 0x73, 0x62,
    0x6c, 0x6f, 0x78, 0x20, 0x73, 0x79, 0x6e, 0x74, 0x68, 0x65, 0x74, 0x69, 0x63, 0x20, 0x74, 0x65,
    0x73, 0x74, 0x20, 0x43, 0x41, 0x20, 0x28, 0x6e, 0x6f, 0x74, 0x20, 0x61, 0x20, 0x72, 0x65, 0x61,
    0x6c, 0x20, 0x61, 0x75, 0x74, 0x68, 0x6f, 0x72, 0x69, 0x74, 0x79, 0x29, 0x30, 0x20, 0x17, 0x0d,
    0x32, 0x36, 0x31, 0x31, 0x31, 0x35, 0x31, 0x30, 0x35, 0x37, 0x34, 0x31, 0x5a, 0x18, 0x0f, 0x32,
    0x31, 0x32, 0x37, 0x30, 0x31, 0x33, 0x30, 0x31, 0x30, 0x35, 0x37, 0x34, 0x31, 0x5a, 0x30, 0x3b,
    0x31, 0x39, 0x30, 0x37, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x30, 0x6e, 0x6f, 0x73, 0x62, 0x6c,
    0x6f, 0x78, 0x20, 0x73, 0x79, 0x6e, 0x74, 0x68, 0x65, 0x74, 0x69, 0x63, 0x20, 0x74, 0x65, 0x73,
    0x74, 0x20, 0x43, 0x41, 0x20, 0x28, 0x6e, 0x6f, 0x74, 0x20, 0x61, 0x20, 0x72, 0x65, 0x61, 0x6c,
    0x20, 0x61, 0x75, 0x74, 0x68, 0x6f, 0x72, 0x69, 0x74, 0x79, 0x29, 0x30, 0x59, 0x30, 0x13, 0x06,
    0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
    0x01, 0x07, 0x03, 0x42, 0x00, 0x04, 0x9b, 0x42, 0x9f, 0xa3, 0x53, 0x71, 0x3a, 0xcf, 0x14, 0x00,
    0xfd, 0xc9, 0x37, 0x48, 0x20, 0x08, 0xec, 0x48, 0x9d, 0x43, 0x84, 0x6b, 0x1f, 0xe8, 0xea, 0x9b,
    0x3b, 0xaa, 0xf2, 0x4f, 0x3c, 0x1c, 0x59, 0x45, 0x4a, 0x47, 0x2e, 0x2f, 0x4e, 0xa4, 0x02, 0x1e,
    0xc8, 0x21, 0xae, 0x12, 0x40, 0xc9, 0xe4, 0x5c, 0x1f, 0xcd, 0x49, 0x07, 0x22, 0x40, 0x40, 0x2c,
    0x5a, 0xa0, 0x79, 0x8d, 0x9d, 0x06, 0xa3, 0x42, 0x30, 0x40, 0x30, 0x0f, 0x06, 0x03, 0x55, 0x1d,
    0x13, 0x01, 0x01, 0xff, 0x04, 0x05, 0x30, 0x03, 0x01, 0x01, 0xff, 0x30, 0x0e, 0x06, 0x03, 0x55,
    0x1d, 0x0f, 0x01, 0x01, 0xff, 0x04, 0x04, 0x03, 0x02, 0x01, 0x06, 0x30, 0x1d, 0x06, 0x03, 0x55,
    0x1d, 0x0e, 0x04, 0x16, 0x04, 0x14, 0xc3, 0x6c, 0x90, 0x45, 0xb6, 0x68, 0x18, 0x13, 0x0b, 0x53,
    0x18, 0x93, 0x1a, 0x87, 0x9e, 0xb0, 0xa9, 0xbb, 0x9b, 0xec, 0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86,
    0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x03, 0x48, 0x00, 0x30, 0x45, 0x02, 0x21, 0x00, 0x9f, 0x38,
    0x84, 0x6c, 0xbf, 0x77, 0x8f, 0x96, 0xcf, 0x8c, 0x06, 0x6e, 0xf9, 0x41, 0x67, 0x1c, 0x49, 0x32,
    0x50, 0xa2, 0xd4, 0x90, 0x38, 0x87, 0x60, 0x63, 0xfc, 0x6e, 0x66, 0xd5, 0xd2, 0x09, 0x02, 0x20,
    0x00, 0xa3, 0xb1, 0x3e, 0x42, 0xf1, 0x73, 0x0e, 0xf0, 0x85, 0x40, 0x88, 0xcd, 0x40, 0xd4, 0xdd,
    0xb0, 0x42, 0xc0, 0x9c, 0x05, 0x38, 0x18, 0xa4, 0x52, 0xb2, 0x58, 0x61, 0xe1, 0x4e, 0xb4, 0x3d,
];
const TEST_LEAF_DER: [u8; 497] = [
    0x30, 0x82, 0x01, 0xed, 0x30, 0x82, 0x01, 0x94, 0xa0, 0x03, 0x02, 0x01, 0x02, 0x02, 0x14, 0x3d,
    0x1c, 0x4f, 0x3c, 0x16, 0x3f, 0xdd, 0x5e, 0xf3, 0x19, 0xbd, 0x7a, 0x5a, 0x7e, 0xfa, 0xdc, 0xb3,
    0x77, 0x40, 0x59, 0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x30,
    0x3b, 0x31, 0x39, 0x30, 0x37, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x30, 0x6e, 0x6f, 0x73, 0x62,
    0x6c, 0x6f, 0x78, 0x20, 0x73, 0x79, 0x6e, 0x74, 0x68, 0x65, 0x74, 0x69, 0x63, 0x20, 0x74, 0x65,
    0x73, 0x74, 0x20, 0x43, 0x41, 0x20, 0x28, 0x6e, 0x6f, 0x74, 0x20, 0x61, 0x20, 0x72, 0x65, 0x61,
    0x6c, 0x20, 0x61, 0x75, 0x74, 0x68, 0x6f, 0x72, 0x69, 0x74, 0x79, 0x29, 0x30, 0x20, 0x17, 0x0d,
    0x32, 0x36, 0x31, 0x31, 0x31, 0x35, 0x31, 0x30, 0x35, 0x37, 0x34, 0x32, 0x5a, 0x18, 0x0f, 0x32,
    0x31, 0x32, 0x37, 0x30, 0x31, 0x33, 0x30, 0x31, 0x30, 0x35, 0x37, 0x34, 0x32, 0x5a, 0x30, 0x1b,
    0x31, 0x19, 0x30, 0x17, 0x06, 0x03, 0x55, 0x04, 0x03, 0x0c, 0x10, 0x70, 0x61, 0x79, 0x2e, 0x65,
    0x78, 0x61, 0x6d, 0x70, 0x6c, 0x65, 0x2e, 0x74, 0x65, 0x73, 0x74, 0x30, 0x59, 0x30, 0x13, 0x06,
    0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
    0x01, 0x07, 0x03, 0x42, 0x00, 0x04, 0x06, 0x44, 0xad, 0x89, 0xd3, 0xc0, 0x00, 0x25, 0x59, 0xed,
    0xb6, 0x18, 0x1e, 0xf0, 0x4a, 0x29, 0x4e, 0xed, 0x14, 0xc5, 0x8c, 0x13, 0x97, 0xcd, 0xe2, 0xe8,
    0xe5, 0xbd, 0x0d, 0xe0, 0x15, 0x7f, 0x63, 0x54, 0x69, 0xc6, 0xce, 0x2e, 0x27, 0x55, 0x22, 0xf8,
    0xd0, 0xb9, 0x87, 0xd7, 0xea, 0xbb, 0x31, 0xd1, 0xb0, 0x67, 0x37, 0x68, 0xe3, 0xd8, 0x15, 0x38,
    0xdb, 0x59, 0x91, 0x98, 0x44, 0xd9, 0xa3, 0x81, 0x93, 0x30, 0x81, 0x90, 0x30, 0x0c, 0x06, 0x03,
    0x55, 0x1d, 0x13, 0x01, 0x01, 0xff, 0x04, 0x02, 0x30, 0x00, 0x30, 0x0e, 0x06, 0x03, 0x55, 0x1d,
    0x0f, 0x01, 0x01, 0xff, 0x04, 0x04, 0x03, 0x02, 0x07, 0x80, 0x30, 0x13, 0x06, 0x03, 0x55, 0x1d,
    0x25, 0x04, 0x0c, 0x30, 0x0a, 0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01, 0x30,
    0x1b, 0x06, 0x03, 0x55, 0x1d, 0x11, 0x04, 0x14, 0x30, 0x12, 0x82, 0x10, 0x70, 0x61, 0x79, 0x2e,
    0x65, 0x78, 0x61, 0x6d, 0x70, 0x6c, 0x65, 0x2e, 0x74, 0x65, 0x73, 0x74, 0x30, 0x1d, 0x06, 0x03,
    0x55, 0x1d, 0x0e, 0x04, 0x16, 0x04, 0x14, 0x07, 0x3b, 0x90, 0x13, 0x1c, 0x99, 0x06, 0x96, 0x41,
    0x8f, 0xb0, 0x38, 0xc8, 0x96, 0xa1, 0xea, 0x52, 0xe6, 0x31, 0x30, 0x30, 0x1f, 0x06, 0x03, 0x55,
    0x1d, 0x23, 0x04, 0x18, 0x30, 0x16, 0x80, 0x14, 0xc3, 0x6c, 0x90, 0x45, 0xb6, 0x68, 0x18, 0x13,
    0x0b, 0x53, 0x18, 0x93, 0x1a, 0x87, 0x9e, 0xb0, 0xa9, 0xbb, 0x9b, 0xec, 0x30, 0x0a, 0x06, 0x08,
    0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02, 0x03, 0x47, 0x00, 0x30, 0x44, 0x02, 0x20, 0x4f,
    0x3a, 0x9b, 0x6f, 0x67, 0x7a, 0x72, 0xd8, 0x7f, 0x8a, 0xd5, 0xfd, 0x9d, 0xc1, 0x5d, 0x50, 0xcb,
    0x1b, 0x62, 0x9a, 0x22, 0x9d, 0x8d, 0x65, 0x69, 0x2b, 0x44, 0x3b, 0xfb, 0xdd, 0x89, 0xe2, 0x02,
    0x20, 0x1d, 0xce, 0x3c, 0x6b, 0x29, 0x35, 0x8f, 0x48, 0x01, 0xa4, 0xfa, 0x81, 0x90, 0xea, 0xda,
    0xf8, 0xce, 0x57, 0xe1, 0x55, 0xfe, 0xcd, 0xa1, 0x64, 0xbc, 0x54, 0xd5, 0xa1, 0xeb, 0xa9, 0xb6,
    0x8b,
];
const TEST_LEAF_KEY_DER: [u8; 138] = [
    0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02,
    0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04, 0x6d, 0x30, 0x6b, 0x02,
    0x01, 0x01, 0x04, 0x20, 0x99, 0xc5, 0x8b, 0x87, 0x51, 0x22, 0x6d, 0x86, 0x2a, 0x84, 0x53, 0x93,
    0xca, 0x0a, 0xf1, 0x67, 0xd2, 0xb3, 0x0c, 0x72, 0x3f, 0x1f, 0xf8, 0x82, 0x07, 0x84, 0x64, 0x32,
    0x60, 0xbd, 0xb0, 0x57, 0xa1, 0x44, 0x03, 0x42, 0x00, 0x04, 0x06, 0x44, 0xad, 0x89, 0xd3, 0xc0,
    0x00, 0x25, 0x59, 0xed, 0xb6, 0x18, 0x1e, 0xf0, 0x4a, 0x29, 0x4e, 0xed, 0x14, 0xc5, 0x8c, 0x13,
    0x97, 0xcd, 0xe2, 0xe8, 0xe5, 0xbd, 0x0d, 0xe0, 0x15, 0x7f, 0x63, 0x54, 0x69, 0xc6, 0xce, 0x2e,
    0x27, 0x55, 0x22, 0xf8, 0xd0, 0xb9, 0x87, 0xd7, 0xea, 0xbb, 0x31, 0xd1, 0xb0, 0x67, 0x37, 0x68,
    0xe3, 0xd8, 0x15, 0x38, 0xdb, 0x59, 0x91, 0x98, 0x44, 0xd9,
];
