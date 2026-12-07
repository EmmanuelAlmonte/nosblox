use super::*;
use crate::signal::{Lookup, PackageLookup};
use nosblox_social::{
    signal::InstalledPackage, ContactPresenceState, ErrorCode, LoadedIdentity, ProfileEdit,
    RelayEntry, SocialConfig,
};
use nostr_sdk::{
    local_relay::{LocalRelay, LocalRelayBuilderNip42},
    prelude::{
        Event, EventBuilder, Filter, FinalizeEvent, Keys, Kind, MachineReadablePrefix, PublicKey,
        QueryPolicy, QueryPolicyResult, Tag, Timestamp, WritePolicy, WritePolicyResult,
    },
};
use std::{
    net::SocketAddr,
    path::PathBuf,
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    sync::Mutex,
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
struct Packages;
impl PackageLookup for Packages {
    fn package<'a>(&'a self, _: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async { panic!("presence never reads invite package facts") })
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async { panic!("presence never reads invite ledger facts") })
    }
}

/// A refresh interval no test reaches: only the refreshes a test asks for run.
const QUIET: Duration = Duration::from_secs(3600);

/// A hub whose refresh task never ticks during the test (the tick is 60 s).
fn hub_with(config: SocialConfig, identity: LoadedIdentity) -> Arc<SocialHub> {
    let hub = SocialHub::from_loaded(config, identity, Arc::new(Packages));
    hub.presence.lock().unwrap().refresh = Some(QUIET);
    hub
}

type Sent = Arc<Mutex<Vec<(String, PresenceState)>>>;

/// Every status send is accepted and recorded, in order.
fn record_sends(hub: &Arc<SocialHub>) -> Sent {
    let sent = Sent::default();
    let record = sent.clone();
    hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
        record.lock().unwrap().push((key.clone(), state));
        Box::pin(async move { Ok(accepted(&key)) })
    }));
    sent
}

fn hex(keys: &[Keys]) -> Vec<String> {
    let mut keys: Vec<String> = keys.iter().map(|k| k.public_key().to_hex()).collect();
    keys.sort();
    keys
}

fn now() -> u64 {
    nosblox_social::util::unix_now()
}

/// A kind-3 follow list of `author`, signed at `created_at`.
fn follow_list(author: &Keys, follows: &[PublicKey], created_at: u64) -> Event {
    EventBuilder::new(Kind::ContactList, "")
        .tags(follows.iter().map(|key| Tag::public_key(*key)))
        .custom_created_at(Timestamp::from_secs(created_at))
        .finalize(author)
        .unwrap()
}

/// Publishes `events` to the relay at `url`, as another app would.
async fn publish(url: &str, events: Vec<Event>) {
    let client = nostr_sdk::client::Client::default();
    client.add_relay(url).await.unwrap();
    client.connect().await;
    for event in events {
        client.send_event(&event).await.unwrap();
    }
    client.shutdown().await;
}

