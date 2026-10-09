use super::*;
use nosblox_social::signal::{HostedInviteState, ReceivedInviteState};
use nosblox_social::{LoadedIdentity, RelayEntry, SocialConfig};
use nostr_sdk::prelude::FinalizeEvent;
use nostr_sdk::{local_relay::LocalRelay, prelude::Keys};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-desktop-signal-{}-{}",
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
        fs::remove_dir_all(&self.0).expect("remove synthetic signal fixture");
    }
}

fn local_relay() -> LocalRelay {
    // SDK auto-port discovery loops forever when binding is denied. Reserve an
    // ephemeral loopback port first so a restricted sandbox fails promptly.
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("LocalRelay fixtures require permission to bind a loopback socket");
    let port = listener.local_addr().unwrap().port();
    LocalRelay::builder().port(port).build()
}

struct Packages {
    installed: bool,
    version: &'static str,
    sha256: Option<String>,
    catalog_version: &'static str,
    catalog_sha256: Option<String>,
}
impl Default for Packages {
    fn default() -> Self {
        Self {
            installed: true,
            version: "0.1.2",
            sha256: Some("a".repeat(64)),
            catalog_version: "0.1.2",
            catalog_sha256: Some("a".repeat(64)),
        }
    }
}
impl PackageLookup for Packages {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async move {
            if id != "skycraft" {
                return Err("UNSUPPORTED_PACKAGE: fixture only".into());
            }
            Ok(InstalledPackage {
                package_id: id.into(),
                version: self.catalog_version.into(),
                sha256: self.catalog_sha256.clone(),
            })
        })
    }
    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async move {
            if self.installed {
                Ok(Some(InstalledPackage {
                    package_id: id.into(),
                    version: self.version.into(),
                    sha256: self.sha256.clone(),
                }))
            } else {
                Ok(None)
            }
        })
    }
}

