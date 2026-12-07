use futures::{SinkExt, StreamExt};
use nosblox_social::signal::{Inbox, SIGNAL_STATE_FILE, SignalMessage, seal};
use nosblox_social::{ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService};
use nostr::event::{Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::message::MachineReadablePrefix;
use nostr::nips::{nip44, nip59::GiftWrapSealBuilder};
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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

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
    RelayEntry::public(url, read, write)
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
// Stored-inbox expiry fixtures use an invite, since presence is now live only.
fn short_invite(now: u64, id: u128) -> SignalMessage {
    let mut message = invite(now, id);
    if let SignalMessage::Invite { expires_at, .. } = &mut message {
        *expires_at = now + 600;
    }
    message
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

/// Test-only loopback proxy: use the SDK's real relay and WebSocket transport,
/// forwarding every frame except EOSE. No production transport is replaced.
struct WithoutEose {
    url: String,
    delivered: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}
impl WithoutEose {
    async fn new(relay: &Fixture) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let target = relay.url.trim_start_matches("ws://").to_owned();
        let delivered = Arc::new(AtomicUsize::new(0));
        let count = delivered.clone();
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((client, _)) = listener.accept().await {
                let target = target.clone();
                let count = count.clone();
                connections.spawn(async move {
                    let Ok(server) = TcpStream::connect(target).await else {
                        return;
                    };
                    let (mut client_rx, mut client_tx) = client.into_split();
                    let (mut server_rx, mut server_tx) = server.into_split();
                    let upload = tokio::io::copy(&mut client_rx, &mut server_tx);
                    let download = async {
                        // Forward the relay's HTTP upgrade response unchanged.
                        let mut response = Vec::new();
                        while !response.ends_with(b"\r\n\r\n") {
                            if response.len() == 8192 {
                                return Err::<(), _>(std::io::Error::other(
                                    "oversize upgrade response",
                                ));
                            }
                            response.push(server_rx.read_u8().await?);
                        }
                        client_tx.write_all(&response).await?;
                        loop {
                            // LocalRelay sends unmasked, unfragmented frames.
                            let mut header =
                                vec![server_rx.read_u8().await?, server_rx.read_u8().await?];
                            if header[1] & 0x80 != 0 {
                                return Err(std::io::Error::other("masked server frame"));
                            }
                            let len = match header[1] & 0x7f {
                                126 => {
                                    let len = server_rx.read_u16().await?;
                                    header.extend(len.to_be_bytes());
                                    u64::from(len)
                                }
                                127 => {
                                    let len = server_rx.read_u64().await?;
                                    header.extend(len.to_be_bytes());
                                    len
                                }
                                len => u64::from(len),
                            };
                            if len > 128 * 1024 {
                                return Err(std::io::Error::other("oversize test frame"));
                            }
                            let mut payload = vec![0; len as usize];
                            server_rx.read_exact(&mut payload).await?;
                            let message = if header[0] == 0x81 {
                                serde_json::from_slice::<Value>(&payload).ok()
                            } else {
                                None
                            };
                            if message.as_ref().is_some_and(|message| message[0] == "EOSE") {
                                continue;
                            }
                            client_tx.write_all(&header).await?;
                            client_tx.write_all(&payload).await?;
                            if message
                                .as_ref()
                                .is_some_and(|message| message[0] == "EVENT")
                            {
                                count.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    };
                    // Closing either side ends both directions.
                    tokio::select! {
                        _ = upload => {},
                        _ = download => {},
                    }
                });
            }
        });
        Self {
            url,
            delivered,
            task,
        }
    }
}
impl Drop for WithoutEose {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// A bounded hostile server is needed: LocalRelay correctly filters out 21059
// when answering a stored inbox request. One connection, at most eight pages.
struct PresenceBeforeInvite {
    url: String,
    task: JoinHandle<()>,
}

impl PresenceBeforeInvite {
    async fn new(presence: Event, invite: Event) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(5), async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = async_wsocket::native::accept_async(socket).await.unwrap();
                let mut first = true;
                for _ in 0..8 {
                    let Some(Ok(request)) = socket.next().await else {
                        return;
                    };
                    let Ok(text) = request.to_text() else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_str::<Value>(text) else {
                        continue;
                    };
                    if value[0] != "REQ" {
                        continue;
                    }
                    let id = value[1].as_str().unwrap();
                    // Return the first page once, then honest empty pages.
                    if std::mem::take(&mut first) {
                        for event in [&presence, &invite] {
                            socket
                                .send(async_wsocket::native::Message::Text(
                                    json!(["EVENT", id, event]).to_string().into(),
                                ))
                                .await
                                .unwrap();
                        }
                    }
                    socket
                        .send(async_wsocket::native::Message::Text(
                            json!(["EOSE", id]).to_string().into(),
                        ))
                        .await
                        .unwrap();
                }
            })
            .await
            .ok();
        });
        Self { url, task }
    }
}

