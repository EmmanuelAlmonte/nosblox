use super::*;
use crate::diag::discrepancies::DiscrepancyGuard;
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
            // Ended (as stored by a build before SL2): never probed.
            session_expires_at: 0,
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
    let _guard = DiscrepancyGuard::new();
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
    let _guard = DiscrepancyGuard::new();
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
    let _guard = DiscrepancyGuard::new();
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
    let _guard = DiscrepancyGuard::new();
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
            hub.received_view(entry.clone()).await.compat,
            Some(expected)
        );
    }
    // Without the CLI transport nothing reads as installed, and that is no error. The
    // CLI here is a path in this test's own folder, never whatever happens to be built
    // in the repository's `target` (the transport runs on Windows and macOS when the
    // CLI exists, b0b32f5).
    let dir = TestDir::new();
    let cli = dir.0.join(if cfg!(windows) {
        "nosblox.exe"
    } else {
        "nosblox"
    });
    assert!(!cli_transport(&cli), "no CLI file, no transport");
    for id in ["skycraft", PORT_PACKAGE] {
        assert!(CliPackages
            .installed_if(cli_transport(&cli), id)
            .await
            .unwrap()
            .is_none());
    }
    assert!(!cli_transport(&dir.0), "a folder is not the CLI");
    fs::write(&cli, b"").unwrap();
    assert_eq!(cli_transport(&cli), cfg!(any(windows, target_os = "macos")));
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
    // RV3: a deployment whose game is gone is not installed for invites; false or
    // absent keeps the old answer.
    let entry = |missing: &str| {
        format!(r#"[{{"package":"skycraft","version":"0.1.2","state":"deployed"{missing}}}]"#)
    };
    assert_eq!(
        CliPackages::installed_status(
            "skycraft",
            InvokeResponseBody::Json(entry(r#","game_missing":true"#))
        )
        .unwrap(),
        None
    );
    assert!(CliPackages::installed_status(
        "skycraft",
        InvokeResponseBody::Json(entry(r#","game_missing":false"#))
    )
    .unwrap()
    .is_some());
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
    let _guard = DiscrepancyGuard::new();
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
        hub.received_view(joinable_package()).await.compat,
        Some(Compat::Ready)
    );
    let mut newer = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut newer.state else {
        panic!("joinable fixture")
    };
    descriptor.package_version = "0.2.0".into();
    descriptor.package_sha256 = Some("b".repeat(64));
    assert_eq!(
        hub.received_view(newer).await.compat,
        Some(Compat::UpdateRequired {
            installed: "0.1.2".into(),
            wanted: "0.2.0".into(),
        })
    );
}

#[tokio::test]
async fn signal_compat_same_version_catalog_hash_change_preserves_ledger_hash() {
    let _guard = DiscrepancyGuard::new();
    let dir = TestDir::new();
    let hub = compatibility_hub(
        &dir,
        Packages {
            catalog_sha256: Some("b".repeat(64)),
            ..Packages::default()
        },
    );
    assert_eq!(
        hub.received_view(joinable_package()).await.compat,
        Some(Compat::Ready)
    );
    let mut changed = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut changed.state else {
        panic!("joinable fixture")
    };
    descriptor.package_sha256 = Some("b".repeat(64));
    assert_eq!(
        hub.received_view(changed).await.compat,
        Some(Compat::HashMismatch)
    );
}

#[tokio::test]
async fn signal_compat_unknown_ledger_hash_is_unproven() {
    let _guard = DiscrepancyGuard::new();
    let dir = TestDir::new();
    let hub = compatibility_hub(
        &dir,
        Packages {
            sha256: None,
            ..Packages::default()
        },
    );
    assert_eq!(
        hub.received_view(joinable_package()).await.compat,
        Some(Compat::HashMismatch)
    );
    let mut unpinned = joinable_package();
    let ReceivedInviteState::Joinable { descriptor, .. } = &mut unpinned.state else {
        panic!("joinable fixture")
    };
    descriptor.package_sha256 = None;
    assert_eq!(
        hub.received_view(unpinned).await.compat,
        Some(Compat::Ready)
    );
}

#[tokio::test]
async fn signal_compat_matching_ledger_hash_is_ready() {
    let _guard = DiscrepancyGuard::new();
    let dir = TestDir::new();
    let hub = compatibility_hub(&dir, Packages::default());
    assert_eq!(
        hub.received_view(joinable_package()).await.compat,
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
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("send").await;
}
#[tokio::test]
async fn signal_remote_accept_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("accept").await;
}
#[tokio::test]
async fn signal_remote_decline_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("decline").await;
}
#[tokio::test]
async fn signal_remote_session_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("session").await;
}
#[tokio::test]
async fn signal_remote_revoke_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("revoke").await;
}
#[tokio::test]
async fn signal_remote_joined_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("joined").await;
}
#[tokio::test]
async fn signal_remote_sync_refuses_before_lookup_without_file_changes() {
    let _guard = DiscrepancyGuard::new();
    remote_invite_refused("sync").await;
}