fn hosted() -> HostedInvite {
    HostedInvite {
        invite_id: "1".repeat(32),
        invitee: Keys::generate().public_key(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some("a".repeat(64)),
        created_at: 1,
        expires_at: u64::MAX,
        state: HostedInviteState::Accepted,
    }
}
fn received(join: Join, deadline: u64) -> ReceivedInvite {
    ReceivedInvite {
        invite_id: "2".repeat(32),
        host: Keys::generate().public_key(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some("a".repeat(64)),
        note: None,
        expires_at: deadline,
        state: ReceivedInviteState::Joinable {
            descriptor: hosted_descriptor(&hosted(), join).unwrap(),
            session_expires_at: deadline,
        },
    }
}

#[test]
fn signal_hosted_package_facts_and_strict_join_input() {
    let entry = hosted();
    let descriptor = hosted_descriptor(
        &entry,
        Join::GameLink {
            value: "game.example/join".into(),
        },
    )
    .unwrap();
    assert_eq!(descriptor.package_id, "skycraft");
    assert_eq!(descriptor.package_version, "0.1.2");
    assert_eq!(descriptor.package_sha256, Some("a".repeat(64)));
    assert_eq!(descriptor.game_version, None);
    for input in [
        "{\"kind\":\"game-link\",\"value\":\"ok\",\"packageVersion\":\"forged\"}",
        "{\"kind\":\"address\",\"host\":\"127.0.0.1\",\"port\":1,\"packageSha256\":\"forged\"}",
        "{\"kind\":\"address\",\"host\":\"127.0.0.1\",\"port\":65536}",
    ] {
        assert!(InvokeResponseBody::Json(input.into())
            .deserialize::<Join>()
            .is_err());
    }
    for join in [
        Join::GameLink {
            value: "x".repeat(513),
        },
        Join::GameLink {
            value: "a\nb".into(),
        },
        Join::Address {
            host: "localhost".into(),
            port: 80,
        },
        Join::Address {
            host: "127.0.0.1".into(),
            port: 0,
        },
    ] {
        assert!(hosted_descriptor(&entry, join).is_err());
    }
}

#[test]
fn signal_probe_requires_current_received_joinable_address() {
    let join = Join::Address {
        host: "127.0.0.1".into(),
        port: 25565,
    };
    let mut book = InviteBook {
        received: vec![received(join, u64::MAX)],
        ..InviteBook::default()
    };
    assert_eq!(
        permitted_probe(book.clone(), "127.0.0.1", 25565).unwrap(),
        "127.0.0.1:25565".parse::<SocketAddr>().unwrap()
    );
    assert!(permitted_probe(book.clone(), "127.0.0.1", 25566)
        .unwrap_err()
        .starts_with("SIGNAL_FLOW:"));
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
        ReceivedInviteState::Joined {
            descriptor: hosted_descriptor(
                &hosted(),
                Join::Address {
                    host: "127.0.0.1".into(),
                    port: 25565,
                },
            )
            .unwrap(),
        },
    ] {
        book.received[0].state = state;
        assert!(permitted_probe(book.clone(), "127.0.0.1", 25565).is_err());
    }
    book.received = vec![received(
        Join::Address {
            host: "127.0.0.1".into(),
            port: 25565,
        },
        1,
    )];
    assert!(permitted_probe(book, "127.0.0.1", 25565).is_err());
    assert!(permitted_probe(InviteBook::default(), "example.com", 80)
        .unwrap_err()
        .starts_with("INVALID_ADDRESS:"));
}

#[test]
fn signal_json_contract_exposes_public_identity_compat_and_delivery() {
    let hosted_entry = hosted();
    let entry = received(
        Join::Address {
            host: "127.0.0.1".into(),
            port: 25565,
        },
        u64::MAX,
    );
    let invitee_hex = hosted_entry.invitee.to_hex();
    let invitee_npub = nosblox_social::npub(&hosted_entry.invitee);
    let host_hex = entry.host.to_hex();
    let host_npub = nosblox_social::npub(&entry.host);
    let lists = InviteLists {
        hosted: vec![HostedView(hosted_entry)],
        received: vec![ReceivedView {
            invite: entry,
            compat: Some(Compat::Ready),
        }],
    };
    let InvokeBody::Json(value) = InvokeBody::Json(lists.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON")
    };
    assert_eq!(value.as_object().unwrap().len(), 2);
    assert_eq!(value["hosted"][0]["invitee"], invitee_hex);
    assert_eq!(value["hosted"][0]["inviteeNpub"], invitee_npub);
    assert_eq!(value["hosted"][0]["state"], "accepted");
    assert_eq!(value["hosted"][0].as_object().unwrap().len(), 9);
    assert_eq!(value["received"][0]["host"], host_hex);
    assert_eq!(value["received"][0]["hostNpub"], host_npub);
    assert_eq!(value["received"][0]["compat"]["status"], "ready");
    assert_eq!(value["received"][0]["state"]["state"], "joinable");
    assert_eq!(
        value["received"][0]["state"]["descriptor"]["packageVersion"],
        "0.1.2"
    );
    assert_eq!(
        value["received"][0]["state"]["descriptor"]["join"]["port"],
        25565
    );
    assert_eq!(value["received"][0].as_object().unwrap().len(), 10);

    let response = SentInvite {
        invite: HostedView(hosted()),
        delivery: SendReport {
            message_id: "3".repeat(32),
            recipient_npub: invitee_npub.clone(),
            accepted_by: vec!["wss://private.test".into()],
            rejected_by: vec![],
            inbox_source: "private".into(),
        },
    };
    let InvokeBody::Json(value) = InvokeBody::Json(response.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON")
    };
    assert_eq!(value.as_object().unwrap().len(), 2);
    assert_eq!(value["delivery"]["messageId"], "3".repeat(32));
    assert_eq!(value["delivery"]["recipientNpub"], invitee_npub);
    assert_eq!(value["delivery"]["inboxSource"], "private");
    for name in [
        "secret",
        "keys",
        "protectedSecret",
        "nsec",
        "password",
        "token",
    ] {
        assert!(value["invite"].get(name).is_none());
        assert!(value["delivery"].get(name).is_none());
    }
}

#[test]
fn signal_probe_parses_equivalent_ipv6_without_widening_admission() {
    let book = InviteBook {
        received: vec![received(
            Join::Address {
                host: "::1".into(),
                port: 25565,
            },
            u64::MAX,
        )],
        ..InviteBook::default()
    };
    assert_eq!(
        permitted_probe(book.clone(), "0:0:0:0:0:0:0:1", 25565).unwrap(),
        "[::1]:25565".parse::<SocketAddr>().unwrap()
    );
    assert!(permitted_probe(book.clone(), "::1", 25566).is_err());
    assert!(permitted_probe(book, "[::1]", 25565).is_err());
}

#[tokio::test]
async fn signal_watch_lists_and_syncs_but_refuses_every_mutation() {
    let dir = TestDir::new();
    let hub = SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::ReadOnly(Keys::generate().public_key()),
        Arc::new(Packages::default()),
    );
    let book = hub.invites_get().await.unwrap();
    assert!(book.hosted.is_empty() && book.received.is_empty());
    let sync = hub.invites_sync().await.unwrap();
    assert!(sync.inbox.is_none());
    let InvokeBody::Json(value) = InvokeBody::Json(sync.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON")
    };
    assert_eq!(value["summary"]["accepted"], 0);
    assert_eq!(value["summary"]["flowApplied"], 0);
    assert_eq!(value["summary"]["answered"].as_array().unwrap().len(), 0);
    assert_eq!(value["summary"]["truncated"], false);
    assert!(hub
        .invite_send("a".repeat(64), "skycraft".into(), None)
        .await
        .err()
        .unwrap()
        .starts_with("IDENTITY_READ_ONLY:"));
    assert!(hub
        .invite_respond("1".repeat(32), true)
        .await
        .err()
        .unwrap()
        .starts_with("IDENTITY_READ_ONLY:"));
    assert!(hub
        .invite_send_session("1".repeat(32), Join::GameLink { value: "ok".into() })
        .await
        .err()
        .unwrap()
        .starts_with("IDENTITY_READ_ONLY:"));
    assert!(hub
        .invite_revoke("1".repeat(32))
        .await
        .err()
        .unwrap()
        .starts_with("IDENTITY_READ_ONLY:"));
    assert!(hub
        .invite_mark_joined("1".repeat(32))
        .await
        .err()
        .unwrap()
        .starts_with("IDENTITY_READ_ONLY:"));
    assert!(hub
        .connect_probe("127.0.0.1".into(), 80)
        .await
        .err()
        .unwrap()
        .starts_with("SIGNAL_FLOW:"));
    hub.shutdown().await;
    assert!(hub.signal.lock().await.is_none());
}

