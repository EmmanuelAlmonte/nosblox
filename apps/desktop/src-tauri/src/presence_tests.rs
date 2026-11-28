use super::*;
use crate::signal::{CliPackages, Lookup, PackageLookup};
use nosblox_social::{
    signal::InstalledPackage, ContactPresenceState, LoadedIdentity, ProfileEdit, RelayEntry,
    SocialConfig,
};
use nostr_sdk::{
    local_relay::{LocalRelay, LocalRelayBuilderNip42},
    prelude::{
        Event, EventBuilder, Filter, FinalizeEvent, Keys, Kind, MachineReadablePrefix, QueryPolicy,
        QueryPolicyResult, Tag, Timestamp, WritePolicy, WritePolicyResult,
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
    let view = hub.presence_get().await.unwrap();
    assert!(!view.enabled && !view.live && view.shared.is_empty() && view.contacts.is_empty());
    assert!(view
        .settings_error
        .unwrap()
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
    assert_eq!(value.as_object().unwrap().len(), 6);
    assert!(value["settingsError"].is_null());
    assert_eq!(value["shared"][0].as_object().unwrap().len(), 2);
    let relay = value["relays"][0].as_object().unwrap();
    assert_eq!(relay.len(), 3);
    assert_eq!(relay["url"], "wss://relay.example");
    assert_eq!(relay["live"], false);
    assert!(relay["error"]
        .as_str()
        .unwrap()
        .starts_with("RELAY_AUTH_REQUIRED:"));
    for name in ["secret", "keys", "nsec", "password", "token"] {
        assert!(value.get(name).is_none());
        assert!(value["shared"][0].get(name).is_none());
        assert!(relay.get(name).is_none());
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

/// A hub whose stored follow list holds `contacts`, on an unreachable relay.
fn offline_hub(dir: &TestDir, owner: &Keys, contacts: &[Keys]) -> Arc<SocialHub> {
    offline_hub_with(dir, owner, contacts, Duration::from_millis(300))
}

fn offline_hub_with(
    dir: &TestDir,
    owner: &Keys,
    contacts: &[Keys],
    timeout: Duration,
) -> Arc<SocialHub> {
    let mut stored = nosblox_social::snapshot::StoredSocial::empty(&owner.public_key());
    stored.contacts_event = Some(
        EventBuilder::new(Kind::ContactList, "")
            .tags(contacts.iter().map(|key| Tag::public_key(key.public_key())))
            .finalize(owner)
            .unwrap(),
    );
    nosblox_social::snapshot::SnapshotStore::new(&dir.0)
        .save(&stored)
        .unwrap();
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = timeout;
    SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(owner.clone()),
        Arc::new(Packages::default()),
    )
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

/// A hub sharing its status with `count` friends through a recorded test send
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
    hub.presence_get().await.unwrap();
    hub.presence.lock().unwrap().start = Some(Arc::new(|| Box::pin(async { Ok(()) })));
    let mut keys: Vec<String> = peers.iter().map(|k| k.public_key().to_hex()).collect();
    keys.sort();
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
    // No relay takes the subscription here; sharing is on and the task runs.
    hub.presence_set(true, keys.clone()).await.unwrap();
    assert_eq!(sent.lock().unwrap().len(), count);
    sent.lock().unwrap().clear();
    slow.store(true, Ordering::SeqCst);
    (hub, keys, slow, sent)
}

/// S8.1 hub lock. While a status refresh works through the chosen friends, the
/// commands that need the hub lock (the invite list, the BO2Rust invite
/// watcher) must not wait for the whole batch. Before the fix the refresh kept
/// the lock until the last friend was done.
#[tokio::test]
async fn presence_refresh_does_not_make_other_commands_wait_for_the_batch() {
    let dir = TestDir::new();
    let (hub, keys, _slow, sent) = paced_hub(&dir, 6, Duration::from_millis(300)).await;
    // The refresh the port commands start; the 4-minute task runs the same steps.
    let refresh = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move { hub.refresh_presence_now().await })
    };
    until("the batch is under way", || {
        !sent.lock().unwrap().is_empty()
    })
    .await;
    hub.invites_get().await.unwrap();
    assert_eq!(hub.sync_port_invites().await, 0);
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
    owner: nostr_sdk::prelude::PublicKey,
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
            // The owner's own events only: not a friend's relay-list lookup.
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .write_policy(gate.clone())
        .query_policy(gate.clone())
        .build();
    drop(listener);
    relay.run().await.unwrap();
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let hub = SocialHub::from_loaded(
        dir.config(&url),
        LoadedIdentity::Local(owner.clone()),
        Arc::new(Packages::default()),
    );
    let mut keys: Vec<String> = (0..4)
        .map(|_| Keys::generate().public_key().to_hex())
        .collect();
    keys.sort();
    for key in &keys {
        hub.social_follow(key.clone(), None).await.unwrap();
    }
    hub.presence_get().await.unwrap();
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
    let enabled = hub.presence_set(true, keys.clone()).await.unwrap();
    assert_eq!(enabled.status_error, None);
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
    // start sends a refresh for the saved sharing. That refresh is stopped
    // too: the stop comes after the service start, right before the call.
    let hub = SocialHub::from_loaded(
        dir.config(&url),
        LoadedIdentity::Local(owner),
        Arc::new(Packages::default()),
    );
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .nip42(LocalRelayBuilderNip42::read_and_write())
        .build();
    drop(listener);
    relay.run().await.unwrap();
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
    let hub = SocialHub::from_loaded(
        dir.config(&url),
        LoadedIdentity::Local(owner.clone()),
        Arc::new(Packages::default()),
    );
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
    let hub = SocialHub::from_loaded(
        dir.config(&url),
        LoadedIdentity::Local(owner),
        Arc::new(Packages::default()),
    );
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
    hub.presence_get().await.unwrap();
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
    hub.shutdown().await;
}

#[tokio::test]
async fn presence_enable_with_failed_save_still_shares_this_session() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let bob = Keys::generate();
    let hub = offline_hub(&dir, &owner, std::slice::from_ref(&bob));
    hub.presence_get().await.unwrap();
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let recorded = attempts.clone();
    hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
        recorded.lock().unwrap().push((key.clone(), state));
        Box::pin(async move { Ok(accepted(&key)) })
    }));
    hub.presence.lock().unwrap().fail_save = true;
    let error = hub
        .presence_set(true, vec![bob.public_key().to_hex()])
        .await
        .unwrap_err();
    assert!(error.starts_with("IO:"), "{error}");
    // The switch reads on, and it is on: the refresh task runs and status was sent.
    let view = hub.presence_get().await.unwrap();
    assert!(view.enabled);
    assert!(view.settings_error.unwrap().starts_with("IO:"));
    assert!(hub.presence.lock().unwrap().task.is_some());
    assert_eq!(
        attempts.lock().unwrap().as_slice(),
        &[(bob.public_key().to_hex(), PresenceState::Online)]
    );
    assert!(
        !PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .enabled
    );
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .write_policy(peers.clone())
        .build();
    drop(listener);
    relay.run().await.unwrap();
    let dir = TestDir::new();
    let hub = SocialHub::from_loaded(
        dir.config(relay.url().await.as_str()),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    let friends: Vec<String> = (0..8)
        .map(|_| Keys::generate().public_key().to_hex())
        .collect();
    for friend in &friends {
        hub.social_follow(friend.clone(), None).await.unwrap();
    }
    let result = hub.presence_set(true, friends).await.unwrap();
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .write_policy(peers.clone())
        .build();
    drop(listener);
    relay.run().await.unwrap();
    let dir = TestDir::new();
    let mut config = dir.config(relay.url().await.as_str());
    config.default_relays = vec![RelayEntry::public(relay.url().await.as_str(), false, true)];
    let hub = SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    let friend = Keys::generate().public_key().to_hex();
    hub.social_follow(friend.clone(), None).await.unwrap();
    let result = hub.presence_set(true, vec![friend]).await.unwrap();
    let writers = peers.presence_writers.lock().unwrap().len();
    hub.shutdown().await;
    assert!(
        result.status_error.is_some(),
        "the subscription failure is reported"
    );
    assert_eq!(writers, 1, "the status was sent anyway");
}

