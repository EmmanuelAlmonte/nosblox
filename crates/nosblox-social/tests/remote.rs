use nosblox_social::remote;
use nosblox_social::snapshot::SNAPSHOT_FILE;
use nosblox_social::{
    ErrorCode, LoadedIdentity, ProfileEdit, RelayEntry, RemoteIdentity, SocialConfig, SocialService,
};
#[cfg(windows)]
use nosblox_social::{IdentityKind, IdentityStore};
use nostr::event::{Event, Kind};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip46::{NostrConnectMessage, NostrConnectRequest, NostrConnectUri};
use nostr_connect::signer::{
    NostrConnectKeys, NostrConnectRemoteSigner, NostrConnectSignerActions,
};
use nostr_sdk::client::Client;
use nostr_sdk::local_relay::LocalRelay;
use nostr_sdk::prelude::ClientNotification;
use std::fs;
use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(3);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-social-remote-{}-{}-{}",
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

struct Actions {
    reject_sign: bool,
    connects: Arc<Mutex<Vec<bool>>>,
    public_key_requests: Arc<AtomicUsize>,
    signature_requests: Arc<AtomicUsize>,
}

impl NostrConnectSignerActions for Actions {
    fn approve(&self, _client: &PublicKey, request: &NostrConnectRequest) -> bool {
        match request {
            NostrConnectRequest::Connect { secret, .. } => {
                self.connects.lock().unwrap().push(secret.is_some());
            }
            NostrConnectRequest::GetPublicKey => {
                self.public_key_requests.fetch_add(1, Ordering::Relaxed);
            }
            NostrConnectRequest::SignEvent(_) => {
                self.signature_requests.fetch_add(1, Ordering::Relaxed);
                return !self.reject_sign;
            }
            _ => {}
        }
        true
    }
}

struct Fixture {
    relay: LocalRelay,
    client: Client,
    signer: NostrConnectRemoteSigner,
    task: JoinHandle<()>,
    user: PublicKey,
    url: String,
    public_key_requests: Arc<AtomicUsize>,
    signature_requests: Arc<AtomicUsize>,
    connects: Arc<Mutex<Vec<bool>>>,
}

impl Fixture {
    async fn new(reject_sign: bool, secret: Option<String>) -> Self {
        let relay = LocalRelay::new();
        relay.run().await.unwrap();
        let url = relay
            .url()
            .await
            .to_string()
            .trim_end_matches('/')
            .to_string();
        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        let user = Keys::generate();
        let signer = NostrConnectRemoteSigner::new(
            NostrConnectKeys::new(Keys::generate(), user.clone()),
            [url.as_str()],
            secret,
            None,
        )
        .unwrap();
        let public_key_requests = Arc::new(AtomicUsize::new(0));
        let signature_requests = Arc::new(AtomicUsize::new(0));
        let connects = Arc::new(Mutex::new(Vec::new()));
        let actions = Actions {
            reject_sign,
            connects: connects.clone(),
            public_key_requests: public_key_requests.clone(),
            signature_requests: signature_requests.clone(),
        };
        let server = signer.clone();
        let task = tokio::spawn(async move { server.serve(actions).await.unwrap() });
        // The signer subscribes with `since(now)`; a request created before that
        // subscription exists can fall in an earlier second and never reach it.
        // A real signer app is already listening, so give this one time to subscribe.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        Self {
            relay,
            client,
            signer,
            task,
            user: user.public_key(),
            url,
            public_key_requests,
            signature_requests,
            connects,
        }
    }

    fn config(&self, dir: &TempDir) -> SocialConfig {
        config(dir, &self.url)
    }

    fn identity(&self) -> RemoteIdentity {
        RemoteIdentity {
            user: self.user,
            signer: *self.signer.bunker_uri().remote_signer_public_key().unwrap(),
            relays: vec![self.url.clone()],
            client_keys: Keys::generate(),
            connect_secret: None,
        }
    }

    async fn events(&self, owner: PublicKey) -> Vec<Event> {
        self.client
            .fetch_events(Filter::new().author(owner).kinds([
                Kind::ContactList,
                Kind::Metadata,
                Kind::RelayList,
            ]))
            .timeout(TIMEOUT)
            .await
            .unwrap()
            .into_iter()
            .collect()
    }

    async fn shutdown(self) {
        self.task.abort();
        // Wait for the task to release its client before stopping the test relay.
        let _ = self.task.await;
        self.client.shutdown().await;
        self.relay.shutdown();
    }
}

