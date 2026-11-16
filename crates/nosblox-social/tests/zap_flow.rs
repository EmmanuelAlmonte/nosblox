//! The zap tip flow on the social service: rows ZT3 (signing through the
//! identity), ZT5 (receipt watch), ZT6 wiring and the backend part of ZT11;
//! acceptance ZA4, ZA6, ZA7, ZA9 and ZA10 (a) for this crate.
//!
//! Nothing leaves this PC. Every relay is an in-process `LocalRelay` behind a
//! recording WebSocket proxy on a loopback port. The Lightning provider is a
//! loopback HTTP listener reached through `ZapClient::with_test_parts`: a fake
//! resolver that answers with a public-looking address (nothing connects to
//! it), a dialer that connects to the loopback listener instead, and a clock
//! the test can move. Invoices are signed here with a synthetic node key.
//! Nothing is paid, and no wallet, browser or other program is opened.

use futures::{SinkExt, StreamExt};
use lightning_invoice::{Currency, InvoiceBuilder, PayeePubKey, PaymentSecret};
use nosblox_social::snapshot::{
    CachedProfile, RelayPrivacy, RelayPrivacyStore, SNAPSHOT_FILE, SnapshotStore, StoredSocial,
};
use nosblox_social::zap::{
    MAX_PREPARES_PER_RECIPIENT, MAX_RESOLVE_ATTEMPTS, TipRecipient, TipRole, ZAP_SESSION_SECS,
    ZapInvoice, ZapOpened, ZapResolved, ZapReview, ZapTarget,
};
use nosblox_social::zap_history::{ZAP_HISTORY_FILE, ZapTargetKind};
use nosblox_social::zap_http::{DialError, ZapClient, ZapClock, ZapDialer, ZapResolver, ZapStream};
use nosblox_social::zap_invoice::ZapNetwork;
use nosblox_social::zap_lnurl::lnurl_encode;
use nosblox_social::zap_receipt::ZapState;
use nosblox_social::zap_request::ZapMode;
use nosblox_social::{
    ErrorCode, LoadedIdentity, ProfileView, RelayEntry, RemoteIdentity, SocialConfig, SocialError,
    SocialService,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip46::NostrConnectRequest;
use nostr::types::Timestamp;
use nostr_connect::signer::{
    NostrConnectKeys, NostrConnectRemoteSigner, NostrConnectSignerActions,
};
use nostr_sdk::local_relay::{LocalRelay, LocalRelayBuilder, LocalRelayBuilderNip42};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::Role;

// Generous: this PC runs other agents' socket tests at the same time.
const TIMEOUT: Duration = Duration::from_secs(4);
/// No test waits longer than this for something that must happen.
const GUARD: Duration = Duration::from_secs(30);
/// How long a test watches for something that must not happen.
const SETTLE: Duration = Duration::from_millis(700);

/// A public unicast address, used only as a resolver answer. Nothing connects
/// to it: the dialer goes to the loopback provider instead.
const PUBLIC_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

macro_rules! eventually {
    ($what:expr, $check:expr) => {{
        let deadline = Instant::now() + GUARD;
        loop {
            if $check {
                break;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {}", $what);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }};
}

fn code<T: std::fmt::Debug>(result: Result<T, SocialError>) -> ErrorCode {
    result.expect_err("expected a refusal").code
}

fn sorted_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

fn names(list: &[&str]) -> Vec<String> {
    let mut keys: Vec<String> = list.iter().map(|name| (*name).to_owned()).collect();
    keys.sort();
    keys
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-zap-flow-{}-{}-{}",
            std::process::id(),
            nosblox_social::signal::new_id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

// ---- Test parts of the LNURL client ------------------------------------------

/// Starts at the real time, so relays and the signer agree with it; a test
/// moves it forward to reach a limit.
struct TestClock(AtomicU64);

impl TestClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(nosblox_social::util::unix_now())))
    }

    fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }

    fn get(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl ZapClock for TestClock {
    fn now(&self) -> u64 {
        self.get()
    }
}

#[derive(Default)]
struct CountingResolver {
    hosts: Mutex<Vec<String>>,
}

impl CountingResolver {
    fn hosts(&self) -> Vec<String> {
        self.hosts.lock().unwrap().clone()
    }
}

impl ZapResolver for CountingResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> Boxed<'a, std::io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            self.hosts.lock().unwrap().push(host.to_owned());
            Ok(vec![PUBLIC_V4])
        })
    }
}

/// Plain TCP to the loopback provider, whatever address it is handed.
struct LoopbackDialer {
    target: SocketAddr,
    dials: Mutex<Vec<String>>,
}

impl LoopbackDialer {
    fn dials(&self) -> Vec<String> {
        self.dials.lock().unwrap().clone()
    }
}

impl ZapDialer for LoopbackDialer {
    fn dial<'a>(
        &'a self,
        _address: SocketAddr,
        host: &'a str,
    ) -> Boxed<'a, Result<ZapStream, DialError>> {
        Box::pin(async move {
            self.dials.lock().unwrap().push(host.to_owned());
            let stream = TcpStream::connect(self.target)
                .await
                .map_err(DialError::Io)?;
            Ok(Box::new(stream) as ZapStream)
        })
    }
}

// ---- The loopback Lightning provider ------------------------------------------

/// `bitcoin::secp256k1::PublicKey`, named through a public projection because
/// `bitcoin` is not a direct dependency of this crate.
type NodePublicKey = <PayeePubKey as Deref>::Target;

/// The private key of the published BOLT 11 examples: a synthetic test key.
/// It guards nothing and is used only to sign fixture invoices here.
const NODE_SECRET_HEX: &str = "e126f68f7eafcc8b74f54d269fe206be715000f94dac067d1c04a8ca3b2db734";

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A fixture invoice signed in the test, with its own payment hash.
fn build_invoice(
    amount_msat: u64,
    description_hash: Option<[u8; 32]>,
    timestamp: u64,
    expiry: u64,
    serial: u64,
) -> String {
    let secp = Default::default();
    let secret = NODE_SECRET_HEX.parse().unwrap();
    let _node: NodePublicKey = NodePublicKey::from_secret_key(&secp, &secret);
    let builder = InvoiceBuilder::new(Currency::Bitcoin)
        .amount_milli_satoshis(amount_msat)
        .expiry_time(Duration::from_secs(expiry));
    let builder = match description_hash {
        Some(hash) => builder.description_hash(hex(&hash).parse().unwrap()),
        None => builder.description("tip".to_owned()),
    };
    builder
        .payment_hash(
            hex(&sha256(format!("fixture payment {serial}").as_bytes()))
                .parse()
                .unwrap(),
        )
        .payment_secret(PaymentSecret([7; 32]))
        .duration_since_epoch(Duration::from_secs(timestamp))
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

fn query_value<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

#[derive(Clone, Copy, PartialEq)]
enum PayReply {
    Honest,
    /// `status: ERROR` with this reason, which must never be shown.
    Error(&'static str),
}

#[derive(Clone, Copy, PartialEq)]
enum InvoiceReply {
    Honest,
    /// One sat more than asked.
    WrongAmount,
    /// A description hash that is not the zap request's.
    WrongHash,
    Error(&'static str),
}

/// How the provider answers for one user name.
#[derive(Clone)]
struct Rule {
    allows_nostr: bool,
    min_sendable: u64,
    max_sendable: u64,
    comment_allowed: u64,
    callback_host: &'static str,
    pay: PayReply,
    invoice: InvoiceReply,
    expiry: u64,
    hold_pay: Duration,
    hold_invoice: Duration,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            allows_nostr: true,
            min_sendable: 1_000,
            max_sendable: 100_000_000,
            comment_allowed: 100,
            callback_host: "pay.example.test",
            pay: PayReply::Honest,
            invoice: InvoiceReply::Honest,
            expiry: 3_600,
            hold_pay: Duration::ZERO,
            hold_invoice: Duration::ZERO,
        }
    }
}

struct ProviderState {
    /// The provider's `nostrPubkey`: the key that signs receipts.
    keys: Keys,
    clock: Arc<TestClock>,
    rules: Mutex<HashMap<String, Rule>>,
    connections: AtomicUsize,
    /// `(Host header, request target)` of every request.
    requests: Mutex<Vec<(String, String)>>,
    serial: AtomicU64,
    invoices: Mutex<Vec<String>>,
}

impl ProviderState {
    fn rule(&self, user: &str) -> Rule {
        self.rules
            .lock()
            .unwrap()
            .get(user)
            .cloned()
            .unwrap_or_default()
    }

    fn respond(&self, target: &str) -> (Duration, Vec<u8>) {
        let path = target.split('?').next().unwrap_or_default();
        if let Some(user) = path.strip_prefix("/.well-known/lnurlp/") {
            let rule = self.rule(user);
            let body = match rule.pay {
                PayReply::Error(reason) => json!({ "status": "ERROR", "reason": reason }),
                PayReply::Honest => json!({
                    "tag": "payRequest",
                    "callback": format!("https://{}/cb/{user}", rule.callback_host),
                    "minSendable": rule.min_sendable,
                    "maxSendable": rule.max_sendable,
                    "metadata": "[[\"text/plain\",\"fixture tip\"]]",
                    "commentAllowed": rule.comment_allowed,
                    "allowsNostr": rule.allows_nostr,
                    "nostrPubkey": self.keys.public_key().to_hex(),
                }),
            };
            return (rule.hold_pay, body.to_string().into_bytes());
        }
        if let Some(user) = path.strip_prefix("/cb/") {
            let rule = self.rule(user);
            let amount: u64 = query_value(target, "amount").unwrap().parse().unwrap();
            let request_hash =
                query_value(target, "nostr").map(|value| sha256(percent_decode(value).as_bytes()));
            let (amount, hash) = match rule.invoice {
                InvoiceReply::Error(reason) => {
                    let body = json!({ "status": "ERROR", "reason": reason });
                    return (rule.hold_invoice, body.to_string().into_bytes());
                }
                InvoiceReply::Honest => (amount, request_hash),
                InvoiceReply::WrongAmount => (amount + 1_000, request_hash),
                InvoiceReply::WrongHash => (amount, Some([9; 32])),
            };
            let pr = build_invoice(
                amount,
                hash,
                self.clock.get(),
                rule.expiry,
                self.serial.fetch_add(1, Ordering::SeqCst),
            );
            self.invoices.lock().unwrap().push(pr.clone());
            let body = json!({ "pr": pr, "routes": [] });
            return (rule.hold_invoice, body.to_string().into_bytes());
        }
        (Duration::ZERO, b"{}".to_vec())
    }
}

async fn serve_http(mut socket: TcpStream, state: Arc<ProviderState>) {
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
    let host = request
        .lines()
        .find_map(|line| line.strip_prefix("Host: "))
        .unwrap_or_default()
        .trim()
        .to_owned();
    state.requests.lock().unwrap().push((host, target.clone()));
    let (hold, body) = state.respond(&target);
    if !hold.is_zero() {
        tokio::time::sleep(hold).await;
    }
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    if socket.write_all(head.as_bytes()).await.is_err() || socket.write_all(&body).await.is_err() {
        return;
    }
    let _ = socket.flush().await;
    // The client drops the connection when it has the body.
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while matches!(socket.read(&mut buffer).await, Ok(read) if read > 0) {}
    })
    .await;
}

struct Provider {
    state: Arc<ProviderState>,
    address: SocketAddr,
    task: JoinHandle<()>,
}

