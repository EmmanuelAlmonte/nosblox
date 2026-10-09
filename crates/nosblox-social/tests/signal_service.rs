use nosblox_social::signal::{Inbox, SIGNAL_STATE_FILE, SignalMessage, seal};
use nosblox_social::{ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::types::Timestamp;
use nostr_sdk::client::{Client, ReqTarget};
use nostr_sdk::local_relay::{LocalRelay, QueryPolicy, QueryPolicyResult};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);
static RELAY_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-signal-s2-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> PathBuf {
        self.0.join(SIGNAL_STATE_FILE)
    }
    fn write(&self, value: Value) {
        fs::write(self.path(), serde_json::to_vec(&value).unwrap()).unwrap();
    }
    fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn config(dir: &TempDir) -> SignalConfig {
    SignalConfig {
        data_dir: dir.0.clone(),
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        discovery_relays: vec![],
    }
}
fn entry(url: &str, read: bool, write: bool) -> RelayEntry {
    RelayEntry {
        url: url.into(),
        read,
        write,
    }
}
fn contacts(keys: &Keys) -> HashSet<PublicKey> {
    HashSet::from([keys.public_key()])
}
fn invite(now: u64, id: u128) -> SignalMessage {
    SignalMessage::Invite {
        v: 1,
        id: format!("{id:032x}"),
        sent_at: now,
        expires_at: now + 86400,
        invite_id: format!("{id:032x}"),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: Some("Join my game".into()),
    }
}
fn presence(now: u64, id: u128) -> SignalMessage {
    SignalMessage::Presence {
        v: 1,
        id: format!("{id:032x}"),
        sent_at: now,
        expires_at: now + 600,
        state: nosblox_social::signal::PresenceState::Online,
        package_id: None,
        package_title: None,
    }
}
fn empty_state(owner: &Keys, now: u64) -> Value {
    json!({"version": 1, "owner": owner.public_key().to_hex(), "highWaterNow": now, "received": [], "sent": [], "replay": []})
}
fn replay(sender: &Keys, id: u128, expires_at: u64) -> Value {
    json!({"sender": sender.public_key().to_hex(), "messageId": format!("{id:032x}"), "wrapId": format!("{id:064x}"), "expiresAt": expires_at})
}
fn cached_state(owner: &Keys, sender: &Keys, now: u64, messages: &[SignalMessage]) -> Value {
    let mut inbox = Inbox::new(owner.clone(), contacts(sender));
    let mut received = vec![];
    for message in messages {
        let wrap = seal(sender, &owner.public_key(), message).unwrap();
        inbox.accept(&wrap, now).unwrap();
        received.push(json!({"sender": sender.public_key().to_hex(), "wrapId": wrap.id.to_hex(), "message": message}));
    }
    let entries: Vec<_> = inbox.replay_entries().iter().map(|e|
        json!({"sender": e.sender.to_hex(), "messageId": e.message_id, "wrapId": e.wrap_id.to_hex(), "expiresAt": e.expires_at})
    ).collect();
    json!({"version": 1, "owner": owner.public_key().to_hex(), "highWaterNow": now, "received": received, "sent": [], "replay": entries})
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
        relay
            .run()
            .await
            .expect("The LocalRelay fixture requires a loopback socket.");
        let url = relay
            .url()
            .await
            .to_string()
            .trim_end_matches('/')
            .to_owned();
        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        client.connect().and_wait(TIMEOUT).await;
        Self { relay, client, url }
    }
    async fn add(&self, event: Event) {
        assert!(self.relay.add_event(event).await.unwrap().is_success());
    }
    async fn wraps(&self, owner: PublicKey) -> Vec<Event> {
        self.client
            .fetch_events(ReqTarget::single(
                self.url.as_str(),
                [Filter::new().kind(Kind::GiftWrap).pubkey(owner)],
            ))
            .timeout(TIMEOUT)
            .await
            .unwrap()
            .into_iter()
            .collect()
    }
    async fn service(
        &self,
        dir: &TempDir,
        keys: &Keys,
        allowlist: HashSet<PublicKey>,
    ) -> SignalService {
        SignalService::start(
            config(dir),
            LoadedIdentity::Local(keys.clone()),
            vec![entry(&self.url, true, true)],
            allowlist,
        )
        .await
        .unwrap()
    }
    async fn stop(&self) {
        self.client.shutdown().await;
        self.relay.shutdown();
    }
}
fn relay_event(keys: &Keys, kind: u16, now: u64, tags: &[Vec<String>]) -> Event {
    EventBuilder::new(Kind::from(kind), "")
        .custom_created_at(Timestamp::from_secs(now))
        .tags(
            tags.iter()
                .map(|values| Tag::parse(values.clone()).unwrap()),
        )
        .finalize(keys)
        .unwrap()
}

