use nosblox_social::signal::{
    HostedInviteState, InternetRole, InternetRoute, InternetSeat, InviteBook, Join,
    ReceivedInviteState, SIGNAL_STATE_FILE, SessionDescriptor, SignalMessage, seal,
};
use nosblox_social::{ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService, npub};
use nostr::event::{Event, Kind};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr_sdk::client::{Client, ReqTarget};
use nostr_sdk::local_relay::LocalRelay;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
static RELAY_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-signal-s3b-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.0.join(SIGNAL_STATE_FILE)).unwrap()
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn entry(url: &str) -> RelayEntry {
    serde_json::from_value(json!({"url": url, "read": true, "write": true})).unwrap()
}

fn contacts(keys: &[&Keys]) -> HashSet<PublicKey> {
    keys.iter().map(|keys| keys.public_key()).collect()
}

fn descriptor() -> SessionDescriptor {
    SessionDescriptor {
        session_id: "11111111111111111111111111111111".into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        game_version: Some("1.7.104".into()),
        join: Join::Address {
            host: "192.168.1.10".into(),
            port: 25565,
        },
    }
}

fn raw_invite(invite_id: &str, id: &str, now: u64) -> SignalMessage {
    SignalMessage::Invite {
        v: 1,
        id: id.into(),
        sent_at: now,
        expires_at: now + 86400,
        invite_id: invite_id.into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        note: None,
    }
}

fn raw_revoke(invite_id: &str, id: &str, now: u64) -> SignalMessage {
    SignalMessage::Revoke {
        v: 1,
        id: id.into(),
        sent_at: now,
        expires_at: now + 86400,
        invite_id: invite_id.into(),
        reason: None,
    }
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

    async fn service(
        &self,
        dir: &TempDir,
        keys: &Keys,
        allowlist: HashSet<PublicKey>,
    ) -> SignalService {
        SignalService::start(
            SignalConfig {
                data_dir: dir.0.clone(),
                timeout: TIMEOUT,
                allow_loopback_ws: true,
                discovery_relays: vec![],
            },
            LoadedIdentity::Local(keys.clone()),
            vec![entry(&self.url)],
            allowlist,
        )
        .await
        .unwrap()
    }

    async fn add(&self, sender: &Keys, recipient: &PublicKey, message: &SignalMessage) {
        assert!(
            self.relay
                .add_event(seal(sender, recipient, message).unwrap())
                .await
                .unwrap()
                .is_success()
        );
    }

    async fn wraps(&self, recipient: PublicKey) -> Vec<Event> {
        self.client
            .fetch_events(ReqTarget::single(
                self.url.as_str(),
                [Filter::new().kind(Kind::GiftWrap).pubkey(recipient)],
            ))
            .timeout(TIMEOUT)
            .await
            .unwrap()
            .into_iter()
            .collect()
    }

    async fn stop(&self) {
        self.client.shutdown().await;
        self.relay.shutdown();
    }
}

async fn invite(host: &SignalService, guest: &Keys) -> String {
    let (entry, report) = host
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            Some(HASH.into()),
            Some("Join my game".into()),
            86400,
        )
        .await
        .unwrap();
    assert_eq!(entry.state, HostedInviteState::Invited);
    assert_eq!(entry.invitee, guest.public_key());
    assert_eq!(report.recipient_npub, npub(&guest.public_key()));
    assert!(!report.accepted_by.is_empty());
    entry.invite_id
}

async fn accept(host: &SignalService, guest: &SignalService, invite_id: &str) {
    let report = guest.sync_inbox().await.unwrap();
    assert_eq!(report.flow_applied, 1);
    assert!(report.flow_refused.is_empty());
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Pending
    );
    let (entry, report) = guest.respond(invite_id, true).await.unwrap();
    assert_eq!(entry.state, ReceivedInviteState::Accepted);
    assert_eq!(report.recipient_npub, npub(&entry.host));
    let report = host.sync_inbox().await.unwrap();
    assert_eq!(report.flow_applied, 1);
    assert!(report.flow_refused.is_empty());
    assert_eq!(host.invites().hosted[0].state, HostedInviteState::Accepted);
}