impl Provider {
    async fn start(clock: Arc<TestClock>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(ProviderState {
            keys: Keys::generate(),
            clock,
            rules: Mutex::new(HashMap::new()),
            connections: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            serial: AtomicU64::new(0),
            invoices: Mutex::new(Vec::new()),
        });
        let shared = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                shared.connections.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(serve_http(socket, shared.clone()));
            }
        });
        Self {
            state,
            address,
            task,
        }
    }

    fn keys(&self) -> &Keys {
        &self.state.keys
    }

    fn set_rule(&self, user: &str, rule: Rule) {
        self.state
            .rules
            .lock()
            .unwrap()
            .insert(user.to_owned(), rule);
    }

    fn connections(&self) -> usize {
        self.state.connections.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<(String, String)> {
        self.state.requests.lock().unwrap().clone()
    }

    /// The targets of the callback requests, in order.
    fn callbacks(&self) -> Vec<String> {
        self.requests()
            .into_iter()
            .map(|(_, target)| target)
            .filter(|target| target.starts_with("/cb/"))
            .collect()
    }

    /// The zap requests the provider received, exactly as sent, in order.
    fn zap_requests(&self) -> Vec<String> {
        self.callbacks()
            .iter()
            .filter_map(|target| query_value(target, "nostr").map(percent_decode))
            .collect()
    }

    fn invoices(&self) -> Vec<String> {
        self.state.invoices.lock().unwrap().clone()
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---- Relays behind a recording proxy ------------------------------------------

#[derive(Default)]
struct RelayLog {
    connections: AtomicUsize,
    active: AtomicUsize,
    /// `(connection, text)` of every frame a client sent.
    client_frames: Mutex<Vec<(usize, String)>>,
    /// The connection of every EVENT frame sent to a client.
    delivered: Mutex<Vec<usize>>,
    /// Sent to any client that asks for kind 9735, right after its REQ and
    /// whatever its filter says: a relay that ignores the filter.
    flood: Mutex<Vec<Event>>,
    /// A REQ whose text holds this needle reaches the relay this much later.
    /// Nothing else on the connection waits for it.
    slow: Mutex<Option<(String, Duration)>>,
}

struct ActiveConnection(Arc<RelayLog>);

impl Drop for ActiveConnection {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The subscription id of a REQ whose first filter asks for kind 9735 only.
fn receipt_subscription(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value[0] != "REQ" || value[2]["kinds"] != json!([9735]) {
        return None;
    }
    value[1].as_str().map(str::to_owned)
}

async fn serve_relay(listener: TcpListener, relay: LocalRelay, log: Arc<RelayLog>) {
    let mut sessions = JoinSet::new();
    while let Ok((socket, peer)) = listener.accept().await {
        let index = log.connections.fetch_add(1, Ordering::SeqCst);
        log.active.fetch_add(1, Ordering::SeqCst);
        let active = ActiveConnection(log.clone());
        let relay = relay.clone();
        let log = log.clone();
        sessions.spawn(async move {
            let _active = active;
            let Ok(client) = tokio_tungstenite::accept_async(socket).await else {
                return;
            };
            let (relay_side, proxy_side) = tokio::io::duplex(4 << 20);
            let session = tokio::spawn(async move {
                let _ = relay.take_connection(relay_side, peer).await;
            });
            let upstream =
                tokio_tungstenite::WebSocketStream::from_raw_socket(proxy_side, Role::Client, None)
                    .await;
            let (mut to_client, mut from_client) = client.split();
            let (to_relay, mut from_relay) = upstream.split();
            // Shared with the task that forwards a slowed REQ later.
            let to_relay = Arc::new(tokio::sync::Mutex::new(to_relay));
            'session: loop {
                tokio::select! {
                    message = from_client.next() => {
                        let Some(Ok(message)) = message else { break };
                        let mut flood = Vec::new();
                        let mut slow = None;
                        if let WsMessage::Text(text) = &message {
                            log.client_frames
                                .lock()
                                .unwrap()
                                .push((index, text.as_str().to_owned()));
                            if let Some(id) = receipt_subscription(text.as_str()) {
                                flood = log
                                    .flood
                                    .lock()
                                    .unwrap()
                                    .iter()
                                    .map(|event| json!(["EVENT", id, event]).to_string())
                                    .collect();
                            }
                            if let Some((needle, delay)) = log.slow.lock().unwrap().as_ref()
                                && text.as_str().starts_with("[\"REQ\"")
                                && text.as_str().contains(needle.as_str())
                            {
                                slow = Some(*delay);
                            }
                        }
                        if let Some(delay) = slow {
                            let to_relay = to_relay.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(delay).await;
                                let _ = to_relay.lock().await.send(message).await;
                            });
                            continue;
                        }
                        if to_relay.lock().await.send(message).await.is_err() {
                            break;
                        }
                        for text in flood {
                            log.delivered.lock().unwrap().push(index);
                            if to_client.send(WsMessage::Text(text.into())).await.is_err() {
                                break 'session;
                            }
                        }
                    }
                    message = from_relay.next() => {
                        let Some(Ok(message)) = message else { break };
                        if let WsMessage::Text(text) = &message
                            && text.as_str().starts_with("[\"EVENT\"")
                        {
                            log.delivered.lock().unwrap().push(index);
                        }
                        if to_client.send(message).await.is_err() {
                            break;
                        }
                    }
                }
            }
            session.abort();
        });
    }
}

/// A real `LocalRelay` served through the recording proxy. The relay is built
/// with the proxy's address, so it checks AUTH against the URL clients use.
struct TestRelay {
    relay: LocalRelay,
    url: String,
    log: Arc<RelayLog>,
    task: JoinHandle<()>,
}

impl TestRelay {
    async fn start(builder: LocalRelayBuilder) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let relay = builder.addr(address.ip()).port(address.port()).build();
        let log = Arc::new(RelayLog::default());
        let task = tokio::spawn(serve_relay(listener, relay.clone(), log.clone()));
        Self {
            relay,
            url: format!("ws://{address}"),
            log,
            task,
        }
    }

    async fn open() -> Self {
        Self::start(LocalRelay::builder()).await
    }

    /// AUTH for every read and write, like a private paid relay.
    async fn auth() -> Self {
        Self::start(LocalRelay::builder().nip42(LocalRelayBuilderNip42::read_and_write())).await
    }

    fn entry(&self) -> RelayEntry {
        RelayEntry::public(&self.url, true, true)
    }

    async fn add(&self, event: Event) {
        assert!(self.relay.add_event(event).await.unwrap().is_success());
    }

    fn connections(&self) -> usize {
        self.log.connections.load(Ordering::SeqCst)
    }

    fn active(&self) -> usize {
        self.log.active.load(Ordering::SeqCst)
    }

    fn frames(&self) -> Vec<(usize, Value)> {
        self.log
            .client_frames
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(index, text)| Some((*index, serde_json::from_str(text).ok()?)))
            .collect()
    }

    /// `(connection, first filter)` of every REQ for kind 9735.
    fn receipt_requests(&self) -> Vec<(usize, Value)> {
        self.frames()
            .into_iter()
            .filter(|(_, frame)| frame[0] == "REQ" && frame[2]["kinds"] == json!([9735]))
            .map(|(index, frame)| (index, frame[2].clone()))
            .collect()
    }

    /// `(connection, public key)` of every AUTH answer a client sent.
    fn auth_answers(&self) -> Vec<(usize, String)> {
        self.frames()
            .into_iter()
            .filter(|(_, frame)| frame[0] == "AUTH")
            .map(|(index, frame)| (index, frame[1]["pubkey"].as_str().unwrap().to_owned()))
            .collect()
    }

    /// Every event any client published here.
    fn published(&self) -> Vec<Value> {
        self.frames()
            .into_iter()
            .filter(|(_, frame)| frame[0] == "EVENT")
            .map(|(_, frame)| frame[1].clone())
            .collect()
    }

    /// EVENT frames sent to the client on `connection`.
    fn delivered_to(&self, connection: usize) -> usize {
        self.log
            .delivered
            .lock()
            .unwrap()
            .iter()
            .filter(|index| **index == connection)
            .count()
    }

    fn set_flood(&self, events: Vec<Event>) {
        *self.log.flood.lock().unwrap() = events;
    }

    /// From now on a REQ that names `author` reaches the relay `delay` later.
    fn slow_requests_for(&self, author: &PublicKey, delay: Duration) {
        *self.log.slow.lock().unwrap() = Some((author.to_hex(), delay));
    }
}

impl Drop for TestRelay {
    fn drop(&mut self) {
        self.task.abort();
        self.relay.shutdown();
    }
}

/// A loopback relay URL nothing listens on.
fn down_url() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    drop(listener);
    url
}

// ---- The world a test runs in ---------------------------------------------------

struct World {
    dir: TempDir,
    clock: Arc<TestClock>,
    resolver: Arc<CountingResolver>,
    dialer: Arc<LoopbackDialer>,
    provider: Provider,
}

impl World {
    async fn new() -> Self {
        let clock = TestClock::new();
        let provider = Provider::start(clock.clone()).await;
        Self {
            dir: TempDir::new(),
            resolver: Arc::new(CountingResolver::default()),
            dialer: Arc::new(LoopbackDialer {
                target: provider.address,
                dials: Mutex::new(Vec::new()),
            }),
            clock,
            provider,
        }
    }

    fn config(&self, defaults: Vec<RelayEntry>) -> SocialConfig {
        SocialConfig {
            data_dir: self.dir.0.clone(),
            default_relays: defaults,
            discovery_relays: vec![],
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            signer_timeout: TIMEOUT,
        }
    }

    /// Writes the saved state a service starts from: the follow list, and
    /// the player's own relay list when one is given.
    fn seed(&self, owner: &Keys, follows: &[PublicKey], own_list: Option<Vec<RelayEntry>>) {
        let mut state = StoredSocial::empty(&owner.public_key());
        state.contacts_event = Some(follow_list(owner, follows));
        state.local_relays = own_list;
        SnapshotStore::new(&self.dir.0).save(&state).unwrap();
    }

    async fn service(&self, config: SocialConfig, identity: LoadedIdentity) -> SocialService {
        let client = ZapClient::with_test_parts(
            self.dialer.clone(),
            self.resolver.clone(),
            self.clock.clone(),
            ZapNetwork::Mainnet,
        );
        SocialService::start_with_zap_client(config, identity, None, client)
            .await
            .unwrap()
    }

    fn history_file(&self) -> PathBuf {
        self.dir.0.join(ZAP_HISTORY_FILE)
    }
}

fn follow_list(owner: &Keys, follows: &[PublicKey]) -> Event {
    EventBuilder::new(Kind::ContactList, "")
        .tags(
            follows
                .iter()
                .map(|key| Tag::parse(["p".to_owned(), key.to_hex()]).unwrap()),
        )
        .finalize(owner)
        .unwrap()
}

fn profile(keys: &Keys, created_at: u64, content: Value) -> Event {
    EventBuilder::new(Kind::Metadata, content.to_string())
        .custom_created_at(Timestamp::from_secs(created_at))
        .finalize(keys)
        .unwrap()
}

/// A friend with a kind 0 that names `lud16`, stored on `relay`.
async fn friend(relay: &TestRelay, name: &str, lud16: &str) -> Keys {
    let keys = Keys::generate();
    relay
        .add(profile(
            &keys,
            nosblox_social::util::unix_now() - 100,
            json!({ "name": name, "lud16": lud16 }),
        ))
        .await;
    keys
}

fn contact(keys: &Keys) -> ZapTarget {
    ZapTarget::Contact {
        pubkey: keys.public_key(),
    }
}