impl Drop for PresenceBeforeInvite {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
async fn stored_inbox_skips_fresh_presence_before_invite_and_eose() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let ephemeral = seal(&peer, &owner.public_key(), &presence(now, 1)).unwrap();
    let message = invite(now, 2);
    let stored = seal(&peer, &owner.public_key(), &message).unwrap();
    let bytes = ephemeral.as_json().len() + stored.as_json().len();
    let relay = PresenceBeforeInvite::new(ephemeral, stored).await;
    let dir = TempDir::new();
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![entry(&relay.url, true, true)],
        contacts(&peer),
    )
    .await
    .unwrap();
    let report = service.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 1);
    assert!(report.rejected.is_empty());
    assert!(!report.truncated);
    assert_eq!(report.relays.len(), 1);
    let scan = &report.relays[0];
    assert!(scan.answered && scan.eose);
    assert_eq!(scan.ignored, 1);
    assert_eq!(scan.events, 2);
    assert_eq!(scan.bytes, bytes);
    assert_eq!(scan.pages, 2);
    assert_eq!(scan.stopped_by, None);
    assert_eq!(scan.error, None);
    assert_eq!(service.messages()[0].message, message);
    assert_eq!(service.invites().received.len(), 1);
    service.shutdown().await;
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

// Fix only the relay-visible test timestamp. The encrypted rumor and seal use
// the standard NIP-59 builders and fresh ephemeral wrap keys.
fn timed_wrap(sender: &Keys, recipient: &PublicKey, message: &SignalMessage, time: u64) -> Event {
    let rumor = EventBuilder::new(Kind::Custom(7470), serde_json::to_string(message).unwrap())
        .custom_created_at(Timestamp::from_secs(message.sent_at()))
        .tag(Tag::public_key(*recipient))
        .finalize_unsigned(sender.public_key());
    let seal = GiftWrapSealBuilder::new(rumor, *recipient)
        .finalize(sender)
        .unwrap();
    let ephemeral = Keys::generate();
    let content = nip44::encrypt(
        ephemeral.secret_key(),
        recipient,
        seal.as_json(),
        nip44::Version::V2,
    )
    .unwrap();
    EventBuilder::new(Kind::GiftWrap, content)
        .tag(Tag::public_key(*recipient))
        .custom_created_at(Timestamp::from_secs(time))
        .finalize(&ephemeral)
        .unwrap()
}

