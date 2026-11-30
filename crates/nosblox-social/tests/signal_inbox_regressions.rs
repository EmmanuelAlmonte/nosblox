//! S8.1 wave 1 regressions (signaling core, F1-F5). Each test is a review
//! probe with its assertion inverted: it failed before the matching fix.

use futures::{SinkExt, StreamExt};
use nosblox_social::signal::{
    HostedInviteState, InviteBook, Join, MAX_INVITE_TTL_SECS, ReceivedInviteState,
    SessionDescriptor, SignalMessage,
};
use nosblox_social::{
    ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService, util::unix_now,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::nips::{nip44, nip59::GiftWrapSealBuilder};
use nostr::types::Timestamp;
use nostr_sdk::client::{Client, ReqTarget};
use nostr_sdk::local_relay::LocalRelay;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// Generous: the PC is shared, and these tests make no throughput claims.
const TIMEOUT: Duration = Duration::from_secs(30);
static RELAY_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-signal-regression-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn state(&self) -> Vec<u8> {
        std::fs::read(self.0.join("signal-state.json")).unwrap_or_default()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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
        note: None,
    }
}

fn revoke(sent_at: u64, id: u128) -> SignalMessage {
    SignalMessage::Revoke {
        v: 1,
        id: format!("{:032x}", id + (1 << 64)),
        sent_at,
        expires_at: sent_at + 86400,
        invite_id: format!("{id:032x}"),
        reason: None,
    }
}

fn descriptor() -> SessionDescriptor {
    SessionDescriptor {
        session_id: "0".repeat(32),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        game_version: None,
        join: Join::Address {
            host: "192.168.1.20".into(),
            port: 25565,
        },
    }
}

/// Standard NIP-59 seal and rumor; only the relay-visible wrap time is fixed.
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

async fn local_relay() -> (LocalRelay, String) {
    let relay = LocalRelay::new();
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

/// Two relays, returned in scan order for public entries (URL order).
async fn sorted_relays() -> ((LocalRelay, String), (LocalRelay, String)) {
    let a = local_relay().await;
    let b = local_relay().await;
    if a.1 < b.1 { (a, b) } else { (b, a) }
}

async fn start(
    dir: &TempDir,
    keys: &Keys,
    relays: Vec<RelayEntry>,
    follows: &[&Keys],
) -> SignalService {
    SignalService::start(
        config(dir),
        LoadedIdentity::Local(keys.clone()),
        relays,
        follows.iter().map(|keys| keys.public_key()).collect(),
    )
    .await
    .unwrap()
}

async fn service(dir: &TempDir, keys: &Keys, urls: &[&str], follows: &[&Keys]) -> SignalService {
    let relays = urls
        .iter()
        .map(|url| RelayEntry::public(*url, true, true))
        .collect();
    start(dir, keys, relays, follows).await
}

fn scan(report: &nosblox_social::InboxReport, url: &str) -> usize {
    report
        .relays
        .iter()
        .position(|scan| scan.url.trim_end_matches('/') == url)
        .unwrap()
}

// F1: 2,000 tiny junk wraps on the relay scanned first take only that relay's
// share; the contact's invite that exists only on the later relay is read.
#[tokio::test]
async fn event_flood_on_first_relay_leaves_later_relay_its_share() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let ((first, first_url), (second, second_url)) = sorted_relays().await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    let stranger = Keys::generate();
    let now = unix_now();
    for index in 0..2000u64 {
        let junk = junk_wrap(
            &stranger,
            &owner.public_key(),
            now - 1 - index,
            format!("junk {index}"),
        );
        assert!(first.add_event(junk).await.unwrap().is_success());
    }
    let genuine = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 5);
    assert!(second.add_event(genuine).await.unwrap().is_success());
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&first_url, &second_url], &[&friend]).await;
    let report = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.answered.len(), 2);
    assert!(report.truncated);
    let flooded = &report.relays[scan(&report, &first_url)];
    assert_eq!(report.relays[0].url, flooded.url);
    assert!(flooded.answered && !flooded.complete);
    assert_eq!(
        serde_json::to_value(flooded.stopped_by).unwrap(),
        "eventCap"
    );
    assert_eq!(flooded.events, 1000);
    let later = &report.relays[scan(&report, &second_url)];
    assert!(later.answered && later.complete);
    assert!(later.stopped_by.is_none());
    assert_eq!(svc.invites().received.len(), 1);
    assert_eq!(svc.invites().received[0].host, friend.public_key());
    svc.shutdown().await;
    first.shutdown();
    second.shutdown();
}