/// A kind 9735 as a provider publishes it.
fn receipt(
    signer: &Keys,
    recipient: &PublicKey,
    bolt11: &str,
    description: &str,
    created_at: u64,
) -> Event {
    EventBuilder::new(Kind::ZapReceipt, "")
        .tags([
            Tag::parse(["p".to_owned(), recipient.to_hex()]).unwrap(),
            Tag::parse(["bolt11", bolt11]).unwrap(),
            Tag::parse(["description", description]).unwrap(),
        ])
        .custom_created_at(Timestamp::from_secs(created_at))
        .finalize(signer)
        .unwrap()
}

struct Tip {
    opened: ZapOpened,
    resolved: ZapResolved,
    review: ZapReview,
    invoice: ZapInvoice,
}

/// One whole contact tip: open, resolve, review and the one invoice.
async fn tip(
    service: &SocialService,
    target: &Keys,
    total_sat: u64,
    comment: &str,
    mode: ZapMode,
) -> Tip {
    let opened = service.zap_open(contact(target)).await.unwrap();
    let resolved = service.zap_resolve(&opened.session_id).await.unwrap();
    let review = service
        .zap_review(&opened.session_id, total_sat, comment, mode)
        .await
        .unwrap();
    let invoice = service.zap_prepare(&opened.session_id, 0).await.unwrap();
    Tip {
        opened,
        resolved,
        review,
        invoice,
    }
}

async fn state_of(service: &SocialService, zap_id: &str) -> ZapState {
    service.zap_status(zap_id).await.unwrap().state
}

fn tags_of(request: &str) -> Vec<Vec<String>> {
    let event: Value = serde_json::from_str(request).unwrap();
    serde_json::from_value(event["tags"].clone()).unwrap()
}

fn author_of(request: &str) -> String {
    let event: Value = serde_json::from_str(request).unwrap();
    event["pubkey"].as_str().unwrap().to_owned()
}

// ---- ZA9 and rule 7: no provider before Continue --------------------------------

#[tokio::test]
async fn za9_no_provider_is_contacted_before_continue() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let snapshot_file = world.dir.0.join(SNAPSHOT_FILE);
    let saved = fs::read(&snapshot_file).unwrap();
    let before = service.snapshot().await;

    let opened = service.zap_open(contact(&alice)).await.unwrap();

    // Open reads a profile from a relay and nothing else: no HTTP request,
    // no DNS lookup, no dial.
    assert_eq!(world.provider.connections(), 0);
    assert!(world.resolver.hosts().is_empty());
    assert!(world.dialer.dials().is_empty());
    assert_eq!(opened.recipients.len(), 1);
    let shown = &opened.recipients[0];
    assert_eq!(shown.pubkey, alice.public_key().to_hex());
    assert_eq!(shown.npub, nosblox_social::npub(&alice.public_key()));
    assert_eq!(shown.name.as_deref(), Some("Alice"));
    assert_eq!(shown.role, None);
    assert_eq!(shown.weight, 1);
    assert_eq!(shown.address, "alice@pay.example.test");
    assert_eq!(shown.provider_domain, "pay.example.test");
    // The shape the window reads (3.9), pinned.
    let json = serde_json::to_value(&opened).unwrap();
    assert_eq!(sorted_keys(&json), names(&["sessionId", "recipients"]));
    assert_eq!(
        sorted_keys(&json["recipients"][0]),
        names(&[
            "pubkey",
            "npub",
            "name",
            "role",
            "weight",
            "address",
            "providerDomain"
        ])
    );
    assert_eq!(json["recipients"][0]["role"], Value::Null);
    // The profile cache is only read: no Lightning address is stored, and
    // the saved file is byte for byte what it was.
    assert_eq!(fs::read(&snapshot_file).unwrap(), saved);
    assert_eq!(service.snapshot().await, before);
    assert!(!String::from_utf8_lossy(&saved).contains("lud16"));
    assert!(!world.history_file().exists());

    // The later steps are refused before Continue and contact no one.
    let id = &opened.session_id;
    assert_eq!(
        code(service.zap_review(id, 21, "", ZapMode::Private).await),
        ErrorCode::ZapNotResolved
    );
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::ZapNotResolved
    );
    assert_eq!(world.provider.connections(), 0);
    assert!(world.resolver.hosts().is_empty());

    // Control: Continue is what contacts the provider, once.
    let resolved = service.zap_resolve(id).await.unwrap();
    assert_eq!(world.provider.connections(), 1);
    assert_eq!(world.resolver.hosts(), ["pay.example.test"]);
    assert_eq!(world.dialer.dials(), ["pay.example.test"]);
    assert_eq!(
        world.provider.requests(),
        [(
            "pay.example.test".to_owned(),
            "/.well-known/lnurlp/alice".to_owned()
        )]
    );
    assert_eq!(
        resolved.modes,
        [ZapMode::Public, ZapMode::Anonymous, ZapMode::Private]
    );
    let range = &resolved.recipients[0];
    assert!(range.can_zap);
    assert_eq!((range.min_sat, range.max_sat), (1, 100_000));
    assert_eq!(range.comment_max, 100);
    assert_eq!(range.callback_domain, "pay.example.test");
    let json = serde_json::to_value(&resolved).unwrap();
    assert_eq!(sorted_keys(&json), names(&["recipients", "modes"]));
    assert_eq!(
        sorted_keys(&json["recipients"][0]),
        names(&["canZap", "minSat", "maxSat", "commentMax", "callbackDomain"])
    );
    assert_eq!(json["modes"], json!(["public", "anonymous", "private"]));
    // A resolved session answers again without another request.
    assert_eq!(service.zap_resolve(id).await.unwrap(), resolved);
    assert_eq!(world.provider.connections(), 1);

    service.shutdown().await;
}

// ---- ZA4: the public zap, and ZA6 on a real relay --------------------------------

#[tokio::test]
async fn za4_public_zap_is_signed_by_the_identity_and_its_receipt_is_seen() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    // The player's own list: two public read relays, one public write-only
    // relay and one private relay. A default relay and a discovery relay are
    // configured too. Only the two public read relays may be named.
    let (second, write_only, private, default, discovery) =
        (down_url(), down_url(), down_url(), down_url(), down_url());
    world.seed(
        &owner,
        &[alice.public_key()],
        Some(vec![
            relay.entry(),
            RelayEntry::public(&second, true, false),
            RelayEntry::public(&write_only, false, true),
        ]),
    );
    RelayPrivacyStore::new(&world.dir.0)
        .save(&RelayPrivacy {
            version: 1,
            private_only: false,
            private_relays: vec![RelayEntry {
                private: true,
                ..RelayEntry::public(&private, true, true)
            }],
        })
        .unwrap();
    let mut config = world.config(vec![RelayEntry::public(&default, true, true)]);
    config.discovery_relays = vec![discovery.clone()];
    let service = world
        .service(config, LoadedIdentity::Local(owner.clone()))
        .await;
    let before = service.snapshot().await;
    eventually!("the service's own connection", relay.active() == 1);
    let pooled = relay.connections();

    let tip = tip(&service, &alice, 21, "gg wp", ZapMode::Public).await;
    assert_eq!(
        serde_json::to_value(&tip.review).unwrap(),
        json!({ "shares": [{ "recipientIndex": 0, "amountSat": 21 }] })
    );
    assert_eq!(tip.resolved.recipients.len(), tip.opened.recipients.len());

    // Exactly one zap request reached the provider, with the tags of 3.5 in
    // order and nothing else: no `e`, `a`, `k` or `P`.
    let requests = world.provider.zap_requests();
    assert_eq!(requests.len(), 1);
    let sent = &requests[0];
    let event = Event::from_json(sent).unwrap();
    event.verify().unwrap();
    assert_eq!(event.kind, Kind::ZapRequest);
    assert_eq!(event.pubkey, owner.public_key());
    assert_eq!(event.content, "gg wp");
    let lnurl = lnurl_encode("https://pay.example.test/.well-known/lnurlp/alice").unwrap();
    assert_eq!(
        tags_of(sent),
        vec![
            vec!["relays".to_owned(), relay.url.clone(), second.clone()],
            vec!["amount".to_owned(), "21000".to_owned()],
            vec!["lnurl".to_owned(), lnurl.clone()],
            vec!["p".to_owned(), alice.public_key().to_hex()],
        ]
    );
    // Private, write-only, default and discovery relays are never named.
    for hidden in [&private, &write_only, &default, &discovery] {
        assert!(!sent.contains(hidden.as_str()), "{hidden} was named");
    }
    // The callback carries the same amount and the same `lnurl`.
    let callback = &world.provider.callbacks()[0];
    assert_eq!(query_value(callback, "amount"), Some("21000"));
    assert_eq!(query_value(callback, "lnurl"), Some(lnurl.as_str()));
    // The bytes hashed are the bytes sent: the provider signed an invoice
    // over SHA-256 of exactly what it received, and that invoice passed.
    assert_eq!(
        world.provider.invoices(),
        std::slice::from_ref(&tip.invoice.invoice)
    );

    // The invoice as the window gets it.
    let shown = &tip.invoice;
    assert_eq!(shown.amount_sat, 21);
    assert!(shown.invoice.starts_with("lnbc"));
    assert_eq!(shown.invoice, shown.invoice.to_ascii_lowercase());
    assert!(shown.receipt_expected);
    assert_eq!(shown.expires_at, world.clock.get() + 3_600);
    let qr = shown.qr.as_ref().expect("the invoice fits a QR code");
    assert_eq!(qr.rows.len(), qr.size);
    assert!(qr.rows.iter().all(|row| row.len() == qr.size));
    let json = serde_json::to_value(shown).unwrap();
    assert_eq!(
        sorted_keys(&json),
        names(&[
            "zapId",
            "amountSat",
            "invoice",
            "qr",
            "expiresAt",
            "receiptExpected"
        ])
    );
    assert_eq!(sorted_keys(&json["qr"]), names(&["size", "rows"]));
    assert_eq!(
        serde_json::to_value(service.zap_status(&shown.zap_id).await.unwrap()).unwrap(),
        json!({ "state": "waiting" })
    );

    // The watch: one new connection, and one filter with the provider key as
    // author, the recipient, `since`, and no limit.
    eventually!(
        "the receipt subscription",
        !relay.receipt_requests().is_empty()
    );
    let (watch_connection, filter) = relay.receipt_requests().remove(0);
    assert_eq!(relay.connections(), pooled + 1);
    assert_eq!(watch_connection, pooled);
    assert_eq!(
        filter,
        json!({
            "kinds": [9735],
            "authors": [world.provider.keys().public_key().to_hex()],
            "#p": [alice.public_key().to_hex()],
            "since": event.created_at.as_secs() - 600,
        })
    );

    // Receipts that are not this tip's are ignored: another invoice, a
    // description whose amount was altered (its id no longer matches), and
    // another zap request altogether.
    let provider = world.provider.keys();
    let now = world.clock.get();
    let other_invoice = build_invoice(21_000, Some(sha256(sent.as_bytes())), now, 3_600, 9_999);
    let altered = sent.replace("21000", "22000");
    let unrelated = EventBuilder::new(Kind::ZapRequest, "")
        .tags(event.tags.iter().cloned())
        .finalize(&Keys::generate())
        .unwrap()
        .as_json();
    for junk in [
        receipt(provider, &alice.public_key(), &other_invoice, sent, now),
        receipt(provider, &alice.public_key(), &shown.invoice, &altered, now),
        receipt(
            provider,
            &alice.public_key(),
            &shown.invoice,
            &unrelated,
            now,
        ),
    ] {
        relay.add(junk).await;
    }
    eventually!(
        "the three junk receipts",
        relay.delivered_to(watch_connection) >= 3
    );
    tokio::time::sleep(SETTLE).await;
    assert_eq!(state_of(&service, &shown.zap_id).await, ZapState::Waiting);

    // The valid one is accepted: with the invoice in upper case, and dated
    // 5 minutes before the request, as a provider with a slow clock (or a PC
    // with a fast one) dates it. The relay honours `since`, so the 600 s
    // margin is what lets it through.
    relay
        .add(receipt(
            provider,
            &alice.public_key(),
            &shown.invoice.to_ascii_uppercase(),
            sent,
            now - 300,
        ))
        .await;
    eventually!(
        "the receipt",
        state_of(&service, &shown.zap_id).await == ZapState::ReceiptSeen
    );
    // The watch is over: its connection closes, the service's own stays.
    eventually!("the watch connection to close", relay.active() == 1);

    // History: one entry for the one invoice shown, in the closed schema,
    // with no invoice string.
    eventually!(
        "the history state",
        service.zap_history().unwrap()[0].state == ZapState::ReceiptSeen
    );
    let history = service.zap_history().unwrap();
    assert_eq!(history.len(), 1);
    let entry = &history[0];
    assert_eq!(entry.target_kind, ZapTargetKind::Contact);
    assert_eq!(entry.recipient, alice.public_key().to_hex());
    assert_eq!(entry.amount_sat, 21);
    assert_eq!(entry.mode, ZapMode::Public);
    assert_eq!(entry.provider_domain, "pay.example.test");
    assert_eq!(entry.payment_hash.len(), 64);
    let stored = fs::read_to_string(world.history_file()).unwrap();
    assert!(!stored.contains(&shown.invoice));
    assert!(!stored.contains("lnbc"));

    // ZA9: a tip changes no friends, profile or relay list, and the zap
    // request is never published: nothing was written to any relay.
    assert_eq!(service.snapshot().await, before);
    assert!(relay.published().is_empty());

    service.shutdown().await;
}

