use nosblox_social::snapshot::{
    RELAY_PRIVACY_FILE, RelayPrivacy, RelayPrivacyStore, SNAPSHOT_FILE, SnapshotStore, StoredSocial,
};
use nosblox_social::{
    ErrorCode, LoadedIdentity, ProfileEdit, RelayEntry, SocialConfig, SocialService,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::types::Timestamp;
use nostr_sdk::client::{Client, ReqTarget};
use nostr_sdk::local_relay::{
    LocalRelay, LocalRelayTestOptions, MockRelay, QueryPolicy, QueryPolicyResult, WritePolicy,
    WritePolicyResult,
};
use std::fs;
use std::future::Future;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const TIMEOUT: Duration = Duration::from_secs(1);
// SDK 0.45.4's default retry is 10 seconds, with adaptive delay and jitter.
const RETRY_OBSERVATION: Duration = Duration::from_secs(35);
// A newly started fixture relay must not reuse another test's closed "down" port.
static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-social-service-{}-{}-{}",
            std::process::id(),
            nosblox_social::util::unix_now(),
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

struct Fixture {
    relay: LocalRelay,
    client: Client,
    url: String,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_relay(LocalRelay::new()).await
    }

    async fn with_relay(relay: LocalRelay) -> Self {
        relay.run().await.unwrap();
        let url = relay
            .url()
            .await
            .to_string()
            .trim_end_matches('/')
            .to_string();
        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        client.connect().and_wait(TIMEOUT).await;
        Self { relay, client, url }
    }

    fn config(&self, dir: &TempDir) -> SocialConfig {
        config(dir, vec![entry(&self.url, true, true)])
    }

    async fn service(&self, dir: &TempDir, keys: &Keys) -> SocialService {
        SocialService::start(self.config(dir), LoadedIdentity::Local(keys.clone()))
            .await
            .unwrap()
    }

    async fn publish(&self, event: &Event) {
        self.publish_with_timeout(event, TIMEOUT).await;
    }

    async fn publish_with_timeout(&self, event: &Event, timeout: Duration) {
        let output = self
            .client
            .send_event(event)
            .to([self.url.as_str()])
            .ok_timeout(timeout)
            .await
            .unwrap();
        assert_eq!(output.success.len(), 1);
        assert!(output.failed.is_empty());
    }

    async fn newest(&self, owner: PublicKey, kind: Kind) -> Option<Event> {
        self.newest_with_timeout(owner, kind, TIMEOUT).await
    }

    async fn newest_with_timeout(
        &self,
        owner: PublicKey,
        kind: Kind,
        timeout: Duration,
    ) -> Option<Event> {
        self.client
            .fetch_events(ReqTarget::single(
                self.url.as_str(),
                [Filter::new().author(owner).kind(kind)],
            ))
            .timeout(timeout)
            .await
            .unwrap()
            .into_iter()
            .max_by(|a, b| {
                a.created_at
                    .cmp(&b.created_at)
                    .then_with(|| b.id.cmp(&a.id))
            })
    }

    async fn shutdown(&self) {
        self.client.shutdown().await;
        self.relay.shutdown();
    }
}

fn entry(url: &str, read: bool, write: bool) -> RelayEntry {
    RelayEntry::public(url, read, write)
}

async fn assert_private_pool(service: &SocialService, url: &str) {
    assert_eq!(
        service.pool_urls().await.unwrap(),
        [url.to_string()].into_iter().collect()
    );
}

fn config(dir: &TempDir, relays: Vec<RelayEntry>) -> SocialConfig {
    SocialConfig {
        data_dir: dir.0.clone(),
        default_relays: relays,
        discovery_relays: vec![],
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        signer_timeout: Duration::from_secs(3),
    }
}

fn down_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    drop(listener);
    url
}

// Like signal_private's proxies: no seeding client, so every counted TCP
// connection belongs to the SocialService under test.
struct ConnectionRelay {
    relay: LocalRelay,
    url: String,
    connections: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    client_bytes: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl ConnectionRelay {
    async fn new() -> Self {
        Self::at(None).await
    }

    async fn at(address: Option<SocketAddr>) -> Self {
        let relay = LocalRelay::new();
        relay.run().await.unwrap();
        let target = relay.url().await.to_string();
        let target = target
            .trim_start_matches("ws://")
            .trim_end_matches('/')
            .to_owned();
        let listener =
            tokio::net::TcpListener::bind(address.unwrap_or_else(|| ([127, 0, 0, 1], 0).into()))
                .await
                .unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let client_bytes = Arc::new(AtomicUsize::new(0));
        let observed = connections.clone();
        let observed_active = active.clone();
        let observed_bytes = client_bytes.clone();
        let task = tokio::spawn(async move {
            let mut sessions = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((downstream, _)) = accepted else { break };
                        observed.fetch_add(1, Ordering::SeqCst);
                        observed_active.fetch_add(1, Ordering::SeqCst);
                        let active = ActiveConnection(observed_active.clone());
                        let mut downstream = CountedConnection {
                            socket: downstream,
                            client_bytes: observed_bytes.clone(),
                        };
                        let target = target.clone();
                        sessions.spawn(async move {
                            let _active = active;
                            if let Ok(mut upstream) = tokio::net::TcpStream::connect(target).await {
                                let _ = tokio::io::copy_bidirectional(&mut downstream, &mut upstream).await;
                            }
                        });
                    }
                    _ = sessions.join_next(), if !sessions.is_empty() => {}
                }
            }
        });
        Self {
            relay,
            url,
            connections,
            active,
            client_bytes,
            task,
        }
    }

    fn count(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

struct ActiveConnection(Arc<AtomicUsize>);

impl Drop for ActiveConnection {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

// Count every client byte, including control frames, rather than only Nostr
// REQ/EVENT messages. A stable byte count proves no further frames arrived.
struct CountedConnection {
    socket: tokio::net::TcpStream,
    client_bytes: Arc<AtomicUsize>,
}

impl AsyncRead for CountedConnection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.socket).poll_read(cx, buf);
        self.client_bytes
            .fetch_add(buf.filled().len() - before, Ordering::SeqCst);
        result
    }
}

impl AsyncWrite for CountedConnection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.socket).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

impl Drop for ConnectionRelay {
    fn drop(&mut self) {
        self.task.abort();
        self.relay.shutdown();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn private_switch_closes_established_public_socket_before_return() {
    let _guard = TEST_LOCK.lock().await;
    let public = ConnectionRelay::new().await;
    let private = ConnectionRelay::new().await;
    let dir = TempDir::new();
    let service = SocialService::start(
        config(&dir, vec![entry(&public.url, true, true)]),
        LoadedIdentity::Local(Keys::generate()),
    )
    .await
    .unwrap();
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&public.url)
    );
    // Drain the completed sync's control frames before testing the switch.
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(public.active.load(Ordering::SeqCst), 1);
    let connections = public.count();
    service
        .set_relays(vec![RelayEntry {
            private: true,
            ..entry(&private.url, true, true)
        }])
        .await
        .unwrap();
    let bytes = public.client_bytes.load(Ordering::SeqCst);
    // The peer needs an event-loop turn to observe the local TCP drop. Only
    // poll its own count, for at most 100 ms; never wait for SDK disconnect.
    let deadline = Instant::now() + Duration::from_millis(100);
    while public.active.load(Ordering::SeqCst) != 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(public.active.load(Ordering::SeqCst), 0);
    assert_eq!(public.client_bytes.load(Ordering::SeqCst), bytes);
    assert_eq!(public.count(), connections);
    assert_private_pool(&service, &private.url).await;
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    service
        .update_profile(ProfileEdit {
            name: Some("Private".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(public.active.load(Ordering::SeqCst), 0);
    assert_eq!(public.client_bytes.load(Ordering::SeqCst), bytes);
    assert_eq!(public.count(), connections);
    service.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn immediate_private_switch_blocks_removed_public_workers_past_retries() {
    let _guard = TEST_LOCK.lock().await;
    let public = ConnectionRelay::new().await;
    let private = ConnectionRelay::new().await;
    let dir = TempDir::new();
    let service = SocialService::start(
        config(&dir, vec![entry(&public.url, true, true)]),
        LoadedIdentity::ReadOnly(Keys::generate().public_key()),
    )
    .await
    .unwrap();
    // No yield between start and switch: reproduce a removed worker starting
    // its first connect after the pool has already requested termination.
    service
        .set_relays(vec![RelayEntry {
            private: true,
            ..entry(&private.url, true, true)
        }])
        .await
        .unwrap();
    assert_eq!(public.count(), 0);
    tokio::time::sleep(RETRY_OBSERVATION).await;
    assert_eq!(public.count(), 0);
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    assert_eq!(public.count(), 0);
    service
        .set_relays(vec![entry(&public.url, true, true)])
        .await
        .unwrap();
    assert!(!service.snapshot().await.private_only);
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&public.url)
    );
    assert!(public.count() > 0);
    service.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn initially_unreachable_public_relay_stays_blocked_when_it_comes_online() {
    let _guard = TEST_LOCK.lock().await;
    let private = ConnectionRelay::new().await;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let public_url = format!("ws://{address}");
    let dir = TempDir::new();
    let service = SocialService::start(
        config(&dir, vec![entry(&public_url, true, true)]),
        LoadedIdentity::ReadOnly(Keys::generate().public_key()),
    )
    .await
    .unwrap();
    tokio::time::sleep(TIMEOUT + Duration::from_millis(100)).await;
    service
        .set_relays(vec![RelayEntry {
            private: true,
            ..entry(&private.url, true, true)
        }])
        .await
        .unwrap();
    let public = ConnectionRelay::at(Some(address)).await;
    assert_eq!(public.url, public_url);
    tokio::time::sleep(RETRY_OBSERVATION).await;
    assert_eq!(public.count(), 0);
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    assert_eq!(public.count(), 0);
    service
        .set_relays(vec![entry(&public.url, true, true)])
        .await
        .unwrap();
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&public.url)
    );
    assert!(public.count() > 0);
    service.shutdown().await;
}

fn tag(values: &[&str]) -> Tag {
    Tag::parse(values.iter().copied()).unwrap()
}

fn event(keys: &Keys, kind: Kind, time: u64, content: &str, tags: Vec<Tag>) -> Event {
    EventBuilder::new(kind, content)
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(time))
        .finalize(keys)
        .unwrap()
}