#[tokio::test]
async fn signal_remote_cached_listing_still_works() {
    let _guard = DiscrepancyGuard::new();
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
            ..RelayEntry::public(format!("wss://private{i}.test"), true, true)
        })
        .collect();
    let public: Vec<_> = (0..16)
        .map(|i| RelayEntry::public(format!("wss://public{i}.test"), true, true))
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
    let _guard = DiscrepancyGuard::new();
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

/// The host's ledger as a test changes it between steps; lookups are counted.
struct Ledger {
    catalog: Packages,
    deployed: std::sync::Mutex<Option<InstalledPackage>>,
    calls: std::sync::atomic::AtomicUsize,
    fail: std::sync::atomic::AtomicBool,
}
impl Ledger {
    fn new(deployed: Option<(&str, &str)>) -> Arc<Self> {
        let ledger = Arc::new(Self {
            catalog: Packages::default(),
            deployed: std::sync::Mutex::new(None),
            calls: Default::default(),
            fail: Default::default(),
        });
        ledger.deploy(deployed);
        ledger
    }
    fn deploy(&self, deployed: Option<(&str, &str)>) {
        *self.deployed.lock().unwrap() = deployed.map(|(version, hash)| InstalledPackage {
            package_id: "skycraft".into(),
            version: version.into(),
            sha256: Some(hash.repeat(64)),
        });
    }
    fn calls(&self) -> usize {
        self.calls.swap(0, std::sync::atomic::Ordering::SeqCst)
    }
}
impl PackageLookup for Ledger {
    fn package<'a>(&'a self, id: &'a str) -> Lookup<'a, InstalledPackage> {
        self.catalog.package(id)
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        use std::sync::atomic::Ordering::SeqCst;
        self.calls.fetch_add(1, SeqCst);
        let result = if self.fail.load(SeqCst) {
            // What CliPackages::installed returns when `nosblox status --json` fails.
            Err("CLI_START: The status command could not start.".into())
        } else {
            Ok(self.deployed.lock().unwrap().clone())
        };
        Box::pin(async move { result })
    }
}

async fn relay_url(relay: &LocalRelay) -> String {
    relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned()
}

/// Two local hubs on one relay that follow each other: (host, guest, guest key).
async fn mutual_hubs(
    url: &str,
    dirs: &(TestDir, TestDir),
    host: Arc<dyn PackageLookup>,
    guest: Arc<dyn PackageLookup>,
) -> (Arc<SocialHub>, Arc<SocialHub>, String) {
    let (a_keys, b_keys) = (Keys::generate(), Keys::generate());
    let (a_pk, b_pk) = (a_keys.public_key().to_hex(), b_keys.public_key().to_hex());
    let a = SocialHub::from_loaded(dirs.0.config(url), LoadedIdentity::Local(a_keys), host);
    let b = SocialHub::from_loaded(dirs.1.config(url), LoadedIdentity::Local(b_keys), guest);
    a.social_follow(b_pk.clone(), None).await.unwrap();
    b.social_follow(a_pk, None).await.unwrap();
    (a, b, b_pk)
}

fn game_link() -> Join {
    Join::GameLink {
        value: "game.example/join".into(),
    }
}