#[tokio::test]
async fn presence_injected_save_failure_revokes_all_stale_picks_and_retries() {
    let dir = TestDir::new();
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = Duration::from_millis(100);
    let packages = Arc::new(Packages::default());
    packages.0.store(true, Ordering::SeqCst);
    let hub = SocialHub::from_loaded(config, LoadedIdentity::Local(Keys::generate()), packages);
    hub.presence_get().await.unwrap();
    let previous = PresenceSettings {
        enabled: true,
        shared: vec![
            Keys::generate().public_key().to_hex(),
            Keys::generate().public_key().to_hex(),
        ],
    };
    let path = dir.0.join(SETTINGS_FILE);
    previous.save(&path).unwrap();
    {
        let mut runtime = hub.presence.lock().unwrap();
        runtime.settings = previous.clone();
        runtime.fail_save = true;
    }
    let snapshot = hub.presence_snapshot().await.unwrap();
    assert!(snapshot.contacts.is_empty());
    assert!(hub
        .prune_presence_locked(&snapshot)
        .await
        .unwrap_err()
        .starts_with("IO:"));
    assert!(hub.presence.lock().unwrap().settings.shared.is_empty());
    assert!(hub.presence.lock().unwrap().dirty);
    assert_eq!(PresenceSettings::load(&path).unwrap(), previous);
    let view = hub.presence_get().await.unwrap();
    assert!(view.enabled && view.shared.is_empty());
    assert!(view.settings_error.unwrap().starts_with("IO:"));
    let signal = hub.signal.lock().await.clone().unwrap();
    // A refresh sees the safe in-memory set, even with old disk consent and a
    // still-failing save. Transport availability does not alter that authority.
    let _ = hub.refresh_presence_with(signal).await;
    assert!(hub.presence.lock().unwrap().settings.shared.is_empty());
    assert!(hub
        .presence_get()
        .await
        .unwrap()
        .settings_error
        .unwrap()
        .starts_with("IO:"));
    hub.presence.lock().unwrap().fail_save = false;
    hub.presence_set(false, vec![]).await.unwrap();
    assert_eq!(
        PresenceSettings::load(&path).unwrap(),
        PresenceSettings::default()
    );
    assert!(!hub.presence.lock().unwrap().dirty);
    assert!(hub.presence.lock().unwrap().error.is_none());
    hub.shutdown().await;
}