fn junk_wrap(sender: &Keys, recipient: &PublicKey, time: u64, content: String) -> Event {
    EventBuilder::new(Kind::GiftWrap, content)
        .tag(Tag::public_key(*recipient))
        .custom_created_at(Timestamp::from_secs(time))
        .finalize(sender)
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
                presence(nosblox_social::util::unix_now(), 1)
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
            .send(&Keys::generate().public_key(), presence(now, 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    let mut invalid = presence(now, 1);
    if let SignalMessage::Presence { package_title, .. } = &mut invalid {
        *package_title = Some("x".repeat(65));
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
            .send(&recipient.public_key(), presence(now, 2))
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
            .send(&recipient.public_key(), presence(now, 3))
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
        &[invite(now, 1), invite(now + 1, 2), short_invite(now, 3)],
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
        .send(&recipient.public_key(), presence(now, 1))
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
    assert!(second.wraps(recipient.public_key()).await.is_empty());
    assert!(first.wraps(recipient.public_key()).await.is_empty());
    assert!(service.sent().is_empty());
    assert_eq!(
        fs::read(dir.0.join("social-snapshot.json")).unwrap(),
        b"social plane sentinel"
    );
    service.shutdown().await;
    let restarted = first.service(&dir, &owner, contacts(&recipient)).await;
    assert!(restarted.sent().is_empty());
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
        .send(&recipient.public_key(), presence(now, 1))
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
        .send(&recipient.public_key(), presence(now, 3))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "nip65");
    assert_eq!(report.accepted_by, vec![recipient_read.url.clone()]);
    let unknown = Keys::generate();
    service.set_allowlist(contacts(&unknown)).await;
    let report = service
        .send(&unknown.public_key(), presence(now, 2))
        .await
        .unwrap();
    assert_eq!(report.inbox_source, "fallback");
    assert_eq!(report.accepted_by, vec![owner_write.url.clone()]);
    assert!(owner_write.wraps(unknown.public_key()).await.is_empty());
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
            .send(&recipient.public_key(), presence(now, 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    service.set_allowlist(contacts(&recipient)).await;
    let mut invalid = presence(now, 1);
    if let SignalMessage::Presence { id, .. } = &mut invalid {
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
            .send(&recipient.public_key(), presence(now, 2))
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
    relay
        .add(seal(&a, &b.public_key(), &message).unwrap())
        .await;
    let report = tokio::time::timeout(TIMEOUT + Duration::from_secs(1), receiver.sync_inbox())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.accepted, 1);
    assert!(report.rejected.is_empty());
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.failed.is_empty());
    // The scan ends on a one-event repeat page: complete, not stalled.
    assert!(!report.truncated);
    assert!(report.relays[0].complete);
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
        .add(seal(&sender, &owner.public_key(), &short_invite(now, 1)).unwrap())
        .await;
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    assert_eq!(service.sync_inbox_at(now).await.unwrap().accepted, 1);
    let report = service.sync_inbox_at(now + 600).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_EXPIRED"), Some(&1));
    assert!(service.messages().is_empty());
    assert_eq!(dir.read()["replay"], json!([]));
    assert_eq!(dir.read()["highWaterNow"], now + 600);
    assert_eq!(
        service.sync_inbox_at(now).await.unwrap_err().code,
        ErrorCode::SignalClockBehind
    );
    service.shutdown().await;
    let restarted = relay.service(&dir, &owner, contacts(&sender)).await;
    assert_eq!(
        restarted.sync_inbox_at(now).await.unwrap_err().code,
        ErrorCode::SignalClockBehind
    );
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
async fn flood_without_eose_is_unanswered_and_preserves_state_bytes() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let proxy = WithoutEose::new(&relay).await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    dir.write(cached_state(&owner, &sender, now, &[short_invite(now, 1)]));
    // Under the SDK event/message limits, but together over the 16 MiB budget.
    // The proxy withholds EOSE even after LocalRelay finishes sending its page.
    // The first page is limited so that it cannot reach the byte budget
    // (S8.1 F1), so this flood ends at the relay timeout, never as an answer.
    let first = junk_wrap(&sender, &owner.public_key(), now, "x".repeat(60_000));
    relay.add(first).await;
    for index in 1..300 {
        relay
            .add(junk_wrap(
                &sender,
                &owner.public_key(),
                now - index,
                "x".repeat(60_000),
            ))
            .await;
    }
    // No throughput claim: the sync must end unanswered at the timeout.
    let mut cfg = config(&dir);
    cfg.timeout = Duration::from_secs(10);
    let service = SignalService::start(
        cfg,
        LoadedIdentity::Local(owner),
        vec![entry(&proxy.url, true, true)],
        contacts(&sender),
    )
    .await
    .unwrap();
    let before = fs::read(dir.path()).unwrap();
    let messages = service.messages();
    let result = service.sync_inbox_at(now + 1000).await;
    assert_eq!(result.unwrap_err().code, ErrorCode::RelayUnreachable);
    // One request of at most 16 MiB / 128 KiB events, below the byte budget.
    let delivered = proxy.delivered.load(Ordering::Relaxed);
    assert!((1..=127).contains(&delivered), "{delivered}");
    // Advancing by 1000 seconds would prune the invite and its replay keys
    // and advance highWaterNow if a delivery-only budget stop counted as EOSE.
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert_eq!(dir.read()["replay"].as_array().unwrap().len(), 1);
    assert_eq!(service.messages(), messages);
    service.shutdown().await;
    drop(proxy);
    relay.stop().await;
}

#[tokio::test]
async fn partial_deliveries_are_processed_only_when_another_relay_answers() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let partial = Fixture::new().await;
    let proxy = WithoutEose::new(&partial).await;
    let healthy = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let wrap = timed_wrap(&sender, &owner.public_key(), &invite(now, 1), now);
    let bytes = wrap.as_json().len();
    partial.add(wrap).await;
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![entry(&proxy.url, true, true)],
        contacts(&sender),
    )
    .await
    .unwrap();
    // A fresh service has written nothing yet; the state file must stay absent.
    let before = fs::read(dir.path()).ok();
    assert_eq!(
        service.sync_inbox_at(now).await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    assert_eq!(fs::read(dir.path()).ok(), before);
    assert!(service.messages().is_empty());
    service
        .set_relays(vec![
            entry(&proxy.url, true, true),
            entry(&healthy.url, true, true),
        ])
        .await
        .unwrap();
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.answered, vec![healthy.url.clone()]);
    assert_eq!(report.accepted, 1);
    let scan = report
        .relays
        .iter()
        .find(|scan| scan.url == proxy.url)
        .unwrap();
    assert!(!scan.answered);
    assert!(!scan.eose);
    assert_eq!(scan.pages, 1);
    assert_eq!(scan.events, 1);
    assert_eq!(scan.bytes, bytes);
    assert!(scan.stopped_by.is_none());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].url, proxy.url);
    assert!(!report.truncated);
    assert_eq!(service.messages()[0].message, invite(now, 1));
    service.shutdown().await;
    drop(proxy);
    partial.stop().await;
    healthy.stop().await;
}

