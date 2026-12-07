//! S7.1b: real LocalRelays behind connection-counting loopback proxies.
//! Fixture seeding uses add_event directly, so every counted connection,
//! REQ and EVENT belongs to the signaling service under test.

use nosblox_social::relays::validate_relay_entry;
use nosblox_social::signal::{PresenceState, ReceivedInviteState, SignalMessage, seal};
use nosblox_social::{ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr_sdk::local_relay::{
    LocalRelay, QueryPolicy, QueryPolicyResult, WritePolicy, WritePolicyResult,
};
use serde::Deserialize;
use std::collections::HashSet;
use std::error::Error as _;
use std::fs;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

const TIMEOUT: Duration = Duration::from_secs(2);
// SDK 0.45.4 defaults to a 10-second retry with adaptive delay and jitter.
// No service config exposes that setting; observe beyond three base delays.
const RETRY_OBSERVATION: Duration = Duration::from_secs(35);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-signal-private-{}-{}",
            std::process::id(),
            nosblox_social::signal::new_id()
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

#[derive(Debug, Clone, Default)]
struct Traffic {
    connections: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    client_bytes: Arc<AtomicUsize>,
    queries: Arc<Mutex<Vec<Filter>>>,
    events: Arc<Mutex<Vec<Event>>>,
    /// Milliseconds this relay waits before it answers an EVENT (a slow relay).
    write_delay_ms: Arc<AtomicUsize>,
}

impl Traffic {
    fn counts(&self) -> (usize, usize, usize) {
        (
            self.connections.load(Ordering::SeqCst),
            self.queries.lock().unwrap().len(),
            self.events.lock().unwrap().len(),
        )
    }

    fn assert_uncontacted(&self) {
        assert_eq!(self.counts(), (0, 0, 0));
        assert_eq!(self.active.load(Ordering::SeqCst), 0);
    }

    fn lookup_queries(&self) -> usize {
        self.queries
            .lock()
            .unwrap()
            .iter()
            .filter(|query| {
                query.kinds.as_ref().is_some_and(|kinds| {
                    kinds.contains(&Kind::InboxRelays) || kinds.contains(&Kind::RelayList)
                })
            })
            .count()
    }

    fn assert_deliveries(&self, recipient: PublicKey, count: usize) {
        let events = self.events.lock().unwrap();
        assert_eq!(events.len(), count);
        for event in events.iter() {
            assert_eq!(event.tags.public_keys().collect::<Vec<_>>(), [recipient]);
        }
    }

    async fn wait_disconnected(&self) {
        tokio::time::timeout(TIMEOUT, async {
            while self.active.load(Ordering::SeqCst) != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("Removed relays must close their connections.");
    }
}

impl QueryPolicy for Traffic {
    fn admit_query<'a>(
        &'a self,
        query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            self.queries.lock().unwrap().push(query.clone());
            QueryPolicyResult::Accept
        })
    }
}

impl WritePolicy for Traffic {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            self.events.lock().unwrap().push(event.clone());
            let delay = self.write_delay_ms.load(Ordering::SeqCst) as u64;
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            WritePolicyResult::Accept
        })
    }
}

struct ActiveConnection(Arc<AtomicUsize>);

impl Drop for ActiveConnection {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

// Count all client traffic, including WebSocket ping/close/control frames.
struct CountedConnection {
    socket: TcpStream,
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

struct ObservedRelay {
    relay: LocalRelay,
    url: String,
    traffic: Traffic,
    task: JoinHandle<()>,
}

impl ObservedRelay {
    async fn new() -> Self {
        Self::at(None).await
    }