// F1b: ~18 MB of 60 KB junk on the first relay used to stop the shared byte
// budget before that relay's EOSE, so no relay "answered" and every sync
// failed. Now the flooded relay answers its first page and stops at its share.
#[tokio::test]
async fn byte_flood_on_first_relay_no_longer_fails_every_sync() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let ((first, first_url), (second, second_url)) = sorted_relays().await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    let stranger = Keys::generate();
    let now = unix_now();
    for index in 0..300u64 {
        let junk = junk_wrap(
            &stranger,
            &owner.public_key(),
            now - 1 - index,
            format!("{index:04}{}", "x".repeat(59_996)),
        );
        assert!(first.add_event(junk).await.unwrap().is_success());
    }
    let genuine = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 5);
    assert!(second.add_event(genuine).await.unwrap().is_success());
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&first_url, &second_url], &[&friend]).await;
    let report = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.answered.len(), 2, "{:?}", report.failed);
    let flooded = &report.relays[scan(&report, &first_url)];
    assert_eq!(
        serde_json::to_value(flooded.stopped_by).unwrap(),
        "byteBudget"
    );
    assert!(flooded.bytes < 8 * 1024 * 1024 + 100_000);
    assert!(report.relays[scan(&report, &second_url)].complete);
    assert_eq!(svc.invites().received.len(), 1);
    // The next sync still works; the duplicate is refused, not re-applied.
    let again = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(again.accepted, 0);
    assert_eq!(again.rejected.get("SIGNAL_DUPLICATE"), Some(&1));
    svc.shutdown().await;
    first.shutdown();
    second.shutdown();
}

// F1: a private relay is scanned before public relays, whatever its URL.
#[tokio::test]
async fn private_relay_is_scanned_before_a_public_relay_that_sorts_first() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let ((first, first_url), (second, second_url)) = sorted_relays().await;
    let owner = Keys::generate();
    let dir = TempDir::new();
    let relays = vec![
        RelayEntry::public(&first_url, true, true),
        RelayEntry {
            private: true,
            ..RelayEntry::public(&second_url, true, true)
        },
    ];
    let svc = start(&dir, &owner, relays, &[]).await;
    let report = svc.sync_inbox().await.unwrap();
    let order: Vec<_> = report
        .relays
        .iter()
        .map(|scan| scan.url.trim_end_matches('/').to_owned())
        .collect();
    assert_eq!(order, vec![second_url, first_url]);
    svc.shutdown().await;
    first.shutdown();
    second.shutdown();
}

// F2a: a complete scan of a relay holding one invite ends on the inclusive
// `until` repeat of that invite. That is completion, not a stalled page.
#[tokio::test]
async fn complete_single_invite_scan_is_not_truncated() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let (relay, url) = local_relay().await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    let now = unix_now();
    let genuine = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 5);
    assert!(relay.add_event(genuine).await.unwrap().is_success());
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&url], &[&friend]).await;
    let report = svc.sync_inbox_at(now).await.unwrap();
    let scan = &report.relays[0];
    assert_eq!(report.accepted, 1);
    assert!(report.failed.is_empty());
    assert!(!report.truncated);
    assert_eq!(scan.pages, 2);
    assert!(scan.answered && scan.complete);
    assert!(scan.stopped_by.is_none());
    assert!(scan.error.is_none());
    svc.shutdown().await;
    relay.shutdown();
}