#[derive(Clone, Debug, Default)]
struct PresencePolicy {
    stalled_key: String,
    stall: Arc<AtomicBool>,
    reject: Arc<AtomicBool>,
    attempted: Arc<Mutex<Vec<String>>>,
}

#[tokio::test]
async fn presence_two_friend_unpick_save_failure_get_keeps_actual_sharing_and_task() {
    let dir = TestDir::new();
    let owner = Keys::generate();
    let bob = Keys::generate().public_key();
    let charlie = Keys::generate().public_key();
    let mut stored = nosblox_social::snapshot::StoredSocial::empty(&owner.public_key());
    stored.contacts_event = Some(
        EventBuilder::new(Kind::ContactList, "")
            .tags([Tag::public_key(bob), Tag::public_key(charlie)])
            .finalize(&owner)
            .unwrap(),
    );
    nosblox_social::snapshot::SnapshotStore::new(&dir.0)
        .save(&stored)
        .unwrap();
    let mut config = dir.config("ws://127.0.0.1:9");
    config.timeout = Duration::from_millis(100);
    let hub = SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(owner),
        Arc::new(Packages::default()),
    );
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let recorded = attempts.clone();
    hub.presence.lock().unwrap().send = Some(Arc::new(move |key, state| {
        let recorded = recorded.clone();
        Box::pin(async move {
            recorded.lock().unwrap().push((key.clone(), state));
            Ok(nosblox_social::PresenceReport {
                recipients: vec![nosblox_social::SendReport {
                    message_id: new_id(),
                    recipient_npub: nosblox_social::npub(
                        &nosblox_social::parse_public_key(&key).unwrap(),
                    ),
                    accepted_by: vec!["wss://accepted.test".into()],
                    rejected_by: vec![],
                    inbox_source: "fallback".into(),
                }],
            })
        })
    }));
    hub.presence_set(true, vec![bob.to_hex(), charlie.to_hex()])
        .await
        .unwrap();
    let path = dir.0.join(SETTINGS_FILE);
    let saved = PresenceSettings::load(&path).unwrap();
    assert_eq!(saved.shared.len(), 2);
    attempts.lock().unwrap().clear();
    hub.presence.lock().unwrap().fail_save = true;
    assert!(hub
        .presence_set(true, vec![charlie.to_hex()])
        .await
        .unwrap_err()
        .starts_with("IO:"));
    for _ in 0..2 {
        let view = hub.presence_get().await.unwrap();
        assert!(view.enabled);
        assert_eq!(
            view.shared,
            vec![BTreeMap::from([
                ("pubkey".into(), charlie.to_hex()),
                ("npub".into(), nosblox_social::npub(&charlie)),
            ])]
        );
        assert!(view.contacts.is_empty());
        assert!(view.settings_error.as_ref().unwrap().starts_with("IO:"));
        assert!(hub.presence.lock().unwrap().task.is_some());
        let InvokeBody::Json(value) = InvokeBody::Json(view.body().unwrap().deserialize().unwrap())
        else {
            panic!("JSON")
        };
        assert_eq!(value["enabled"], true);
        assert_eq!(value["shared"][0]["pubkey"], charlie.to_hex());
        assert!(value["settingsError"].as_str().unwrap().starts_with("IO:"));
    }
    assert_eq!(PresenceSettings::load(&path).unwrap(), saved);
    assert_eq!(
        attempts
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, state)| key == &bob.to_hex() && *state == PresenceState::Offline)
            .count(),
        1
    );
    // The failed save still refreshed the change it applies in memory.
    assert!(attempts
        .lock()
        .unwrap()
        .contains(&(charlie.to_hex(), PresenceState::Online)));
    attempts.lock().unwrap().clear();
    let signal = hub.signal.lock().await.clone().unwrap();
    hub.refresh_presence_with(signal).await.unwrap();
    assert_eq!(
        attempts.lock().unwrap().as_slice(),
        &[(charlie.to_hex(), PresenceState::Online)]
    );
    hub.presence.lock().unwrap().fail_save = false;
    hub.presence_set(false, vec![charlie.to_hex()])
        .await
        .unwrap();
    assert!(hub.presence_get().await.unwrap().settings_error.is_none());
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
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("presence LocalRelay test needs loopback sockets");
    let relay = LocalRelay::builder()
        .port(listener.local_addr().unwrap().port())
        .write_policy(policy)
        .build();
    drop(listener);
    relay.run().await.unwrap();
    relay
}

