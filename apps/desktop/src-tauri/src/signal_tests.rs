use super::*;
use nosblox_social::signal::{HostedInviteState, ReceivedInviteState};
use nosblox_social::{LoadedIdentity, RelayEntry, SocialConfig};
use nostr_sdk::{local_relay::LocalRelay, prelude::Keys};
use std::{fs, path::PathBuf};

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
}
impl Default for Packages {
    fn default() -> Self {
        Self {
            installed: true,
            version: "0.1.2",
            sha256: Some("a".repeat(64)),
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
                version: self.version.into(),
                sha256: self.sha256.clone(),
            })
        })
    }
    fn installed<'a>(&'a self, id: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async move {
            if self.installed {
                self.package(id).await.map(Some)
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