// ---- ZA4: the remote signer path -------------------------------------------------

struct SignerActions {
    reject_sign: bool,
    public_key_requests: Arc<AtomicUsize>,
    /// The kind of every event the signer was asked to sign.
    signed_kinds: Arc<Mutex<Vec<u16>>>,
}

impl NostrConnectSignerActions for SignerActions {
    fn approve(&self, _client: &PublicKey, request: &NostrConnectRequest) -> bool {
        match request {
            NostrConnectRequest::GetPublicKey => {
                self.public_key_requests.fetch_add(1, Ordering::Relaxed);
            }
            NostrConnectRequest::SignEvent(unsigned) => {
                self.signed_kinds
                    .lock()
                    .unwrap()
                    .push(unsigned.kind.as_u16());
                return !self.reject_sign;
            }
            _ => {}
        }
        true
    }
}

/// A NIP-46 signer app on the test relay, holding the user's key.
struct SignerApp {
    user: Keys,
    signer: NostrConnectRemoteSigner,
    task: JoinHandle<()>,
    public_key_requests: Arc<AtomicUsize>,
    signed_kinds: Arc<Mutex<Vec<u16>>>,
}

impl SignerApp {
    async fn start(relay: &TestRelay, reject_sign: bool) -> Self {
        let user = Keys::generate();
        let signer = NostrConnectRemoteSigner::new(
            NostrConnectKeys::new(Keys::generate(), user.clone()),
            [relay.url.as_str()],
            None,
            None,
        )
        .unwrap();
        let public_key_requests = Arc::new(AtomicUsize::new(0));
        let signed_kinds = Arc::new(Mutex::new(Vec::new()));
        let actions = SignerActions {
            reject_sign,
            public_key_requests: public_key_requests.clone(),
            signed_kinds: signed_kinds.clone(),
        };
        let server = signer.clone();
        let task = tokio::spawn(async move { server.serve(actions).await.unwrap() });
        // The signer subscribes with `since(now)`; give it time to listen, as
        // a real signer app already is (tests/remote.rs).
        tokio::time::sleep(Duration::from_millis(1100)).await;
        Self {
            user,
            signer,
            task,
            public_key_requests,
            signed_kinds,
        }
    }

    fn identity(&self, relay: &TestRelay) -> LoadedIdentity {
        LoadedIdentity::Remote(RemoteIdentity {
            user: self.user.public_key(),
            signer: *self.signer.bunker_uri().remote_signer_public_key().unwrap(),
            relays: vec![relay.url.clone()],
            client_keys: Keys::generate(),
            connect_secret: None,
        })
    }

    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

#[tokio::test]
async fn za4_a_remote_signer_signs_the_public_zap_request() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let app = SignerApp::start(&relay, false).await;
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&app.user, &[alice.public_key()], None);
    let service = world
        .service(world.config(vec![relay.entry()]), app.identity(&relay))
        .await;

    let tip = tip(&service, &alice, 7, "", ZapMode::Public).await;

    // One signature was asked for, and it was a zap request and nothing else.
    assert_eq!(*app.signed_kinds.lock().unwrap(), [9734]);
    assert_eq!(app.public_key_requests.load(Ordering::Relaxed), 1);
    let sent = &world.provider.zap_requests()[0];
    let event = Event::from_json(sent).unwrap();
    event.verify().unwrap();
    assert_eq!(event.pubkey, app.user.public_key());
    assert_eq!(tags_of(sent)[1], ["amount", "7000"]);
    assert!(tip.invoice.receipt_expected);
    assert_eq!(service.zap_history().unwrap().len(), 1);

    service.shutdown().await;
    app.stop().await;
}

#[tokio::test]
async fn za4_a_refused_signature_sends_nothing_to_the_provider() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let app = SignerApp::start(&relay, true).await;
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&app.user, &[alice.public_key()], None);
    let service = world
        .service(world.config(vec![relay.entry()]), app.identity(&relay))
        .await;

    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = &opened.session_id;
    let resolved = service.zap_resolve(id).await.unwrap();
    // A signer-app identity can sign, so the public zap is on offer.
    assert!(resolved.modes.contains(&ZapMode::Public));
    service
        .zap_review(id, 7, "", ZapMode::Public)
        .await
        .unwrap();
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::RemoteSignerRejected
    );

    // The signer was asked once, for a zap request. The provider saw the
    // pay request only: no callback, no invoice, nothing shown or recorded.
    assert_eq!(*app.signed_kinds.lock().unwrap(), [9734]);
    assert!(world.provider.callbacks().is_empty());
    assert_eq!(world.provider.connections(), 1);
    assert!(world.provider.invoices().is_empty());
    assert!(service.zap_history().unwrap().is_empty());
    assert!(relay.receipt_requests().is_empty());

    service.shutdown().await;
    app.stop().await;
}

// ---- ZA4 and finding 09: the anonymous zap ---------------------------------------

#[tokio::test]
async fn za4_anonymous_zap_names_the_default_relays_and_never_signs_in() {
    let world = World::new().await;
    // One relay that demands sign-in for every read. It is the configured
    // default relay and also a relay the player added.
    let relay = TestRelay::auth().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let second = down_url();
    world.seed(
        &owner,
        &[alice.public_key()],
        Some(vec![relay.entry(), RelayEntry::public(&second, true, true)]),
    );
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let owner_hex = owner.public_key().to_hex();

    // Control: the owner's own sync does sign in there, with the owner's key.
    service.sync().await.unwrap();
    let signed_in = relay.auth_answers();
    assert!(!signed_in.is_empty(), "the relay did not demand sign-in");
    assert!(signed_in.iter().all(|(_, key)| *key == owner_hex));

    let first = tip(&service, &alice, 5, "", ZapMode::Anonymous).await;
    // The relay refuses the keyless watch, which counts as no answer.
    eventually!(
        "the watch to end unanswered",
        state_of(&service, &first.invoice.zap_id).await == ZapState::WatchEnded
    );
    let (watch_connection, filter) = relay.receipt_requests().remove(0);
    // The watch ran on a connection of its own, never one the owner signed
    // in on, and nothing on it names the owner: no AUTH and no owner filter.
    assert!(
        signed_in
            .iter()
            .all(|(index, _)| *index != watch_connection)
    );
    assert_eq!(
        filter["authors"],
        json!([world.provider.keys().public_key().to_hex()])
    );
    for (index, frame) in relay.frames() {
        if index == watch_connection {
            assert_ne!(frame[0], "AUTH", "the watch answered AUTH");
            assert!(!frame.to_string().contains(&owner_hex), "{frame}");
        }
    }
    assert!(
        relay
            .auth_answers()
            .iter()
            .all(|(index, key)| *index != watch_connection && *key == owner_hex),
        "the watch connection signed in"
    );

    // A second anonymous zap, then a public one for the control.
    let second_tip = tip(&service, &alice, 5, "", ZapMode::Anonymous).await;
    let public = tip(&service, &alice, 5, "", ZapMode::Public).await;
    let requests = world.provider.zap_requests();
    assert_eq!(requests.len(), 3);
    // One-time keys: never the identity, and different every time.
    let authors: Vec<String> = requests.iter().map(|request| author_of(request)).collect();
    assert_ne!(authors[0], owner_hex);
    assert_ne!(authors[1], owner_hex);
    assert_ne!(authors[0], authors[1]);
    for request in &requests[..2] {
        Event::from_json(request).unwrap().verify().unwrap();
        // Exactly the configured default relays, although the player's own
        // list differs.
        assert_eq!(tags_of(request)[0], ["relays", relay.url.as_str()]);
        assert!(!request.contains(&second));
    }
    // Control: the public zap is the identity's and names the player's list.
    assert_eq!(authors[2], owner_hex);
    assert_eq!(
        tags_of(&requests[2])[0],
        ["relays", relay.url.as_str(), second.as_str()]
    );
    assert!(second_tip.invoice.receipt_expected && public.invoice.receipt_expected);
    let modes: Vec<ZapMode> = service
        .zap_history()
        .unwrap()
        .iter()
        .map(|entry| entry.mode)
        .collect();
    assert_eq!(
        modes,
        [ZapMode::Anonymous, ZapMode::Anonymous, ZapMode::Public]
    );

    service.shutdown().await;
}

// ---- ZA6: the watch against relays that misbehave ---------------------------------

fn junk_receipts(count: usize, recipient: &PublicKey, created_at: u64) -> Vec<Event> {
    (0..count)
        .map(|index| {
            receipt(
                &Keys::generate(),
                recipient,
                "lnbc1junk",
                &format!("junk {index}"),
                created_at,
            )
        })
        .collect()
}

