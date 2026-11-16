//! S8.1 presence delivery regressions (P1, P2): a hanging relay must not stop
//! a presence send, and a failed presence re-subscription must not stop sends.
//! Wave 2 (N1, N2): a fast relay must not cut off a slower relay the recipient
//! depends on.
//! In-process relays only; every socket is a loopback listener.

// Normal builds only. These tests order a `ws://localhost` relay against a
// `ws://127.0.0.1` one; a regtest lab build (cargo feature `zap-lab`, spec
// 3.15) refuses every relay that is not `ws://127.0.0.1:<port>`.
#![cfg(not(feature = "zap-lab"))]

use futures::StreamExt as _;
use nosblox_social::signal::{PresenceReport, PresenceState};
use nosblox_social::{ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService};
use nostr::event::{EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr_sdk::client::Client;
use nostr_sdk::local_relay::{LocalRelay, QueryPolicy, QueryPolicyResult};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, Instant};

/// The per-request timeout, sized well above a shared PC's scheduling noise.
/// The fixed behaviour needs about two settle windows (2 s); the defect needs
/// two full timeouts.
const TIMEOUT: Duration = Duration::from_secs(6);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-presence-delivery-{}",
            Keys::generate().public_key().to_hex()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn local_relay() -> (LocalRelay, String) {
    let relay = LocalRelay::builder().build();
    relay
        .run()
        .await
        .expect("The delivery fixture requires a loopback socket.");
    let port = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    // ws://127.0.0.1 (the hanging relay) sorts before ws://localhost, as every
    // ws:// LAN relay sorts before wss:// relays.
    (relay, format!("ws://localhost:{port}"))
}

/// Accepts TCP in the kernel backlog but never answers the WebSocket
/// handshake: a stalled relay or an unreachable LAN host behaves alike.
fn hanging_relay() -> (std::net::TcpListener, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://127.0.0.1:{}", listener.local_addr().unwrap().port());
    (listener, url)
}

fn private(url: &str) -> RelayEntry {
    RelayEntry {
        private: true,
        ..RelayEntry::public(url, true, true)
    }
}

fn config(dir: &TempDir) -> SignalConfig {
    SignalConfig {
        data_dir: dir.0.join("presence-outbound"),
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        discovery_relays: vec![],
    }
}

/// The desktop pattern (apps/desktop/src-tauri/src/presence.rs fanout): one
/// fresh sender per recipient; start, send and shutdown within one timeout.
async fn bounded_presence_send(
    relays: Vec<RelayEntry>,
    owner: &Keys,
    friend: PublicKey,
) -> (Option<PresenceReport>, Duration) {
    let dir = TempDir::new();
    let started = Instant::now();
    let result = tokio::time::timeout(TIMEOUT, async {
        let sender = SignalService::start(
            config(&dir),
            LoadedIdentity::Local(owner.clone()),
            relays,
            HashSet::from([friend]),
        )
        .await
        .unwrap();
        let report = sender
            .send_presence(&[friend], PresenceState::Online, None, None)
            .await;
        sender.shutdown().await;
        report.unwrap()
    })
    .await;
    (result.ok(), started.elapsed())
}

async fn publish_inbox_relays(relay_url: &str, friend: &Keys, inbox: &str) {
    let client = Client::default();
    client.add_relay(relay_url).and_connect().await.unwrap();
    client.connect().and_wait(TIMEOUT).await;
    let event = EventBuilder::new(Kind::InboxRelays, "")
        .tag(Tag::parse(["relay", inbox]).unwrap())
        .finalize(friend)
        .unwrap();
    client.send_event(&event).await.unwrap();
    client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn hanging_private_read_relay_does_not_stop_a_bounded_presence_send() {
    let (hanging, hang_url) = hanging_relay();
    let (relay, good_url) = local_relay().await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    // The friend's kind 10050 is on the healthy relay only; the lookup must
    // still find it while the hanging relay (sorted first) never answers.
    publish_inbox_relays(&good_url, &friend, &good_url).await;
    let (report, elapsed) = bounded_presence_send(
        vec![
            private(&hang_url),
            RelayEntry::public(&good_url, true, true),
        ],
        &owner,
        friend.public_key(),
    )
    .await;
    let report = report.unwrap_or_else(|| panic!("presence send exceeded {TIMEOUT:?}"));
    let recipient = &report.recipients[0];
    assert_eq!(recipient.inbox_source, "nip17");
    assert_eq!(recipient.accepted_by, vec![good_url.clone()]);
    // The private write relay is still attempted and reported.
    assert_eq!(recipient.rejected_by.len(), 1);
    assert_eq!(recipient.rejected_by[0].url, hang_url);
    assert!(elapsed < TIMEOUT, "{elapsed:?}");
    relay.shutdown();
    drop(hanging);
}

/// Forwards each connection to `upstream` after `delay`, like a relay whose
/// handshake is slow (a reconnected inbox relay far away).
async fn delayed_relay(upstream: &str, delay: Duration) -> (tokio::task::JoinHandle<()>, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let target = upstream
        .trim_start_matches("ws://")
        .trim_end_matches('/')
        .to_owned();
    let task = tokio::spawn(async move {
        while let Ok((mut inbound, _)) = listener.accept().await {
            let target = target.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                if let Ok(mut outbound) = tokio::net::TcpStream::connect(&target).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                }
            });
        }
    });
    (task, url)
}