    async fn at(address: Option<SocketAddr>) -> Self {
        let listener = TcpListener::bind(address.unwrap_or_else(|| ([127, 0, 0, 1], 0).into()))
            .await
            .unwrap();
        let traffic = Traffic::default();
        // The SDK probes and releases a port before binding. Rebuild the relay
        // on a collision because it caches the failed address.
        let mut retries = 0;
        let relay = loop {
            let relay = LocalRelay::builder()
                .query_policy(traffic.clone())
                .write_policy(traffic.clone())
                .build();
            match relay.run().await {
                Ok(()) => break relay,
                Err(error)
                    if retries < 15
                        && error
                            .source()
                            .and_then(|source| source.downcast_ref::<io::Error>())
                            .is_some_and(|source| source.kind() == io::ErrorKind::AddrInUse) =>
                {
                    retries += 1;
                }
                Err(error) => panic!("LocalRelay did not start: {error}"),
            }
        };
        let target = relay.url().await.to_string();
        let target = target
            .trim_start_matches("ws://")
            .trim_end_matches('/')
            .to_owned();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let observed = traffic.clone();
        let task = tokio::spawn(async move {
            let mut sessions = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((downstream, _)) = accepted else { break };
                        observed.connections.fetch_add(1, Ordering::SeqCst);
                        observed.active.fetch_add(1, Ordering::SeqCst);
                        let active = ActiveConnection(observed.active.clone());
                        let mut downstream = CountedConnection {
                            socket: downstream,
                            client_bytes: observed.client_bytes.clone(),
                        };
                        let target = target.clone();
                        sessions.spawn(async move {
                            let _active = active;
                            if let Ok(mut upstream) = TcpStream::connect(target).await {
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
            traffic,
            task,
        }
    }

    async fn seed(&self, event: Event) {
        assert!(self.relay.add_event(event).await.unwrap().is_success());
    }
}

impl Drop for ObservedRelay {
    fn drop(&mut self) {
        self.task.abort();
        self.relay.shutdown();
    }
}

fn entry(relay: &ObservedRelay, private: bool, read: bool, write: bool) -> RelayEntry {
    RelayEntry {
        private,
        ..RelayEntry::public(&relay.url, read, write)
    }
}

fn config(dir: &TempDir, discovery: &[&ObservedRelay]) -> SignalConfig {
    SignalConfig {
        data_dir: dir.0.clone(),
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        discovery_relays: discovery.iter().map(|relay| relay.url.clone()).collect(),
    }
}

async fn start(
    dir: &TempDir,
    owner: &Keys,
    peer: &Keys,
    relays: Vec<RelayEntry>,
    discovery: &[&ObservedRelay],
) -> SignalService {
    SignalService::start(
        config(dir, discovery),
        LoadedIdentity::Local(owner.clone()),
        relays,
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap()
}

fn inbox_event(recipient: &Keys, kind: Kind, urls: &[&str]) -> Event {
    let tags = urls.iter().map(|url| {
        if kind == Kind::InboxRelays {
            Tag::parse(["relay", url]).unwrap()
        } else {
            Tag::parse(["r", url, "read"]).unwrap()
        }
    });
    EventBuilder::new(kind, "")
        .tags(tags)
        .finalize(recipient)
        .unwrap()
}

fn presence() -> SignalMessage {
    let now = nosblox_social::util::unix_now();
    SignalMessage::Presence {
        v: 1,
        id: nosblox_social::signal::new_id(),
        sent_at: now,
        expires_at: now + 600,
        state: PresenceState::Online,
        package_id: None,
        package_title: None,
    }
}

async fn invite(service: &SignalService, peer: &Keys) -> String {
    service
        .invite(
            &peer.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            86400,
        )
        .await
        .unwrap()
        .0
        .invite_id
}

#[tokio::test(flavor = "current_thread")]
async fn private_switch_closes_established_public_socket_before_return() {
    let public = ObservedRelay::new().await;
    let private = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![entry(&public, false, true, true)],
        &[],
    )
    .await;
    let first = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(first.accepted_by, std::slice::from_ref(&public.url));
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(public.traffic.active.load(Ordering::SeqCst), 1);
    let counts = public.traffic.counts();
    service
        .set_relays(vec![entry(&private, true, true, true)])
        .await
        .unwrap();
    let bytes = public.traffic.client_bytes.load(Ordering::SeqCst);
    // Allow only the loopback peer's EOF observation, bounded to 100 ms.
    let deadline = Instant::now() + Duration::from_millis(100);
    while public.traffic.active.load(Ordering::SeqCst) != 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(public.traffic.active.load(Ordering::SeqCst), 0);
    assert_eq!(public.traffic.client_bytes.load(Ordering::SeqCst), bytes);
    assert_eq!(public.traffic.counts(), counts);
    let sent = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(sent.inbox_source, "private");
    assert_eq!(sent.accepted_by, std::slice::from_ref(&private.url));
    assert_eq!(
        service.sync_inbox().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    assert_eq!(public.traffic.active.load(Ordering::SeqCst), 0);
    assert_eq!(public.traffic.client_bytes.load(Ordering::SeqCst), bytes);
    assert_eq!(public.traffic.counts(), counts);
    service.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn immediate_private_switch_blocks_removed_public_workers_past_retries() {
    let public = ObservedRelay::new().await;
    let private = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![entry(&public, false, true, true)],
        &[],
    )
    .await;
    // Deliberately no yield between start and the mode change: the removed
    // worker may not have reached its first transport connect yet.
    service
        .set_relays(vec![entry(&private, true, true, true)])
        .await
        .unwrap();
    public.traffic.assert_uncontacted();
    tokio::time::sleep(RETRY_OBSERVATION).await;
    public.traffic.assert_uncontacted();
    let sent = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(sent.inbox_source, "private");
    assert_eq!(sent.accepted_by, std::slice::from_ref(&private.url));
    public.traffic.assert_uncontacted();

    service
        .set_relays(vec![entry(&public, false, true, true)])
        .await
        .unwrap();
    let sent = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(sent.inbox_source, "fallback");
    assert_eq!(sent.accepted_by, std::slice::from_ref(&public.url));
    assert!(public.traffic.counts().0 > 0);
    service.shutdown().await;
}

#[tokio::test(flavor = "current_thread")]
async fn initially_unreachable_public_relay_stays_blocked_when_it_comes_online() {
    let private = ObservedRelay::new().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let public_url = format!("ws://{address}");
    let owner = Keys::generate();
    let peer = Keys::generate();
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![RelayEntry::public(&public_url, true, true)],
        &[],
    )
    .await;
    // Let the unreachable attempt enter the SDK retry path before switching.
    tokio::time::sleep(TIMEOUT + Duration::from_millis(100)).await;
    service
        .set_relays(vec![entry(&private, true, true, true)])
        .await
        .unwrap();
    let public = ObservedRelay::at(Some(address)).await;
    assert_eq!(public.url, public_url);
    tokio::time::sleep(RETRY_OBSERVATION).await;
    public.traffic.assert_uncontacted();
    let sent = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(sent.inbox_source, "private");
    public.traffic.assert_uncontacted();
    service
        .set_relays(vec![entry(&public, false, true, true)])
        .await
        .unwrap();
    service.send(&peer.public_key(), presence()).await.unwrap();
    assert!(public.traffic.counts().0 > 0);
    service.shutdown().await;
}

#[tokio::test]
async fn private_only_start_never_connects_discovery_or_recipient_inbox() {
    let private = ObservedRelay::new().await;
    let public = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    public
        .seed(inbox_event(&peer, Kind::InboxRelays, &[&recipient.url]))
        .await;
    public
        .seed(inbox_event(&peer, Kind::RelayList, &[&recipient.url]))
        .await;
    let owner_dir = TempDir::new();
    let peer_dir = TempDir::new();
    let host = start(
        &owner_dir,
        &owner,
        &peer,
        vec![entry(&private, true, true, true)],
        &[&public],
    )
    .await;
    let guest = start(
        &peer_dir,
        &peer,
        &owner,
        vec![entry(&private, true, true, true)],
        &[&public],
    )
    .await;
    public.traffic.assert_uncontacted();
    recipient.traffic.assert_uncontacted();

    let id = invite(&host, &peer).await;
    let sent = host.sent();
    assert_eq!(sent[0].report.inbox_source, "private");
    assert_eq!(
        sent[0].report.accepted_by,
        std::slice::from_ref(&private.url)
    );
    let report = host.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(report.inbox_source, "private");
    assert_eq!(report.accepted_by, std::slice::from_ref(&private.url));
    assert!(report.rejected_by.is_empty());
    assert_eq!(
        host.sync_inbox().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    let received = guest.sync_inbox().await.unwrap();
    assert_eq!(received.answered, std::slice::from_ref(&private.url));
    assert_eq!(received.flow_applied, 1);
    assert_eq!(guest.invites().received.len(), 1);
    assert_eq!(guest.invites().received[0].invite_id, id);
    assert_eq!(guest.invites().received[0].host, owner.public_key());
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Pending
    );
    assert_eq!(private.traffic.lookup_queries(), 0);
    assert_eq!(private.traffic.counts().0, 2);
    assert!(private.traffic.counts().1 >= 2);
    private.traffic.assert_deliveries(peer.public_key(), 2);
    assert_eq!(
        private.traffic.events.lock().unwrap()[0].kind,
        Kind::GiftWrap
    );
    assert_eq!(
        private.traffic.events.lock().unwrap()[1].kind,
        Kind::Custom(21059)
    );
    assert_eq!(host.sent().len(), 1); // Only the invite is persisted.
    host.shutdown().await;
    guest.shutdown().await;
    private.traffic.wait_disconnected().await;
    public.traffic.assert_uncontacted();
    recipient.traffic.assert_uncontacted();
    // Reports with the "private" source survive a restart.
    let sent = host.sent();
    let restarted = start(
        &owner_dir,
        &owner,
        &peer,
        vec![entry(&private, true, true, true)],
        &[&public],
    )
    .await;
    assert_eq!(restarted.sent(), sent);
    restarted.shutdown().await;
    public.traffic.assert_uncontacted();
}

#[tokio::test]
async fn set_relays_removes_public_pool_and_restores_s2_when_leaving_private_only() {
    let private = ObservedRelay::new().await;
    let public = ObservedRelay::new().await;
    let discovery = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    discovery
        .seed(inbox_event(&peer, Kind::InboxRelays, &[&recipient.url]))
        .await;
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![entry(&public, false, true, true)],
        &[&discovery],
    )
    .await;
    let first = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(first.inbox_source, "nip17");
    assert_eq!(first.accepted_by, std::slice::from_ref(&recipient.url));
    assert!(public.traffic.counts().0 > 0);
    assert!(discovery.traffic.lookup_queries() > 0);

    service
        .set_relays(vec![entry(&private, true, true, true)])
        .await
        .unwrap();
    for relay in [&public, &discovery, &recipient] {
        relay.traffic.wait_disconnected().await;
    }
    let public_before = public.traffic.counts();
    let discovery_before = discovery.traffic.counts();
    let recipient_before = recipient.traffic.counts();
    let report = service
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap()
        .recipients
        .remove(0);
    assert_eq!(report.inbox_source, "private");
    assert_eq!(report.accepted_by, std::slice::from_ref(&private.url));
    assert_eq!(
        service.sync_inbox().await.unwrap().answered,
        std::slice::from_ref(&private.url)
    );
    assert_eq!(public.traffic.counts(), public_before);
    assert_eq!(discovery.traffic.counts(), discovery_before);
    assert_eq!(recipient.traffic.counts(), recipient_before);
    assert_eq!(private.traffic.lookup_queries(), 0);

    service
        .set_relays(vec![entry(&public, false, true, true)])
        .await
        .unwrap();
    private.traffic.wait_disconnected().await;
    let private_before = private.traffic.counts();
    let report = service.send(&peer.public_key(), presence()).await.unwrap();
    assert_eq!(report.inbox_source, "nip17");
    assert_eq!(report.accepted_by, std::slice::from_ref(&recipient.url));
    assert!(discovery.traffic.counts().0 > discovery_before.0);
    assert!(discovery.traffic.counts().1 > discovery_before.1);
    assert!(recipient.traffic.counts().0 > recipient_before.0);
    assert_eq!(private.traffic.counts(), private_before);
    service.shutdown().await;
}

#[tokio::test]
async fn mixed_mode_unions_private_writes_and_syncs_all_read_relays() {
    let private_write = ObservedRelay::new().await;
    let private_read = ObservedRelay::new().await;
    let public = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    public
        .seed(inbox_event(
            &peer,
            Kind::InboxRelays,
            &[&recipient.url, &recipient.url],
        ))
        .await;
    public
        .seed(inbox_event(&peer, Kind::RelayList, &[&public.url]))
        .await;
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![
            entry(&public, false, true, true),
            entry(&private_write, true, false, true),
            entry(&private_write, true, false, true),
            entry(&private_read, true, true, false),
        ],
        &[&public],
    )
    .await;
    let id = invite(&service, &peer).await;
    let report = &service.sent()[0].report;
    assert_eq!(report.inbox_source, "nip17");
    let mut expected = vec![recipient.url.clone(), private_write.url.clone()];
    expected.sort();
    assert_eq!(report.accepted_by, expected);
    private_write
        .traffic
        .assert_deliveries(peer.public_key(), 1);
    recipient.traffic.assert_deliveries(peer.public_key(), 1);
    assert_eq!(
        private_write.traffic.events.lock().unwrap()[0].kind,
        Kind::GiftWrap
    );
    assert_eq!(
        recipient.traffic.events.lock().unwrap()[0].kind,
        Kind::GiftWrap
    );
    assert!(public.traffic.events.lock().unwrap().is_empty());
    assert!(private_read.traffic.events.lock().unwrap().is_empty());

    // This invite exists only at the private read relay. It is not the sent invite.
    let now = nosblox_social::util::unix_now();
    let incoming = SignalMessage::Invite {
        v: 1,
        id: "11111111111111111111111111111111".into(),
        sent_at: now,
        expires_at: now + 86400,
        invite_id: "22222222222222222222222222222222".into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: None,
    };
    private_read
        .seed(seal(&peer, &owner.public_key(), &incoming).unwrap())
        .await;
    let public_queries = public.traffic.counts().1;
    let read_queries = private_read.traffic.counts().1;
    let write_queries = private_write.traffic.counts().1;
    let synced = service.sync_inbox().await.unwrap();
    let mut expected = vec![public.url.clone(), private_read.url.clone()];
    expected.sort();
    assert_eq!(synced.answered, expected);
    assert_eq!(synced.accepted, 1);
    assert_eq!(synced.flow_applied, 1);
    assert_eq!(
        service.invites().received[0].invite_id,
        "22222222222222222222222222222222"
    );
    assert_ne!(service.invites().received[0].invite_id, id);
    assert!(public.traffic.counts().1 > public_queries);
    assert!(private_read.traffic.counts().1 > read_queries);
    assert_eq!(private_write.traffic.counts().1, write_queries);
    service.shutdown().await;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelayCase {
    url: String,
    private: bool,
    plaintext_confirmed: bool,
    accepted: bool,
}

/// Relay selection for both inbox sources: every private write relay rides along.
/// Invites, not presence: a presence send stops waiting a quarter of the timeout
/// (here 500 ms) after the friend's relay accepts and reports slower relays as not
/// answered, by design (`signal_presence_delivery.rs`). With presence this test
/// once missed a relay under a full parallel `cargo test` (Mac, 2026-11-30), most
/// likely one that was merely slow. One private relay here answers after 800 ms,
/// so a send that cut slow relays short would fail every run, not once in a while.
#[tokio::test]
async fn mixed_nip65_and_fallback_keep_all_nine_private_write_relays() {
    let public = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let mut private = Vec::new();
    for _ in 0..9 {
        private.push(ObservedRelay::new().await);
    }
    private[4]
        .traffic
        .write_delay_ms
        .store(800, Ordering::SeqCst);
    let owner = Keys::generate();
    let nip65_peer = Keys::generate();
    let fallback_peer = Keys::generate();
    public
        .seed(inbox_event(&nip65_peer, Kind::RelayList, &[&recipient.url]))
        .await;
    let dir = TempDir::new();
    let relays = [entry(&public, false, true, false)]
        .into_iter()
        .chain(private.iter().map(|relay| entry(relay, true, false, true)))
        .collect();
    let service = start(&dir, &owner, &nip65_peer, relays, &[&public]).await;
    service
        .set_allowlist(HashSet::from([
            nip65_peer.public_key(),
            fallback_peer.public_key(),
        ]))
        .await;
    let private_urls: Vec<_> = private.iter().map(|relay| relay.url.clone()).collect();
    for (peer, source) in [(&nip65_peer, "nip65"), (&fallback_peer, "fallback")] {
        let (_, report) = service
            .invite(
                &peer.public_key(),
                "skycraft".into(),
                "0.1.2".into(),
                None,
                None,
                86400,
            )
            .await
            .unwrap();
        let mut expected = private_urls.clone();
        if source == "nip65" {
            expected.push(recipient.url.clone());
        }
        expected.sort();
        assert_eq!(report.inbox_source, source, "{report:?}");
        assert_eq!(report.accepted_by, expected, "{source}: {report:?}");
        assert!(report.rejected_by.is_empty(), "{source}: {report:?}");
    }
    for relay in &private {
        assert_eq!(relay.traffic.events.lock().unwrap().len(), 2);
        assert_eq!(relay.traffic.counts().1, 0); // Owner write-only: no inbox lookup/read.
    }
    recipient
        .traffic
        .assert_deliveries(nip65_peer.public_key(), 1);
    assert!(public.traffic.events.lock().unwrap().is_empty());
    service.shutdown().await;
}

/// LX9 regression (2026-11-30): a send's temporary relay is closed at the end of
/// the send. That close is not a dropped connection, so it must not count toward
/// the reconnect back-off: before the fix the third send within 30 s waited 4 s
/// in the transport, its 2 s connect timed out and the friend's own inbox relay
/// was reported as not accepting.
#[tokio::test]
async fn repeated_sends_keep_the_friends_temporary_inbox_relay() {
    let public = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    public
        .seed(inbox_event(&peer, Kind::RelayList, &[&recipient.url]))
        .await;
    let dir = TempDir::new();
    let relays = vec![entry(&public, false, true, false)];
    let service = start(&dir, &owner, &peer, relays, &[&public]).await;
    for send in 1..=4 {
        let started = Instant::now();
        let report = service.send(&peer.public_key(), presence()).await.unwrap();
        let elapsed = started.elapsed();
        assert_eq!(report.inbox_source, "nip65", "send {send}: {report:?}");
        assert_eq!(
            report.accepted_by,
            vec![recipient.url.clone()],
            "send {send}: {report:?}"
        );
        assert!(elapsed < TIMEOUT, "send {send} took {elapsed:?}");
        // One new connection per send: the relay is temporary.
        assert_eq!(recipient.traffic.counts().0, send);
    }
    recipient.traffic.assert_deliveries(peer.public_key(), 4);
    service.shutdown().await;
}

#[tokio::test]
async fn mixed_nip17_union_caps_at_sixteen_without_dropping_private_writes() {
    let public = ObservedRelay::new().await;
    let mut private = Vec::new();
    let mut recipient = Vec::new();
    for _ in 0..9 {
        private.push(ObservedRelay::new().await);
        recipient.push(ObservedRelay::new().await);
    }
    let owner = Keys::generate();
    let peer = Keys::generate();
    let advertised: Vec<_> = recipient.iter().map(|relay| relay.url.as_str()).collect();
    public
        .seed(inbox_event(&peer, Kind::InboxRelays, &advertised))
        .await;
    let dir = TempDir::new();
    let relays = [entry(&public, false, true, false)]
        .into_iter()
        .chain(private.iter().map(|relay| entry(relay, true, false, true)))
        .collect();
    let service = start(&dir, &owner, &peer, relays, &[&public]).await;
    // S2 selects the first eight valid advertised URLs. Nine private write
    // relays leave seven extra slots in S7.1b's sixteen-target union. Our
    // conservative overflow rule keeps the first seven sorted recipient URLs.
    let mut selected: Vec<_> = advertised[..8]
        .iter()
        .map(|url| (*url).to_owned())
        .collect();
    selected.sort();
    selected.truncate(7);
    let report = service.send(&peer.public_key(), presence()).await.unwrap();
    let mut expected = selected.clone();
    expected.extend(private.iter().map(|relay| relay.url.clone()));
    expected.sort();
    assert_eq!(report.inbox_source, "nip17");
    assert_eq!(report.accepted_by, expected);
    assert_eq!(report.accepted_by.len(), 16);
    assert!(report.rejected_by.is_empty());
    for relay in &private {
        relay.traffic.assert_deliveries(peer.public_key(), 1);
        assert_eq!(relay.traffic.counts().1, 0);
    }
    for relay in &recipient {
        if selected.contains(&relay.url) {
            relay.traffic.assert_deliveries(peer.public_key(), 1);
        } else {
            relay.traffic.assert_uncontacted();
        }
    }
    assert!(public.traffic.events.lock().unwrap().is_empty());
    service.shutdown().await;
    // Ephemeral presence reports and messages do not survive a restart.
    let sent = service.sent();
    assert!(sent.is_empty());
    let relays = [entry(&public, false, true, false)]
        .into_iter()
        .chain(private.iter().map(|relay| entry(relay, true, false, true)))
        .collect();
    let restarted = start(&dir, &owner, &peer, relays, &[&public]).await;
    assert_eq!(restarted.sent(), sent);
    restarted.shutdown().await;
}

#[tokio::test]
async fn start_and_set_relays_use_the_social_entry_admission_table() {
    // These cases include LAN addresses, public/DNS addresses, missing consent,
    // invalid syntax and secure entries. Expected admission is fixture data.
    let cases: Vec<RelayCase> =
        serde_json::from_str(include_str!("data/relay_url_cases.json")).unwrap();
    let owner = Keys::generate();
    let dir = TempDir::new();
    let mut cfg = config(&dir, &[]);
    cfg.allow_loopback_ws = false;
    cfg.timeout = Duration::from_millis(10);
    let service = SignalService::start(
        cfg.clone(),
        LoadedIdentity::Local(owner.clone()),
        vec![],
        HashSet::new(),
    )
    .await
    .unwrap();
    for case in cases {
        let relay = RelayEntry {
            // Admission happens before disabled entries are dropped. Test the
            // real start/set boundaries without probing any LAN or live relay.
            url: case.url.clone(),
            read: false,
            write: false,
            private: case.private,
            plaintext_confirmed: case.plaintext_confirmed,
        };
        assert_eq!(
            validate_relay_entry(&relay, false).is_ok(),
            case.accepted,
            "{}",
            case.url
        );
        let fresh_dir = TempDir::new();
        let mut fresh = cfg.clone();
        fresh.data_dir = fresh_dir.0.clone();
        match SignalService::start(
            fresh,
            LoadedIdentity::Local(owner.clone()),
            vec![relay.clone()],
            HashSet::new(),
        )
        .await
        {
            Ok(started) => {
                assert!(case.accepted, "{}", case.url);
                started.shutdown().await;
            }
            Err(error) => {
                assert!(!case.accepted, "{}: {}", case.url, error.code.as_str());
                assert_eq!(error.code, ErrorCode::InvalidRelayUrl);
            }
        }
        let result = service.set_relays(vec![relay]).await;
        assert_eq!(result.is_ok(), case.accepted, "{}", case.url);
        if let Err(error) = result {
            assert_eq!(error.code, ErrorCode::InvalidRelayUrl);
        }
        service.set_relays(vec![]).await.unwrap();
    }
    service.shutdown().await;
}

// S5 uses the same connection-counting LocalRelay fixture as S7.1b, so a
// private-only regression checks connections as well as REQs and EVENTs.
#[tokio::test]
async fn presence_private_only_has_zero_public_discovery_or_recipient_connections() {
    let private = ObservedRelay::new().await;
    let discovery = ObservedRelay::new().await;
    let recipient = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    discovery
        .seed(inbox_event(&peer, Kind::InboxRelays, &[&recipient.url]))
        .await;
    let owner_dir = TempDir::new();
    let peer_dir = TempDir::new();
    let receiver = start(
        &peer_dir,
        &peer,
        &owner,
        vec![entry(&private, true, true, true)],
        &[&discovery],
    )
    .await;
    let sender = start(
        &owner_dir,
        &owner,
        &peer,
        vec![entry(&private, true, true, true)],
        &[&discovery],
    )
    .await;
    receiver.start_presence().await.unwrap();
    tokio::time::timeout(TIMEOUT, async {
        while !private.traffic.queries.lock().unwrap().iter().any(|query| {
            query
                .kinds
                .as_ref()
                .is_some_and(|kinds| kinds.contains(&Kind::Custom(21059)))
        }) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let report = sender
        .send_presence(
            &[peer.public_key()],
            PresenceState::Playing,
            Some("skycraft".into()),
            Some("SkyCraft".into()),
        )
        .await
        .unwrap();
    assert_eq!(report.recipients.len(), 1);
    assert_eq!(
        report.recipients[0].accepted_by,
        std::slice::from_ref(&private.url)
    );
    assert_eq!(report.recipients[0].inbox_source, "private");
    tokio::time::timeout(TIMEOUT, async {
        while receiver
            .presence(nosblox_social::util::unix_now())
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        receiver.presence(nosblox_social::util::unix_now())[0].state,
        nosblox_social::ContactPresenceState::Playing
    );
    assert_eq!(
        private.traffic.events.lock().unwrap()[0].kind,
        Kind::Custom(21059)
    );
    assert_eq!(private.traffic.lookup_queries(), 0);
    let before = private.traffic.counts();
    assert_eq!(
        sender
            .send_presence(&[peer.public_key(); 65], PresenceState::Online, None, None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalInvalid
    );
    assert_eq!(
        sender
            .send_presence(
                &[Keys::generate().public_key()],
                PresenceState::Online,
                None,
                None
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    assert_eq!(private.traffic.counts(), before);
    discovery.traffic.assert_uncontacted();
    recipient.traffic.assert_uncontacted();
    assert!(
        !owner_dir
            .0
            .join(nosblox_social::signal::SIGNAL_STATE_FILE)
            .exists()
    );
    assert!(
        !peer_dir
            .0
            .join(nosblox_social::signal::SIGNAL_STATE_FILE)
            .exists()
    );
    receiver.stop_presence().await;
    receiver.shutdown().await;
    sender.shutdown().await;
    discovery.traffic.assert_uncontacted();
    recipient.traffic.assert_uncontacted();
}

#[tokio::test]
async fn presence_private_switch_closes_public_subscription_and_resumes_private_read_only() {
    let public = ObservedRelay::new().await;
    let private = ObservedRelay::new().await;
    let discovery = ObservedRelay::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    let dir = TempDir::new();
    let service = start(
        &dir,
        &owner,
        &peer,
        vec![entry(&public, false, true, true)],
        &[&discovery],
    )
    .await;
    service.start_presence().await.unwrap();
    tokio::time::timeout(TIMEOUT, async {
        while public.traffic.counts().1 == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // This private relay allows reads only; no public write fallback is allowed.
    service
        .set_relays(vec![entry(&private, true, true, false)])
        .await
        .unwrap();
    public.traffic.wait_disconnected().await;
    discovery.traffic.wait_disconnected().await;
    let public_before = public.traffic.counts();
    let discovery_before = discovery.traffic.counts();
    tokio::time::timeout(TIMEOUT, async {
        while private.traffic.counts().1 == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let query = private.traffic.queries.lock().unwrap()[0].clone();
    assert_eq!(
        query.kinds,
        Some(std::collections::BTreeSet::from([Kind::Custom(21059)]))
    );
    assert!(query.since.is_some());
    assert_eq!(private.traffic.lookup_queries(), 0);
    let now = nosblox_social::util::unix_now();
    assert!(
        private
            .relay
            .notify_event(seal(&peer, &owner.public_key(), &presence()).unwrap())
    );
    tokio::time::timeout(TIMEOUT, async {
        while service
            .presence(nosblox_social::util::unix_now())
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        service.presence(now)[0].state,
        nosblox_social::ContactPresenceState::Online
    );
    service.stop_presence().await;
    assert_eq!(public.traffic.counts(), public_before);
    assert_eq!(discovery.traffic.counts(), discovery_before);
    service.shutdown().await;
}