#[tokio::test]
async fn za6_each_relay_has_its_own_cap_and_since_keeps_old_receipts_out() {
    let world = World::new().await;
    let noisy = TestRelay::open().await;
    let quiet = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&quiet, "Alice", "alice@pay.example.test").await;
    world.seed(
        &owner,
        &[alice.public_key()],
        Some(vec![noisy.entry(), quiet.entry()]),
    );
    let service = world
        .service(world.config(vec![]), LoadedIdentity::Local(owner.clone()))
        .await;
    eventually!(
        "the service's own connections",
        noisy.active() == 1 && quiet.active() == 1
    );
    let provider = world.provider.keys();
    let now = world.clock.get();
    // Stored receipts from the same provider for the same recipient, older
    // than `since`: an honest relay does not replay them, so they use up
    // nobody's cap.
    for index in 0..60 {
        quiet
            .add(receipt(
                provider,
                &alice.public_key(),
                "lnbc1old",
                &format!("old {index}"),
                now - 100_000,
            ))
            .await;
    }

    // Case 1: one relay ignores the filter and sends 50 events of its own.
    noisy.set_flood(junk_receipts(50, &alice.public_key(), now));
    let first = tip(&service, &alice, 3, "", ZapMode::Public).await;
    let sent = world.provider.zap_requests()[0].clone();
    // It reaches its cap and leaves the watch: its connection is dropped.
    eventually!("the noisy relay to leave", {
        let asked = noisy.receipt_requests();
        asked.len() == 1 && noisy.delivered_to(asked[0].0) >= 50 && noisy.active() == 1
    });
    assert_eq!(
        state_of(&service, &first.invoice.zap_id).await,
        ZapState::Waiting
    );
    let valid = receipt(
        provider,
        &alice.public_key(),
        &first.invoice.invoice,
        &sent,
        now,
    );
    // Control: the valid receipt on the relay that left is not seen.
    noisy.add(valid.clone()).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        state_of(&service, &first.invoice.zap_id).await,
        ZapState::Waiting
    );
    // The other relay still counts, and none of the 60 old receipts reached
    // its watch connection.
    let (quiet_watch, quiet_filter) = quiet.receipt_requests().remove(0);
    assert!(quiet_filter["since"].as_u64().unwrap() > now - 100_000);
    assert_eq!(quiet.delivered_to(quiet_watch), 0);
    quiet.add(valid).await;
    eventually!(
        "the receipt from the other relay",
        state_of(&service, &first.invoice.zap_id).await == ZapState::ReceiptSeen
    );
    assert_eq!(quiet.delivered_to(quiet_watch), 1);

    // Case 2, the edge. The relay sends 48 events of its own and replays the
    // first tip's receipt, which is not this tip's: 49 events that count.
    // The valid receipt, the 50th from the same relay, is still accepted.
    noisy.set_flood(junk_receipts(48, &alice.public_key(), now));
    let second = tip(&service, &alice, 4, "", ZapMode::Public).await;
    let sent = world.provider.zap_requests()[1].clone();
    eventually!("the second flood", {
        let asked = noisy.receipt_requests();
        asked.len() == 2 && noisy.delivered_to(asked[1].0) >= 49
    });
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        state_of(&service, &second.invoice.zap_id).await,
        ZapState::Waiting
    );
    noisy
        .add(receipt(
            provider,
            &alice.public_key(),
            &second.invoice.invoice,
            &sent,
            now,
        ))
        .await;
    eventually!(
        "the 50th event to be the receipt",
        state_of(&service, &second.invoice.zap_id).await == ZapState::ReceiptSeen
    );

    service.shutdown().await;
}

// ---- 3.7 and 3.8: how a watch ends, and what history keeps -----------------------

#[tokio::test]
async fn watch_end_states_reach_status_and_history() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    eventually!("the service's own connection", relay.active() == 1);

    // A private tip: no zap request, no watch, no receipt expected.
    let private = tip(&service, &alice, 9, "thanks", ZapMode::Private).await;
    assert!(!private.invoice.receipt_expected);
    assert_eq!(
        state_of(&service, &private.invoice.zap_id).await,
        ZapState::NoReceiptExpected
    );
    let callback = world.provider.callbacks()[0].clone();
    assert_eq!(callback, "/cb/alice?amount=9000&comment=thanks");
    assert!(world.provider.zap_requests().is_empty());
    tokio::time::sleep(SETTLE).await;
    assert!(relay.receipt_requests().is_empty());
    assert_eq!(relay.connections(), 1);
    // The backend-held invoice, for the wallet handoff.
    assert_eq!(
        service
            .zap_wallet_invoice(&private.invoice.zap_id)
            .await
            .unwrap(),
        private.invoice.invoice
    );

    // Closing the dialog: the watch stops, its connection closes, and the
    // entry is written as `watch-ended`.
    let closed = tip(&service, &alice, 10, "", ZapMode::Public).await;
    eventually!("the watch connection", relay.active() == 2);
    // While it runs, history reads `watch-ended`: it never shows `waiting`.
    assert_eq!(
        state_of(&service, &closed.invoice.zap_id).await,
        ZapState::Waiting
    );
    assert_eq!(
        service.zap_history().unwrap()[1].state,
        ZapState::WatchEnded
    );
    assert!(
        fs::read_to_string(world.history_file())
            .unwrap()
            .contains("\"waiting\"")
    );
    service.zap_close(&closed.opened.session_id).await.unwrap();
    // The closer wrote the last state itself, before it returned.
    assert!(
        !fs::read_to_string(world.history_file())
            .unwrap()
            .contains("\"waiting\"")
    );
    eventually!("the watch connection to close", relay.active() == 1);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(relay.active(), 1);
    assert_eq!(relay.connections(), 2, "the watch connected again");
    // No live session: every command says so.
    assert_eq!(
        code(service.zap_status(&closed.invoice.zap_id).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_wallet_invoice(&closed.invoice.zap_id).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_close(&closed.opened.session_id).await),
        ErrorCode::ZapSessionExpired
    );

    // Ten minutes with no receipt, the invoice still good: `watch-ended`.
    let timed = tip(&service, &alice, 11, "", ZapMode::Public).await;
    assert_eq!(
        state_of(&service, &timed.invoice.zap_id).await,
        ZapState::Waiting
    );
    world.clock.advance(599);
    assert_eq!(
        state_of(&service, &timed.invoice.zap_id).await,
        ZapState::Waiting
    );
    world.clock.advance(2);
    assert_eq!(
        state_of(&service, &timed.invoice.zap_id).await,
        ZapState::WatchEnded
    );
    eventually!("the timed-out watch to close", relay.active() == 1);

    // An invoice that expires first: `invoice-expired`, and the wallet
    // handoff refuses it.
    world.provider.set_rule(
        "alice",
        Rule {
            expiry: 300,
            ..Rule::default()
        },
    );
    let expiring = tip(&service, &alice, 12, "", ZapMode::Public).await;
    assert_eq!(expiring.invoice.expires_at, world.clock.get() + 300);
    assert!(
        service
            .zap_wallet_invoice(&expiring.invoice.zap_id)
            .await
            .is_ok()
    );
    world.clock.advance(301);
    assert_eq!(
        state_of(&service, &expiring.invoice.zap_id).await,
        ZapState::InvoiceExpired
    );
    assert_eq!(
        code(service.zap_wallet_invoice(&expiring.invoice.zap_id).await),
        ErrorCode::ZapInvoiceExpired
    );
    eventually!("the expired watch to close", relay.active() == 1);

    // One entry per invoice shown, each with its last state.
    eventually!(
        "the last history state",
        service.zap_history().unwrap()[3].state == ZapState::InvoiceExpired
    );
    let history = service.zap_history().unwrap();
    let states: Vec<(u64, ZapMode, ZapState)> = history
        .iter()
        .map(|entry| (entry.amount_sat, entry.mode, entry.state))
        .collect();
    assert_eq!(
        states,
        [
            (9, ZapMode::Private, ZapState::NoReceiptExpected),
            (10, ZapMode::Public, ZapState::WatchEnded),
            (11, ZapMode::Public, ZapState::WatchEnded),
            (12, ZapMode::Public, ZapState::InvoiceExpired),
        ]
    );
    let hashes: std::collections::BTreeSet<&str> = history
        .iter()
        .map(|entry| entry.payment_hash.as_str())
        .collect();
    assert_eq!(hashes.len(), 4);
    let json = serde_json::to_value(&history[0]).unwrap();
    assert_eq!(
        sorted_keys(&json),
        names(&[
            "time",
            "targetKind",
            "recipient",
            "amountSat",
            "mode",
            "providerDomain",
            "paymentHash",
            "state"
        ])
    );

    service.shutdown().await;
}

// ---- ZA7: the modes on offer ------------------------------------------------------

/// Opens and resolves a tip to `target` and returns the session and its modes.
async fn modes_for(service: &SocialService, target: &Keys) -> (String, Vec<ZapMode>) {
    let opened = service.zap_open(contact(target)).await.unwrap();
    let resolved = service.zap_resolve(&opened.session_id).await.unwrap();
    (opened.session_id, resolved.modes)
}

#[tokio::test]
async fn za7_a_read_only_identity_and_a_plain_provider_get_their_modes() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let plain = friend(&relay, "Plain", "plain@pay.example.test").await;
    world.provider.set_rule(
        "plain",
        Rule {
            allows_nostr: false,
            ..Rule::default()
        },
    );
    world.seed(&owner, &[alice.public_key(), plain.public_key()], None);

    // Control: an identity that can sign is offered all three modes.
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let (_, modes) = modes_for(&service, &alice).await;
    assert_eq!(
        modes,
        [ZapMode::Public, ZapMode::Anonymous, ZapMode::Private]
    );
    // A provider without zap support: the private tip only.
    let (id, modes) = modes_for(&service, &plain).await;
    assert_eq!(modes, [ZapMode::Private]);
    for mode in [ZapMode::Public, ZapMode::Anonymous] {
        assert_eq!(
            code(service.zap_review(&id, 5, "", mode).await),
            ErrorCode::ZapModeUnavailable
        );
    }
    service
        .zap_review(&id, 5, "", ZapMode::Private)
        .await
        .unwrap();
    service.shutdown().await;

    // A read-only identity cannot send a public zap. It is still offered the
    // anonymous zap, which its key never signs, and the private tip.
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::ReadOnly(owner.public_key()),
        )
        .await;
    let (id, modes) = modes_for(&service, &alice).await;
    assert_eq!(modes, [ZapMode::Anonymous, ZapMode::Private]);
    let callbacks = world.provider.callbacks().len();
    assert_eq!(
        code(service.zap_review(&id, 5, "", ZapMode::Public).await),
        ErrorCode::ZapModeUnavailable
    );
    // Not reviewed, so nothing can be prepared, and nothing was sent.
    assert_eq!(
        code(service.zap_prepare(&id, 0).await),
        ErrorCode::ZapNotReviewed
    );
    assert_eq!(world.provider.callbacks().len(), callbacks);
    service
        .zap_review(&id, 5, "", ZapMode::Anonymous)
        .await
        .unwrap();
    service.zap_prepare(&id, 0).await.unwrap();
    let request = world.provider.zap_requests().pop().unwrap();
    assert_ne!(author_of(&request), owner.public_key().to_hex());
    service.shutdown().await;
}