#[tokio::test]
async fn signal_two_hubs_consent_join_compat_and_unfollow() {
    let relay = local_relay();
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let a_dir = TestDir::new();
    let b_dir = TestDir::new();
    let a_keys = Keys::generate();
    let b_keys = Keys::generate();
    let a_pk = a_keys.public_key().to_hex();
    let b_pk = b_keys.public_key().to_hex();
    let a = SocialHub::from_loaded(
        a_dir.config(&url),
        LoadedIdentity::Local(a_keys),
        Arc::new(Packages::default()),
    );
    let b = SocialHub::from_loaded(
        b_dir.config(&url),
        LoadedIdentity::Local(b_keys),
        Arc::new(Packages::default()),
    );
    a.social_follow(b_pk.clone(), None).await.unwrap();
    b.social_follow(a_pk.clone(), None).await.unwrap();
    let sent = a
        .invite_send(b_pk.clone(), "skycraft".into(), Some("Play?".into()))
        .await
        .unwrap();
    let id = sent.invite.0.invite_id;
    assert_eq!(sent.invite.0.package_version, "0.1.2");
    assert_eq!(sent.invite.0.expires_at - sent.invite.0.created_at, 86400);
    let join = Join::Address {
        host: "127.0.0.1".into(),
        port: 25565,
    };
    assert!(a
        .invite_send_session(id.clone(), join.clone())
        .await
        .err()
        .unwrap()
        .starts_with("SIGNAL_FLOW:"));
    let sync = b.invites_sync().await.unwrap();
    assert_eq!(sync.inbox.unwrap().accepted, 1);
    assert_eq!(
        sync.invites.received[0].invite.state,
        ReceivedInviteState::Pending
    );
    b.invite_respond(id.clone(), true).await.unwrap();
    a.invites_sync().await.unwrap();
    a.invite_send_session(id.clone(), join.clone())
        .await
        .unwrap();
    let sync = b.invites_sync().await.unwrap();
    let view = &sync.invites.received[0];
    assert_eq!(view.compat, Some(Compat::Ready));
    let ReceivedInviteState::Joinable { descriptor, .. } = &view.invite.state else {
        panic!("accepted descriptor must be joinable")
    };
    assert_eq!(descriptor.package_version, "0.1.2");
    assert_eq!(descriptor.package_sha256, Some("a".repeat(64)));
    let encoded = view.invite.clone().body().unwrap();
    let InvokeResponseBody::Json(encoded) = encoded else {
        panic!("JSON")
    };
    assert!(encoded.contains("\"sessionExpiresAt\""));
    assert!(b
        .connect_probe("127.0.0.1".into(), 25566)
        .await
        .err()
        .unwrap()
        .starts_with("SIGNAL_FLOW:"));
    a.invite_revoke(id.clone()).await.unwrap();
    b.invites_sync().await.unwrap();
    assert_eq!(
        b.invites_get().await.unwrap().received[0].invite.state,
        ReceivedInviteState::Revoked
    );
    assert!(b
        .invite_mark_joined(id)
        .await
        .err()
        .unwrap()
        .starts_with("SIGNAL_FLOW:"));
    b.social_unfollow(a_pk.clone()).await.unwrap();
    let sent = a.invite_send(b_pk, "skycraft".into(), None).await.unwrap();
    let sync = b.invites_sync().await.unwrap();
    assert_eq!(sync.inbox.unwrap().accepted, 0);
    assert!(sync
        .invites
        .received
        .iter()
        .all(|entry| entry.invite.invite_id != sent.invite.0.invite_id));
    assert!(b
        .invite_send(a_pk, "skycraft".into(), None)
        .await
        .err()
        .unwrap()
        .starts_with("SIGNAL_NOT_CONTACT:"));
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn signal_private_only_settings_propagate_before_return() {
    let public = local_relay();
    public.run().await.unwrap();
    let private = local_relay();
    private.run().await.unwrap();
    let public_url = public
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let private_url = private
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let dir = TestDir::new();
    let friend = Keys::generate().public_key();
    let hub = SocialHub::from_loaded(
        dir.config(&public_url),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    hub.social_follow(friend.to_hex(), None).await.unwrap();
    let chosen = RelayEntry {
        private: true,
        ..RelayEntry::public(&private_url, true, true)
    };
    let report = hub.social_relays_set(vec![chosen.clone()]).await.unwrap();
    assert_eq!(report.snapshot.relays, vec![chosen]);
    assert!(report.snapshot.private_only);
    let sent = hub
        .invite_send(friend.to_hex(), "skycraft".into(), None)
        .await
        .unwrap();
    // S7.1b: no recipient discovery in this mode, only the shared private relay.
    assert_eq!(sent.delivery.inbox_source, "private");
    assert_eq!(sent.delivery.accepted_by, vec![private_url]);
    assert!(sent.delivery.rejected_by.is_empty());
    assert!(!sent.delivery.accepted_by.contains(&public_url));
    hub.shutdown().await;
}

#[tokio::test]
async fn signal_compat_reports_missing_old_and_mismatched_packages() {
    let entry = received(
        Join::GameLink {
            value: "game.example/join".into(),
        },
        u64::MAX,
    );
    for (packages, expected) in [
        (
            Packages {
                installed: false,
                ..Packages::default()
            },
            Compat::InstallRequired,
        ),
        (
            Packages {
                version: "0.1.1",
                ..Packages::default()
            },
            Compat::UpdateRequired {
                installed: "0.1.1".into(),
                wanted: "0.1.2".into(),
            },
        ),
        (
            Packages {
                sha256: Some("b".repeat(64)),
                ..Packages::default()
            },
            Compat::HashMismatch,
        ),
    ] {
        let dir = TestDir::new();
        let hub = SocialHub::from_loaded(
            dir.config("ws://127.0.0.1:9"),
            LoadedIdentity::Local(Keys::generate()),
            Arc::new(packages),
        );
        assert_eq!(
            hub.received_view(entry.clone()).await.unwrap().compat,
            Some(expected)
        );
    }
    #[cfg(not(windows))]
    assert!(CliPackages.installed("skycraft").await.unwrap().is_none());
}

#[test]
fn signal_cli_status_reads_ledger_version_and_hash_only() {
    let hash = "a".repeat(64);
    let status = format!(
        r#"[
        {{"package":"other","version":"9.0","state":"deployed","package_sha256":"{}"}},
        {{"package":"skycraft","version":"0.2.0","state":"restored","package_sha256":"{}"}},
        {{"package":"skycraft","version":"0.1.2","state":"deployed","package_sha256":"{hash}"}}
    ]"#,
        "b".repeat(64),
        "b".repeat(64)
    );
    assert_eq!(
        CliPackages::installed_status("skycraft", InvokeResponseBody::Json(status)).unwrap(),
        Some(InstalledPackage {
            package_id: "skycraft".into(),
            version: "0.1.2".into(),
            sha256: Some(hash),
        })
    );
    for hash_field in [",\"package_sha256\":null", ""] {
        let status = format!(
            r#"[{{"package":"skycraft","version":"0.1.2","state":"deployed"{hash_field}}}]"#
        );
        let package = CliPackages::installed_status("skycraft", InvokeResponseBody::Json(status))
            .unwrap()
            .unwrap();
        assert_eq!(package.version, "0.1.2");
        assert_eq!(package.sha256, None);
    }
}

fn compatibility_hub(dir: &TestDir, packages: Packages) -> Arc<SocialHub> {
    SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(packages),
    )
}

