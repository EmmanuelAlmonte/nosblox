//! Diagnostics of nosblox-social (docs/design/diagnostics.md 4.2 to 4.6) over a
//! representative fixture flow on loopback relays: identity, friends, presence,
//! an invite from send to joined and revoked, a stranger's and an expired
//! message, and a relay that answers `rate-limited:`. Asserts that the expected
//! records exist with `corr` set, and that no secret (private keys, nsec, the
//! invite note, the join code, the revoke reason) reaches any diagnostics file.
//!
//! `nosblox_diag::init` is process-wide: this binary holds the only test that
//! initialises it, and everything runs inside that one test.

use nosblox_social::signal::{
    Join, PresenceState, ReceivedInviteState, SessionDescriptor, SignalMessage, seal,
};
use nosblox_social::{
    IdentityStore, LoadedIdentity, RelayEntry, SecretProtector, SignalConfig, SignalService,
    SocialConfig, SocialService, set_backoff_base_for_tests, util::unix_now,
};
use nostr::event::Event;
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::message::MachineReadablePrefix;
use nostr::nips::nip19::ToBech32;
use nostr_sdk::local_relay::{LocalRelay, QueryPolicy, QueryPolicyResult};
use serde_json::Value;
use std::collections::HashSet;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(3);
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const NOTE: &str = "SECRET-NOTE-7f3a9c";
const JOIN_CODE: &str = "SECRETC0DE7XYZ5Q8HJK";
const REV: &str = "abcdabcdabcdabcdabcdabcdabcdabcdabcdabcd";
const REASON: &str = "SECRET-REASON-b2d4";

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-diag-{name}-{}-{}",
            std::process::id(),
            unix_now()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Answers every REQ with `rate-limited:`, as a busy Netstr does.
#[derive(Debug)]
struct Busy;
impl QueryPolicy for Busy {
    fn admit_query<'a>(
        &'a self,
        _query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async {
            QueryPolicyResult::Reject {
                prefix: MachineReadablePrefix::RateLimited,
                message: "slow down there chief".into(),
            }
        })
    }
}

/// Stores the secret as is: the test only needs an identity file it can load.
struct Plain;
impl SecretProtector for Plain {
    fn protect(&self, plain: &[u8]) -> nosblox_social::Result<Vec<u8>> {
        Ok(plain.to_vec())
    }
    fn unprotect(&self, blob: &[u8]) -> nosblox_social::Result<zeroize::Zeroizing<Vec<u8>>> {
        Ok(zeroize::Zeroizing::new(blob.to_vec()))
    }
}

async fn relay(busy: bool) -> (LocalRelay, String) {
    let relay = if busy {
        LocalRelay::builder().query_policy(Busy).build()
    } else {
        LocalRelay::new()
    };
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

fn entry(url: &str) -> RelayEntry {
    RelayEntry::public(url, true, true)
}

async fn signal(
    dir: &Path,
    keys: &Keys,
    relays: &[&str],
    allow: HashSet<PublicKey>,
) -> SignalService {
    SignalService::start(
        SignalConfig {
            data_dir: dir.to_path_buf(),
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::Local(keys.clone()),
        relays.iter().map(|url| entry(url)).collect(),
        allow,
    )
    .await
    .unwrap()
}

async fn social(dir: &Path, keys: &Keys, url: &str) -> SocialService {
    SocialService::start(
        SocialConfig {
            data_dir: dir.to_path_buf(),
            default_relays: vec![entry(url)],
            discovery_relays: vec![],
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            signer_timeout: TIMEOUT,
        },
        LoadedIdentity::Local(keys.clone()),
    )
    .await
    .unwrap()
}

fn records(dir: &Path) -> Vec<Value> {
    let mut out = vec![];
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "jsonl") {
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                out.push(serde_json::from_str(line).expect("one JSON object per line"));
            }
        }
    }
    out
}

fn all_bytes(dir: &Path) -> Vec<u8> {
    let mut out = vec![];
    for file in std::fs::read_dir(dir).unwrap() {
        out.extend(std::fs::read(file.unwrap().path()).unwrap());
    }
    out
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

fn find<'a>(records: &'a [Value], ev: &str, pred: impl Fn(&Value) -> bool) -> Option<&'a Value> {
    records.iter().find(|r| r["ev"] == ev && pred(r))
}