#[tokio::test]
async fn signal_host_invite_and_session_carry_the_host_ledger_not_the_catalog() {
    let _guard = DiscrepancyGuard::new();
    let relay = local_relay();
    relay.run().await.unwrap();
    let url = relay_url(&relay).await;
    let dirs = (TestDir::new(), TestDir::new());
    // The catalog says 0.1.2 (hash a…); the host still runs 0.1.1 (hash b…).
    let host = Ledger::new(None);
    let (a, b, b_pk) = mutual_hubs(&url, &dirs, host.clone(), Arc::new(Packages::default())).await;
    let refused = a
        .invite_send(b_pk.clone(), "skycraft".into(), None)
        .await
        .err()
        .expect("refused");
    assert!(refused.starts_with("INSTALL_REQUIRED:"), "{refused}");
    host.deploy(Some(("0.1.1", "b")));
    let sent = a
        .invite_send(b_pk, "skycraft".into(), None)
        .await
        .unwrap()
        .invite
        .0;
    assert_eq!(sent.package_version, "0.1.1");
    assert_eq!(sent.package_sha256, Some("b".repeat(64)));
    let id = sent.invite_id;
    b.invites_sync().await.unwrap();
    b.invite_respond(id.clone(), true).await.unwrap();
    a.invites_sync().await.unwrap();
    // The host's ledger no longer matches the invite, or has no install, or
    // cannot be read: no join details are sent.
    for deployed in [Some(("0.1.2", "a")), Some(("0.1.1", "a")), None] {
        host.deploy(deployed);
        let refused = a
            .invite_send_session(id.clone(), game_link())
            .await
            .err()
            .expect("refused");
        assert!(refused.starts_with("INSTALL_REQUIRED:"), "{refused}");
    }
    host.deploy(Some(("0.1.1", "b")));
    host.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(a
        .invite_send_session(id.clone(), game_link())
        .await
        .err()
        .expect("refused")
        .starts_with("CLI_START:"));
    host.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    let session = a
        .invite_send_session(id.clone(), game_link())
        .await
        .unwrap();
    assert!(matches!(
        session.invite.0.state,
        HostedInviteState::SessionSent
    ));
    // The guest runs the catalog's 0.1.2, so it is told to change versions.
    let view = b
        .invites_sync()
        .await
        .unwrap()
        .invites
        .received
        .into_iter()
        .find(|view| view.invite.invite_id == id)
        .unwrap();
    assert_eq!(
        view.compat,
        Some(Compat::UpdateRequired {
            installed: "0.1.2".into(),
            wanted: "0.1.1".into(),
        })
    );
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn signal_ledger_lookup_once_per_call_and_failure_never_hides_or_fails_invites() {
    let _guard = DiscrepancyGuard::new();
    use std::sync::atomic::Ordering::SeqCst;
    let relay = local_relay();
    relay.run().await.unwrap();
    let url = relay_url(&relay).await;
    let dirs = (TestDir::new(), TestDir::new());
    let guest = Ledger::new(Some(("0.1.2", "a")));
    let (a, b, b_pk) = mutual_hubs(&url, &dirs, Arc::new(Packages::default()), guest.clone()).await;
    let mut ids = vec![];
    for _ in 0..3 {
        let sent = a.invite_send(b_pk.clone(), "skycraft".into(), None).await;
        ids.push(sent.unwrap().invite.0.invite_id);
    }
    b.invites_sync().await.unwrap();
    for id in &ids {
        b.invite_respond(id.clone(), true).await.unwrap();
    }
    a.invites_sync().await.unwrap();
    for id in &ids {
        a.invite_send_session(id.clone(), game_link())
            .await
            .unwrap();
    }
    b.invites_sync().await.unwrap();
    b.invite_mark_joined(ids[0].clone()).await.unwrap();
    let pending = a
        .invite_send(b_pk.clone(), "skycraft".into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    b.invites_sync().await.unwrap();
    let compat = |lists: &InviteLists, id: &str| {
        lists
            .received
            .iter()
            .find(|view| view.invite.invite_id == id)
            .map(|view| view.compat.clone())
    };

    // Two joinable entries share one status run; Joined and Pending need none.
    guest.calls();
    let lists = b.invites_get().await.unwrap();
    assert_eq!(guest.calls(), 1);
    assert_eq!(lists.received.len(), 4);
    assert_eq!(compat(&lists, &ids[0]), Some(None));
    assert_eq!(compat(&lists, &ids[1]), Some(Some(Compat::Ready)));
    assert_eq!(compat(&lists, &ids[2]), Some(Some(Compat::Ready)));

    // A failing lookup reads as unknown and hides nothing.
    guest.fail.store(true, SeqCst);
    let lists = b.invites_get().await.unwrap();
    assert_eq!(guest.calls(), 1);
    assert_eq!(lists.received.len(), 4);
    assert_eq!(compat(&lists, &ids[1]), Some(None));
    assert_eq!(compat(&lists, &pending), Some(None));
    // Commands that committed report success, not the lookup failure.
    let joined = b.invite_mark_joined(ids[1].clone()).await.unwrap();
    assert!(matches!(
        joined.invite.state,
        ReceivedInviteState::Joined { .. }
    ));
    let fifth = a
        .invite_send(b_pk, "skycraft".into(), None)
        .await
        .unwrap()
        .invite
        .0
        .invite_id;
    let synced = b.invites_sync().await.unwrap();
    assert_eq!(compat(&synced.invites, &fifth), Some(None));
    assert_eq!(compat(&synced.invites, &ids[2]), Some(None));
    guest.fail.store(false, SeqCst);

    b.invite_mark_joined(ids[2].clone()).await.unwrap();
    guest.calls();
    let lists = b.invites_get().await.unwrap();
    assert_eq!(guest.calls(), 0, "only Joined and Pending entries remain");
    assert_eq!(lists.received.len(), 5);
    a.shutdown().await;
    b.shutdown().await;
}

#[test]
fn signal_cli_environment_drops_the_downloads_fixture_override() {
    use std::ffi::OsString;
    let kept = crate::spawn::child_environment(vec![
        (
            OsString::from("NOSBLOX_DOWNLOADS_DIR"),
            OsString::from(r"C:\fixture\downloads"),
        ),
        (OsString::from("PATH"), OsString::from(r"C:\Windows")),
    ]);
    assert_eq!(
        kept,
        vec![(OsString::from("PATH"), OsString::from(r"C:\Windows"))]
    );
}

// ---- Slice 2 (ports-m4.md P4.6, P4.7, JA13) --------------------------------------

const CODE: &str = "7K3M9PQRSTVWXYZ0ABCD";

fn lobby() -> Join {
    Join::PortLobby {
        host: "10.0.0.197".into(),
        port: 4567,
        code: CODE.into(),
        protocol: 7,
        rev: "1".repeat(40),
        prepared: "2".repeat(64),
    }
}
fn hosted_port() -> HostedInvite {
    HostedInvite {
        package_id: "bo2rust".into(),
        package_version: "0.2.0".into(),
        package_sha256: None,
        ..hosted()
    }
}
fn received_port(state: ReceivedInviteState) -> ReceivedInvite {
    ReceivedInvite {
        package_id: "bo2rust".into(),
        package_version: "0.2.0".into(),
        package_sha256: None,
        state,
        ..received(game_link(), u64::MAX)
    }
}
fn joinable_port(deadline: u64) -> ReceivedInvite {
    received_port(ReceivedInviteState::Joinable {
        descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
        session_expires_at: deadline,
    })
}
fn port_install(rev: &str, digest: &str) -> PortInstall {
    PortInstall {
        package: InstalledPackage {
            package_id: "bo2rust".into(),
            version: "0.2.0".into(),
            sha256: None,
        },
        rev: rev.into(),
        digest: digest.into(),
    }
}

#[test]
fn port_lobby_details_come_only_from_the_backend() {
    // The window may not send port-lobby details, nor any details for a BO2Rust invite.
    for (entry, join) in [
        (hosted(), lobby()),
        (hosted_port(), lobby()),
        (hosted_port(), game_link()),
        (
            hosted_port(),
            Join::Address {
                host: "10.0.0.197".into(),
                port: 4567,
            },
        ),
    ] {
        let error = hosted_descriptor(&entry, join).unwrap_err();
        assert_eq!(
            error,
            "SIGNAL_INVALID: BO2Rust join details are sent automatically while you host."
        );
    }
    // The backend's own descriptor: the invite's package facts plus the lobby.
    let descriptor = port_descriptor(&hosted_port(), lobby()).unwrap();
    assert_eq!(descriptor.package_id, "bo2rust");
    assert_eq!(descriptor.package_version, "0.2.0");
    assert_eq!(descriptor.package_sha256, None);
    assert_eq!(descriptor.join, lobby());
    assert!(port_descriptor(&hosted(), lobby()).is_err());
    assert!(port_descriptor(&hosted_port(), game_link()).is_err());
    let mut damaged = lobby();
    if let Join::PortLobby { code, .. } = &mut damaged {
        *code = CODE.to_ascii_lowercase();
    }
    let error = port_descriptor(&hosted_port(), damaged).unwrap_err();
    assert!(!error.to_ascii_uppercase().contains(CODE), "{error}");
}

#[test]
fn port_lobby_views_show_only_where_to_join() {
    let lists = InviteLists {
        hosted: vec![],
        received: vec![
            ReceivedView {
                invite: joinable_port(u64::MAX),
                compat: Some(Compat::Ready),
            },
            ReceivedView {
                invite: received_port(ReceivedInviteState::Joined {
                    descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
                    session_expires_at: u64::MAX,
                }),
                compat: None,
            },
            ReceivedView {
                invite: received(
                    Join::Address {
                        host: "127.0.0.1".into(),
                        port: 25565,
                    },
                    u64::MAX,
                ),
                compat: Some(Compat::Ready),
            },
        ],
    };
    let InvokeResponseBody::Json(text) = lists.body().unwrap() else {
        panic!("JSON")
    };
    for form in [
        CODE.to_string(),
        CODE.to_ascii_lowercase(),
        "7K3M9-PQRST".into(),
    ] {
        assert!(!text.contains(&form), "{text}");
    }
    assert!(!text.contains(&"1".repeat(40)) && !text.contains(&"2".repeat(64)));
    assert!(!text.contains("protocol"), "{text}");
    let InvokeBody::Json(value) = InvokeBody::Json(
        InvokeResponseBody::Json(text.clone())
            .deserialize()
            .unwrap(),
    ) else {
        panic!("JSON")
    };
    for index in [0, 1] {
        let join = &value["received"][index]["state"]["descriptor"]["join"];
        assert_eq!(join.as_object().unwrap().len(), 3, "{join}");
        assert_eq!(join["kind"], "port-lobby");
        assert_eq!(join["host"], "10.0.0.197");
        assert_eq!(join["port"], 4567);
    }
    // Other join kinds are unchanged.
    let address = &value["received"][2]["state"]["descriptor"]["join"];
    assert_eq!(address.as_object().unwrap().len(), 3, "{address}");
    assert_eq!(address["kind"], "address");
    assert_eq!(address["host"], "127.0.0.1");
    assert_eq!(address["port"], 25565);
}

#[test]
fn port_compatibility_locks_package_version_rev_and_digest() {
    let ReceivedInviteState::Joinable { descriptor, .. } = joinable_port(u64::MAX).state else {
        unreachable!()
    };
    let (rev, digest) = ("1".repeat(40), "2".repeat(64));
    let ready = port_install(&rev, &digest);
    assert_eq!(port_check(&descriptor, Some(&ready)), PortCheck::Ready);
    assert_eq!(
        port_check(&descriptor, Some(&ready)).compat(),
        Compat::Ready
    );
    assert!(port_check(&descriptor, Some(&ready)).ready().is_ok());
    // Not built, approved and imported on this PC.
    assert_eq!(
        port_check(&descriptor, None).compat(),
        Compat::InstallRequired
    );
    // Another manifest version.
    let mut older = ready.clone();
    older.package.version = "0.1.0".into();
    assert_eq!(
        port_check(&descriptor, Some(&older)).compat(),
        Compat::UpdateRequired {
            installed: "0.1.0".into(),
            wanted: "0.2.0".into()
        }
    );
    assert!(port_check(&descriptor, Some(&older))
        .ready()
        .unwrap_err()
        .starts_with("INSTALL_REQUIRED:"));
    // Another runtime rev: an update with short revs.
    let other_rev = port_install(&"3".repeat(40), &digest);
    assert_eq!(
        port_check(&descriptor, Some(&other_rev)).compat(),
        Compat::UpdateRequired {
            installed: "33333333".into(),
            wanted: "11111111".into()
        }
    );
    assert_eq!(
        port_check(&descriptor, Some(&other_rev)).ready().unwrap_err(),
        "REV_MISMATCH: Your friend runs BO2Rust 11111111; you have 33333333. Use the same BO2Rust version."
    );
    // Another prepared digest: a hash mismatch.
    let other_digest = port_install(&rev, &"4".repeat(64));
    assert_eq!(
        port_check(&descriptor, Some(&other_digest)).compat(),
        Compat::HashMismatch
    );
    assert!(port_check(&descriptor, Some(&other_digest))
        .ready()
        .unwrap_err()
        .starts_with("PREPARED_MISMATCH:"));
    // Not a port lobby: no port check passes.
    let skycraft = hosted_descriptor(&hosted(), game_link()).unwrap();
    assert_eq!(
        port_check(&skycraft, Some(&ready)).compat(),
        Compat::InstallRequired
    );
}

#[test]
fn port_join_takes_only_a_current_joinable_bo2rust_lobby() {
    let id = "2".repeat(32);
    let book = |entries: Vec<ReceivedInvite>| InviteBook {
        received: entries,
        ..InviteBook::default()
    };
    // Negative control for the refusals below: a current invite is taken.
    assert_eq!(
        port_join_target(book(vec![joinable_port(100)]), &id, 99)
            .unwrap()
            .join,
        lobby()
    );
    let refused = |entries: Vec<ReceivedInvite>, now: u64| {
        port_join_target(book(entries), &id, now).unwrap_err()
    };
    // Expiry is inclusive.
    assert_eq!(
        refused(vec![joinable_port(100)], 100),
        "SIGNAL_FLOW: This invite expired. Ask your friend for a new one."
    );
    assert_eq!(
        refused(vec![received_port(ReceivedInviteState::Revoked)], 1),
        "SIGNAL_FLOW: Your friend cancelled this invite."
    );
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        ReceivedInviteState::Declined,
        // An ended Joined (here as stored before SL2) is history: no Join.
        ReceivedInviteState::Joined {
            descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
            session_expires_at: 0,
        },
    ] {
        assert!(refused(vec![received_port(state)], 1).starts_with("SIGNAL_FLOW:"));
    }
    // A SkyCraft invite, or a port lobby under another package id, is not BO2Rust's.
    assert!(refused(vec![received(game_link(), u64::MAX)], 1).starts_with("SIGNAL_FLOW:"));
    let mut other = joinable_port(u64::MAX);
    other.package_id = "skycraft".into();
    assert!(refused(vec![other], 1).starts_with("SIGNAL_FLOW:"));
    // Unknown or ambiguous ids.
    assert_eq!(
        refused(vec![], 1),
        "SIGNAL_FLOW: This invite does not exist."
    );
    assert_eq!(
        refused(vec![joinable_port(u64::MAX), joinable_port(u64::MAX)], 1),
        "SIGNAL_FLOW: This invite does not exist."
    );
}

#[test]
fn catalog_package_reads_the_pinned_version() {
    let manifest = r#"{"id":"bo2rust","version":"0.2.0","repo":"https://github.com/MarniBands/BO2Rust.git","artifacts":[]}"#;
    assert_eq!(
        catalog_package("bo2rust", manifest).unwrap(),
        InstalledPackage {
            package_id: "bo2rust".into(),
            version: "0.2.0".into(),
            sha256: None,
        }
    );
    assert!(catalog_package("skycraft", manifest).is_err());
    assert!(catalog_package("bo2rust", &manifest.replace("0.2.0", "UNRESOLVED")).is_err());
}

#[tokio::test]
async fn signal_clock_reset_requires_explicit_confirmation_and_refuses_a_busy_hub() {
    let _guard = DiscrepancyGuard::new();
    let dir = TestDir::new();
    let hub = SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    for confirmed in [None, Some(false)] {
        let error = hub.signal_reset_clock_floor(confirmed).await.unwrap_err();
        assert_eq!(
            error,
            "SIGNAL_FLOW: Confirm the signaling clock reset first."
        );
        assert!(!dir
            .0
            .join("signal")
            .join(nosblox_social::signal::SIGNAL_STATE_FILE)
            .exists());
    }
    let operation = hub.identity_mutation.lock().await;
    let error = hub.signal_reset_clock_floor(Some(true)).await.unwrap_err();
    assert!(error.starts_with("SIGNAL_FLOW: Signaling is busy."));
    drop(operation);
    // No relays are contacted for the local reset.
    hub.signal_reset_clock_floor(Some(true)).await.unwrap();
    hub.signal_locked().await.unwrap().shutdown().await;
}

/// Port lookups counted: each `port_install` is a `port-status` CLI read in the app.
#[derive(Default)]
struct CountedPort(std::sync::atomic::AtomicUsize);
impl PackageLookup for CountedPort {
    fn package<'a>(&'a self, _: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async { Err("UNSUPPORTED_PACKAGE: fixture only".into()) })
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async { Ok(None) })
    }
    fn port_install(&self) -> Lookup<'_, Option<PortInstall>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        // Another build than the lobbies': every current one reads "Update required".
        Box::pin(async { Ok(Some(port_install(&"9".repeat(40), &"8".repeat(64)))) })
    }
}