fn follows(keys: &Keys, time: u64, contacts: &[PublicKey]) -> Event {
    event(
        keys,
        Kind::ContactList,
        time,
        "",
        contacts.iter().copied().map(Tag::public_key).collect(),
    )
}

#[tokio::test]
async fn invalid_stored_and_discovery_relays_do_not_block_start() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let mut state = StoredSocial::empty(&keys.public_key());
    state.local_relays = Some(vec![entry(&fixture.url, true, true)]);
    SnapshotStore::new(&dir.0).save(&state).unwrap();
    // Startup and cached reads do not require a successful TLS connection.
    let defaults = vec![entry(
        &fixture.url.replacen("ws://", "wss://", 1),
        true,
        true,
    )];
    let mut cfg = config(&dir, defaults.clone());
    cfg.allow_loopback_ws = false;
    cfg.discovery_relays = vec![fixture.url.clone(), "invalid".into()];
    let service = SocialService::start(cfg, LoadedIdentity::ReadOnly(keys.public_key()))
        .await
        .unwrap();
    assert_eq!(service.snapshot().await.relays, defaults);
    service.shutdown().await;

    let mut cfg = config(&dir, vec![entry("invalid", true, true)]);
    cfg.allow_loopback_ws = false;
    cfg.discovery_relays = vec![fixture.url.clone(), "https://invalid".into()];
    let service = SocialService::start(cfg, LoadedIdentity::ReadOnly(keys.public_key()))
        .await
        .unwrap();
    assert!(service.snapshot().await.relays.is_empty());
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn first_sync_fetches_contact_profiles_from_the_new_owner_read_relays() {
    let _guard = TEST_LOCK.lock().await;
    let first = Fixture::new().await;
    let second = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let contact = Keys::generate();
    let time = nosblox_social::util::unix_now();
    first
        .publish(&follows(&owner, time, &[contact.public_key()]))
        .await;
    first
        .publish(&event(
            &owner,
            Kind::RelayList,
            time,
            "",
            vec![tag(&["r", &second.url])],
        ))
        .await;
    second
        .publish(&event(
            &contact,
            Kind::Metadata,
            time,
            r#"{"name":"First sync friend"}"#,
            vec![],
        ))
        .await;
    assert!(
        first
            .newest(contact.public_key(), Kind::Metadata)
            .await
            .is_none()
    );
    let service = first.service(&dir, &owner).await;
    let report = service.sync().await.unwrap();
    assert_eq!(report.snapshot.relays, vec![entry(&second.url, true, true)]);
    assert_eq!(report.snapshot.contacts.len(), 1);
    assert_eq!(
        report.snapshot.contacts[0]
            .profile
            .as_ref()
            .unwrap()
            .name
            .as_deref(),
        Some("First sync friend")
    );
    service.shutdown().await;
    first.shutdown().await;
    second.shutdown().await;
}

#[tokio::test]
async fn fresh_sync_is_empty_and_reports_answered() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = fixture.service(&dir, &keys).await;
    assert_eq!(service.identity().pubkey, keys.public_key().to_hex());
    let report = service.sync().await.unwrap();
    assert!(report.snapshot.contacts.is_empty());
    assert!(report.snapshot.own_profile.is_none());
    assert!(report.snapshot.synced_at.is_some());
    assert!(!report.snapshot.relay_list_published);
    assert_eq!(report.answered, vec![fixture.url.clone()]);
    assert!(report.failed.is_empty());
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn follow_is_visible_to_another_service() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let first_dir = TempDir::new();
    let second_dir = TempDir::new();
    let keys = Keys::generate();
    let target = Keys::generate().public_key();
    let first = fixture.service(&first_dir, &keys).await;
    let report = first
        .follow(&target.to_hex(), Some("Friend".into()))
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![fixture.url.clone()]);
    assert!(report.rejected_by.is_empty());
    assert_eq!(
        report.snapshot.contacts[0].petname.as_deref(),
        Some("Friend")
    );
    let unchanged = first
        .follow(&target.to_hex(), Some("Other".into()))
        .await
        .unwrap();
    assert_eq!(unchanged.snapshot, report.snapshot);
    assert!(unchanged.accepted_by.is_empty() && unchanged.rejected_by.is_empty());
    let second = fixture.service(&second_dir, &keys).await;
    let report = second.sync().await.unwrap();
    assert_eq!(report.snapshot.contacts[0].pubkey, target.to_hex());
    assert_eq!(
        report.snapshot.contacts[0].petname.as_deref(),
        Some("Friend")
    );
    first.shutdown().await;
    second.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn foreign_base_preserves_all_tags_and_content() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let a = Keys::generate().public_key();
    let b = Keys::generate().public_key();
    let c = Keys::generate().public_key();
    let content = r#"{"wss://x":{"read":true}}"#;
    let tags = vec![
        tag(&["p", &a.to_hex(), "wss://a", "A", "extra"]),
        Tag::public_key(b),
        tag(&["t", "x"]),
    ];
    let base = event(
        &keys,
        Kind::ContactList,
        nosblox_social::util::unix_now(),
        content,
        tags.clone(),
    );
    fixture.publish(&base).await;
    let service = fixture.service(&dir, &keys).await;
    service.follow(&c.to_hex(), None).await.unwrap();
    let newest = fixture
        .newest(keys.public_key(), Kind::ContactList)
        .await
        .unwrap();
    let mut expected = tags;
    expected.push(Tag::public_key(c));
    assert_eq!(newest.tags.iter().cloned().collect::<Vec<_>>(), expected);
    assert_eq!(newest.content, content);
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn follows_unknown_when_only_relay_is_down_stores_nothing() {
    let _guard = TEST_LOCK.lock().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = SocialService::start(
        config(&dir, vec![entry(&down_url(), true, true)]),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    let before = service.snapshot().await;
    assert_eq!(
        service
            .follow(&Keys::generate().public_key().to_hex(), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::FollowsUnknown
    );
    assert_eq!(service.snapshot().await, before);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    service.shutdown().await;
}

/// A whitelist relay (like Netstr's) that answers but refuses this account:
/// CLOSED `restricted:` for reads when `reads` is false, OK false
/// `restricted:` for every write.
#[derive(Debug, Clone)]
struct Whitelist {
    reads: bool,
}

const NOT_WHITELISTED: &str = "your public key is not in the whitelist";

impl QueryPolicy for Whitelist {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.reads {
                QueryPolicyResult::Accept
            } else {
                QueryPolicyResult::Reject {
                    prefix: nostr::message::MachineReadablePrefix::Restricted,
                    message: NOT_WHITELISTED.into(),
                }
            }
        })
    }
}

impl WritePolicy for Whitelist {
    fn admit_event<'a>(
        &'a self,
        _event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            WritePolicyResult::Reject {
                prefix: nostr::message::MachineReadablePrefix::Restricted,
                message: NOT_WHITELISTED.into(),
                status: false,
            }
        })
    }
}

async fn whitelist_fixture(reads: bool) -> Fixture {
    let policy = Whitelist { reads };
    Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(policy.clone())
            .write_policy(policy)
            .build(),
    )
    .await
}

