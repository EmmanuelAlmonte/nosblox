//! S7.2: NIP-42 AUTH is answered with the owner's key only on relays the player
//! added. Every relay here is a real LocalRelay that requires AUTH, served
//! through a recording WebSocket proxy, so each AUTH message and its key is
//! visible. The proxy can also send challenges of its own (on connect, floods).

use futures::{SinkExt, StreamExt};
use nosblox_social::signal::{PresenceState, SignalMessage, seal};
use nosblox_social::snapshot::{RelayPrivacy, RelayPrivacyStore, SnapshotStore, StoredSocial};
use nosblox_social::{
    AuthOutcome, LoadedIdentity, ProfileEdit, RelayAuthReport, RelayEntry, RelayFailure,
    RemoteIdentity, SignalConfig, SignalService, SocialConfig, SocialService,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::message::{ClientMessage, RelayMessage};
use nostr_sdk::local_relay::{LocalRelay, LocalRelayBuilder, LocalRelayBuilderNip42};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::task::{JoinHandle, JoinSet};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::Role;

// Generous: this PC runs other agents' socket tests at the same time.
const TIMEOUT: Duration = Duration::from_secs(5);
const REQUIRED: &str = "RELAY_AUTH_REQUIRED: This relay requires sign-in.";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-auth-{}-{}-{}",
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

/// Everything one relay saw on the wire.
#[derive(Clone, Default)]
struct AuthLog {
    connections: Arc<AtomicUsize>,
    /// Challenges the relay (or the proxy) sent to the client.
    challenges: Arc<Mutex<Vec<String>>>,
    /// AUTH events the client sent to the relay.
    answers: Arc<Mutex<Vec<Event>>>,
}

impl AuthLog {
    fn client_said(&self, text: &str) {
        if let Ok(ClientMessage::Auth(event)) = ClientMessage::from_json(text) {
            self.answers.lock().unwrap().push(event.into_owned());
        }
    }

    fn relay_said(&self, text: &str) {
        if let Ok(RelayMessage::Auth { challenge }) = RelayMessage::from_json(text) {
            self.challenges.lock().unwrap().push(challenge.into_owned());
        }
    }

    fn challenges(&self) -> usize {
        self.challenges.lock().unwrap().len()
    }

    fn answer_keys(&self) -> Vec<PublicKey> {
        self.answers
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.pubkey)
            .collect()
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug)]
enum Inject {
    Text(String),
    /// Sends this many distinct challenges back to back.
    Flood(usize),
}

/// A real LocalRelay behind a recording proxy. The relay is never bound itself:
/// it is built with the proxy's address, so it checks AUTH against the URL the
/// client actually used, and it serves each proxied connection in memory.
struct AuthRelay {
    relay: LocalRelay,
    url: String,
    log: AuthLog,
    inject: broadcast::Sender<Inject>,
    task: JoinHandle<()>,
}

impl AuthRelay {
    async fn start(builder: LocalRelayBuilder, challenge_on_connect: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let relay = builder.addr(address.ip()).port(address.port()).build();
        let url = format!("ws://{address}");
        let log = AuthLog::default();
        let (inject, _) = broadcast::channel(64);
        let task = tokio::spawn(serve(
            listener,
            relay.clone(),
            log.clone(),
            inject.clone(),
            challenge_on_connect,
        ));
        Self {
            relay,
            url,
            log,
            inject,
            task,
        }
    }

    /// AUTH for every read and write, like a private paid relay.
    async fn both() -> Self {
        Self::start(
            LocalRelay::builder().nip42(LocalRelayBuilderNip42::read_and_write()),
            false,
        )
        .await
    }

    /// Like `both`, and it also challenges every new connection at once, as
    /// many relays do, before the client has asked for anything.
    async fn eager() -> Self {
        Self::start(
            LocalRelay::builder().nip42(LocalRelayBuilderNip42::read_and_write()),
            true,
        )
        .await
    }