// Non-socket checks are named offline_* so the sandbox can run them separately.
#[tokio::test]
async fn offline_relative_directory_is_rejected_without_writes() {
    let dir = TempDir::new();
    let mut cfg = config(&dir);
    cfg.data_dir = PathBuf::from("relative-signal-folder");
    let error = SignalService::start(
        cfg,
        LoadedIdentity::Local(Keys::generate()),
        vec![],
        HashSet::new(),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(error.code, ErrorCode::Io);
    assert!(!dir.path().exists());
}

#[tokio::test]
async fn offline_corrupt_wrong_owner_and_unsupported_state_stay_in_place() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let other = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let mut wrong_version = empty_state(&owner, now);
    wrong_version["version"] = 2.into();
    let mut ambiguous = empty_state(&owner, now);
    ambiguous["replay"] = json!([replay(&other, 1, now + 600), replay(&other, 1, now + 600)]);
    let mut invalid_message = cached_state(&owner, &other, now, &[invite(now, 1)]);
    invalid_message["received"][0]["message"]["note"] = "x".repeat(141).into();
    let mut missing_replay = cached_state(&owner, &other, now, &[invite(now, 2)]);
    missing_replay["replay"] = json!([]);
    let mut bad_hex = empty_state(&owner, now);
    bad_hex["replay"] = json!([replay(&other, 1, now + 600)]);
    bad_hex["replay"][0]["messageId"] = "A".repeat(32).into();
    for bytes in [
        b"broken JSON".to_vec(),
        serde_json::to_vec(&empty_state(&other, now)).unwrap(),
        serde_json::to_vec(&wrong_version).unwrap(),
        serde_json::to_vec(&ambiguous).unwrap(),
        serde_json::to_vec(&invalid_message).unwrap(),
        serde_json::to_vec(&missing_replay).unwrap(),
        serde_json::to_vec(&bad_hex).unwrap(),
    ] {
        fs::write(dir.path(), &bytes).unwrap();
        let error = SignalService::start(
            config(&dir),
            LoadedIdentity::Local(owner.clone()),
            vec![],
            HashSet::new(),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.code, ErrorCode::SignalStateCorrupt);
        assert_eq!(error.code.as_str(), "SIGNAL_STATE_CORRUPT");
        assert_eq!(fs::read(dir.path()).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn offline_read_only_send_and_sync_fail_without_state_changes() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::ReadOnly(owner.public_key()),
        vec![],
        contacts(&recipient),
    )
    .await
    .unwrap();
    assert_eq!(
        service
            .send(
                &recipient.public_key(),
                invite(nosblox_social::util::unix_now(), 1)
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdentityReadOnly
    );
    assert_eq!(
        service.sync_inbox().await.unwrap_err().code,
        ErrorCode::IdentityReadOnly
    );
    assert!(service.messages().is_empty());
    assert!(service.sent().is_empty());
    assert!(!dir.path().exists());
    service.shutdown().await;
}

#[tokio::test]
async fn offline_validation_noncontact_and_no_relays_leave_bytes_unchanged() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner.clone()),
        vec![],
        contacts(&recipient),
    )
    .await
    .unwrap();
    dir.write(empty_state(&owner, nosblox_social::util::unix_now()));
    let before = fs::read(dir.path()).unwrap();
    let now = nosblox_social::util::unix_now();
    assert_eq!(
        service
            .send(&Keys::generate().public_key(), invite(now, 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    let mut invalid = invite(now, 1);
    if let SignalMessage::Invite { note, .. } = &mut invalid {
        *note = Some("x".repeat(141));
    }
    assert_eq!(
        service
            .send(&recipient.public_key(), invalid)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalInvalid
    );
    assert_eq!(
        service
            .send(&recipient.public_key(), invite(now, 2))
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(
        service.sync_inbox_at(now + 1000).await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert!(service.sent().is_empty());
    assert!(service.messages().is_empty());
    service.set_allowlist(HashSet::new()).await;
    assert_eq!(
        service
            .send(&recipient.public_key(), invite(now, 3))
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    service.shutdown().await;
}

#[tokio::test]
async fn offline_replay_pruning_is_by_expiry_and_commits_clock_floor() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let floor = now + 1000;
    let mut state = empty_state(&owner, floor);
    // First and last survive; expired middle entries prove this is not FIFO.
    state["replay"] = json!([
        replay(&sender, 1, floor + 10),
        replay(&sender, 2, floor),
        replay(&sender, 3, floor - 1),
        replay(&sender, 4, floor + 600)
    ]);
    dir.write(state);
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner.clone()),
        vec![],
        contacts(&sender),
    )
    .await
    .unwrap();
    let saved = dir.read();
    assert_eq!(saved["highWaterNow"], floor);
    assert_eq!(saved["replay"].as_array().unwrap().len(), 2);
    assert_eq!(saved["replay"][0]["messageId"], format!("{:032x}", 1));
    assert_eq!(saved["replay"][1]["messageId"], format!("{:032x}", 4));
    service.shutdown().await;
    let restarted = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![],
        contacts(&sender),
    )
    .await
    .unwrap();
    assert_eq!(dir.read()["replay"], saved["replay"]);
    assert_eq!(dir.read()["highWaterNow"], floor);
    restarted.shutdown().await;
}

#[tokio::test]
async fn offline_cached_messages_are_newest_first_and_unexpired_after_restart() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let mut state = cached_state(
        &owner,
        &sender,
        now,
        &[invite(now, 1), invite(now + 1, 2), presence(now, 3)],
    );
    state["highWaterNow"] = (now + 600).into();
    dir.write(state);
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner.clone()),
        vec![],
        contacts(&sender),
    )
    .await
    .unwrap();
    let got = service.messages();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].message.id(), format!("{:032x}", 2));
    assert_eq!(got[1].message.id(), format!("{:032x}", 1));
    assert_eq!(dir.read()["replay"].as_array().unwrap().len(), 2);
    service.shutdown().await;
    let restarted = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![],
        contacts(&sender),
    )
    .await
    .unwrap();
    assert_eq!(restarted.messages(), got);
    restarted.shutdown().await;
}

