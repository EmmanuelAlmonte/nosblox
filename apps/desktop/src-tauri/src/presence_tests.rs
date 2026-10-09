use super::*;
use crate::signal::{CliPackages, Lookup, PackageLookup};
use nosblox_social::{
    signal::InstalledPackage, ContactPresenceState, LoadedIdentity, RelayEntry, SocialConfig,
};
use nostr_sdk::{local_relay::LocalRelay, prelude::Keys};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-desktop-presence-{}-{}",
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
        fs::remove_dir_all(&self.0).expect("remove synthetic presence fixture");
    }
}

#[derive(Default)]
struct Packages(AtomicBool);
impl PackageLookup for Packages {
    fn package<'a>(&'a self, _: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async { panic!("presence never reads invite package facts") })
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async { panic!("presence never reads invite ledger facts") })
    }
    fn playing(&self) -> Lookup<'_, Option<(String, String)>> {
        Box::pin(async {
            Ok(self
                .0
                .load(Ordering::SeqCst)
                .then(|| ("skycraft".into(), "SkyCraft".into())))
        })
    }
}

#[test]
fn presence_settings_atomic_strict_and_bounded() {
    let dir = TestDir::new();
    let path = dir.0.join(SETTINGS_FILE);
    assert_eq!(
        PresenceSettings::load(&path).unwrap(),
        PresenceSettings::default()
    );
    let chosen = PresenceSettings {
        enabled: true,
        shared: vec!["a".repeat(64)],
    };
    chosen.save(&path).unwrap();
    assert_eq!(PresenceSettings::load(&path).unwrap(), chosen);
    PresenceSettings::default().save(&path).unwrap();
    assert_eq!(
        PresenceSettings::load(&path).unwrap(),
        PresenceSettings::default()
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    for invalid in [
        r#"{"version":2,"enabled":true,"shared":[]}"#.to_string(),
        r#"{"version":1,"enabled":"true","shared":[]}"#.into(),
        r#"{"version":1,"enabled":true,"shared":[],"extra":0}"#.into(),
        r#"{"version":1,"enabled":false,"enabled":true,"shared":[]}"#.into(),
        r#"{"version":1,"enabled":true,"shared":["npub1bad"]}"#.into(),
        format!(
            r#"{{"version":1,"enabled":true,"shared":["{}","{}"]}}"#,
            "a".repeat(64),
            "a".repeat(64)
        ),
        format!(
            r#"{{"version":1,"enabled":true,"shared":[{}]}}"#,
            (0..65)
                .map(|i| format!("\"{i:064x}\""))
                .collect::<Vec<_>>()
                .join(",")
        ),
        "x".repeat(8193),
        "broken".into(),
    ] {
        fs::write(&path, &invalid).unwrap();
        assert!(PresenceSettings::load(&path)
            .unwrap_err()
            .starts_with("PRESENCE_SETTINGS:"));
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
    }
    // Failed replacement retains the previous destination and removes our temp.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(chosen.save(&path).is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    assert!(PresenceSettings::load(&path).is_err());
}

#[test]
fn presence_validates_limit_and_current_contacts_before_any_send() {
    let contacts = (0..65)
        .map(|i| {
            let key = Keys::generate().public_key();
            nosblox_social::Contact {
                pubkey: key.to_hex(),
                npub: nosblox_social::npub(&key),
                petname: Some(i.to_string()),
                relay_hint: None,
                profile: None,
            }
        })
        .collect::<Vec<_>>();
    let snapshot = SocialSnapshot {
        owner: "owner".into(),
        own_profile: None,
        contacts,
        relays: vec![],
        synced_at: None,
        relay_list_published: false,
        private_only: false,
    };
    let keys: Vec<_> = snapshot
        .contacts
        .iter()
        .map(|contact| contact.pubkey.clone())
        .collect();
    assert_eq!(
        validate_shared(keys[..64].to_vec(), &snapshot)
            .unwrap()
            .len(),
        64
    );
    assert!(validate_shared(keys, &snapshot)
        .unwrap_err()
        .starts_with("SIGNAL_INVALID:"));
    assert!(validate_shared(vec!["a".repeat(64)], &snapshot)
        .unwrap_err()
        .starts_with("SIGNAL_NOT_CONTACT:"));
    assert!(validate_shared(vec!["npub1bad".into()], &snapshot)
        .unwrap_err()
        .starts_with("INVALID_KEY:"));
    assert!(validate_shared(vec![], &snapshot).unwrap().is_empty());
}

#[test]
fn presence_cli_active_session_is_rust_status_only() {
    for (json, expected) in [
        (
            r#"[{"package":"skycraft","session_active":true}]"#,
            Some("skycraft".to_string()),
        ),
        (r#"[{"package":"skycraft","session_active":false}]"#, None),
        (r#"[{"package":"skycraft","session_active":"true"}]"#, None),
        (
            r#"[{"package":"skycraft","session_active":true,"session_error":"unverified"}]"#,
            None,
        ),
        (r#"[{"package":"unknown","session_active":true}]"#, None),
    ] {
        assert_eq!(
            CliPackages::active_package(InvokeResponseBody::Json(json.into())).unwrap(),
            expected
        );
    }
    assert!(CliPackages::active_package(InvokeResponseBody::Json("{}".into())).is_err());
}

#[tokio::test]
async fn presence_strict_failure_stays_off_and_public_ipc_has_no_secrets() {
    let dir = TestDir::new();
    fs::write(dir.0.join(SETTINGS_FILE), b"broken").unwrap();
    let keys = Keys::generate();
    let hub = SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(keys.clone()),
        Arc::new(Packages::default()),
    );
    assert!(hub
        .presence_get()
        .await
        .unwrap_err()
        .starts_with("PRESENCE_SETTINGS:"));
    assert!(!hub.presence.lock().unwrap().settings.enabled);
    assert!(hub.presence.lock().unwrap().task.is_none());
    hub.shutdown().await;
    let view = PresenceView {
        enabled: true,
        shared: vec![BTreeMap::from([
            ("pubkey".into(), keys.public_key().to_hex()),
            ("npub".into(), nosblox_social::npub(&keys.public_key())),
        ])],
        contacts: vec![],
        live: true,
    };
    let InvokeBody::Json(value) = InvokeBody::Json(view.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON");
    };
    assert_eq!(value.as_object().unwrap().len(), 4);
    assert_eq!(value["shared"][0].as_object().unwrap().len(), 2);
    for name in ["secret", "keys", "nsec", "password", "token"] {
        assert!(value.get(name).is_none());
        assert!(value["shared"][0].get(name).is_none());
    }
}

#[tokio::test]
async fn presence_remote_and_read_only_get_empty_and_enable_refused() {
    for remote in [false, true] {
        let dir = TestDir::new();
        let user = Keys::generate().public_key();
        let identity = if remote {
            LoadedIdentity::Remote(nosblox_social::RemoteIdentity {
                user,
                signer: Keys::generate().public_key(),
                relays: vec!["ws://127.0.0.1:9".into()],
                client_keys: Keys::generate(),
                connect_secret: None,
            })
        } else {
            LoadedIdentity::ReadOnly(user)
        };
        let hub = SocialHub::from_loaded(
            dir.config("ws://127.0.0.1:9"),
            identity,
            Arc::new(Packages::default()),
        );
        let view = hub.presence_get().await.unwrap();
        assert!(!view.enabled && !view.live && view.contacts.is_empty());
        let error = hub.presence_set(true, vec![]).await.unwrap_err();
        assert!(error.starts_with(if remote {
            "IDENTITY_REMOTE:"
        } else {
            "IDENTITY_READ_ONLY:"
        }));
        assert!(hub.signal.lock().await.is_none());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn presence_deadline_cancels_a_stalled_operation() {
    let result = bounded(
        Duration::from_millis(20),
        std::future::pending::<Result<(), String>>(),
    )
    .await;
    assert!(result.unwrap_err().starts_with("RELAY_UNREACHABLE:"));
}

#[tokio::test]
async fn presence_task_stops_and_resets_at_the_identity_lifecycle_boundary() {
    let dir = TestDir::new();
    let hub = SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    hub.presence.lock().unwrap().settings.enabled = true;
    hub.start_presence_task();
    let abort = hub
        .presence
        .lock()
        .unwrap()
        .task
        .as_ref()
        .unwrap()
        .task
        .inner()
        .abort_handle();
    assert!(!abort.is_finished());
    // This is the lifecycle operation used by identity change, removal and exit.
    hub.stop_service().await;
    assert!(hub.presence.lock().unwrap().task.is_none());
    assert!(!hub.presence.lock().unwrap().settings.enabled);
    assert!(hub.presence.lock().unwrap().owner.is_none());
    let deadline = std::time::Instant::now() + Duration::from_secs(1);
    while !abort.is_finished() {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Repeated shutdown never starts a task or sends presence again.
    hub.shutdown().await;
    assert!(hub.presence.lock().unwrap().task.is_none());
}

#[tokio::test]
async fn presence_enable_failure_keeps_saved_consent_visible_and_disable_stops_task() {
    let dir = TestDir::new();
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = Duration::from_millis(100);
    let hub = SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    hub.presence_get().await.unwrap();
    // Force a deterministic subscription refusal, independent of whether the
    // SDK queues a subscribe request for a disconnected socket.
    hub.signal
        .lock()
        .await
        .as_ref()
        .unwrap()
        .set_relays(vec![])
        .await
        .unwrap();
    assert!(hub.presence_set(true, vec![]).await.is_err());
    assert!(
        PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .enabled
    );
    assert!(hub.presence_get().await.unwrap().enabled);
    assert!(hub.presence.lock().unwrap().task.is_some());
    let disabled = hub.presence_set(false, vec![]).await.unwrap();
    assert!(!disabled.enabled && !disabled.live);
    assert!(hub.presence.lock().unwrap().task.is_none());
    assert!(
        !PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .enabled
    );
    hub.shutdown().await;
}

async fn sees(hub: &Arc<SocialHub>, npub: &str, state: ContactPresenceState) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let view = hub.presence_get().await.unwrap();
        if view
            .contacts
            .iter()
            .any(|entry| entry.npub == npub && entry.state == state)
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected fresh {state:?} presence"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn presence_two_hubs_online_playing_unpick_disable_unfollow_and_restart() {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .build();
    drop(listener);
    relay.run().await.unwrap();
    let url = relay.url().await.to_string();
    let da = TestDir::new();
    let db = TestDir::new();
    let ka = Keys::generate();
    let kb = Keys::generate();
    let packages = Arc::new(Packages::default());
    let a = SocialHub::from_loaded(
        da.config(&url),
        LoadedIdentity::Local(ka.clone()),
        packages.clone(),
    );
    let b = SocialHub::from_loaded(
        db.config(&url),
        LoadedIdentity::Local(kb.clone()),
        Arc::new(Packages::default()),
    );
    a.social_follow(kb.public_key().to_hex(), None)
        .await
        .unwrap();
    b.social_follow(ka.public_key().to_hex(), None)
        .await
        .unwrap();
    let shared = vec![kb.public_key().to_hex()];
    let npub = nosblox_social::npub(&ka.public_key());
    let observer = nostr_sdk::client::Client::default();
    observer.add_relay(&url).await.unwrap();
    observer.connect().await;
    let mut notifications = observer.notifications();
    observer
        .subscribe(nostr_sdk::prelude::ReqTarget::single(
            url.as_str(),
            vec![nostr_sdk::prelude::Filter::new()
                .kind(nostr_sdk::prelude::Kind::Custom(
                    nosblox_social::signal::NOSBLOX_PRESENCE_KIND,
                ))
                .pubkey(kb.public_key())],
        ))
        .await
        .unwrap();
    assert!(!a.presence_get().await.unwrap().enabled);
    assert!(a.presence.lock().unwrap().task.is_none());
    b.presence_set(true, vec![]).await.unwrap();
    a.presence_set(true, shared.clone()).await.unwrap();
    assert!(a.presence.lock().unwrap().task.is_some());
    sees(&b, &npub, ContactPresenceState::Online).await;
    // The crate's per-sender rate limit is 10 s. Expected states come from S5.
    tokio::time::sleep(Duration::from_secs(11)).await;
    packages.0.store(true, Ordering::SeqCst);
    a.refresh_presence_with(a.signal.lock().await.clone().unwrap())
        .await
        .unwrap();
    sees(&b, &npub, ContactPresenceState::Playing).await;
    let status = b
        .presence_get()
        .await
        .unwrap()
        .contacts
        .into_iter()
        .find(|entry| entry.npub == npub)
        .unwrap();
    assert_eq!(status.package_id.as_deref(), Some("skycraft"));
    assert_eq!(status.package_title.as_deref(), Some("SkyCraft"));
    a.presence_set(true, vec![]).await.unwrap();
    sees(&b, &npub, ContactPresenceState::Offline).await;
    a.presence_set(false, vec![]).await.unwrap();
    assert!(a.presence.lock().unwrap().task.is_none());
    assert!(!a.signal.lock().await.as_ref().unwrap().presence_live());
    tokio::time::sleep(Duration::from_secs(11)).await;
    a.presence_set(true, shared.clone()).await.unwrap();
    sees(&b, &npub, ContactPresenceState::Playing).await;
    a.shutdown().await;
    sees(&b, &npub, ContactPresenceState::Offline).await;
    // A cold settings command must not first restore/announce online status.
    let a = SocialHub::from_loaded(
        da.config(&url),
        LoadedIdentity::Local(ka.clone()),
        packages.clone(),
    );
    a.presence_set(false, shared.clone()).await.unwrap();
    sees(&b, &npub, ContactPresenceState::Offline).await;
    // Repeating off must not send another offline wrap.
    a.presence_set(false, shared.clone()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(11)).await;
    a.presence_set(true, shared.clone()).await.unwrap();
    sees(&b, &npub, ContactPresenceState::Playing).await;
    a.social_unfollow(shared[0].clone()).await.unwrap();
    sees(&b, &npub, ContactPresenceState::Offline).await;
    assert!(PresenceSettings::load(&da.0.join(SETTINGS_FILE))
        .unwrap()
        .shared
        .is_empty());
    a.shutdown().await;
    assert!(a.presence.lock().unwrap().task.is_none());
    let restarted = SocialHub::from_loaded(da.config(&url), LoadedIdentity::Local(ka), packages);
    assert!(restarted.presence_get().await.unwrap().enabled);
    assert!(restarted.presence.lock().unwrap().task.is_some());
    restarted.shutdown().await;
    b.shutdown().await;
    let mut wraps = BTreeSet::new();
    while let Ok(Some(notification)) = tokio::time::timeout(
        Duration::from_millis(300),
        std::future::poll_fn(|cx| notifications.as_mut().poll_next(cx)),
    )
    .await
    {
        if let nostr_sdk::client::ClientNotification::Event { event, .. } = notification {
            if event.kind
                == nostr_sdk::prelude::Kind::Custom(nosblox_social::signal::NOSBLOX_PRESENCE_KIND)
            {
                wraps.insert(event.id);
            }
        }
    }
    // Online, playing, unpick-offline, playing, shutdown-offline, cold-disable
    // offline, playing, unfollow-offline. Receive-only and repeated off send none.
    assert_eq!(wraps.len(), 8);
    observer.shutdown().await;
}