/// A BO2Rust invite from `host`, sent `ago` seconds before the newest (expiry order).
fn port_from(
    host: nostr_sdk::prelude::PublicKey,
    id: char,
    expires_at: u64,
    state: ReceivedInviteState,
) -> ReceivedInvite {
    ReceivedInvite {
        invite_id: id.to_string().repeat(32),
        host,
        expires_at,
        ..received_port(state)
    }
}

// Emma, 2026-11-30: the 8 GB Mac listed "Mac 24GB is hosting a lobby … Update required:
// installed e6daf321, wanted 7cbe7024" for a lobby that host had replaced after a restart.
#[test]
fn a_newer_bo2rust_invite_from_the_same_host_supersedes_its_older_lobbies() {
    let (mac24, other) = (Keys::generate().public_key(), Keys::generate().public_key());
    let joinable = || ReceivedInviteState::Joinable {
        descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
        session_expires_at: u64::MAX,
    };
    let mut skycraft = port_from(mac24, '7', 900, ReceivedInviteState::Pending);
    skycraft.package_id = "skycraft".into();
    let received = vec![
        port_from(mac24, '1', 100, joinable()),
        port_from(mac24, '2', 200, ReceivedInviteState::Accepted),
        port_from(mac24, '3', 300, ReceivedInviteState::Pending),
        // Another friend's lobby, and the same expiry from two hosts, supersede nothing.
        port_from(other, '4', 100, joinable()),
        port_from(other, '5', 100, ReceivedInviteState::Accepted),
        // Another game from the same host does not replace a BO2Rust lobby.
        skycraft,
    ];
    let superseded = superseded_port_invites(&received);
    assert_eq!(
        superseded.into_iter().collect::<Vec<_>>(),
        vec!["1".repeat(32), "2".repeat(32)]
    );
    // Join refuses the replaced lobby before any CLI call; the friend's newer one is the way in.
    let book = InviteBook {
        received: received.clone(),
        ..InviteBook::default()
    };
    assert_eq!(
        port_join_target(book.clone(), &"1".repeat(32), 1).unwrap_err(),
        "SIGNAL_FLOW: This lobby has ended: your friend sent you a newer invite. Use that one."
    );
    assert_eq!(
        port_join_target(book, &"4".repeat(32), 1).unwrap().join,
        lobby()
    );
}