/// Each peer follows `owner` back on the relay at `url`.
async fn follow_back(url: &str, owner: PublicKey, peers: &[Keys]) {
    publish(
        url,
        peers
            .iter()
            .map(|peer| follow_list(peer, &[owner], now()))
            .collect(),
    )
    .await;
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
        appear_offline: true,
    };
    chosen.save(&path).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        r#"{"version":2,"appearOffline":true}"#
    );
    assert_eq!(PresenceSettings::load(&path).unwrap(), chosen);
    PresenceSettings::default().save(&path).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        r#"{"version":2,"appearOffline":false}"#
    );
    assert_eq!(
        PresenceSettings::load(&path).unwrap(),
        PresenceSettings::default()
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    // A version-1 file of the old per-friend picker means online, whatever it
    // picked: status now goes to friends automatically.
    for old in [
        r#"{"version":1,"enabled":false,"shared":[]}"#.to_string(),
        r#"{"version":1,"enabled":true,"shared":[]}"#.into(),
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
    ] {
        fs::write(&path, &old).unwrap();
        assert_eq!(
            PresenceSettings::load(&path).unwrap(),
            PresenceSettings::default(),
            "{old}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
    }
    for invalid in [
        r#"{"version":2,"appearOffline":"true"}"#.to_string(),
        r#"{"version":2,"appearOffline":true,"extra":0}"#.into(),
        r#"{"version":2,"appearOffline":false,"appearOffline":true}"#.into(),
        r#"{"version":2,"enabled":true}"#.into(),
        r#"{"version":2}"#.into(),
        r#"{"version":3,"appearOffline":false}"#.into(),
        r#"{"appearOffline":false}"#.into(),
        r#"{"version":2,"enabled":true,"shared":[]}"#.into(),
        r#"{"version":1,"enabled":"true","shared":[]}"#.into(),
        r#"{"version":1,"enabled":true,"shared":[],"extra":0}"#.into(),
        r#"{"version":1,"enabled":false,"enabled":true,"shared":[]}"#.into(),
        r#"{"version":1,"enabled":true,"shared":{}}"#.into(),
        "[]".into(),
        format!(
            r#"{{"version":2,"appearOffline":false{}}}"#,
            " ".repeat(8193)
        ),
        "x".repeat(8193),
        "broken".into(),
    ] {
        fs::write(&path, &invalid).unwrap();
        assert!(
            PresenceSettings::load(&path)
                .unwrap_err()
                .starts_with("PRESENCE_SETTINGS:"),
            "{invalid}"
        );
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

fn contact(key: &PublicKey, follows_me: bool) -> nosblox_social::Contact {
    nosblox_social::Contact {
        pubkey: key.to_hex(),
        npub: nosblox_social::npub(key),
        petname: None,
        relay_hint: None,
        profile: None,
        follows_me,
    }
}

/// Friends are mutual follows only, sorted, at most 64 of them.
#[test]
fn presence_friends_are_mutual_follows_sorted_and_capped_at_64() {
    let mutual: Vec<Keys> = (0..65).map(|_| Keys::generate()).collect();
    let one_way: Vec<Keys> = (0..3).map(|_| Keys::generate()).collect();
    let mut contacts: Vec<_> = one_way
        .iter()
        .map(|key| contact(&key.public_key(), false))
        .collect();
    contacts.extend(mutual.iter().map(|key| contact(&key.public_key(), true)));
    // A follower the owner does not follow is no friend either.
    let fan = Keys::generate().public_key();
    // Not a lowercase hex key: never a recipient.
    let mut odd = contact(&Keys::generate().public_key(), true);
    odd.pubkey = odd.pubkey.to_uppercase();
    contacts.push(odd);
    let mut snapshot = SocialSnapshot {
        owner: Keys::generate().public_key().to_hex(),
        own_profile: None,
        contacts,
        followers: vec![contact(&fan, true)],
        relays: vec![],
        synced_at: None,
        relay_list_published: false,
        private_only: false,
    };
    let expected = hex(&mutual)[..64].to_vec();
    assert_eq!(friends(&snapshot), expected);
    // A contact listed twice counts once.
    snapshot
        .contacts
        .push(contact(&mutual[0].public_key(), true));
    assert_eq!(friends(&snapshot), expected);
    snapshot.contacts.retain(|contact| !contact.follows_me);
    assert!(friends(&snapshot).is_empty());
}

/// Older apps may still send Away or Playing: both read as Online, no game.
#[test]
fn presence_received_away_and_playing_read_as_online_without_a_game() {
    for (received, shown) in [
        (ContactPresenceState::Online, ContactPresenceState::Online),
        (ContactPresenceState::Playing, ContactPresenceState::Online),
        (ContactPresenceState::Away, ContactPresenceState::Online),
        (ContactPresenceState::Offline, ContactPresenceState::Offline),
        (ContactPresenceState::Unknown, ContactPresenceState::Unknown),
    ] {
        let presence = two_states(ContactPresence {
            npub: "npub1friend".into(),
            state: received,
            package_id: Some("skycraft".into()),
            package_title: Some("SkyCraft".into()),
            sent_at: 10,
            expires_at: 20,
        });
        assert_eq!(presence.state, shown);
        assert_eq!(presence.package_id, None);
        assert_eq!(presence.package_title, None);
        assert_eq!((presence.sent_at, presence.expires_at), (10, 20));
    }
}

#[tokio::test]
async fn presence_strict_failure_appears_offline_and_public_ipc_has_no_secrets() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let friend = Keys::generate();
    let hub = offline_hub(&dir, &owner, std::slice::from_ref(&friend));
    fs::write(dir.0.join(SETTINGS_FILE), b"broken").unwrap();
    let sent = record_sends(&hub);
    let view = hub.presence_get().await.unwrap();
    // Fail closed: the player appears offline, and says why.
    assert!(view.appear_offline && !view.live && view.contacts.is_empty());
    assert!(view
        .settings_error
        .unwrap()
        .starts_with("PRESENCE_SETTINGS:"));
    assert!(hub.presence.lock().unwrap().settings.appear_offline);
    // Friends' status is still received: the refresh task runs.
    assert!(hub.presence.lock().unwrap().task.is_some());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let signal = hub.signal.lock().await.clone().unwrap();
    let _ = hub.refresh_presence_with(signal).await;
    assert!(sent.lock().unwrap().is_empty(), "a status was sent");
    assert_eq!(fs::read(dir.0.join(SETTINGS_FILE)).unwrap(), b"broken");
    hub.shutdown().await;
    assert!(sent.lock().unwrap().is_empty(), "exit sent a status");
    let view = PresenceView {
        appear_offline: true,
        contacts: vec![],
        live: true,
        // S7.2a rule 4: the per-relay report is a URL, a flag and a reason.
        relays: vec![nosblox_social::PresenceRelay {
            url: "wss://relay.example".into(),
            live: false,
            error: Some("RELAY_AUTH_REQUIRED: This relay requires sign-in.".into()),
        }],
        settings_error: None,
    };
    let InvokeBody::Json(value) = InvokeBody::Json(view.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON");
    };
    assert_eq!(value.as_object().unwrap().len(), 5);
    assert_eq!(value["appearOffline"], true);
    assert_eq!(value["live"], true);
    assert!(value["settingsError"].is_null());
    assert!(value["contacts"].as_array().unwrap().is_empty());
    let relay = value["relays"][0].as_object().unwrap();
    assert_eq!(relay.len(), 3);
    assert_eq!(relay["url"], "wss://relay.example");
    assert_eq!(relay["live"], false);
    assert!(relay["error"]
        .as_str()
        .unwrap()
        .starts_with("RELAY_AUTH_REQUIRED:"));
    for name in [
        "secret", "keys", "nsec", "password", "token", "shared", "enabled",
    ] {
        assert!(value.get(name).is_none());
        assert!(relay.get(name).is_none());
    }
}

/// A file of the old picker loads as online, an Appear offline choice is kept,
/// and a file that cannot be read safely makes the player appear offline with
/// an error until they choose again. Loading never rewrites the file.
#[tokio::test]
async fn presence_settings_files_at_the_hub_v1_online_v2_kept_invalid_appear_offline() {
    let oversized = format!(
        r#"{{"version":2,"appearOffline":false{}}}"#,
        " ".repeat(8200)
    );
    let files: [(Option<&str>, bool, bool); 8] = [
        (None, false, false),
        (
            Some(r#"{"version":1,"enabled":false,"shared":[]}"#),
            false,
            false,
        ),
        (
            Some(r#"{"version":1,"enabled":true,"shared":["npub1bad"]}"#),
            false,
            false,
        ),
        (Some(r#"{"version":2,"appearOffline":false}"#), false, false),
        (Some(r#"{"version":2,"appearOffline":true}"#), true, false),
        (
            Some(r#"{"version":2,"appearOffline":true,"appearOffline":false}"#),
            true,
            true,
        ),
        (Some(&oversized), true, true),
        (Some("broken"), true, true),
    ];
    for (file, appear_offline, error) in files {
        let dir = TestDir::new();
        let owner = Keys::generate();
        let bob = Keys::generate();
        let hub = offline_hub(&dir, &owner, std::slice::from_ref(&bob));
        let path = dir.0.join(SETTINGS_FILE);
        if let Some(file) = file {
            fs::write(&path, file).unwrap();
        }
        let sent = record_sends(&hub);
        let view = hub.presence_get().await.unwrap();
        assert_eq!(view.appear_offline, appear_offline, "{file:?}");
        assert_eq!(view.settings_error.is_some(), error, "{file:?}");
        if error {
            assert!(view
                .settings_error
                .unwrap()
                .starts_with("PRESENCE_SETTINGS:"));
        }
        let bob_hex = bob.public_key().to_hex();
        if appear_offline {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let signal = hub.signal.lock().await.clone().unwrap();
            let _ = hub.refresh_presence_with(signal).await;
            assert!(sent.lock().unwrap().is_empty(), "{file:?}");
        } else {
            // The service start sends Online to the friend.
            until("Online reached the friend", || {
                sent.lock()
                    .unwrap()
                    .contains(&(bob_hex.clone(), PresenceState::Online))
            })
            .await;
        }
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), file, "{file:?}");
        if error {
            // Choosing again clears the error and saves version 2.
            let chosen = hub.presence_set(false).await.unwrap();
            assert!(chosen.presence.settings_error.is_none());
            assert!(!chosen.presence.appear_offline);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                r#"{"version":2,"appearOffline":false}"#
            );
        }
        hub.shutdown().await;
    }

    // Appear offline is kept across a restart, and nothing is sent after it.
    let dir = TestDir::new();
    let owner = Keys::generate();
    let bob = Keys::generate();
    let hub = offline_hub(&dir, &owner, std::slice::from_ref(&bob));
    let sent = record_sends(&hub);
    hub.presence_set(true).await.unwrap();
    hub.shutdown().await;
    let path = dir.0.join(SETTINGS_FILE);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        r#"{"version":2,"appearOffline":true}"#
    );
    assert_eq!(
        *sent.lock().unwrap(),
        vec![(bob.public_key().to_hex(), PresenceState::Offline)]
    );
    let restarted = hub_with(
        offline_config(&dir, Duration::from_millis(300)),
        LoadedIdentity::Local(owner),
    );
    let sent = record_sends(&restarted);
    let view = restarted.presence_get().await.unwrap();
    assert!(view.appear_offline && view.settings_error.is_none());
    tokio::time::sleep(Duration::from_millis(300)).await;
    restarted.shutdown().await;
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn presence_remote_and_read_only_get_empty_and_send_nothing() {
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
        let mut config = dir.config("ws://127.0.0.1:9");
        config.timeout = Duration::from_millis(300);
        let hub = hub_with(config, identity);
        let sent = record_sends(&hub);
        let view = hub.presence_get().await.unwrap();
        assert!(!view.appear_offline && !view.live && view.contacts.is_empty());
        assert!(hub.presence.lock().unwrap().task.is_none());
        for appear_offline in [true, false] {
            // The choice is saved, but without a key on this PC there is no
            // status to send or receive.
            let result = hub.presence_set(appear_offline).await.unwrap();
            assert_eq!(result.presence.appear_offline, appear_offline);
            assert!(!result.presence.live && result.presence.contacts.is_empty());
            assert!(result.offline_undelivered.is_empty());
            assert!(result.status_error.is_none());
            assert_eq!(
                PresenceSettings::load(&dir.0.join(SETTINGS_FILE)).unwrap(),
                PresenceSettings { appear_offline }
            );
            assert!(hub.presence.lock().unwrap().task.is_none());
        }
        hub.shutdown().await;
        assert!(sent.lock().unwrap().is_empty());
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

fn accepted(key: &str) -> nosblox_social::PresenceReport {
    nosblox_social::PresenceReport {
        recipients: vec![nosblox_social::SendReport {
            message_id: new_id(),
            recipient_npub: nosblox_social::npub(&nosblox_social::parse_public_key(key).unwrap()),
            accepted_by: vec!["wss://accepted.test".into()],
            rejected_by: vec![],
            inbox_source: "fallback".into(),
        }],
    }
}

/// Stores the owner's follow list (`contacts`) and the people who follow the
/// owner back (`followers`), as the last sync left them.
fn store_social(dir: &TestDir, owner: &Keys, contacts: &[PublicKey], followers: &[PublicKey]) {
    let mut stored = nosblox_social::snapshot::StoredSocial::empty(&owner.public_key());
    stored.contacts_event = Some(
        EventBuilder::new(Kind::ContactList, "")
            .tags(contacts.iter().map(|key| Tag::public_key(*key)))
            .finalize(owner)
            .unwrap(),
    );
    stored.followers = followers.iter().map(|key| (key.to_hex(), 1)).collect();
    nosblox_social::snapshot::SnapshotStore::new(&dir.0)
        .save(&stored)
        .unwrap();
}

fn offline_config(dir: &TestDir, timeout: Duration) -> SocialConfig {
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = timeout;
    config
}

/// A hub on `config` whose friends (mutual follows) are `friends`.
fn seeded_hub(
    dir: &TestDir,
    config: SocialConfig,
    owner: &Keys,
    friends: &[PublicKey],
) -> Arc<SocialHub> {
    store_social(dir, owner, friends, friends);
    hub_with(config, LoadedIdentity::Local(owner.clone()))
}

/// A hub whose friends are `contacts`, all mutual, on an unreachable relay.
fn offline_hub(dir: &TestDir, owner: &Keys, contacts: &[Keys]) -> Arc<SocialHub> {
    offline_hub_with(dir, owner, contacts, Duration::from_millis(300))
}

fn offline_hub_with(
    dir: &TestDir,
    owner: &Keys,
    contacts: &[Keys],
    timeout: Duration,
) -> Arc<SocialHub> {
    let friends: Vec<PublicKey> = contacts.iter().map(Keys::public_key).collect();
    seeded_hub(dir, offline_config(dir, timeout), owner, &friends)
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("not reached in time: {what}"));
}

/// A hub sending its status to `count` friends through a recorded test send
/// that takes `pace` per friend once `slow` is set.
async fn paced_hub(
    dir: &TestDir,
    count: usize,
    pace: Duration,
) -> (
    Arc<SocialHub>,
    Vec<String>,
    Arc<AtomicBool>,
    Arc<Mutex<Vec<(String, PresenceState)>>>,
) {
    let owner = Keys::generate();
    let peers: Vec<Keys> = (0..count).map(|_| Keys::generate()).collect();
    let hub = offline_hub_with(dir, &owner, &peers, Duration::from_secs(2));
    hub.presence.lock().unwrap().start = Some(Arc::new(|| Box::pin(async { Ok(()) })));
    let keys = hex(&peers);
    let slow = Arc::new(AtomicBool::new(false));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (is_slow, record) = (slow.clone(), sent.clone());
    hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
        let (is_slow, record) = (is_slow.clone(), record.clone());
        Box::pin(async move {
            if is_slow.load(Ordering::SeqCst) {
                tokio::time::sleep(pace).await;
            }
            record.lock().unwrap().push((key.clone(), state));
            Ok(accepted(&key))
        })
    }));
    // The first command on a cold hub: Online goes to every friend in line,
    // and the refresh task runs. No relay takes the subscription here.
    hub.presence_set(false).await.unwrap();
    assert_eq!(sent.lock().unwrap().len(), count);
    sent.lock().unwrap().clear();
    slow.store(true, Ordering::SeqCst);
    (hub, keys, slow, sent)
}

/// S8.1 hub lock. While a status refresh works through the friends, the
/// commands that need the hub lock (the invite list, the BO2Rust invite
/// watcher) must not wait for the whole batch. Before the fix the refresh kept
/// the lock until the last friend was done.
#[tokio::test]
async fn presence_refresh_does_not_make_other_commands_wait_for_the_batch() {
    let dir = TestDir::new();
    let (hub, keys, _slow, sent) = paced_hub(&dir, 6, Duration::from_millis(300)).await;
    // The refresh the port commands start; the 1-minute task runs the same steps.
    let refresh = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move { hub.refresh_presence_now().await })
    };
    until("the batch is under way", || {
        !sent.lock().unwrap().is_empty()
    })
    .await;
    hub.invites_get().await.unwrap();
    assert!(hub.sync_port_invites().await.is_empty());
    let done = sent.lock().unwrap().len();
    assert!(
        done < keys.len(),
        "two commands waited for the whole status batch ({done} of {} sent)",
        keys.len()
    );
    refresh.await.unwrap().unwrap();
    // The batch still reaches every friend, in order, off the hub lock.
    until("every friend got the status", || {
        sent.lock().unwrap().len() == keys.len()
    })
    .await;
    let order: Vec<String> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(order, keys);
    hub.shutdown().await;
}

/// S8.1 hub lock helpers. `supersede_presence` stops a refresh that is still
/// sending: when it returns no send is in flight, and that batch sends nothing
/// more. A batch read before the change and delivered after it sends nothing
/// at all. `resume_cut_presence_locked` then sends one new refresh to every
/// friend, once.
#[tokio::test]
async fn a_superseded_status_batch_stops_and_a_cut_batch_resumes_once() {
    let dir = TestDir::new();
    let pace = Duration::from_millis(200);
    let (hub, keys, slow, sent) = paced_hub(&dir, 5, pace).await;
    let refresh = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move { hub.refresh_presence_now().await })
    };
    // One friend is done; the send to the next one is in flight.
    until("the batch is under way", || {
        !sent.lock().unwrap().is_empty()
    })
    .await;
    hub.supersede_presence().await;
    let done = sent.lock().unwrap().len();
    assert!(
        done < keys.len(),
        "the superseded batch went on to every friend"
    );
    assert!(hub.presence_cut.load(Ordering::SeqCst));
    tokio::time::sleep(pace * 3).await;
    assert_eq!(
        sent.lock().unwrap().len(),
        done,
        "a status was sent after supersede_presence returned"
    );
    refresh.await.unwrap().unwrap();

    // A batch read before a change and delivered after it.
    slow.store(false, Ordering::SeqCst);
    hub.presence_cut.store(false, Ordering::SeqCst);
    let batch = {
        let _hub_lock = hub.identity_mutation.lock().await;
        let signal = hub.signal_locked().await.unwrap();
        hub.prepare_presence(signal).await.unwrap().unwrap()
    };
    hub.supersede_presence().await;
    let error = hub.deliver_presence(batch).await.unwrap_err();
    assert!(error.starts_with("PRESENCE_DELIVERY:"), "{error}");
    assert_eq!(sent.lock().unwrap().len(), done);
    assert!(hub.presence_cut.load(Ordering::SeqCst));

    // The cut refresh is sent again, to every friend, in order.
    sent.lock().unwrap().clear();
    {
        let _hub_lock = hub.identity_mutation.lock().await;
        hub.resume_cut_presence_locked().await;
    }
    assert!(!hub.presence_cut.load(Ordering::SeqCst));
    until("the resumed refresh reached every friend", || {
        sent.lock().unwrap().len() >= keys.len()
    })
    .await;
    // Once: nothing is cut now, so asking again starts nothing.
    {
        let _hub_lock = hub.identity_mutation.lock().await;
        hub.resume_cut_presence_locked().await;
    }
    tokio::time::sleep(pace).await;
    let order: Vec<String> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(order, keys);
    hub.shutdown().await;
}