// Emma's Mac (2026-11-30): a whitelist relay's refusal read "Couldn't reach
// any relay." It is RELAY_RESTRICTED now; a down relay stays RELAY_UNREACHABLE.
#[tokio::test]
async fn whitelist_relay_refusal_is_restricted_not_unreachable() {
    let _guard = TEST_LOCK.lock().await;
    let keys = Keys::generate();
    let friend = Keys::generate().public_key().to_hex();
    // Reads refused: sync and the follow list's base read.
    let refused = whitelist_fixture(false).await;
    let dir = TempDir::new();
    let service = refused.service(&dir, &keys).await;
    let error = service.sync().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayRestricted, "{error}");
    assert!(!error.message.contains(NOT_WHITELISTED), "{error}");
    let error = service.follow(&friend, None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayRestricted, "{error}");
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    service.shutdown().await;
    refused.relay.shutdown();
    // Reads allowed, writes refused: the publish says restricted, not PUBLISH_FAILED.
    let writes = whitelist_fixture(true).await;
    let dir = TempDir::new();
    let service = writes.service(&dir, &keys).await;
    let error = service.follow(&friend, None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayRestricted, "{error}");
    service.shutdown().await;
    writes.relay.shutdown();
    // A relay that is down is still unreachable.
    let dir = TempDir::new();
    let service = SocialService::start(
        config(&dir, vec![entry(&down_url(), true, true)]),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    assert_eq!(
        service.sync().await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    service.shutdown().await;
}

#[tokio::test]
async fn follows_refresh_stale_cache_before_replacing_the_list() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let x = Keys::generate().public_key();
    let y = Keys::generate().public_key();
    let z = Keys::generate().public_key();
    let service = fixture.service(&dir, &keys).await;
    service.follow(&x.to_hex(), None).await.unwrap();
    let base = fixture
        .newest(keys.public_key(), Kind::ContactList)
        .await
        .unwrap();
    fixture
        .publish(&follows(&keys, base.created_at.as_secs() + 1, &[y]))
        .await;
    let report = service.follow(&z.to_hex(), None).await.unwrap();
    assert_eq!(
        report
            .snapshot
            .contacts
            .iter()
            .map(|c| c.pubkey.clone())
            .collect::<Vec<_>>(),
        vec![y.to_hex(), z.to_hex()]
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn unfollow_removes_every_duplicate_and_noncontact_is_noop() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let a = Keys::generate().public_key();
    let b = Keys::generate().public_key();
    let tags = vec![
        Tag::public_key(a),
        Tag::public_key(b),
        tag(&["p", &a.to_hex(), "", "alias"]),
        tag(&["p", &a.to_hex()]),
        tag(&["t", "x"]),
    ];
    fixture
        .publish(&event(
            &keys,
            Kind::ContactList,
            nosblox_social::util::unix_now(),
            "keep",
            tags,
        ))
        .await;
    let service = fixture.service(&dir, &keys).await;
    let report = service.unfollow(&a.to_hex()).await.unwrap();
    assert_eq!(report.snapshot.contacts.len(), 1);
    assert_eq!(report.snapshot.contacts[0].pubkey, b.to_hex());
    let newest = fixture
        .newest(keys.public_key(), Kind::ContactList)
        .await
        .unwrap();
    assert_eq!(
        newest.tags.iter().cloned().collect::<Vec<_>>(),
        vec![Tag::public_key(b), tag(&["t", "x"])]
    );
    assert_eq!(newest.content, "keep");
    let report = service
        .unfollow(&Keys::generate().public_key().to_hex())
        .await
        .unwrap();
    assert!(report.accepted_by.is_empty() && report.rejected_by.is_empty());
    assert_eq!(
        fixture
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .unwrap()
            .id,
        newest.id
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn future_follow_timestamp_is_incremented() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let timestamp = nosblox_social::util::unix_now() + 100;
    fixture.publish(&follows(&keys, timestamp, &[])).await;
    let service = fixture.service(&dir, &keys).await;
    service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap();
    assert_eq!(
        fixture
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .unwrap()
            .created_at
            .as_secs(),
        timestamp + 1
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn profile_merges_validates_and_requires_signing_identity() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let watch_dir = TempDir::new();
    let keys = Keys::generate();
    let time = nosblox_social::util::unix_now() + 100;
    let tags = vec![tag(&["t", "preserved"])];
    fixture
        .publish(&event(
            &keys,
            Kind::Metadata,
            time,
            r#"{"name":"old","displayName":"legacy","about":"keep","custom":{"x":1}}"#,
            tags.clone(),
        ))
        .await;
    let service = fixture.service(&dir, &keys).await;
    let report = service
        .update_profile(ProfileEdit {
            name: Some("".into()),
            display_name: Some(" New ".into()),
            about: None,
        })
        .await
        .unwrap();
    let profile = report.snapshot.own_profile.unwrap();
    assert_eq!(profile.name, None);
    assert_eq!(profile.display_name.as_deref(), Some("New"));
    assert_eq!(profile.about.as_deref(), Some("keep"));
    let newest = fixture
        .newest(keys.public_key(), Kind::Metadata)
        .await
        .unwrap();
    let content: serde_json::Value = serde_json::from_str(&newest.content).unwrap();
    assert!(content.get("name").is_none() && content.get("displayName").is_none());
    assert_eq!(content["custom"]["x"], 1);
    assert_eq!(newest.tags.iter().cloned().collect::<Vec<_>>(), tags);
    assert_eq!(newest.created_at.as_secs(), time + 1);
    for edit in [
        ProfileEdit {
            name: Some("a".repeat(65)),
            ..Default::default()
        },
        ProfileEdit {
            display_name: Some("a".repeat(65)),
            ..Default::default()
        },
        ProfileEdit {
            about: Some("a".repeat(501)),
            ..Default::default()
        },
        ProfileEdit {
            name: Some("a\nb".into()),
            ..Default::default()
        },
        ProfileEdit {
            about: Some("a\tb".into()),
            ..Default::default()
        },
    ] {
        assert_eq!(
            service.update_profile(edit).await.unwrap_err().code,
            ErrorCode::ProfileInvalid
        );
    }
    service
        .update_profile(ProfileEdit {
            about: Some("first\nsecond".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    let watch = SocialService::start(
        fixture.config(&watch_dir),
        LoadedIdentity::ReadOnly(keys.public_key()),
    )
    .await
    .unwrap();
    assert_eq!(
        watch
            .update_profile(ProfileEdit::default())
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdentityReadOnly
    );
    assert_eq!(
        watch
            .follow(&Keys::generate().public_key().to_hex(), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdentityReadOnly
    );
    assert_eq!(
        watch
            .unfollow(&Keys::generate().public_key().to_hex())
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdentityReadOnly
    );
    watch.shutdown().await;
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn sync_marks_mutual_follows_and_lists_followers_to_add_back() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let friend = Keys::generate();
    let one_way = Keys::generate();
    let fan = Keys::generate();
    let now = nosblox_social::util::unix_now();
    for event in [
        follows(&keys, now, &[friend.public_key(), one_way.public_key()]),
        follows(&friend, now, &[keys.public_key()]),
        follows(&one_way, now, &[]),
        follows(&fan, now, &[keys.public_key()]),
        event(&fan, Kind::Metadata, now, r#"{"name":"Fan"}"#, vec![]),
    ] {
        fixture.publish(&event).await;
    }
    let service = fixture.service(&dir, &keys).await;
    let snapshot = service.sync().await.unwrap().snapshot;
    let mutual: Vec<_> = snapshot
        .contacts
        .iter()
        .map(|c| (c.pubkey.clone(), c.follows_me))
        .collect();
    assert_eq!(
        mutual,
        vec![
            (friend.public_key().to_hex(), true),
            (one_way.public_key().to_hex(), false)
        ]
    );
    assert_eq!(snapshot.followers.len(), 1);
    assert_eq!(snapshot.followers[0].pubkey, fan.public_key().to_hex());
    assert_eq!(
        snapshot.followers[0]
            .profile
            .as_ref()
            .and_then(|p| p.name.as_deref()),
        Some("Fan")
    );
    // Add back: following the follower makes a friend and empties the list.
    let snapshot = service
        .follow(&fan.public_key().to_hex(), None)
        .await
        .unwrap()
        .snapshot;
    assert!(snapshot.followers.is_empty());
    assert!(
        snapshot
            .contacts
            .iter()
            .any(|c| c.pubkey == fan.public_key().to_hex() && c.follows_me)
    );
    // The friend unfollows: the next sync ends the friendship.
    fixture.publish(&follows(&friend, now + 1, &[])).await;
    let snapshot = service.sync().await.unwrap().snapshot;
    assert!(!snapshot.contacts[0].follows_me);
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn sync_fetches_contact_names_and_unfollow_prunes_profiles() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let contact = Keys::generate();
    let timestamp = nosblox_social::util::unix_now();
    fixture
        .publish(&follows(&keys, timestamp, &[contact.public_key()]))
        .await;
    fixture
        .publish(&event(
            &contact,
            Kind::Metadata,
            timestamp,
            r#"{"name":"Alice"}"#,
            vec![],
        ))
        .await;
    let service = fixture.service(&dir, &keys).await;
    let report = service.sync().await.unwrap();
    assert_eq!(
        report.snapshot.contacts[0]
            .profile
            .as_ref()
            .unwrap()
            .name
            .as_deref(),
        Some("Alice")
    );
    service
        .unfollow(&contact.public_key().to_hex())
        .await
        .unwrap();
    assert!(service.snapshot().await.contacts.is_empty());
    assert!(
        SnapshotStore::new(&dir.0)
            .load(&keys.public_key())
            .unwrap()
            .profiles
            .is_empty()
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn set_relays_publishes_markers_and_watch_identity_stores_locally() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let other = Fixture::new().await;
    let third = Fixture::new().await;
    let dir = TempDir::new();
    let watch_dir = TempDir::new();
    let keys = Keys::generate();
    let time = nosblox_social::util::unix_now() + 100;
    fixture
        .publish(&event(
            &keys,
            Kind::RelayList,
            time,
            "preserved",
            vec![tag(&["r", &fixture.url])],
        ))
        .await;
    let service = fixture.service(&dir, &keys).await;
    let relays = vec![
        entry(&fixture.url, true, true),
        entry(&other.url, true, false),
        entry(&third.url, false, true),
    ];
    let report = service.set_relays(relays.clone()).await.unwrap();
    assert_eq!(report.accepted_by, {
        let mut urls = vec![fixture.url.clone(), third.url.clone()];
        urls.sort();
        urls
    });
    assert_eq!(report.snapshot.relays, relays);
    assert!(report.snapshot.relay_list_published);
    let newest = fixture
        .newest(keys.public_key(), Kind::RelayList)
        .await
        .unwrap();
    assert_eq!(newest.created_at.as_secs(), time + 1);
    assert_eq!(newest.content, "preserved");
    assert_eq!(
        newest.tags.iter().cloned().collect::<Vec<_>>(),
        vec![
            tag(&["r", &fixture.url]),
            tag(&["r", &other.url, "read"]),
            tag(&["r", &third.url, "write"])
        ]
    );
    assert!(
        other
            .newest(keys.public_key(), Kind::RelayList)
            .await
            .is_none()
    );
    let watch_keys = Keys::generate();
    let watch = SocialService::start(
        fixture.config(&watch_dir),
        LoadedIdentity::ReadOnly(watch_keys.public_key()),
    )
    .await
    .unwrap();
    let report = watch
        .set_relays(vec![entry(&other.url, true, true)])
        .await
        .unwrap();
    assert_eq!(report.snapshot.relays, vec![entry(&other.url, true, true)]);
    assert!(report.accepted_by.is_empty() && report.rejected_by.is_empty());
    assert!(!report.snapshot.relay_list_published);
    assert!(
        fixture
            .newest(watch_keys.public_key(), Kind::RelayList)
            .await
            .is_none()
    );
    assert!(
        other
            .newest(watch_keys.public_key(), Kind::RelayList)
            .await
            .is_none()
    );
    watch.shutdown().await;
    service.shutdown().await;
    fixture.shutdown().await;
    other.shutdown().await;
    third.shutdown().await;
}

#[tokio::test]
async fn private_relays_are_never_in_published_tags_and_survive_sync_and_restart() {
    let _guard = TEST_LOCK.lock().await;
    let public = Fixture::new().await;
    let private = Fixture::new().await;
    let replacement = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = public.service(&dir, &keys).await;
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    let report = service
        .set_relays(vec![private_entry.clone(), entry(&public.url, true, true)])
        .await
        .unwrap();
    assert_eq!(
        report.snapshot.relays,
        vec![entry(&public.url, true, true), private_entry.clone()]
    );
    for fixture in [&public, &private] {
        let published = fixture
            .newest(keys.public_key(), Kind::RelayList)
            .await
            .unwrap();
        assert_eq!(
            published.tags.iter().cloned().collect::<Vec<_>>(),
            vec![tag(&["r", &public.url])]
        );
        assert!(!published.as_json().contains(&private.url));
    }
    let newest = public
        .newest(keys.public_key(), Kind::RelayList)
        .await
        .unwrap();
    public
        .publish(&event(
            &keys,
            Kind::RelayList,
            newest.created_at.as_secs() + 1,
            "",
            vec![tag(&["r", &replacement.url])],
        ))
        .await;
    assert_eq!(
        service.sync().await.unwrap().snapshot.relays,
        vec![entry(&replacement.url, true, true), private_entry.clone()]
    );
    let saved = SnapshotStore::new(&dir.0).load(&keys.public_key()).unwrap();
    assert_eq!(
        RelayPrivacyStore::new(&dir.0)
            .load(true)
            .unwrap()
            .private_relays,
        vec![private_entry.clone()]
    );
    assert_eq!(
        saved.local_relays,
        Some(vec![entry(&public.url, true, true)])
    );
    let config = public.config(&dir);
    service.shutdown().await;
    let restarted = SocialService::start(config, LoadedIdentity::Local(keys))
        .await
        .unwrap();
    assert_eq!(
        restarted.snapshot().await.relays,
        vec![entry(&replacement.url, true, true), private_entry]
    );
    restarted.shutdown().await;
    public.shutdown().await;
    private.shutdown().await;
    replacement.shutdown().await;
}

#[tokio::test]
async fn private_only_operations_ignore_public_default_discovery_and_offered_lists() {
    let _guard = TEST_LOCK.lock().await;
    let traffic = ObservedTraffic::default();
    let public = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(traffic.clone())
            .write_policy(traffic.clone())
            .build(),
    )
    .await;
    let private = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let public_friend = Keys::generate().public_key();
    let target = Keys::generate().public_key();
    let public_events = [
        event(&keys, Kind::Metadata, 1, r#"{"name":"Public"}"#, vec![]),
        follows(&keys, 1, &[public_friend]),
        event(
            &keys,
            Kind::RelayList,
            1,
            "",
            vec![tag(&["r", &public.url])],
        ),
    ];
    for event in &public_events {
        public.publish(event).await;
    }
    let mut stored = StoredSocial::empty(&keys.public_key());
    assert!(stored.offer(&public_events[2]));
    stored.local_relays = Some(vec![entry(&public.url, true, true)]);
    SnapshotStore::new(&dir.0).save(&stored).unwrap();
    let mut cfg = public.config(&dir);
    cfg.discovery_relays = vec![format!("{}/", public.url)];
    let service = SocialService::start(cfg.clone(), LoadedIdentity::Local(keys.clone()))
        .await
        .unwrap();
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    let mut expected_queries = 0;
    let report = service
        .set_relays(vec![private_entry.clone()])
        .await
        .unwrap();
    assert!(report.snapshot.private_only);
    assert_eq!(report.snapshot.relays, vec![private_entry.clone()]);
    assert!(report.accepted_by.is_empty() && report.rejected_by.is_empty());
    assert_private_pool(&service, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;

    let offered = event(
        &keys,
        Kind::RelayList,
        2,
        "",
        vec![tag(&["r", &public.url])],
    );
    private.publish(&offered).await;
    let report = service.sync().await.unwrap();
    assert_eq!(report.answered, vec![private.url.clone()]);
    assert!(report.failed.is_empty());
    assert!(report.snapshot.private_only);
    assert_eq!(report.snapshot.relays, vec![private_entry.clone()]);
    assert!(report.snapshot.contacts.is_empty());
    assert!(report.snapshot.own_profile.is_none());
    assert_private_pool(&service, &private.url).await;
    assert_eq!(
        SnapshotStore::new(&dir.0)
            .load(&keys.public_key())
            .unwrap()
            .relay_list_event,
        Some(offered)
    );
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;

    let report = service.follow(&target.to_hex(), None).await.unwrap();
    assert_eq!(report.accepted_by, vec![private.url.clone()]);
    assert_eq!(report.snapshot.contacts.len(), 1);
    assert_eq!(report.snapshot.contacts[0].pubkey, target.to_hex());
    assert_private_pool(&service, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;
    let report = service
        .update_profile(ProfileEdit {
            name: Some("Private".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![private.url.clone()]);
    assert_eq!(
        report.snapshot.own_profile.unwrap().name.as_deref(),
        Some("Private")
    );
    assert_private_pool(&service, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;
    let report = service.unfollow(&target.to_hex()).await.unwrap();
    assert_eq!(report.accepted_by, vec![private.url.clone()]);
    assert!(report.snapshot.contacts.is_empty());
    assert_private_pool(&service, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;
    let report = service
        .set_relays(vec![private_entry.clone()])
        .await
        .unwrap();
    assert!(report.accepted_by.is_empty());
    assert!(report.snapshot.private_only);
    assert_private_pool(&service, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;
    service.shutdown().await;

    let restarted = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
        .await
        .unwrap();
    assert!(restarted.snapshot().await.private_only);
    assert_private_pool(&restarted, &private.url).await;
    assert_eq!(
        restarted.sync().await.unwrap().answered,
        vec![private.url.clone()]
    );
    assert_private_pool(&restarted, &private.url).await;
    traffic
        .assert_unchanged(&public, &public_events, &mut expected_queries)
        .await;
    let report = restarted
        .set_relays(vec![entry(&public.url, true, true), private_entry.clone()])
        .await
        .unwrap();
    assert!(!report.snapshot.private_only);
    assert_eq!(
        report.snapshot.relays,
        vec![entry(&public.url, true, true), private_entry]
    );
    assert!(report.accepted_by.contains(&public.url));
    assert!(
        !RelayPrivacyStore::new(&dir.0)
            .load(true)
            .unwrap()
            .private_only
    );
    restarted.shutdown().await;
    public.shutdown().await;
    private.shutdown().await;
}

#[derive(Debug, Clone, Default)]
struct ObservedTraffic {
    queries: Arc<AtomicUsize>,
    publishes: Arc<AtomicUsize>,
}

#[tokio::test]
async fn unreadable_privacy_refuses_start_before_any_public_traffic() {
    let _guard = TEST_LOCK.lock().await;
    let traffic = ObservedTraffic::default();
    let public = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(traffic.clone())
            .write_policy(traffic.clone())
            .build(),
    )
    .await;
    let keys = Keys::generate();
    for mode in 0..4 {
        let dir = TempDir::new();
        let path = dir.0.join(RELAY_PRIVACY_FILE);
        match mode {
            0 => fs::write(&path, "invalid").unwrap(),
            1 => fs::write(&path, r#"{"version":2,"privateOnly":true,"privateRelays":[]}"#).unwrap(),
            2 => fs::write(&path, r#"{"version":1,"privateOnly":false,"privateRelays":[{"url":"ws://public.test","private":true,"plaintextConfirmed":true,"read":true,"write":true}]}"#).unwrap(),
            _ => fs::create_dir(&path).unwrap(),
        }
        let mut cfg = public.config(&dir);
        cfg.discovery_relays = vec![public.url.clone()];
        let error = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, ErrorCode::Io);
        assert!(
            error
                .message
                .contains("relay privacy settings could not be read")
        );
        assert!(error.message.contains("nothing was contacted"));
        assert!(path.exists());
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        assert_eq!(traffic.queries.load(Ordering::SeqCst), 0);
        assert_eq!(traffic.publishes.load(Ordering::SeqCst), 0);
    }
    public.shutdown().await;
}

#[tokio::test]
async fn quarantined_snapshot_keeps_private_only_and_no_public_pool_or_traffic() {
    let _guard = TEST_LOCK.lock().await;
    let traffic = ObservedTraffic::default();
    let public = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(traffic.clone())
            .write_policy(traffic.clone())
            .build(),
    )
    .await;
    let private = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    let privacy = RelayPrivacy {
        version: 1,
        private_only: true,
        private_relays: vec![private_entry.clone()],
    };
    RelayPrivacyStore::new(&dir.0).save(&privacy).unwrap();
    let saved_privacy = fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap();
    fs::write(dir.0.join(SNAPSHOT_FILE), "invalid").unwrap();
    let mut cfg = public.config(&dir);
    cfg.discovery_relays = vec![public.url.clone()];
    let service = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
        .await
        .unwrap();
    assert!(service.snapshot().await.private_only);
    assert_eq!(service.snapshot().await.relays, vec![private_entry]);
    assert_private_pool(&service, &private.url).await;
    assert_eq!(
        service.sync().await.unwrap().answered,
        vec![private.url.clone()]
    );
    assert_private_pool(&service, &private.url).await;
    service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap();
    assert_private_pool(&service, &private.url).await;
    assert_eq!(
        fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap(),
        saved_privacy
    );
    assert_eq!(traffic.queries.load(Ordering::SeqCst), 0);
    assert_eq!(traffic.publishes.load(Ordering::SeqCst), 0);
    assert!(fs::read_dir(&dir.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("social-snapshot.json.corrupt-")
    }));
    service.shutdown().await;
    public.shutdown().await;
    private.shutdown().await;
}

#[tokio::test]
async fn private_host_in_cached_or_fetched_relay_content_refuses_publication_unchanged() {
    let _guard = TEST_LOCK.lock().await;
    let public = Fixture::new().await;
    let private = Fixture::new().await;
    for cached in [false, true] {
        for content in [
            // Every fixture shares 127.0.0.1 with the public relay, so only the
            // private relay's full URL is a mention (host-only cases: tests/relays.rs).
            format!("text mentions {} in passing", private.url),
            private.url.to_ascii_uppercase(),
        ] {
            let dir = TempDir::new();
            let keys = Keys::generate();
            let base = event(
                &keys,
                Kind::RelayList,
                1,
                &content,
                vec![tag(&["r", &public.url])],
            );
            public.publish(&base).await;
            let mut state = StoredSocial::empty(&keys.public_key());
            if cached {
                assert!(state.offer(&base));
            }
            SnapshotStore::new(&dir.0).save(&state).unwrap();
            RelayPrivacyStore::new(&dir.0)
                .save(&RelayPrivacy::default())
                .unwrap();
            let service = public.service(&dir, &keys).await;
            let before = service.snapshot().await;
            let pool = service.pool_urls().await.unwrap();
            let snapshot = fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap();
            let privacy = fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap();
            let error = service
                .set_relays(vec![
                    entry(&public.url, true, true),
                    RelayEntry {
                        private: true,
                        ..entry(&private.url, true, true)
                    },
                ])
                .await
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::PrivateRelayMentioned);
            assert_eq!(
                error.message,
                "This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public."
            );
            assert_eq!(service.snapshot().await, before);
            assert_eq!(service.pool_urls().await.unwrap(), pool);
            assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap(), snapshot);
            assert_eq!(fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap(), privacy);
            assert_eq!(
                public.newest(keys.public_key(), Kind::RelayList).await,
                Some(base)
            );
            assert!(
                private
                    .newest(keys.public_key(), Kind::RelayList)
                    .await
                    .is_none()
            );
            service.shutdown().await;
        }
    }
    public.shutdown().await;
    private.shutdown().await;
}

#[tokio::test]
async fn private_ip_in_profile_unknown_json_or_tags_refuses_update_unchanged() {
    let _guard = TEST_LOCK.lock().await;
    for in_tag in [false, true] {
        assert_owner_private_ip_refusal(Kind::Metadata, in_tag, false).await;
    }
}

#[tokio::test]
async fn private_ip_in_follow_content_or_tags_refuses_follow_and_unfollow_unchanged() {
    let _guard = TEST_LOCK.lock().await;
    for in_tag in [false, true] {
        for unfollow in [false, true] {
            assert_owner_private_ip_refusal(Kind::ContactList, in_tag, unfollow).await;
        }
    }
}

#[tokio::test]
async fn expanded_private_ipv6_in_relay_content_refuses_save_and_restores_pool() {
    let _guard = TEST_LOCK.lock().await;
    assert_owner_private_ip_refusal(Kind::RelayList, false, false).await;
}

async fn assert_owner_private_ip_refusal(kind: Kind, in_tag: bool, unfollow: bool) {
    let public = Fixture::new().await;
    let added = Fixture::new().await;
    for cached in [false, true] {
        let dir = TempDir::new();
        let keys = Keys::generate();
        let target = Keys::generate().public_key();
        let existing = Keys::generate().public_key();
        let private = RelayEntry {
            private: true,
            plaintext_confirmed: true,
            ..entry("ws://[fe80::1]:8080", false, true)
        };
        let content = match (kind, in_tag) {
            (Kind::Metadata, false) => {
                r#"{"name":"Old","unknown":{"relay":"ws://[FE80:0:0:0:0:0:0:1]:8080"}}"#
            }
            (Kind::Metadata, true) => r#"{"name":"Old","unknown":"preserve me"}"#,
            (_, false) => "preserved text ws://[FE80:0:0:0:0:0:0:1]:8080",
            (_, true) => "preserved safe content",
        };
        let mut tags = match kind {
            Kind::ContactList => vec![Tag::public_key(existing)],
            Kind::RelayList => vec![tag(&["r", &public.url])],
            _ => vec![],
        };
        if unfollow {
            tags.push(Tag::public_key(target));
        }
        if in_tag {
            // Include the non-p tag and its extra value after an ordinary value.
            // Unfollow must preserve it, just like follow and profile updates.
            tags.push(tag(&["x", "safe", "FE80:0:0:0:0:0:0:1"]));
        }
        let base = event(&keys, kind, 1, content, tags);
        public.publish(&base).await;
        let mut stored = StoredSocial::empty(&keys.public_key());
        if cached {
            assert!(stored.offer(&base));
        }
        SnapshotStore::new(&dir.0).save(&stored).unwrap();
        RelayPrivacyStore::new(&dir.0)
            .save(&RelayPrivacy {
                private_relays: vec![private.clone()],
                ..Default::default()
            })
            .unwrap();
        let service = public.service(&dir, &keys).await;
        let before = service.snapshot().await;
        let pool = service.pool_urls().await.unwrap();
        let snapshot_bytes = fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap();
        let privacy_bytes = fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap();
        let error = match kind {
            Kind::Metadata => service
                .update_profile(ProfileEdit {
                    name: Some("New".into()),
                    ..Default::default()
                })
                .await
                .unwrap_err(),
            Kind::ContactList if unfollow => service.unfollow(&target.to_hex()).await.unwrap_err(),
            Kind::ContactList => service.follow(&target.to_hex(), None).await.unwrap_err(),
            Kind::RelayList => service
                .set_relays(vec![
                    entry(&public.url, true, true),
                    entry(&added.url, true, true),
                    private,
                ])
                .await
                .unwrap_err(),
            _ => unreachable!(),
        };
        assert_eq!(error.code, ErrorCode::PrivateRelayMentioned);
        assert_eq!(error.code.as_str(), "PRIVATE_RELAY_MENTIONED");
        assert_eq!(
            error.message,
            "This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public."
        );
        assert_eq!(service.snapshot().await, before);
        assert_eq!(service.pool_urls().await.unwrap(), pool);
        assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap(), snapshot_bytes);
        assert_eq!(
            fs::read(dir.0.join(RELAY_PRIVACY_FILE)).unwrap(),
            privacy_bytes
        );
        // The relay has exactly the seeded base; no replacement was published.
        assert_eq!(public.newest(keys.public_key(), kind).await, Some(base));
        assert!(added.newest(keys.public_key(), kind).await.is_none());
        service.shutdown().await;
    }
    public.shutdown().await;
    added.shutdown().await;
}

#[tokio::test]
async fn failed_entry_into_private_only_restores_previous_pool() {
    let _guard = TEST_LOCK.lock().await;
    let public = Fixture::new().await;
    let discovery = Fixture::new().await;
    let private = Fixture::new().await;
    for blocked_file in [SNAPSHOT_FILE, RELAY_PRIVACY_FILE] {
        let dir = TempDir::new();
        let keys = Keys::generate();
        let mut cfg = public.config(&dir);
        cfg.discovery_relays = vec![discovery.url.clone()];
        let service = SocialService::start(cfg.clone(), LoadedIdentity::Local(keys.clone()))
            .await
            .unwrap();
        let before = service.snapshot().await;
        let pool = service.pool_urls().await.unwrap();
        assert_eq!(pool.len(), 2);
        // A directory deterministically blocks atomic rename on every platform.
        fs::create_dir(dir.0.join(blocked_file)).unwrap();
        let error = service
            .set_relays(vec![RelayEntry {
                private: true,
                ..entry(&private.url, true, true)
            }])
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Io);
        assert_eq!(service.snapshot().await, before);
        assert_eq!(service.pool_urls().await.unwrap(), pool);
        fs::remove_dir(dir.0.join(blocked_file)).unwrap();
        assert!(!dir.0.join(RELAY_PRIVACY_FILE).exists());
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        service.shutdown().await;
        let restarted = SocialService::start(cfg, LoadedIdentity::Local(keys))
            .await
            .unwrap();
        assert_eq!(restarted.snapshot().await, before);
        assert_eq!(restarted.pool_urls().await.unwrap(), pool);
        restarted.shutdown().await;
    }
    public.shutdown().await;
    discovery.shutdown().await;
    private.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn failed_sync_restores_previous_pool_and_connection_policy() {
    let _guard = TEST_LOCK.lock().await;
    let public = ConnectionRelay::new().await;
    let replacement = ConnectionRelay::new().await;
    let keys = Keys::generate();
    let dir = TempDir::new();
    let service = SocialService::start(
        config(&dir, vec![entry(&public.url, true, true)]),
        LoadedIdentity::ReadOnly(keys.public_key()),
    )
    .await
    .unwrap();
    assert!(
        public
            .relay
            .add_event(event(
                &keys,
                Kind::RelayList,
                nosblox_social::util::unix_now(),
                "",
                vec![tag(&["r", &replacement.url])],
            ))
            .await
            .unwrap()
            .is_success()
    );
    let before = service.snapshot().await;
    let previous_pool = service.pool_urls().await.unwrap();
    fs::create_dir(dir.0.join(SNAPSHOT_FILE)).unwrap();
    assert_eq!(service.sync().await.unwrap_err().code, ErrorCode::Io);
    assert_eq!(service.snapshot().await, before);
    assert_eq!(service.pool_urls().await.unwrap(), previous_pool);
    fs::remove_dir(dir.0.join(SNAPSHOT_FILE)).unwrap();
    // The failed save cannot deny the restored pool: the next sync must still
    // read from the original relay before committing the replacement choice.
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&public.url)
    );
    assert_eq!(
        service.pool_urls().await.unwrap(),
        [replacement.url.clone()].into_iter().collect()
    );
    service.shutdown().await;
}

impl ObservedTraffic {
    async fn assert_unchanged(
        &self,
        public: &Fixture,
        events: &[Event],
        expected_queries: &mut usize,
    ) {
        assert_eq!(
            self.queries.load(Ordering::SeqCst),
            *expected_queries,
            "nosblox sent a public REQ"
        );
        assert_eq!(
            self.publishes.load(Ordering::SeqCst),
            events.len(),
            "nosblox sent a public EVENT"
        );
        // This probe uses a separate fixture client. Count only its known REQs.
        for event in events {
            assert_eq!(
                public.newest(event.pubkey, event.kind).await.as_ref(),
                Some(event)
            );
        }
        *expected_queries += events.len();
        assert_eq!(self.queries.load(Ordering::SeqCst), *expected_queries);
    }
}

impl QueryPolicy for ObservedTraffic {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            self.queries.fetch_add(1, Ordering::SeqCst);
            QueryPolicyResult::Accept
        })
    }
}

impl WritePolicy for ObservedTraffic {
    fn admit_event<'a>(
        &'a self,
        _event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            self.publishes.fetch_add(1, Ordering::SeqCst);
            WritePolicyResult::Accept
        })
    }
}

#[tokio::test]
async fn failed_public_save_restores_private_only_connections() {
    let _guard = TEST_LOCK.lock().await;
    let traffic = ObservedTraffic::default();
    let public = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(traffic.clone())
            .write_policy(traffic.clone())
            .build(),
    )
    .await;
    let private = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let mut cfg = public.config(&dir);
    cfg.discovery_relays = vec![public.url.clone()];
    let service = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
        .await
        .unwrap();
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    service
        .set_relays(vec![private_entry.clone()])
        .await
        .unwrap();
    let before = service.snapshot().await;
    // A directory at the snapshot file blocks the atomic save after publication.
    let snapshot_path = dir.0.join(SNAPSHOT_FILE);
    let saved = fs::read(&snapshot_path).unwrap();
    fs::remove_file(&snapshot_path).unwrap();
    fs::create_dir(&snapshot_path).unwrap();
    let error = service
        .set_relays(vec![entry(&public.url, true, true), private_entry.clone()])
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Io);
    assert_eq!(service.snapshot().await, before);
    assert_private_pool(&service, &private.url).await;
    fs::remove_dir(&snapshot_path).unwrap();
    fs::write(&snapshot_path, saved).unwrap();
    let queries = traffic.queries.load(Ordering::SeqCst);
    let publishes = traffic.publishes.load(Ordering::SeqCst);
    assert_eq!(
        service.sync().await.unwrap().answered,
        vec![private.url.clone()]
    );
    assert_private_pool(&service, &private.url).await;
    service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap();
    assert_private_pool(&service, &private.url).await;
    service
        .update_profile(ProfileEdit {
            name: Some("Private".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_private_pool(&service, &private.url).await;
    service.set_relays(vec![private_entry]).await.unwrap();
    assert_private_pool(&service, &private.url).await;
    assert!(service.snapshot().await.private_only);
    assert_eq!(traffic.queries.load(Ordering::SeqCst), queries);
    assert_eq!(traffic.publishes.load(Ordering::SeqCst), publishes);
    service.shutdown().await;
    public.shutdown().await;
    private.shutdown().await;
}

#[tokio::test]
async fn watch_identity_can_enter_and_leave_private_only_without_publication() {
    let _guard = TEST_LOCK.lock().await;
    let public = Fixture::new().await;
    let private = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = SocialService::start(
        public.config(&dir),
        LoadedIdentity::ReadOnly(keys.public_key()),
    )
    .await
    .unwrap();
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    let report = service
        .set_relays(vec![private_entry.clone()])
        .await
        .unwrap();
    assert!(report.snapshot.private_only);
    assert_eq!(report.snapshot.relays, vec![private_entry.clone()]);
    assert!(report.accepted_by.is_empty());
    assert_private_pool(&service, &private.url).await;
    assert_eq!(
        service.sync().await.unwrap().answered,
        vec![private.url.clone()]
    );
    assert_private_pool(&service, &private.url).await;
    let report = service
        .set_relays(vec![entry(&public.url, true, true), private_entry.clone()])
        .await
        .unwrap();
    assert!(!report.snapshot.private_only);
    assert_eq!(
        report.snapshot.relays,
        vec![entry(&public.url, true, true), private_entry]
    );
    assert!(report.accepted_by.is_empty());
    for fixture in [&public, &private] {
        assert!(
            fixture
                .newest(keys.public_key(), Kind::RelayList)
                .await
                .is_none()
        );
    }
    service.shutdown().await;
    public.shutdown().await;
    private.shutdown().await;
}

#[tokio::test]
async fn all_private_saves_publish_nothing_and_public_part_needs_both_directions() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let private = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = fixture.service(&dir, &keys).await;
    let private_entry = RelayEntry {
        private: true,
        ..entry(&private.url, true, true)
    };
    for public_entry in [
        entry(&fixture.url, true, false),
        entry(&fixture.url, false, true),
    ] {
        assert_eq!(
            service
                .set_relays(vec![public_entry, private_entry.clone()])
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidRelayList
        );
    }
    let report = service
        .set_relays(vec![private_entry.clone()])
        .await
        .unwrap();
    assert!(report.accepted_by.is_empty() && report.rejected_by.is_empty());
    assert!(!report.snapshot.relay_list_published);
    assert_eq!(report.snapshot.relays, vec![private_entry.clone()]);
    assert!(report.snapshot.private_only);
    assert_private_pool(&service, &private.url).await;
    assert!(
        fixture
            .newest(keys.public_key(), Kind::RelayList)
            .await
            .is_none()
    );
    assert!(
        private
            .newest(keys.public_key(), Kind::RelayList)
            .await
            .is_none()
    );
    let saved = SnapshotStore::new(&dir.0).load(&keys.public_key()).unwrap();
    let privacy = RelayPrivacyStore::new(&dir.0).load(true).unwrap();
    assert_eq!(privacy.private_relays, vec![private_entry]);
    assert_eq!(saved.local_relays, Some(vec![]));
    assert!(privacy.private_only);
    service.shutdown().await;
    fixture.shutdown().await;
    private.shutdown().await;
}

#[tokio::test]
async fn publish_failure_keeps_cached_and_persisted_state_unchanged() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = SocialService::start(
        config(
            &dir,
            vec![
                entry(&fixture.url, true, false),
                entry(&down_url(), false, true),
            ],
        ),
        LoadedIdentity::Local(keys.clone()),
    )
    .await
    .unwrap();
    service.sync().await.unwrap();
    let before = service.snapshot().await;
    let saved = fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap();
    let previous_pool = service.pool_urls().await.unwrap();
    let base = follows(
        &keys,
        nosblox_social::util::unix_now(),
        &[Keys::generate().public_key()],
    );
    fixture.publish(&base).await;
    assert_eq!(
        service
            .follow(&Keys::generate().public_key().to_hex(), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(service.snapshot().await, before);
    assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap(), saved);
    assert_eq!(
        service
            .set_relays(vec![
                entry(&fixture.url, true, false),
                entry(&down_url(), false, true)
            ])
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(service.pool_urls().await.unwrap(), previous_pool);
    assert_eq!(service.snapshot().await, before);
    assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap(), saved);
    assert_eq!(
        fixture
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .unwrap()
            .id,
        base.id
    );
    assert_eq!(
        service
            .update_profile(ProfileEdit {
                name: Some("Changed".into()),
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(service.snapshot().await, before);
    assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).unwrap(), saved);
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn restart_preserves_exact_snapshot() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let contact = Keys::generate();
    fixture
        .publish(&event(
            &contact,
            Kind::Metadata,
            nosblox_social::util::unix_now(),
            r#"{"name":"Friend"}"#,
            vec![],
        ))
        .await;
    let first = fixture.service(&dir, &keys).await;
    first
        .follow(&contact.public_key().to_hex(), Some("Alias".into()))
        .await
        .unwrap();
    assert_eq!(
        first.snapshot().await.contacts[0]
            .profile
            .as_ref()
            .unwrap()
            .name
            .as_deref(),
        Some("Friend")
    );
    first
        .update_profile(ProfileEdit {
            name: Some("Owner".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    first
        .set_relays(vec![entry(&fixture.url, true, true)])
        .await
        .unwrap();
    first.sync().await.unwrap();
    let before = first.snapshot().await;
    first.shutdown().await;
    let second = fixture.service(&dir, &keys).await;
    assert_eq!(second.snapshot().await, before);
    second.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn sync_all_down_is_unreachable_and_bounded() {
    let _guard = TEST_LOCK.lock().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let urls = [down_url(), down_url(), down_url()];
    let service = SocialService::start(
        config(&dir, urls.iter().map(|u| entry(u, true, true)).collect()),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    let before = service.snapshot().await;
    let started = Instant::now();
    assert_eq!(
        service.sync().await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "Fetches must run concurrently within their timeout"
    );
    assert_eq!(service.snapshot().await, before);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    service.shutdown().await;
}

#[tokio::test]
async fn mixed_relays_report_failure_and_discovery_receives_publication() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let discovery = Fixture::new().await;
    let replacement = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    fixture
        .publish(&follows(&keys, nosblox_social::util::unix_now(), &[]))
        .await;
    let down = down_url();
    let mut config = config(
        &dir,
        vec![entry(&fixture.url, true, true), entry(&down, true, true)],
    );
    config.discovery_relays = vec![format!("{}/", discovery.url)];
    let service = SocialService::start(config, LoadedIdentity::Local(keys.clone()))
        .await
        .unwrap();
    let report = service.sync().await.unwrap();
    assert_eq!(report.answered.len(), 2);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].url, down);
    let report = service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap();
    assert_eq!(report.accepted_by.len(), 2);
    assert_eq!(report.rejected_by.len(), 1);
    assert_eq!(report.rejected_by[0].url, down);
    assert!(
        discovery
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .is_some()
    );
    service
        .set_relays(vec![entry(&replacement.url, true, true)])
        .await
        .unwrap();
    let synced = service.sync().await.unwrap();
    assert!(synced.failed.is_empty());
    let mut expected = vec![replacement.url.clone(), discovery.url.clone()];
    expected.sort();
    assert_eq!(synced.answered, expected);
    service.shutdown().await;
    fixture.shutdown().await;
    discovery.shutdown().await;
    replacement.shutdown().await;
}

#[tokio::test]
async fn profile_fetch_chunks_all_contacts_and_sync_prunes_external_unfollows() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let time = nosblox_social::util::unix_now();
    let contacts: Vec<_> = (0..=nosblox_social::PROFILE_FETCH_CHUNK)
        .map(|_| Keys::generate())
        .collect();
    for (i, contact) in contacts.iter().enumerate() {
        assert!(
            fixture
                .relay
                .add_event(event(
                    contact,
                    Kind::Metadata,
                    time,
                    &serde_json::json!({"name": format!("Friend {i}")}).to_string(),
                    vec![]
                ))
                .await
                .unwrap()
                .is_success()
        );
    }
    fixture
        .publish(&follows(
            &keys,
            time,
            &contacts.iter().map(Keys::public_key).collect::<Vec<_>>(),
        ))
        .await;
    let service = fixture.service(&dir, &keys).await;
    let report = service.sync().await.unwrap();
    assert_eq!(report.snapshot.contacts.len(), contacts.len());
    for (i, contact) in report.snapshot.contacts.iter().enumerate() {
        assert_eq!(
            contact.profile.as_ref().unwrap().name,
            Some(format!("Friend {i}"))
        );
    }
    fixture.publish(&follows(&keys, time + 1, &[])).await;
    assert!(service.sync().await.unwrap().snapshot.contacts.is_empty());
    assert!(
        SnapshotStore::new(&dir.0)
            .load(&keys.public_key())
            .unwrap()
            .profiles
            .is_empty()
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn relay_rejection_is_reported_alongside_success() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::new().await;
    let rejecting = LocalRelay::builder()
        .blacklist_kinds(&[Kind::ContactList])
        .build();
    rejecting.run().await.unwrap();
    let rejecting_url = rejecting
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_string();
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = SocialService::start(
        config(
            &dir,
            vec![
                entry(&fixture.url, true, true),
                entry(&rejecting_url, true, true),
            ],
        ),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    let report = service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![fixture.url.clone()]);
    assert_eq!(report.rejected_by.len(), 1);
    assert_eq!(report.rejected_by[0].url, rejecting_url);
    assert!(report.rejected_by[0].error.contains("blocked"));
    service.shutdown().await;
    fixture.shutdown().await;
    rejecting.shutdown();
}

#[tokio::test]
async fn follows_query_write_and_discovery_relays_and_serialize_mutations() {
    let _guard = TEST_LOCK.lock().await;
    let read = Fixture::new().await;
    let write = Fixture::new().await;
    let discovery = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let a = Keys::generate().public_key();
    let b = Keys::generate().public_key();
    let c = Keys::generate().public_key();
    let d = Keys::generate().public_key();
    let time = nosblox_social::util::unix_now();
    write.publish(&follows(&keys, time, &[a])).await;
    discovery.publish(&follows(&keys, time + 1, &[b])).await;
    let mut cfg = config(
        &dir,
        vec![
            entry(&read.url, true, false),
            entry(&write.url, false, true),
        ],
    );
    cfg.discovery_relays = vec![discovery.url.clone()];
    let service = SocialService::start(cfg, LoadedIdentity::Local(keys))
        .await
        .unwrap();
    let c_hex = c.to_hex();
    let d_hex = d.to_hex();
    let (first, second) = tokio::join!(service.follow(&c_hex, None), service.follow(&d_hex, None));
    first.unwrap();
    second.unwrap();
    let got = service
        .snapshot()
        .await
        .contacts
        .into_iter()
        .map(|c| c.pubkey)
        .collect::<Vec<_>>();
    assert_eq!(got[0], b.to_hex());
    assert_eq!(got.len(), 3);
    assert!(got.contains(&c.to_hex()) && got.contains(&d.to_hex()));
    service.shutdown().await;
    read.shutdown().await;
    write.shutdown().await;
    discovery.shutdown().await;
}

#[tokio::test]
async fn profile_base_unreachable_keeps_state_and_relative_directory_is_rejected() {
    let _guard = TEST_LOCK.lock().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let mut cfg = config(&dir, vec![entry(&down_url(), true, true)]);
    cfg.data_dir = PathBuf::from("relative-social");
    let error = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::Io);
    let service = SocialService::start(
        config(&dir, vec![entry(&down_url(), true, true)]),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    assert_eq!(
        service
            .update_profile(ProfileEdit {
                name: Some("Name".into()),
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code,
        ErrorCode::RelayUnreachable
    );
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    service.shutdown().await;
}

const REGRESSION_TIMEOUT: Duration = Duration::from_millis(250);

fn regression_config(dir: &TempDir, relays: Vec<RelayEntry>) -> SocialConfig {
    let mut config = config(dir, relays);
    config.timeout = REGRESSION_TIMEOUT;
    config
}

async fn slow_relay() -> MockRelay {
    MockRelay::run_with_opts(LocalRelayTestOptions {
        unresponsive_connection: Some(REGRESSION_TIMEOUT * 3),
        send_random_events: false,
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn slow_only_relay_cannot_confirm_sync_follows_or_profile() {
    let _guard = TEST_LOCK.lock().await;
    let slow = slow_relay().await;
    let url = slow
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_string();
    let keys = Keys::generate();
    for operation in 0..3 {
        let dir = TempDir::new();
        let service = SocialService::start(
            regression_config(&dir, vec![entry(&url, true, true)]),
            LoadedIdentity::Local(keys.clone()),
        )
        .await
        .unwrap();
        let before = service.snapshot().await;
        let error = match operation {
            0 => service.sync().await.unwrap_err(),
            1 => service
                .follow(&Keys::generate().public_key().to_hex(), None)
                .await
                .unwrap_err(),
            _ => service
                .update_profile(ProfileEdit {
                    name: Some("Changed".into()),
                    ..Default::default()
                })
                .await
                .unwrap_err(),
        };
        assert_eq!(
            error.code,
            if operation == 1 {
                ErrorCode::FollowsUnknown
            } else {
                ErrorCode::RelayUnreachable
            }
        );
        assert_eq!(service.snapshot().await, before);
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        service.shutdown().await;
    }
    let probe = Client::default();
    probe.add_relay(url.as_str()).and_connect().await.unwrap();
    probe.connect().and_wait(Duration::from_secs(2)).await;
    let relay = probe.relay(url.as_str()).await.unwrap().unwrap();
    assert!(relay.status().is_connected());
    let events = tokio::time::timeout(TIMEOUT, async {
        relay
            .fetch_events(Filter::new().author(keys.public_key()))
            .await
    })
    .await
    .unwrap()
    .unwrap();
    assert!(events.is_empty());
    probe.shutdown().await;
    slow.shutdown();
}

#[tokio::test]
async fn slow_and_healthy_empty_relays_cannot_confirm_an_empty_base() {
    let _guard = TEST_LOCK.lock().await;
    let slow = slow_relay().await;
    let url = slow
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_string();
    let healthy = Fixture::new().await;
    for kind in [Kind::ContactList, Kind::Metadata] {
        let dir = TempDir::new();
        let keys = Keys::generate();
        let service = SocialService::start(
            regression_config(
                &dir,
                vec![entry(&url, true, true), entry(&healthy.url, true, true)],
            ),
            LoadedIdentity::Local(keys.clone()),
        )
        .await
        .unwrap();
        let before = service.snapshot().await;
        let error = if kind == Kind::ContactList {
            service
                .follow(&Keys::generate().public_key().to_hex(), None)
                .await
                .unwrap_err()
        } else {
            service
                .update_profile(ProfileEdit {
                    name: Some("Changed".into()),
                    ..Default::default()
                })
                .await
                .unwrap_err()
        };
        assert_eq!(
            error.code,
            if kind == Kind::ContactList {
                ErrorCode::FollowsUnknown
            } else {
                ErrorCode::RelayUnreachable
            }
        );
        assert_eq!(service.snapshot().await, before);
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        assert!(healthy.newest(keys.public_key(), kind).await.is_none());
        service.shutdown().await;
    }
    healthy.shutdown().await;
    slow.shutdown();
}

#[tokio::test]
async fn every_relay_answering_empty_allows_a_new_account_to_follow() {
    let _guard = TEST_LOCK.lock().await;
    let first = Fixture::new().await;
    let second = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let target = Keys::generate().public_key();
    let service = SocialService::start(
        config(
            &dir,
            vec![
                entry(&first.url, true, true),
                entry(&second.url, true, true),
            ],
        ),
        LoadedIdentity::Local(keys.clone()),
    )
    .await
    .unwrap();
    let report = service.follow(&target.to_hex(), None).await.unwrap();
    assert_eq!(report.accepted_by.len(), 2);
    assert!(report.rejected_by.is_empty());
    assert_eq!(report.snapshot.contacts.len(), 1);
    assert_eq!(report.snapshot.contacts[0].pubkey, target.to_hex());
    assert!(
        first
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .is_some()
    );
    assert!(
        second
            .newest(keys.public_key(), Kind::ContactList)
            .await
            .is_some()
    );
    service.shutdown().await;
    first.shutdown().await;
    second.shutdown().await;
}

#[tokio::test]
async fn newer_rejected_owner_events_block_cached_and_empty_bases() {
    let _guard = TEST_LOCK.lock().await;
    // Each oversized contact list is over 1 MiB. Its rejection must come from
    // the owner-event checks, not a throughput-dependent request timeout.
    let timeout = Duration::from_secs(30);
    let fixture = Fixture::with_relay(
        LocalRelay::builder()
            .max_event_size(nosblox_social::MAX_CONTACTS_EVENT_BYTES * 2)
            .build(),
    )
    .await;
    for kind in [Kind::ContactList, Kind::Metadata] {
        for cached in [true, false] {
            let dir = TempDir::new();
            let keys = Keys::generate();
            let old = event(&keys, kind, 1, "{}", vec![]);
            if cached {
                let mut state = StoredSocial::empty(&keys.public_key());
                assert!(state.offer(&old));
                SnapshotStore::new(&dir.0).save(&state).unwrap();
            }
            let limit = if kind == Kind::ContactList {
                nosblox_social::MAX_CONTACTS_EVENT_BYTES
            } else {
                nosblox_social::MAX_METADATA_EVENT_BYTES
            };
            let rejected = event(&keys, kind, 2, &"x".repeat(limit), vec![]);
            fixture.publish_with_timeout(&rejected, timeout).await;
            let mut cfg = fixture.config(&dir);
            cfg.timeout = timeout;
            let service = SocialService::start(cfg, LoadedIdentity::Local(keys.clone()))
                .await
                .unwrap();
            let before = service.snapshot().await;
            let saved = fs::read(dir.0.join(SNAPSHOT_FILE)).ok();
            let started = Instant::now();
            let error = if kind == Kind::ContactList {
                service
                    .follow(&Keys::generate().public_key().to_hex(), None)
                    .await
                    .unwrap_err()
            } else {
                service
                    .update_profile(ProfileEdit {
                        name: Some("Changed".into()),
                        ..Default::default()
                    })
                    .await
                    .unwrap_err()
            };
            let elapsed = started.elapsed();
            assert!(
                elapsed < timeout / 2,
                "expected owner-event rejection before the {timeout:?} timeout; operation took {elapsed:?}"
            );
            assert_eq!(
                error.code,
                if kind == Kind::ContactList {
                    ErrorCode::FollowsUnknown
                } else {
                    ErrorCode::RelayUnreachable
                }
            );
            assert_eq!(service.snapshot().await, before);
            assert_eq!(fs::read(dir.0.join(SNAPSHOT_FILE)).ok(), saved);
            assert_eq!(
                fixture
                    .newest_with_timeout(keys.public_key(), kind, timeout)
                    .await
                    .unwrap()
                    .id,
                rejected.id
            );
            service.shutdown().await;
        }
    }
    fixture.shutdown().await;
}

#[tokio::test]
async fn set_relays_recovers_from_dead_old_relays_and_fetches_the_new_base() {
    let _guard = TEST_LOCK.lock().await;
    let healthy = Fixture::new().await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let time = nosblox_social::util::unix_now() + 100;
    healthy
        .publish(&event(
            &keys,
            Kind::RelayList,
            time,
            "keep content",
            vec![tag(&["r", &healthy.url]), tag(&["t", "replace every tag"])],
        ))
        .await;
    let old = [down_url(), down_url()];
    let service = SocialService::start(
        regression_config(&dir, old.iter().map(|url| entry(url, true, true)).collect()),
        LoadedIdentity::Local(keys.clone()),
    )
    .await
    .unwrap();
    let report = service
        .set_relays(vec![entry(&healthy.url, true, true)])
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![healthy.url.clone()]);
    assert_eq!(
        report.rejected_by.len(),
        old.iter().collect::<std::collections::BTreeSet<_>>().len()
    );
    assert_eq!(
        report.snapshot.relays,
        vec![entry(&healthy.url, true, true)]
    );
    let newest = healthy
        .newest(keys.public_key(), Kind::RelayList)
        .await
        .unwrap();
    assert_eq!(newest.content, "keep content");
    assert_eq!(newest.created_at.as_secs(), time + 1);
    assert_eq!(
        newest.tags.iter().cloned().collect::<Vec<_>>(),
        vec![tag(&["r", &healthy.url])]
    );
    service.shutdown().await;
    healthy.shutdown().await;
}

#[derive(Debug)]
struct DelayedQuery(Duration);

#[derive(Debug, Clone)]
struct PausedQuery {
    reached: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    paused: Arc<std::sync::atomic::AtomicBool>,
}

impl QueryPolicy for PausedQuery {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.paused.load(Ordering::SeqCst) {
                self.reached.notify_one();
                let _ = tokio::time::timeout(TIMEOUT * 3, self.release.notified()).await;
            }
            QueryPolicyResult::Accept
        })
    }
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_sync_reconciles_committed_relays_before_next_fetch() {
    let _guard = TEST_LOCK.lock().await;
    let original = Fixture::new().await;
    let pause = PausedQuery {
        reached: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
        paused: Arc::new(std::sync::atomic::AtomicBool::new(true)),
    };
    let replacement = LocalRelay::builder().query_policy(pause.clone()).build();
    replacement.run().await.unwrap();
    let replacement_url = replacement
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let owner = Keys::generate();
    let now = nosblox_social::util::unix_now();
    original
        .publish(&follows(&owner, now, &[Keys::generate().public_key()]))
        .await;
    original
        .publish(&event(
            &owner,
            Kind::RelayList,
            now,
            "",
            vec![tag(&["r", &replacement_url])],
        ))
        .await;
    let dir = TempDir::new();
    let service = original.service(&dir, &owner).await;
    let before = service.snapshot().await;
    let mut syncing = Box::pin(service.sync());
    tokio::time::timeout(TIMEOUT * 3, async {
        tokio::select! {
            result = &mut syncing => panic!("Sync finished before the staged profile fetch: {result:?}"),
            _ = pause.reached.notified() => {}
        }
    }).await.expect("The staged relay must receive the profile fetch.");
    // The scope restores A's policy on cancellation, but the SDK still holds B.
    drop(syncing);
    assert_eq!(service.snapshot().await, before);
    assert_eq!(
        service.pool_urls().await.unwrap(),
        [replacement_url.clone()].into_iter().collect()
    );
    pause.paused.store(false, Ordering::SeqCst);
    pause.release.notify_waiters();
    assert_eq!(
        service.sync().await.unwrap().answered,
        std::slice::from_ref(&original.url)
    );
    assert_eq!(
        service.pool_urls().await.unwrap(),
        [replacement_url].into_iter().collect()
    );
    service.shutdown().await;
    original.shutdown().await;
    replacement.shutdown();
}

impl QueryPolicy for DelayedQuery {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            tokio::time::sleep(self.0).await;
            QueryPolicyResult::Accept
        })
    }
}

#[tokio::test]
async fn connected_relay_without_eose_cannot_confirm_sync_follows_or_profile() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(DelayedQuery(REGRESSION_TIMEOUT * 3))
            .build(),
    )
    .await;
    for operation in 0..3 {
        let dir = TempDir::new();
        let keys = Keys::generate();
        let service = SocialService::start(
            regression_config(&dir, vec![entry(&fixture.url, true, true)]),
            LoadedIdentity::Local(keys.clone()),
        )
        .await
        .unwrap();
        let before = service.snapshot().await;
        let error = match operation {
            0 => service.sync().await.unwrap_err(),
            1 => service
                .follow(&Keys::generate().public_key().to_hex(), None)
                .await
                .unwrap_err(),
            _ => service
                .update_profile(ProfileEdit {
                    name: Some("Changed".into()),
                    ..Default::default()
                })
                .await
                .unwrap_err(),
        };
        assert_eq!(
            error.code,
            if operation == 1 {
                ErrorCode::FollowsUnknown
            } else {
                ErrorCode::RelayUnreachable
            }
        );
        assert_eq!(service.snapshot().await, before);
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        service.shutdown().await;
        assert!(
            fixture
                .newest(keys.public_key(), Kind::ContactList)
                .await
                .is_none()
        );
        assert!(
            fixture
                .newest(keys.public_key(), Kind::Metadata)
                .await
                .is_none()
        );
    }
    fixture.shutdown().await;
}

#[tokio::test]
async fn disconnected_relay_before_eose_is_not_an_answer() {
    let _guard = TEST_LOCK.lock().await;
    let fixture = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(DelayedQuery(REGRESSION_TIMEOUT * 3))
            .build(),
    )
    .await;
    let dir = TempDir::new();
    let keys = Keys::generate();
    let service = SocialService::start(
        regression_config(&dir, vec![entry(&fixture.url, true, true)]),
        LoadedIdentity::Local(keys),
    )
    .await
    .unwrap();
    let (result, _) = tokio::join!(service.sync(), async {
        tokio::time::sleep(REGRESSION_TIMEOUT / 2).await;
        fixture.relay.shutdown();
    });
    assert_eq!(result.unwrap_err().code, ErrorCode::RelayUnreachable);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    service.shutdown().await;
    fixture.shutdown().await;
}
