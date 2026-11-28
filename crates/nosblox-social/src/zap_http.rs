//! The one bounded HTTPS GET client for LNURL requests
//! (docs/design/verification-and-tips.md 3.3 and section 4, row ZT1).
//!
//! These are the only HTTP requests nosblox makes. The host is chosen by the
//! recipient, so every step is bounded and nothing is followed: resolve once,
//! refuse unless every address is public, connect to a validated address
//! (at most four attempts, IPv4 and IPv6 in turn, inside a connect budget
//! that leaves a second for the reply), TLS 1.3 with the bundled web roots,
//! one `GET`, status 200 only, fixed caps, one deadline.
//!
//! Test seam (finding 05): the dialer, the resolver, the clock and the
//! accepted invoice network are constructor arguments of `ZapClient` and
//! nothing else. `ZapClient::production` takes none of them. They are not
//! `SocialConfig` fields, and no environment variable, file, build profile or
//! IPC field reaches them.
//!
//! Regtest lab (3.15): a build with the cargo feature `zap-lab` has one more
//! constructor, `ZapClient::lab`, and `for_build` returns it in place of
//! `production`. That build accepts regtest invoices only and connects to one
//! fixed name on this PC only, so it can never request a real invoice. The
//! feature is off by default and nothing in this file reads it at run time.

use crate::util::unix_now;
use crate::zap_invoice::{CheckedInvoice, InvoiceBinding, ZapNetwork, check_invoice};
use crate::zap_lnurl::{PayAddress, PayRequest, parse_invoice_reply, parse_pay_request};
use crate::zap_policy::{ZapUrl, check_addresses};
use crate::{ErrorCode, Result, SocialError};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// One deadline for resolve, connect, TLS, headers and body.
pub const ZAP_DEADLINE: Duration = Duration::from_secs(5);
/// Resolve and every connect attempt end this long after the request began,
/// so at least one second of the deadline is left for the request and the
/// reply.
pub const ZAP_CONNECT_BUDGET: Duration = Duration::from_secs(4);
pub const MAX_HEADER_BYTES: usize = 8 * 1024;
/// Decoded body, with `Content-Length` or chunked.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Everything read from the socket, framing included.
pub const MAX_SOCKET_BYTES: usize = 80 * 1024;
/// A chunk-size line, its CRLF included.
pub const MAX_CHUNK_LINE_BYTES: usize = 32;
const HTTPS_PORT: u16 = 443;
const MAX_RESPONSE_HEADERS: usize = 64;
/// Validated addresses tried, in `dial_order`. They share the connect budget
/// equally: one address may use all of it, four get a quarter each.
const MAX_CONNECT_ATTEMPTS: usize = 4;
/// Fixed and generic: no version, no platform, nothing about the player.
const USER_AGENT: &str = "lnurl-pay-client";

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A connected byte stream to the provider.
#[doc(hidden)]
pub trait ZapIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> ZapIo for T {}

#[doc(hidden)]
pub type ZapStream = Box<dyn ZapIo>;

/// Why a dial failed. A TLS failure keeps the `rustls` error, so it can be
/// told apart from a refused or slow connection.
#[doc(hidden)]
#[derive(Debug)]
pub enum DialError {
    Io(std::io::Error),
    Tls(rustls::Error),
    /// The host is not a DNS name.
    ServerName,
}

/// Resolves a host name once. The client validates what it returns.
#[doc(hidden)]
pub trait ZapResolver: Send + Sync {
    fn resolve<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>>;
}

/// Connects to an address the client already validated. It never resolves.
#[doc(hidden)]
pub trait ZapDialer: Send + Sync {
    fn dial<'a>(
        &'a self,
        address: SocketAddr,
        host: &'a str,
    ) -> BoxFuture<'a, std::result::Result<ZapStream, DialError>>;
}

/// Unix seconds.
#[doc(hidden)]
pub trait ZapClock: Send + Sync {
    fn now(&self) -> u64;
}

struct SystemResolver;

impl ZapResolver for SystemResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> BoxFuture<'a, std::io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host, HTTPS_PORT)).await?;
            Ok(addresses.map(|address| address.ip()).collect())
        })
    }
}