#[tokio::test]
async fn rejected_publication_leaves_state_unchanged_and_partial_success_is_reported() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let rejecting = Fixture::with_relay(
        LocalRelay::builder()
            .blacklist_kinds(&[Kind::Custom(21059)])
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
            .send(&recipient.public_key(), presence(now, 1))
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
        .send(&recipient.public_key(), presence(now, 2))
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![healthy.url.clone()]);
    assert_eq!(report.rejected_by.len(), 1);
    assert_eq!(report.rejected_by[0].url, rejecting.url);
    assert!(service.sent().is_empty());
    service.shutdown().await;
    rejecting.stop().await;
    healthy.stop().await;
}

#[tokio::test]
async fn default_relay_cap_pages_past_600_stranger_wraps_to_contact_invite() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let genuine = timed_wrap(&sender, &owner.public_key(), &invite(now, 1), now - 1000);
    let genuine_bytes = genuine.as_json().len();
    let mut expected_bytes = genuine_bytes;
    relay.add(genuine).await;
    for index in 0..600 {
        let event = timed_wrap(
            &stranger,
            &owner.public_key(),
            &invite(now, 1000 + u128::from(index)),
            now - 600 + index,
        );
        expected_bytes += event.as_json().len();
        // The inclusive second page repeats the oldest wrap of the 127-event
        // first page.
        if index == 473 {
            expected_bytes += event.as_json().len();
        }
        relay.add(event).await;
    }
    // The last inclusive page repeats only the genuine invite: smaller than
    // the pages before it, so the scan is complete.
    expected_bytes += genuine_bytes;
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected.get("SIGNAL_SENDER_NOT_ALLOWED"), Some(&600));
    assert!(!report.truncated);
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.failed.is_empty());
    assert_eq!(report.relays.len(), 1);
    let scan = &report.relays[0];
    assert_eq!(scan.url, relay.url);
    assert!(scan.answered);
    assert!(scan.eose);
    assert_eq!(scan.pages, 3);
    assert!(scan.complete);
    assert_eq!(scan.stopped_by, None);
    assert_eq!(scan.events, 603);
    assert_eq!(scan.bytes, expected_bytes);
    assert!(scan.error.is_none());
    assert_eq!(service.messages()[0].message, invite(now, 1));
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn same_timestamp_bucket_larger_than_default_relay_cap_stalls() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    let now = nosblox_social::util::unix_now();
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now - 1,
        ))
        .await;
    for index in 0..600 {
        relay
            .add(junk_wrap(
                &stranger,
                &owner.public_key(),
                now,
                format!("junk {index}"),
            ))
            .await;
    }
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&500));
    assert!(report.truncated);
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.failed.is_empty());
    assert!(report.relays[0].answered);
    assert!(report.relays[0].eose);
    // 127 on the byte-bounded first page, then 500 twice: the full repeat stalls.
    assert_eq!(report.relays[0].pages, 3);
    assert_eq!(
        serde_json::to_value(report.relays[0].stopped_by).unwrap(),
        "stalledPage"
    );
    assert_eq!(report.relays[0].events, 1127);
    assert!(!report.relays[0].complete);
    assert!(report.relays[0].bytes > 0);
    assert!(report.relays[0].error.is_some());
    assert!(service.messages().is_empty());
    assert_eq!(dir.read()["replay"], json!([]));
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn small_relay_cap_stalls_on_a_nonempty_page_without_new_ids() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::with_relay(LocalRelay::builder().max_query_results(100).build()).await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now - 1,
        ))
        .await;
    for index in 0..600 {
        relay
            .add(junk_wrap(
                &sender,
                &owner.public_key(),
                now,
                format!("junk {index}"),
            ))
            .await;
    }
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert!(report.truncated);
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.relays[0].eose);
    assert_eq!(report.relays[0].pages, 2);
    assert_eq!(report.relays[0].events, 200);
    assert_eq!(
        serde_json::to_value(report.relays[0].stopped_by).unwrap(),
        "stalledPage"
    );
    // R2: make no assertion about whether this relay exposed the older invite.
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn five_tag_wraps_are_counted_as_rejections_and_paging_reaches_older_invite() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now - 501,
        ))
        .await;
    for index in 0..500 {
        let malformed = EventBuilder::new(Kind::GiftWrap, "junk")
            .tag(Tag::public_key(owner.public_key()))
            .tags((0..4).map(|tag| Tag::parse(["x", &tag.to_string()]).unwrap()))
            .custom_created_at(Timestamp::from_secs(now - index))
            .finalize(&sender)
            .unwrap();
        assert_eq!(malformed.tags.len(), 5);
        relay.add(malformed).await;
    }
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected.get("SIGNAL_OVERSIZE_WRAP"), Some(&500));
    assert_eq!(report.relays[0].events, 503);
    assert_eq!(report.relays[0].pages, 3);
    assert!(report.relays[0].eose);
    // The final repeat holds only the invite: the scan is complete.
    assert!(!report.truncated);
    assert!(report.relays[0].complete);
    assert_eq!(report.relays[0].stopped_by, None);
    assert_eq!(service.messages()[0].message, invite(now, 1));
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn sdk_limits_refuse_half_mib_and_100001_byte_wraps_but_inbox_counts_five_tags() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::with_relay(
        LocalRelay::builder()
            .max_event_size(2 * 1024 * 1024)
            .build(),
    )
    .await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    // Establish the expiry clock floor before choosing the exact window start.
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let now = nosblox_social::util::unix_now();
    // Above the SDK's 100 KB wrap limit, below the 1 MiB transport limit: the SDK
    // refuses it and the scan continues (larger messages fail the relay, R4).
    let large = junk_wrap(&stranger, &owner.public_key(), now, "x".repeat(512 * 1024));
    assert!(large.as_json().len() > 512 * 1024 && large.as_json().len() < 1024 * 1024);
    relay.add(large).await;
    let template = junk_wrap(&stranger, &owner.public_key(), now - 1, String::new());
    let event_oversize = junk_wrap(
        &stranger,
        &owner.public_key(),
        now - 1,
        "x".repeat(100_001 - template.as_json().len()),
    );
    assert_eq!(event_oversize.as_json().len(), 100_001);
    assert!(event_oversize.as_json().len() < 128 * 1024);
    relay.add(event_oversize).await;
    let tags_oversize = EventBuilder::new(Kind::GiftWrap, "junk")
        .tag(Tag::public_key(owner.public_key()))
        .tags((0..4).map(|index| Tag::parse(["x", &index.to_string()]).unwrap()))
        .custom_created_at(Timestamp::from_secs(now - 2))
        .finalize(&stranger)
        .unwrap();
    assert_eq!(tags_oversize.tags.len(), 5);
    let tags_bytes = tags_oversize.as_json().len();
    relay.add(tags_oversize).await;
    // Use the inclusive window start so the legal wrap needs only one page.
    let genuine = timed_wrap(
        &sender,
        &owner.public_key(),
        &invite(now, 1),
        now - 172800 - 86400,
    );
    let legal_bytes = genuine.as_json().len();
    relay.add(genuine).await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected.get("SIGNAL_OVERSIZE_WRAP"), Some(&1));
    assert!(!report.truncated);
    assert_eq!(report.relays[0].events, 2);
    assert_eq!(report.relays[0].bytes, legal_bytes + tags_bytes);
    assert!(report.relays[0].eose);
    assert_eq!(report.relays[0].pages, 1);
    assert!(report.relays[0].stopped_by.is_none());
    assert_eq!(service.messages()[0].message, invite(now, 1));
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn byte_budget_is_shared_across_relays_and_keeps_committed_state_valid() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let first = Fixture::new().await;
    let second = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let genuine = timed_wrap(&sender, &owner.public_key(), &invite(now, 1), now);
    for (relay_index, relay) in [&first, &second].into_iter().enumerate() {
        relay.add(genuine.clone()).await;
        for index in 0..150 {
            let content = format!("{:04}{}", relay_index * 150 + index, "x".repeat(59996));
            let event = junk_wrap(
                &stranger,
                &owner.public_key(),
                now - 1 - index as u64,
                content,
            );
            assert!(event.as_json().len() < 64 * 1024);
            assert!(event.as_json().len() <= 100_000);
            relay.add(event).await;
        }
    }
    // Two relays must deliver over 16 MiB before the shared budget stops them.
    // Keep Windows debug throughput separate from the timeout behavior.
    let timeout = Duration::from_secs(30);
    let mut cfg = config(&dir);
    cfg.timeout = timeout;
    let service = SignalService::start(
        cfg,
        LoadedIdentity::Local(owner.clone()),
        vec![
            entry(&first.url, true, true),
            entry(&second.url, true, true),
        ],
        contacts(&sender),
    )
    .await
    .unwrap();
    let started = std::time::Instant::now();
    let result = service.sync_inbox_at(now).await;
    let elapsed = started.elapsed();
    assert!(
        elapsed < timeout / 2,
        "expected a shared byte-budget stop before the {timeout:?} timeout; sync took {elapsed:?}"
    );
    let report = result.unwrap();
    assert_eq!(report.accepted, 1);
    assert!(report.truncated);
    // Each relay has half the budget (S8.1 F1). Its first page cannot reach
    // that share, so both answer; each stops at its share on a later page.
    assert_eq!(report.answered.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(report.relays.len(), 2);
    for scan in &report.relays {
        assert!(scan.answered && scan.eose && !scan.complete);
        assert_eq!(serde_json::to_value(scan.stopped_by).unwrap(), "byteBudget");
        assert!(scan.error.is_some());
        assert!(scan.bytes >= 8 * 1024 * 1024 - 100_000);
    }
    let received_bytes: usize = report.relays.iter().map(|scan| scan.bytes).sum();
    assert!(received_bytes >= 16 * 1024 * 1024);
    assert!(received_bytes < 16 * 1024 * 1024 + 100_000);
    assert!(report.relays.iter().map(|scan| scan.events).sum::<usize>() < 2000);
    assert_eq!(dir.read()["replay"].as_array().unwrap().len(), 1);
    let messages = service.messages();
    assert_eq!(messages[0].message, invite(now, 1));
    service.shutdown().await;
    let restarted = first.service(&dir, &owner, contacts(&sender)).await;
    assert_eq!(restarted.messages(), messages);
    restarted.shutdown().await;
    first.stop().await;
    second.stop().await;
}

