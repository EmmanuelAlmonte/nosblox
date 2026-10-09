use super::*;

#[test]
fn relay_defaults_and_private_plaintext_admission() {
    let public = RelayEntry::public("wss://public.test", true, true);
    assert!(!public.private && !public.plaintext_confirmed);
    let mut private = RelayEntry {
        private: true,
        plaintext_confirmed: true,
        ..RelayEntry::public("ws://192.168.1.1", true, true)
    };
    assert_eq!(
        nosblox_social::relays::validate_relay_entry(&private, false).unwrap(),
        "ws://192.168.1.1"
    );
    private.plaintext_confirmed = false;
    assert_eq!(
        nosblox_social::relays::validate_relay_entry(&private, false)
            .unwrap_err()
            .code,
        ErrorCode::InvalidRelayUrl
    );
}

#[test]
fn release_ignores_environment_hooks() {
    let root = std::env::temp_dir();
    let config = config_from(
        |name| match name {
            "LOCALAPPDATA" => Some(root.clone().into()),
            "NOSBLOX_DATA_DIR" => Some("relative-override".into()),
            "NOSBLOX_SOCIAL_ALLOW_LOOPBACK" => Some("1".into()),
            "NOSBLOX_SOCIAL_RELAYS" => Some("ws://127.0.0.1:1234".into()),
            _ => None,
        },
        false,
    )
    .unwrap();
    let production = SocialConfig::production(root.join("nosblox/social"));
    assert_eq!(config.data_dir, production.data_dir);
    assert_eq!(config.default_relays, production.default_relays);
    assert_eq!(config.discovery_relays, production.discovery_relays);
    assert!(!config.allow_loopback_ws);
}

#[test]
fn debug_honors_environment_hooks() {
    let root = std::env::temp_dir();
    let config = config_from(
        |name| match name {
            "NOSBLOX_DATA_DIR" => Some(root.clone().into()),
            "NOSBLOX_SOCIAL_ALLOW_LOOPBACK" => Some("1".into()),
            "NOSBLOX_SOCIAL_RELAYS" => Some("ws://127.0.0.1:1234, ws://localhost:2345".into()),
            _ => None,
        },
        true,
    )
    .unwrap();
    assert_eq!(config.data_dir, root.join("social"));
    assert!(config.allow_loopback_ws);
    assert!(config.discovery_relays.is_empty());
    assert_eq!(config.default_relays.len(), 2);
    assert_eq!(config.default_relays[0].url, "ws://127.0.0.1:1234");
    assert_eq!(config.default_relays[1].url, "ws://localhost:2345");
    assert!(config.default_relays.iter().all(|r| r.read && r.write));
}

#[test]
fn relative_data_directory_is_rejected() {
    let error = config_from(
        |name| (name == "NOSBLOX_DATA_DIR").then(|| "relative".into()),
        true,
    )
    .unwrap_err();
    assert_eq!(error, "IO: data directory must be absolute");
}

#[test]
fn missing_or_relative_local_app_data_is_rejected() {
    assert!(config_from(|_| None, false).unwrap_err().starts_with("IO:"));
    assert_eq!(
        config_from(
            |name| (name == "LOCALAPPDATA").then(|| "relative".into()),
            false,
        )
        .unwrap_err(),
        "IO: data directory must be absolute"
    );
}