#[tokio::test]
async fn offline_invalid_relay_configuration_does_not_commit_startup_pruning() {
    let dir = TempDir::new();
    let owner = Keys::generate();
    let now = nosblox_social::util::unix_now();
    dir.write(empty_state(&owner, now.saturating_sub(1000)));
    let before = fs::read(dir.path()).unwrap();
    let error = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![entry("ws://public.example", true, true)],
        HashSet::new(),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(error.code, ErrorCode::InvalidRelayUrl);
    assert_eq!(fs::read(dir.path()).unwrap(), before);
}

#[tokio::test]
async fn send_uses_only_recipient_nip17_relay_and_keeps_planes_separate() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let first = Fixture::new().await;
    let second = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let now = nosblox_social::util::unix_now();
    first
        .add(relay_event(
            &recipient,
            10050,
            now,
            &[
                vec!["relay".into(), second.url.clone()],
                vec!["relay".into(), "ws://public.example".into()],
            ],
        ))
        .await;
    fs::write(dir.0.join("social-snapshot.json"), b"social plane sentinel").unwrap();
    let service = first.service(&dir, &owner, contacts(&recipient)).await;
    let report = service
        .send(&recipient.public_key(), invite(now, 1))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "nip17");
    assert_eq!(
        report.recipient_npub,
        nosblox_social::npub(&recipient.public_key())
    );
    assert_eq!(report.message_id, format!("{:032x}", 1));
    assert_eq!(report.accepted_by, vec![second.url.clone()]);
    assert!(report.rejected_by.is_empty());
    assert_eq!(second.wraps(recipient.public_key()).await.len(), 1);
    assert!(first.wraps(recipient.public_key()).await.is_empty());
    assert_eq!(service.sent().len(), 1);
    assert_eq!(
        fs::read(dir.0.join("social-snapshot.json")).unwrap(),
        b"social plane sentinel"
    );
    service.shutdown().await;
    let restarted = first.service(&dir, &owner, contacts(&recipient)).await;
    assert_eq!(restarted.sent()[0].report, report);
    restarted.shutdown().await;
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn send_falls_back_to_nip65_read_then_owner_write_not_discovery() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let owner_read = Fixture::new().await;
    let owner_write = Fixture::new().await;
    let recipient_read = Fixture::new().await;
    let discovery = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let now = nosblox_social::util::unix_now();
    discovery
        .add(relay_event(
            &recipient,
            10050,
            now,
            &[vec!["relay".into(), "ws://public.example".into()]],
        ))
        .await;
    let mut tags: Vec<_> = (0..17)
        .map(|index| {
            vec![
                "r".into(),
                format!("ws://127.0.0.1:{}", 10000 + index),
                "write".into(),
            ]
        })
        .collect();
    tags.extend([
        vec!["r".into(), recipient_read.url.clone(), "read".into()],
        vec!["r".into(), owner_read.url.clone(), "write".into()],
        vec!["r".into(), "https://invalid.example".into()],
    ]);
    discovery
        .add(relay_event(&recipient, 10002, now, &tags))
        .await;
    let mut cfg = config(&dir);
    cfg.discovery_relays = vec![discovery.url.clone()];
    let service = SignalService::start(
        cfg,
        LoadedIdentity::Local(owner),
        vec![
            entry(&owner_read.url, true, false),
            entry(&owner_write.url, false, true),
        ],
        contacts(&recipient),
    )
    .await
    .unwrap();
    let report = service
        .send(&recipient.public_key(), invite(now, 1))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "nip65");
    assert_eq!(report.accepted_by, vec![recipient_read.url.clone()]);
    assert!(owner_read.wraps(recipient.public_key()).await.is_empty());
    assert!(owner_write.wraps(recipient.public_key()).await.is_empty());
    assert!(discovery.wraps(recipient.public_key()).await.is_empty());
    discovery
        .add(relay_event(
            &recipient,
            10002,
            now + 1,
            &[vec!["r".into(), recipient_read.url.clone()]],
        ))
        .await;
    let report = service
        .send(&recipient.public_key(), invite(now, 3))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "nip65");
    assert_eq!(report.accepted_by, vec![recipient_read.url.clone()]);
    let unknown = Keys::generate();
    service.set_allowlist(contacts(&unknown)).await;
    let report = service
        .send(&unknown.public_key(), invite(now, 2))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "fallback");
    assert_eq!(report.accepted_by, vec![owner_write.url.clone()]);
    assert_eq!(owner_write.wraps(unknown.public_key()).await.len(), 1);
    assert!(owner_read.wraps(unknown.public_key()).await.is_empty());
    assert!(discovery.wraps(unknown.public_key()).await.is_empty());
    service.shutdown().await;
    owner_read.stop().await;
    owner_write.stop().await;
    recipient_read.stop().await;
    discovery.stop().await;
}