#[tokio::test]
async fn a_superseded_lobby_gets_no_port_check_and_no_update_required() {
    let _guard = DiscrepancyGuard::new();
    let dir = TestDir::new();
    let packages = Arc::new(CountedPort::default());
    let hub = SocialHub::from_loaded(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(Keys::generate()),
        packages.clone(),
    );
    let host = Keys::generate().public_key();
    let joinable = ReceivedInviteState::Joinable {
        descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
        session_expires_at: u64::MAX,
    };
    // The host restarted and invited again: its old lobby is gone, its new invite waits.
    let book = InviteBook {
        received: vec![
            port_from(host, '1', u64::MAX - 10, joinable.clone()),
            port_from(host, '2', u64::MAX, ReceivedInviteState::Pending),
        ],
        ..InviteBook::default()
    };
    let lists = hub.invite_lists(book).await;
    assert_eq!(lists.received[0].compat, None);
    assert_eq!(packages.0.load(Ordering::SeqCst), 0, "no port-status read");
    // Negative control: the same lobby alone is checked (and here needs the update).
    let book = InviteBook {
        received: vec![port_from(host, '1', u64::MAX - 10, joinable)],
        ..InviteBook::default()
    };
    let lists = hub.invite_lists(book).await;
    assert!(matches!(
        lists.received[0].compat,
        Some(Compat::UpdateRequired { .. })
    ));
    assert_eq!(packages.0.load(Ordering::SeqCst), 1);
}