fn config(dir: &TempDir, url: &str) -> SocialConfig {
    SocialConfig {
        data_dir: dir.0.clone(),
        default_relays: vec![RelayEntry {
            url: url.into(),
            read: true,
            write: true,
        }],
        discovery_relays: vec![],
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        signer_timeout: TIMEOUT,
    }
}

#[tokio::test]
async fn connect_asks_signer_for_user_key() {
    let dir = TempDir::new();
    let fixture = Fixture::new(false, Some("single-use-test-secret".into())).await;
    let identity = remote::connect(
        &format!("  {}  ", fixture.signer.bunker_uri()),
        &fixture.config(&dir),
        None,
    )
    .await
    .unwrap();
    assert_eq!(identity.user, fixture.user);
    assert_eq!(
        identity.relays.as_slice(),
        std::slice::from_ref(&fixture.url)
    );
    assert_eq!(fixture.public_key_requests.load(Ordering::Relaxed), 1);
    fixture.shutdown().await;
}

#[tokio::test]
async fn remote_service_signs_all_social_operations_and_confirms_once() {
    let dir = TempDir::new();
    let fixture = Fixture::new(false, None).await;
    let service = SocialService::start_with(
        fixture.config(&dir),
        LoadedIdentity::Remote(fixture.identity()),
        None,
    )
    .await
    .unwrap();
    assert_eq!(fixture.public_key_requests.load(Ordering::Relaxed), 0);
    let target = Keys::generate().public_key();
    let report = service
        .follow(&target.to_hex(), Some("friend".into()))
        .await
        .unwrap();
    assert_eq!(report.snapshot.contacts[0].pubkey, target.to_hex());
    let events = fixture.events(fixture.user).await;
    let follow = events
        .iter()
        .find(|event| event.kind == Kind::ContactList)
        .unwrap();
    assert_eq!(follow.pubkey, fixture.user);
    assert!(follow.verify().is_ok());
    assert_eq!(
        follow.tags.first().unwrap().as_slice(),
        ["p", &target.to_hex(), "", "friend"]
    );
    let report = service
        .update_profile(ProfileEdit {
            name: Some("Remote player".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        report.snapshot.own_profile.unwrap().name.as_deref(),
        Some("Remote player")
    );
    service
        .set_relays(fixture.config(&dir).default_relays)
        .await
        .unwrap();
    assert!(
        service
            .unfollow(&target.to_hex())
            .await
            .unwrap()
            .snapshot
            .contacts
            .is_empty()
    );
    assert_eq!(fixture.public_key_requests.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.signature_requests.load(Ordering::Relaxed), 4);
    let events = fixture.events(fixture.user).await;
    assert!(events.iter().any(|event| event.kind == Kind::Metadata));
    assert!(events.iter().any(|event| event.kind == Kind::RelayList));
    assert!(
        events
            .iter()
            .all(|event| event.pubkey == fixture.user && event.verify().is_ok())
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn rejected_signature_changes_nothing() {
    let dir = TempDir::new();
    let fixture = Fixture::new(true, None).await;
    let service = SocialService::start(
        fixture.config(&dir),
        LoadedIdentity::Remote(fixture.identity()),
    )
    .await
    .unwrap();
    let before = service.snapshot().await;
    let error = service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RemoteSignerRejected);
    assert_eq!(service.snapshot().await, before);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    assert!(fixture.events(fixture.user).await.is_empty());
    assert_eq!(fixture.signature_requests.load(Ordering::Relaxed), 1);
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn swapped_user_is_rejected_before_signing() {
    let dir = TempDir::new();
    let fixture = Fixture::new(false, None).await;
    let mut identity = fixture.identity();
    identity.user = Keys::generate().public_key();
    identity.connect_secret = Some("unused-mismatch-secret".into());
    let owner = identity.user;
    let service = SocialService::start(fixture.config(&dir), LoadedIdentity::Remote(identity))
        .await
        .unwrap();
    let before = service.snapshot().await;
    let error = service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RemoteSignerMismatch);
    assert_eq!(service.snapshot().await, before);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    assert!(fixture.events(owner).await.is_empty());
    assert!(fixture.events(fixture.user).await.is_empty());
    assert_eq!(fixture.signature_requests.load(Ordering::Relaxed), 0);
    assert_eq!(*fixture.connects.lock().unwrap(), [false]);
    service.shutdown().await;
    fixture.shutdown().await;
}

#[tokio::test]
async fn absent_signer_times_out_and_service_start_does_not_wait() {
    let dir = TempDir::new();
    let relay = LocalRelay::new();
    relay.run().await.unwrap();
    let url = relay.url().await;
    let config = config(&dir, url.as_str());
    let signer_keys = Keys::generate();
    let identity = RemoteIdentity {
        user: Keys::generate().public_key(),
        signer: signer_keys.public_key(),
        relays: vec![url.to_string()],
        client_keys: Keys::generate(),
        connect_secret: Some("absent-signer-test-secret".into()),
    };
    let uri = NostrConnectUri::Bunker {
        remote_signer_public_key: identity.signer,
        relays: vec![url],
        secret: Some("absent-signer-test-secret".into()),
    };
    let started = Instant::now();
    let error = remote::connect(&uri.to_string(), &config, None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::RemoteSignerUnreachable);
    assert!(!error.to_string().contains("absent-signer-test-secret"));
    assert!(started.elapsed() <= TIMEOUT + Duration::from_secs(2));
    let client_key = identity.client_keys.public_key();
    let observer = Client::default();
    observer
        .add_relay(uri.relays()[0].clone())
        .and_connect()
        .await
        .unwrap();
    let mut notifications = observer.notifications();
    observer
        .subscribe(Filter::new().author(client_key).kind(Kind::NostrConnect))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let service = tokio::time::timeout(
        Duration::from_secs(1),
        SocialService::start_with(config, LoadedIdentity::Remote(identity), None),
    )
    .await
    .expect("Service startup must not wait for signer approval")
    .unwrap();
    let before = service.snapshot().await;
    let error = service
        .follow(&Keys::generate().public_key().to_hex(), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RemoteSignerUnreachable);
    assert!(!error.to_string().contains("absent-signer-test-secret"));
    assert_eq!(service.snapshot().await, before);
    assert!(!dir.0.join(SNAPSHOT_FILE).exists());
    let mut requests = Vec::new();
    while let Ok(Some(notification)) = tokio::time::timeout(
        Duration::from_millis(100),
        poll_fn(|cx| notifications.as_mut().poll_next(cx)),
    )
    .await
    {
        if let ClientNotification::Event { event, .. } = notification {
            requests.push(event);
        }
    }
    assert_eq!(requests.len(), 1);
    for event in requests {
        let plain =
            nostr::nips::nip44::decrypt(signer_keys.secret_key(), &event.pubkey, &event.content)
                .unwrap();
        let request = NostrConnectMessage::from_json(plain)
            .unwrap()
            .to_request()
            .unwrap();
        assert!(matches!(
            request,
            NostrConnectRequest::Connect { secret: None, .. }
        ));
    }
    observer.shutdown().await;
    service.shutdown().await;
    relay.shutdown();
}

#[tokio::test]
async fn invalid_signer_uris_hide_the_secret() {
    let dir = TempDir::new();
    let config = config(&dir, "ws://127.0.0.1:1");
    let pk = Keys::generate().public_key().to_hex();
    let client_uri = NostrConnectUri::client_with_secret(
        Keys::generate().public_key(),
        [nostr::types::RelayUrl::parse("ws://127.0.0.1:1").unwrap()],
        "nosblox test",
        "uri-test-secret",
    );
    let mut too_many = format!("bunker://{pk}?secret=uri-test-secret");
    for port in 1..=5 {
        too_many.push_str(&format!("&relay=ws://127.0.0.1:{port}"));
    }
    for uri in [
        client_uri.to_string(),
        "garbage uri-test-secret".into(),
        format!("bunker://{pk}?relay=https://example.com&secret=uri-test-secret"),
        too_many,
        format!("bunker://{pk}?secret=uri-test-secret"),
    ] {
        let error = remote::connect(&uri, &config, None).await.err().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidSignerUri);
        assert!(!error.to_string().contains("uri-test-secret"));
    }
}

#[cfg(windows)]
#[tokio::test]
async fn stored_signer_with_secret_reconnects_with_one_fallback() {
    stored_service(Some("reconnect-test-secret".into()), false).await;
}

#[cfg(windows)]
#[tokio::test]
async fn stored_signer_without_secret_reconnects_once() {
    stored_service(None, false).await;
}

#[cfg(windows)]
#[tokio::test]
async fn legacy_identity_cannot_reconnect_to_signer_requiring_secret() {
    stored_service(Some("legacy-test-secret".into()), true).await;
}

#[cfg(windows)]
async fn stored_service(secret: Option<String>, legacy: bool) {
    let dir = TempDir::new();
    let fixture = Fixture::new(false, secret.clone()).await;
    let config = fixture.config(&dir);
    let identity = remote::connect(&fixture.signer.bunker_uri().to_string(), &config, None)
        .await
        .unwrap();
    assert!(identity.connect_secret == secret);
    assert_eq!(*fixture.connects.lock().unwrap(), [secret.is_some()]);
    let store = IdentityStore::windows(dir.0.clone());
    store.store_remote(&identity).unwrap();
    if legacy {
        let path = dir.0.join("identity.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        json["remote"]
            .as_object_mut()
            .unwrap()
            .remove("protectedConnectSecret");
        fs::write(path, serde_json::to_vec(&json).unwrap()).unwrap();
    }
    let loaded = store.load().unwrap().unwrap();
    let LoadedIdentity::Remote(remote) = &loaded else {
        panic!("Expected a remote identity")
    };
    assert!(remote.connect_secret == if legacy { None } else { secret.clone() });
    let service = SocialService::start(config, loaded).await.unwrap();
    let before = service.snapshot().await;
    let target = Keys::generate().public_key();
    let result = service.follow(&target.to_hex(), None).await;
    if legacy {
        assert_eq!(result.unwrap_err().code, ErrorCode::RemoteSignerRejected);
        assert_eq!(service.snapshot().await, before);
        assert!(!dir.0.join(SNAPSHOT_FILE).exists());
        assert!(fixture.events(fixture.user).await.is_empty());
        assert_eq!(fixture.signature_requests.load(Ordering::Relaxed), 0);
    } else {
        let report = result.unwrap();
        assert_eq!(report.snapshot.contacts[0].pubkey, target.to_hex());
        assert!(!report.accepted_by.is_empty());
        service
            .update_profile(ProfileEdit {
                name: Some("Restarted player".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(fixture.signature_requests.load(Ordering::Relaxed), 2);
    }
    let expected = if secret.is_some() && !legacy {
        vec![true, false, true]
    } else {
        vec![secret.is_some(), false]
    };
    assert_eq!(*fixture.connects.lock().unwrap(), expected);
    assert_eq!(
        fixture.public_key_requests.load(Ordering::Relaxed),
        if legacy { 1 } else { 2 }
    );
    service.shutdown().await;
    fixture.shutdown().await;
}

#[cfg(windows)]
fn stored_remote() -> RemoteIdentity {
    RemoteIdentity {
        user: Keys::generate().public_key(),
        signer: Keys::generate().public_key(),
        relays: vec!["ws://127.0.0.1:1".into()],
        client_keys: Keys::generate(),
        connect_secret: None,
    }
}

#[cfg(windows)]
#[test]
fn dpapi_remote_identity_round_trip_and_backup_refusal() {
    round_trip(None);
    round_trip(Some("protected-connect-test-secret-🗝".into()));
    round_trip(Some(String::new()));
}

#[cfg(windows)]
fn round_trip(connect_secret: Option<String>) {
    let dir = TempDir::new();
    let store = IdentityStore::windows(dir.0.clone());
    let mut remote = stored_remote();
    remote.connect_secret = connect_secret;
    let summary = store.store_remote(&remote).unwrap();
    assert_eq!(summary.kind, IdentityKind::Remote);
    assert_eq!(summary.pubkey, remote.user.to_hex());
    let loaded = store.load().unwrap().unwrap();
    assert!(loaded.can_sign());
    assert!(loaded.keys().is_none());
    let LoadedIdentity::Remote(loaded) = loaded else {
        panic!("Expected a remote identity")
    };
    assert_eq!(loaded.user, remote.user);
    assert_eq!(loaded.signer, remote.signer);
    assert_eq!(loaded.relays, remote.relays);
    assert!(loaded.client_keys.secret_key() == remote.client_keys.secret_key());
    assert!(loaded.connect_secret == remote.connect_secret);
    let bytes = fs::read(dir.0.join("identity.json")).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let secret = zeroize::Zeroizing::new(remote.client_keys.secret_key().to_secret_hex());
    assert!(!text.contains(secret.as_str()));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        json["remote"].get("protectedConnectSecret").is_some(),
        remote.connect_secret.is_some()
    );
    if let Some(secret) = &remote.connect_secret {
        if !secret.is_empty() {
            assert!(!text.contains(secret));
        }
        assert!(
            json["remote"]["protectedConnectSecret"]
                .as_str()
                .unwrap()
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        );
    }
    assert_eq!(
        store.store_remote(&remote).unwrap_err().code,
        ErrorCode::IdentityExists
    );
    assert_eq!(
        store.export_backup("password123").unwrap_err().code,
        ErrorCode::IdentityRemote
    );
    assert_eq!(
        store.export_backup("").unwrap_err().code,
        ErrorCode::IdentityRemote
    );
}

#[cfg(windows)]
#[test]
fn corrupt_remote_identity_is_rejected_and_preserved() {
    let dir = TempDir::new();
    let store = IdentityStore::windows(dir.0.clone());
    store.store_remote(&stored_remote()).unwrap();
    let path = dir.0.join("identity.json");
    let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut cases = Vec::new();
    for field in ["version", "kind", "pubkey", "protectedSecret", "remote"] {
        let mut broken = valid.clone();
        broken.as_object_mut().unwrap().remove(field);
        cases.push(broken);
    }
    for field in ["signer", "relays"] {
        let mut broken = valid.clone();
        broken["remote"].as_object_mut().unwrap().remove(field);
        cases.push(broken);
    }
    for (field, value) in [
        ("extra", serde_json::json!(true)),
        ("version", serde_json::json!(2)),
        ("kind", serde_json::json!("local")),
        ("pubkey", serde_json::json!("gg".repeat(32))),
        ("pubkey", serde_json::json!("AA".repeat(32))),
        ("protectedSecret", serde_json::json!("00")),
        ("protectedSecret", serde_json::json!("0")),
        ("protectedSecret", serde_json::json!("FF")),
        ("protectedSecret", serde_json::Value::Null),
        ("remote", serde_json::Value::Null),
    ] {
        let mut broken = valid.clone();
        broken[field] = value;
        cases.push(broken);
    }
    for (field, value) in [
        ("extra", serde_json::json!(true)),
        ("signer", serde_json::json!("not hex")),
        ("signer", serde_json::json!("AA".repeat(32))),
        ("relays", serde_json::json!([])),
        ("relays", serde_json::json!(vec!["wss://example.com"; 5])),
        ("relays", serde_json::json!([1])),
        ("protectedConnectSecret", serde_json::json!("00")),
        ("protectedConnectSecret", serde_json::json!("0")),
        ("protectedConnectSecret", serde_json::json!("FF")),
        ("protectedConnectSecret", serde_json::Value::Null),
        ("protectedConnectSecret", serde_json::json!(42)),
    ] {
        let mut broken = valid.clone();
        broken["remote"][field] = value;
        cases.push(broken);
    }
    for broken in cases {
        let bytes = serde_json::to_vec(&broken).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert_eq!(store.load().unwrap_err().code, ErrorCode::IdentityCorrupt);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
