//! Tests of the zap tip commands (verification-and-tips.md 3.9, 3.12, 3.13; ZA8,
//! ZA10 (a) and (b), and the backend of ZT11).
//!
//! Synthetic bytes, loopback sockets and temporary folders only. No test contacts a
//! Lightning provider, and no test opens a wallet: the passing handoff goes through
//! an injected opener, and only refusals reach the real sink. A hub on the
//! production LNURL client never gets past `zap_open` here (a resolve would use the
//! system resolver).
//!
//! This crate cannot sign an invoice (it has no `lightning-invoice` dependency), so
//! the one flow that needs a checked invoice is a private tip answered with a
//! published BOLT 11 example, under a clock pinned to that example's date. Zap
//! modes are covered in `crates/nosblox-social/tests/zap_flow.rs`.
use super::*;
use crate::signal::{Lookup, PackageLookup};
use nosblox_social::signal::{new_id, InstalledPackage};
use nosblox_social::zap_http::{DialError, ZapClient, ZapClock, ZapDialer, ZapResolver, ZapStream};
use nosblox_social::zap_invoice::ZapNetwork;
use nosblox_social::{LoadedIdentity, RelayEntry, SocialConfig};
use nostr_sdk::{
    local_relay::LocalRelay,
    prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Timestamp, ToBech32},
};
use std::{
    fs,
    future::Future,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
use tauri::ipc::IpcResponse;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// "Please send $3 for a cup of coffee to the same peer, within one minute": a
/// published BOLT 11 example (mainnet, 250,000 sats, a payment secret, expiry 60 s).
/// It is not an invoice of any provider and nothing can be paid to it from here.
const VECTOR: &str = "lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh";
const VECTOR_SATS: f64 = 250_000.0;
/// The example's timestamp and its expiry (timestamp plus 60 s).
const VECTOR_TIME: u64 = 1_496_314_658;
const VECTOR_EXPIRES: u64 = VECTOR_TIME + 60;
const VECTOR_PAYMENT_HASH: &str =
    "0001020304050607080900010203040506070809000102030405060708090102";
/// The pinned clock: the example is payable for 90 more seconds.
const NOW: u64 = VECTOR_TIME - 30;
/// BIP-340 test vector secret keys (index 0 and 1): published, synthetic, and the
/// keys of nobody. They make the recipients' public keys the same on every run.
const FRIEND_SECRET: &str = "0000000000000000000000000000000000000000000000000000000000000003";
const FRIEND_PUBKEY: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
const OTHER_SECRET: &str = "b7e151628aed2a6abf7158809cf4f3c762e7160f38b4da56a784d9045190cfef";
const OTHER_PUBKEY: &str = "dff1d77f2a671c5f36183726db2341be58feae1da2deced843240f7b502ba659";
/// A resolver answer only. Nothing connects to it: the test dialer goes to loopback.
const PUBLIC_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const EXPIRED: &str = "ZAP_SESSION_EXPIRED: This tip is no longer open. Start it again.";

macro_rules! json {
    ($text:expr) => {{
        let InvokeBody::Json(value) = InvokeBody::Json(
            InvokeResponseBody::Json($text.to_string())
                .deserialize()
                .expect("JSON text"),
        ) else {
            unreachable!("InvokeBody::Json was just built")
        };
        value
    }};
}

fn body(response: impl IpcResponse) -> String {
    match response.body().unwrap() {
        InvokeResponseBody::Json(text) => text,
        InvokeResponseBody::Raw(_) => panic!("JSON body expected"),
    }
}

/// Both texts parse to the same JSON value (member order ignored).
fn same_json(actual: &str, expected: &str) {
    assert_eq!(json!(actual), json!(expected), "{actual}");
}

fn code(error: &str) -> &str {
    error.split(':').next().unwrap_or_default()
}

// ---- Fixtures ------------------------------------------------------------------

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-desktop-zap-{}-{}",
            std::process::id(),
            new_id()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn config(&self, url: &str) -> SocialConfig {
        let mut config = SocialConfig::production(self.0.clone());
        config.default_relays = vec![RelayEntry::public(url, true, true)];
        config.discovery_relays.clear();
        config.allow_loopback_ws = true;
        config.timeout = Duration::from_secs(3);
        config
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove this test's temporary social folder");
    }
}

async fn local_relay() -> (LocalRelay, String) {
    // Reserve a loopback port first so a restricted sandbox fails promptly. Another
    // test can take the port between the probe and the bind; that race (AddrInUse)
    // is retried with a fresh port.
    let mut started = None;
    for _ in 0..16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("LocalRelay fixtures require permission to bind a loopback socket");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let relay = LocalRelay::builder().port(port).build();
        match relay.run().await {
            Ok(_) => {
                started = Some(relay);
                break;
            }
            Err(error) if format!("{error:?}").contains("AddrInUse") => continue,
            Err(error) => panic!("LocalRelay did not start: {error}"),
        }
    }
    let relay = started.expect("no free loopback port for LocalRelay after 16 tries");
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

/// Publishes one kind 0 of `keys` to the relay: a name and one Lightning address
/// member (`lud16` or `lud06`).
async fn publish_profile(url: &str, keys: &Keys, name: &str, member: &str, address: &str) {
    let content = format!(r#"{{"name":"{name}","{member}":"{address}"}}"#);
    let profile = EventBuilder::new(Kind::Metadata, content)
        .custom_created_at(Timestamp::from_secs(nosblox_social::util::unix_now() - 100))
        .finalize(keys)
        .unwrap();
    let publisher = nostr_sdk::client::Client::default();
    publisher.add_relay(url).await.unwrap();
    publisher.connect().await;
    publisher.send_event(&profile).await.unwrap();
    publisher.shutdown().await;
}

struct TestClock(AtomicU64);
impl ZapClock for TestClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct CountingResolver(Mutex<Vec<String>>);
impl ZapResolver for CountingResolver {
    fn resolve<'a>(&'a self, host: &'a str) -> Boxed<'a, std::io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            self.0.lock().unwrap().push(host.to_owned());
            Ok(vec![PUBLIC_V4])
        })
    }
}

/// Plain TCP to the loopback provider, whatever address it is handed.
struct LoopbackDialer(SocketAddr);
impl ZapDialer for LoopbackDialer {
    fn dial<'a>(
        &'a self,
        _address: SocketAddr,
        _host: &'a str,
    ) -> Boxed<'a, Result<ZapStream, DialError>> {
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect(self.0)
                .await
                .map_err(DialError::Io)?;
            Ok(Box::new(stream) as ZapStream)
        })
    }
}