/// S8.1 wave 2 (N1): a fast private LAN relay that accepts first must not end the
/// wait before the friend's own (slower) inbox relay accepts.
#[tokio::test(flavor = "multi_thread")]
async fn a_fast_private_relay_does_not_cut_off_the_friends_inbox_relay() {
    let (lan, lan_url) = local_relay().await;
    let (lookup, lookup_url) = local_relay().await;
    let (inbox, inbox_upstream) = local_relay().await;
    // Slower than the 1 s settle, well inside the 6 s timeout.
    let (proxy, inbox_url) = delayed_relay(&inbox_upstream, Duration::from_millis(2500)).await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    publish_inbox_relays(&lookup_url, &friend, &inbox_url).await;
    let (report, elapsed) = bounded_presence_send(
        vec![
            private(&lan_url),
            RelayEntry::public(&lookup_url, true, true),
        ],
        &owner,
        friend.public_key(),
    )
    .await;
    let report = report.unwrap_or_else(|| panic!("presence send exceeded {TIMEOUT:?}"));
    let recipient = &report.recipients[0];
    assert_eq!(recipient.inbox_source, "nip17");
    assert!(
        recipient.accepted_by.contains(&inbox_url),
        "the friend's inbox relay was cut off: {recipient:?}"
    );
    assert!(recipient.accepted_by.contains(&lan_url), "{recipient:?}");
    assert!(elapsed < TIMEOUT, "{elapsed:?}");
    proxy.abort();
    for relay in [lan, lookup, inbox] {
        relay.shutdown();
    }
}

/// Answers inbox-list lookups late (a slow relay holding the friend's list) and
/// every other query at once.
#[derive(Debug)]
struct SlowLookups(Duration);
impl QueryPolicy for SlowLookups {
    fn admit_query<'a>(
        &'a self,
        query: &'a mut Filter,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        let lookup = query
            .kinds
            .as_ref()
            .is_some_and(|kinds| kinds.contains(&Kind::InboxRelays));
        Box::pin(async move {
            if lookup {
                tokio::time::sleep(self.0).await;
            }
            QueryPolicyResult::Accept
        })
    }
}

/// S8.1 wave 2 (N2): a relay that answers fast with no list must not end the
/// lookup before a slower relay returns the friend's list.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_fast_answer_does_not_cut_off_a_slower_list() {
    let (fast, fast_url) = local_relay().await;
    // Slower than the 1 s settle, inside half the 6 s timeout.
    let slow = LocalRelay::builder()
        .query_policy(SlowLookups(Duration::from_millis(1500)))
        .build();
    slow.run().await.unwrap();
    let slow_url = slow
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let owner = Keys::generate();
    let friend = Keys::generate();
    publish_inbox_relays(&slow_url, &friend, &fast_url).await;
    let (report, elapsed) = bounded_presence_send(
        vec![
            RelayEntry::public(&fast_url, true, true),
            RelayEntry::public(&slow_url, true, true),
        ],
        &owner,
        friend.public_key(),
    )
    .await;
    let report = report.unwrap_or_else(|| panic!("presence send exceeded {TIMEOUT:?}"));
    let recipient = &report.recipients[0];
    assert_eq!(recipient.inbox_source, "nip17", "{recipient:?}");
    assert_eq!(recipient.accepted_by, vec![fast_url.clone()]);
    assert!(elapsed < TIMEOUT, "{elapsed:?}");
    fast.shutdown();
    slow.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_only_presence_returns_once_one_relay_accepted() {
    // Private-only mode does no lookup: this isolates the publish wait.
    let (hanging, hang_url) = hanging_relay();
    let (relay, good_url) = local_relay().await;
    let owner = Keys::generate();
    let friend = Keys::generate().public_key();
    let (report, elapsed) =
        bounded_presence_send(vec![private(&hang_url), private(&good_url)], &owner, friend).await;
    let report = report.unwrap_or_else(|| panic!("presence send exceeded {TIMEOUT:?}"));
    let recipient = &report.recipients[0];
    assert_eq!(recipient.inbox_source, "private");
    assert_eq!(recipient.accepted_by, vec![good_url.clone()]);
    assert_eq!(recipient.rejected_by.len(), 1);
    assert_eq!(recipient.rejected_by[0].url, hang_url);
    assert!(elapsed < TIMEOUT, "{elapsed:?}");
    relay.shutdown();
    drop(hanging);
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_is_sent_while_presence_cannot_resubscribe() {
    // A raw read relay that accepts one WebSocket, then drops it and stops
    // listening, so the presence subscription cannot come back.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let read_url = format!("ws://{}", listener.local_addr().unwrap());
    let (drop_tx, drop_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        tokio::select! {
            _ = async { while let Some(Ok(_)) = ws.next().await {} } => {}
            _ = drop_rx => {}
        }
        drop(ws);
        drop(listener);
    });
    let (write, write_url) = local_relay().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let peer = Keys::generate();
    let service = SignalService::start(
        SignalConfig {
            data_dir: dir.0.clone(),
            timeout: Duration::from_secs(2),
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::Local(owner.clone()),
        vec![
            RelayEntry::public(&read_url, true, false),
            RelayEntry::public(&write_url, false, true),
        ],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    service.start_presence().await.unwrap();
    assert!(service.presence_live());
    let _ = drop_tx.send(());
    let _ = server.await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while service.presence_live() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!service.presence_live());
    // Let the SDK make one failed reconnect attempt (retry interval 10 s
    // +/- 3 s); after it, the SDK refuses the presence REQ outright.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let (_, report) = service
        .invite(
            &peer.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            3600,
        )
        .await
        .expect("an invite must not depend on the presence subscription");
    assert_eq!(report.accepted_by, vec![write_url.clone()]);
    // The send left presence not live, and only start_presence reports it.
    assert!(!service.presence_live());
    let error = service.start_presence().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayUnreachable);
    service.shutdown().await;
    write.shutdown();
}