#[tokio::test]
async fn za7_private_only_mode_offers_the_private_tip_only() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let default = down_url();
    world.seed(&owner, &[alice.public_key()], None);
    let private = RelayEntry {
        private: true,
        ..relay.entry()
    };
    RelayPrivacyStore::new(&world.dir.0)
        .save(&RelayPrivacy {
            version: 1,
            private_only: true,
            private_relays: vec![private],
        })
        .unwrap();
    let service = world
        .service(
            world.config(vec![RelayEntry::public(&default, true, true)]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;

    // The profile is read from the private relay, and Continue applies here
    // too: the provider is contacted only by the resolve.
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    assert_eq!(world.provider.connections(), 0);
    let id = &opened.session_id;
    let resolved = service.zap_resolve(id).await.unwrap();
    assert!(resolved.recipients[0].can_zap);
    assert_eq!(resolved.modes, [ZapMode::Private]);
    for mode in [ZapMode::Public, ZapMode::Anonymous] {
        assert_eq!(
            code(service.zap_review(id, 5, "", mode).await),
            ErrorCode::ZapPrivateOnly
        );
    }
    service
        .zap_review(id, 5, "", ZapMode::Private)
        .await
        .unwrap();
    let invoice = service.zap_prepare(id, 0).await.unwrap();
    assert!(!invoice.receipt_expected);
    // No zap request exists, so no relay is named to anyone.
    assert!(world.provider.zap_requests().is_empty());
    assert_eq!(world.provider.callbacks(), ["/cb/alice?amount=5000"]);
    tokio::time::sleep(SETTLE).await;
    assert!(relay.receipt_requests().is_empty());

    service.shutdown().await;
}

#[tokio::test]
async fn za7_a_mode_without_relays_is_refused_with_its_code() {
    // No public read relay: the profile is read from a private relay, the
    // player's public list is write-only, and a default relay is configured.
    {
        let world = World::new().await;
        let relay = TestRelay::open().await;
        let owner = Keys::generate();
        let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
        let (write_only, default) = (down_url(), down_url());
        world.seed(
            &owner,
            &[alice.public_key()],
            Some(vec![RelayEntry::public(&write_only, false, true)]),
        );
        RelayPrivacyStore::new(&world.dir.0)
            .save(&RelayPrivacy {
                version: 1,
                private_only: false,
                private_relays: vec![RelayEntry {
                    private: true,
                    ..relay.entry()
                }],
            })
            .unwrap();
        let service = world
            .service(
                world.config(vec![RelayEntry::public(&default, true, true)]),
                LoadedIdentity::Local(owner.clone()),
            )
            .await;
        let (id, modes) = modes_for(&service, &alice).await;
        assert_eq!(modes, [ZapMode::Anonymous, ZapMode::Private]);
        assert_eq!(
            code(service.zap_review(&id, 5, "", ZapMode::Public).await),
            ErrorCode::ZapNoRelays
        );
        // The anonymous zap names the default relay, never the private one.
        service
            .zap_review(&id, 5, "", ZapMode::Anonymous)
            .await
            .unwrap();
        service.zap_prepare(&id, 0).await.unwrap();
        let request = world.provider.zap_requests().pop().unwrap();
        assert_eq!(tags_of(&request)[0], ["relays", default.as_str()]);
        assert!(!request.contains(&relay.url));
        service.shutdown().await;
    }
    // No default relay configured: the anonymous zap has nothing to name.
    {
        let world = World::new().await;
        let relay = TestRelay::open().await;
        let owner = Keys::generate();
        let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
        world.seed(&owner, &[alice.public_key()], Some(vec![relay.entry()]));
        let service = world
            .service(world.config(vec![]), LoadedIdentity::Local(owner.clone()))
            .await;
        let (id, modes) = modes_for(&service, &alice).await;
        assert_eq!(modes, [ZapMode::Public, ZapMode::Private]);
        assert_eq!(
            code(service.zap_review(&id, 5, "", ZapMode::Anonymous).await),
            ErrorCode::ZapNoRelays
        );
        assert!(world.provider.callbacks().is_empty());
        service.shutdown().await;
    }
}

// ---- 3.9: session and command rules ------------------------------------------------

#[tokio::test]
async fn commands_follow_the_session_order_and_its_limits() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let stranger = friend(&relay, "Stranger", "stranger@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;

    // No session: every command gives the one code.
    assert_eq!(
        code(service.zap_resolve("none").await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_review("none", 5, "", ZapMode::Private).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_prepare("none", 0).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_status("none").await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_close("none").await),
        ErrorCode::ZapSessionExpired
    );
    // Only a contact in the follow list can be tipped.
    assert_eq!(
        code(service.zap_open(contact(&stranger)).await),
        ErrorCode::ZapTargetRefused
    );
    assert_eq!(world.provider.connections(), 0);

    // A second open ends the first session.
    let first = service.zap_open(contact(&alice)).await.unwrap();
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    assert_ne!(first.session_id, opened.session_id);
    assert_eq!(
        code(service.zap_resolve(&first.session_id).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(world.provider.connections(), 0);
    let id = &opened.session_id;
    service.zap_resolve(id).await.unwrap();

    // Prepare needs a review, and the next recipient in order.
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::ZapNotReviewed
    );
    // What a review refuses, before anything is signed or sent.
    for total in [0, 1_000_001, 100_001] {
        assert_eq!(
            code(service.zap_review(id, total, "", ZapMode::Public).await),
            ErrorCode::ZapAmountRange,
            "{total}"
        );
    }
    let long = "x".repeat(281);
    assert_eq!(
        code(service.zap_review(id, 5, &long, ZapMode::Public).await),
        ErrorCode::ZapCommentTooLong
    );
    // A private tip is also held to the provider's own limit (100 here).
    let medium = "x".repeat(101);
    assert_eq!(
        code(service.zap_review(id, 5, &medium, ZapMode::Private).await),
        ErrorCode::ZapCommentTooLong
    );
    service
        .zap_review(id, 5, &medium, ZapMode::Public)
        .await
        .unwrap();
    // A review may be replaced until the first prepare: the last one counts.
    service
        .zap_review(id, 15, "second", ZapMode::Public)
        .await
        .unwrap();
    assert_eq!(
        code(service.zap_prepare(id, 1).await),
        ErrorCode::ZapNotReviewed
    );
    assert!(world.provider.callbacks().is_empty());
    assert_eq!(world.provider.connections(), 1);

    let invoice = service.zap_prepare(id, 0).await.unwrap();
    assert_eq!(invoice.amount_sat, 15);
    assert_eq!(
        query_value(&world.provider.callbacks()[0], "amount"),
        Some("15000")
    );
    let event = Event::from_json(&world.provider.zap_requests()[0]).unwrap();
    assert_eq!(event.content, "second");
    // From then on the amount, comment and mode are fixed, and the one
    // recipient has its invoice.
    assert_eq!(
        code(service.zap_review(id, 20, "", ZapMode::Private).await),
        ErrorCode::ZapNotReviewed
    );
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::ZapNotReviewed
    );
    assert_eq!(
        code(service.zap_prepare(id, 1).await),
        ErrorCode::ZapNotReviewed
    );
    assert_eq!(world.provider.callbacks().len(), 1);

    // Changing the relay list ends the tip: it was reviewed against the
    // relays as they were.
    service.set_relays(vec![relay.entry()]).await.unwrap();
    assert_eq!(
        code(service.zap_status(&invoice.zap_id).await),
        ErrorCode::ZapSessionExpired
    );

    // A session ends 15 minutes after it opened.
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    world.clock.advance(ZAP_SESSION_SECS - 1);
    service.zap_resolve(&opened.session_id).await.unwrap();
    world.clock.advance(1);
    assert_eq!(
        code(
            service
                .zap_review(&opened.session_id, 5, "", ZapMode::Private)
                .await
        ),
        ErrorCode::ZapSessionExpired
    );

    // After shutdown nothing opens.
    service.shutdown().await;
    assert_eq!(
        code(service.zap_open(contact(&alice)).await),
        ErrorCode::ZapSessionExpired
    );
}

#[tokio::test]
async fn a_refused_invoice_is_never_shown_and_provider_text_never_reaches_an_error() {
    const REASON: &str = "PROVIDER-SAYS-<b>pay me at evil.example</b>";
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;

    // An invoice for another amount, then one bound to another request.
    for (reply, mode) in [
        (InvoiceReply::WrongAmount, ZapMode::Public),
        (InvoiceReply::WrongHash, ZapMode::Anonymous),
        (InvoiceReply::WrongAmount, ZapMode::Private),
    ] {
        world.provider.set_rule(
            "alice",
            Rule {
                invoice: reply,
                ..Rule::default()
            },
        );
        let opened = service.zap_open(contact(&alice)).await.unwrap();
        let id = &opened.session_id;
        service.zap_resolve(id).await.unwrap();
        service.zap_review(id, 5, "", mode).await.unwrap();
        assert_eq!(
            code(service.zap_prepare(id, 0).await),
            ErrorCode::ZapInvoiceMismatch
        );
    }
    // The provider made three invoices; none was shown, recorded or watched.
    assert_eq!(world.provider.invoices().len(), 3);
    assert!(service.zap_history().unwrap().is_empty());
    assert!(!world.history_file().exists());
    tokio::time::sleep(SETTLE).await;
    assert!(relay.receipt_requests().is_empty());

    // The provider refuses the callback with its own words. The player sees
    // a fixed message, and a fourth try for the recipient is not sent.
    world.provider.set_rule(
        "alice",
        Rule {
            invoice: InvoiceReply::Error(REASON),
            ..Rule::default()
        },
    );
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = &opened.session_id;
    service.zap_resolve(id).await.unwrap();
    service
        .zap_review(id, 5, "", ZapMode::Public)
        .await
        .unwrap();
    let callbacks = world.provider.callbacks().len();
    for _ in 0..MAX_PREPARES_PER_RECIPIENT {
        let error = service.zap_prepare(id, 0).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::ZapProviderError);
        assert!(!error.to_string().contains("PROVIDER-SAYS"), "{error}");
        assert!(!error.to_string().contains("evil"), "{error}");
    }
    assert_eq!(
        world.provider.callbacks().len(),
        callbacks + usize::from(MAX_PREPARES_PER_RECIPIENT)
    );
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::ZapPrepareLimit
    );
    assert_eq!(
        world.provider.callbacks().len(),
        callbacks + usize::from(MAX_PREPARES_PER_RECIPIENT)
    );

    // The same for the pay request, and Continue is bounded too.
    world.provider.set_rule(
        "alice",
        Rule {
            pay: PayReply::Error(REASON),
            ..Rule::default()
        },
    );
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = &opened.session_id;
    let before = world.provider.connections();
    for _ in 0..MAX_RESOLVE_ATTEMPTS {
        let error = service.zap_resolve(id).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::ZapProviderError);
        assert!(!error.to_string().contains("PROVIDER-SAYS"), "{error}");
        // Still unresolved: nothing can be reviewed.
        assert_eq!(
            code(service.zap_review(id, 5, "", ZapMode::Private).await),
            ErrorCode::ZapNotResolved
        );
    }
    assert_eq!(
        world.provider.connections(),
        before + usize::from(MAX_RESOLVE_ATTEMPTS)
    );
    assert_eq!(
        code(service.zap_resolve(id).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        code(service.zap_close(id).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(
        world.provider.connections(),
        before + usize::from(MAX_RESOLVE_ATTEMPTS)
    );

    service.shutdown().await;
}

// ---- 3.2: the tip profile at open ---------------------------------------------------

#[tokio::test]
async fn open_uses_the_newest_checked_profile_and_refuses_without_contacting_anyone() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let (moved, stale, silent, bare, local, shouting) = (
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
        Keys::generate(),
    );
    // Two profiles for one key: the newer address is the one used.
    relay
        .add(profile(
            &moved,
            now - 500,
            json!({ "lud16": "old@pay.example.test" }),
        ))
        .await;
    relay
        .add(profile(
            &moved,
            now - 400,
            json!({ "display_name": "Mo\u{7}ved", "lud16": "new@pay.example.test" }),
        ))
        .await;
    relay
        .add(profile(
            &stale,
            now - 500,
            json!({ "lud16": "stale@pay.example.test" }),
        ))
        .await;
    relay
        .add(profile(&bare, now - 500, json!({ "name": "No address" })))
        .await;
    relay
        .add(profile(
            &local,
            now - 500,
            json!({ "lud16": "admin@localhost" }),
        ))
        .await;
    relay
        .add(profile(
            &shouting,
            now - 500,
            json!({ "lud16": "Alice@pay.example.test" }),
        ))
        .await;
    let follows: Vec<PublicKey> = [&moved, &stale, &silent, &bare, &local, &shouting]
        .iter()
        .map(|keys| keys.public_key())
        .collect();
    // The profile cache already holds a newer profile for `stale` than any
    // relay returns.
    let mut state = StoredSocial::empty(&owner.public_key());
    state.contacts_event = Some(follow_list(&owner, &follows));
    state.profiles.insert(
        stale.public_key().to_hex(),
        CachedProfile {
            created_at: now - 100,
            profile: ProfileView::default(),
        },
    );
    SnapshotStore::new(&world.dir.0).save(&state).unwrap();
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;

    let opened = service.zap_open(contact(&moved)).await.unwrap();
    assert_eq!(opened.recipients[0].address, "new@pay.example.test");
    // The name is cleaned like every profile name: no control characters.
    assert_eq!(opened.recipients[0].name.as_deref(), Some("Moved"));

    for (keys, expected) in [
        (&stale, ErrorCode::ZapProfileStale),
        (&silent, ErrorCode::ZapNoAddress),
        (&bare, ErrorCode::ZapNoAddress),
        (&local, ErrorCode::ZapHostRefused),
        (&shouting, ErrorCode::ZapAddressInvalid),
    ] {
        assert_eq!(code(service.zap_open(contact(keys)).await), expected);
    }
    // A failed open leaves no session behind, not even the earlier one.
    assert_eq!(
        code(service.zap_resolve(&opened.session_id).await),
        ErrorCode::ZapSessionExpired
    );
    // Not one provider connection, lookup or dial in all of this.
    assert_eq!(world.provider.connections(), 0);
    assert!(world.resolver.hosts().is_empty());
    assert!(world.dialer.dials().is_empty());

    service.shutdown().await;
}

// ---- ZT11: a package tip ------------------------------------------------------------

fn package(recipients: &[(&Keys, u64, TipRole)]) -> ZapTarget {
    ZapTarget::Package {
        recipients: recipients
            .iter()
            .map(|(keys, weight, role)| TipRecipient {
                pubkey: keys.public_key(),
                weight: *weight,
                role: *role,
            })
            .collect(),
    }
}

#[tokio::test]
async fn zt11_a_package_tip_is_split_by_the_backend_one_invoice_at_a_time() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let bob = friend(&relay, "Bob", "bob@pay.example.test").await;
    let carol = friend(&relay, "Carol", "carol@other.example.test").await;
    world.provider.set_rule(
        "carol",
        Rule {
            callback_host: "cb.example.test",
            ..Rule::default()
        },
    );
    // Package recipients need not be followed.
    world.seed(&owner, &[], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let target = package(&[
        (&alice, 3, TipRole::Author),
        (&bob, 1, TipRole::Porter),
        (&carol, 1, TipRole::Upstream),
    ]);

    let opened = service.zap_open(target.clone()).await.unwrap();
    assert_eq!(world.provider.connections(), 0);
    let shown: Vec<(Option<TipRole>, u64, &str, &str)> = opened
        .recipients
        .iter()
        .map(|recipient| {
            (
                recipient.role,
                recipient.weight,
                recipient.address.as_str(),
                recipient.provider_domain.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                Some(TipRole::Author),
                3,
                "alice@pay.example.test",
                "pay.example.test"
            ),
            (
                Some(TipRole::Porter),
                1,
                "bob@pay.example.test",
                "pay.example.test"
            ),
            (
                Some(TipRole::Upstream),
                1,
                "carol@other.example.test",
                "other.example.test"
            ),
        ]
    );
    assert_eq!(
        serde_json::to_value(&opened).unwrap()["recipients"][2]["role"],
        json!("upstream")
    );
    let id = &opened.session_id;
    let resolved = service.zap_resolve(id).await.unwrap();
    // One pay request per recipient, each to its own provider host.
    assert_eq!(world.provider.connections(), 3);
    let mut hosts = world.resolver.hosts();
    hosts.sort();
    assert_eq!(
        hosts,
        ["other.example.test", "pay.example.test", "pay.example.test"]
    );
    assert_eq!(
        resolved.modes,
        [ZapMode::Public, ZapMode::Anonymous, ZapMode::Private]
    );
    // A callback host that differs is reported, to be shown before Confirm.
    assert_eq!(resolved.recipients[2].callback_domain, "cb.example.test");

    // The backend computes every share: floor by weight, the leftover sat
    // to the largest remainder.
    let review = service
        .zap_review(id, 101, "", ZapMode::Public)
        .await
        .unwrap();
    let shares: Vec<(usize, u64)> = review
        .shares
        .iter()
        .map(|share| (share.recipient_index, share.amount_sat))
        .collect();
    assert_eq!(shares, [(0, 61), (1, 20), (2, 20)]);
    // No invoice is fetched before the whole split is valid, or out of order.
    assert!(world.provider.callbacks().is_empty());
    assert_eq!(
        code(service.zap_prepare(id, 1).await),
        ErrorCode::ZapNotReviewed
    );
    assert!(world.provider.callbacks().is_empty());

    // One invoice per recipient, in index order. The 15-minute limit
    // restarts at each invoice shown.
    world.clock.advance(600);
    let first = service.zap_prepare(id, 0).await.unwrap();
    world.clock.advance(600);
    // Control: without the restart this is 20 minutes after the open.
    let second = service.zap_prepare(id, 1).await.unwrap();
    assert_eq!((first.amount_sat, second.amount_sat), (61, 20));
    let requests = world.provider.zap_requests();
    let (alice_hex, bob_hex) = (alice.public_key().to_hex(), bob.public_key().to_hex());
    assert_eq!(tags_of(&requests[0])[1], ["amount", "61000"]);
    assert_eq!(tags_of(&requests[0])[3], ["p", alice_hex.as_str()]);
    assert_eq!(tags_of(&requests[1])[1], ["amount", "20000"]);
    assert_eq!(tags_of(&requests[1])[3], ["p", bob_hex.as_str()]);
    // The session ends before the third: the sequence stops there.
    world.clock.advance(ZAP_SESSION_SECS);
    assert_eq!(
        code(service.zap_prepare(id, 2).await),
        ErrorCode::ZapSessionExpired
    );
    assert_eq!(world.provider.callbacks().len(), 2);
    // History holds what was shown: two entries, in order.
    let history = service.zap_history().unwrap();
    let entries: Vec<(ZapTargetKind, String, u64)> = history
        .iter()
        .map(|entry| (entry.target_kind, entry.recipient.clone(), entry.amount_sat))
        .collect();
    assert_eq!(
        entries,
        [
            (ZapTargetKind::Package, alice.public_key().to_hex(), 61),
            (ZapTargetKind::Package, bob.public_key().to_hex(), 20),
        ]
    );

    // The third recipient's callback goes to the host that was reported.
    let opened = service.zap_open(target.clone()).await.unwrap();
    let id = &opened.session_id;
    service.zap_resolve(id).await.unwrap();
    service
        .zap_review(id, 5, "", ZapMode::Private)
        .await
        .unwrap();
    for index in 0..3 {
        service.zap_prepare(id, index).await.unwrap();
    }
    assert_eq!(
        code(service.zap_prepare(id, 3).await),
        ErrorCode::ZapNotReviewed
    );
    let (host, target_path) = world.provider.requests().pop().unwrap();
    assert_eq!(host, "cb.example.test");
    assert_eq!(target_path, "/cb/carol?amount=1000");

    service.shutdown().await;
}

#[tokio::test]
async fn zt11_a_package_tip_is_refused_as_a_whole() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let bob = friend(&relay, "Bob", "bob@pay.example.test").await;
    let carol = friend(&relay, "Carol", "carol@pay.example.test").await;
    let nobody = Keys::generate();
    world.seed(&owner, &[], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let trio = package(&[
        (&alice, 3, TipRole::Author),
        (&bob, 1, TipRole::Porter),
        (&carol, 1, TipRole::Component),
    ]);

    // The list itself: the tip-side rules, before any relay or provider.
    let nine: Vec<Keys> = (0..9).map(|_| Keys::generate()).collect();
    let nine: Vec<(&Keys, u64, TipRole)> =
        nine.iter().map(|keys| (keys, 1, TipRole::Author)).collect();
    for invalid in [
        package(&nine),
        package(&[(&alice, 1, TipRole::Author), (&alice, 2, TipRole::Porter)]),
        package(&[(&alice, 0, TipRole::Author)]),
        package(&[(&alice, 10_001, TipRole::Author)]),
    ] {
        assert_eq!(
            code(service.zap_open(invalid).await),
            ErrorCode::ZapRecipientsInvalid
        );
    }
    assert_eq!(
        code(service.zap_open(package(&[])).await),
        ErrorCode::ZapNoRecipients
    );

    // A recipient without a usable address refuses the whole tip at open,
    // and the message starts with its zero-based index.
    let error = service
        .zap_open(package(&[
            (&alice, 1, TipRole::Author),
            (&bob, 1, TipRole::Porter),
            (&nobody, 1, TipRole::Upstream),
        ]))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ZapRecipientUnavailable);
    let digits: String = error
        .message
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    assert_eq!(digits, "2", "{error}");
    assert_eq!(world.provider.connections(), 0);

    // A recipient whose pay request fails refuses the whole tip at resolve.
    world.provider.set_rule(
        "bob",
        Rule {
            pay: PayReply::Error("PROVIDER-SAYS-no"),
            ..Rule::default()
        },
    );
    let opened = service.zap_open(trio.clone()).await.unwrap();
    let error = service.zap_resolve(&opened.session_id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ZapRecipientUnavailable);
    assert!(error.message.starts_with("Recipient 1 "), "{error}");
    assert!(!error.to_string().contains("PROVIDER-SAYS"), "{error}");
    assert_eq!(
        code(
            service
                .zap_review(&opened.session_id, 100, "", ZapMode::Private)
                .await
        ),
        ErrorCode::ZapNotResolved
    );

    // A share outside one recipient's range, or below 1 sat, refuses the
    // split; no callback is requested.
    world.provider.set_rule(
        "bob",
        Rule {
            min_sendable: 50_000,
            ..Rule::default()
        },
    );
    let opened = service.zap_open(trio.clone()).await.unwrap();
    let id = &opened.session_id;
    service.zap_resolve(id).await.unwrap();
    assert_eq!(
        code(service.zap_review(id, 100, "", ZapMode::Public).await),
        ErrorCode::ZapSplitInvalid
    );
    assert_eq!(
        code(service.zap_review(id, 2, "", ZapMode::Public).await),
        ErrorCode::ZapSplitInvalid
    );
    assert_eq!(
        code(service.zap_prepare(id, 0).await),
        ErrorCode::ZapNotReviewed
    );
    assert!(world.provider.callbacks().is_empty());
    // Control: a total whose every share fits is accepted.
    let review = service
        .zap_review(id, 250, "", ZapMode::Public)
        .await
        .unwrap();
    assert_eq!(
        review
            .shares
            .iter()
            .map(|share| share.amount_sat)
            .collect::<Vec<u64>>(),
        [150, 50, 50]
    );

    // A zap mode is offered only when every recipient's provider zaps.
    world.provider.set_rule(
        "bob",
        Rule {
            allows_nostr: false,
            ..Rule::default()
        },
    );
    let opened = service.zap_open(trio).await.unwrap();
    let id = &opened.session_id;
    let resolved = service.zap_resolve(id).await.unwrap();
    assert_eq!(resolved.modes, [ZapMode::Private]);
    assert_eq!(
        resolved
            .recipients
            .iter()
            .map(|range| range.can_zap)
            .collect::<Vec<bool>>(),
        [true, false, true]
    );
    assert_eq!(
        code(service.zap_review(id, 100, "", ZapMode::Public).await),
        ErrorCode::ZapModeUnavailable
    );
    assert!(world.provider.callbacks().is_empty());

    service.shutdown().await;
}