#[cfg(windows)]
mod windows {
    use super::*;
    use nosblox_social::{npub, IdentityKind};
    use nostr_sdk::{local_relay::LocalRelay, prelude::Keys};
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nosblox-tauri-social-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn config(&self, url: String) -> SocialConfig {
            let mut config = SocialConfig::production(self.0.clone());
            config.default_relays = vec![relay_entry(url)];
            config.discovery_relays.clear();
            config.allow_loopback_ws = true;
            config.timeout = Duration::from_secs(3);
            config
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("remove this test's temporary social directory");
        }
    }

    fn relay_entry(url: String) -> RelayEntry {
        RelayEntry::public(url, true, true)
    }

    async fn setup() -> (TestDir, LocalRelay, Arc<SocialHub>) {
        let dir = TestDir::new();
        let relay = LocalRelay::new();
        relay.run().await.unwrap();
        let hub = SocialHub::new_for_tests(dir.config(relay.url().await.to_string()));
        (dir, relay, hub)
    }

    #[tokio::test]
    async fn create_get_follow_and_sync() {
        let (_dir, relay, hub) = setup().await;
        assert!(hub.identity_get().await.unwrap().is_none());
        assert!(hub.social_get().await.unwrap().is_none());
        assert!(hub
            .social_sync()
            .await
            .unwrap_err()
            .starts_with("IDENTITY_MISSING:"));
        let identity = hub.identity_create().await.unwrap();
        assert_eq!(identity.kind, IdentityKind::Local);
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity.clone()));
        let empty = hub.social_get().await.unwrap().unwrap();
        assert_eq!(empty.owner, identity.pubkey);
        assert!(empty.contacts.is_empty());
        assert!(empty.own_profile.is_none());
        assert!(empty.synced_at.is_none());
        let set = hub
            .social_relays_set(vec![relay_entry(relay.url().await.to_string())])
            .await
            .unwrap();
        assert_eq!(set.accepted_by.len(), 1);
        let target = npub(&Keys::generate().public_key());
        hub.social_follow(target.clone(), Some("Friend".into()))
            .await
            .unwrap();
        let snapshot = hub.social_get().await.unwrap().unwrap();
        assert_eq!(snapshot.contacts.len(), 1);
        assert_eq!(snapshot.contacts[0].npub, target);
        assert_eq!(snapshot.contacts[0].petname.as_deref(), Some("Friend"));
        let sync = hub.social_sync().await.unwrap();
        assert_eq!(sync.answered.len(), 1);
        assert!(sync.failed.is_empty());
        assert!(sync.snapshot.synced_at.is_some());
        let edited = hub
            .social_profile_update(ProfileEdit {
                name: Some("Player".into()),
                ..ProfileEdit::default()
            })
            .await
            .unwrap();
        assert_eq!(
            edited.snapshot.own_profile.unwrap().name.as_deref(),
            Some("Player")
        );
        assert!(hub
            .social_unfollow(target)
            .await
            .unwrap()
            .snapshot
            .contacts
            .is_empty());
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn remove_requires_confirmation_and_deletes_both_files() {
        let (dir, _relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        hub.social_sync().await.unwrap();
        assert!(dir.0.join("identity.json").is_file());
        assert!(dir.0.join("social-snapshot.json").is_file());
        assert_eq!(
            hub.identity_remove(false).await.unwrap_err(),
            "CONFIRMATION_REQUIRED: Confirm removal first."
        );
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        hub.identity_remove(true).await.unwrap();
        assert!(hub.identity_get().await.unwrap().is_none());
        assert!(hub.social_get().await.unwrap().is_none());
        assert!(!dir.0.join("identity.json").exists());
        assert!(!dir.0.join("social-snapshot.json").exists());
    }

    #[tokio::test]
    async fn watch_cannot_follow() {
        let (_dir, _relay, hub) = setup().await;
        let identity = hub
            .identity_watch(npub(&Keys::generate().public_key()))
            .await
            .unwrap();
        assert_eq!(identity.kind, IdentityKind::ReadOnly);
        assert!(hub
            .social_follow(npub(&Keys::generate().public_key()), None)
            .await
            .unwrap_err()
            .starts_with("IDENTITY_READ_ONLY:"));
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn encrypted_backup_restores_the_same_identity() {
        let (_dir, _relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        let backup = hub
            .identity_export_backup("test password".into())
            .await
            .unwrap();
        assert!(backup.starts_with("ncryptsec1"));
        hub.identity_remove(true).await.unwrap();
        let restored = hub
            .identity_import_encrypted(backup, "test password".into())
            .await
            .unwrap();
        assert_eq!(identity, restored);
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn invalid_import_and_duplicate_create_are_rejected() {
        let (_dir, _relay, hub) = setup().await;
        assert!(hub
            .identity_import("garbage".into())
            .await
            .unwrap_err()
            .starts_with("INVALID_KEY:"));
        let identity = hub.identity_create().await.unwrap();
        assert!(hub
            .identity_create()
            .await
            .unwrap_err()
            .starts_with("IDENTITY_EXISTS:"));
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_creates_are_serialized() {
        let (_dir, _relay, hub) = setup().await;
        let (first, second) = tokio::join!(hub.identity_create(), hub.identity_create());
        let (identity, error) = match (first, second) {
            (Ok(identity), Err(error)) | (Err(error), Ok(identity)) => (identity, error),
            _ => panic!("Exactly one identity creation must succeed"),
        };
        assert!(error.starts_with("IDENTITY_EXISTS:"));
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        assert_eq!(
            hub.service().await.unwrap().identity(),
            hub.identity_get().await.unwrap().unwrap()
        );
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn service_starts_lazily_for_a_stored_identity() {
        let (dir, relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        hub.stop_service().await;
        drop(hub);
        let hub = SocialHub::new_for_tests(dir.config(relay.url().await.to_string()));
        assert!(hub.service.lock().await.is_none());
        assert_eq!(
            hub.social_get().await.unwrap().unwrap().owner,
            identity.pubkey
        );
        assert!(hub.service.lock().await.is_some());
        hub.identity_remove(true).await.unwrap();
    }
}