#[tokio::test]
async fn presence_rejected_offline_returns_public_failures_for_disable_and_unpick() {
    for enabled in [false, true] {
        let policy = PresencePolicy::default();
        let relay = policy_relay(policy.clone()).await;
        let dir = TestDir::new();
        let key = Keys::generate().public_key();
        let hub = SocialHub::from_loaded(
            dir.config(relay.url().await.as_str()),
            LoadedIdentity::Local(Keys::generate()),
            Arc::new(Packages::default()),
        );
        hub.social_follow(key.to_hex(), None).await.unwrap();
        assert!(hub
            .presence_set(true, vec![key.to_hex()])
            .await
            .unwrap()
            .status_error
            .is_none());
        policy.reject.store(true, Ordering::SeqCst);
        let result = hub.presence_set(enabled, vec![]).await.unwrap();
        assert_eq!(result.presence.enabled, enabled);
        assert!(result.presence.shared.is_empty());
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
                enabled,
                shared: vec![]
            }
        );
        let InvokeBody::Json(value) =
            InvokeBody::Json(result.body().unwrap().deserialize().unwrap())
        else {
            panic!("JSON");
        };
        assert_eq!(value.as_object().unwrap().len(), 3);
        assert_eq!(value["presence"]["enabled"], enabled);
        assert_eq!(value["offlineUndelivered"][0]["pubkey"], key.to_hex());
        assert_eq!(
            value["offlineUndelivered"][0]["npub"],
            nosblox_social::npub(&key)
        );
        assert_eq!(value["offlineUndelivered"][0].as_object().unwrap().len(), 2);
        let repeated = hub.presence_set(enabled, vec![]).await.unwrap();
        assert!(repeated.offline_undelivered.is_empty());
        assert_eq!(policy.attempted.lock().unwrap().len(), 2);
        assert!(!dir.0.join("presence-outbound").exists());
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn presence_rejected_offline_unfollow_returns_failures_and_revokes_once() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let dir = TestDir::new();
    let friend = Keys::generate().public_key();
    let hub = SocialHub::from_loaded(
        dir.config(relay.url().await.as_str()),
        LoadedIdentity::Local(Keys::generate()),
        Arc::new(Packages::default()),
    );
    hub.social_follow(friend.to_hex(), None).await.unwrap();
    hub.presence_set(true, vec![friend.to_hex()]).await.unwrap();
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
    assert!(hub.presence_get().await.unwrap().shared.is_empty());
    assert!(PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
        .unwrap()
        .shared
        .is_empty());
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
    for enabled in [false, true] {
        for accepted in [false, true] {
            let dir = TestDir::new();
            let owner = Keys::generate();
            let friend = Keys::generate().public_key();
            let mut stored = nosblox_social::snapshot::StoredSocial::empty(&owner.public_key());
            stored.contacts_event = Some(
                EventBuilder::new(Kind::ContactList, "")
                    .tags([Tag::public_key(friend)])
                    .finalize(&owner)
                    .unwrap(),
            );
            nosblox_social::snapshot::SnapshotStore::new(&dir.0)
                .save(&stored)
                .unwrap();
            let mut config = dir.config("ws://127.0.0.1:9");
            config.timeout = Duration::from_millis(100);
            let hub = SocialHub::from_loaded(
                config,
                LoadedIdentity::Local(owner),
                Arc::new(Packages::default()),
            );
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
            hub.presence_set(true, vec![friend.to_hex()]).await.unwrap();
            let result = hub.presence_set(enabled, vec![]).await.unwrap();
            assert_eq!(result.presence.enabled, enabled);
            assert!(result.presence.shared.is_empty());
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
                    enabled,
                    shared: vec![]
                }
            );
            hub.presence_set(enabled, vec![]).await.unwrap();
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
    let packages = Arc::new(Packages::default());
    let a = SocialHub::from_loaded(
        config,
        LoadedIdentity::Local(owner.clone()),
        packages.clone(),
    );
    let b = SocialHub::from_loaded(
        db.config(&url),
        LoadedIdentity::Local(reachable.clone()),
        Arc::new(Packages::default()),
    );
    a.social_follow(stalled.public_key().to_hex(), None)
        .await
        .unwrap();
    a.social_follow(reachable.public_key().to_hex(), None)
        .await
        .unwrap();
    b.social_follow(owner.public_key().to_hex(), None)
        .await
        .unwrap();
    b.presence_set(true, vec![]).await.unwrap();
    let shared = vec![
        stalled.public_key().to_hex(),
        reachable.public_key().to_hex(),
    ];
    a.presence_set(true, shared.clone()).await.unwrap();
    let npub = nosblox_social::npub(&owner.public_key());
    sees(&b, &npub, ContactPresenceState::Online).await;
    // Refresh status must also be independent. Let the receive rate limit pass.
    tokio::time::sleep(Duration::from_secs(11)).await;
    policy.stall.store(true, Ordering::SeqCst);
    packages.0.store(true, Ordering::SeqCst);
    let hub = a.clone();
    let refresh = tauri::async_runtime::spawn(async move {
        let _mutation = hub.identity_mutation.lock().await;
        let signal = hub.signal.lock().await.clone().unwrap();
        hub.refresh_presence_with(signal).await
    });
    // The stalled send times out (2 s) and retires its sender; a fresh sender
    // then reaches the second friend in the same refresh.
    // 20 s, not 8: under full-suite load on both machines 8 s was too short.
    sees_within(
        &b,
        &npub,
        ContactPresenceState::Playing,
        Duration::from_secs(20),
    )
    .await;
    assert!(refresh
        .await
        .unwrap()
        .unwrap_err()
        .starts_with("PRESENCE_DELIVERY:"));
    let hub = a.clone();
    let disable = tauri::async_runtime::spawn(async move { hub.presence_set(false, shared).await });
    sees_within(
        &b,
        &npub,
        ContactPresenceState::Offline,
        Duration::from_secs(20),
    )
    .await;
    let result = disable.await.unwrap().unwrap();
    assert!(!result.presence.enabled);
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