#[tokio::test]
async fn invalid_noncontact_and_watch_only_never_publish() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let service = relay.service(&dir, &owner, HashSet::new()).await;
    assert_eq!(
        service
            .send(&recipient.public_key(), invite(now, 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    service.set_allowlist(contacts(&recipient)).await;
    let mut invalid = invite(now, 1);
    if let SignalMessage::Invite { id, .. } = &mut invalid {
        *id = "bad id".into();
    }
    assert_eq!(
        service
            .send(&recipient.public_key(), invalid)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalInvalid
    );
    assert!(relay.wraps(recipient.public_key()).await.is_empty());
    assert!(!dir.path().exists());
    service.shutdown().await;
    let watch = SignalService::start(
        config(&dir),
        LoadedIdentity::ReadOnly(owner.public_key()),
        vec![entry(&relay.url, true, true)],
        contacts(&recipient),
    )
    .await
    .unwrap();
    assert_eq!(
        watch
            .send(&recipient.public_key(), invite(now, 2))
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdentityReadOnly
    );
    assert_eq!(
        watch.sync_inbox().await.unwrap_err().code,
        ErrorCode::IdentityReadOnly
    );
    assert!(relay.wraps(recipient.public_key()).await.is_empty());
    assert!(!dir.path().exists());
    watch.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn two_identity_invite_persists_and_both_replay_keys_survive_restart() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir_a = TempDir::new();
    let dir_b = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let message = invite(now, 1);
    let sender = relay.service(&dir_a, &a, contacts(&b)).await;
    let receiver = relay.service(&dir_b, &b, contacts(&a)).await;
    sender.send(&b.public_key(), message.clone()).await.unwrap();
    let report = tokio::time::timeout(TIMEOUT + Duration::from_secs(1), receiver.sync_inbox())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.accepted, 1);
    assert!(report.rejected.is_empty());
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.failed.is_empty());
    assert!(!report.truncated);
    assert_eq!(receiver.messages()[0].message, message);
    assert_eq!(dir_b.read()["version"], 1);
    assert_eq!(dir_b.read()["owner"], b.public_key().to_hex());
    assert_eq!(dir_b.read()["replay"].as_array().unwrap().len(), 1);
    receiver.shutdown().await;
    let restarted = relay.service(&dir_b, &b, contacts(&a)).await;
    assert_eq!(restarted.messages().len(), 1);
    let report = restarted.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_DUPLICATE"), Some(&1));
    // A new ephemeral wrap carrying the same sender/message id is also replay.
    relay
        .add(seal(&a, &b.public_key(), &message).unwrap())
        .await;
    let report = restarted.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_DUPLICATE"), Some(&2));
    assert_eq!(restarted.messages().len(), 1);
    restarted.shutdown().await;
    sender.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn clock_rollback_cannot_resurrect_expired_wrap_after_prune_or_restart() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let sender = Keys::generate();
    let owner = Keys::generate();
    let now = nosblox_social::util::unix_now();
    relay
        .add(seal(&sender, &owner.public_key(), &presence(now, 1)).unwrap())
        .await;
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    assert_eq!(service.sync_inbox_at(now).await.unwrap().accepted, 1);
    let report = service.sync_inbox_at(now + 600).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_EXPIRED"), Some(&1));
    assert!(service.messages().is_empty());
    assert_eq!(dir.read()["replay"], json!([]));
    assert_eq!(dir.read()["highWaterNow"], now + 600);
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_EXPIRED"), Some(&1));
    service.shutdown().await;
    let restarted = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = restarted.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_EXPIRED"), Some(&1));
    assert!(restarted.messages().is_empty());
    restarted.shutdown().await;
    relay.stop().await;
}