fn joinable_package() -> ReceivedInvite {
    received(
        Join::GameLink {
            value: "game.example/join".into(),
        },
        u64::MAX,
    )
}

#[tokio::test]
async fn signal_compat_catalog_upgrade_preserves_installed_ledger_facts() {
    let dir = TestDir::new();
    let hub = compatibility_hub(
        &dir,
        Packages {
            catalog_version: "0.2.0",
            catalog_sha256: Some("b".repeat(64)),
            ..Packages::default()
        },
    );
    assert_eq!(
        hub.received_view(joinable_package()).await.unwrap().compat,
        Some(Compat::Ready)
    );
    let mut newer = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut newer.state else {
        panic!("joinable fixture")
    };
    descriptor.package_version = "0.2.0".into();
    descriptor.package_sha256 = Some("b".repeat(64));
    assert_eq!(
        hub.received_view(newer).await.unwrap().compat,
        Some(Compat::UpdateRequired {
            installed: "0.1.2".into(),
            wanted: "0.2.0".into(),
        })
    );
}

#[tokio::test]
async fn signal_compat_same_version_catalog_hash_change_preserves_ledger_hash() {
    let dir = TestDir::new();
    let hub = compatibility_hub(
        &dir,
        Packages {
            catalog_sha256: Some("b".repeat(64)),
            ..Packages::default()
        },
    );
    assert_eq!(
        hub.received_view(joinable_package()).await.unwrap().compat,
        Some(Compat::Ready)
    );
    let mut changed = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut changed.state else {
        panic!("joinable fixture")
    };
    descriptor.package_sha256 = Some("b".repeat(64));
    assert_eq!(
        hub.received_view(changed).await.unwrap().compat,
        Some(Compat::HashMismatch)
    );
}