#[derive(Debug, Clone)]
struct AnswerWhenReady(Arc<AtomicBool>);
impl QueryPolicy for AnswerWhenReady {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.0.load(Ordering::Relaxed) {
                QueryPolicyResult::Accept
            } else {
                QueryPolicyResult::reject(MachineReadablePrefix::Error, "temporarily unavailable")
            }
        })
    }
}

#[tokio::test]
async fn later_sync_rescans_old_invite_after_relay_starts_answering() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let ready = Arc::new(AtomicBool::new(false));
    let relay = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(AnswerWhenReady(ready.clone()))
            .build(),
    )
    .await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    dir.write(empty_state(&owner, now));
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now - 250_000,
        ))
        .await;
    let service = relay.service(&dir, &owner, contacts(&sender)).await;
    let before = fs::read(dir.path()).unwrap();
    assert_eq!(
        service.sync_inbox_at(now).await.unwrap_err().code,
        ErrorCode::RelayUnreachable
    );
    assert_eq!(fs::read(dir.path()).unwrap(), before);
    assert!(service.messages().is_empty());
    ready.store(true, Ordering::Relaxed);
    let report = service.sync_inbox_at(now + 1).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.answered, vec![relay.url.clone()]);
    assert!(report.relays[0].eose);
    assert_eq!(report.relays[0].stopped_by, None);
    assert!(!report.truncated);
    assert_eq!(service.messages()[0].message, invite(now, 1));
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn inbox_report_distinguishes_unanswered_relay_from_eose_relay() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let unanswered = Fixture::with_relay(
        LocalRelay::builder()
            .query_policy(AnswerWhenReady(Arc::new(AtomicBool::new(false))))
            .build(),
    )
    .await;
    let healthy = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![
            entry(&unanswered.url, true, true),
            entry(&healthy.url, true, true),
        ],
        HashSet::new(),
    )
    .await
    .unwrap();
    let report = service.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 0);
    assert!(report.rejected.is_empty());
    assert_eq!(report.answered, vec![healthy.url.clone()]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].url, unanswered.url);
    assert!(!report.truncated);
    assert_eq!(report.relays.len(), 2);
    for scan in &report.relays {
        assert_eq!(scan.events, 0);
        assert_eq!(scan.bytes, 0);
        if scan.url == healthy.url {
            assert!(scan.answered);
            assert!(scan.eose);
            assert!(scan.stopped_by.is_none());
            assert_eq!(scan.pages, 1);
            assert!(scan.error.is_none());
        } else {
            assert_eq!(scan.url, unanswered.url);
            assert!(!scan.answered);
            assert!(!scan.eose);
            assert!(scan.stopped_by.is_none());
            assert_eq!(scan.pages, 1);
            assert!(scan.error.is_some());
        }
    }
    service.shutdown().await;
    unanswered.stop().await;
    healthy.stop().await;
}