#[derive(Debug)]
struct DelayedQuery(Duration);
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
async fn no_eose_is_unreachable_and_leaves_existing_state_bytes_unchanged() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let timeout = Duration::from_millis(150);
    let relay = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(DelayedQuery(timeout * 4))
            .build(),
    )
    .await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    dir.write(cached_state(&owner, &sender, now, &[invite(now, 1)]));
    let mut cfg = config(&dir);
    cfg.timeout = timeout;
    let service = SignalService::start(
        cfg,
        LoadedIdentity::Local(owner),
        vec![entry(&relay.url, true, true)],
        contacts(&sender),
    )
    .await
    .unwrap();
    let before = fs::read(dir.path()).unwrap();
    let messages = service.messages();
    assert_eq!(
        service.sync_inbox_at(now + 1000).await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert_eq!(service.messages(), messages);
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn rejected_publication_leaves_state_unchanged_and_partial_success_is_reported() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let rejecting = Fixture::with_relay(
        LocalRelay::builder()
            .blacklist_kinds(&[Kind::GiftWrap])
            .build(),
    )
    .await;
    let healthy = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let now = nosblox_social::util::unix_now();
    dir.write(empty_state(&owner, now));
    let service = rejecting.service(&dir, &owner, contacts(&recipient)).await;
    let before = fs::read(dir.path()).unwrap();
    assert_eq!(
        service
            .send(&recipient.public_key(), invite(now, 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert!(service.sent().is_empty());
    service
        .set_relays(vec![
            entry(&rejecting.url, true, true),
            entry(&healthy.url, true, true),
        ])
        .await
        .unwrap();
    let report = service
        .send(&recipient.public_key(), invite(now, 2))
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![healthy.url.clone()]);
    assert_eq!(report.rejected_by.len(), 1);
    assert_eq!(report.rejected_by[0].url, rejecting.url);
    assert_eq!(service.sent().len(), 1);
    service.shutdown().await;
    rejecting.stop().await;
    healthy.stop().await;
}

#[tokio::test]
async fn truncated_inbox_takes_newest_2000_and_continues_older_wraps_next_sync() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::with_relay(
        LocalRelay::builder()
            .max_query_results(3000)
            .max_filter_limit(3000)
            .default_filter_limit(3000)
            .build(),
    )
    .await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let oldest = seal(&sender, &owner.public_key(), &invite(now, 1)).unwrap();
    // Every malformed event is newer than the genuine invite, independent of
    // the NIP-59 wrap's randomized timestamp. The older invite must wait.
    let newer_time = oldest.created_at.as_secs() + 1;
    relay.add(oldest).await;
    for index in 0..2001u64 {
        relay
            .add(
                EventBuilder::new(Kind::GiftWrap, format!("invalid ciphertext {index}"))
                    .tag(Tag::public_key(owner.public_key()))
                    .custom_created_at(Timestamp::from_secs(newer_time))
                    .finalize(&sender)
                    .unwrap(),
            )
            .await;
    }
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&2000));
    assert!(report.truncated);
    assert_eq!(dir.read()["received"], json!([]));
    assert_eq!(dir.read()["replay"], json!([]));
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&1));
    assert!(!report.truncated);
    assert_eq!(service.messages().len(), 1);
    assert_eq!(dir.read()["replay"].as_array().unwrap().len(), 1);
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn live_replay_capacity_survives_restart_and_never_evicts_first_entry() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let mut state = empty_state(&owner, now);
    state["replay"] = Value::Array(
        (0..1024)
            .map(|id| replay(&sender, id, now + 86400))
            .collect(),
    );
    dir.write(state);
    relay
        .add(seal(&sender, &owner.public_key(), &invite(now, 1024)).unwrap())
        .await;
    for _ in 0..2 {
        let service = relay.service(&dir, &owner, contacts(&sender)).await;
        let report = service.sync_inbox_at(now).await.unwrap();
        assert_eq!(report.accepted, 0);
        assert_eq!(report.rejected.get("SIGNAL_REPLAY_CAPACITY"), Some(&1));
        let saved = dir.read();
        assert_eq!(saved["replay"].as_array().unwrap().len(), 1024);
        assert_eq!(saved["replay"][0]["messageId"], "0".repeat(32));
        assert!(service.messages().is_empty());
        service.shutdown().await;
    }
    relay.stop().await;
}