// F2b: a relay that answers page 1 and then CLOSES page 2 did not scan the
// older events. The report says so: pageFailed, truncated, not complete.
#[tokio::test]
async fn relay_that_closes_second_page_is_reported_incomplete() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    let now = unix_now();
    let genuine = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 5);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = requests.clone();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = async_wsocket::native::accept_async(socket).await.unwrap();
        while let Some(Ok(request)) = socket.next().await {
            let Ok(text) = request.to_text() else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            if value[0] != "REQ" {
                continue;
            }
            let id = value[1].as_str().unwrap().to_owned();
            let reply = if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                socket
                    .send(async_wsocket::native::Message::Text(
                        json!(["EVENT", id, genuine]).to_string().into(),
                    ))
                    .await
                    .unwrap();
                json!(["EOSE", id])
            } else {
                json!(["CLOSED", id, "rate-limited: slow down"])
            };
            socket
                .send(async_wsocket::native::Message::Text(
                    reply.to_string().into(),
                ))
                .await
                .unwrap();
        }
    });
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&url], &[&friend]).await;
    let report = svc.sync_inbox_at(now).await.unwrap();
    let scan = &report.relays[0];
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert_eq!(report.accepted, 1);
    assert_eq!(scan.pages, 2);
    assert_eq!(report.answered.len(), 1);
    assert!(scan.answered && !scan.complete);
    assert_eq!(serde_json::to_value(scan.stopped_by).unwrap(), "pageFailed");
    // The SDK reports the CLOSED through either stream first.
    assert!(scan.error.is_some());
    assert!(report.truncated);
    svc.shutdown().await;
    server.abort();
}

/// A whitelist relay (like Netstr's) that refuses every read of this account.
#[derive(Debug)]
struct Whitelist;

impl nostr_sdk::local_relay::QueryPolicy for Whitelist {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a std::net::SocketAddr,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = nostr_sdk::local_relay::QueryPolicyResult> + Send + 'a,
        >,
    > {
        Box::pin(async {
            nostr_sdk::local_relay::QueryPolicyResult::Reject {
                prefix: nostr::message::MachineReadablePrefix::Restricted,
                message: "your public key is not in the whitelist".into(),
            }
        })
    }
}

// Emma's Mac (2026-11-30): the invite poll said "Couldn't reach any relay."
// for a whitelist refusal. It is RELAY_RESTRICTED, per relay and overall.
#[tokio::test]
async fn whitelist_relay_refusal_is_restricted_not_unreachable() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let relay = LocalRelay::builder().query_policy(Whitelist).build();
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    let owner = Keys::generate();
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&url], &[]).await;
    let error = svc.sync_inbox_at(unix_now()).await.unwrap_err();
    assert_eq!(
        error.code,
        nosblox_social::ErrorCode::RelayRestricted,
        "{error}"
    );
    assert!(!error.message.contains("whitelist"), "{error}");
    svc.shutdown().await;
    relay.shutdown();
}

// F3: a floor that is ahead of the wall clock (here within the 5-minute
// skew) is never used as sentAt. Outgoing messages carry the wall clock.
#[tokio::test]
async fn invites_are_stamped_with_the_wall_clock_not_the_floor() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let (relay, url) = local_relay().await;
    let host = Keys::generate();
    let guest = Keys::generate();
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = service(&host_dir, &host, &[&url], &[&guest]).await;
    let guest_svc = service(&guest_dir, &guest, &[&url], &[&host]).await;
    let now = unix_now();
    host_svc.sync_inbox_at(now + 200).await.unwrap();
    let (hosted, report) = host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    let after = unix_now();
    assert!(!report.accepted_by.is_empty());
    assert!(
        (now..=after).contains(&hosted.created_at),
        "sentAt {} is not the wall clock {now}..={after}",
        hosted.created_at
    );
    let synced = guest_svc.sync_inbox().await.unwrap();
    assert_eq!(synced.accepted, 1, "{:?}", synced.rejected);
    assert_eq!(guest_svc.invites().received[0].invite_id, hosted.invite_id);
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
}

// F3: after one sync with the clock an hour fast, a send at the corrected
// clock used to be stamped an hour ahead, reported as accepted and silently
// refused by every recipient. Now it is refused here, before any relay.
#[tokio::test]
async fn sends_refuse_when_the_clock_is_far_behind_the_floor() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let (relay, url) = local_relay().await;
    let host = Keys::generate();
    let guest = Keys::generate();
    let dir = TempDir::new();
    let svc = service(&dir, &host, &[&url], &[&guest]).await;
    let now = unix_now();
    svc.sync_inbox_at(now + 3600).await.unwrap();
    let before = (svc.invites(), dir.state());
    let error = svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SignalClockBehind);
    assert!(error.message.contains("clock"), "{}", error.message);
    assert_eq!((svc.invites(), dir.state()), before);
    let client = Client::default();
    client.add_relay(url.as_str()).and_connect().await.unwrap();
    let stored = client
        .fetch_events(ReqTarget::single(
            url.as_str(),
            [Filter::new()
                .kind(Kind::GiftWrap)
                .pubkey(guest.public_key())],
        ))
        .timeout(TIMEOUT)
        .await
        .unwrap();
    assert_eq!(stored.len(), 0);
    client.shutdown().await;
    svc.shutdown().await;
    relay.shutdown();
}