/// What a relay sees of the owner's social calls, written into the same list
/// as the hub's own steps. With `hold`, a published event is kept waiting, so
/// a status refresh that was not stopped would go on sending meanwhile.
#[derive(Debug, Clone)]
struct SocialGate {
    owner: PublicKey,
    steps: Arc<Mutex<Vec<String>>>,
    record: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
}
const SOCIAL_KINDS: [Kind; 3] = [Kind::Metadata, Kind::ContactList, Kind::RelayList];
impl WritePolicy for SocialGate {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.record.load(Ordering::SeqCst)
                && event.pubkey == self.owner
                && SOCIAL_KINDS.contains(&event.kind)
            {
                self.steps.lock().unwrap().push("publish".into());
                if self.hold.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(700)).await;
                }
            }
            WritePolicyResult::Accept
        })
    }
}
impl QueryPolicy for SocialGate {
    fn admit_query<'a>(
        &'a self,
        query: &'a mut Filter,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            // The owner's own events only: not a friend's relay-list lookup,
            // nor the follow lists that name the owner (no author).
            let owner = query
                .authors
                .as_ref()
                .is_some_and(|authors| authors.len() == 1 && authors.contains(&self.owner));
            let social = query
                .kinds
                .as_ref()
                .is_some_and(|kinds| kinds.iter().any(|kind| SOCIAL_KINDS.contains(kind)));
            if self.record.load(Ordering::SeqCst) && owner && social {
                self.steps.lock().unwrap().push("fetch".into());
            }
            QueryPolicyResult::Accept
        })
    }
}

/// S7.2a rule 1 and S8.1 follow-up A. Every social command that can change
/// the player's relays, their mode or the contacts takes its steps in this
/// order: the status refresh still sending is stopped, the social call runs,
/// signaling is given the relays, and only then anything else happens. From
/// the stop until signaling has the relays, no status is sent. The steps are
/// the hub's own (`SocialHub::step`), the relay's view of the social call and
/// the start of each status send, in one list.
#[tokio::test]
async fn a_social_change_stops_the_status_refresh_first_and_updates_signaling_next() {
    let owner = Keys::generate();
    let steps = Arc::new(Mutex::new(Vec::<String>::new()));
    let gate = SocialGate {
        owner: owner.public_key(),
        steps: steps.clone(),
        record: Arc::default(),
        hold: Arc::default(),
    };
    let relay = relay_on_free_port(|builder| {
        builder
            .write_policy(gate.clone())
            .query_policy(gate.clone())
    })
    .await;
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner.clone()));
    let pace = Duration::from_millis(400);
    let slow = Arc::new(AtomicBool::new(false));
    let (is_slow, record) = (slow.clone(), steps.clone());
    let send: TestPresenceSend = Arc::new(move |key, _| {
        // The start of a send, not its end.
        record.lock().unwrap().push(format!("send {key}"));
        let is_slow = is_slow.clone();
        Box::pin(async move {
            if is_slow.load(Ordering::SeqCst) {
                tokio::time::sleep(pace).await;
            }
            Ok(accepted(&key))
        })
    });
    hub.presence.lock().unwrap().send = Some(send.clone());
    // Online with no friends yet: the cold path, nothing left in flight.
    hub.presence_set(false).await.unwrap();
    let peers: Vec<Keys> = (0..4).map(|_| Keys::generate()).collect();
    let keys = hex(&peers);
    for key in &keys {
        hub.social_follow(key.clone(), None).await.unwrap();
    }
    // They follow back, so the sync makes all four friends. Every later "sync"
    // command reads the same follow lists again.
    follow_back(&url, owner.public_key(), &peers).await;
    hub.social_sync().await.unwrap();
    assert_eq!(friends(&hub.presence_snapshot().await.unwrap()), keys);
    let online = hub.presence_set(false).await.unwrap();
    assert_eq!(online.status_error, None);
    hub.presence.lock().unwrap().steps = Some(steps.clone());
    let sends = |keys: &[String]| {
        keys.iter()
            .map(|key| format!("send {key}"))
            .collect::<Vec<_>>()
    };
    let taken = || std::mem::take(&mut *steps.lock().unwrap());
    let mut resumed = vec!["refresh".to_owned()];
    resumed.extend(sends(&keys));
    // One relay save that stops a refresh, step by step: the refresh and the
    // sends it had started; the stop; the save itself, which reads the owner's
    // relay list ("fetch") and publishes, with nothing else in between;
    // signaling; and only then the whole refresh again. Returns how many
    // sends the stopped refresh had started.
    let stopped_and_resumed = |steps: Vec<String>| {
        let stopped = steps
            .iter()
            .position(|step| step == "supersede")
            .unwrap_or_else(|| panic!("the refresh was never stopped: {steps:?}"));
        let started = stopped.saturating_sub(1).min(keys.len());
        let mut expected = vec!["refresh".to_owned()];
        expected.extend(sends(&keys[..started]));
        expected.extend(["supersede", "fetch", "publish", "signal"].map(String::from));
        expected.extend(resumed.iter().cloned());
        assert_eq!(steps, expected);
        assert!(started < keys.len(), "the refresh had finished: {steps:?}");
        started
    };
    // Waits for the refresh to be sent again, for a few seconds at most: a
    // run that never gets there is judged by the steps it did take.
    let sent_again = || async {
        let resumed = async {
            while !steps.lock().unwrap().ends_with(&resumed) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(8), resumed).await;
        tokio::time::sleep(pace).await;
    };

    // A relay save while a refresh is on its first friend.
    taken();
    slow.store(true, Ordering::SeqCst);
    gate.record.store(true, Ordering::SeqCst);
    gate.hold.store(true, Ordering::SeqCst);
    hub.refresh_presence_now().await.unwrap();
    until("the refresh is on its first friend", || {
        steps.lock().unwrap().len() >= 2
    })
    .await;
    hub.social_relays_set(vec![RelayEntry::public(&url, true, true)])
        .await
        .unwrap();
    slow.store(false, Ordering::SeqCst);
    gate.hold.store(false, Ordering::SeqCst);
    sent_again().await;
    assert!(stopped_and_resumed(taken()) >= 1);

    // Each of the five commands: stop first, signaling right after the call.
    let other = Keys::generate().public_key().to_hex();
    for command in ["sync", "follow", "profile", "unfollow", "relays"] {
        match command {
            "sync" => drop(hub.social_sync().await.unwrap()),
            "follow" => drop(hub.social_follow(other.clone(), None).await.unwrap()),
            "profile" => drop(
                hub.social_profile_update(ProfileEdit {
                    name: Some("Emma".into()),
                    ..ProfileEdit::default()
                })
                .await
                .unwrap(),
            ),
            "unfollow" => drop(hub.social_unfollow(other.clone()).await.unwrap()),
            _ => drop(
                hub.social_relays_set(vec![RelayEntry::public(&url, true, true)])
                    .await
                    .unwrap(),
            ),
        }
        let steps = taken();
        assert!(steps.len() >= 3, "{command}: {steps:?}");
        assert_eq!(steps[0], "supersede", "{command}: {steps:?}");
        assert_eq!(steps[steps.len() - 1], "signal", "{command}: {steps:?}");
        assert!(
            steps[1..steps.len() - 1]
                .iter()
                .all(|step| step == "fetch" || step == "publish"),
            "{command}: {steps:?}"
        );
    }
    hub.shutdown().await;

    // A cold hub: the command itself starts the service, and the service
    // start sends a refresh to the friends. That refresh is stopped too: the
    // stop comes after the service start, right before the call.
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner));
    {
        let mut runtime = hub.presence.lock().unwrap();
        runtime.send = Some(send);
        runtime.steps = Some(steps.clone());
    }
    taken();
    slow.store(true, Ordering::SeqCst);
    gate.hold.store(true, Ordering::SeqCst);
    hub.social_relays_set(vec![RelayEntry::public(&url, true, true)])
        .await
        .unwrap();
    slow.store(false, Ordering::SeqCst);
    gate.hold.store(false, Ordering::SeqCst);
    sent_again().await;
    // The refresh of the service start may not have reached a friend yet.
    stopped_and_resumed(taken());
    hub.shutdown().await;
}

/// S7.2a rule 1, the wiring. The hub names the player's own relays to
/// signaling in three places: after a social change, when signaling is
/// started again on demand, and when the service starts. The relay here needs
/// sign-in to read, so signaling reads its inbox there only if it was told
/// that the relay is the player's own.
#[tokio::test]
async fn the_hub_names_the_own_relays_to_signaling_in_all_three_places() {
    let relay =
        relay_on_free_port(|builder| builder.nip42(LocalRelayBuilderNip42::read_and_write())).await;
    let url = relay.url().await.to_string();
    let owner = Keys::generate();
    let dir = TestDir::new();
    async fn inbox(hub: &Arc<SocialHub>) -> nosblox_social::Result<Vec<String>> {
        let signal = hub.signal.lock().await.clone().expect("signaling runs");
        signal.sync_inbox().await.map(|report| report.answered)
    }
    let own = |answered: nosblox_social::Result<Vec<String>>, place: &str| {
        let answered = answered.unwrap_or_else(|error| panic!("{place}: {error}"));
        assert_eq!(answered.len(), 1, "{place}");
        assert_eq!(answered[0].trim_end_matches('/'), url.trim_end_matches('/'));
    };

    // The control: as a default relay only, it is not signed in to.
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner.clone()));
    hub.social_get().await.unwrap();
    let refused = inbox(&hub).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::RelayAuthRequired, "{refused}");

    // After a social change: the player saves the relay as their own.
    hub.social_relays_set(vec![RelayEntry::public(&url, true, true)])
        .await
        .unwrap();
    own(inbox(&hub).await, "after the relay save");

    // Signaling stopped and started again on demand.
    let stopped = hub.signal.lock().await.take().unwrap();
    stopped.shutdown().await;
    {
        let _hub_lock = hub.identity_mutation.lock().await;
        hub.signal_locked().await.unwrap();
    }
    own(inbox(&hub).await, "after the restart on demand");
    hub.shutdown().await;

    // The service start of a new hub on the same data folder.
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner));
    hub.social_get().await.unwrap();
    own(inbox(&hub).await, "after the service start");
    hub.shutdown().await;
}