/// SL4 rule 4: the one table of "replaced by a newer invite" and "Join allowed" cases
/// (`apps/desktop/tests/replaced-invites.cases.mjs`), shared with the window's test
/// (`tests/replaced-invites.test.ts`). Its JSON array is read as text.
#[test]
fn the_shared_replaced_invite_table_holds_for_the_backend() {
    let source = include_str!("../../tests/replaced-invites.cases.mjs");
    let json = &source[source.find('[').unwrap()..=source.rfind(']').unwrap()];
    let Ok(tauri::ipc::InvokeBody::Json(cases)) = crate::ports::parse(json.to_owned()) else {
        panic!("the table is plain JSON");
    };
    let cases = cases.as_array().unwrap();
    assert!(cases.len() >= 10, "the table lost its cases");
    let hosts: BTreeMap<&str, nostr_sdk::prelude::PublicKey> = ["a", "b"]
        .into_iter()
        .map(|name| (name, Keys::generate().public_key()))
        .collect();
    let id = |short: &str| short.repeat(32);
    macro_rules! ids {
        ($list:expr) => {
            $list
                .as_array()
                .unwrap()
                .iter()
                .map(|short| id(short.as_str().unwrap()))
                .collect::<Vec<String>>()
        };
    }
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let now = case["now"].as_u64().unwrap();
        let received: Vec<ReceivedInvite> = case["invites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let session_expires_at = entry["sessionExpiresAt"].as_u64().unwrap_or(0);
                let descriptor = || port_descriptor(&hosted_port(), lobby()).unwrap();
                let state = match entry["state"].as_str().unwrap() {
                    "pending" => ReceivedInviteState::Pending,
                    "accepted" => ReceivedInviteState::Accepted,
                    "declined" => ReceivedInviteState::Declined,
                    "revoked" => ReceivedInviteState::Revoked,
                    "expired" => ReceivedInviteState::Expired,
                    "joinable" => ReceivedInviteState::Joinable {
                        descriptor: descriptor(),
                        session_expires_at,
                    },
                    "joined" => ReceivedInviteState::Joined {
                        descriptor: descriptor(),
                        session_expires_at,
                    },
                    other => panic!("{name}: unknown state {other}"),
                };
                ReceivedInvite {
                    invite_id: id(entry["id"].as_str().unwrap()),
                    host: hosts[entry["host"].as_str().unwrap()],
                    package_id: entry["package"].as_str().unwrap().into(),
                    expires_at: entry["expiresAt"].as_u64().unwrap(),
                    ..received_port(state)
                }
            })
            .collect();
        let replaced: Vec<String> = superseded_port_invites(&received).into_iter().collect();
        assert_eq!(replaced, ids!(case["replaced"]), "{name}: replaced");
        let book = InviteBook {
            received: received.clone(),
            ..InviteBook::default()
        };
        let joinable: Vec<String> = received
            .iter()
            .map(|entry| entry.invite_id.clone())
            .filter(|invite| port_join_target(book.clone(), invite, now).is_ok())
            .collect();
        assert_eq!(joinable, ids!(case["joinable"]), "{name}: joinable");
    }
}

