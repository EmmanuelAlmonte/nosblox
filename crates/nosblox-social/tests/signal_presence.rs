//! S5 presence: expected kinds, clocks, limits and states come from the brief
//! and multiplayer-m3.md. LocalRelay tests require sockets; pure policy and
//! memory regressions also live in service.rs and run under --lib.

use nosblox_social::signal::{PresenceState, SIGNAL_STATE_FILE, SignalMessage, open, seal};
use nosblox_social::{
    ContactPresenceState, ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::message::MachineReadablePrefix;
use nostr::nips::{nip44, nip59::GiftWrapSealBuilder};
use nostr::types::Timestamp;
use nostr_sdk::client::{Client, ReqTarget};
use nostr_sdk::local_relay::{
    LocalRelay, QueryPolicy, QueryPolicyResult, WritePolicy, WritePolicyResult,
};
use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-presence-{}",
            nosblox_social::signal::new_id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn state(&self) -> PathBuf {
        self.0.join(SIGNAL_STATE_FILE)
    }
    fn seed(&self, owner: &Keys) {
        fs::write(
            self.state(),
            serde_json::to_vec(&serde_json::json!({
                "version": 1, "owner": owner.public_key().to_hex(), "highWaterNow": 0,
                "received": [], "sent": [], "replay": []
            }))
            .unwrap(),
        )
        .unwrap();
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

// Bounded fixture observations: at most 128 REQs and 256 writes per test relay.
#[derive(Clone, Debug, Default)]
struct Traffic {
    queries: Arc<Mutex<Vec<Filter>>>,
    writes: Arc<Mutex<Vec<Event>>>,
}
impl QueryPolicy for Traffic {
    fn admit_query<'a>(
        &'a self,
        filter: &'a mut Filter,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            let mut queries = self.queries.lock().unwrap();
            assert!(queries.len() < 128);
            queries.push(filter.clone());
            QueryPolicyResult::Accept
        })
    }
}
impl WritePolicy for Traffic {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            let mut writes = self.writes.lock().unwrap();
            assert!(writes.len() < 256);
            writes.push(event.clone());
            WritePolicyResult::Accept
        })
    }
}
struct Fixture {
    relay: LocalRelay,
    url: String,
    traffic: Traffic,
}
impl Fixture {
    async fn new() -> Self {
        let traffic = Traffic::default();
        let relay = LocalRelay::builder()
            .query_policy(traffic.clone())
            .write_policy(traffic.clone())
            .build();
        relay
            .run()
            .await
            .expect("Presence fixture requires a loopback socket.");
        let url = relay
            .url()
            .await
            .to_string()
            .trim_end_matches('/')
            .to_owned();
        Self {
            relay,
            url,
            traffic,
        }
    }
    async fn service(&self, dir: &TempDir, keys: &Keys, followed: &[PublicKey]) -> SignalService {
        SignalService::start(
            SignalConfig {
                data_dir: dir.0.clone(),
                timeout: TIMEOUT,
                allow_loopback_ws: true,
                discovery_relays: vec![],
            },
            LoadedIdentity::Local(keys.clone()),
            vec![RelayEntry::public(&self.url, true, true)],
            followed.iter().copied().collect(),
        )
        .await
        .unwrap()
    }
    async fn wait_subscription(&self, owner: PublicKey) {
        wait_until(|| {
            self.traffic.queries.lock().unwrap().iter().any(|filter| {
                filter
                    .kinds
                    .as_ref()
                    .is_some_and(|kinds| kinds.contains(&Kind::Custom(21059)))
                    && filter
                        .generic_tags
                        .get(&nostr::filter::SingleLetterTag::from_char('p').unwrap())
                        .is_some_and(|tags| tags.contains(&owner.to_hex()))
            })
        })
        .await;
    }
    async fn fetch(&self, recipient: PublicKey) -> Vec<Event> {
        let client = Client::default();
        client
            .add_relay(self.url.as_str())
            .and_connect()
            .await
            .unwrap();
        client.connect().and_wait(TIMEOUT).await;
        let events = client
            .fetch_events(ReqTarget::single(
                self.url.as_str(),
                [Filter::new()
                    .kinds([Kind::Custom(21059), Kind::GiftWrap])
                    .pubkey(recipient)],
            ))
            .timeout(TIMEOUT)
            .await
            .unwrap()
            .into_iter()
            .collect();
        client.shutdown().await;
        events
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.relay.shutdown();
    }
}