#[tokio::test]
async fn presence_batch_stall_cannot_starve_a_later_recipient() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let mut peers = [Keys::generate(), Keys::generate()];
    peers.sort_by_key(|key| key.public_key().to_hex());
    let [stalled, reachable] = peers.clone().map(|key| key.public_key().to_hex());
    let hub = offline_hub(&dir, &owner, &peers);
    record_sends(&hub);
    hub.presence_set(false).await.unwrap();
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let recorded = attempts.clone();
    let stuck = stalled.clone();
    hub.presence.lock().unwrap().send = Some(Arc::new(move |key, _| {
        recorded.lock().unwrap().push(key.clone());
        if key == stuck {
            return Box::pin(std::future::pending());
        }
        Box::pin(async move { Ok(accepted(&key)) })
    }));
    let snapshot = hub.presence_snapshot().await.unwrap();
    let failed = tokio::time::timeout(
        Duration::from_secs(5),
        hub.deliver_offline(
            hub.prepare_offline_locked(vec![stalled.clone(), reachable.clone()], snapshot)
                .await,
        ),
    )
    .await
    .expect("each send is bounded by the configured timeout");
    assert_eq!(failed, vec![stalled.clone()]);
    assert_eq!(attempts.lock().unwrap().as_slice(), &[stalled, reachable]);
    hub.presence.lock().unwrap().send = None;
    hub.shutdown().await;
}

/// The choice applies in memory before the save: a failed save of Online still
/// sends Online this session, and reports the IO error as settingsError.
#[tokio::test]
async fn presence_online_with_failed_save_still_sends_this_session() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let bob = Keys::generate();
    let hub = offline_hub(&dir, &owner, std::slice::from_ref(&bob));
    let path = dir.0.join(SETTINGS_FILE);
    PresenceSettings {
        appear_offline: true,
    }
    .save(&path)
    .unwrap();
    let attempts = record_sends(&hub);
    hub.presence.lock().unwrap().fail_save = true;
    let error = hub.presence_set(false).await.unwrap_err();
    assert!(error.starts_with("IO:"), "{error}");
    // The choice reads Online, and it is: the task runs and status was sent.
    let view = hub.presence_get().await.unwrap();
    assert!(!view.appear_offline);
    assert!(view.settings_error.unwrap().starts_with("IO:"));
    assert!(hub.presence.lock().unwrap().task.is_some());
    assert_eq!(
        attempts.lock().unwrap().as_slice(),
        &[(bob.public_key().to_hex(), PresenceState::Online)]
    );
    assert!(PresenceSettings::load(&path).unwrap().appear_offline);
    hub.shutdown().await;
}

#[derive(Debug, Default, Clone)]
struct ConnectionPeers {
    presence_writers: Arc<Mutex<BTreeSet<SocketAddr>>>,
}
impl WritePolicy for ConnectionPeers {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if event.kind == Kind::Custom(nosblox_social::signal::NOSBLOX_PRESENCE_KIND) {
                self.presence_writers.lock().unwrap().insert(*addr);
            }
            WritePolicyResult::Accept
        })
    }
}

#[tokio::test]
async fn presence_refresh_uses_one_relay_client_for_every_friend() {
    let peers = ConnectionPeers::default();
    let relay = relay_on_free_port(|builder| builder.write_policy(peers.clone())).await;
    let dir = TestDir::new();
    let friends: Vec<PublicKey> = (0..8).map(|_| Keys::generate().public_key()).collect();
    let hub = seeded_hub(
        &dir,
        dir.config(relay.url().await.as_str()),
        &Keys::generate(),
        &friends,
    );
    let result = hub.presence_set(false).await.unwrap();
    assert_eq!(result.status_error, None);
    let writers = peers.presence_writers.lock().unwrap().len();
    hub.shutdown().await;
    assert_eq!(writers, 1, "one sender connection published all 8 statuses");
}

/// S8.1 wave 2 (P2): when friends' status cannot be received (here no read relay,
/// so no presence subscription), the player's own status is still sent, and the
/// refresh still reports the failure.
#[tokio::test]
async fn presence_status_is_sent_when_no_relay_takes_the_subscription() {
    let peers = ConnectionPeers::default();
    let relay = relay_on_free_port(|builder| builder.write_policy(peers.clone())).await;
    let dir = TestDir::new();
    let mut config = dir.config(relay.url().await.as_str());
    config.default_relays = vec![RelayEntry::public(relay.url().await.as_str(), false, true)];
    // No read relay, so no sync could learn the follow-back: it is stored.
    let friend = Keys::generate().public_key();
    let hub = seeded_hub(&dir, config, &Keys::generate(), &[friend]);
    let result = hub.presence_set(false).await.unwrap();
    let writers = peers.presence_writers.lock().unwrap().len();
    hub.shutdown().await;
    assert!(
        result.status_error.is_some(),
        "the subscription failure is reported"
    );
    assert_eq!(writers, 1, "the status was sent anyway");
}

/// A save that failed leaves the choice dirty. Saving the same choice again is
/// not a new choice: it must not cut an offline batch read under it. A
/// different choice does cut it.
#[tokio::test]
async fn presence_retrying_the_same_dirty_save_does_not_cut_an_offline_batch() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let peers = [Keys::generate(), Keys::generate()];
    let keys = hex(&peers);
    let hub = offline_hub_with(&dir, &owner, &peers, Duration::from_millis(100));
    let sent = record_sends(&hub);
    hub.presence_set(false).await.unwrap();
    sent.lock().unwrap().clear();
    let path = dir.0.join(SETTINGS_FILE);
    hub.presence.lock().unwrap().fail_save = true;
    assert!(hub.presence_set(true).await.unwrap_err().starts_with("IO:"));
    assert!(hub.presence.lock().unwrap().dirty);
    assert!(hub.presence.lock().unwrap().settings.appear_offline);
    assert!(!PresenceSettings::load(&path).unwrap().appear_offline);
    let offline: Vec<_> = keys
        .iter()
        .map(|key| (key.clone(), PresenceState::Offline))
        .collect();
    assert_eq!(*sent.lock().unwrap(), offline);
    // A refresh sees the in-memory choice, not the older file: nothing is sent.
    sent.lock().unwrap().clear();
    let signal = hub.signal.lock().await.clone().unwrap();
    let _ = hub.refresh_presence_with(signal).await;
    assert!(sent.lock().unwrap().is_empty());

    // The same choice saved again while a batch is pending.
    let batch = hub
        .prepare_offline_locked(keys.clone(), hub.presence_snapshot().await.unwrap())
        .await;
    hub.presence.lock().unwrap().fail_save = false;
    hub.persist_presence(PresenceSettings {
        appear_offline: true,
    })
    .await
    .unwrap();
    assert!(!hub.presence.lock().unwrap().dirty);
    assert!(hub.presence.lock().unwrap().error.is_none());
    assert!(PresenceSettings::load(&path).unwrap().appear_offline);
    assert!(hub.deliver_offline(batch).await.is_empty());
    assert_eq!(*sent.lock().unwrap(), offline);

    // A different choice cuts a batch read before it.
    sent.lock().unwrap().clear();
    let batch = hub
        .prepare_offline_locked(keys.clone(), hub.presence_snapshot().await.unwrap())
        .await;
    hub.persist_presence(PresenceSettings::default())
        .await
        .unwrap();
    assert_eq!(hub.deliver_offline(batch).await, keys);
    assert!(sent.lock().unwrap().is_empty());
    assert!(hub.presence_get().await.unwrap().settings_error.is_none());
    hub.shutdown().await;
}

#[derive(Clone, Debug, Default)]
struct PresencePolicy {
    stalled_key: String,
    stall: Arc<AtomicBool>,
    reject: Arc<AtomicBool>,
    attempted: Arc<Mutex<Vec<String>>>,
}

/// Appear offline with a failed save: every read shows the actual choice and
/// the error, the receiving task keeps running, each friend got Offline once,
/// and nothing more is sent until the player goes online again.
#[tokio::test]
async fn presence_appear_offline_save_failure_get_keeps_actual_choice_and_task() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let (bob, charlie) = (Keys::generate(), Keys::generate());
    let hub = offline_hub_with(
        &dir,
        &owner,
        &[bob.clone(), charlie.clone()],
        Duration::from_millis(100),
    );
    let attempts = record_sends(&hub);
    hub.presence_set(false).await.unwrap();
    let path = dir.0.join(SETTINGS_FILE);
    let saved = PresenceSettings::load(&path).unwrap();
    assert!(!saved.appear_offline);
    let keys = hex(&[bob, charlie]);
    attempts.lock().unwrap().clear();
    hub.presence.lock().unwrap().fail_save = true;
    assert!(hub.presence_set(true).await.unwrap_err().starts_with("IO:"));
    for _ in 0..2 {
        let view = hub.presence_get().await.unwrap();
        assert!(view.appear_offline);
        assert!(view.contacts.is_empty());
        assert!(view.settings_error.as_ref().unwrap().starts_with("IO:"));
        assert!(hub.presence.lock().unwrap().task.is_some());
        let InvokeBody::Json(value) = InvokeBody::Json(view.body().unwrap().deserialize().unwrap())
        else {
            panic!("JSON")
        };
        assert_eq!(value["appearOffline"], true);
        assert!(value["settingsError"].as_str().unwrap().starts_with("IO:"));
    }
    assert_eq!(PresenceSettings::load(&path).unwrap(), saved);
    assert_eq!(
        *attempts.lock().unwrap(),
        keys.iter()
            .map(|key| (key.clone(), PresenceState::Offline))
            .collect::<Vec<_>>()
    );
    attempts.lock().unwrap().clear();
    let signal = hub.signal.lock().await.clone().unwrap();
    let _ = hub.refresh_presence_with(signal).await;
    assert!(attempts.lock().unwrap().is_empty());
    hub.presence.lock().unwrap().fail_save = false;
    // Saving the same choice again sends no second Offline.
    hub.presence_set(true).await.unwrap();
    assert!(attempts.lock().unwrap().is_empty());
    assert!(PresenceSettings::load(&path).unwrap().appear_offline);
    hub.presence_set(false).await.unwrap();
    assert!(hub.presence_get().await.unwrap().settings_error.is_none());
    assert_eq!(
        *attempts.lock().unwrap(),
        keys.iter()
            .map(|key| (key.clone(), PresenceState::Online))
            .collect::<Vec<_>>()
    );
    hub.shutdown().await;
}
impl WritePolicy for PresencePolicy {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if event.kind == Kind::Custom(nosblox_social::signal::NOSBLOX_PRESENCE_KIND) {
                let key = event.tags.public_keys().next().unwrap().to_hex();
                self.attempted.lock().unwrap().push(key.clone());
                if self.stall.load(Ordering::SeqCst) && key == self.stalled_key {
                    return std::future::pending().await;
                }
                if self.reject.load(Ordering::SeqCst) {
                    return WritePolicyResult::reject(
                        MachineReadablePrefix::Blocked,
                        "fixture rejects presence",
                    );
                }
            }
            WritePolicyResult::Accept
        })
    }
}
async fn policy_relay(policy: PresencePolicy) -> LocalRelay {
    let relay = relay_on_free_port(|builder| builder.write_policy(policy.clone())).await;
    relay
}