fn unchanged(service: &SignalService, dir: &TempDir) -> (InviteBook, Vec<u8>, Vec<u8>) {
    (
        service.invites(),
        serde_json::to_vec(&service.sent()).unwrap(),
        dir.bytes(),
    )
}

#[tokio::test]
async fn public_send_refuses_every_flow_type_without_publication_or_state_changes() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let c = Keys::generate();
    let host = relay.service(&dir, &a, contacts(&[&b, &c])).await;
    let invite_id = invite(&host, &b).await;
    assert_eq!(host.invites().hosted[0].state, HostedInviteState::Invited);
    let before = unchanged(&host, &dir);
    let b_wraps = relay.wraps(b.public_key()).await;
    let c_wraps = relay.wraps(c.public_key()).await;
    let now = nosblox_social::util::unix_now();
    for message in [
        raw_invite(&invite_id, "11111111111111111111111111111111", now),
        SignalMessage::InviteResponse {
            v: 1,
            id: "22222222222222222222222222222222".into(),
            sent_at: now,
            expires_at: now + 86400,
            invite_id: invite_id.clone(),
            accept: true,
        },
        SignalMessage::Session {
            v: 1,
            id: "33333333333333333333333333333333".into(),
            sent_at: now,
            expires_at: now + 43200,
            invite_id: invite_id.clone(),
            descriptor: descriptor(),
        },
        raw_revoke(&invite_id, "44444444444444444444444444444444", now),
    ] {
        let error = host.send(&c.public_key(), message).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalFlow);
        assert_eq!(
            error.message,
            "Invites, responses, sessions and revocations can only be sent through the invite operations."
        );
        assert_eq!(unchanged(&host, &dir), before);
        assert_eq!(relay.wraps(b.public_key()).await, b_wraps);
        assert_eq!(relay.wraps(c.public_key()).await, c_wraps);
    }
    host.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn same_second_revoke_with_lower_id_is_applied_after_invite() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let host = Keys::generate();
    let guest = Keys::generate();
    let service = relay.service(&dir, &guest, contacts(&[&host])).await;
    let now = nosblox_social::util::unix_now();
    let id = "11111111111111111111111111111111";
    relay
        .add(
            &host,
            &guest.public_key(),
            &raw_revoke(id, "00000000000000000000000000000000", now),
        )
        .await;
    relay
        .add(
            &host,
            &guest.public_key(),
            &raw_invite(id, "ffffffffffffffffffffffffffffffff", now),
        )
        .await;
    let report = service.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 2);
    assert_eq!(report.flow_applied, 2);
    assert!(report.flow_refused.is_empty());
    assert_eq!(
        service.invites().received[0].state,
        ReceivedInviteState::Revoked
    );
    assert!(service.invites().pending_revocations.is_empty());
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn earlier_sync_revocation_survives_restart_and_does_not_affect_another_host() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let dir = TempDir::new();
    let host = Keys::generate();
    let other = Keys::generate();
    let guest = Keys::generate();
    let service = relay
        .service(&dir, &guest, contacts(&[&host, &other]))
        .await;
    let now = nosblox_social::util::unix_now();
    let id = "11111111111111111111111111111111";
    relay
        .add(
            &other,
            &guest.public_key(),
            &raw_revoke(id, "22222222222222222222222222222222", now),
        )
        .await;
    let report = service.sync_inbox().await.unwrap();
    assert_eq!(report.flow_applied, 1);
    assert!(report.flow_refused.is_empty());
    assert!(service.invites().received.is_empty());
    assert_eq!(
        service.invites().pending_revocations[0].host,
        other.public_key()
    );
    assert_eq!(
        service.invites().pending_revocations[0].keep_until,
        now + 86400
    );
    let before = service.invites();
    service.shutdown().await;
    let service = relay
        .service(&dir, &guest, contacts(&[&host, &other]))
        .await;
    assert_eq!(service.invites(), before);
    relay
        .add(
            &host,
            &guest.public_key(),
            &raw_invite(id, "33333333333333333333333333333333", now),
        )
        .await;
    assert_eq!(service.sync_inbox().await.unwrap().flow_applied, 1);
    assert_eq!(service.invites().received[0].host, host.public_key());
    assert_eq!(
        service.invites().received[0].state,
        ReceivedInviteState::Pending
    );
    assert_eq!(service.invites().pending_revocations.len(), 1);
    relay
        .add(
            &other,
            &guest.public_key(),
            &raw_invite(id, "44444444444444444444444444444444", now),
        )
        .await;
    let report = service.sync_inbox().await.unwrap();
    assert_eq!(report.flow_applied, 1);
    assert!(report.flow_refused.is_empty());
    assert_eq!(
        service.invites().received[0].state,
        ReceivedInviteState::Pending
    );
    assert_eq!(service.invites().received[1].host, other.public_key());
    assert_eq!(
        service.invites().received[1].state,
        ReceivedInviteState::Revoked
    );
    assert!(service.invites().pending_revocations.is_empty());
    service.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn concurrent_invite_and_sync_keep_both_updates_and_reload_the_same_book() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    for sync_first in [false, true] {
        let dir = TempDir::new();
        let owner = Keys::generate();
        let peer = Keys::generate();
        let service = relay.service(&dir, &owner, contacts(&[&peer])).await;
        let now = nosblox_social::util::unix_now();
        let incoming_id = "11111111111111111111111111111111";
        relay
            .add(
                &peer,
                &owner.public_key(),
                &raw_invite(incoming_id, "22222222222222222222222222222222", now),
            )
            .await;
        let peer_key = peer.public_key();
        let send = service.invite(
            &peer_key,
            "skycraft".into(),
            "0.1.2".into(),
            Some(HASH.into()),
            None,
            86400,
        );
        let sync = service.sync_inbox();
        let (sent, synced) = tokio::time::timeout(Duration::from_secs(10), async {
            if sync_first {
                let (synced, sent) = tokio::join!(sync, send);
                (sent, synced)
            } else {
                tokio::join!(send, sync)
            }
        })
        .await
        .unwrap();
        let (outgoing, _) = sent.unwrap();
        let report = synced.unwrap();
        assert_eq!(report.flow_applied, 1);
        assert!(report.flow_refused.is_empty());
        let book = service.invites();
        assert_eq!(book.hosted.len(), 1);
        assert_eq!(book.hosted[0], outgoing);
        assert_eq!(book.received.len(), 1);
        assert_eq!(book.received[0].invite_id, incoming_id);
        assert_eq!(book.received[0].host, peer.public_key());
        assert_eq!(book.received[0].state, ReceivedInviteState::Pending);
        assert_eq!(service.messages().len(), 1);
        assert_eq!(service.sent().len(), 1);
        let state: serde_json::Value = serde_json::from_slice(&dir.bytes()).unwrap();
        assert_eq!(
            serde_json::from_value::<InviteBook>(state["invites"].clone()).unwrap(),
            book
        );
        service.shutdown().await;
        let restarted = relay.service(&dir, &owner, contacts(&[&peer])).await;
        assert_eq!(restarted.invites(), book);
        assert_eq!(restarted.messages().len(), 1);
        assert_eq!(restarted.sent().len(), 1);
        restarted.shutdown().await;
    }
    relay.stop().await;
}