struct SystemClock;

impl ZapClock for SystemClock {
    fn now(&self) -> u64 {
        unix_now()
    }
}

/// The one function that builds the TLS client configuration; the root store
/// is its only parameter. TLS 1.3 only, the `ring` provider, no client
/// certificate, HTTP/1.1 by ALPN, no session resumption. Certificate and
/// server-name checks are the library's own: this crate has no custom
/// certificate verifier.
#[doc(hidden)]
pub fn tls_client_config(
    roots: RootCertStore,
) -> std::result::Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(config))
}

/// The production dialer: TCP to the given address, then TLS with the host
/// as server name.
#[doc(hidden)]
pub struct TlsDialer {
    config: std::result::Result<Arc<ClientConfig>, rustls::Error>,
}

impl TlsDialer {
    /// The bundled web roots.
    pub fn production() -> Self {
        Self::from_roots(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect())
    }

    /// Tests only: the same dialer with other roots (a synthetic test CA).
    /// It takes roots and not a configuration, so every dialer's
    /// configuration comes from `tls_client_config`. Never call it from
    /// production code.
    #[doc(hidden)]
    pub fn with_test_roots(roots: RootCertStore) -> Self {
        Self::from_roots(roots)
    }

    /// The only caller of the TLS configuration function.
    fn from_roots(roots: RootCertStore) -> Self {
        Self {
            config: tls_client_config(roots),
        }
    }
}

impl ZapDialer for TlsDialer {
    fn dial<'a>(
        &'a self,
        address: SocketAddr,
        host: &'a str,
    ) -> BoxFuture<'a, std::result::Result<ZapStream, DialError>> {
        Box::pin(async move {
            let config = self.config.clone().map_err(DialError::Tls)?;
            let name = match ServerName::try_from(host.to_owned()) {
                Ok(name @ ServerName::DnsName(_)) => name,
                _ => return Err(DialError::ServerName),
            };
            let tcp = TcpStream::connect(address).await.map_err(DialError::Io)?;
            let _ = tcp.set_nodelay(true);
            let stream = TlsConnector::from(config)
                .connect(name, tcp)
                .await
                .map_err(tls_error)?;
            Ok(Box::new(stream) as ZapStream)
        })
    }
}

fn tls_error(error: std::io::Error) -> DialError {
    let tls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .cloned();
    match tls {
        Some(tls) => DialError::Tls(tls),
        None => DialError::Io(error),
    }
}

fn unreachable() -> SocialError {
    SocialError::new(
        ErrorCode::ZapProviderUnreachable,
        "The Lightning provider could not be reached.",
    )
}

fn invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ZapProviderInvalid,
        "The Lightning provider sent a reply nosblox does not accept.",
    )
}

/// The fixed word for the invoice network this build's tips use: `mainnet`,
/// or `regtest` in a `zap-lab` build (3.15). It builds no client.
pub fn build_network_name() -> &'static str {
    ZapClient::build_network().name()
}

/// The LNURL client. Cheap to clone.
#[derive(Clone)]
pub struct ZapClient {
    dialer: Arc<dyn ZapDialer>,
    resolver: Arc<dyn ZapResolver>,
    clock: Arc<dyn ZapClock>,
    network: ZapNetwork,
    /// Which resolved addresses may be dialled. `check_addresses` (public
    /// unicast only) in every client but the regtest lab's.
    addresses: fn(&[IpAddr]) -> Result<()>,
    /// The port dialled: 443 in every client but the regtest lab's
    /// (the lab's `LAB_HTTPS_PORT`).
    port: u16,
}

impl ZapClient {
    /// The TLS dialer, the system resolver, the system clock and mainnet.
    pub fn production() -> Self {
        Self {
            dialer: Arc::new(TlsDialer::production()),
            resolver: Arc::new(SystemResolver),
            clock: Arc::new(SystemClock),
            network: ZapNetwork::Mainnet,
            addresses: check_addresses,
            port: HTTPS_PORT,
        }
    }