#[tokio::test]
async fn signal_compat_unknown_ledger_hash_is_unproven() {
    let dir = TestDir::new();
    let hub = compatibility_hub(
        &dir,
        Packages {
            sha256: None,
            ..Packages::default()
        },
    );
    assert_eq!(
        hub.received_view(joinable_package()).await.unwrap().compat,
        Some(Compat::HashMismatch)
    );
    let mut unpinned = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut unpinned.state else {
        panic!("joinable fixture")
    };
    descriptor.package_sha256 = None;
    assert_eq!(
        hub.received_view(unpinned).await.unwrap().compat,
        Some(Compat::Ready)
    );
}

#[tokio::test]
async fn signal_compat_matching_ledger_hash_is_ready() {
    let dir = TestDir::new();
    let hub = compatibility_hub(&dir, Packages::default());
    assert_eq!(
        hub.received_view(joinable_package()).await.unwrap().compat,
        Some(Compat::Ready)
    );
}

struct NoPackageLookups;
impl PackageLookup for NoPackageLookups {
    fn package<'a>(&'a self, _: &'a str) -> Lookup<'a, InstalledPackage> {
        panic!("remote invite must be refused before catalog lookup");
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        panic!("remote invite must be refused before installed-package lookup");
    }
}

fn remote_hub(dir: &TestDir) -> (Arc<SocialHub>, String) {
    let mut config = dir.config("ws://127.0.0.1:9");
    config.default_relays.clear();
    let user = Keys::generate().public_key();
    let hub = SocialHub::from_loaded(
        config,
        LoadedIdentity::Remote(nosblox_social::RemoteIdentity {
            user,
            signer: Keys::generate().public_key(),
            relays: vec!["ws://127.0.0.1:9".into()],
            client_keys: Keys::generate(),
            connect_secret: None,
        }),
        Arc::new(NoPackageLookups),
    );
    (hub, user.to_hex())
}