#[tokio::test]
async fn default_relay_cap_stops_at_2000_deliveries_and_rescans_new_arrivals() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let now = nosblox_social::util::unix_now();
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now - 4000,
        ))
        .await;
    for index in 0..2001u64 {
        relay
            .add(junk_wrap(
                &sender,
                &owner.public_key(),
                now - 2001 + index,
                format!("invalid ciphertext {index}"),
            ))
            .await;
    }
    // This fixture measures the event cap. Leave time for all five loopback
    // pages to be verified in a debug build under load.
    let service = SignalService::start(
        SignalConfig {
            timeout: Duration::from_secs(8),
            ..config(&dir)
        },
        LoadedIdentity::Local(owner.clone()),
        vec![entry(&relay.url, true, true)],
        contacts(&sender),
    )
    .await
    .unwrap();
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 0);
    assert_eq!(report.relays[0].events, 2000, "{:?}", report.relays[0]);
    // Pages of 127, 500, 500, 500 and 373 deliveries include four
    // inclusive-boundary repeats.
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&1996));
    assert!(report.truncated);
    assert!(report.relays[0].answered);
    assert!(report.relays[0].eose);
    assert_eq!(report.relays[0].pages, 5);
    assert_eq!(
        serde_json::to_value(report.relays[0].stopped_by).unwrap(),
        "eventCap"
    );
    assert_eq!(dir.read()["received"], json!([]));
    assert_eq!(dir.read()["replay"], json!([]));
    // A cursor would miss this new arrival while continuing the older range.
    relay
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 2),
            now,
        ))
        .await;
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.relays[0].events, 2000, "{:?}", report.relays[0]);
    assert_eq!(report.rejected.get("SIGNAL_TAMPERED_WRAP"), Some(&1995));
    assert!(report.truncated);
    assert_eq!(service.messages().len(), 1);
    assert_eq!(service.messages()[0].message, invite(now, 2));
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