// ---- Locks: nothing waits on a provider ----------------------------------------------

#[tokio::test]
async fn provider_requests_hold_no_service_lock_and_a_close_does_not_wait() {
    const HOLD: Duration = Duration::from_millis(2_000);
    const PROMPT: Duration = Duration::from_millis(1_000);
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    world.provider.set_rule(
        "alice",
        Rule {
            hold_pay: HOLD,
            hold_invoice: HOLD,
            ..Rule::default()
        },
    );

    // While the provider sits on a request, the saved state is still free:
    // `snapshot` takes the state lock and returns at once.
    let probe = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = Instant::now();
        let _ = service.snapshot().await;
        started.elapsed()
    };
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = opened.session_id.clone();
    let started = Instant::now();
    let (resolved, waited) = tokio::join!(service.zap_resolve(&id), probe);
    resolved.unwrap();
    assert!(started.elapsed() >= HOLD, "the provider did not hold");
    assert!(
        waited < PROMPT,
        "snapshot waited {waited:?} for a pay request"
    );

    service
        .zap_review(&id, 5, "", ZapMode::Public)
        .await
        .unwrap();
    let probe = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = Instant::now();
        let _ = service.snapshot().await;
        let snapshot = started.elapsed();
        // Closing does not wait for the step either.
        let started = Instant::now();
        service.zap_close(&id).await.unwrap();
        (snapshot, started.elapsed())
    };
    let (prepared, (snapshot, close)) = tokio::join!(service.zap_prepare(&id, 0), probe);
    assert!(
        snapshot < PROMPT,
        "snapshot waited {snapshot:?} for a callback"
    );
    assert!(close < PROMPT, "close waited {close:?} for a callback");
    // The step finds its session gone: the invoice the provider made is not
    // shown, not recorded and not watched.
    assert_eq!(code(prepared), ErrorCode::ZapSessionExpired);
    assert_eq!(world.provider.invoices().len(), 1);
    assert!(service.zap_history().unwrap().is_empty());
    tokio::time::sleep(SETTLE).await;
    assert!(relay.receipt_requests().is_empty());

    service.shutdown().await;
}