// F5: a full received-invite list is temporary. The refused invite keeps no
// replay key, so it is applied on the sync after a slot frees.
#[tokio::test]
async fn too_many_refusal_is_retried_after_a_slot_frees() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let (relay, url) = local_relay().await;
    let owner = Keys::generate();
    let busy = Keys::generate();
    let friend = Keys::generate();
    let now = unix_now();
    for index in 0..200u64 {
        let wrap = timed_wrap(
            &busy,
            &owner.public_key(),
            &invite(now, 1000 + u128::from(index)),
            now - 10 - index,
        );
        assert!(relay.add_event(wrap).await.unwrap().is_success());
    }
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&url], &[&busy, &friend]).await;
    svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(svc.invites().received.len(), 200);
    let wrap = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 5);
    assert!(relay.add_event(wrap).await.unwrap().is_success());
    let refused = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(refused.flow_refused.get("FLOW_TOO_MANY"), Some(&1));
    assert_eq!(refused.accepted, 0);
    assert!(
        svc.messages()
            .iter()
            .all(|m| m.sender != friend.public_key().to_hex())
    );
    // The player declines one of the busy contact's invites: a slot is free.
    let declined = svc.invites().received[0].invite_id.clone();
    svc.respond(&declined, false).await.unwrap();
    let retried = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(retried.accepted, 1);
    assert_eq!(retried.rejected.get("SIGNAL_DUPLICATE"), Some(&200));
    assert!(retried.flow_refused.is_empty());
    let book = svc.invites();
    let entry = book
        .received
        .iter()
        .find(|entry| entry.host == friend.public_key())
        .unwrap();
    assert_eq!(entry.state, ReceivedInviteState::Pending);
    assert_eq!(
        svc.messages()
            .iter()
            .filter(|m| m.sender == friend.public_key().to_hex())
            .count(),
        1
    );
    svc.shutdown().await;
    // The released key and message leave a state file that reloads.
    let restarted = service(&dir, &owner, &[&url], &[&busy, &friend]).await;
    assert_eq!(restarted.invites(), book);
    restarted.shutdown().await;
    relay.shutdown();
}

// F5: the same for a revoke refused while 200 pending revocations are live.
// Once they lapse, the revoke is kept, and the later invite starts revoked.
#[tokio::test]
async fn full_pending_revocations_refusal_is_retried_after_they_lapse() {
    let _guard = RELAY_TEST_LOCK.lock().await;
    let (relay, url) = local_relay().await;
    let owner = Keys::generate();
    let busy = Keys::generate();
    let friend = Keys::generate();
    let now = unix_now();
    // Kept until now + 6400; their wraps stay inside later scan windows.
    let early = now - 80_000;
    for index in 0..200u64 {
        let wrap = timed_wrap(
            &busy,
            &owner.public_key(),
            &revoke(early, 5000 + u128::from(index)),
            now - 10 - index,
        );
        assert!(relay.add_event(wrap).await.unwrap().is_success());
    }
    let wrap = timed_wrap(&friend, &owner.public_key(), &revoke(now, 1), now - 5);
    assert!(relay.add_event(wrap).await.unwrap().is_success());
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &[&url], &[&busy, &friend]).await;
    let refused = svc.sync_inbox_at(now).await.unwrap();
    assert_eq!(refused.flow_refused.get("FLOW_TOO_MANY"), Some(&1));
    assert_eq!(svc.invites().pending_revocations.len(), 200);
    let lapsed = now + 6401;
    let retried = svc.sync_inbox_at(lapsed).await.unwrap();
    assert_eq!(retried.accepted, 1, "{:?}", retried.rejected);
    let pending = svc.invites().pending_revocations;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].host, friend.public_key());
    let wrap = timed_wrap(&friend, &owner.public_key(), &invite(now, 1), now - 4);
    assert!(relay.add_event(wrap).await.unwrap().is_success());
    svc.sync_inbox_at(lapsed).await.unwrap();
    assert_eq!(
        svc.invites().received[0].state,
        ReceivedInviteState::Revoked
    );
    svc.shutdown().await;
    relay.shutdown();
}