fn state_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, path: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

async fn remote_command_error(hub: &Arc<SocialHub>, command: &str) -> String {
    let id = "1".repeat(32);
    match command {
        "send" => hub
            .invite_send("a".repeat(64), "skycraft".into(), None)
            .await
            .err(),
        "accept" => hub.invite_respond(id, true).await.err(),
        "decline" => hub.invite_respond(id, false).await.err(),
        "session" => hub
            .invite_send_session(id, Join::GameLink { value: "ok".into() })
            .await
            .err(),
        "revoke" => hub.invite_revoke(id).await.err(),
        "joined" => hub.invite_mark_joined(id).await.err(),
        "sync" => hub.invites_sync().await.err(),
        _ => panic!("unknown test command"),
    }
    .unwrap()
}

async fn remote_invite_refused(command: &str) {
    // Test fresh identities and damaged caches; neither may reach book loading.
    for damaged_cache in [false, true] {
        let dir = TestDir::new();
        if damaged_cache {
            fs::create_dir(dir.0.join("signal")).unwrap();
            fs::write(
                dir.0.join("signal/signal-state.json"),
                b"invalid signal fixture",
            )
            .unwrap();
            fs::write(
                dir.0.join("social-snapshot.json"),
                b"invalid social fixture",
            )
            .unwrap();
        }
        let (hub, _) = remote_hub(&dir);
        let before = state_files(&dir.0);
        assert_eq!(remote_command_error(&hub, command).await, "IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.");
        assert_eq!(state_files(&dir.0), before);
        assert!(hub.signal.lock().await.is_none());
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn signal_remote_send_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("send").await;
}
#[tokio::test]
async fn signal_remote_accept_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("accept").await;
}
#[tokio::test]
async fn signal_remote_decline_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("decline").await;
}
#[tokio::test]
async fn signal_remote_session_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("session").await;
}
#[tokio::test]
async fn signal_remote_revoke_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("revoke").await;
}
#[tokio::test]
async fn signal_remote_joined_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("joined").await;
}
#[tokio::test]
async fn signal_remote_sync_refuses_before_lookup_without_file_changes() {
    remote_invite_refused("sync").await;
}