#[track_caller]
fn expect<'a>(records: &'a [Value], ev: &str, pred: impl Fn(&Value) -> bool) -> &'a Value {
    find(records, ev, pred).unwrap_or_else(|| {
        let seen: Vec<&str> = records.iter().filter_map(|r| r["ev"].as_str()).collect();
        panic!("no matching `{ev}` record; events seen: {seen:?}")
    })
}

async fn wait_for(dir: &Path, ev: &str, pred: impl Fn(&Value) -> bool) {
    let start = Instant::now();
    while find(&records(dir), ev, &pred).is_none() {
        assert!(
            start.elapsed() < TIMEOUT * 3,
            "timed out waiting for `{ev}`"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fixture_flow_is_traceable_by_invite_id_and_leaks_no_secret() {
    let root = TempDir::new("social");
    // The level comes from the folder's config.json, not from the environment.
    let diag = root.0.join("diagnostics");
    std::fs::create_dir_all(&diag).unwrap();
    std::fs::write(
        diag.join("config.json"),
        r#"{"level": "trace", "host": "test-host"}"#,
    )
    .unwrap();
    let used = nosblox_diag::init("social", &root.0).expect("diagnostics are on");
    assert!(
        used.starts_with(&root.0),
        "NOSBLOX_DIAG_DIR must not be set for this test"
    );
    assert!(
        nosblox_diag::enabled(nosblox_diag::Level::Trace),
        "NOSBLOX_DIAG must not be set for this test"
    );
    set_backoff_base_for_tests(Duration::from_millis(200));

    let host = Keys::generate();
    let guest = Keys::generate();
    let stranger = Keys::generate();
    let invite_id;
    let second_id;
    let short_id;
    {
        let (good, url) = relay(false).await;
        let (busy, busy_url) = relay(true).await;

        // Identity load: the secret goes in, only the key's start comes out.
        let identity_dir = TempDir::new("identity");
        let store = IdentityStore::new(identity_dir.0.clone(), Arc::new(Plain));
        store
            .import_secret(&guest.secret_key().to_bech32().unwrap())
            .unwrap();
        assert!(store.load().unwrap().is_some());

        // Friends: both follow each other, so the sync finds a mutual follow.
        let host_social_dir = TempDir::new("host-social");
        let guest_social_dir = TempDir::new("guest-social");
        let host_social = social(&host_social_dir.0, &host, &url).await;
        let guest_social = social(&guest_social_dir.0, &guest, &url).await;
        host_social
            .follow(&guest.public_key().to_hex(), None)
            .await
            .unwrap();
        guest_social
            .follow(&host.public_key().to_hex(), None)
            .await
            .unwrap();
        guest_social.sync().await.unwrap();

        // Signaling: the guest also reads a relay that refuses every REQ.
        let host_dir = TempDir::new("host-signal");
        let guest_dir = TempDir::new("guest-signal");
        let host_signal = signal(&host_dir.0, &host, &[&url], [guest.public_key()].into()).await;
        let guest_signal = signal(
            &guest_dir.0,
            &guest,
            &[&url, &busy_url],
            [host.public_key()].into(),
        )
        .await;
        guest_signal.start_presence().await.unwrap();
        host_signal
            .send_presence(&[guest.public_key()], PresenceState::Online, None, None)
            .await
            .unwrap();

        let (hosted, _) = host_signal
            .invite(
                &guest.public_key(),
                "skycraft".into(),
                "0.1.2".into(),
                Some(HASH.into()),
                Some(NOTE.into()),
                86_400,
            )
            .await
            .unwrap();
        invite_id = hosted.invite_id.clone();
        // A second invite for the same package: shown as superseding the first
        // (or superseded by it), then declined.
        let (second, _) = host_signal
            .invite(
                &guest.public_key(),
                "skycraft".into(),
                "0.1.2".into(),
                Some(HASH.into()),
                None,
                86_400,
            )
            .await
            .unwrap();
        second_id = second.invite_id;

        // A stranger's invite and an expired one from the host, put straight on
        // the relay: both are refused, and the logs say why and from whom.
        let now = unix_now();
        let stranger_invite = SignalMessage::Invite {
            v: 1,
            id: "a".repeat(32),
            sent_at: now,
            expires_at: now + 3600,
            invite_id: "b".repeat(32),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let expired_invite = SignalMessage::Invite {
            v: 1,
            id: "c".repeat(32),
            sent_at: now - 7200,
            expires_at: now - 3600,
            invite_id: "d".repeat(32),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let wraps: Vec<Event> = vec![
            seal(&stranger, &guest.public_key(), &stranger_invite).unwrap(),
            seal(&host, &guest.public_key(), &expired_invite).unwrap(),
        ];
        for wrap in wraps {
            assert!(good.add_event(wrap).await.unwrap().is_success());
        }

        let report = guest_signal
            .sync_inbox_with("manual", Some("op-test-guest-1"))
            .await
            .unwrap();
        assert_eq!(report.flow_applied, 2);
        guest_signal.respond(&invite_id, true).await.unwrap();
        guest_signal.respond(&second_id, false).await.unwrap();
        host_signal
            .sync_inbox_with("check", Some("op-test-host-1"))
            .await
            .unwrap();
        host_signal
            .send_session(
                &invite_id,
                SessionDescriptor {
                    session_id: "1".repeat(32),
                    package_id: "skycraft".into(),
                    package_version: "0.1.2".into(),
                    package_sha256: Some(HASH.into()),
                    game_version: None,
                    join: Join::PortLobby {
                        host: "192.168.1.10".into(),
                        port: 28960,
                        code: JOIN_CODE.into(),
                        protocol: 1,
                        rev: REV.into(),
                        prepared: "e".repeat(64),
                    },
                },
            )
            .await
            .unwrap();
        guest_signal
            .sync_inbox_with("details-watch", Some("op-test-guest-2"))
            .await
            .unwrap();
        assert!(matches!(
            guest_signal
                .invites()
                .received
                .iter()
                .find(|entry| entry.invite_id == invite_id)
                .unwrap()
                .state,
            ReceivedInviteState::Joinable { .. }
        ));
        guest_signal.mark_joined(&invite_id).await.unwrap();
        host_signal
            .revoke(&invite_id, Some(REASON.into()))
            .await
            .unwrap();
        // The guest already joined: the revoke is refused by the flow.
        guest_signal.sync_inbox().await.unwrap();
        // A background check: the busy relay is now in back-off.
        let _ = guest_signal.check_inbox().await;
        // An invite with a one-second lifetime expires on the host's next sync.
        let (short, _) = host_signal
            .invite(
                &guest.public_key(),
                "skycraft".into(),
                "0.1.2".into(),
                None,
                None,
                1,
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(2100)).await;
        host_signal.sync_inbox().await.unwrap();
        short_id = short.invite_id;

        wait_for(&diag, "presence.received", |_| true).await;
        wait_for(&diag, "signal.live", |r| r["step"] == "open").await;
        guest_signal.presence(unix_now() + 3600);

        host_signal.shutdown().await;
        guest_signal.shutdown().await;
        host_social.shutdown().await;
        guest_social.shutdown().await;
        good.shutdown();
        busy.shutdown();
    }

    let records = records(&diag);
    let key = |keys: &Keys| keys.public_key().to_hex()[..16].to_owned();
    let corr = |r: &Value| r["corr"] == invite_id.as_str();

    // Envelope.
    assert!(
        records
            .iter()
            .all(|r| r["host"] == "test-host" && r["comp"] == "social")
    );
    // Relay layer: every client's logger and the transport.
    for client in ["signal", "social"] {
        expect(&records, "relay.status", |r| r["client"] == client);
    }
    // The courier only carries wraps to the player's own relays (none here),
    // but its logger runs and ends with its client.
    for client in ["signal", "courier", "social"] {
        expect(&records, "relay.client", |r| {
            r["client"] == client && r["step"] == "shutdown"
        });
    }
    expect(&records, "relay.req", |r| {
        r["filter"][0]["kinds"].is_array()
    });
    expect(&records, "relay.eose", |r| r["ms"].is_u64());
    expect(&records, "relay.ok", |r| {
        r["accepted"] == true && r["kind"] == 1059
    });
    expect(&records, "relay.event", |r| r["kind"] == 1059);
    expect(&records, "relay.closed", |r| {
        r["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("rate-limited:"))
    });
    expect(&records, "relay.backoff", |r| {
        r["code"] == "RELAY_RATE_LIMITED"
    });
    expect(&records, "relay.fetch", |r| r["purpose"] == "inbox");
    expect(&records, "relay.publish", |r| r["kind"] == 1059);
    expect(&records, "relay.publish", |r| r["purpose"] == "follows");
    // Identity, friends, presence.
    expect(&records, "identity.loaded", |r| {
        r["key"] == key(&guest).as_str() && r["kind"] == "local"
    });
    expect(&records, "friends.follow", |r| {
        r["key"] == key(&host).as_str()
    });
    let sync = expect(&records, "friends.sync", |r| r["contacts"] == 1);
    assert_eq!(sync["mutual"][0], key(&host).as_str());
    expect(&records, "friends.allowlist", |r| {
        r["added"][0] == key(&host).as_str()
    });
    expect(&records, "presence.send", |r| r["state"] == "online");
    expect(&records, "presence.received", |r| {
        r["key"] == key(&host).as_str() && r["state"] == "online"
    });
    expect(&records, "presence.expired", |r| {
        r["key"] == key(&host).as_str()
    });
    // Inbox sync, tagged with the caller's purpose and op.
    expect(&records, "signal.sync.start", |r| {
        r["op"] == "op-test-guest-1" && r["purpose"] == "manual"
    });
    expect(&records, "signal.sync.done", |r| {
        r["op"] == "op-test-guest-1" && r["accepted"] == 2
    });
    expect(&records, "signal.sync.event", |r| {
        corr(r) && r["outcome"] == "accepted" && r["flow"] == "applied" && r["type"] == "invite"
    });
    expect(&records, "signal.sync.event", |r| {
        r["outcome"] == "SIGNAL_SENDER_NOT_ALLOWED" && r["from"] == key(&stranger).as_str()
    });
    expect(&records, "signal.sync.event", |r| {
        r["outcome"] == "SIGNAL_EXPIRED" && r["corr"] == "d".repeat(32).as_str()
    });
    expect(&records, "signal.sync.event", |r| {
        corr(r) && r["type"] == "revoke" && r["flow"] == "FLOW_NOT_ALLOWED"
    });
    expect(&records, "signal.live", |r| r["step"] == "open");
    // The invite, end to end, by its ID.
    expect(&records, "signal.send", |r| {
        corr(r) && r["type"] == "invite"
    });
    expect(&records, "invite.send", |r| {
        corr(r) && r["to"] == key(&guest).as_str() && r["has_note"] == true
    });
    expect(&records, "invite.received", |r| {
        corr(r) && r["from"] == key(&host).as_str() && r["state"] == "pending"
    });
    // Whichever of the two applied second names the other as superseded.
    let later = expect(&records, "invite.received", |r| r["pending_from_same"] == 1);
    let (first, other) = if later["corr"] == invite_id.as_str() {
        (&second_id, &invite_id)
    } else {
        (&invite_id, &second_id)
    };
    assert_eq!(later["corr"], other.as_str());
    assert_eq!(later["superseded"][0], first.as_str());
    expect(&records, "invite.decline", |r| {
        r["corr"] == second_id.as_str() && r["direction"] == "out"
    });
    expect(&records, "invite.decline", |r| {
        r["corr"] == second_id.as_str() && r["direction"] == "in"
    });
    expect(&records, "invite.expired", |r| {
        r["corr"] == short_id.as_str() && r["direction"] == "out" && r["was"] == "invited"
    });
    expect(&records, "invite.accept", |r| {
        corr(r) && r["direction"] == "out"
    });
    expect(&records, "invite.accept", |r| {
        corr(r) && r["direction"] == "in"
    });
    expect(&records, "details.send", |r| {
        corr(r) && r["address"] == "192.168.1.10:28960" && r["rev"] == REV
    });
    expect(&records, "details.received", |r| {
        corr(r) && r["outcome"] == "ready" && r["op"] == "op-test-guest-2"
    });
    expect(&records, "invite.joined", |r| corr(r));
    expect(&records, "invite.revoke", |r| {
        corr(r) && r["direction"] == "out"
    });
    expect(&records, "invite.revoke", |r| {
        corr(r) && r["direction"] == "in" && r["outcome"] == "FLOW_NOT_ALLOWED"
    });

    // No secret anywhere; the invite ID (public to both players) is there.
    let bytes = all_bytes(&diag);
    assert!(contains(&bytes, &invite_id));
    for keys in [&host, &guest, &stranger] {
        assert!(!contains(&bytes, &keys.secret_key().to_secret_hex()));
        assert!(!contains(&bytes, &keys.secret_key().to_bech32().unwrap()));
        assert!(!contains(&bytes, &keys.public_key().to_hex()));
    }
    for secret in [NOTE, JOIN_CODE, REASON] {
        assert!(
            !contains(&bytes, secret),
            "{secret} leaked into diagnostics"
        );
    }
    assert_eq!(nosblox_diag::dropped(), 0);

    // Release the open file before the folder is removed (Windows).
    let scratch = TempDir::new("scratch");
    nosblox_diag::init("social", &scratch.0);
}