/// What the stand-in provider sends and what it saw.
struct ProviderState {
    /// The provider's `nostrPubkey`. It must never reach the window.
    nostr_pubkey: String,
    connections: AtomicUsize,
    /// The request target of every request.
    requests: Mutex<Vec<String>>,
    /// How long the pay request waits before it is answered.
    hold_pay: Mutex<Duration>,
    stop: AtomicBool,
}
impl ProviderState {
    fn reply(&self, target: &str) -> (Duration, String) {
        let path = target.split('?').next().unwrap_or_default();
        if let Some(user) = path.strip_prefix("/.well-known/lnurlp/") {
            let hold = *self.hold_pay.lock().unwrap();
            return (
                hold,
                format!(
                    r#"{{"tag":"payRequest","callback":"https://pay.example.test/cb/{user}","minSendable":1000,"maxSendable":1000000000,"metadata":"[[\"text/plain\",\"fixture tip\"]]","commentAllowed":100,"allowsNostr":true,"nostrPubkey":"{}"}}"#,
                    self.nostr_pubkey
                ),
            );
        }
        if path.starts_with("/cb/") {
            return (
                Duration::ZERO,
                format!(r#"{{"pr":"{VECTOR}","routes":[]}}"#),
            );
        }
        (Duration::ZERO, "{}".into())
    }
}

fn serve(mut socket: std::net::TcpStream, state: &ProviderState) {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    while !request.windows(4).any(|four| four == b"\r\n\r\n") {
        match socket.read(&mut buffer) {
            Ok(read) if read > 0 && request.len() < 64 * 1024 => {
                request.extend_from_slice(&buffer[..read]);
            }
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let target = request.split(' ').nth(1).unwrap_or_default().to_owned();
    state.requests.lock().unwrap().push(target.clone());
    let (hold, reply) = state.reply(&target);
    std::thread::sleep(hold);
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        reply.len()
    );
    if socket.write_all(head.as_bytes()).is_err() || socket.write_all(reply.as_bytes()).is_err() {
        return;
    }
    let _ = socket.flush();
    // The client drops the connection when it has the body.
    while matches!(socket.read(&mut buffer), Ok(read) if read > 0) {}
}

/// A loopback stand-in for a Lightning provider: plain HTTP, one thread per request.
struct Provider {
    address: SocketAddr,
    state: Arc<ProviderState>,
}
impl Provider {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(ProviderState {
            nostr_pubkey: Keys::generate().public_key().to_hex(),
            connections: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            hold_pay: Mutex::new(Duration::ZERO),
            stop: AtomicBool::new(false),
        });
        let shared = state.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(socket) = socket else { return };
                shared.connections.fetch_add(1, Ordering::SeqCst);
                let state = shared.clone();
                std::thread::spawn(move || serve(socket, &state));
            }
        });
        Self { address, state }
    }
    fn connections(&self) -> usize {
        self.state.connections.load(Ordering::SeqCst)
    }
    fn requests(&self) -> Vec<String> {
        self.state.requests.lock().unwrap().clone()
    }
    /// A client with the test parts: this provider, a fixed public answer for every
    /// name, and the given clock.
    fn client(&self, clock: &Arc<TestClock>) -> (ZapClient, Arc<CountingResolver>) {
        let resolver = Arc::new(CountingResolver::default());
        let client = ZapClient::with_test_parts(
            Arc::new(LoopbackDialer(self.address)),
            resolver.clone(),
            clock.clone(),
            ZapNetwork::Mainnet,
        );
        (client, resolver)
    }
}
impl Drop for Provider {
    fn drop(&mut self) {
        // Wake the accept loop so its thread ends.
        self.state.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.address);
    }
}

/// The package seam of a tip test: what `tip_recipients` answers, and how often it
/// was asked.
#[derive(Default)]
struct Packages {
    recipients: Mutex<Option<Result<Vec<TipRecipient>, String>>>,
    asked: AtomicUsize,
}
impl Packages {
    fn answer(&self, answer: Result<Vec<TipRecipient>, String>) {
        *self.recipients.lock().unwrap() = Some(answer);
    }
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}
impl PackageLookup for Packages {
    fn package<'a>(&'a self, _id: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async { Err("UNSUPPORTED_PACKAGE: fixture only".into()) })
    }
    fn installed<'a>(&'a self, _id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async { Ok(None) })
    }
    fn tip_recipients<'a>(&'a self, _id: &'a str) -> Lookup<'a, Vec<TipRecipient>> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.recipients
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| Err(target_refused()))
        })
    }
}

/// One player (a local key), a relay, a provider and a hub on the test client.
struct World {
    hub: Arc<SocialHub>,
    owner: Keys,
    packages: Arc<Packages>,
    provider: Provider,
    resolver: Arc<CountingResolver>,
    clock: Arc<TestClock>,
    url: String,
    _dir: TestDir,
    _relay: LocalRelay,
}
impl World {
    async fn new() -> Self {
        let (relay, url) = local_relay().await;
        let dir = TestDir::new();
        let provider = Provider::start();
        let clock = Arc::new(TestClock(AtomicU64::new(NOW)));
        let (client, resolver) = provider.client(&clock);
        let owner = Keys::generate();
        let packages = Arc::new(Packages::default());
        let hub = SocialHub::from_loaded_with_zap_client(
            dir.config(&url),
            LoadedIdentity::Local(owner.clone()),
            packages.clone(),
            client,
        );
        Self {
            hub,
            owner,
            packages,
            provider,
            resolver,
            clock,
            url,
            _dir: dir,
            _relay: relay,
        }
    }
    /// A followed friend whose profile names `<user>@pay.example.test`.
    async fn friend(&self, secret: &str, name: &str, user: &str) -> Keys {
        let keys = Keys::parse(secret).unwrap();
        let address = format!("{user}@pay.example.test");
        publish_profile(&self.url, &keys, name, "lud16", &address).await;
        self.hub
            .social_follow(keys.public_key().to_hex(), None)
            .await
            .unwrap();
        keys
    }
    /// The player's secret key in both forms a leak could take.
    fn secrets(&self) -> [String; 2] {
        let secret = self.owner.secret_key();
        [secret.to_secret_hex(), secret.to_bech32().unwrap()]
    }
}

fn contact(pubkey: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("kind".into(), "contact".into()),
        ("pubkey".into(), pubkey.into()),
    ])
}

fn package(id: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("kind".into(), "package".into()),
        ("packageId".into(), id.into()),
    ])
}

/// Every IPC body and error the window could see in one journey, each scanned the
/// moment it arrives for what must never leave the backend.
struct Seen {
    forbidden: Vec<String>,
    count: usize,
}
impl Seen {
    fn new(world: &World) -> Self {
        let mut forbidden = world.secrets().to_vec();
        forbidden.push(world.provider.state.nostr_pubkey.clone());
        // The pay URL, the callback URL and the provider's metadata stay in the flow.
        forbidden.extend(["https://", "/cb/", "lnurlp", "fixture tip", "nsec1"].map(String::from));
        Self {
            forbidden,
            count: 0,
        }
    }
    fn scan(&mut self, what: &str, text: String) -> String {
        for forbidden in &self.forbidden {
            assert!(
                !text.contains(forbidden.as_str()),
                "{what} holds {forbidden}: {text}"
            );
        }
        self.count += 1;
        text
    }
}

// ---- Pure checks -----------------------------------------------------------------