#[tokio::test]
async fn presence_rejected_offline_returns_public_failures_for_appear_offline() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let dir = TestDir::new();
    let key = Keys::generate().public_key();
    let hub = seeded_hub(
        &dir,
        dir.config(relay.url().await.as_str()),
        &Keys::generate(),
        &[key],
    );
    assert!(hub
        .presence_set(false)
        .await
        .unwrap()
        .status_error
        .is_none());
    policy.reject.store(true, Ordering::SeqCst);
    let result = hub.presence_set(true).await.unwrap();
    assert!(result.presence.appear_offline);
    assert!(result.status_error.is_none());
    assert_eq!(
        result.offline_undelivered,
        vec![BTreeMap::from([
            ("pubkey".into(), key.to_hex()),
            ("npub".into(), nosblox_social::npub(&key))
        ])]
    );
    assert_eq!(
        PresenceSettings::load(&dir.0.join(SETTINGS_FILE)).unwrap(),
        PresenceSettings {
            appear_offline: true
        }
    );
    let InvokeBody::Json(value) = InvokeBody::Json(result.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON");
    };
    assert_eq!(value.as_object().unwrap().len(), 3);
    assert_eq!(value["presence"]["appearOffline"], true);
    assert_eq!(value["presence"].as_object().unwrap().len(), 5);
    assert_eq!(value["offlineUndelivered"][0]["pubkey"], key.to_hex());
    assert_eq!(
        value["offlineUndelivered"][0]["npub"],
        nosblox_social::npub(&key)
    );
    assert_eq!(value["offlineUndelivered"][0].as_object().unwrap().len(), 2);
    let repeated = hub.presence_set(true).await.unwrap();
    assert!(repeated.offline_undelivered.is_empty());
    assert_eq!(policy.attempted.lock().unwrap().len(), 2);
    assert!(!dir.0.join("presence-outbound").exists());
    hub.shutdown().await;
    assert_eq!(policy.attempted.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn presence_rejected_offline_unfollow_returns_failures_and_sends_once() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let dir = TestDir::new();
    let friend = Keys::generate().public_key();
    let hub = seeded_hub(
        &dir,
        dir.config(relay.url().await.as_str()),
        &Keys::generate(),
        &[friend],
    );
    hub.presence_set(false).await.unwrap();
    policy.reject.store(true, Ordering::SeqCst);
    let result = hub.social_unfollow(friend.to_hex()).await.unwrap();
    assert!(result.snapshot.contacts.is_empty());
    assert_eq!(result.accepted_by.len(), 1);
    assert!(result.rejected_by.is_empty());
    assert_eq!(
        result.offline_undelivered,
        vec![BTreeMap::from([
            ("pubkey".into(), friend.to_hex()),
            ("npub".into(), nosblox_social::npub(&friend)),
        ])]
    );
    let InvokeBody::Json(value) = InvokeBody::Json(result.body().unwrap().deserialize().unwrap())
    else {
        panic!("JSON")
    };
    assert_eq!(value.as_object().unwrap().len(), 4);
    assert!(value["snapshot"]["contacts"].as_array().unwrap().is_empty());
    assert_eq!(value["acceptedBy"].as_array().unwrap().len(), 1);
    assert!(value["rejectedBy"].as_array().unwrap().is_empty());
    assert_eq!(value["offlineUndelivered"][0]["pubkey"], friend.to_hex());
    assert_eq!(
        value["offlineUndelivered"][0]["npub"],
        nosblox_social::npub(&friend)
    );
    assert_eq!(value["offlineUndelivered"][0].as_object().unwrap().len(), 2);
    // An unfollow never changes the status choice.
    assert!(!hub.presence_get().await.unwrap().appear_offline);
    assert!(
        !PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .appear_offline
    );
    assert!(hub
        .social_unfollow(friend.to_hex())
        .await
        .unwrap()
        .offline_undelivered
        .is_empty());
    assert_eq!(policy.attempted.lock().unwrap().len(), 2);
    hub.shutdown().await;
}

#[tokio::test]
async fn presence_offline_delivery_fixture_reports_rejection_and_keeps_choices() {
    for accepted in [false, true] {
        let dir = TestDir::new();
        let owner = Keys::generate();
        let friend = Keys::generate();
        let hub = offline_hub_with(
            &dir,
            &owner,
            std::slice::from_ref(&friend),
            Duration::from_millis(100),
        );
        let friend = friend.public_key();
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let recorded = attempts.clone();
        hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
            let recorded = recorded.clone();
            Box::pin(async move {
                recorded.lock().unwrap().push((key.clone(), state));
                let recipient = nosblox_social::parse_public_key(&key).unwrap();
                Ok(nosblox_social::PresenceReport {
                    recipients: vec![nosblox_social::SendReport {
                        message_id: new_id(),
                        recipient_npub: nosblox_social::npub(&recipient),
                        accepted_by: if state != PresenceState::Offline || accepted {
                            vec!["wss://accepted.test".into()]
                        } else {
                            vec![]
                        },
                        rejected_by: vec![nosblox_social::RelayFailure {
                            url: "wss://rejected.test".into(),
                            error: "fixture rejection".into(),
                        }],
                        inbox_source: "fallback".into(),
                    }],
                })
            })
        }));
        hub.presence_set(false).await.unwrap();
        let result = hub.presence_set(true).await.unwrap();
        assert!(result.presence.appear_offline);
        let expected = if accepted {
            vec![]
        } else {
            vec![BTreeMap::from([
                ("pubkey".into(), friend.to_hex()),
                ("npub".into(), nosblox_social::npub(&friend)),
            ])]
        };
        assert_eq!(result.offline_undelivered, expected);
        let InvokeBody::Json(value) =
            InvokeBody::Json(result.body().unwrap().deserialize().unwrap())
        else {
            panic!("JSON");
        };
        assert_eq!(
            value["offlineUndelivered"].as_array().unwrap().len(),
            usize::from(!accepted)
        );
        if !accepted {
            assert_eq!(value["offlineUndelivered"][0]["pubkey"], friend.to_hex());
            assert_eq!(
                value["offlineUndelivered"][0]["npub"],
                nosblox_social::npub(&friend)
            );
        }
        assert_eq!(
            PresenceSettings::load(&dir.0.join(SETTINGS_FILE)).unwrap(),
            PresenceSettings {
                appear_offline: true
            }
        );
        hub.presence_set(true).await.unwrap();
        assert_eq!(
            attempts
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, state)| *state == PresenceState::Offline)
                .count(),
            1
        );
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn presence_offline_and_refresh_reach_second_friend_while_first_relay_stalls() {
    let mut peers = [Keys::generate(), Keys::generate()];
    peers.sort_by_key(|key| key.public_key().to_hex());
    let [stalled, reachable] = peers;
    let policy = PresencePolicy {
        stalled_key: stalled.public_key().to_hex(),
        ..Default::default()
    };
    let relay = policy_relay(policy.clone()).await;
    let url = relay.url().await.to_string();
    let da = TestDir::new();
    let db = TestDir::new();
    let owner = Keys::generate();
    let mut config = da.config(&url);
    config.timeout = Duration::from_secs(2);
    let a = hub_with(config, LoadedIdentity::Local(owner.clone()));
    let b = hub_with(db.config(&url), LoadedIdentity::Local(reachable.clone()));
    a.presence_set(false).await.unwrap();
    b.presence_set(false).await.unwrap();
    a.social_follow(stalled.public_key().to_hex(), None)
        .await
        .unwrap();
    a.social_follow(reachable.public_key().to_hex(), None)
        .await
        .unwrap();
    b.social_follow(owner.public_key().to_hex(), None)
        .await
        .unwrap();
    follow_back(&url, owner.public_key(), std::slice::from_ref(&stalled)).await;
    a.social_sync().await.unwrap();
    let shared = hex(&[stalled.clone(), reachable.clone()]);
    assert_eq!(friends(&a.presence_snapshot().await.unwrap()), shared);
    a.presence_set(false).await.unwrap();
    let npub = nosblox_social::npub(&owner.public_key());
    sees(&b, &npub, ContactPresenceState::Online).await;
    let first = sent_at(&b, &npub).await;
    // Refresh status must also be independent. Let the receive rate limit pass.
    tokio::time::sleep(Duration::from_secs(11)).await;
    policy.stall.store(true, Ordering::SeqCst);
    let hub = a.clone();
    let refresh = tauri::async_runtime::spawn(async move {
        let _mutation = hub.identity_mutation.lock().await;
        let signal = hub.signal.lock().await.clone().unwrap();
        hub.refresh_presence_with(signal).await
    });
    // The stalled send times out (2 s) and retires its sender; a fresh sender
    // then reaches the second friend in the same refresh.
    // 20 s, not 8: under full-suite load on both machines 8 s was too short.
    sees_after(
        &b,
        &npub,
        ContactPresenceState::Online,
        first,
        Duration::from_secs(20),
    )
    .await;
    assert!(refresh
        .await
        .unwrap()
        .unwrap_err()
        .starts_with("PRESENCE_DELIVERY:"));
    let hub = a.clone();
    let hide = tauri::async_runtime::spawn(async move { hub.presence_set(true).await });
    sees_within(
        &b,
        &npub,
        ContactPresenceState::Offline,
        Duration::from_secs(20),
    )
    .await;
    let result = hide.await.unwrap().unwrap();
    assert!(result.presence.appear_offline);
    assert_eq!(
        result.offline_undelivered,
        vec![BTreeMap::from([
            ("pubkey".into(), stalled.public_key().to_hex()),
            ("npub".into(), nosblox_social::npub(&stalled.public_key()))
        ])]
    );
    a.shutdown().await;
    b.shutdown().await;
}