    /// The client this build uses for tips. Every normal build: `production`.
    /// A build with the `zap-lab` feature: the regtest lab client (3.15),
    /// never the production one, so a lab build cannot ask for a real invoice
    /// and a normal build cannot reach the lab.
    pub fn for_build() -> Self {
        #[cfg(not(feature = "zap-lab"))]
        let client = Self::production();
        #[cfg(feature = "zap-lab")]
        let client = Self::lab(crate::zap_lab::roots());
        client
    }

    /// The invoice network `for_build` accepts, without building a client:
    /// mainnet in every normal build, regtest in a `zap-lab` build. The
    /// window shows a fixed label when it is not mainnet.
    pub fn build_network() -> ZapNetwork {
        #[cfg(not(feature = "zap-lab"))]
        let network = ZapNetwork::Mainnet;
        #[cfg(feature = "zap-lab")]
        let network = ZapNetwork::Regtest;
        network
    }

    /// Regtest lab only (3.15). The given roots are the only trust anchors
    /// (the lab's own CA; an empty store fails every handshake). The resolver
    /// knows one name and gives it this PC's loopback address; the address
    /// rule accepts that address alone; the invoice network is regtest; the
    /// port is the lab's `LAB_HTTPS_PORT` (443 on Windows). URL and host policy,
    /// TLS 1.3, the deadline and every cap are the production ones.
    #[cfg(feature = "zap-lab")]
    #[doc(hidden)]
    pub fn lab(roots: RootCertStore) -> Self {
        Self {
            dialer: Arc::new(TlsDialer::from_roots(roots)),
            resolver: Arc::new(crate::zap_lab::LabResolver),
            clock: Arc::new(SystemClock),
            network: ZapNetwork::Regtest,
            addresses: crate::zap_lab::lab_addresses,
            port: crate::zap_lab::LAB_HTTPS_PORT,
        }
    }

    /// Tests only. Public because integration tests and the desktop's test
    /// files are other crates. Never call it from production code.
    #[doc(hidden)]
    pub fn with_test_parts(
        dialer: Arc<dyn ZapDialer>,
        resolver: Arc<dyn ZapResolver>,
        clock: Arc<dyn ZapClock>,
        network: ZapNetwork,
    ) -> Self {
        Self {
            dialer,
            resolver,
            clock,
            network,
            addresses: check_addresses,
            port: HTTPS_PORT,
        }
    }

    /// Unix seconds from this client's clock.
    pub fn now(&self) -> u64 {
        self.clock.now()
    }

    /// The invoice network this client accepts.
    pub fn network(&self) -> ZapNetwork {
        self.network
    }

    /// One `GET` under the rules above; returns the decoded body.
    ///
    /// Codes: `ZAP_HOST_REFUSED` (an address that is not public),
    /// `ZAP_PROVIDER_UNREACHABLE` (DNS, connect, TLS, the deadline),
    /// `ZAP_PROVIDER_INVALID` (any redirect or other status, a size cap, a
    /// content encoding, a body with no declared length).
    pub async fn get(&self, url: &ZapUrl) -> Result<Vec<u8>> {
        match tokio::time::timeout(ZAP_DEADLINE, self.exchange(url)).await {
            Ok(result) => result,
            Err(_) => Err(unreachable()),
        }
    }

    /// LUD-06 step 2 and 3: requests the pay URL and checks the reply.
    pub async fn pay_request(&self, address: &PayAddress) -> Result<PayRequest> {
        parse_pay_request(&self.get(&address.url).await?)
    }

    /// LUD-06 step 5 and 6: requests the callback URL and checks the invoice
    /// with this client's clock and network. An invoice that fails any check
    /// is never returned.
    pub async fn invoice(
        &self,
        callback: &ZapUrl,
        expected_msat: u64,
        binding: InvoiceBinding<'_>,
    ) -> Result<CheckedInvoice> {
        let pr = parse_invoice_reply(&self.get(callback).await?)?;
        self.check_invoice(&pr, expected_msat, binding)
    }

    /// The 3.6 checks with this client's clock and network.
    pub fn check_invoice(
        &self,
        pr: &str,
        expected_msat: u64,
        binding: InvoiceBinding<'_>,
    ) -> Result<CheckedInvoice> {
        check_invoice(pr, expected_msat, binding, self.now(), self.network)
    }