fn manifest(id: &str, recipients: &str) -> String {
    format!(r#"{{"id":"{id}","version":"1.0.0","tipRecipients":{recipients}}}"#)
}

fn entry(pubkey: &str, weight: &str, role: &str) -> String {
    format!(r#"{{"pubkey":"{pubkey}","weight":{weight},"role":"{role}"}}"#)
}

/// ZT11 on the real CLI path: `catalog <id>` of the real CLI through the bridge, read
/// by the function `CliPackages::tip_recipients` runs. The repository's manifests
/// answer what their files say, and a temporary catalog (copies of them with two
/// synthetic recipients) shows the member reaches the backend whole. `catalog`
/// writes nothing.
#[test]
fn zt11_real_cli_catalog_output_reaches_the_backend_with_its_tip_recipients() {
    use crate::bridge::CliBridge;
    use crate::ports::{Bounds, Ports};
    use crate::signal::catalog_tip_recipients;
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let binary = repository.join(if cfg!(windows) {
        "target/debug/nosblox.exe"
    } else {
        "target/debug/nosblox"
    });
    assert!(binary.is_file(), "Build the root CLI offline first");
    let dir = TestDir::new();
    let (data, catalog) = (dir.0.join("data"), dir.0.join("catalog"));
    // `catalog` detects no game, but the real CLI still gets an empty Steam root of
    // its own: no test leaves it to this PC's library.
    let steam = dir.0.join("steam");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&steam).unwrap();
    fs::create_dir_all(catalog.join("manifests")).unwrap();
    let ports = |catalog: &PathBuf| Ports {
        bridge: CliBridge {
            binary: binary.clone(),
            catalog: catalog.clone(),
            steam: Some(steam.clone()),
            data: Some(data.clone()),
            op: None,
        },
        data: data.clone(),
        bounds: Bounds::default(),
    };
    let listed = |recipients: &[TipRecipient]| -> Vec<(String, u64, TipRole)> {
        recipients
            .iter()
            .map(|r| (r.pubkey.to_hex(), r.weight, r.role))
            .collect()
    };
    let file = |id: &str| fs::read_to_string(repository.join(format!("manifests/{id}.json")));

    // The repository's catalog: each package is found by its id, and the CLI's
    // output names exactly the recipients its manifest file does.
    let real = ports(&repository);
    for id in TIP_PACKAGES {
        let through_cli = catalog_tip_recipients(&real, id).unwrap();
        let in_file = tip_recipients(id, &file(id).unwrap()).unwrap();
        assert_eq!(listed(&through_cli), listed(&in_file), "{id}");
    }
    // Any other id is refused before the CLI runs.
    assert_eq!(
        catalog_tip_recipients(&real, "components").unwrap_err(),
        target_refused()
    );

    // A temporary catalog whose two manifests list two synthetic recipients.
    let two = format!(
        "[{},{}]",
        entry(FRIEND_PUBKEY, "3", "author"),
        entry(OTHER_PUBKEY, "1", "porter")
    );
    let write = |id: &str, recipients: &str| {
        let mut value = json!(file(id).unwrap());
        value["tipRecipients"] = json!(recipients);
        fs::write(
            catalog.join(format!("manifests/{id}.json")),
            value.to_string(),
        )
        .unwrap();
    };
    let synthetic = ports(&catalog);
    for id in TIP_PACKAGES {
        write(id, &two);
        assert_eq!(
            listed(&catalog_tip_recipients(&synthetic, id).unwrap()),
            [
                (FRIEND_PUBKEY.to_string(), 3, TipRole::Author),
                (OTHER_PUBKEY.to_string(), 1, TipRole::Porter),
            ],
            "{id}"
        );
        // The CLI prints `catalog` unchecked: a list it should never hold is refused here.
        write(id, &format!("[{}]", entry(FRIEND_PUBKEY, "0", "author")));
        assert_eq!(
            catalog_tip_recipients(&synthetic, id).unwrap_err(),
            recipients_invalid(),
            "{id}"
        );
        // A CLI error (it names the missing file's path) becomes the fixed refusal.
        fs::remove_file(catalog.join(format!("manifests/{id}.json"))).unwrap();
        assert_eq!(
            catalog_tip_recipients(&synthetic, id).unwrap_err(),
            recipients_invalid(),
            "{id}"
        );
    }
    assert_eq!(fs::read_dir(&data).unwrap().count(), 0, "catalog wrote");
    assert_eq!(fs::read_dir(&steam).unwrap().count(), 0, "catalog wrote");
}

#[test]
fn zt11_the_backend_reads_and_checks_tip_recipients_itself() {
    let two = format!(
        "[{},{}]",
        entry(FRIEND_PUBKEY, "3", "author"),
        entry(OTHER_PUBKEY, "10000", "porter")
    );
    // Exactly the two listed recipients, in manifest order, for both packages.
    for id in TIP_PACKAGES {
        let recipients = tip_recipients(id, &manifest(id, &two)).unwrap();
        assert_eq!(recipients.len(), 2);
        assert_eq!(recipients[0].pubkey.to_hex(), FRIEND_PUBKEY);
        assert_eq!(
            (recipients[0].weight, recipients[0].role),
            (3, TipRole::Author)
        );
        assert_eq!(recipients[1].pubkey.to_hex(), OTHER_PUBKEY);
        assert_eq!(
            (recipients[1].weight, recipients[1].role),
            (10_000, TipRole::Porter)
        );
    }
    for (name, role) in [
        ("upstream", TipRole::Upstream),
        ("component", TipRole::Component),
    ] {
        let list = format!("[{}]", entry(FRIEND_PUBKEY, "1", name));
        assert_eq!(
            tip_recipients("skycraft", &manifest("skycraft", &list)).unwrap()[0].role,
            role
        );
    }
    // An absent list and an empty list name no one; the caller answers ZAP_NO_RECIPIENTS.
    assert!(tip_recipients("skycraft", r#"{"id":"skycraft"}"#)
        .unwrap()
        .is_empty());
    assert!(tip_recipients("skycraft", &manifest("skycraft", "[]"))
        .unwrap()
        .is_empty());
    // Control for the count rule: eight distinct keys pass, a ninth does not.
    let keys: Vec<String> = (0..9)
        .map(|_| Keys::generate().public_key().to_hex())
        .collect();
    let list = |count: usize| {
        let entries: Vec<String> = keys[..count]
            .iter()
            .map(|key| entry(key, "1", "author"))
            .collect();
        manifest("bo2rust", &format!("[{}]", entries.join(",")))
    };
    assert_eq!(tip_recipients("bo2rust", &list(8)).unwrap().len(), 8);

    let valid = entry(FRIEND_PUBKEY, "1", "author");
    let refused: Vec<(&str, String)> = vec![
        ("nine entries", list(9)),
        (
            "the same key twice",
            manifest("bo2rust", &format!("[{valid},{valid}]")),
        ),
        (
            "upper-case hex",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(&FRIEND_PUBKEY.to_uppercase(), "1", "author")),
            ),
        ),
        (
            "hex that is no point on the curve",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(&"f".repeat(64), "1", "author")),
            ),
        ),
        (
            "x = 0",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(&"0".repeat(64), "1", "author")),
            ),
        ),
        (
            "an npub",
            manifest(
                "bo2rust",
                &format!(
                    "[{}]",
                    entry(
                        &Keys::generate().public_key().to_bech32().unwrap(),
                        "1",
                        "author"
                    )
                ),
            ),
        ),
        (
            "a short key",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(&FRIEND_PUBKEY[..63], "1", "author")),
            ),
        ),
        (
            "weight 0",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "0", "author")),
            ),
        ),
        (
            "weight 10001",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "10001", "author")),
            ),
        ),
        (
            "weight 1.5",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "1.5", "author")),
            ),
        ),
        (
            "weight -1",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "-1", "author")),
            ),
        ),
        (
            "a text weight",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "\"1\"", "author")),
            ),
        ),
        (
            "an unknown role",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "1", "sponsor")),
            ),
        ),
        (
            "an upper-case role",
            manifest(
                "bo2rust",
                &format!("[{}]", entry(FRIEND_PUBKEY, "1", "Author")),
            ),
        ),
        (
            "an extra member",
            manifest(
                "bo2rust",
                &format!(
                    r#"[{{"pubkey":"{FRIEND_PUBKEY}","weight":1,"role":"author","lud16":"a@b.test"}}]"#
                ),
            ),
        ),
        (
            "a missing member",
            manifest(
                "bo2rust",
                &format!(r#"[{{"pubkey":"{FRIEND_PUBKEY}","weight":1}}]"#),
            ),
        ),
        (
            "an entry that is no object",
            manifest("bo2rust", &format!(r#"["{FRIEND_PUBKEY}"]"#)),
        ),
        ("a list that is no array", manifest("bo2rust", "{}")),
        ("a null list", manifest("bo2rust", "null")),
        (
            "another package's id",
            manifest("skycraft", &format!("[{valid}]")),
        ),
        ("no id", format!(r#"{{"tipRecipients":[{valid}]}}"#)),
        ("an array", format!("[{valid}]")),
        ("no JSON", "C:\\Users\\player\\secret: not found".into()),
        ("nothing", String::new()),
    ];
    for (what, text) in refused {
        let error = tip_recipients("bo2rust", &text).unwrap_err();
        assert_eq!(error, recipients_invalid(), "{what}");
    }
}

#[test]
fn the_window_names_a_followed_key_or_a_known_package_and_nothing_else() {
    assert_eq!(
        wanted(&contact(FRIEND_PUBKEY)),
        Ok(Wanted::Contact(FRIEND_PUBKEY))
    );
    assert_eq!(
        wanted(&package("skycraft")),
        Ok(Wanted::Package("skycraft"))
    );
    assert_eq!(wanted(&package("bo2rust")), Ok(Wanted::Package("bo2rust")));
    let with = |extra: (&str, &str), mut target: BTreeMap<String, String>| {
        target.insert(extra.0.into(), extra.1.into());
        target
    };
    let npub = Keys::generate().public_key().to_bech32().unwrap();
    let refused: Vec<BTreeMap<String, String>> = vec![
        BTreeMap::new(),
        contact(&FRIEND_PUBKEY.to_uppercase()),
        contact(&FRIEND_PUBKEY[..63]),
        contact(&npub),
        contact(""),
        package("other"),
        package("SkyCraft"),
        package(""),
        package("../skycraft"),
        package("--json"),
        // A URL, an address or an invoice is never a target.
        with(
            ("url", "https://pay.example.test/x"),
            contact(FRIEND_PUBKEY),
        ),
        with(("address", "a@pay.example.test"), contact(FRIEND_PUBKEY)),
        with(("pubkey", FRIEND_PUBKEY), package("skycraft")),
        BTreeMap::from([("kind".into(), "contact".into())]),
        BTreeMap::from([("pubkey".into(), FRIEND_PUBKEY.into())]),
        BTreeMap::from([
            ("kind".into(), "contact".into()),
            ("packageId".into(), "skycraft".into()),
        ]),
        BTreeMap::from([
            ("kind".into(), "package".into()),
            ("pubkey".into(), FRIEND_PUBKEY.into()),
        ]),
        BTreeMap::from([
            ("kind".into(), "url".into()),
            ("pubkey".into(), FRIEND_PUBKEY.into()),
        ]),
    ];
    for target in refused {
        assert_eq!(wanted(&target), Err(target_refused()), "{target:?}");
    }
}

#[test]
fn window_numbers_and_ids_are_narrowed_before_the_flow_sees_them() {
    for (sent, read) in [
        (1.0, 1),
        (250_000.0, 250_000),
        (1_000_000.0, 1_000_000),
        // Anything else is 0, which the flow refuses with ZAP_AMOUNT_RANGE.
        (0.0, 0),
        (-5.0, 0),
        (1.5, 0),
        (1_000_001.0, 0),
        (f64::NAN, 0),
        (f64::INFINITY, 0),
        (1e300, 0),
    ] {
        assert_eq!(whole_sats(sent), read, "{sent}");
    }
    for (sent, read) in [
        (0.0, 0),
        (7.0, 7),
        (8.0, usize::MAX),
        (-1.0, usize::MAX),
        (0.5, usize::MAX),
        (f64::NAN, usize::MAX),
        (1e300, usize::MAX),
    ] {
        assert_eq!(recipient_index(sent), read, "{sent}");
    }
    assert_eq!(mode("public"), Some(ZapMode::Public));
    assert_eq!(mode("anonymous"), Some(ZapMode::Anonymous));
    assert_eq!(mode("private"), Some(ZapMode::Private));
    for name in ["", "Public", "nwc", "private "] {
        assert_eq!(mode(name), None, "{name:?}");
    }
    let id = new_id();
    assert_eq!(live_id(&id), Ok(id.as_str()));
    for id in [
        String::new(),
        "0".repeat(31),
        "0".repeat(33),
        "A".repeat(32),
        format!("{}/", "0".repeat(31)),
        VECTOR.into(),
    ] {
        assert_eq!(live_id(&id), Err(EXPIRED.into()), "{id:?}");
    }
}

#[test]
fn every_desktop_refusal_is_a_fixed_sentence_with_its_code() {
    for (text, code) in [
        (target_refused(), "ZAP_TARGET_REFUSED: "),
        (recipients_invalid(), "ZAP_RECIPIENTS_INVALID: "),
        (no_recipients(), "ZAP_NO_RECIPIENTS: "),
        (session_expired(), "ZAP_SESSION_EXPIRED: "),
        (mode_unavailable(), "ZAP_MODE_UNAVAILABLE: "),
        (identity_missing(), "IDENTITY_MISSING: "),
        (admit::wallet_open_failed(), "ZAP_OPEN_FAILED: "),
    ] {
        assert!(text.starts_with(code), "{text}");
        let lower = text.to_lowercase();
        // Rule 1.5, and nosblox never learns whether the player paid.
        for word in [
            "safe", "clean", "verified", "trusted", "malware", "virus", "paid", "sent",
        ] {
            assert!(
                !lower
                    .split(|c: char| !c.is_ascii_alphabetic())
                    .any(|found| found == word),
                "{text}"
            );
        }
    }
    assert_eq!(session_expired(), EXPIRED);
    assert_eq!(
        admit::wallet_open_failed(),
        fixed(
            ErrorCode::ZapOpenFailed,
            "No wallet app opened. Scan the QR code or copy the invoice."
        )
    );
    // A lookup's own words never pass: a CLI error can hold paths.
    for error in [
        "CLI_BINARY: C:\\Users\\player\\nosblox.exe was not found (CLI exit 2)",
        "INTERNAL: Desktop signaling data could not be encoded or read.",
        "",
    ] {
        assert_eq!(lookup_error(error.into()), recipients_invalid());
    }
    for error in [target_refused(), recipients_invalid(), no_recipients()] {
        assert_eq!(lookup_error(error.clone()), error);
    }
}

#[test]
fn zap_commands_are_registered() {
    let main = include_str!("main.rs");
    for command in [
        "zap::zap_open,",
        "zap::zap_resolve,",
        "zap::zap_review,",
        "zap::zap_prepare,",
        "zap::zap_open_wallet,",
        "zap::zap_status,",
        "zap::zap_close,",
        "zap::zap_history",
        "zap::zap_network",
    ] {
        assert!(main.contains(command), "{command}");
    }
    // The wallet command takes a zap id and nothing else, and uses the real sink.
    let source = include_str!("zap.rs");
    let command = source
        .split("pub(crate) async fn zap_open_wallet(")
        .nth(1)
        .unwrap();
    let (parameters, rest) = command.split_once(") -> Result<(), String> {").unwrap();
    let parameters: Vec<&str> = parameters.split_whitespace().collect();
    assert_eq!(
        parameters.join(" "),
        "hub: tauri::State<'_, Arc<SocialHub>>, zap_id: String,"
    );
    let body = rest.split_once('}').unwrap().0;
    assert_eq!(
        body.trim(),
        "hub.zap_open_wallet_with(zap_id, admit::open_wallet).await"
    );
}

// ---- ZA10 (a): the test seam ---------------------------------------------------------

/// `source` without its comments and without every item behind `#[cfg(test)]`: a
/// field or statement up to its `,` or `;`, or an item through its closing brace.
fn shipped(source: &str) -> String {
    let lines: Vec<&str> = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect();
    let mut kept = String::new();
    let mut index = 0;
    while index < lines.len() {
        if lines[index].trim() != "#[cfg(test)]" {
            kept.push_str(lines[index]);
            kept.push('\n');
            index += 1;
            continue;
        }
        index += 1;
        let mut depth = 0i32;
        while index < lines.len() {
            let line = lines[index];
            index += 1;
            // Brackets of every kind: a signature's parameters end in commas too.
            let count = |open: bool| {
                let set = if open { "{([" } else { "})]" };
                line.chars().filter(|c| set.contains(*c)).count() as i32
            };
            depth += count(true) - count(false);
            let end = line.trim_end();
            if depth <= 0 && (end.ends_with('}') || end.ends_with(',') || end.ends_with(';')) {
                break;
            }
        }
    }
    kept
}

#[test]
fn za10a_only_test_code_can_give_a_hub_another_lnurl_client() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut scanned = Vec::new();
    for file in fs::read_dir(&folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let code = shipped(&source);
        for seam in [
            "with_test_parts",
            "start_with_zap_client",
            "from_loaded_with_zap_client",
            "with_test_roots",
            "ZapClient",
            "zap_http",
            "zap_client",
        ] {
            assert!(!code.contains(seam), "{name} reaches {seam} outside tests");
        }
        // The constructor that takes a client is named nowhere but in test code,
        // and `with_test_parts` not even there: tests build the client themselves.
        assert!(!source.contains("with_test_parts"), "{name}");
        scanned.push(name);
    }
    scanned.sort();
    assert_eq!(
        scanned,
        [
            "admit.rs",
            "bridge.rs",
            "diag.rs",
            "ingame.rs",
            "lifecycle.rs",
            "main.rs",
            "playtest.rs",
            "ports.rs",
            "ports_share.rs",
            "presence.rs",
            "signal.rs",
            "social.rs",
            "spawn.rs",
            "terminate.rs",
            "zap.rs"
        ]
    );
    let social = include_str!("social.rs");
    assert_eq!(social.matches("start_with_zap_client").count(), 1);
    assert_eq!(social.matches("fn from_loaded_with_zap_client").count(), 1);
    // Control: the scan sees an ungated use, and stops seeing it once gated.
    let planted = "fn start() {\n    SocialService::start_with_zap_client(a, b, c, d);\n}\n";
    assert!(shipped(planted).contains("start_with_zap_client"));
    let gated = format!("#[cfg(test)]\n{planted}fn other() {{}}\n");
    assert!(!shipped(&gated).contains("start_with_zap_client"));
    assert!(shipped(&gated).contains("fn other()"));
    let field = "struct Ready {\n    #[cfg(test)]\n    zap_client: Option<Client>,\n    config: Config,\n}\n";
    assert!(!shipped(field).contains("zap_client"));
    assert!(shipped(field).contains("config: Config"));
    // The tip commands make no request of their own: no socket, no URL, no client.
    let zap = shipped(include_str!("zap.rs"));
    // `shipped` cuts a line at `//`, so a URL would show as its scheme.
    for network in [
        "TcpStream",
        "std::net",
        "tokio::net",
        "http:",
        "https:",
        "reqwest",
    ] {
        assert!(!zap.contains(network), "zap.rs holds {network}");
    }
}

// ---- The build's network ---------------------------------------------------------------

/// The two bodies `zap_network` can send, pinned on both sides like the six below:
/// `apps/desktop/tests/zap-api.test.ts` feeds the same two to the window's reader.
const NETWORK_BODY_MAINNET: &str = r#"{"network":"mainnet"}"#;
const NETWORK_BODY_REGTEST: &str = r#"{"network":"regtest"}"#;

#[test]
fn zap_network_names_the_network_of_this_build() {
    // A normal build is mainnet. Only the social crate's cargo feature `zap-lab`
    // makes it regtest, and this crate's feature of the same name turns that on.
    let lab = !matches!(ZapClient::build_network(), ZapNetwork::Mainnet);
    assert!(lab || !cfg!(feature = "zap-lab"));
    let (name, expected) = if lab {
        ("regtest", NETWORK_BODY_REGTEST)
    } else {
        ("mainnet", NETWORK_BODY_MAINNET)
    };
    assert_eq!(zap_network(), BTreeMap::from([("network", name)]));
    assert_eq!(body(zap_network()), expected);
    // The word comes from the social crate's own function, which builds no client.
    assert_eq!(nosblox_social::zap::build_network_name(), name);
    assert_eq!(ZapClient::build_network().name(), name);
    let command = include_str!("zap.rs")
        .split("pub(crate) fn zap_network()")
        .nth(1)
        .unwrap();
    let body_text = command.split_once("\n}").unwrap().0;
    assert!(body_text.contains(r#"BTreeMap::from([("network", build_network_name())])"#));
    let window = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/zap-api.test.ts"),
    )
    .unwrap();
    for literal in [NETWORK_BODY_MAINNET, NETWORK_BODY_REGTEST] {
        assert!(window.contains(&format!("'{literal}'")), "{literal}");
    }
    // The command takes no argument and no state.
    let signature = "pub(crate) fn zap_network() -> BTreeMap<&'static str, &'static str> {";
    assert!(include_str!("zap.rs").contains(signature));
}

// ---- Commands ------------------------------------------------------------------------

/// Every command but `zap_open` and `zap_history`, with ids nothing was given for.
async fn assert_no_session(hub: &Arc<SocialHub>, session: &str, zap: &str) {
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    let results = [
        hub.zap_resolve(session.into()).await.map(|_| ()),
        hub.zap_review(session.into(), 100.0, String::new(), "private".into())
            .await
            .map(|_| ()),
        hub.zap_prepare(session.into(), 0.0).await.map(|_| ()),
        // Values the window should never send get the same answer.
        hub.zap_review(session.into(), 1.5, String::new(), "nwc".into())
            .await
            .map(|_| ()),
        hub.zap_prepare(session.into(), -1.0).await.map(|_| ()),
        hub.zap_status(zap.into()).await.map(|_| ()),
        hub.zap_open_wallet_with(zap.into(), move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await,
        hub.zap_close(session.into()).await,
    ];
    for result in results {
        assert_eq!(result, Err(EXPIRED.into()));
    }
    assert_eq!(opened.load(Ordering::SeqCst), 0, "an opener ran");
}

#[tokio::test]
async fn za8_commands_refuse_without_a_session() {
    let world = World::new().await;
    let hub = &world.hub;
    let (session, zap) = (new_id(), new_id());
    // No service runs: nothing starts one, and nothing is contacted.
    assert_no_session(hub, &session, &zap).await;
    assert!(hub.running_service().await.is_none());
    // Text that is no id of the flow never reaches it.
    assert_no_session(hub, "not-an-id", VECTOR).await;
    assert!(hub.running_service().await.is_none());

    // With a running service and no session, and with a session under other ids.
    assert!(hub.zap_history().await.unwrap().is_empty());
    assert!(hub.running_service().await.is_some());
    assert_no_session(hub, &session, &zap).await;
    let friend = world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let opened = hub
        .zap_open(contact(&friend.public_key().to_hex()))
        .await
        .unwrap();
    assert_no_session(hub, &session, &zap).await;
    // A session id is no zap id.
    assert_eq!(
        hub.zap_status(opened.session_id.clone()).await.unwrap_err(),
        EXPIRED
    );
    // The order of the flow: nothing before Continue, nothing before the review.
    let error = hub
        .zap_review(
            opened.session_id.clone(),
            100.0,
            String::new(),
            "private".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "ZAP_NOT_RESOLVED", "{error}");
    // A mode that is none of the three is answered in the flow's order too.
    let error = hub
        .zap_review(
            opened.session_id.clone(),
            100.0,
            String::new(),
            "nwc".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "ZAP_NOT_RESOLVED", "{error}");
    let error = hub
        .zap_prepare(opened.session_id.clone(), 0.0)
        .await
        .unwrap_err();
    assert_eq!(code(&error), "ZAP_NOT_RESOLVED", "{error}");
    assert_eq!(world.provider.connections(), 0);
    assert!(world.resolver.0.lock().unwrap().is_empty());
    hub.zap_close(opened.session_id.clone()).await.unwrap();
    assert_eq!(hub.zap_close(opened.session_id).await.unwrap_err(), EXPIRED);
    hub.shutdown().await;
}

/// The window's own shapes, pinned on both sides. The real bodies of the journey
/// below are compared with these six literals, and `apps/desktop/tests/zap-api.test.ts`
/// feeds the same six, byte for byte, to the window's readers. The two ids stand in
/// for the random ones; the QR matrix is checked by rule on each side.
const PINNED_SESSION: &str = "0123456789abcdef0123456789abcdef";
const PINNED_ZAP: &str = "fedcba9876543210fedcba9876543210";
const FRIEND_NPUB: &str = "npub1lycg5qvjtrp3qjf5f7zl382j9x6nrjz9sdhenvyxq8c3808qxmus6gq266";
const OPEN_BODY: &str = r#"{"sessionId":"0123456789abcdef0123456789abcdef","recipients":[{"pubkey":"f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9","npub":"npub1lycg5qvjtrp3qjf5f7zl382j9x6nrjz9sdhenvyxq8c3808qxmus6gq266","name":"Friend","role":null,"weight":1,"address":"friend@pay.example.test","providerDomain":"pay.example.test"}]}"#;
const RESOLVE_BODY: &str = r#"{"recipients":[{"canZap":true,"minSat":1,"maxSat":1000000,"commentMax":100,"callbackDomain":"pay.example.test"}],"modes":["public","anonymous","private"]}"#;
const REVIEW_BODY: &str = r#"{"shares":[{"recipientIndex":0,"amountSat":250000}]}"#;
const INVOICE_BODY: &str = r#"{"zapId":"fedcba9876543210fedcba9876543210","amountSat":250000,"invoice":"lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh","qr":null,"expiresAt":1496314718,"receiptExpected":false}"#;
const STATUS_BODY: &str = r#"{"state":"no-receipt-expected"}"#;
const HISTORY_BODY: &str = r#"[{"time":1496314628,"targetKind":"contact","recipient":"f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9","amountSat":250000,"mode":"private","providerDomain":"pay.example.test","paymentHash":"0001020304050607080900010203040506070809000102030405060708090102","state":"no-receipt-expected"}]"#;

#[test]
fn the_pinned_result_bodies_are_the_ones_the_window_test_reads() {
    let window = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/zap-api.test.ts"),
    )
    .unwrap();
    for literal in [
        OPEN_BODY,
        RESOLVE_BODY,
        REVIEW_BODY,
        INVOICE_BODY,
        STATUS_BODY,
        HISTORY_BODY,
    ] {
        assert!(window.contains(&format!("'{literal}'")), "{literal}");
    }
    // The literals hold what the fixtures below make.
    assert!(OPEN_BODY.contains(PINNED_SESSION) && OPEN_BODY.contains(FRIEND_NPUB));
    assert!(INVOICE_BODY.contains(PINNED_ZAP) && INVOICE_BODY.contains(VECTOR));
    assert!(INVOICE_BODY.contains(&format!(r#""expiresAt":{VECTOR_EXPIRES},"#)));
    assert!(HISTORY_BODY.contains(&format!(r#""time":{NOW},"#)));
    assert!(HISTORY_BODY.contains(VECTOR_PAYMENT_HASH) && HISTORY_BODY.contains(FRIEND_PUBKEY));
}

#[tokio::test]
async fn za8_a_private_tip_to_a_friend_through_the_backend() {
    let world = World::new().await;
    let hub = &world.hub;
    let friend = world.friend(FRIEND_SECRET, "Friend", "friend").await;
    assert_eq!(friend.public_key().to_hex(), FRIEND_PUBKEY);
    assert_eq!(friend.public_key().to_bech32().unwrap(), FRIEND_NPUB);
    let mut seen = Seen::new(&world);

    // Open: relays only. No provider connection and no DNS lookup.
    let opened = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    let session = opened.session_id.clone();
    assert_eq!(hub.zap_session.lock().unwrap().as_deref(), Some(&*session));
    let text = seen.scan("zap_open", body(opened));
    assert!(lower_hex(&session, 32));
    same_json(&text.replace(&session, PINNED_SESSION), OPEN_BODY);
    assert_eq!(world.provider.connections(), 0);
    assert!(world.resolver.0.lock().unwrap().is_empty());

    // A share, an address or an amount for a recipient is not something the window
    // can send: the commands take ids, one total, a comment and a mode.
    let error = hub
        .zap_review(session.clone(), 100.0, String::new(), "private".into())
        .await
        .unwrap_err();
    assert_eq!(
        code(&seen.scan("early zap_review", error)),
        "ZAP_NOT_RESOLVED"
    );

    // Resolve: the first provider contact.
    let resolved = hub.zap_resolve(session.clone()).await.unwrap();
    same_json(&seen.scan("zap_resolve", body(resolved)), RESOLVE_BODY);
    assert_eq!(world.provider.connections(), 1);
    assert_eq!(
        *world.resolver.0.lock().unwrap(),
        ["pay.example.test".to_string()]
    );

    // Review: the backend checks the window's values in its own order.
    // 101 characters: over this provider's commentAllowed of 100.
    let long = "a".repeat(101);
    for (total, mode, comment, expected) in [
        (0.0, "private", "", "ZAP_AMOUNT_RANGE"),
        (1.5, "private", "", "ZAP_AMOUNT_RANGE"),
        (1_000_001.0, "private", "", "ZAP_AMOUNT_RANGE"),
        (VECTOR_SATS, "nwc", "", "ZAP_MODE_UNAVAILABLE"),
        (
            VECTOR_SATS,
            "private",
            long.as_str(),
            "ZAP_COMMENT_TOO_LONG",
        ),
    ] {
        let error = hub
            .zap_review(session.clone(), total, comment.into(), mode.into())
            .await
            .unwrap_err();
        assert_eq!(code(&seen.scan("refused zap_review", error)), expected);
    }
    let error = hub.zap_prepare(session.clone(), 0.0).await.unwrap_err();
    assert_eq!(
        code(&seen.scan("early zap_prepare", error)),
        "ZAP_NOT_REVIEWED"
    );
    let review = hub
        .zap_review(
            session.clone(),
            VECTOR_SATS,
            "thanks".into(),
            "private".into(),
        )
        .await
        .unwrap();
    same_json(&seen.scan("zap_review", body(review)), REVIEW_BODY);
    assert_eq!(world.provider.connections(), 1);

    // Prepare: out of order first, then the one recipient.
    for index in [1.0, -1.0, 0.5, 8.0] {
        let error = hub.zap_prepare(session.clone(), index).await.unwrap_err();
        assert_eq!(
            code(&seen.scan("refused zap_prepare", error)),
            "ZAP_NOT_REVIEWED"
        );
    }
    assert_eq!(world.provider.connections(), 1);
    let invoice = hub.zap_prepare(session.clone(), 0.0).await.unwrap();
    let zap = invoice.zap_id.clone();
    let text = seen.scan("zap_prepare", body(invoice));
    let mut shown = json!(text);
    // The QR matrix is the upper-cased invoice: square, rows of 0 and 1.
    let size = shown["qr"]["size"].as_u64().unwrap() as usize;
    let rows = shown["qr"]["rows"].as_array().unwrap();
    assert!((21..=177).contains(&size) && (size - 17).is_multiple_of(4));
    assert_eq!(rows.len(), size);
    assert!(rows.iter().all(|row| {
        let row = row.as_str().unwrap();
        row.len() == size && row.bytes().all(|b| b == b'0' || b == b'1')
    }));
    shown["qr"].take();
    same_json(&shown.to_string().replace(&zap, PINNED_ZAP), INVOICE_BODY);
    assert!(lower_hex(&zap, 32));
    // The private callback carries the amount and the comment, and no zap request.
    let requests = world.provider.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0], "/.well-known/lnurlp/friend");
    assert!(requests[1].starts_with("/cb/friend?"), "{requests:?}");
    assert!(requests[1].contains("amount=250000000"), "{requests:?}");
    assert!(!requests[1].contains("nostr="), "{requests:?}");

    // Status: a private tip expects no receipt.
    let status = hub.zap_status(zap.clone()).await.unwrap();
    same_json(&seen.scan("zap_status", body(status)), STATUS_BODY);

    // The wallet handoff: the opener gets `lightning:` plus the checked invoice
    // and nothing else. No wallet is opened: the opener is this closure.
    let handed = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = handed.clone();
    hub.zap_open_wallet_with(zap.clone(), move |uri| {
        sink.lock().unwrap().push(uri.to_owned());
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(*handed.lock().unwrap(), [format!("lightning:{VECTOR}")]);
    // An opener's failure is passed on, and the invoice stays usable.
    let error = hub
        .zap_open_wallet_with(zap.clone(), |_| Err(admit::wallet_open_failed()))
        .await
        .unwrap_err();
    assert_eq!(
        seen.scan("failed zap_open_wallet", error),
        "ZAP_OPEN_FAILED: No wallet app opened. Scan the QR code or copy the invoice."
    );

    // History: one entry for the one invoice shown; no invoice text in it.
    let history = hub.zap_history().await.unwrap();
    let text = seen.scan("zap_history", body(history));
    same_json(&text, HISTORY_BODY);
    let stored = fs::read_to_string(crate::social::zap_history_file(
        &world.hub.social_config().unwrap(),
    ))
    .unwrap();
    assert!(stored.contains(VECTOR_PAYMENT_HASH), "{stored}");
    assert!(!stored.contains("lnbc"), "{stored}");
    for secret in world.secrets() {
        assert!(!stored.contains(&secret));
    }

    // An expired invoice is not handed to a wallet.
    world.clock.0.store(VECTOR_EXPIRES, Ordering::SeqCst);
    let opened_late = Arc::new(AtomicUsize::new(0));
    let count = opened_late.clone();
    let error = hub
        .zap_open_wallet_with(zap.clone(), move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(
        code(&seen.scan("late zap_open_wallet", error)),
        "ZAP_INVOICE_EXPIRED"
    );
    assert_eq!(opened_late.load(Ordering::SeqCst), 0);

    // Close: the session is gone for every command.
    hub.zap_close(session.clone()).await.unwrap();
    assert!(hub.zap_session.lock().unwrap().is_none());
    assert_no_session(hub, &session, &zap).await;

    // The scan covered every body and error above, and it is not vacuous: the
    // secret exists, and the provider's key and callback did reach the backend.
    assert_eq!(seen.count, 19);
    assert_eq!(world.secrets()[0].len(), 64);
    assert!(world.secrets()[1].starts_with("nsec1"));
    let (_, pay_reply) = world.provider.state.reply("/.well-known/lnurlp/friend");
    assert!(pay_reply.contains(&world.provider.state.nostr_pubkey));
    assert!(pay_reply.contains("https://pay.example.test/cb/friend"));
    assert_eq!(world.provider.connections(), 2);
    hub.shutdown().await;
}

#[tokio::test]
async fn zt11_a_package_tip_takes_its_recipients_from_the_backend_only() {
    let world = World::new().await;
    let hub = &world.hub;
    let friend = world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let other = world.friend(OTHER_SECRET, "Other", "other").await;
    hub.stop_service().await;
    let listed = |weights: (u64, u64)| {
        vec![
            TipRecipient {
                pubkey: friend.public_key(),
                weight: weights.0,
                role: TipRole::Author,
            },
            TipRecipient {
                pubkey: other.public_key(),
                weight: weights.1,
                role: TipRole::Porter,
            },
        ]
    };

    // A refused target or list starts no service, so no relay is read and no
    // provider is contacted; an id the catalog does not run asks no lookup at all.
    for id in ["other", "", "SkyCraft", "../bo2rust"] {
        assert_eq!(
            hub.zap_open(package(id)).await.unwrap_err(),
            target_refused()
        );
    }
    assert_eq!(world.packages.asked(), 0);
    for (answer, expected) in [
        (Ok(Vec::new()), no_recipients()),
        (Err(recipients_invalid()), recipients_invalid()),
        (Err(no_recipients()), no_recipients()),
        (Err(target_refused()), target_refused()),
        // A CLI error with a path in it never reaches the window.
        (
            Err("IO: C:\\Users\\player\\AppData\\nosblox.exe was not found (CLI exit 2)".into()),
            recipients_invalid(),
        ),
    ] {
        world.packages.answer(answer);
        for id in TIP_PACKAGES {
            assert_eq!(hub.zap_open(package(id)).await.unwrap_err(), expected);
        }
    }
    assert_eq!(world.packages.asked(), 10);
    assert!(hub.running_service().await.is_none());
    assert_eq!(world.provider.connections(), 0);
    // The flow checks the list again: the same key twice, and a ninth recipient.
    world.packages.answer(Ok(vec![
        listed((1, 1))[0].clone(),
        listed((1, 1))[0].clone(),
    ]));
    assert_eq!(
        code(&hub.zap_open(package("skycraft")).await.unwrap_err()),
        "ZAP_RECIPIENTS_INVALID"
    );
    assert_eq!(world.provider.connections(), 0);

    // Two recipients with equal weights: one total, one invoice each, in order.
    world.packages.answer(Ok(listed((1, 1))));
    let mut seen = Seen::new(&world);
    let opened = hub.zap_open(package("bo2rust")).await.unwrap();
    let session = opened.session_id.clone();
    let text = seen.scan("zap_open", body(opened));
    let value = json!(text);
    let recipients = value["recipients"].as_array().unwrap();
    assert_eq!(recipients.len(), 2);
    assert_eq!(recipients[0]["pubkey"], FRIEND_PUBKEY);
    assert_eq!(recipients[0]["role"], "author");
    assert_eq!(recipients[0]["address"], "friend@pay.example.test");
    assert_eq!(recipients[1]["pubkey"], OTHER_PUBKEY);
    assert_eq!(recipients[1]["role"], "porter");
    assert_eq!(recipients[1]["name"], "Other");
    assert_eq!(world.provider.connections(), 0);
    let resolved = hub.zap_resolve(session.clone()).await.unwrap();
    assert_eq!(resolved.recipients.len(), 2);
    seen.scan("zap_resolve", body(resolved));
    assert_eq!(world.provider.connections(), 2);

    // The backend computes every share. A split outside a range is refused whole.
    let error = hub
        .zap_review(session.clone(), 1.0, String::new(), "private".into())
        .await
        .unwrap_err();
    assert_eq!(
        code(&seen.scan("refused zap_review", error)),
        "ZAP_SPLIT_INVALID"
    );
    let review = hub
        .zap_review(
            session.clone(),
            2.0 * VECTOR_SATS,
            String::new(),
            "private".into(),
        )
        .await
        .unwrap();
    same_json(
        &seen.scan("zap_review", body(review)),
        r#"{"shares":[{"recipientIndex":0,"amountSat":250000},{"recipientIndex":1,"amountSat":250000}]}"#,
    );
    assert_eq!(world.provider.connections(), 2);

    // The second recipient cannot come first; each invoice names its own recipient
    // and nothing of the other one.
    let error = hub.zap_prepare(session.clone(), 1.0).await.unwrap_err();
    assert_eq!(
        code(&seen.scan("refused zap_prepare", error)),
        "ZAP_NOT_REVIEWED"
    );
    let npubs = [
        friend.public_key().to_bech32().unwrap(),
        other.public_key().to_bech32().unwrap(),
    ];
    for (index, user) in [(0, "friend"), (1, "other")] {
        let invoice = hub
            .zap_prepare(session.clone(), index as f64)
            .await
            .unwrap();
        assert_eq!(invoice.amount_sat, 250_000);
        let text = seen.scan("zap_prepare", body(invoice));
        for foreign in [
            FRIEND_PUBKEY,
            OTHER_PUBKEY,
            &npubs[0],
            &npubs[1],
            "friend@",
            "other@",
            "pay.example.test",
        ] {
            assert!(!text.contains(foreign), "invoice {index} holds {foreign}");
        }
        let callbacks: Vec<String> = world
            .provider
            .requests()
            .into_iter()
            .filter(|target| target.starts_with("/cb/"))
            .collect();
        assert_eq!(callbacks.len(), index + 1);
        assert!(callbacks[index].starts_with(&format!("/cb/{user}?")));
    }
    let history = hub.zap_history().await.unwrap();
    assert_eq!(history.len(), 2);
    let text = seen.scan("zap_history", body(history));
    let value = json!(text);
    assert_eq!(value[0]["recipient"], FRIEND_PUBKEY);
    assert_eq!(value[1]["recipient"], OTHER_PUBKEY);
    assert_eq!(value[1]["targetKind"], "package");
    hub.zap_close(session).await.unwrap();
    assert_eq!(seen.count, 8);
    hub.shutdown().await;
}

#[tokio::test]
async fn a_new_open_ends_the_earlier_session_even_when_it_is_refused() {
    let world = World::new().await;
    let hub = &world.hub;
    world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let first = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    let second = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    assert_ne!(first.session_id, second.session_id);
    assert_eq!(
        hub.zap_resolve(first.session_id).await.unwrap_err(),
        EXPIRED
    );
    // Refused here, before the flow: the earlier session still ends.
    assert_eq!(
        hub.zap_open(package("other")).await.unwrap_err(),
        target_refused()
    );
    assert_eq!(
        hub.zap_resolve(second.session_id.clone())
            .await
            .unwrap_err(),
        EXPIRED
    );
    // Refused by the flow (not followed): the same.
    let third = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    let error = hub.zap_open(contact(OTHER_PUBKEY)).await.unwrap_err();
    assert_eq!(code(&error), "ZAP_TARGET_REFUSED", "{error}");
    assert_eq!(
        hub.zap_resolve(third.session_id).await.unwrap_err(),
        EXPIRED
    );
    assert_eq!(world.provider.connections(), 0);
    hub.shutdown().await;
}

#[tokio::test]
async fn network_steps_hold_no_identity_lock_and_end_with_the_service() {
    let world = World::new().await;
    let hub = &world.hub;
    world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let opened = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    *world.provider.state.hold_pay.lock().unwrap() = Duration::from_millis(2500);
    let resolving = {
        let (hub, session) = (hub.clone(), opened.session_id.clone());
        tokio::spawn(async move { hub.zap_resolve(session).await })
    };
    // The provider holds its answer; the request is in flight.
    let started = Instant::now();
    while world.provider.connections() == 0 {
        assert!(started.elapsed() < Duration::from_secs(10), "no request");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Commands that take the identity lock do not wait for the provider.
    let before = Instant::now();
    assert!(hub.identity_mutation.try_lock().is_ok());
    assert!(hub.social_get().await.unwrap().is_some());
    assert!(hub.zap_history().await.unwrap().is_empty());
    assert!(
        before.elapsed() < Duration::from_millis(1500),
        "{:?}",
        before.elapsed()
    );
    assert!(!resolving.is_finished());
    // The service stops (as it does when the identity changes): the step in flight
    // shows nothing, and no later step finds the session.
    hub.stop_service().await;
    assert_eq!(resolving.await.unwrap().unwrap_err(), EXPIRED);
    assert_no_session(hub, &opened.session_id, &new_id()).await;
    hub.shutdown().await;
}

#[tokio::test]
async fn a_session_ends_when_the_identity_changes() {
    let world = World::new().await;
    let hub = &world.hub;
    world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let opened = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    hub.zap_resolve(opened.session_id.clone()).await.unwrap();
    hub.zap_review(
        opened.session_id.clone(),
        VECTOR_SATS,
        String::new(),
        "private".into(),
    )
    .await
    .unwrap();
    let invoice = hub
        .zap_prepare(opened.session_id.clone(), 0.0)
        .await
        .unwrap();
    let connections = world.provider.connections();

    // Another identity on the same hub, by the steps of `change_identity`.
    let other = Keys::generate();
    hub.replace_loaded_identity(LoadedIdentity::Local(other.clone()))
        .await
        .unwrap();
    assert_eq!(
        hub.running_service().await.unwrap().identity().pubkey,
        other.public_key().to_hex()
    );
    // Every step checks the identity: the first identity's session and invoice are
    // gone, and no opener runs for them.
    assert_no_session(hub, &opened.session_id, &invoice.zap_id).await;
    assert_eq!(world.provider.connections(), connections);
    // The new identity does not follow the friend: it cannot tip them.
    let error = hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap_err();
    assert_eq!(code(&error), "ZAP_TARGET_REFUSED", "{error}");
    hub.shutdown().await;
}

// ---- ZA10 (b): no environment hook reaches the LNURL client ------------------------

/// A loopback listener that only counts connections.
struct Listener {
    port: u16,
    connections: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}
impl Listener {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (connections, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (count, stopped) = (connections.clone(), stop.clone());
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                if stopped.load(Ordering::SeqCst) || socket.is_err() {
                    return;
                }
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        Self {
            port,
            connections,
            stop,
        }
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

// In a `zap-lab` build this hub has the lab client; the refusal then comes from the offline host rule.
#[tokio::test]
async fn za10b_a_debug_hub_with_every_hook_set_still_uses_the_production_client() {
    let (_relay, url) = local_relay().await;
    let dir = TestDir::new();
    let listener = Listener::start();
    let loopback_url = format!("https://127.0.0.1:{}/", listener.port);
    let lud06 = nosblox_social::zap_lnurl::lnurl_encode(&loopback_url).unwrap();
    // Two friends whose profiles point at this PC: by name, and by a LUD-06 link.
    let (by_name, by_link) = (Keys::generate(), Keys::generate());
    publish_profile(&url, &by_name, "Name", "lud16", "name@localhost").await;
    publish_profile(&url, &by_link, "Link", "lud06", &lud06).await;

    // The configuration a debug build makes with every variable it reads set. The
    // data folder is laid out as a lab folder (`app-data` beside a synthetic `ca.der`),
    // which a normal build does not look at and a `zap-lab` build requires.
    fs::write(dir.0.join("ca.der"), b"synthetic bytes, not a certificate").unwrap();
    let (data, relays) = (dir.0.join("app-data"), url.clone());
    let mut config = crate::social::config_from(
        move |name| match name {
            "NOSBLOX_DATA_DIR" => Some(data.clone().into()),
            "NOSBLOX_SOCIAL_ALLOW_LOOPBACK" => Some("1".into()),
            "NOSBLOX_SOCIAL_RELAYS" => Some(relays.clone().into()),
            _ => None,
        },
        true,
    )
    .unwrap();
    assert!(config.allow_loopback_ws);
    assert_eq!(config.default_relays[0].url, url);
    config.timeout = Duration::from_secs(3);
    let hub = SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    for friend in [&by_name, &by_link] {
        hub.social_follow(friend.public_key().to_hex(), None)
            .await
            .unwrap();
        // Refused at open, offline: this hub never reaches a resolve.
        let error = hub
            .zap_open(contact(&friend.public_key().to_hex()))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "ZAP_HOST_REFUSED", "{error}");
        assert!(hub.zap_session.lock().unwrap().is_none());
    }
    // Loopback WebSocket relays are a debug hook; a loopback provider is not.
    assert_eq!(listener.connections.load(Ordering::SeqCst), 0);
    hub.shutdown().await;

    // Control: only a client built from test parts, given to the test constructor,
    // reaches a loopback listener.
    let world = World::new().await;
    world.friend(FRIEND_SECRET, "Friend", "friend").await;
    let opened = world.hub.zap_open(contact(FRIEND_PUBKEY)).await.unwrap();
    assert_eq!(world.provider.connections(), 0);
    world.hub.zap_resolve(opened.session_id).await.unwrap();
    assert_eq!(world.provider.connections(), 1);
    world.hub.shutdown().await;
}