    /// A NIP-17 inbox relay: gift wraps only for the signed-in recipient.
    async fn inbox() -> Self {
        Self::start(
            LocalRelay::builder()
                .nip42(LocalRelayBuilderNip42::read_and_write())
                .auth_dm(true),
            true,
        )
        .await
    }

    async fn writes_only() -> Self {
        Self::start(
            LocalRelay::builder().nip42(LocalRelayBuilderNip42::write()),
            true,
        )
        .await
    }

    fn entry(&self, read: bool, write: bool) -> RelayEntry {
        RelayEntry::public(&self.url, read, write)
    }

    fn private_entry(&self) -> RelayEntry {
        RelayEntry {
            private: true,
            ..self.entry(true, true)
        }
    }
}

impl Drop for AuthRelay {
    fn drop(&mut self) {
        self.task.abort();
        self.relay.shutdown();
    }
}

async fn serve(
    listener: TcpListener,
    relay: LocalRelay,
    log: AuthLog,
    inject: broadcast::Sender<Inject>,
    challenge_on_connect: bool,
) {
    let mut sessions = JoinSet::new();
    while let Ok((socket, peer)) = listener.accept().await {
        // Subscribe before counting: an injection after the count reaches it.
        let mut injected = inject.subscribe();
        let index = log.connections.fetch_add(1, Ordering::SeqCst);
        let relay = relay.clone();
        let log = log.clone();
        sessions.spawn(async move {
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
            let (mut to_relay, mut from_relay) = upstream.split();
            if challenge_on_connect {
                let text = format!(r#"["AUTH","proxy-connect-{index}"]"#);
                log.relay_said(&text);
                if to_client.send(WsMessage::Text(text.into())).await.is_err() {
                    return;
                }
            }
            loop {
                tokio::select! {
                    message = from_client.next() => {
                        let Some(Ok(message)) = message else { break };
                        if let WsMessage::Text(text) = &message {
                            log.client_said(text.as_str());
                        }
                        if to_relay.send(message).await.is_err() {
                            break;
                        }
                    }
                    message = from_relay.next() => {
                        let Some(Ok(message)) = message else { break };
                        if let WsMessage::Text(text) = &message {
                            log.relay_said(text.as_str());
                        }
                        if to_client.send(message).await.is_err() {
                            break;
                        }
                    }
                    injection = injected.recv() => {
                        let texts = match injection {
                            Ok(Inject::Text(text)) => vec![text],
                            Ok(Inject::Flood(count)) => (0..count)
                                .map(|n| format!(r#"["AUTH","flood-{index}-{n}"]"#))
                                .collect(),
                            Err(_) => continue,
                        };
                        for text in texts {
                            log.relay_said(&text);
                            if to_client.send(WsMessage::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
            session.abort();
        });
    }
}

fn social_config(dir: &TempDir, defaults: Vec<RelayEntry>, discovery: Vec<String>) -> SocialConfig {
    SocialConfig {
        data_dir: dir.0.clone(),
        default_relays: defaults,
        discovery_relays: discovery,
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        signer_timeout: Duration::from_secs(3),
    }
}

fn save_private(dir: &TempDir, relays: Vec<RelayEntry>) {
    RelayPrivacyStore::new(&dir.0)
        .save(&RelayPrivacy {
            version: 1,
            private_only: false,
            private_relays: relays,
        })
        .unwrap();
}

fn save_own_list(dir: &TempDir, owner: &PublicKey, relays: Vec<RelayEntry>) {
    let mut state = StoredSocial::empty(owner);
    state.local_relays = Some(relays);
    SnapshotStore::new(&dir.0).save(&state).unwrap();
}

fn signal_config(dir: &TempDir, discovery: Vec<String>) -> SignalConfig {
    SignalConfig {
        data_dir: dir.0.clone(),
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        discovery_relays: discovery,
    }
}

fn inbox_list(recipient: &Keys, url: &str) -> Event {
    EventBuilder::new(Kind::InboxRelays, "")
        .tags([Tag::parse(["relay", url]).unwrap()])
        .finalize(recipient)
        .unwrap()
}

fn invite(sender: &Keys, recipient: &Keys, id: &str) -> Event {
    let now = nosblox_social::util::unix_now();
    let message = SignalMessage::Invite {
        v: 1,
        id: id.into(),
        sent_at: now,
        expires_at: now + 3600,
        invite_id: id.into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: None,
    };
    seal(sender, &recipient.public_key(), &message).unwrap()
}

fn report<'a>(reports: &'a [RelayAuthReport], relay: &AuthRelay) -> &'a RelayAuthReport {
    reports
        .iter()
        .find(|report| report.url == relay.url)
        .unwrap_or_else(|| panic!("no AUTH report for {}", relay.url))
}

fn failure<'a>(failures: &'a [RelayFailure], relay: &AuthRelay) -> &'a str {
    &failures
        .iter()
        .find(|failure| failure.url == relay.url)
        .unwrap_or_else(|| panic!("no failure for {}", relay.url))
        .error
}

fn only_owner(log: &AuthLog, owner: &Keys) {
    let keys = log.answer_keys();
    assert!(!keys.is_empty(), "an own relay was not answered");
    assert!(keys.iter().all(|key| *key == owner.public_key()));
}

async fn wait_until(mut done: impl FnMut() -> bool) {
    tokio::time::timeout(TIMEOUT * 2, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("condition not reached in time");
}

/// Defaults and discovery never see the owner's key, even when they challenge
/// on connect; private relays and the player's own list do. A relay that is not
/// answered fails alone, with its own code.
#[tokio::test]
async fn social_client_answers_only_own_and_private_relays() {
    let owner = Keys::generate();
    let default = AuthRelay::eager().await;
    let discovery = AuthRelay::eager().await;
    let private = AuthRelay::both().await;
    let dir = TempDir::new();
    save_private(&dir, vec![private.private_entry()]);
    let service = SocialService::start(
        social_config(
            &dir,
            vec![default.entry(true, true)],
            vec![discovery.url.clone()],
        ),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    assert_eq!(service.own_relays().await, vec![private.url.clone()]);
    let sync = service.sync().await.unwrap();
    assert_eq!(sync.answered, vec![private.url.clone()]);
    assert_eq!(failure(&sync.failed, &default), REQUIRED);
    assert_eq!(failure(&sync.failed, &discovery), REQUIRED);
    let reports = service.relay_auth();
    assert!(!report(&reports, &default).answerable);
    assert_eq!(report(&reports, &default).sent, 0);
    assert!(report(&reports, &default).not_answered >= 1);
    assert_eq!(report(&reports, &discovery).sent, 0);
    assert!(report(&reports, &private).answerable);
    assert_eq!(report(&reports, &private).accepted, 1);
    service.shutdown().await;

    // With the player's own saved list the defaults are not in use at all.
    let own = AuthRelay::eager().await;
    let dir = TempDir::new();
    save_private(&dir, vec![private.private_entry()]);
    save_own_list(&dir, &owner.public_key(), vec![own.entry(true, true)]);
    let service = SocialService::start(
        social_config(
            &dir,
            vec![default.entry(true, true)],
            vec![discovery.url.clone()],
        ),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    let mut expected = vec![own.url.clone(), private.url.clone()];
    expected.sort();
    assert_eq!(service.own_relays().await, expected);
    let sync = service.sync().await.unwrap();
    assert_eq!(sync.answered, expected);
    assert_eq!(failure(&sync.failed, &discovery), REQUIRED);
    service.shutdown().await;

    assert!(default.log.challenges() > 0 && discovery.log.challenges() > 0);
    assert!(default.log.answer_keys().is_empty());
    assert!(discovery.log.answer_keys().is_empty());
    only_owner(&private.log, &owner);
    only_owner(&own.log, &owner);
}

/// Writes: a default relay that requires sign-in to publish rejects only itself.
#[tokio::test]
async fn social_publish_signs_in_to_own_write_relays_only() {
    let owner = Keys::generate();
    let default = AuthRelay::writes_only().await;
    let private = AuthRelay::writes_only().await;
    let dir = TempDir::new();
    save_private(&dir, vec![private.private_entry()]);
    let service = SocialService::start(
        social_config(&dir, vec![default.entry(true, true)], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    let published = service
        .update_profile(ProfileEdit {
            name: Some("Emma".into()),
            ..ProfileEdit::default()
        })
        .await
        .unwrap();
    assert_eq!(published.accepted_by, vec![private.url.clone()]);
    assert_eq!(failure(&published.rejected_by, &default), REQUIRED);
    service.shutdown().await;
    assert!(default.log.answer_keys().is_empty());
    only_owner(&private.log, &owner);
}

/// A relay the player adds in a save is theirs during that save: a new relay that
/// requires sign-in to write accepts the save's relay list (S8.1 wave 2).
#[tokio::test]
async fn a_relay_added_in_a_save_is_signed_in_during_that_save() {
    let owner = Keys::generate();
    let kept = AuthRelay::eager().await;
    let added = AuthRelay::writes_only().await;
    let dir = TempDir::new();
    save_own_list(&dir, &owner.public_key(), vec![kept.entry(true, true)]);
    let service = SocialService::start(
        social_config(&dir, vec![], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    let saved = service
        .set_relays(vec![kept.entry(true, true), added.entry(true, true)])
        .await
        .unwrap();
    assert!(saved.accepted_by.contains(&added.url), "{saved:?}");
    service.shutdown().await;
    only_owner(&added.log, &owner);
    assert!(!added.log.answer_keys().is_empty());
}

/// Watch-only identities cannot answer and remote-signer identities do not,
/// even on their own and private relays.
#[tokio::test]
async fn remote_and_watch_only_identities_never_answer() {
    let owner = Keys::generate();
    let own = AuthRelay::eager().await;
    let private = AuthRelay::eager().await;
    let down = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let signer_relay = format!("ws://{}", down.local_addr().unwrap());
    drop(down);
    let identities = [
        LoadedIdentity::ReadOnly(owner.public_key()),
        LoadedIdentity::Remote(RemoteIdentity {
            user: owner.public_key(),
            signer: Keys::generate().public_key(),
            relays: vec![signer_relay],
            client_keys: Keys::generate(),
            connect_secret: None,
        }),
    ];
    for identity in identities {
        let dir = TempDir::new();
        save_private(&dir, vec![private.private_entry()]);
        save_own_list(&dir, &owner.public_key(), vec![own.entry(true, true)]);
        let service = SocialService::start(social_config(&dir, vec![], vec![]), identity.clone())
            .await
            .unwrap();
        // Every relay failed on sign-in, so that is the operation's error (S8.1).
        let error = service.sync().await.unwrap_err();
        assert_eq!(error.code, nosblox_social::ErrorCode::RelayAuthRequired);
        let reports = service.relay_auth();
        for relay in [&own, &private] {
            assert!(!report(&reports, relay).answerable);
            assert_eq!(report(&reports, relay).sent, 0);
            assert!(report(&reports, relay).not_answered >= 1);
        }
        service.shutdown().await;

        let dir = TempDir::new();
        let signal = SignalService::start(
            signal_config(&dir, vec![]),
            identity,
            vec![private.private_entry(), own.entry(true, true)],
            HashSet::new(),
        )
        .await
        .unwrap();
        signal
            .set_relays_with_own(
                vec![private.private_entry(), own.entry(true, true)],
                vec![own.url.clone()],
            )
            .await
            .unwrap();
        // Neither identity can read an inbox, so this fails before any relay.
        assert!(signal.sync_inbox().await.is_err());
        assert!(signal.relay_auth().iter().all(|report| !report.answerable));
        signal.shutdown().await;
    }
    // Both relays challenged every connection; no key ever answered.
    assert!(own.log.challenges() >= 4 && private.log.challenges() >= 4);
    assert!(own.log.answer_keys().is_empty());
    assert!(private.log.answer_keys().is_empty());
}

/// Signaling answers its private relays and the public relays named as the
/// player's own; never undeclared public relays (they may be defaults),
/// discovery, or a recipient's inbox relay contacted for one send, even though
/// each of them challenges on connect.
#[tokio::test]
async fn signaling_answers_private_and_own_relays_never_temporary_ones() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let private = AuthRelay::inbox().await;
    let own = AuthRelay::inbox().await;
    let undeclared = AuthRelay::inbox().await;
    let discovery = AuthRelay::eager().await;
    let recipient = AuthRelay::eager().await;
    for (relay, id) in [
        (&private, "11111111111111111111111111111111"),
        (&own, "22222222222222222222222222222222"),
        (&undeclared, "33333333333333333333333333333333"),
    ] {
        relay
            .relay
            .add_event(invite(&peer, &owner, id))
            .await
            .unwrap();
    }
    own.relay
        .add_event(inbox_list(&peer, &recipient.url))
        .await
        .unwrap();
    let relays = vec![
        private.private_entry(),
        own.entry(true, true),
        undeclared.entry(true, true),
    ];
    let dir = TempDir::new();
    let signal = SignalService::start(
        signal_config(&dir, vec![discovery.url.clone()]),
        LoadedIdentity::Local(owner.clone()),
        relays.clone(),
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    signal
        .set_relays_with_own(relays.clone(), vec![own.url.clone()])
        .await
        .unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert_eq!(inbox.accepted, 2);
    let mut answered = vec![private.url.clone(), own.url.clone()];
    answered.sort();
    assert_eq!(inbox.answered, answered);
    assert_eq!(failure(&inbox.failed, &undeclared), REQUIRED);

    let sent = signal
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    let delivery = &sent.recipients[0];
    assert_eq!(delivery.inbox_source, "nip17");
    // The private write relay signs in; the recipient's inbox relay fails alone.
    assert_eq!(delivery.accepted_by, vec![private.url.clone()]);
    assert_eq!(failure(&delivery.rejected_by, &recipient), REQUIRED);
    let reports = signal.relay_auth();
    for relay in [&undeclared, &discovery, &recipient] {
        assert!(!report(&reports, relay).answerable);
        assert_eq!(report(&reports, relay).sent, 0);
    }
    assert!(report(&reports, &recipient).challenges >= 1);

    // The caller stops naming the public relay as the player's own (for
    // example the list fell back to defaults): its signed-in connection closes
    // and the fresh one never answers.
    let answers = own.log.answer_keys().len();
    let connections = own.log.connections();
    signal.set_relays(relays).await.unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert_eq!(inbox.answered, vec![private.url.clone()]);
    assert_eq!(failure(&inbox.failed, &own), REQUIRED);
    assert!(
        own.log.connections() > connections,
        "signed-in connection kept"
    );
    assert_eq!(own.log.answer_keys().len(), answers);
    assert!(!report(&signal.relay_auth(), &own).answerable);

    // No relay left that nosblox signs in to: the sync says sign-in, not that
    // no inbox relay answered (S8.1 wave 2).
    signal
        .set_relays(vec![own.entry(true, true), undeclared.entry(true, true)])
        .await
        .unwrap();
    assert_eq!(
        signal.sync_inbox().await.unwrap_err().code,
        nosblox_social::ErrorCode::RelayAuthRequired
    );
    signal.shutdown().await;

    for relay in [&undeclared, &discovery, &recipient] {
        assert!(relay.log.challenges() > 0);
        assert!(
            relay.log.answer_keys().is_empty(),
            "{} saw a key",
            relay.url
        );
    }
    only_owner(&private.log, &owner);
    only_owner(&own.log, &owner);
}

/// A relay that leaves the player's list closes its signed-in connection; it
/// is still used (here as a discovery relay) on a fresh connection that never
/// carries the identity, and fails alone with the sign-in code.
#[tokio::test]
async fn relay_removed_from_own_list_drops_its_signed_in_connection() {
    let owner = Keys::generate();
    let shared = AuthRelay::both().await;
    let private = AuthRelay::both().await;
    let dir = TempDir::new();
    save_private(&dir, vec![private.private_entry()]);
    save_own_list(&dir, &owner.public_key(), vec![shared.entry(true, true)]);
    let service = SocialService::start(
        social_config(&dir, vec![], vec![shared.url.clone()]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    let sync = service.sync().await.unwrap();
    assert!(sync.answered.contains(&shared.url));
    let answers = shared.log.answer_keys().len();
    assert_eq!(answers, 1);
    let before = shared.log.connections();

    // The player replaces it with another relay of theirs.
    let other = AuthRelay::writes_only().await;
    service
        .set_relays(vec![private.private_entry(), other.entry(true, true)])
        .await
        .unwrap();
    assert!(!service.own_relays().await.contains(&shared.url));
    let sync = service.sync().await.unwrap();
    assert_eq!(failure(&sync.failed, &shared), REQUIRED);
    assert!(
        shared.log.connections() > before,
        "signed-in connection kept"
    );
    assert_eq!(shared.log.answer_keys().len(), answers);
    let reports = service.relay_auth();
    assert!(!report(&reports, &shared).answerable);
    service.shutdown().await;
}

/// Endless and oversized challenges keep a bounded report; sign-in still works.
#[tokio::test]
async fn endless_and_huge_challenges_stay_bounded() {
    let owner = Keys::generate();
    let own = AuthRelay::both().await;
    let dir = TempDir::new();
    save_own_list(&dir, &owner.public_key(), vec![own.entry(true, true)]);
    let service = SocialService::start(
        social_config(&dir, vec![], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    wait_until(|| own.log.connections() >= 1).await;
    own.inject.send(Inject::Flood(10_000)).unwrap();
    for size in [nosblox_social::auth::MAX_AUTH_CHALLENGE_BYTES + 1, 1 << 20] {
        own.inject
            .send(Inject::Text(format!(r#"["AUTH","{}"]"#, "x".repeat(size))))
            .unwrap();
    }
    wait_until(|| {
        service
            .relay_auth()
            .iter()
            .any(|report| report.challenges >= 10_002)
    })
    .await;
    let reports = service.relay_auth();
    let flooded = report(&reports, &own);
    assert_eq!(flooded.oversized, 2);
    assert_eq!(flooded.sent, 0);
    assert!(flooded.recent.len() <= nosblox_social::auth::MAX_AUTH_RECORDS);
    let sync = service.sync().await.unwrap();
    assert_eq!(sync.answered, vec![own.url.clone()]);
    let reports = service.relay_auth();
    let flooded = report(&reports, &own);
    assert_eq!((flooded.sent, flooded.accepted), (1, 1));
    assert!(flooded.recent.len() <= nosblox_social::auth::MAX_AUTH_RECORDS);
    assert_eq!(
        flooded.recent.last().map(|record| record.outcome),
        Some(AuthOutcome::Accepted)
    );
    // One answer, to the relay's own challenge, not to any flooded one.
    let answers = own.log.answers.lock().unwrap().clone();
    assert_eq!(answers.len(), 1);
    assert!(!answers[0].tags.iter().any(|tag| {
        tag.as_slice()
            .iter()
            .any(|value| value.starts_with("flood-"))
    }));
    service.shutdown().await;
}