/// The owner unfollows a friend from another app. The next sync notices it,
/// the friend gets Offline once, and later refreshes skip them. A failing
/// settings save plays no part: a social change saves no status choice.
/// Following them again makes them a friend again at once.
#[tokio::test]
async fn presence_synced_unfollow_delivers_offline_once_even_when_save_fails() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let friend_dir = TestDir::new();
    let owner = Keys::generate();
    let bob_keys = Keys::generate();
    let bob = bob_keys.public_key();
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner.clone()));
    let friend = hub_with(friend_dir.config(&url), LoadedIdentity::Local(bob_keys));
    hub.presence_set(false).await.unwrap();
    friend.presence_set(false).await.unwrap();
    hub.social_follow(bob.to_hex(), None).await.unwrap();
    friend
        .social_follow(owner.public_key().to_hex(), None)
        .await
        .unwrap();
    hub.social_sync().await.unwrap();
    let to_bob = || {
        policy
            .attempted
            .lock()
            .unwrap()
            .iter()
            .filter(|key| **key == bob.to_hex())
            .count()
    };
    assert_eq!(to_bob(), 0);
    hub.presence_set(false).await.unwrap();
    let owner_npub = nosblox_social::npub(&owner.public_key());
    sees(&friend, &owner_npub, ContactPresenceState::Online).await;
    assert_eq!(to_bob(), 1);
    let remove = follow_list(&owner, &[], now() + 2);
    publish(&url, vec![remove]).await;
    hub.presence.lock().unwrap().fail_save = true;
    hub.social_sync().await.unwrap();
    sees(&friend, &owner_npub, ContactPresenceState::Offline).await;
    assert_eq!(to_bob(), 2);
    assert!(hub.presence_snapshot().await.unwrap().contacts.is_empty());
    assert!(hub.presence_get().await.unwrap().settings_error.is_none());
    let signal = hub.signal.lock().await.clone().unwrap();
    hub.refresh_presence_with(signal.clone()).await.unwrap();
    hub.social_sync().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(to_bob(), 2, "a lost friend got a status again");
    hub.presence.lock().unwrap().fail_save = false;
    // Bob still follows the owner: following him again makes him a friend.
    hub.social_follow(bob.to_hex(), None).await.unwrap();
    assert_eq!(
        friends(&hub.presence_snapshot().await.unwrap()),
        vec![bob.to_hex()]
    );
    hub.refresh_presence_with(signal).await.unwrap();
    assert_eq!(to_bob(), 3);
    // Unfollowing him here also reports the unfollow, not a save error.
    hub.presence.lock().unwrap().fail_save = true;
    let result = hub.social_unfollow(bob.to_hex()).await.unwrap();
    assert!(result.offline_undelivered.is_empty());
    assert!(hub.presence_snapshot().await.unwrap().contacts.is_empty());
    assert_eq!(to_bob(), 4);
    assert!(hub.presence_get().await.unwrap().settings_error.is_none());
    hub.shutdown().await;
    friend.shutdown().await;
    assert_eq!(to_bob(), 4);
}

/// A friend removes their follow of the owner. The sync notices it: they get
/// Offline once, then nothing, while the other friend still gets the status.
#[tokio::test]
async fn presence_a_friend_lost_at_sync_gets_offline_once() {
    let relay = relay_on_free_port(|builder| builder).await;
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let owner = Keys::generate();
    let (bob, carol) = (Keys::generate(), Keys::generate());
    let (bob_hex, carol_hex) = (bob.public_key().to_hex(), carol.public_key().to_hex());
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner.clone()));
    let sent = record_sends(&hub);
    hub.presence_set(false).await.unwrap();
    hub.social_follow(bob_hex.clone(), None).await.unwrap();
    hub.social_follow(carol_hex.clone(), None).await.unwrap();
    follow_back(&url, owner.public_key(), &[bob.clone(), carol.clone()]).await;
    hub.social_sync().await.unwrap();
    assert!(sent.lock().unwrap().is_empty());
    hub.presence_set(false).await.unwrap();
    let keys = hex(&[bob.clone(), carol.clone()]);
    assert_eq!(
        *sent.lock().unwrap(),
        keys.iter()
            .map(|key| (key.clone(), PresenceState::Online))
            .collect::<Vec<_>>()
    );
    sent.lock().unwrap().clear();
    // Bob's newer follow list no longer names the owner.
    publish(&url, vec![follow_list(&bob, &[], now() + 2)]).await;
    hub.social_sync().await.unwrap();
    let snapshot = hub.presence_snapshot().await.unwrap();
    let bob_contact = snapshot
        .contacts
        .iter()
        .find(|contact| contact.pubkey == bob_hex)
        .unwrap();
    assert!(
        !bob_contact.follows_me,
        "Bob is still a contact, not a friend"
    );
    assert_eq!(friends(&snapshot), vec![carol_hex.clone()]);
    // The change cut the refresh; it resumes for the friend who is left.
    until("the refresh resumed for Carol", || {
        sent.lock()
            .unwrap()
            .contains(&(carol_hex.clone(), PresenceState::Online))
    })
    .await;
    let to_bob = |sent: &Sent| {
        sent.lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| *key == bob_hex)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        to_bob(&sent),
        vec![(bob_hex.clone(), PresenceState::Offline)]
    );
    // Once: another sync and a refresh send Bob nothing.
    sent.lock().unwrap().clear();
    hub.social_sync().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let signal = hub.signal.lock().await.clone().unwrap();
    hub.refresh_presence_with(signal).await.unwrap();
    assert!(to_bob(&sent).is_empty());
    assert!(sent
        .lock()
        .unwrap()
        .contains(&(carol_hex.clone(), PresenceState::Online)));
    sent.lock().unwrap().clear();
    hub.shutdown().await;
    assert_eq!(
        *sent.lock().unwrap(),
        vec![(carol_hex, PresenceState::Offline)]
    );
}

/// Only mutual follows get the status: a contact who does not follow back,
/// and a follower the owner does not follow, get nothing, not even at exit.
#[tokio::test]
async fn presence_one_way_follows_and_followers_get_no_status() {
    let relay = relay_on_free_port(|builder| builder).await;
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let owner = Keys::generate();
    let (bob, carol, dave) = (Keys::generate(), Keys::generate(), Keys::generate());
    let bob_hex = bob.public_key().to_hex();
    let hub = hub_with(dir.config(&url), LoadedIdentity::Local(owner.clone()));
    let sent = record_sends(&hub);
    hub.presence_set(false).await.unwrap();
    hub.social_follow(bob_hex.clone(), None).await.unwrap();
    hub.social_follow(carol.public_key().to_hex(), None)
        .await
        .unwrap();
    // Bob follows back; Dave follows the owner, who does not follow Dave.
    follow_back(&url, owner.public_key(), &[bob, dave.clone()]).await;
    hub.social_sync().await.unwrap();
    let snapshot = hub.presence_snapshot().await.unwrap();
    assert_eq!(snapshot.contacts.len(), 2);
    for contact in &snapshot.contacts {
        assert_eq!(contact.follows_me, contact.pubkey == bob_hex);
    }
    assert_eq!(snapshot.followers.len(), 1);
    assert_eq!(snapshot.followers[0].pubkey, dave.public_key().to_hex());
    assert_eq!(friends(&snapshot), vec![bob_hex.clone()]);
    hub.presence_set(false).await.unwrap();
    let signal = hub.signal.lock().await.clone().unwrap();
    hub.refresh_presence_with(signal).await.unwrap();
    hub.shutdown().await;
    assert_eq!(
        *sent.lock().unwrap(),
        vec![
            (bob_hex.clone(), PresenceState::Online),
            (bob_hex.clone(), PresenceState::Online),
            (bob_hex, PresenceState::Offline),
        ]
    );
}

/// The 64-friend cap holds for the automatic recipients: the first 64 friends
/// in key order get the status, and the same 64 get Offline at exit.
#[tokio::test]
async fn presence_automatic_recipients_hold_the_64_friend_cap() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let peers: Vec<Keys> = (0..65).map(|_| Keys::generate()).collect();
    let hub = offline_hub_with(&dir, &owner, &peers, Duration::from_secs(2));
    hub.presence.lock().unwrap().start = Some(Arc::new(|| Box::pin(async { Ok(()) })));
    let sent = record_sends(&hub);
    let result = hub.presence_set(false).await.unwrap();
    assert_eq!(result.status_error, None);
    let first = hex(&peers)[..64].to_vec();
    let keys = |state: PresenceState| {
        sent.lock()
            .unwrap()
            .iter()
            .filter(|(_, sent)| *sent == state)
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(PresenceState::Online), first);
    hub.shutdown().await;
    assert_eq!(keys(PresenceState::Offline), first);
}