#[tokio::test]
async fn inbox_uses_owner_read_relays_and_counts_rejections_without_storing_them() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let read = Fixture::new().await;
    let write = Fixture::new().await;
    let discovery = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    let now = nosblox_social::util::unix_now();
    read.add(seal(&sender, &owner.public_key(), &invite(now, 1)).unwrap())
        .await;
    read.add(seal(&stranger, &owner.public_key(), &invite(now, 2)).unwrap())
        .await;
    read.add(
        EventBuilder::new(Kind::GiftWrap, "invalid ciphertext")
            .tag(Tag::public_key(owner.public_key()))
            .finalize(&stranger)
            .unwrap(),
    )
    .await;
    write
        .add(seal(&sender, &owner.public_key(), &invite(now, 3)).unwrap())
        .await;
    discovery
        .add(seal(&sender, &owner.public_key(), &invite(now, 4)).unwrap())
        .await;
    let mut cfg = config(&dir);
    cfg.discovery_relays = vec![discovery.url.clone()];
    let service = SignalService::start(
        cfg,
        LoadedIdentity::Local(owner),
        vec![
            entry(&read.url, true, false),
            entry(&write.url, false, true),
        ],
        contacts(&sender),
    )
    .await
    .unwrap();
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.answered, vec![read.url.clone()]);
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected.get("SIGNAL_SENDER_NOT_ALLOWED"), Some(&1));
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&1));
    assert_eq!(service.messages().len(), 1);
    assert_eq!(service.messages()[0].message.id(), format!("{:032x}", 1));
    assert_eq!(dir.read()["received"].as_array().unwrap().len(), 1);
    assert_eq!(dir.read()["replay"].as_array().unwrap().len(), 1);
    service.shutdown().await;
    read.stop().await;
    write.stop().await;
    discovery.stop().await;
}