#[tokio::test]
async fn presence_synced_unfollow_delivers_offline_before_pruning_even_when_save_fails() {
    let policy = PresencePolicy::default();
    let relay = policy_relay(policy.clone()).await;
    let url = relay.url().await.to_string();
    let dir = TestDir::new();
    let friend_dir = TestDir::new();
    let owner = Keys::generate();
    let bob_keys = Keys::generate();
    let bob = bob_keys.public_key();
    let packages = Arc::new(Packages::default());
    packages.0.store(true, Ordering::SeqCst);
    let hub = SocialHub::from_loaded(
        dir.config(&url),
        LoadedIdentity::Local(owner.clone()),
        packages.clone(),
    );
    let friend = SocialHub::from_loaded(
        friend_dir.config(&url),
        LoadedIdentity::Local(bob_keys),
        Arc::new(Packages::default()),
    );
    hub.social_follow(bob.to_hex(), None).await.unwrap();
    friend
        .social_follow(owner.public_key().to_hex(), None)
        .await
        .unwrap();
    friend.presence_set(true, vec![]).await.unwrap();
    hub.presence_set(true, vec![bob.to_hex()]).await.unwrap();
    let owner_npub = nosblox_social::npub(&owner.public_key());
    sees(&friend, &owner_npub, ContactPresenceState::Playing).await;
    let publisher = nostr_sdk::client::Client::default();
    publisher.add_relay(&url).await.unwrap();
    publisher.connect().await;
    let remove = EventBuilder::new(Kind::ContactList, "")
        .custom_created_at(Timestamp::from_secs(nosblox_social::util::unix_now() + 2))
        .finalize(&owner)
        .unwrap();
    publisher.send_event(&remove).await.unwrap();
    hub.presence.lock().unwrap().fail_save = true;
    // The sync applied, so it reports success; the save error is settingsError.
    hub.social_sync().await.unwrap();
    sees(&friend, &owner_npub, ContactPresenceState::Offline).await;
    assert_eq!(
        policy.attempted.lock().unwrap().as_slice(),
        &[bob.to_hex(), bob.to_hex()]
    );
    assert!(hub.presence_snapshot().await.unwrap().contacts.is_empty());
    assert!(hub.presence.lock().unwrap().settings.shared.is_empty());
    assert!(hub
        .presence_get()
        .await
        .unwrap()
        .settings_error
        .unwrap()
        .starts_with("IO:"));
    policy.attempted.lock().unwrap().clear();
    packages.0.store(true, Ordering::SeqCst);
    let signal = hub.signal.lock().await.clone().unwrap();
    hub.refresh_presence_with(signal).await.unwrap();
    assert!(policy.attempted.lock().unwrap().is_empty());
    hub.presence.lock().unwrap().fail_save = false;
    // Following Bob again does not restore the revoked selection, even though
    // the on-disk file still contained it before this successful change.
    hub.social_follow(bob.to_hex(), None).await.unwrap();
    assert!(PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
        .unwrap()
        .shared
        .is_empty());
    assert!(hub.presence_get().await.unwrap().shared.is_empty());
    assert!(policy.attempted.lock().unwrap().is_empty());
    // Unfollowing a picked friend also reports the unfollow, not the save error.
    hub.presence_set(true, vec![bob.to_hex()]).await.unwrap();
    hub.presence.lock().unwrap().fail_save = true;
    hub.social_unfollow(bob.to_hex()).await.unwrap();
    assert!(hub.presence_snapshot().await.unwrap().contacts.is_empty());
    assert!(hub
        .presence_get()
        .await
        .unwrap()
        .settings_error
        .unwrap()
        .starts_with("IO:"));
    hub.shutdown().await;
    friend.shutdown().await;
    publisher.shutdown().await;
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
    assert!(hub
        .presence_set(true, vec![])
        .await
        .unwrap()
        .status_error
        .is_some());
    assert!(
        PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .enabled
    );
    assert!(hub.presence_get().await.unwrap().enabled);
    assert!(hub.presence.lock().unwrap().task.is_some());
    let disabled = hub.presence_set(false, vec![]).await.unwrap();
    assert!(!disabled.presence.enabled && !disabled.presence.live);
    assert!(hub.presence.lock().unwrap().task.is_none());
    assert!(
        !PresenceSettings::load(&dir.0.join(SETTINGS_FILE))
            .unwrap()
            .enabled
    );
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
    let deadline = std::time::Instant::now() + within;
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

// No relay URLs: these tests never open a socket. Only status I/O is injected.
async fn hublock_hub(
    dir: &TestDir,
    count: usize,
    timeout: Duration,
    packages: Arc<dyn PackageLookup>,
) -> (Arc<SocialHub>, Vec<String>) {
    let owner = Keys::generate();
    let mut keys: Vec<_> = (0..count)
        .map(|_| Keys::generate().public_key().to_hex())
        .collect();
    keys.sort();
    let mut stored = nosblox_social::snapshot::StoredSocial::empty(&owner.public_key());
    stored.contacts_event = Some(
        EventBuilder::new(Kind::ContactList, "")
            .tags(
                keys.iter()
                    .map(|key| Tag::public_key(nosblox_social::parse_public_key(key).unwrap())),
            )
            .finalize(&owner)
            .unwrap(),
    );
    nosblox_social::snapshot::SnapshotStore::new(&dir.0)
        .save(&stored)
        .unwrap();
    let mut config = dir.config("unused");
    config.default_relays.clear();
    config.timeout = timeout;
    let hub = SocialHub::from_loaded(config, LoadedIdentity::Local(owner), packages);
    hub.presence_get().await.unwrap();
    hub.presence.lock().unwrap().start = Some(Arc::new(|| Box::pin(async { Ok(()) })));
    hub.presence.lock().unwrap().send = Some(Arc::new(|key, _| {
        Box::pin(async move { Ok(accepted(&key)) })
    }));
    hub.presence_set(true, keys.clone()).await.unwrap();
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
        },
        data: dir.0.join("data"),
        bounds: crate::ports::Bounds::default(),
    }
}