    async fn exchange(&self, url: &ZapUrl) -> Result<Vec<u8>> {
        let started = tokio::time::Instant::now();
        // Resolve once. The dialer gets addresses, never the name to resolve.
        let addresses = self
            .resolver
            .resolve(url.host())
            .await
            .map_err(|_| unreachable())?;
        (self.addresses)(&addresses)?;
        // Only the validated addresses are dialled: their order changes, the
        // list does not, and the name is not resolved again.
        let attempts = dial_order(&addresses, MAX_CONNECT_ATTEMPTS);
        // Each attempt gets an equal share of what is left of the connect
        // budget, so the last one ends with the budget and the request and
        // the reply keep the rest of the deadline.
        let count = u32::try_from(attempts.len()).unwrap_or(1).max(1);
        let share = ZAP_CONNECT_BUDGET.saturating_sub(started.elapsed()) / count;
        let mut stream = None;
        for address in attempts {
            let dial = self
                .dialer
                .dial(SocketAddr::new(address, self.port), url.host());
            if let Ok(Ok(connected)) = tokio::time::timeout(share, dial).await {
                stream = Some(connected);
                break;
            }
        }
        let mut stream = stream.ok_or_else(unreachable)?;
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {USER_AGENT}\r\n\
             Accept: application/json\r\nConnection: close\r\n\r\n",
            url.target(),
            url.host(),
        );
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|_| unreachable())?;
        stream.flush().await.map_err(|_| unreachable())?;
        let mut reader = Reader {
            stream,
            buffer: Vec::with_capacity(4096),
            position: 0,
        };
        read_response(&mut reader).await
        // The connection is dropped here, whatever the server still sends.
    }
}

/// The order in which validated addresses are dialled, at most `limit` of
/// them: IPv4 and IPv6 alternate, starting with the family of the resolver's
/// first answer, each family in resolver order. A PC whose preferred family
/// goes nowhere (an IPv6 address with no IPv6 route) then reaches the other
/// family with its second attempt, however many addresses the first one has.
fn dial_order(addresses: &[IpAddr], limit: usize) -> Vec<IpAddr> {
    let first_is_v4 = addresses.first().is_some_and(IpAddr::is_ipv4);
    let mut same = addresses
        .iter()
        .filter(|address| address.is_ipv4() == first_is_v4);
    let mut other = addresses
        .iter()
        .filter(|address| address.is_ipv4() != first_is_v4);
    let mut order = Vec::new();
    while order.len() < limit {
        let pair = (same.next(), other.next());
        if pair == (None, None) {
            break;
        }
        order.extend(pair.0.into_iter().chain(pair.1).copied());
    }
    order.truncate(limit);
    order
}

/// Reads from the socket under the total cap.
struct Reader {
    stream: ZapStream,
    buffer: Vec<u8>,
    position: usize,
}

impl Reader {
    /// Reads more bytes. `Ok(false)` is end of stream; reaching the socket
    /// cap is a refusal.
    async fn fill(&mut self) -> Result<bool> {
        let room = MAX_SOCKET_BYTES.saturating_sub(self.buffer.len());
        if room == 0 {
            return Err(invalid());
        }
        let mut chunk = [0u8; 4096];
        let limit = room.min(chunk.len());
        let read = self
            .stream
            .read(&mut chunk[..limit])
            .await
            .map_err(|_| unreachable())?;
        self.buffer.extend_from_slice(&chunk[..read]);
        Ok(read > 0)
    }

    fn unread(&self) -> &[u8] {
        self.buffer.get(self.position..).unwrap_or_default()
    }

    /// Moves up to `wanted` unread bytes into `out`, reading as needed. An
    /// early end of stream is a refusal.
    async fn take(&mut self, wanted: usize, out: &mut Vec<u8>) -> Result<()> {
        let mut left = wanted;
        while left > 0 {
            if self.unread().is_empty() && !self.fill().await? {
                return Err(invalid());
            }
            let available = self.unread();
            let count = available.len().min(left);
            out.extend_from_slice(&available[..count]);
            self.position += count;
            left -= count;
        }
        Ok(())
    }