fn late_session_books(t0: u64) -> (InviteBook, InviteBook, String, SignalMessage) {
    let host = Keys::generate().public_key();
    let guest = Keys::generate().public_key();
    let mut host_book = InviteBook::default();
    let mut guest_book = InviteBook::default();
    let (invite, hosted) = host_book
        .create_invite(
            guest,
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
            t0,
        )
        .unwrap();
    guest_book.apply_incoming(host, &invite, t0 + 1).unwrap();
    let accepted_at = t0 + 20 * 3600;
    let (response, _) = guest_book.accept(&hosted.invite_id, accepted_at).unwrap();
    host_book
        .apply_incoming(guest, &response, accepted_at + 1)
        .unwrap();
    let (session, _) = host_book
        .send_session(&hosted.invite_id, descriptor(), accepted_at + 2)
        .unwrap();
    guest_book
        .apply_incoming(host, &session, accepted_at + 3)
        .unwrap();
    (host_book, guest_book, hosted.invite_id, session)
}

// F4: a session sent late in the invite's life used to keep the guest
// joinable for up to 12 h after the host lost revoke at invite expiry. The
// session now ends with the invite, so revoke covers the whole join window.
#[test]
fn late_session_ends_with_the_invite_on_both_sides() {
    let t0 = 1_000_000;
    let invite_expires = t0 + MAX_INVITE_TTL_SECS;
    let (mut host_book, mut guest_book, invite_id, session) = late_session_books(t0);
    assert_eq!(session.expires_at(), invite_expires);
    assert!(matches!(
        guest_book.received[0].state,
        ReceivedInviteState::Joinable { session_expires_at, .. } if session_expires_at == invite_expires
    ));
    // Until the invite expires, the host can still revoke the session.
    let mut revoking = (host_book.clone(), guest_book.clone());
    let (message, _) = revoking
        .0
        .revoke(&invite_id, None, invite_expires - 1)
        .unwrap();
    let real_host = guest_book.received[0].host;
    revoking
        .1
        .apply_incoming(real_host, &message, invite_expires - 1)
        .unwrap();
    assert_eq!(revoking.1.received[0].state, ReceivedInviteState::Revoked);
    // Once it expires, neither side considers the session live.
    let later = t0 + 25 * 3600;
    host_book.expire(later);
    guest_book.expire(later);
    assert_eq!(host_book.hosted[0].state, HostedInviteState::Expired);
    assert_eq!(guest_book.received[0].state, ReceivedInviteState::Expired);
    assert!(guest_book.mark_joined(&invite_id, later).is_err());
}

// F4: a guest also caps a session from a host that does not cap it.
#[test]
fn guest_caps_an_uncapped_session_at_the_invite_expiry() {
    let host = Keys::generate().public_key();
    let mut guest_book = InviteBook::default();
    let t0 = 1_000_000;
    let invite_id = "1".repeat(32);
    let invite = SignalMessage::Invite {
        v: 1,
        id: "2".repeat(32),
        sent_at: t0,
        expires_at: t0 + MAX_INVITE_TTL_SECS,
        invite_id: invite_id.clone(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: None,
    };
    guest_book.apply_incoming(host, &invite, t0 + 1).unwrap();
    let late = t0 + 20 * 3600;
    guest_book.accept(&invite_id, late).unwrap();
    let session = SignalMessage::Session {
        v: 1,
        id: "3".repeat(32),
        sent_at: late + 1,
        expires_at: late + 1 + 12 * 3600,
        invite_id: invite_id.clone(),
        descriptor: descriptor(),
    };
    guest_book.apply_incoming(host, &session, late + 2).unwrap();
    assert!(matches!(
        guest_book.received[0].state,
        ReceivedInviteState::Joinable { session_expires_at, .. }
            if session_expires_at == t0 + MAX_INVITE_TTL_SECS
    ));
    let after = t0 + MAX_INVITE_TTL_SECS;
    assert!(guest_book.mark_joined(&invite_id, after).is_err());
}