#[tokio::test]
async fn a_signer_wait_holds_no_service_lock_and_sends_nothing() {
    const PROMPT: Duration = Duration::from_millis(1_000);
    let world = World::new().await;
    let relay = TestRelay::open().await;
    // A signer-app identity whose signer never answers: nothing listens for
    // its key, so the request waits out the signer timeout.
    let user = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&user, &[alice.public_key()], None);
    let identity = LoadedIdentity::Remote(RemoteIdentity {
        user: user.public_key(),
        signer: Keys::generate().public_key(),
        relays: vec![relay.url.clone()],
        client_keys: Keys::generate(),
        connect_secret: None,
    });
    let service = world
        .service(world.config(vec![relay.entry()]), identity)
        .await;
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = opened.session_id.clone();
    service.zap_resolve(&id).await.unwrap();
    service
        .zap_review(&id, 5, "", ZapMode::Public)
        .await
        .unwrap();

    let probe = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let started = Instant::now();
        let _ = service.snapshot().await;
        started.elapsed()
    };
    let started = Instant::now();
    let (prepared, waited) = tokio::join!(service.zap_prepare(&id, 0), probe);
    assert_eq!(code(prepared), ErrorCode::RemoteSignerUnreachable);
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "the signer did not make the step wait"
    );
    assert!(waited < PROMPT, "snapshot waited {waited:?} for the signer");
    // Unsigned, so nothing went to the provider and nothing is shown.
    assert!(world.provider.callbacks().is_empty());
    assert!(service.zap_history().unwrap().is_empty());

    service.shutdown().await;
}

// ---- Overlapping opens: the older one loses ----------------------------------------------

#[tokio::test]
async fn of_two_overlapping_opens_the_later_one_stays_live() {
    const SLOW: Duration = Duration::from_millis(1_500);
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    let bob = friend(&relay, "Bob", "bob@pay.example.test").await;
    world.seed(&owner, &[alice.public_key(), bob.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;

    // The player starts a tip for Alice, cancels while her profile is still
    // being read, and starts one for Bob. The window cannot close Alice's
    // session yet: it has no id for it. Her relay read ends after Bob's.
    relay.slow_requests_for(&alice.public_key(), SLOW);
    let started = Instant::now();
    let older = async {
        let opened = service.zap_open(contact(&alice)).await;
        (opened, started.elapsed())
    };
    let newer = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let opened = service.zap_open(contact(&bob)).await;
        (opened, started.elapsed())
    };
    let ((older, older_done), (newer, newer_done)) = tokio::join!(older, newer);
    // The opens did overlap, and the older one ended last.
    assert!(older_done >= SLOW, "the older open was not held");
    assert!(
        newer_done < older_done,
        "the newer open ended last: {newer_done:?}, {older_done:?}"
    );

    // The older open loses: it gets no session and ends nobody else's.
    assert_eq!(code(older), ErrorCode::ZapSessionExpired);
    let newer = newer.unwrap();
    assert_eq!(newer.recipients[0].address, "bob@pay.example.test");
    // The newer session is the live one, through to its invoice.
    let id = &newer.session_id;
    let resolved = service.zap_resolve(id).await.unwrap();
    assert!(resolved.recipients[0].can_zap);
    assert_eq!(
        world.provider.requests(),
        [(
            "pay.example.test".to_owned(),
            "/.well-known/lnurlp/bob".to_owned()
        )]
    );
    service
        .zap_review(id, 5, "", ZapMode::Private)
        .await
        .unwrap();
    let invoice = service.zap_prepare(id, 0).await.unwrap();
    assert_eq!(
        state_of(&service, &invoice.zap_id).await,
        ZapState::NoReceiptExpected
    );

    // Control: an open that starts after another has ended still replaces it.
    let again = service.zap_open(contact(&alice)).await.unwrap();
    assert_eq!(again.recipients[0].address, "alice@pay.example.test");
    assert_eq!(
        code(service.zap_resolve(id).await),
        ErrorCode::ZapSessionExpired
    );
    service.zap_resolve(&again.session_id).await.unwrap();

    service.shutdown().await;
}

// ---- A history write that fails, and the last write of a shutdown -------------------------

#[tokio::test]
async fn an_invoice_that_cannot_be_recorded_is_refused_with_a_fixed_sentence() {
    let world = World::new().await;
    let relay = TestRelay::open().await;
    let owner = Keys::generate();
    let alice = friend(&relay, "Alice", "alice@pay.example.test").await;
    world.seed(&owner, &[alice.public_key()], None);
    let service = world
        .service(
            world.config(vec![relay.entry()]),
            LoadedIdentity::Local(owner.clone()),
        )
        .await;
    let opened = service.zap_open(contact(&alice)).await.unwrap();
    let id = &opened.session_id;
    service.zap_resolve(id).await.unwrap();
    service
        .zap_review(id, 5, "", ZapMode::Public)
        .await
        .unwrap();

    // The history store writes a sibling temporary file first. A folder with
    // that name makes the write fail, on every platform.
    let blocker = world
        .dir
        .0
        .join(format!(".{ZAP_HISTORY_FILE}.{}.tmp", std::process::id()));
    fs::create_dir(&blocker).unwrap();
    let refused = service.zap_prepare(id, 0).await.unwrap_err();
    // The whole text is fixed: a code of the tip set and one sentence, with
    // no path and none of the operating system's own words.
    assert_eq!(
        refused.to_string(),
        "ZAP_HISTORY_FAILED: Your tip history could not be saved, so no invoice is shown. Try again."
    );
    // The provider made an invoice; it is not shown, recorded or watched.
    assert_eq!(world.provider.invoices().len(), 1);
    assert!(!world.history_file().exists());
    tokio::time::sleep(SETTLE).await;
    assert!(relay.receipt_requests().is_empty());

    // The session is still open: once the folder can be written again, the
    // same recipient gets an invoice and its one history entry.
    fs::remove_dir(&blocker).unwrap();
    let invoice = service.zap_prepare(id, 0).await.unwrap();
    assert_eq!(world.provider.invoices().len(), 2);
    assert_eq!(service.zap_history().unwrap().len(), 1);
    assert_eq!(state_of(&service, &invoice.zap_id).await, ZapState::Waiting);
    assert!(
        fs::read_to_string(world.history_file())
            .unwrap()
            .contains("\"waiting\"")
    );

    // Shutdown ends the watch and writes its last state itself, before it
    // returns: the identity's files may be removed right after.
    service.shutdown().await;
    let stored = fs::read_to_string(world.history_file()).unwrap();
    assert!(!stored.contains("\"waiting\""), "{stored}");
    assert!(stored.contains("\"watch-ended\""), "{stored}");
}

// ---- ZA10 (a) for this crate, and the wording rule ------------------------------------

fn source(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
}

/// The file without its whole-line comments.
fn code_lines(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<&str>>()
        .join("\n")
}

#[test]
fn za10a_the_service_takes_a_test_client_only_as_an_argument() {
    let service = code_lines(&source("service.rs"));
    let flow = code_lines(&source("zap.rs"));
    let types = source("types.rs");
    // One definition and one caller, which passes the build's own client:
    // the production one, or the regtest lab's in a `zap-lab` build (3.15).
    assert_eq!(service.matches("start_with_zap_client").count(), 2);
    assert_eq!(
        service
            .matches("pub async fn start_with_zap_client(")
            .count(),
        1
    );
    assert!(service.contains(
        "Self::start_with_zap_client(config, identity, auth, ZapClient::for_build()).await"
    ));
    assert_eq!(flow.matches("start_with_zap_client").count(), 0);
    // The flow never builds a client of its own.
    assert_eq!(flow.matches("ZapClient::").count(), 0);
    // Neither file can make one from parts: the building block's test
    // constructor is not named in code here.
    for text in [&service, &flow] {
        assert!(!text.contains("with_test_"));
    }
    // No configuration, environment variable or build profile reaches the
    // flow, and the configuration type has no zap field.
    for needle in [
        "std::env",
        "env::var",
        "env!(",
        "debug_assertions",
        "cfg!(",
        "allow_loopback",
        "NOSBLOX_",
        "SocialConfig",
    ] {
        assert!(!flow.contains(needle), "zap.rs holds {needle}");
    }
    assert!(!types.to_ascii_lowercase().contains("zap"));
    // Control: the scan reads the files and finds what is there.
    assert!(service.contains("allow_loopback_ws"));
    assert!(flow.contains("pub async fn zap_open("));
}

/// The desktop calls these from async commands on a shared service, on any
/// thread. Type-checked only: nothing here runs.
#[test]
fn every_zap_step_is_a_send_future() {
    fn assert_send<T: Send>(_: &T) {}
    fn check(service: &SocialService, target: ZapTarget) {
        assert_send(&service.zap_open(target));
        assert_send(&service.zap_resolve("session"));
        assert_send(&service.zap_review("session", 1, "", ZapMode::Public));
        assert_send(&service.zap_prepare("session", 0));
        assert_send(&service.zap_status("zap"));
        assert_send(&service.zap_wallet_invoice("zap"));
        assert_send(&service.zap_close("session"));
    }
    let _ = check;
}

#[test]
fn the_flow_words_no_result_as_a_verdict_or_a_payment() {
    let flow = code_lines(&source("zap.rs")).to_ascii_lowercase();
    let words: Vec<&str> = flow
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .collect();
    for banned in [
        "safe",
        "clean",
        "verified",
        "trusted",
        "malware-free",
        "virus-free",
        "paid",
        "sent",
    ] {
        assert!(!words.contains(&banned), "zap.rs says {banned}");
    }
    // Control: the scan sees the words that are there.
    assert!(words.contains(&"invoice"));
}