    /// One line ending in CRLF, at most `limit` bytes with the CRLF. Returns
    /// the line without it.
    async fn line(&mut self, limit: usize) -> Result<Vec<u8>> {
        loop {
            let unread = self.unread();
            let window = &unread[..unread.len().min(limit)];
            if let Some(end) = window.windows(2).position(|pair| pair == b"\r\n") {
                let line = window[..end].to_vec();
                self.position += end + 2;
                return Ok(line);
            }
            if unread.len() >= limit || !self.fill().await? {
                return Err(invalid());
            }
        }
    }
}

enum Framing {
    Length(usize),
    Chunked,
}

async fn read_response(reader: &mut Reader) -> Result<Vec<u8>> {
    // Headers: complete within the first 8 KiB or refused.
    let header_end = loop {
        let seen = reader.buffer.len().min(MAX_HEADER_BYTES);
        if let Some(end) = reader.buffer[..seen]
            .windows(4)
            .position(|four| four == b"\r\n\r\n")
        {
            break end + 4;
        }
        if reader.buffer.len() >= MAX_HEADER_BYTES || !reader.fill().await? {
            return Err(invalid());
        }
    };
    let framing = parse_head(&reader.buffer[..header_end])?;
    reader.position = header_end;
    let mut body = Vec::new();
    match framing {
        Framing::Length(length) => reader.take(length, &mut body).await?,
        Framing::Chunked => loop {
            let line = reader.line(MAX_CHUNK_LINE_BYTES).await?;
            let size = chunk_size(&line)?;
            if size == 0 {
                // Trailers are not read: the connection is dropped.
                break;
            }
            if size > MAX_BODY_BYTES - body.len() {
                return Err(invalid());
            }
            reader.take(size, &mut body).await?;
            if !reader.line(2).await?.is_empty() {
                return Err(invalid());
            }
        },
    }
    Ok(body)
}

/// Status 200 only (any 3xx is an error, no redirect is followed). Exactly
/// one of `Content-Length` and `Transfer-Encoding: chunked`. A
/// `Content-Encoding` other than `identity` is refused.
fn parse_head(head: &[u8]) -> Result<Framing> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_RESPONSE_HEADERS];
    let mut response = httparse::Response::new(&mut headers);
    match response.parse(head) {
        Ok(httparse::Status::Complete(parsed)) if parsed == head.len() => {}
        _ => return Err(invalid()),
    }
    if response.code != Some(200) {
        return Err(invalid());
    }
    let mut length = None;
    let mut chunked = false;
    for header in response.headers.iter() {
        let value = header.value.trim_ascii();
        if header.name.eq_ignore_ascii_case("content-encoding") {
            if !value.eq_ignore_ascii_case(b"identity") {
                return Err(invalid());
            }
        } else if header.name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(invalid());
            }
            length = Some(content_length(value)?);
        } else if header.name.eq_ignore_ascii_case("transfer-encoding") {
            if chunked || !value.eq_ignore_ascii_case(b"chunked") {
                return Err(invalid());
            }
            chunked = true;
        }
    }
    match (length, chunked) {
        (Some(length), false) => Ok(Framing::Length(length)),
        (None, true) => Ok(Framing::Chunked),
        // Both, or a body that only ends when the connection closes.
        _ => Err(invalid()),
    }
}

/// Decimal digits only, at most the body cap.
fn content_length(value: &[u8]) -> Result<usize> {
    if value.is_empty() || value.len() > 8 || !value.iter().all(u8::is_ascii_digit) {
        return Err(invalid());
    }
    let length = value.iter().fold(0usize, |total, digit| {
        total * 10 + usize::from(digit - b'0')
    });
    if length > MAX_BODY_BYTES {
        return Err(invalid());
    }
    Ok(length)
}

/// Hex digits only: no chunk extension, no sign, no spaces.
fn chunk_size(line: &[u8]) -> Result<usize> {
    if line.is_empty() || line.len() > 6 || !line.iter().all(u8::is_ascii_hexdigit) {
        return Err(invalid());
    }
    let mut size = 0usize;
    for digit in line {
        let value = match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            _ => digit - b'A' + 10,
        };
        size = size * 16 + usize::from(value);
    }
    if size > MAX_BODY_BYTES {
        return Err(invalid());
    }
    Ok(size)
}