#[tokio::test]
async fn two_identity_flow_and_joined_books_survive_restart() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    let id = invite(&host, &b).await;
    accept(&host, &guest, &id).await;
    let supplied = descriptor();
    let (entry, send_report) = host.send_session(&id, supplied.clone()).await.unwrap();
    assert_eq!(entry.state, HostedInviteState::SessionSent);
    assert_eq!(send_report.recipient_npub, npub(&b.public_key()));
    let report = guest.sync_inbox().await.unwrap();
    assert_eq!(report.flow_applied, 1);
    assert!(report.flow_refused.is_empty());
    let ReceivedInviteState::Joinable {
        descriptor,
        session_expires_at,
    } = guest.invites().received[0].state.clone()
    else {
        panic!("An accepted invite with a valid session must become joinable.");
    };
    assert_ne!(descriptor.session_id, supplied.session_id);
    assert_eq!(descriptor.package_id, "skycraft");
    assert_eq!(descriptor.package_version, "0.1.2");
    assert_eq!(descriptor.package_sha256.as_deref(), Some(HASH));
    assert_eq!(descriptor.game_version.as_deref(), Some("1.7.104"));
    assert_eq!(descriptor.join, supplied.join);
    let sent = host.sent();
    // Check the built session's spec TTL, independently of the received state.
    let session = sent
        .iter()
        .find(|entry| entry.message.id() == send_report.message_id)
        .unwrap();
    let SignalMessage::Session {
        descriptor: sent_descriptor,
        ..
    } = &session.message
    else {
        panic!("Sending a session must record a session message.");
    };
    assert_eq!(&descriptor, sent_descriptor);
    assert_eq!(session_expires_at, session.message.sent_at() + 43200);
    assert_eq!(
        guest.mark_joined(&id).await.unwrap().state,
        ReceivedInviteState::Joined {
            descriptor: descriptor.clone(),
            session_expires_at,
        }
    );
    let a_book = serde_json::to_vec(&host.invites()).unwrap();
    let b_book = serde_json::to_vec(&guest.invites()).unwrap();
    let a_sent = host.sent();
    let b_sent = guest.sent();
    host.shutdown().await;
    guest.shutdown().await;
    drop(host);
    drop(guest);
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    assert_eq!(serde_json::to_vec(&host.invites()).unwrap(), a_book);
    assert_eq!(serde_json::to_vec(&guest.invites()).unwrap(), b_book);
    assert_eq!(host.sent(), a_sent);
    assert_eq!(guest.sent(), b_sent);
    assert_eq!(guest.sync_inbox().await.unwrap().flow_applied, 0);
    host.shutdown().await;
    guest.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn consent_blocks_early_session_and_third_contact_forgery() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let c = Keys::generate();
    let host = relay.service(&a_dir, &a, contacts(&[&b, &c])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a, &c])).await;
    let id = invite(&host, &b).await;
    let before = unchanged(&host, &a_dir);
    let wraps = relay.wraps(b.public_key()).await;
    let error = host.send_session(&id, descriptor()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::SignalFlow);
    assert_eq!(
        error.to_string(),
        "SIGNAL_FLOW: This sender or action is not allowed for this invite state."
    );
    assert_eq!(unchanged(&host, &a_dir), before);
    assert_eq!(relay.wraps(b.public_key()).await, wraps);
    accept(&host, &guest, &id).await;
    let now = nosblox_social::util::unix_now();
    relay
        .add(
            &c,
            &b.public_key(),
            &SignalMessage::Session {
                v: 1,
                id: "33333333333333333333333333333333".into(),
                sent_at: now,
                expires_at: now + 43200,
                invite_id: id,
                descriptor: descriptor(),
            },
        )
        .await;
    let report = guest.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.flow_applied, 0);
    assert_eq!(
        report.flow_refused,
        BTreeMap::from([("FLOW_NOT_ALLOWED".into(), 1)])
    );
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Accepted
    );
    assert_eq!(guest.invites().received[0].host, a.public_key());
    host.shutdown().await;
    guest.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn revoke_after_acceptance_makes_later_session_unjoinable() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    let id = invite(&host, &b).await;
    accept(&host, &guest, &id).await;
    let (entry, report) = host.revoke(&id, Some("Game ended".into())).await.unwrap();
    assert_eq!(entry.state, HostedInviteState::Revoked);
    assert_eq!(report.recipient_npub, npub(&b.public_key()));
    assert_eq!(guest.sync_inbox().await.unwrap().flow_applied, 1);
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Revoked
    );
    let now = nosblox_social::util::unix_now();
    relay
        .add(
            &a,
            &b.public_key(),
            &SignalMessage::Session {
                v: 1,
                id: "44444444444444444444444444444444".into(),
                sent_at: now,
                expires_at: now + 43200,
                invite_id: id.clone(),
                descriptor: descriptor(),
            },
        )
        .await;
    let report = guest.sync_inbox().await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.flow_applied, 0);
    assert_eq!(
        report.flow_refused,
        BTreeMap::from([("FLOW_NOT_ALLOWED".into(), 1)])
    );
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Revoked
    );
    let before = unchanged(&guest, &b_dir);
    assert_eq!(
        guest.mark_joined(&id).await.unwrap_err().code,
        ErrorCode::SignalFlow
    );
    assert_eq!(unchanged(&guest, &b_dir), before);
    host.shutdown().await;
    guest.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn every_published_flow_operation_is_atomic_when_all_relays_reject() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let healthy = Fixture::new().await;
    let rejecting = Fixture::with_relay(
        LocalRelay::builder()
            .blacklist_kinds(&[Kind::GiftWrap])
            .build(),
    )
    .await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let host = healthy.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = healthy.service(&b_dir, &b, contacts(&[&a])).await;
    let accepted_id = invite(&host, &b).await;
    accept(&host, &guest, &accepted_id).await;
    let pending_id = invite(&host, &b).await;
    guest.sync_inbox().await.unwrap();
    host.set_relays(vec![entry(&rejecting.url)]).await.unwrap();
    guest.set_relays(vec![entry(&rejecting.url)]).await.unwrap();
    let a_before = unchanged(&host, &a_dir);
    let b_before = unchanged(&guest, &b_dir);
    assert_eq!(
        host.invite(
            &b.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            Some(HASH.into()),
            None,
            86400
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(unchanged(&host, &a_dir), a_before);
    for accept in [true, false] {
        assert_eq!(
            guest.respond(&pending_id, accept).await.unwrap_err().code,
            ErrorCode::PublishFailed
        );
        assert_eq!(unchanged(&guest, &b_dir), b_before);
    }
    assert_eq!(
        host.send_session(&accepted_id, descriptor())
            .await
            .unwrap_err()
            .code,
        ErrorCode::PublishFailed
    );
    assert_eq!(unchanged(&host, &a_dir), a_before);
    assert_eq!(
        host.revoke(&accepted_id, None).await.unwrap_err().code,
        ErrorCode::PublishFailed
    );
    assert_eq!(unchanged(&host, &a_dir), a_before);
    assert!(rejecting.wraps(a.public_key()).await.is_empty());
    assert!(rejecting.wraps(b.public_key()).await.is_empty());
    host.shutdown().await;
    guest.shutdown().await;
    healthy.stop().await;
    rejecting.stop().await;
}

#[tokio::test]
async fn declined_response_uses_book_host_and_blocks_session() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    let id = invite(&host, &b).await;
    guest.sync_inbox().await.unwrap();
    let (entry, report) = guest.respond(&id, false).await.unwrap();
    assert_eq!(entry.state, ReceivedInviteState::Declined);
    assert_eq!(report.recipient_npub, npub(&a.public_key()));
    assert_eq!(host.sync_inbox().await.unwrap().flow_applied, 1);
    assert_eq!(host.invites().hosted[0].state, HostedInviteState::Declined);
    let before = unchanged(&host, &a_dir);
    assert_eq!(
        host.send_session(&id, descriptor()).await.unwrap_err().code,
        ErrorCode::SignalFlow
    );
    assert_eq!(unchanged(&host, &a_dir), before);
    host.shutdown().await;
    guest.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn sync_expires_both_books_and_clock_rollback_cannot_restore_them() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let a_dir = TempDir::new();
    let b_dir = TempDir::new();
    let a = Keys::generate();
    let b = Keys::generate();
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    let (entry, _) = host
        .invite(
            &b.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            600,
        )
        .await
        .unwrap();
    guest.sync_inbox().await.unwrap();
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Pending
    );
    for service in [&host, &guest] {
        let report = service.sync_inbox_at(entry.expires_at + 1).await.unwrap();
        assert_eq!(report.flow_applied, 0);
        assert!(report.flow_refused.is_empty());
    }
    assert_eq!(host.invites().hosted[0].state, HostedInviteState::Expired);
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Expired
    );
    // A sync with the clock rolled back past the saved floor is refused (F3) and
    // changes nothing; the expired invite stays expired.
    let before_sync = unchanged(&guest, &b_dir);
    assert_eq!(
        guest
            .sync_inbox_at(entry.created_at)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalClockBehind
    );
    assert_eq!(unchanged(&guest, &b_dir), before_sync);
    assert_eq!(
        guest.invites().received[0].state,
        ReceivedInviteState::Expired
    );
    // The floor is 601 s ahead of the wall clock: sends refuse outright.
    let before = unchanged(&guest, &b_dir);
    assert_eq!(
        guest
            .respond(&entry.invite_id, true)
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalClockBehind
    );
    assert_eq!(unchanged(&guest, &b_dir), before);
    host.shutdown().await;
    guest.shutdown().await;
    relay.stop().await;
}