/// SL2 rule 2: a live Joined lobby is joined again under the same checks as a
/// Joinable one; an ended one, an expired one and a replaced one are refused.
#[test]
fn a_live_joined_lobby_can_be_joined_again_and_an_ended_one_cannot() {
    let id = "2".repeat(32);
    let joined = |session_expires_at: u64| {
        received_port(ReceivedInviteState::Joined {
            descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
            session_expires_at,
        })
    };
    let book = |entries: Vec<ReceivedInvite>| InviteBook {
        received: entries,
        ..InviteBook::default()
    };
    assert_eq!(
        port_join_target(book(vec![joined(100)]), &id, 99)
            .unwrap()
            .join,
        lobby()
    );
    assert_eq!(
        port_join_target(book(vec![joined(100)]), &id, 100).unwrap_err(),
        "SIGNAL_FLOW: This lobby has ended. Ask your friend for a new invite."
    );
    // A host's newer invite replaces the live Joined one.
    let mut newer = received_port(ReceivedInviteState::Pending);
    newer.invite_id = "3".repeat(32);
    newer.expires_at = u64::MAX;
    let mut older = joined(100);
    older.expires_at = 1_000;
    newer.host = older.host;
    assert_eq!(
        port_join_target(book(vec![older, newer]), &id, 1).unwrap_err(),
        "SIGNAL_FLOW: This lobby has ended: your friend sent you a newer invite. Use that one."
    );
}

// ---- SD15: in-game invites ---------------------------------------------------------