#[tokio::test]
async fn presence_task_stops_and_resets_at_the_identity_lifecycle_boundary() {
    let dir = TestDir::new();
    let hub = hub_with(
        dir.config("ws://127.0.0.1:9"),
        LoadedIdentity::Local(Keys::generate()),
    );
    hub.presence.lock().unwrap().settings.appear_offline = true;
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
    // A different identity never inherits the previous player's choice.
    assert!(!hub.presence.lock().unwrap().settings.appear_offline);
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

/// A refused subscription is reported, the choice is still saved, and Appear
/// offline keeps the task: friends' status is still asked for.
#[tokio::test]
async fn presence_subscription_failure_is_reported_and_appear_offline_keeps_the_task() {
    let dir = TestDir::new();
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = Duration::from_millis(100);
    let hub = hub_with(config, LoadedIdentity::Local(Keys::generate()));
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
    let online = hub.presence_set(false).await.unwrap();
    assert!(online.status_error.is_some());
    assert!(!online.presence.appear_offline && !online.presence.live);
    let path = dir.0.join(SETTINGS_FILE);
    assert_eq!(
        PresenceSettings::load(&path).unwrap(),
        PresenceSettings::default()
    );
    assert!(path.is_file());
    assert!(hub.presence.lock().unwrap().task.is_some());
    let hidden = hub.presence_set(true).await.unwrap();
    assert!(hidden.presence.appear_offline && !hidden.presence.live);
    assert!(hidden.status_error.is_some(), "receiving still failed");
    assert!(hub.presence.lock().unwrap().task.is_some());
    assert!(PresenceSettings::load(&path).unwrap().appear_offline);
    hub.shutdown().await;
}

async fn sees(hub: &Arc<SocialHub>, npub: &str, state: ContactPresenceState) {
    sees_within(hub, npub, state, Duration::from_secs(3)).await
}

async fn sees_within(
    hub: &Arc<SocialHub>,
    npub: &str,
    state: ContactPresenceState,
    within: Duration,
) {
    sees_after(hub, npub, state, 0, within).await
}

/// Waits until `hub` shows `npub` in `state`, sent after `after` (Unix seconds).
async fn sees_after(
    hub: &Arc<SocialHub>,
    npub: &str,
    state: ContactPresenceState,
    after: u64,
    within: Duration,
) {
    let deadline = std::time::Instant::now() + within;
    loop {
        let view = hub.presence_get().await.unwrap();
        if view
            .contacts
            .iter()
            .any(|entry| entry.npub == npub && entry.state == state && entry.sent_at > after)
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

/// When `hub` received the status of `npub` it shows now.
async fn sent_at(hub: &Arc<SocialHub>, npub: &str) -> u64 {
    hub.presence_get()
        .await
        .unwrap()
        .contacts
        .into_iter()
        .find(|entry| entry.npub == npub)
        .expect("a received status")
        .sent_at
}

/// Two friends. Appear offline sends Offline once, then nothing, on demand or
/// on the timer, and the player still receives the friend's status, which
/// reads as Online even when an older app sends Playing.
#[tokio::test]
async fn presence_appear_offline_sends_offline_once_then_nothing_and_still_receives() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let url = relay.url().await.to_string();
    let (da, db) = (TestDir::new(), TestDir::new());
    let (ka, kb) = (Keys::generate(), Keys::generate());
    let a = hub_with(da.config(&url), LoadedIdentity::Local(ka.clone()));
    let b = hub_with(db.config(&url), LoadedIdentity::Local(kb.clone()));
    a.presence_set(false).await.unwrap();
    b.presence_set(false).await.unwrap();
    a.social_follow(kb.public_key().to_hex(), None)
        .await
        .unwrap();
    b.social_follow(ka.public_key().to_hex(), None)
        .await
        .unwrap();
    a.social_sync().await.unwrap();
    b.social_sync().await.unwrap();
    let (a_npub, b_npub) = (
        nosblox_social::npub(&ka.public_key()),
        nosblox_social::npub(&kb.public_key()),
    );
    let to_b = || {
        policy
            .attempted
            .lock()
            .unwrap()
            .iter()
            .filter(|key| **key == kb.public_key().to_hex())
            .count()
    };
    a.presence_set(false).await.unwrap();
    b.presence_set(false).await.unwrap();
    sees(&b, &a_npub, ContactPresenceState::Online).await;
    sees(&a, &b_npub, ContactPresenceState::Online).await;
    assert_eq!(to_b(), 1);
    let hidden = a.presence_set(true).await.unwrap();
    assert!(hidden.presence.appear_offline);
    assert!(hidden.offline_undelivered.is_empty());
    assert!(hidden.status_error.is_none());
    sees(&b, &a_npub, ContactPresenceState::Offline).await;
    assert_eq!(to_b(), 2);
    // Later refreshes send nothing: on demand, and on the timer.
    a.refresh_presence_now().await.unwrap();
    let signal = a.signal.lock().await.clone().unwrap();
    a.refresh_presence_with(signal).await.unwrap();
    a.stop_presence_task();
    a.presence.lock().unwrap().refresh = Some(Duration::from_millis(100));
    a.start_presence_task();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(to_b(), 2, "a status was sent while appearing offline");
    a.stop_presence_task();
    a.presence.lock().unwrap().refresh = Some(QUIET);
    a.start_presence_task();
    // The friend's status is still received.
    let view = a.presence_get().await.unwrap();
    assert!(view.appear_offline && view.live);
    let before = sent_at(&a, &b_npub).await;
    tokio::time::sleep(Duration::from_secs(11)).await;
    let signal = b.signal.lock().await.clone().unwrap();
    let report = signal
        .send_presence(
            &[ka.public_key()],
            PresenceState::Playing,
            Some("skycraft".into()),
            Some("SkyCraft".into()),
        )
        .await
        .unwrap();
    presence_delivery(report).unwrap();
    sees_after(
        &a,
        &b_npub,
        ContactPresenceState::Online,
        before,
        Duration::from_secs(5),
    )
    .await;
    let seen = a
        .presence_get()
        .await
        .unwrap()
        .contacts
        .into_iter()
        .find(|entry| entry.npub == b_npub)
        .unwrap();
    assert_eq!((seen.package_id, seen.package_title), (None, None));
    // Exit while appearing offline sends nothing either.
    a.shutdown().await;
    assert_eq!(to_b(), 2);
    b.shutdown().await;
}

#[tokio::test]
async fn presence_two_hubs_online_appear_offline_unfollow_and_restart() {
    let relay = relay_on_free_port(|builder| builder).await;
    let url = relay.url().await.to_string();
    let da = TestDir::new();
    let db = TestDir::new();
    let ka = Keys::generate();
    let kb = Keys::generate();
    let a = hub_with(da.config(&url), LoadedIdentity::Local(ka.clone()));
    let b = hub_with(db.config(&url), LoadedIdentity::Local(kb.clone()));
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
    // Each phase on the heap: debug builds give one async fn a stack frame for
    // every future it creates, and the whole test overflowed a test thread.
    Box::pin(two_hubs_befriend(&a, &b, &ka, &kb)).await;
    Box::pin(two_hubs_first_session(&a, &b, &npub)).await;
    Box::pin(two_hubs_second_session(&da, &url, &ka, &kb, &b, &npub)).await;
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
    // Online, refresh, appear-offline, online, shutdown-offline, cold appear
    // offline, online, unfollow-offline. Repeated Appear offline, the exit
    // without friends and the restart without friends send none.
    assert_eq!(wraps.len(), 8);
    observer.shutdown().await;
}

async fn two_hubs_befriend(a: &Arc<SocialHub>, b: &Arc<SocialHub>, ka: &Keys, kb: &Keys) {
    // Neither has a friend yet: the first command of each sends nothing.
    a.presence_set(false).await.unwrap();
    b.presence_set(false).await.unwrap();
    a.social_follow(kb.public_key().to_hex(), None)
        .await
        .unwrap();
    b.social_follow(ka.public_key().to_hex(), None)
        .await
        .unwrap();
    a.social_sync().await.unwrap();
    b.social_sync().await.unwrap();
}

/// Online, a refresh, Appear offline (twice), Online again, then exit.
async fn two_hubs_first_session(a: &Arc<SocialHub>, b: &Arc<SocialHub>, npub: &str) {
    assert!(!a.presence_get().await.unwrap().appear_offline);
    assert!(a.presence.lock().unwrap().task.is_some());
    a.presence_set(false).await.unwrap();
    sees(b, npub, ContactPresenceState::Online).await;
    // The crate's per-sender rate limit is 10 s. Expected states come from S5.
    tokio::time::sleep(Duration::from_secs(11)).await;
    let first = sent_at(b, npub).await;
    a.refresh_presence_with(a.signal.lock().await.clone().unwrap())
        .await
        .unwrap();
    sees_after(
        b,
        npub,
        ContactPresenceState::Online,
        first,
        Duration::from_secs(3),
    )
    .await;
    a.presence_set(true).await.unwrap();
    sees(b, npub, ContactPresenceState::Offline).await;
    // Appearing offline keeps receiving.
    assert!(a.presence.lock().unwrap().task.is_some());
    assert!(a.signal.lock().await.as_ref().unwrap().presence_live());
    // Repeating it sends no second Offline.
    a.presence_set(true).await.unwrap();
    tokio::time::sleep(Duration::from_secs(11)).await;
    let offline = sent_at(b, npub).await;
    a.presence_set(false).await.unwrap();
    sees_after(
        b,
        npub,
        ContactPresenceState::Online,
        offline,
        Duration::from_secs(3),
    )
    .await;
    a.shutdown().await;
    sees(b, npub, ContactPresenceState::Offline).await;
}

/// A cold Appear offline, Online, an unfollow, exit and a restart.
async fn two_hubs_second_session(
    da: &TestDir,
    url: &str,
    ka: &Keys,
    kb: &Keys,
    b: &Arc<SocialHub>,
    npub: &str,
) {
    // A cold Appear offline must not first restore and announce Online.
    let a = hub_with(da.config(url), LoadedIdentity::Local(ka.clone()));
    a.presence_set(true).await.unwrap();
    sees(b, npub, ContactPresenceState::Offline).await;
    // Repeating it must not send another offline wrap.
    a.presence_set(true).await.unwrap();
    tokio::time::sleep(Duration::from_secs(11)).await;
    a.presence_set(false).await.unwrap();
    sees(b, npub, ContactPresenceState::Online).await;
    a.social_unfollow(kb.public_key().to_hex()).await.unwrap();
    sees(b, npub, ContactPresenceState::Offline).await;
    assert!(
        !PresenceSettings::load(&da.0.join(SETTINGS_FILE))
            .unwrap()
            .appear_offline
    );
    // No friend is left: exit sends nothing.
    a.shutdown().await;
    assert!(a.presence.lock().unwrap().task.is_none());
    let restarted = hub_with(da.config(url), LoadedIdentity::Local(ka.clone()));
    assert!(!restarted.presence_get().await.unwrap().appear_offline);
    assert!(restarted.presence.lock().unwrap().task.is_some());
    restarted.shutdown().await;
}

// Without a relay URL these hubs never open a socket. Only status I/O is
// injected. With one, social calls such as unfollow can apply.
async fn hublock_hub(
    dir: &TestDir,
    count: usize,
    timeout: Duration,
    relay: Option<&str>,
) -> (Arc<SocialHub>, Vec<String>) {
    let owner = Keys::generate();
    let peers: Vec<Keys> = (0..count).map(|_| Keys::generate()).collect();
    let keys = hex(&peers);
    let friends: Vec<PublicKey> = peers.iter().map(Keys::public_key).collect();
    let mut config = dir.config(relay.unwrap_or("unused"));
    if relay.is_none() {
        config.default_relays.clear();
    }
    config.timeout = timeout;
    let hub = seeded_hub(dir, config, &owner, &friends);
    hub.presence.lock().unwrap().start = Some(Arc::new(|| Box::pin(async { Ok(()) })));
    hub.presence.lock().unwrap().send = Some(Arc::new(|key, _| {
        Box::pin(async move { Ok(accepted(&key)) })
    }));
    hub.presence_set(false).await.unwrap();
    (hub, keys)
}

#[derive(Default)]
struct HublockGate {
    entered: AtomicBool,
    release: AtomicBool,
    dropped: AtomicBool,
    finished: AtomicBool,
}
struct HublockDrop(Arc<HublockGate>);
impl Drop for HublockDrop {
    fn drop(&mut self) {
        self.0.dropped.store(true, Ordering::SeqCst);
    }
}
impl HublockGate {
    async fn wait(self: Arc<Self>) {
        let _guard = HublockDrop(self.clone());
        self.entered.store(true, Ordering::SeqCst);
        while !self.release.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.finished.store(true, Ordering::SeqCst);
    }
}

/// A real stop command through a tiny synthetic CLI; it never launches a game.
fn hublock_ports(dir: &TestDir) -> crate::ports::Ports {
    let source = dir.0.join("cli.rs");
    let binary = dir.0.join(if cfg!(windows) { "cli.exe" } else { "cli" });
    fs::write(
        &source,
        r#"fn main() { println!("{{\"package\":\"bo2rust\",\"stopped\":true,\"exits\":[]}}"); }"#,
    )
    .unwrap();
    let output = std::process::Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    crate::ports::Ports {
        bridge: crate::bridge::CliBridge {
            binary,
            catalog: dir.0.clone(),
            steam: None,
            data: Some(dir.0.join("data")),
            op: None,
        },
        data: dir.0.join("data"),
        bounds: crate::ports::Bounds::default(),
    }
}

async fn hublock_other_commands(hub: &Arc<SocialHub>, ports: crate::ports::Ports) {
    tokio::time::timeout(Duration::from_secs(2), async {
        hub.invites_get().await.unwrap();
        assert!(hub.sync_port_invites().await.is_empty());
        crate::ports::stop(
            hub,
            &crate::ports::PortRuntime::default(),
            ports,
            "bo2rust".into(),
        )
        .await
        .unwrap();
    })
    .await
    .expect("invites, invite watcher and port stop waited for presence I/O");
}

#[tokio::test]
async fn hublock_offline_commands_keep_the_snapshot_and_leave_commands_free() {
    for action in [
        "appear-offline",
        "appear-offline-save-failure",
        "unfollow",
        "unfollow-idle",
    ] {
        let dir = TestDir::new();
        let ports = hublock_ports(&dir);
        // An unfollow applies only where a relay answers.
        let unfollow = action.starts_with("unfollow");
        let relay = if unfollow {
            Some(relay_on_free_port(|builder| builder).await)
        } else {
            None
        };
        let url = match &relay {
            Some(relay) => Some(relay.url().await.to_string()),
            None => None,
        };
        let (hub, keys) = hublock_hub(&dir, 3, Duration::from_secs(10), url.as_deref()).await;
        if action == "unfollow-idle" {
            hub.stop_presence_task();
        }
        if action == "appear-offline-save-failure" {
            hub.presence.lock().unwrap().fail_save = true;
        }
        let gate = Arc::new(HublockGate::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (hold, record) = (gate.clone(), sent.clone());
        hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
            let (hold, record) = (hold.clone(), record.clone());
            Box::pin(async move {
                if state == PresenceState::Offline {
                    hold.wait().await;
                    record.lock().unwrap().push(key.clone());
                }
                Ok(accepted(&key))
            })
        }));
        let task = {
            let (hub, keys) = (hub.clone(), keys.clone());
            tokio::spawn(async move {
                match action {
                    "appear-offline" => {
                        hub.presence_set(true).await.unwrap();
                    }
                    "appear-offline-save-failure" => {
                        assert!(hub.presence_set(true).await.unwrap_err().starts_with("IO:"));
                    }
                    _ => {
                        hub.social_unfollow(keys[0].clone()).await.unwrap();
                    }
                }
            })
        };
        until("offline send started", || {
            gate.entered.load(Ordering::SeqCst)
        })
        .await;
        hublock_other_commands(&hub, ports).await;
        assert!(!gate.finished.load(Ordering::SeqCst));
        // The change already applies while its Offline is still on the way.
        if unfollow {
            assert!(!hub
                .presence_snapshot()
                .await
                .unwrap()
                .contacts
                .iter()
                .any(|contact| contact.pubkey == keys[0]));
        } else {
            assert!(hub.presence.lock().unwrap().settings.appear_offline);
        }
        gate.release.store(true, Ordering::SeqCst);
        task.await.unwrap();
        if action == "unfollow-idle" {
            assert!(hub.presence.lock().unwrap().task.is_some());
        }
        let expected = if unfollow {
            keys[..1].to_vec()
        } else {
            keys.clone()
        };
        assert_eq!(*sent.lock().unwrap(), expected, "{action}");
        hub.presence.lock().unwrap().send = None;
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn hublock_removed_friends_keep_old_admission_but_use_current_relays() {
    for appear_offline in [false, true] {
        let dir = TestDir::new();
        let (hub, _) = hublock_hub(&dir, 0, Duration::from_millis(200), None).await;
        let key = Keys::generate().public_key();
        let service = hub.running_service().await.unwrap();
        let mut previous = service.snapshot().await;
        previous.contacts.push(contact(&key, true));
        previous.relays = vec![RelayEntry {
            private: true,
            plaintext_confirmed: true,
            ..RelayEntry::public("wss://retired.invalid", true, true)
        }];
        hub.presence.lock().unwrap().settings.appear_offline = appear_offline;
        let sent = Arc::new(Mutex::new(Vec::new()));
        let record = sent.clone();
        hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
            assert_eq!(state, PresenceState::Offline);
            record.lock().unwrap().push(key.clone());
            Box::pin(async move { Ok(accepted(&key)) })
        }));
        let batch = {
            let _lock = hub.identity_mutation.lock().await;
            hub.supersede_presence().await;
            hub.refresh_signal(&service, &previous).await
        };
        if appear_offline {
            // Friends already got Offline when Appear offline was chosen.
            assert!(batch.is_none());
            hub.shutdown().await;
            assert!(sent.lock().unwrap().is_empty());
            continue;
        }
        let batch = batch.unwrap();
        assert!(
            batch.snapshot.relays.is_empty(),
            "retired private relay survived the social change"
        );
        assert_eq!(batch.snapshot.contacts[0].pubkey, key.to_hex());
        assert!(hub.deliver_offline(Some(batch)).await.is_empty());
        assert_eq!(*sent.lock().unwrap(), vec![key.to_hex()]);
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn hublock_subscription_start_leaves_commands_free() {
    let dir = TestDir::new();
    let ports = hublock_ports(&dir);
    let gate = Arc::new(HublockGate::default());
    let (hub, _) = hublock_hub(&dir, 1, Duration::from_secs(10), None).await;
    let hold = gate.clone();
    hub.presence.lock().unwrap().start = Some(Arc::new(move || {
        let hold = hold.clone();
        Box::pin(async move {
            hold.wait().await;
            Ok(())
        })
    }));
    hub.refresh_presence_now().await.unwrap();
    until("prepare work started", || {
        gate.entered.load(Ordering::SeqCst)
    })
    .await;
    hublock_other_commands(&hub, ports).await;
    assert!(
        !gate.finished.load(Ordering::SeqCst),
        "start finished before the commands"
    );
    gate.release.store(true, Ordering::SeqCst);
    // Drain before removing the fixture directory.
    drop(hub.presence_send.lock().await);
    hub.shutdown().await;
}

#[tokio::test]
async fn hublock_social_changes_drop_inflight_work_and_reject_old_batches() {
    for phase in ["offline", "start"] {
        let dir = TestDir::new();
        let gate = Arc::new(HublockGate::default());
        let (hub, keys) = hublock_hub(&dir, 3, Duration::from_secs(10), None).await;
        let old = hub
            .prepare_offline_locked(keys.clone(), hub.presence_snapshot().await.unwrap())
            .await;
        let hold = gate.clone();
        let sends = Arc::new(Mutex::new(Vec::new()));
        let recorded = sends.clone();
        if phase == "offline" {
            hub.presence.lock().unwrap().send = Some(Arc::new(move |key, _| {
                let (hold, recorded) = (hold.clone(), recorded.clone());
                Box::pin(async move {
                    hold.wait().await;
                    recorded.lock().unwrap().push(key.clone());
                    Ok(accepted(&key))
                })
            }));
            let hub = hub.clone();
            drop(tokio::spawn(async move {
                hub.presence_set(true).await.unwrap();
            }));
        } else {
            hub.presence.lock().unwrap().start = Some(Arc::new(move || {
                let hold = hold.clone();
                Box::pin(async move {
                    hold.wait().await;
                    Ok(())
                })
            }));
            hub.refresh_presence_now().await.unwrap();
        }
        until("work in flight", || gate.entered.load(Ordering::SeqCst)).await;
        // All five social commands have the same before_social_change hook.
        // Invalid profile input ends the social call locally, with no sockets.
        tokio::time::timeout(
            Duration::from_millis(300),
            hub.social_profile_update(ProfileEdit {
                name: Some("x".repeat(1000)),
                ..Default::default()
            }),
        )
        .await
        .expect("social call waited for stale presence")
        .unwrap_err();
        assert!(
            gate.dropped.load(Ordering::SeqCst),
            "{phase} network future outlived the cut"
        );
        assert!(!gate.finished.load(Ordering::SeqCst));
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(300), hub.deliver_offline(old))
                .await
                .expect("a stale snapshot waited behind new work"),
            keys
        );
        gate.release.store(true, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(sends.lock().unwrap().is_empty(), "a stale wrap was written");
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn hublock_exit_waits_for_offline_but_has_one_deadline_and_frees_other_work() {
    for release in [true, false] {
        let dir = TestDir::new();
        let (hub, keys) = hublock_hub(&dir, 3, Duration::from_millis(250), None).await;
        let gate = Arc::new(HublockGate::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (hold, recorded) = (gate.clone(), sent.clone());
        hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
            assert_eq!(state, PresenceState::Offline);
            let (hold, recorded) = (hold.clone(), recorded.clone());
            Box::pin(async move {
                hold.wait().await;
                recorded.lock().unwrap().push(key.clone());
                Ok(accepted(&key))
            })
        }));
        let exited = Arc::new(AtomicBool::new(false));
        let done = exited.clone();
        hub.shutdown_for_exit(move || {
            done.store(true, Ordering::SeqCst);
        });
        until("exit offline began", || gate.entered.load(Ordering::SeqCst)).await;
        assert!(
            !exited.load(Ordering::SeqCst),
            "process ended before offline attempt"
        );
        let _lock = tokio::time::timeout(Duration::from_millis(50), hub.identity_mutation.lock())
            .await
            .expect("exit held the hub lock");
        assert!(
            hub.running_service().await.is_none(),
            "other exit cleanup waited for the batch"
        );
        assert!(hub.signal.lock().await.is_none());
        drop(_lock);
        if release {
            gate.release.store(true, Ordering::SeqCst);
        }
        tokio::time::timeout(Duration::from_millis(500), async {
            while !exited.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("offline batch hung exit");
        assert!(gate.dropped.load(Ordering::SeqCst));
        assert_eq!(*sent.lock().unwrap(), if release { keys } else { vec![] });
    }
    // Exit's total limit also covers a hub lock held by another command.
    let dir = TestDir::new();
    let (hub, _) = hublock_hub(&dir, 0, Duration::from_millis(40), None).await;
    let lock = hub.identity_mutation.lock().await;
    let exited = Arc::new(AtomicBool::new(false));
    let done = exited.clone();
    hub.shutdown_for_exit(move || {
        done.store(true, Ordering::SeqCst);
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(exited.load(Ordering::SeqCst), "lock acquisition hung exit");
    drop(lock);
    hub.shutdown().await;
}

/// Starts a LocalRelay on a free loopback port. The port is found by binding port 0
/// and closing it, so another test can take it before the relay binds; that race
/// (AddrInUse) is retried with a fresh port instead of failing the test.
async fn relay_on_free_port(
    options: impl Fn(
        nostr_sdk::local_relay::LocalRelayBuilder,
    ) -> nostr_sdk::local_relay::LocalRelayBuilder,
) -> LocalRelay {
    for _ in 0..16 {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("presence LocalRelay test needs loopback sockets");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let relay = options(LocalRelay::builder().port(port)).build();
        match relay.run().await {
            Ok(_) => return relay,
            Err(error) if format!("{error:?}").contains("AddrInUse") => continue,
            Err(error) => panic!("LocalRelay did not start: {error}"),
        }
    }
    panic!("no free loopback port for LocalRelay after 16 tries");
}