#[tokio::test]
async fn accepted_internet_invite_exchanges_opaque_frames_on_one_opted_in_private_relay() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = Fixture::new().await;
    let (a, b) = (Keys::generate(), Keys::generate());
    let (a_dir, b_dir) = (TempDir::new(), TempDir::new());
    let host = relay.service(&a_dir, &a, contacts(&[&b])).await;
    let guest = relay.service(&b_dir, &b, contacts(&[&a])).await;
    let mut private = entry(&relay.url);
    private.private = true;
    host.set_relays(vec![private.clone()]).await.unwrap();

    let (invite, _) = host
        .invite(
            &b.public_key(),
            "bo2rust".into(),
            "0.2.0".into(),
            None,
            None,
            600,
        )
        .await
        .unwrap();
    accept(&host, &guest, &invite.invite_id).await;
    let now = nosblox_social::util::unix_now();
    let new_route = |slot| {
        InternetRoute::new(
            InternetSeat {
                invite_id: invite.invite_id.clone(),
                package_id: invite.package_id.clone(),
                session: "13".repeat(16),
                slot,
                expires_at: now + 120,
                host: a.public_key(),
                guest: b.public_key(),
            },
            now,
        )
        .unwrap()
    };
    let (mut host_route, mut guest_route) = (new_route(7), new_route(7));
    let offer = "ac".repeat(1600);
    let answer = "3e".repeat(1500);
    assert_eq!(
        guest
            .publish_internet_frame(&relay.url, &guest_route, InternetRole::Offer, offer.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidRelayUrl
    );
    guest.set_relays(vec![private.clone()]).await.unwrap();
    let before = (unchanged(&host, &a_dir), unchanged(&guest, &b_dir));
    guest.set_allowlist(HashSet::new()).await;
    assert_eq!(
        guest
            .publish_internet_frame(&relay.url, &guest_route, InternetRole::Offer, offer.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::SignalNotContact
    );
    guest.set_allowlist(contacts(&[&a])).await;
    let watcher_dir = TempDir::new();
    let watcher = SignalService::start(
        SignalConfig {
            data_dir: watcher_dir.0.clone(),
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::ReadOnly(b.public_key()),
        vec![private],
        contacts(&[&a]),
    )
    .await
    .unwrap();
    let unsupported = watcher
        .fetch_seat_grant(&relay.url, &mut guest_route)
        .await
        .err()
        .unwrap();
    assert_eq!(unsupported.code, ErrorCode::IdentityReadOnly);
    watcher.shutdown().await;
    assert!(
        guest
            .fetch_seat_grant(&relay.url, &mut guest_route)
            .await
            .unwrap()
            .is_none()
    );

    let wire_code = "0123456789ABCDEFGHJK";
    let game_join_code = nosblox_social::signal::GameJoinCode::parse(wire_code).unwrap();
    // A hidden valid grant from the wrong signer, sent directly to the local
    // fixture relay, cannot replace the invite's original host.
    let stranger = Keys::generate();
    let spoofed_host_book = host.invites();
    let mut spoofed_route = InternetRoute::new(
        InternetSeat {
            invite_id: invite.invite_id.clone(),
            package_id: invite.package_id.clone(),
            session: "40".repeat(16),
            slot: 1,
            expires_at: now + 120,
            host: stranger.public_key(),
            guest: b.public_key(),
        },
        now,
    )
    .unwrap();
    // A hosted book has no owner field, so a different local signer can have
    // structurally valid matching metadata. The guest must authenticate it.
    let (spoof, _) = spoofed_route
        .issue_seat_grant(&spoofed_host_book, &stranger, &game_join_code, now)
        .unwrap();
    assert!(relay.relay.add_event(spoof).await.unwrap().is_success());
    assert!(
        guest
            .fetch_seat_assignment(
                &relay.url,
                a.public_key(),
                &invite.invite_id,
                &invite.package_id
            )
            .await
            .unwrap()
            .is_none()
    );

    let host_key = host
        .publish_seat_grant(&relay.url, &mut host_route, &game_join_code)
        .await
        .unwrap();
    assert!(
        host.publish_seat_grant(&relay.url, &mut host_route, &game_join_code)
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_grant(&relay.url, &mut new_route(6))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        host.publish_seat_grant(&relay.url, &mut new_route(6), &game_join_code)
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_assignment(
                &relay.url,
                a.public_key(),
                &invite.invite_id,
                "wrong-package"
            )
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_assignment(
                &relay.url,
                a.public_key(),
                &"a0".repeat(16),
                &invite.package_id
            )
            .await
            .is_err()
    );
    let (mut guest_route, guest_key) = guest
        .fetch_seat_assignment(
            &relay.url,
            a.public_key(),
            &invite.invite_id,
            &invite.package_id,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(guest_route.assignment() == host_route.assignment());
    assert!(
        guest
            .fetch_seat_assignment(
                &relay.url,
                a.public_key(),
                &invite.invite_id,
                &invite.package_id
            )
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_grant(&relay.url, &mut new_route(7))
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_grant(&relay.url, &mut new_route(6))
            .await
            .is_err()
    );
    assert!(
        guest
            .fetch_seat_grant(&relay.url, &mut guest_route)
            .await
            .unwrap()
            .is_none()
    );
    let guest_wraps = relay.wraps(b.public_key()).await;
    guest_key.with_game_join_code(|code| assert!(code == wire_code));
    host_key.with_game_join_code(|code| assert!(code == wire_code));
    host_key.with_controller_hex(|host_key| {
        guest_key.with_controller_hex(|guest_key| assert!(guest_key == host_key));
        assert!(
            guest_wraps
                .iter()
                .all(|wrap| !wrap.content.contains(host_key))
        );
    });

    assert_eq!(
        host.fetch_internet_frame(&relay.url, &mut host_route, InternetRole::Offer)
            .await
            .unwrap(),
        None
    );

    guest
        .publish_internet_frame(&relay.url, &guest_route, InternetRole::Offer, offer.clone())
        .await
        .unwrap();
    assert_eq!(
        host.fetch_internet_frame(&relay.url, &mut host_route, InternetRole::Offer)
            .await
            .unwrap(),
        Some(offer.clone())
    );
    assert_eq!(
        host.fetch_internet_frame(&relay.url, &mut host_route, InternetRole::Offer)
            .await
            .unwrap(),
        None
    );
    host.publish_internet_frame(
        &relay.url,
        &host_route,
        InternetRole::Answer,
        answer.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        guest
            .fetch_internet_frame(&relay.url, &mut guest_route, InternetRole::Answer)
            .await
            .unwrap(),
        Some(answer.clone())
    );

    assert!(before == (unchanged(&host, &a_dir), unchanged(&guest, &b_dir)));
    assert!(
        relay
            .wraps(a.public_key())
            .await
            .iter()
            .all(|wrap| !wrap.content.contains(&offer))
    );
    assert!(
        relay
            .wraps(b.public_key())
            .await
            .iter()
            .all(|wrap| !wrap.content.contains(&answer))
    );
    guest.shutdown().await;
    host.shutdown().await;
    relay.stop().await;
}