#[test]
fn sd15_ingame_candidates_are_current_bo2rust_invites_newest_first() {
    let (host, other) = (Keys::generate().public_key(), Keys::generate().public_key());
    let joinable = || ReceivedInviteState::Joinable {
        descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
        session_expires_at: u64::MAX,
    };
    let joined = ReceivedInviteState::Joined {
        descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
        session_expires_at: u64::MAX,
    };
    let mut skycraft = port_from(other, '9', 950, ReceivedInviteState::Pending);
    skycraft.package_id = "skycraft".into();
    let book = InviteBook {
        received: vec![
            // Superseded by the same host's newer invite '3'.
            port_from(host, '1', 100, joinable()),
            port_from(other, '2', 500, ReceivedInviteState::Accepted),
            port_from(host, '3', 600, ReceivedInviteState::Pending),
            port_from(Keys::generate().public_key(), '4', 400, joinable()),
            // Not offered: joined (even live), revoked, declined, expired, another game.
            port_from(Keys::generate().public_key(), '5', 900, joined),
            port_from(
                Keys::generate().public_key(),
                '6',
                900,
                ReceivedInviteState::Revoked,
            ),
            port_from(
                Keys::generate().public_key(),
                '7',
                900,
                ReceivedInviteState::Declined,
            ),
            port_from(
                Keys::generate().public_key(),
                '8',
                5,
                ReceivedInviteState::Pending,
            ),
            skycraft,
        ],
        ..InviteBook::default()
    };
    let found = ingame_candidates(book.clone(), 10);
    let ids: Vec<(String, IngameStage, Option<String>)> = found
        .iter()
        .map(|c| (c.invite_id.clone(), c.stage, c.server.clone()))
        .collect();
    assert_eq!(
        ids,
        vec![
            ("3".repeat(32), IngameStage::Pending, None),
            ("2".repeat(32), IngameStage::Accepted, None),
            (
                "4".repeat(32),
                IngameStage::Joinable,
                Some("10.0.0.197:4567".into())
            ),
        ]
    );
    assert_eq!(found[0].host, host.to_hex());
    assert!(found[0].host_npub.starts_with("npub1"));
    // The stage of each, or the closed code for why it cannot be joined any more.
    let now = |id: char| ingame_now(book.clone(), &id.to_string().repeat(32), 10);
    assert_eq!(now('3'), IngameNow::Stage(IngameStage::Pending));
    assert_eq!(now('2'), IngameNow::Stage(IngameStage::Accepted));
    assert_eq!(now('4'), IngameNow::Stage(IngameStage::Joinable));
    assert_eq!(now('1'), IngameNow::Gone("ENDED"));
    assert_eq!(now('5'), IngameNow::Stage(IngameStage::Joined));
    assert_eq!(now('6'), IngameNow::Gone("REVOKED"));
    assert_eq!(now('7'), IngameNow::Gone("FAILED"));
    assert_eq!(now('8'), IngameNow::Gone("EXPIRED"));
    assert_eq!(now('9'), IngameNow::Gone("FAILED"));
    assert_eq!(now('0'), IngameNow::Gone("FAILED"));
    // The stored join codes, which no offer may carry.
    assert_eq!(port_codes(&book), vec![CODE.to_string(); 3]);
}

/// SL4 rule 4's spirit for SD15: every refusal `port_join_target` can give maps to the
/// contract's closed code, so a wording change breaks this test, not the game's panel.
#[test]
fn sd15_every_join_refusal_maps_to_a_closed_ingame_code() {
    use crate::ingame::failure_code;
    let id = "2".repeat(32);
    let book = |entries: Vec<ReceivedInvite>| InviteBook {
        received: entries,
        ..InviteBook::default()
    };
    let refused = |entries: Vec<ReceivedInvite>, now: u64| {
        failure_code(&port_join_target(book(entries), &id, now).unwrap_err())
    };
    assert_eq!(refused(vec![joinable_port(100)], 100), "EXPIRED");
    assert_eq!(
        refused(vec![received_port(ReceivedInviteState::Revoked)], 1),
        "REVOKED"
    );
    let joined = |session_expires_at| {
        received_port(ReceivedInviteState::Joined {
            descriptor: port_descriptor(&hosted_port(), lobby()).unwrap(),
            session_expires_at,
        })
    };
    assert_eq!(refused(vec![joined(100)], 100), "ENDED");
    let mut newer = received_port(ReceivedInviteState::Pending);
    newer.invite_id = "3".repeat(32);
    newer.expires_at = u64::MAX;
    let mut older = joinable_port(u64::MAX);
    older.expires_at = 1_000;
    newer.host = older.host;
    assert_eq!(refused(vec![older, newer], 1), "ENDED");
    assert_eq!(refused(vec![], 1), "FAILED");
    assert_eq!(
        refused(vec![received_port(ReceivedInviteState::Accepted)], 1),
        "FAILED"
    );
    // The port check before the CLI.
    for check in [
        PortCheck::Install(Compat::InstallRequired),
        PortCheck::Rev {
            local: "1".repeat(40),
            host: "3".repeat(40),
        },
        PortCheck::Prepared,
    ] {
        assert_eq!(failure_code(&check.ready().unwrap_err()), "UPDATE_REQUIRED");
    }
    assert_eq!(failure_code(&install_required()), "UPDATE_REQUIRED");
    // The CLI's own codes (SD7 and the window's closed set).
    for (error, code) in [
        (
            "DIFFERENT_BUILD: protocol host=8 local=7 (CLI exit 1)",
            "UPDATE_REQUIRED",
        ),
        ("PREPARED_CHANGED: x", "UPDATE_REQUIRED"),
        (
            "HOST_UNREACHABLE: The friend's lobby could not be reached (CLI exit 1)",
            "HOST_UNREACHABLE",
        ),
        ("LOBBY_FULL: x", "LOBBY_FULL"),
        ("JOIN_CODE_REJECTED: x", "JOIN_CODE_REJECTED"),
        ("BASELINE_MISMATCH: x", "BASELINE_MISMATCH"),
        ("LOCAL_NETWORK_BLOCKED: x", "LOCAL_NETWORK_BLOCKED"),
        (
            "PORT_BUSY: BO2Rust is still building or starting. Wait for it to finish",
            "BUSY",
        ),
        ("GAME_ENDED: The game ended", "ENDED"),
        ("SWITCH_TIMEOUT: x", "FAILED"),
        ("INTERNAL: x", "FAILED"),
        ("not a code", "FAILED"),
    ] {
        assert_eq!(failure_code(error), code, "{error}");
    }
}