// Residual risk R4: a message above the 1 MiB transport limit ends that relay's
// connection (tungstenite capacity errors are fatal), so it cannot answer; other
// inbox relays still deliver. Memory stays bounded either way.
#[tokio::test]
async fn message_above_transport_limit_fails_only_that_relay() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let permissive = Fixture::with_relay(
        LocalRelay::builder()
            .max_event_size(2 * 1024 * 1024)
            .build(),
    )
    .await;
    let healthy = Fixture::new().await;
    let dir = TempDir::new();
    let owner = Keys::generate();
    let sender = Keys::generate();
    let stranger = Keys::generate();
    let now = nosblox_social::util::unix_now();
    let huge = junk_wrap(
        &stranger,
        &owner.public_key(),
        now,
        "x".repeat(1024 * 1024 + 1),
    );
    assert!(huge.as_json().len() > 1024 * 1024);
    permissive.add(huge).await;
    healthy
        .add(timed_wrap(
            &sender,
            &owner.public_key(),
            &invite(now, 1),
            now,
        ))
        .await;
    let service = SignalService::start(
        config(&dir),
        LoadedIdentity::Local(owner),
        vec![
            entry(&permissive.url, true, true),
            entry(&healthy.url, true, true),
        ],
        contacts(&sender),
    )
    .await
    .unwrap();
    let report = service.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.answered, vec![healthy.url.clone()]);
    let scan = report
        .relays
        .iter()
        .find(|scan| scan.url == permissive.url)
        .unwrap();
    assert!(!scan.answered);
    assert_eq!(scan.events, 0);
    service.shutdown().await;
}