async fn wait_until(test: impl Fn() -> bool) {
    tokio::time::timeout(TIMEOUT, async {
        while !test() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("Presence fixture timed out.");
}

fn presence(now: u64, id: u128, state: PresenceState) -> SignalMessage {
    SignalMessage::Presence {
        v: 1,
        id: format!("{id:032x}"),
        sent_at: now,
        expires_at: now + 300,
        state,
        package_id: Some("skycraft".into()),
        package_title: Some("SkyCraft".into()),
    }
}

// Independently construct hostile envelope combinations using the dependency.
fn raw_wrap(
    sender: &Keys,
    recipient: &Keys,
    message: &SignalMessage,
    kind: Kind,
    created_at: u64,
    expiration: Option<u64>,
) -> Event {
    let rumor = EventBuilder::new(Kind::Custom(7470), serde_json::to_string(message).unwrap())
        .custom_created_at(Timestamp::from_secs(message.sent_at()))
        .tag(Tag::public_key(recipient.public_key()))
        .finalize_unsigned(sender.public_key());
    let inner = GiftWrapSealBuilder::new(rumor, recipient.public_key())
        .finalize(sender)
        .unwrap();
    let ephemeral = Keys::generate();
    let encrypted = nip44::encrypt(
        ephemeral.secret_key(),
        &recipient.public_key(),
        inner.as_json(),
        nip44::Version::V2,
    )
    .unwrap();
    let mut builder = EventBuilder::new(kind, encrypted)
        .custom_created_at(Timestamp::from_secs(created_at))
        .tag(Tag::public_key(recipient.public_key()));
    if let Some(expiration) = expiration {
        builder = builder.tag(Tag::expiration(Timestamp::from_secs(expiration)));
    }
    builder.finalize(&ephemeral).unwrap()
}

#[test]
fn envelope_requires_ephemeral_presence_and_matching_live_clock_and_expiration() {
    let sender = Keys::generate();
    let recipient = Keys::generate();
    let now = 200_000;
    let message = presence(now, 1, PresenceState::Playing);
    let wrap = seal(&sender, &recipient.public_key(), &message).unwrap();
    assert_eq!(wrap.kind, Kind::Custom(21059));
    assert!(wrap.kind.is_ephemeral());
    assert_eq!(wrap.created_at.as_secs(), now);
    assert_eq!(wrap.tags.expiration().unwrap().as_secs(), now + 300);
    assert_ne!(wrap.pubkey, sender.public_key());
    assert_eq!(open(&recipient, &wrap).unwrap().message, message);
    assert_eq!(
        open(
            &recipient,
            &raw_wrap(
                &sender,
                &recipient,
                &message,
                Kind::GiftWrap,
                now,
                Some(now + 300)
            )
        ),
        Err(nosblox_social::signal::Rejection::NotForUs)
    );
    for (time, expiry) in [
        (now - 1, Some(now + 300)),
        (now, None),
        (now, Some(now + 301)),
    ] {
        assert_eq!(
            open(
                &recipient,
                &raw_wrap(
                    &sender,
                    &recipient,
                    &message,
                    Kind::Custom(21059),
                    time,
                    expiry
                )
            ),
            Err(nosblox_social::signal::Rejection::InvalidMessage)
        );
    }
    let invite = SignalMessage::Invite {
        v: 1,
        id: format!("{:032x}", 2),
        sent_at: now,
        expires_at: now + 86400,
        invite_id: format!("{:032x}", 2),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: None,
    };
    assert_eq!(
        open(
            &recipient,
            &raw_wrap(
                &sender,
                &recipient,
                &invite,
                Kind::Custom(21059),
                now,
                Some(now + 86400)
            )
        ),
        Err(nosblox_social::signal::Rejection::NotForUs)
    );
    assert_eq!(
        seal(&sender, &recipient.public_key(), &invite)
            .unwrap()
            .kind,
        Kind::GiftWrap
    );
}

#[tokio::test]
async fn live_playing_expiry_offline_and_unfollow_keep_state_bytes_unchanged() {
    let relay = Fixture::new().await;
    let a_keys = Keys::generate();
    let b_keys = Keys::generate();
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    a_dir.seed(&a_keys);
    b_dir.seed(&b_keys);
    let a = relay.service(&a_dir, &a_keys, &[b_keys.public_key()]).await;
    let b = relay.service(&b_dir, &b_keys, &[a_keys.public_key()]).await;
    let a_before = fs::read(a_dir.state()).unwrap();
    let b_before = fs::read(b_dir.state()).unwrap();
    assert!(a.presence(nosblox_social::util::unix_now()).is_empty());
    a.start_presence().await.unwrap();
    relay.wait_subscription(a_keys.public_key()).await;
    let started = nosblox_social::util::unix_now();
    let report = b
        .send_presence(
            &[a_keys.public_key()],
            PresenceState::Playing,
            Some("skycraft".into()),
            Some("SkyCraft".into()),
        )
        .await
        .unwrap();
    assert_eq!(report.recipients.len(), 1);
    assert_eq!(
        report.recipients[0].recipient_npub,
        nosblox_social::npub(&a_keys.public_key())
    );
    assert_eq!(
        report.recipients[0].accepted_by,
        std::slice::from_ref(&relay.url)
    );
    assert!(report.recipients[0].rejected_by.is_empty());
    wait_until(|| !a.presence(nosblox_social::util::unix_now()).is_empty()).await;
    let view = a.presence(nosblox_social::util::unix_now());
    assert_eq!(view.len(), 1);
    assert_eq!(view[0].state, ContactPresenceState::Playing);
    assert_eq!(view[0].package_id.as_deref(), Some("skycraft"));
    assert_eq!(view[0].package_title.as_deref(), Some("SkyCraft"));
    // D6: presence is sent with the 10-minute TTL.
    assert_eq!(view[0].expires_at - view[0].sent_at, 600);
    assert!(view[0].sent_at >= started);
    assert_eq!(
        a.presence(view[0].expires_at)[0].state,
        ContactPresenceState::Unknown
    );
    // The specified per-sender limit applies to offline updates too.
    tokio::time::sleep(Duration::from_secs(11)).await;
    b.send_presence(&[a_keys.public_key()], PresenceState::Offline, None, None)
        .await
        .unwrap();
    wait_until(|| {
        a.presence(nosblox_social::util::unix_now())[0].state == ContactPresenceState::Offline
    })
    .await;
    a.set_allowlist(HashSet::new()).await;
    assert!(a.presence(nosblox_social::util::unix_now()).is_empty());
    assert!(a.messages().is_empty());
    assert!(b.sent().is_empty());
    a.stop_presence().await;
    assert_eq!(fs::read(a_dir.state()).unwrap(), a_before);
    assert_eq!(fs::read(b_dir.state()).unwrap(), b_before);
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn relay_and_stored_inbox_never_store_presence_from_typed_or_raw_send() {
    let relay = Fixture::new().await;
    let a_keys = Keys::generate();
    let b_keys = Keys::generate();
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = relay.service(&a_dir, &a_keys, &[b_keys.public_key()]).await;
    let b = relay.service(&b_dir, &b_keys, &[a_keys.public_key()]).await;
    b.send_presence(&[a_keys.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    b.send(
        &a_keys.public_key(),
        presence(nosblox_social::util::unix_now(), 42, PresenceState::Away),
    )
    .await
    .unwrap();
    assert_eq!(relay.traffic.writes.lock().unwrap().len(), 2);
    assert!(
        relay
            .traffic
            .writes
            .lock()
            .unwrap()
            .iter()
            .all(|event| event.kind == Kind::Custom(21059))
    );
    assert!(relay.fetch(a_keys.public_key()).await.is_empty());
    let report = a.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 0);
    assert!(report.rejected.is_empty());
    assert!(a.messages().is_empty());
    assert!(b.sent().is_empty());
    assert!(!b_dir.state().exists());
    a.start_presence().await.unwrap();
    relay.wait_subscription(a_keys.public_key()).await;
    assert!(a.presence(nosblox_social::util::unix_now()).is_empty());
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn replay_is_one_contact_entry_and_non_followed_sender_is_ignored() {
    let relay = Fixture::new().await;
    let owner = Keys::generate();
    let followed = Keys::generate();
    let stranger = Keys::generate();
    let dir = TempDir::new();
    let a = relay.service(&dir, &owner, &[followed.public_key()]).await;
    a.start_presence().await.unwrap();
    relay.wait_subscription(owner.public_key()).await;
    let now = nosblox_social::util::unix_now();
    let unknown_wrap = seal(
        &stranger,
        &owner.public_key(),
        &presence(now, 1, PresenceState::Playing),
    )
    .unwrap();
    assert!(relay.relay.notify_event(unknown_wrap));
    let wrap = seal(
        &followed,
        &owner.public_key(),
        &presence(now, 2, PresenceState::Online),
    )
    .unwrap();
    assert!(relay.relay.notify_event(wrap.clone()));
    wait_until(|| !a.presence(nosblox_social::util::unix_now()).is_empty()).await;
    for _ in 0..3 {
        assert!(relay.relay.notify_event(wrap.clone()));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let got = a.presence(nosblox_social::util::unix_now());
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].npub, nosblox_social::npub(&followed.public_key()));
    assert_eq!(got[0].state, ContactPresenceState::Online);
    assert!(!dir.state().exists());
    a.shutdown().await;
}

#[tokio::test]
async fn recipient_limits_and_membership_refuse_before_network_work() {
    let relay = Fixture::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate().public_key();
    let dir = TempDir::new();
    let service = relay.service(&dir, &owner, &[peer]).await;
    let queries_before = relay.traffic.queries.lock().unwrap().len();
    assert_eq!(
        service
            .send_presence(&[peer; 65], PresenceState::Online, None, None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalInvalid
    );
    assert_eq!(
        service
            .send_presence(
                &[peer, Keys::generate().public_key()],
                PresenceState::Online,
                None,
                None
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    assert_eq!(relay.traffic.queries.lock().unwrap().len(), queries_before);
    assert!(relay.traffic.writes.lock().unwrap().is_empty());
    assert!(!dir.state().exists());
    service.shutdown().await;
}

#[tokio::test]
async fn subscription_is_live_only_idempotent_and_moves_with_read_relays() {
    let old = Fixture::new().await;
    let new = Fixture::new().await;
    let owner = Keys::generate();
    let peer = Keys::generate();
    let dir = TempDir::new();
    let service = old.service(&dir, &owner, &[peer.public_key()]).await;
    let before = nosblox_social::util::unix_now();
    service.start_presence().await.unwrap();
    old.wait_subscription(owner.public_key()).await;
    service.start_presence().await.unwrap();
    {
        let queries = old.traffic.queries.lock().unwrap();
        assert_eq!(queries.len(), 1);
        assert!(queries[0].since.unwrap().as_secs() >= before);
        assert_eq!(
            queries[0].kinds,
            Some(std::collections::BTreeSet::from([Kind::Custom(21059)]))
        );
    }
    service
        .set_relays(vec![RelayEntry::public(&new.url, true, true)])
        .await
        .unwrap();
    new.wait_subscription(owner.public_key()).await;
    let now = nosblox_social::util::unix_now();
    let wrap = seal(
        &peer,
        &owner.public_key(),
        &presence(now, 1, PresenceState::Online),
    )
    .unwrap();
    assert!(new.relay.notify_event(wrap));
    wait_until(|| {
        !service
            .presence(nosblox_social::util::unix_now())
            .is_empty()
    })
    .await;
    service.stop_presence().await;
    assert_eq!(service.presence(now)[0].state, ContactPresenceState::Online);
    let _ = new.relay.notify_event(
        seal(
            &peer,
            &owner.public_key(),
            &presence(now, 2, PresenceState::Away),
        )
        .unwrap(),
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(service.presence(now)[0].state, ContactPresenceState::Online);
    assert!(!dir.state().exists());
    service.shutdown().await;
}

#[derive(Debug, Clone)]
struct CloseFirstPresence(Arc<AtomicUsize>);

impl QueryPolicy for CloseFirstPresence {
    fn admit_query<'a>(
        &'a self,
        _: &'a mut Filter,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                QueryPolicyResult::reject(MachineReadablePrefix::Blocked, "presence closed")
            } else {
                QueryPolicyResult::Accept
            }
        })
    }
}

#[tokio::test]
async fn closed_sole_presence_relay_resubscribes_and_receives_later_presence() {
    let queries = Arc::new(AtomicUsize::new(0));
    let relay = LocalRelay::builder()
        .query_policy(CloseFirstPresence(queries.clone()))
        .build();
    relay
        .run()
        .await
        .expect("CLOSED fixture requires loopback sockets.");
    let url = relay.url().await.to_string();
    let fixture = Fixture {
        relay,
        url,
        traffic: Traffic::default(),
    };
    let dir = TempDir::new();
    let owner = Keys::generate();
    let peer = Keys::generate();
    let service = fixture.service(&dir, &owner, &[peer.public_key()]).await;
    assert!(!service.presence_live());
    service.start_presence().await.unwrap();
    wait_until(|| queries.load(Ordering::SeqCst) == 1 && !service.presence_live()).await;
    service.start_presence().await.unwrap();
    wait_until(|| queries.load(Ordering::SeqCst) == 2 && service.presence_live()).await;
    let now = nosblox_social::util::unix_now();
    assert!(
        fixture.relay.notify_event(
            seal(
                &peer,
                &owner.public_key(),
                &presence(now, 1, PresenceState::Playing)
            )
            .unwrap()
        )
    );
    wait_until(|| {
        !service
            .presence(nosblox_social::util::unix_now())
            .is_empty()
    })
    .await;
    assert_eq!(
        service.presence(now)[0].state,
        ContactPresenceState::Playing
    );
    service.stop_presence().await;
    assert!(!service.presence_live());
    service.shutdown().await;
}

#[tokio::test]
async fn partial_presence_loss_resubscribes_the_recovered_relay() {
    let healthy = Fixture::new().await;
    let queries = Arc::new(AtomicUsize::new(0));
    let closing = LocalRelay::builder()
        .query_policy(CloseFirstPresence(queries.clone()))
        .build();
    closing
        .run()
        .await
        .expect("CLOSED fixture requires loopback sockets.");
    let closing_url = closing
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let dir = TempDir::new();
    let owner = Keys::generate();
    let peer = Keys::generate();
    let service = SignalService::start(
        SignalConfig {
            data_dir: dir.0.clone(),
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::Local(owner.clone()),
        vec![
            RelayEntry::public(&healthy.url, true, true),
            RelayEntry::public(&closing_url, true, true),
        ],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    service.start_presence().await.unwrap();
    // B closed its subscription; A still carries presence, so it stays live.
    wait_until(|| queries.load(Ordering::SeqCst) == 1).await;
    healthy.wait_subscription(owner.public_key()).await;
    assert!(service.presence_live());
    // A partial subscription is not complete: the next start resubscribes B.
    service.start_presence().await.unwrap();
    wait_until(|| queries.load(Ordering::SeqCst) == 2).await;
    let now = nosblox_social::util::unix_now();
    // Presence that only B delivers must now arrive.
    assert!(
        closing.notify_event(
            seal(
                &peer,
                &owner.public_key(),
                &presence(now, 1, PresenceState::Playing)
            )
            .unwrap()
        )
    );
    wait_until(|| {
        !service
            .presence(nosblox_social::util::unix_now())
            .is_empty()
    })
    .await;
    assert_eq!(
        service.presence(now)[0].state,
        ContactPresenceState::Playing
    );
    service.stop_presence().await;
    service.shutdown().await;
    closing.shutdown();
}