#[tokio::test]
async fn signal_remote_cached_listing_still_works() {
    let dir = TestDir::new();
    let (hub, owner) = remote_hub(&dir);
    let now = nosblox_social::util::unix_now();
    let mut host = hosted();
    host.created_at = now;
    host.expires_at = now + 600;
    let mut guest = joinable_package();
    guest.expires_at = now + 600;
    guest.state = ReceivedInviteState::Pending;
    let cached = InviteBook {
        hosted: vec![host.clone()],
        received: vec![guest.clone()],
        ..InviteBook::default()
    };
    let saved = fields(
        InvokeResponseBody::Json(format!(r#"{{"version":1,"owner":"{owner}","highWaterNow":{now},"received":[],"sent":[],"replay":[]}}"#)),
        vec![("invites", cached.body().unwrap())],
    ).unwrap();
    let InvokeResponseBody::Json(saved) = saved else {
        panic!("JSON fixture")
    };
    fs::create_dir(dir.0.join("signal")).unwrap();
    fs::write(dir.0.join("signal/signal-state.json"), saved).unwrap();
    let book = hub.invites_get().await.unwrap();
    assert_eq!(book.hosted.len(), 1);
    assert_eq!(book.received.len(), 1);
    assert_eq!(book.hosted[0].0, host);
    assert_eq!(book.received[0].invite, guest);
    let before = state_files(&dir.0);
    for command in [
        "send", "accept", "decline", "session", "revoke", "joined", "sync",
    ] {
        assert_eq!(remote_command_error(&hub, command).await, "IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.");
        assert_eq!(state_files(&dir.0), before);
    }
    let book = hub.invites_get().await.unwrap();
    assert_eq!(book.hosted[0].0, host);
    assert_eq!(book.received[0].invite, guest);
    hub.shutdown().await;
}

#[test]
fn signal_relays_keep_every_private_relay_then_public_in_order() {
    let private: Vec<_> = (0..3)
        .map(|i| RelayEntry {
            private: true,
            ..RelayEntry::public(&format!("wss://private{i}.test"), true, true)
        })
        .collect();
    let public: Vec<_> = (0..16)
        .map(|i| RelayEntry::public(&format!("wss://public{i}.test"), true, true))
        .collect();
    let mixed: Vec<_> = public.iter().chain(private.iter()).cloned().collect();
    let chosen = crate::social::signal_relays(mixed);
    assert_eq!(chosen.len(), nosblox_social::MAX_RELAYS);
    assert_eq!(chosen[..3], private[..]);
    assert_eq!(chosen[3..], public[..13]);
    assert_eq!(crate::social::signal_relays(private.clone()), private);
}

#[tokio::test]
async fn signal_survives_a_seventeen_relay_snapshot_through_sync_and_restart() {
    let public = local_relay();
    public.run().await.unwrap();
    let private = local_relay();
    private.run().await.unwrap();
    let public_url = public
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let private_url = private
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let dir = TestDir::new();
    let keys = Keys::generate();
    let hub = SocialHub::from_loaded(
        dir.config(&public_url),
        LoadedIdentity::Local(keys.clone()),
        Arc::new(Packages::default()),
    );
    hub.social_relays_set(vec![
        RelayEntry::public(&public_url, true, true),
        RelayEntry {
            private: true,
            ..RelayEntry::public(&private_url, true, true)
        },
    ])
    .await
    .unwrap();
    // Another client publishes a newer relay list with sixteen public relays.
    let mut urls = vec![public_url.clone()];
    urls.extend((1..16).map(|port| format!("ws://127.0.0.1:{port}")));
    let tags = urls
        .iter()
        .map(|url| nostr_sdk::prelude::Tag::parse(["r", url.as_str()]).unwrap());
    let list = nostr_sdk::prelude::EventBuilder::new(nostr_sdk::prelude::Kind::RelayList, "")
        .tags(tags)
        .custom_created_at(nostr_sdk::prelude::Timestamp::from(
            nosblox_social::util::unix_now() + 5,
        ))
        .finalize(&keys)
        .unwrap();
    let client = nostr_sdk::client::Client::default();
    client.add_relay(&public_url).await.unwrap();
    client.connect().await;
    client.send_event(&list).await.unwrap();
    client.shutdown().await;

    let report = hub.social_sync().await.unwrap();
    assert_eq!(report.snapshot.relays.len(), nosblox_social::MAX_RELAYS + 1);
    assert!(hub.invites_get().await.is_ok());
    assert!(hub.social_get().await.unwrap().is_some());
    hub.shutdown().await;

    let restarted = SocialHub::from_loaded(
        dir.config(&public_url),
        LoadedIdentity::Local(keys),
        Arc::new(Packages::default()),
    );
    assert_eq!(
        restarted.social_get().await.unwrap().unwrap().relays.len(),
        nosblox_social::MAX_RELAYS + 1
    );
    assert!(restarted.invites_get().await.is_ok());
    restarted.shutdown().await;
}