async fn hublock_other_commands(hub: &Arc<SocialHub>, ports: crate::ports::Ports) {
    tokio::time::timeout(Duration::from_secs(2), async {
        hub.invites_get().await.unwrap();
        assert_eq!(hub.sync_port_invites().await, 0);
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
        "disable",
        "unpick",
        "unfollow",
        "unfollow-idle",
        "unpick-save-failure",
    ] {
        let dir = TestDir::new();
        let ports = hublock_ports(&dir);
        let (hub, keys) = hublock_hub(
            &dir,
            3,
            Duration::from_secs(10),
            Arc::new(Packages::default()),
        )
        .await;
        if action == "unfollow-idle" {
            hub.stop_presence_task();
        }
        if action == "unpick-save-failure" {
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
                    "disable" => {
                        hub.presence_set(false, keys).await.unwrap();
                    }
                    "unpick" => {
                        hub.presence_set(true, keys[1..].to_vec()).await.unwrap();
                    }
                    "unpick-save-failure" => {
                        assert!(hub
                            .presence_set(true, keys[2..].to_vec())
                            .await
                            .unwrap_err()
                            .starts_with("IO:"));
                    }
                    _ => {
                        let _ = hub.social_unfollow(keys[0].clone()).await;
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
        assert!(
            !hub.presence
                .lock()
                .unwrap()
                .settings
                .shared
                .contains(&keys[0])
                || action == "disable"
        );
        gate.release.store(true, Ordering::SeqCst);
        task.await.unwrap();
        if action == "unfollow-idle" {
            assert!(hub.presence.lock().unwrap().task.is_some());
        }
        let expected = match action {
            "disable" => keys.clone(),
            "unpick-save-failure" => keys[..2].to_vec(),
            _ => keys[..1].to_vec(),
        };
        assert_eq!(*sent.lock().unwrap(), expected, "{action}");
        hub.presence.lock().unwrap().send = None;
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn hublock_removed_friends_keep_old_admission_but_use_current_relays() {
    let dir = TestDir::new();
    let (hub, _) = hublock_hub(
        &dir,
        0,
        Duration::from_millis(200),
        Arc::new(Packages::default()),
    )
    .await;
    let key = Keys::generate().public_key();
    let service = hub.running_service().await.unwrap();
    let mut previous = service.snapshot().await;
    previous.contacts.push(nosblox_social::Contact {
        pubkey: key.to_hex(),
        npub: nosblox_social::npub(&key),
        petname: None,
        relay_hint: None,
        profile: None,
    });
    previous.relays = vec![RelayEntry {
        private: true,
        plaintext_confirmed: true,
        ..RelayEntry::public("wss://retired.invalid", true, true)
    }];
    hub.presence.lock().unwrap().settings.shared = vec![key.to_hex()];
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
        hub.refresh_signal(&service, &previous, vec![])
            .await
            .unwrap()
    };
    assert!(
        batch.snapshot.relays.is_empty(),
        "retired private relay survived the social change"
    );
    assert_eq!(batch.snapshot.contacts[0].pubkey, key.to_hex());
    assert!(hub.presence.lock().unwrap().settings.shared.is_empty());
    assert!(hub.deliver_offline(Some(batch)).await.is_empty());
    assert_eq!(*sent.lock().unwrap(), vec![key.to_hex()]);
    hub.shutdown().await;
}

struct HublockPlaying(Arc<HublockGate>);
impl PackageLookup for HublockPlaying {
    fn package<'a>(&'a self, _: &'a str) -> Lookup<'a, InstalledPackage> {
        Box::pin(async { unreachable!() })
    }
    fn installed<'a>(&'a self, _: &'a str) -> Lookup<'a, Option<InstalledPackage>> {
        Box::pin(async { unreachable!() })
    }
    fn playing(&self) -> Lookup<'_, Option<(String, String)>> {
        let gate = self.0.clone();
        Box::pin(async move {
            gate.wait().await;
            Ok(None)
        })
    }
}

#[tokio::test]
async fn hublock_start_and_playing_lookup_leave_commands_free() {
    for phase in ["start", "playing"] {
        let dir = TestDir::new();
        let ports = hublock_ports(&dir);
        let gate = Arc::new(HublockGate::default());
        gate.release.store(true, Ordering::SeqCst);
        let packages: Arc<dyn PackageLookup> = if phase == "playing" {
            Arc::new(HublockPlaying(gate.clone()))
        } else {
            Arc::new(Packages::default())
        };
        let (hub, _) = hublock_hub(&dir, 1, Duration::from_secs(10), packages).await;
        gate.entered.store(false, Ordering::SeqCst);
        gate.finished.store(false, Ordering::SeqCst);
        gate.release.store(false, Ordering::SeqCst);
        if phase == "start" {
            let hold = gate.clone();
            hub.presence.lock().unwrap().start = Some(Arc::new(move || {
                let hold = hold.clone();
                Box::pin(async move {
                    hold.wait().await;
                    Ok(())
                })
            }));
        }
        hub.refresh_presence_now().await.unwrap();
        until("prepare work started", || {
            gate.entered.load(Ordering::SeqCst)
        })
        .await;
        hublock_other_commands(&hub, ports).await;
        assert!(
            !gate.finished.load(Ordering::SeqCst),
            "{phase} finished before the commands"
        );
        gate.release.store(true, Ordering::SeqCst);
        // Drain before removing the fixture directory.
        drop(hub.presence_send.lock().await);
        hub.shutdown().await;
    }
}

#[tokio::test]
async fn hublock_social_changes_drop_inflight_work_and_reject_old_batches() {
    for phase in ["offline", "start", "playing"] {
        let dir = TestDir::new();
        let gate = Arc::new(HublockGate::default());
        gate.release.store(true, Ordering::SeqCst);
        let packages: Arc<dyn PackageLookup> = if phase == "playing" {
            Arc::new(HublockPlaying(gate.clone()))
        } else {
            Arc::new(Packages::default())
        };
        let (hub, keys) = hublock_hub(&dir, 3, Duration::from_secs(10), packages).await;
        let old = hub
            .prepare_offline_locked(keys.clone(), hub.presence_snapshot().await.unwrap())
            .await;
        gate.entered.store(false, Ordering::SeqCst);
        gate.finished.store(false, Ordering::SeqCst);
        gate.dropped.store(false, Ordering::SeqCst);
        gate.release.store(false, Ordering::SeqCst);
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
            let (hub, keys) = (hub.clone(), keys.clone());
            drop(tokio::spawn(async move {
                hub.presence_set(false, keys).await.unwrap();
            }));
        } else {
            if phase == "start" {
                hub.presence.lock().unwrap().start = Some(Arc::new(move || {
                    let hold = hold.clone();
                    Box::pin(async move {
                        hold.wait().await;
                        Ok(())
                    })
                }));
            }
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
        let (hub, keys) = hublock_hub(
            &dir,
            3,
            Duration::from_millis(250),
            Arc::new(Packages::default()),
        )
        .await;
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
    let (hub, _) = hublock_hub(
        &dir,
        0,
        Duration::from_millis(40),
        Arc::new(Packages::default()),
    )
    .await;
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
