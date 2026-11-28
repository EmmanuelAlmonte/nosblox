//! S8.1 follow-up (2026-11-19, spec S7.2a): sign-in for signaling and presence,
//! a cancelled sign-in, the answers-per-connection cap, and a relay that becomes
//! the player's own.
//!
//! Every relay here is `Mini`: a scripted relay on a loopback socket, so a test
//! decides what the relay answers and sees each connection's URL (Host header
//! and path) next to every AUTH answer it got. One `Mini` serves any path, so
//! `ws://127.0.0.1:<port>/own`, `/own/`, `/Own` and `/own2` are four different
//! relay URLs that reach the same server. No public network is used.

use futures::{SinkExt, StreamExt};
use nosblox_social::signal::{PresenceState, SignalMessage, seal};
use nosblox_social::snapshot::{SnapshotStore, StoredSocial};
use nosblox_social::{
    ContactPresenceState, ErrorCode, LoadedIdentity, RelayAuthReport, RelayEntry, RelayFailure,
    SignalConfig, SignalService, SocialConfig, SocialService,
};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::filter::{Filter, MatchEventOptions};
use nostr::key::{Keys, PublicKey};
use nostr::message::{ClientMessage, SubscriptionId};
use nostr::nips::nip42;
use nostr::types::RelayUrl;
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::{JoinHandle, JoinSet};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

// Generous: this PC runs other agents' socket tests at the same time.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Long enough for a request that should not be made to show up at a relay on
/// this PC before a count is called exact.
const SETTLE: Duration = Duration::from_millis(400);
const REQUIRED: &str = "RELAY_AUTH_REQUIRED: This relay requires sign-in.";
const REFUSED: &str =
    "RELAY_AUTH_REFUSED: nosblox signed in to this relay; it did not accept the sign-in.";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-auth-followup-{}-{}-{}",
            std::process::id(),
            nosblox_social::signal::new_id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// What a `Mini` relay asks of its clients.
#[derive(Clone, Copy, Default)]
struct Rules {
    /// REQ is refused with `auth-required` until the connection signed in.
    auth_reads: bool,
    /// EVENT is refused with `auth-required` until the connection signed in.
    auth_writes: bool,
    /// A challenge is sent as soon as a connection opens.
    challenge_on_connect: bool,
    /// The first AUTH answers on each connection get no reply at all.
    silent_answers: usize,
    /// AUTH is answered OK true, yet every request is refused again with a new
    /// challenge: the relay never lets the connection in.
    never_satisfied: bool,
    /// The relay waits this long before it answers a REQ, like a distant relay.
    read_delay: Duration,
    /// With `auth_reads`: the first refusals on each connection come with no
    /// challenge at all, so the client has nothing it could answer yet.
    unchallenged_refusals: usize,
}

/// One connection, as the relay saw it.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// The relay URL the client used: scheme, Host header and path.
    url: String,
    /// AUTH events the client sent on this connection.
    answers: Vec<Event>,
    /// Filters of the REQs received, in order.
    requests: Vec<Filter>,
    /// Events the client published, accepted or not.
    published: Vec<Event>,
}

struct Live {
    connection: usize,
    id: SubscriptionId,
    filters: Vec<Filter>,
    out: mpsc::UnboundedSender<String>,
}

#[derive(Default)]
struct Shared {
    connections: Vec<Seen>,
    stored: Vec<Event>,
    live: Vec<Live>,
}

struct Mini {
    port: u16,
    shared: Arc<Mutex<Shared>>,
    task: JoinHandle<()>,
}

impl Mini {
    async fn start(rules: Rules) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let task = tokio::spawn(serve(listener, rules, shared.clone()));
        Self { port, shared, task }
    }

    /// A relay that needs sign-in to read and to write, and says so on connect.
    async fn strict() -> Self {
        Self::start(Rules {
            auth_reads: true,
            auth_writes: true,
            challenge_on_connect: true,
            ..Rules::default()
        })
        .await
    }

    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    /// Another relay URL on the same server: a path, starting with `/`.
    fn at(&self, path: &str) -> String {
        format!("ws://127.0.0.1:{}{path}", self.port)
    }

    /// The same server under its other loopback name.
    fn localhost(&self) -> String {
        format!("ws://localhost:{}", self.port)
    }

    /// The `localhost` spelling of `path`, and whether this build may contact it.
    /// A regtest lab build (cargo feature `zap-lab`, spec 3.15) refuses every
    /// relay that is not the literal `127.0.0.1`, so there it is never dialled.
    fn localhost_at(&self, path: &str) -> (String, bool) {
        (
            format!("{}{path}", self.localhost()),
            !cfg!(feature = "zap-lab"),
        )
    }

    fn seen(&self) -> Vec<Seen> {
        self.shared.lock().unwrap().connections.clone()
    }

    /// Every AUTH answer the relay got, with the URL of its connection.
    fn answers(&self) -> Vec<(String, Event)> {
        self.seen()
            .into_iter()
            .flat_map(|seen| {
                let url = seen.url;
                seen.answers
                    .into_iter()
                    .map(move |event| (url.clone(), event))
            })
            .collect()
    }

    fn answers_at(&self, url: &str) -> usize {
        self.answers().iter().filter(|(at, _)| at == url).count()
    }

    fn connections_at(&self, url: &str) -> usize {
        self.seen().iter().filter(|seen| seen.url == url).count()
    }

    fn published(&self) -> Vec<(String, Event)> {
        self.seen()
            .into_iter()
            .flat_map(|seen| {
                let url = seen.url;
                seen.published
                    .into_iter()
                    .map(move |event| (url.clone(), event))
            })
            .collect()
    }

    fn store(&self, event: Event) {
        self.shared.lock().unwrap().stored.push(event);
    }

    /// Sends `event` to every live subscription whose filter matches it, as a
    /// relay does when someone publishes. Returns how many got it.
    fn deliver(&self, event: &Event) -> usize {
        let shared = self.shared.lock().unwrap();
        shared
            .live
            .iter()
            .filter(|live| {
                live.filters
                    .iter()
                    .any(|filter| filter.match_event(event, MatchEventOptions::new()))
            })
            .filter(|live| {
                live.out
                    .send(json!(["EVENT", live.id.to_string(), event]).to_string())
                    .is_ok()
            })
            .count()
    }

    /// No connection ever both carried an AUTH answer and saw a published
    /// event: the relay cannot prove who published what.
    fn no_signed_in_publisher(&self) -> bool {
        self.seen()
            .iter()
            .all(|seen| seen.answers.is_empty() || seen.published.is_empty())
    }
}

impl Drop for Mini {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(listener: TcpListener, rules: Rules, shared: Arc<Mutex<Shared>>) {
    let mut sessions = JoinSet::new();
    while let Ok((socket, _)) = listener.accept().await {
        sessions.spawn(session(socket, rules, shared.clone()));
    }
}

async fn session(socket: TcpStream, rules: Rules, shared: Arc<Mutex<Shared>>) {
    let target = Arc::new(Mutex::new(String::new()));
    let seen_target = target.clone();
    // Tungstenite fixes this callback's error to a full HTTP response.
    #[allow(clippy::result_large_err)]
    let callback =
        move |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            let host = request
                .headers()
                .get("host")
                .and_then(|host| host.to_str().ok())
                .unwrap_or_default();
            let path = request.uri().path();
            let path = if path == "/" { "" } else { path };
            *seen_target.lock().unwrap() = format!("ws://{host}{path}");
            Ok(response)
        };
    let Ok(socket) = tokio_tungstenite::accept_hdr_async(socket, callback).await else {
        return;
    };
    let url = target.lock().unwrap().clone();
    let relay_url = RelayUrl::parse(&url).ok();
    let (mut to_client, mut from_client) = socket.split();
    let (out, mut queued) = mpsc::unbounded_channel::<String>();
    let index = {
        let mut shared = shared.lock().unwrap();
        shared.connections.push(Seen {
            url,
            ..Seen::default()
        });
        shared.connections.len() - 1
    };
    let mut challenges = 0;
    let mut challenge: Option<String> = None;
    let mut signed_in = false;
    let mut refused_reads = 0;
    let mut ask = |out: &mpsc::UnboundedSender<String>| {
        challenges += 1;
        let challenge = format!("mini-{index}-{challenges}");
        let _ = out.send(json!(["AUTH", challenge]).to_string());
        challenge
    };
    if rules.challenge_on_connect {
        challenge = Some(ask(&out));
    }
    loop {
        tokio::select! {
            text = queued.recv() => {
                let Some(text) = text else { break };
                if to_client.send(WsMessage::Text(text.into())).await.is_err() {
                    break;
                }
            }
            message = from_client.next() => {
                let Some(Ok(message)) = message else { break };
                let WsMessage::Text(text) = message else { continue };
                let Ok(message) = ClientMessage::from_json(text.as_str()) else { continue };
                match message {
                    ClientMessage::Req { subscription_id, filters } => {
                        let filters: Vec<Filter> = filters.into_iter().map(|f| f.into_owned()).collect();
                        let id = subscription_id.into_owned();
                        tokio::time::sleep(rules.read_delay).await;
                        let mut shared = shared.lock().unwrap();
                        shared.connections[index].requests.extend(filters.iter().cloned());
                        if rules.auth_reads && !signed_in {
                            if refused_reads >= rules.unchallenged_refusals {
                                challenge = Some(ask(&out));
                            }
                            refused_reads += 1;
                            let _ = out.send(json!(["CLOSED", id.to_string(), "auth-required: sign in to read"]).to_string());
                            continue;
                        }
                        for event in &shared.stored {
                            if filters.iter().any(|f| f.match_event(event, MatchEventOptions::new())) {
                                let _ = out.send(json!(["EVENT", id.to_string(), event]).to_string());
                            }
                        }
                        let _ = out.send(json!(["EOSE", id.to_string()]).to_string());
                        shared.live.retain(|live| live.connection != index || live.id != id);
                        shared.live.push(Live { connection: index, id, filters, out: out.clone() });
                    }
                    ClientMessage::Event(event) => {
                        let event = event.into_owned();
                        let mut shared = shared.lock().unwrap();
                        shared.connections[index].published.push(event.clone());
                        if rules.auth_writes && !signed_in {
                            challenge = Some(ask(&out));
                            let _ = out.send(json!(["OK", event.id.to_hex(), false, "auth-required: sign in to write"]).to_string());
                            continue;
                        }
                        for live in &shared.live {
                            if live.filters.iter().any(|f| f.match_event(&event, MatchEventOptions::new())) {
                                let _ = live.out.send(json!(["EVENT", live.id.to_string(), event]).to_string());
                            }
                        }
                        let _ = out.send(json!(["OK", event.id.to_hex(), true, ""]).to_string());
                        if !event.kind.is_ephemeral() {
                            shared.stored.push(event);
                        }
                    }
                    ClientMessage::Auth(event) => {
                        let event = event.into_owned();
                        let answers = {
                            let mut shared = shared.lock().unwrap();
                            shared.connections[index].answers.push(event.clone());
                            shared.connections[index].answers.len()
                        };
                        if answers <= rules.silent_answers {
                            continue;
                        }
                        let valid = event.verify().is_ok()
                            && relay_url.as_ref().zip(challenge.as_deref()).is_some_and(
                                |(url, challenge)| nip42::is_valid_auth_event(&event, url, challenge),
                            );
                        signed_in = valid && !rules.never_satisfied;
                        let reason = if valid { "" } else { "invalid: wrong relay or challenge" };
                        let _ = out.send(json!(["OK", event.id.to_hex(), valid, reason]).to_string());
                    }
                    ClientMessage::Close(id) => {
                        let id = id.into_owned();
                        shared.lock().unwrap().live.retain(|live| live.connection != index || live.id != id);
                    }
                    _ => {}
                }
            }
        }
    }
    shared
        .lock()
        .unwrap()
        .live
        .retain(|live| live.connection != index);
}

fn social_config(dir: &TempDir, defaults: Vec<RelayEntry>, discovery: Vec<String>) -> SocialConfig {
    SocialConfig {
        data_dir: dir.0.clone(),
        default_relays: defaults,
        discovery_relays: discovery,
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        signer_timeout: Duration::from_secs(3),
    }
}

fn signal_config(dir: &TempDir, discovery: Vec<String>) -> SignalConfig {
    SignalConfig {
        data_dir: dir.0.clone(),
        timeout: TIMEOUT,
        allow_loopback_ws: true,
        discovery_relays: discovery,
    }
}

fn save_own_list(dir: &TempDir, owner: &PublicKey, relays: Vec<RelayEntry>) {
    let mut state = StoredSocial::empty(owner);
    state.local_relays = Some(relays);
    SnapshotStore::new(&dir.0).save(&state).unwrap();
}

fn public(url: &str) -> RelayEntry {
    RelayEntry::public(url, true, true)
}

fn private(url: &str) -> RelayEntry {
    RelayEntry {
        private: true,
        ..public(url)
    }
}

fn inbox_list(recipient: &Keys, urls: &[String]) -> Event {
    EventBuilder::new(Kind::InboxRelays, "")
        .tags(
            urls.iter()
                .map(|url| Tag::parse(["relay", url.as_str()]).unwrap()),
        )
        .finalize(recipient)
        .unwrap()
}

fn invite(sender: &Keys, recipient: &Keys, id: &str) -> Event {
    let now = nosblox_social::util::unix_now();
    let message = SignalMessage::Invite {
        v: 1,
        id: id.into(),
        sent_at: now,
        expires_at: now + 3600,
        invite_id: id.into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: None,
        note: None,
    };
    seal(sender, &recipient.public_key(), &message).unwrap()
}

fn failure<'a>(failures: &'a [RelayFailure], url: &str) -> &'a str {
    &failures
        .iter()
        .find(|failure| failure.url == url)
        .unwrap_or_else(|| panic!("no failure for {url} in {failures:?}"))
        .error
}

fn report<'a>(reports: &'a [RelayAuthReport], url: &str) -> &'a RelayAuthReport {
    reports
        .iter()
        .find(|report| report.url == url)
        .unwrap_or_else(|| panic!("no AUTH report for {url}"))
}

async fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    tokio::time::timeout(TIMEOUT * 2, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("not reached in time: {what}"));
}

/// A5. The relay never replies to the first sign-in, and the caller gives up
/// on the whole sync while that sign-in waits (the desktop bounds its commands
/// the same way). The connection stays open. The relay then asks again with a
/// new challenge: the client must answer that one. Before the fix the cancelled
/// answer stayed "awaited" on the connection, so every later sign-in there was
/// declined without an AUTH being written.
#[tokio::test]
async fn a_cancelled_sign_in_does_not_block_the_next_one_on_that_connection() {
    let owner = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        silent_answers: 1,
        ..Rules::default()
    })
    .await;
    let dir = TempDir::new();
    save_own_list(&dir, &owner.public_key(), vec![public(&relay.url())]);
    let service = SocialService::start(
        social_config(&dir, vec![], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    {
        let sync = service.sync();
        tokio::pin!(sync);
        tokio::select! {
            result = &mut sync => panic!("the first sync should still be waiting: {result:?}"),
            () = wait_until("the first answer is written", || relay.answers().len() == 1) => {}
        }
        // The sync future is dropped here, mid-wait.
    }
    let second = service.sync().await;
    let seen = relay.seen();
    assert_eq!(seen.len(), 1, "the test needs one connection: {seen:?}");
    assert_eq!(
        relay.answers().len(),
        2,
        "the new challenge was not answered: {second:?}"
    );
    assert_eq!(second.unwrap().answered, vec![relay.url()]);
    // Each answer is for its own challenge, in order.
    let challenges: Vec<_> = relay
        .answers()
        .iter()
        .map(|(_, event)| event.tags.challenge().unwrap().to_owned())
        .collect();
    assert_eq!(challenges, ["mini-0-1", "mini-0-2"]);
    // The cancelled answer is on record as not accepted.
    let reports = service.relay_auth();
    let report = report(&reports, &relay.url());
    assert_eq!((report.sent, report.accepted, report.refused), (2, 1, 1));
    service.shutdown().await;
}

/// A5, the timeout case: a relay that never replies to a sign-in is reported
/// as refusing it (the key was sent), for that relay, before the request's own
/// timeout would have reported only "no answer".
#[tokio::test]
async fn a_sign_in_without_a_reply_is_reported_as_refused() {
    let owner = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        silent_answers: usize::MAX,
        // Like any relay that is not on this PC: the sign-in starts some time
        // after the request did.
        read_delay: Duration::from_millis(100),
        ..Rules::default()
    })
    .await;
    let dir = TempDir::new();
    save_own_list(&dir, &owner.public_key(), vec![public(&relay.url())]);
    let mut config = social_config(&dir, vec![], vec![]);
    config.timeout = Duration::from_secs(2);
    let service = SocialService::start(config, LoadedIdentity::Local(owner.clone()))
        .await
        .unwrap();
    let error = service.sync().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayAuthRequired, "{error}");
    let reports = service.relay_auth();
    let report = report(&reports, &relay.url());
    assert_eq!((report.sent, report.accepted, report.refused), (1, 0, 1));
    service.shutdown().await;
}

fn presence_wrap(sender: &Keys, recipient: &Keys, state: PresenceState) -> Event {
    let now = nosblox_social::util::unix_now();
    let message = SignalMessage::Presence {
        v: 1,
        id: nosblox_social::signal::new_id(),
        sent_at: now,
        expires_at: now + 300,
        state,
        package_id: None,
        package_title: None,
    };
    seal(sender, &recipient.public_key(), &message).unwrap()
}

/// Every answer `relay` got was made by `owner` for exactly `url`, on a
/// connection to `url`: no other URL on that server was signed in to.
fn only_answered_at(relay: &Mini, url: &str, owner: &Keys) {
    let expected = RelayUrl::parse(url).unwrap();
    for (at, event) in relay.answers() {
        assert_eq!(at, url, "AUTH was written to another relay URL");
        assert_eq!(event.pubkey, owner.public_key());
        let challenge = event.tags.challenge().unwrap().to_owned();
        assert!(nip42::is_valid_auth_event(&event, &expected, &challenge));
    }
}

/// A1/B2, reading. Signaling signs in for its inbox only on the URL that is in
/// the player's own list. The same server under other spellings is in use too,
/// as relays the player did not add, and so is a discovery relay: each asks
/// for sign-in, on connect and on every request, and none gets an answer.
#[tokio::test]
async fn signaling_inbox_signs_in_only_on_the_exact_own_relay_url() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let relay = Mini::strict().await;
    let own = relay.at("/own");
    let (host_spelling, dialled) = relay.localhost_at("/own");
    let mut others = vec![
        relay.at("/own/"),
        relay.at("/Own"),
        relay.at("/own2"),
        relay.at("/ow"),
        relay.url(),
    ];
    if dialled {
        others.push(host_spelling.clone());
    }
    let discovery = relay.at("/discovery");
    relay.store(invite(&peer, &owner, "11111111111111111111111111111111"));
    let mut relays = vec![public(&own)];
    relays.extend(others.iter().map(|url| public(url)));
    if !dialled {
        relays.push(public(&host_spelling));
    }
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![discovery.clone()]),
        LoadedIdentity::Local(owner.clone()),
        relays.clone(),
        // The own list in another spelling of the same URL: scheme case only.
        vec![own.replacen("ws://", "WS://", 1)],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert_eq!(inbox.answered, vec![own.clone()]);
    assert_eq!(inbox.accepted, 1);
    for other in &others {
        assert_eq!(failure(&inbox.failed, other), REQUIRED, "{other}");
        assert!(
            relay.connections_at(other) >= 1,
            "{other} was not contacted"
        );
    }
    if !dialled {
        // The lab build refuses the other host name before any socket opens.
        assert_ne!(failure(&inbox.failed, &host_spelling), REQUIRED);
        assert_eq!(relay.connections_at(&host_spelling), 0);
    }
    let reports = signal.relay_auth();
    assert!(report(&reports, &own).answerable);
    assert_eq!(report(&reports, &own).accepted, 1);
    for other in others.iter().chain([&discovery]) {
        assert!(!report(&reports, other).answerable, "{other}");
        assert_eq!(report(&reports, other).sent, 0, "{other}");
        assert!(report(&reports, other).challenges >= 1, "{other}");
    }

    // Naming one of the other spellings as own does not make it the same relay,
    // and it takes the role from the first URL.
    let slash = relay.at("/own/");
    signal
        .set_relays_with_own(relays, vec![slash.clone()])
        .await
        .unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert_eq!(inbox.answered, vec![slash.clone()]);
    assert_eq!(failure(&inbox.failed, &own), REQUIRED);
    signal.shutdown().await;

    // Every answer was made for the URL of the connection it was written on,
    // and only the two URLs that were own at the time got any.
    for (at, event) in relay.answers() {
        assert!(at == own || at == slash, "{at} got an answer");
        assert_eq!(event.pubkey, owner.public_key());
        let challenge = event.tags.challenge().unwrap().to_owned();
        assert!(nip42::is_valid_auth_event(
            &event,
            &RelayUrl::parse(&at).unwrap(),
            &challenge
        ));
    }
    assert_eq!(relay.answers_at(&own), 1);
    assert_eq!(relay.answers_at(&slash), 1);
    assert!(relay.connections_at(&discovery) >= 1);
}

/// A1/B2, sending. The friend's inbox list names the player's own relay (the
/// shared URL), three other spellings on the same server, and a relay only the
/// friend uses. Each needs sign-in to accept an event. The wrap is signed in
/// only on the player's private write relay; the shared URL gets it on a
/// second connection that never answers, although the reading connection to
/// that URL is signed in at that moment.
#[tokio::test]
async fn a_wrap_for_a_friend_is_signed_in_only_on_a_private_write_relay() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let shared = Mini::strict().await;
    let own = shared.at("/own");
    let spellings = [shared.at("/own/"), shared.at("/Own"), shared.at("/own2")];
    let friend_only = Mini::strict().await;
    let private_relay = Mini::strict().await;
    let lookup = Mini::start(Rules::default()).await;
    let mut inbox_urls = vec![own.clone(), friend_only.url()];
    inbox_urls.extend(spellings.iter().cloned());
    lookup.store(inbox_list(&peer, &inbox_urls));
    let relays = vec![public(&own), private(&private_relay.url())];
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![lookup.url()]),
        LoadedIdentity::Local(owner.clone()),
        relays,
        vec![own.clone()],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    // Reading signs in on both of the player's relays.
    let inbox = signal.sync_inbox().await.unwrap();
    // Scan order: private relays first.
    assert_eq!(inbox.answered, vec![private_relay.url(), own.clone()]);
    assert_eq!(shared.answers_at(&own), 1);
    assert_eq!(shared.connections_at(&own), 1);

    let (_, delivery) = signal
        .invite(
            &peer.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            3600,
        )
        .await
        .unwrap();
    assert_eq!(delivery.inbox_source, "nip17");
    assert_eq!(delivery.accepted_by, vec![private_relay.url()]);
    for refused in spellings.iter().chain([&own, &friend_only.url()]) {
        assert_eq!(
            failure(&delivery.rejected_by, refused),
            REQUIRED,
            "{refused}"
        );
    }

    // The shared URL: the wrap arrived on a second connection, and the signed-in
    // reading connection never saw it. No new answer was written anywhere there.
    assert_eq!(shared.connections_at(&own), 2);
    assert_eq!(shared.answers_at(&own), 1);
    assert!(shared.no_signed_in_publisher());
    let wraps_at_own: Vec<_> = shared
        .published()
        .into_iter()
        .filter(|(at, event)| *at == own && event.kind == Kind::GiftWrap)
        .collect();
    assert_eq!(
        wraps_at_own.len(),
        1,
        "the wrap was offered to the shared URL"
    );
    only_answered_at(&shared, &own, &owner);
    // The friend's own relay and the other spellings: asked, never answered.
    assert!(friend_only.answers().is_empty());
    assert_eq!(friend_only.published().len(), 1);
    for spelling in &spellings {
        assert_eq!(shared.answers_at(spelling), 0, "{spelling}");
        assert!(shared.connections_at(spelling) >= 1, "{spelling}");
    }
    // The private write relay is the one place a wrap travels signed in (D5).
    assert!(!private_relay.no_signed_in_publisher());
    only_answered_at(&private_relay, &private_relay.url(), &owner);
    let reports = signal.relay_auth();
    assert_eq!(report(&reports, &own).sent, 1);
    assert_eq!(
        report(&reports, &own)
            .recent
            .last()
            .and_then(|record| record.detail.as_deref()),
        Some("Messages to friends are sent without sign-in.")
    );
    // A relay only the friend uses asked for sign-in too: its report says why
    // it got none.
    assert_eq!(
        report(&reports, &friend_only.url())
            .recent
            .last()
            .and_then(|record| record.detail.as_deref()),
        Some("Not a relay you added.")
    );
    signal.shutdown().await;
}

/// A1/B2, the usual inbox relay: sign-in to read, none to write. The wrap is
/// accepted on the shared URL, still on a connection that never signed in. The
/// fallback (the friend has no relay list) follows the same rule on the
/// player's own public write relay.
#[tokio::test]
async fn a_shared_inbox_relay_takes_the_wrap_on_a_connection_that_never_signed_in() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let stranger = Keys::generate();
    let shared = Mini::start(Rules {
        auth_reads: true,
        challenge_on_connect: true,
        ..Rules::default()
    })
    .await;
    let lookup = Mini::start(Rules::default()).await;
    lookup.store(inbox_list(&peer, &[shared.url()]));
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![lookup.url()]),
        LoadedIdentity::Local(owner.clone()),
        vec![public(&shared.url())],
        vec![shared.url()],
        HashSet::from([peer.public_key(), stranger.public_key()]),
    )
    .await
    .unwrap();
    signal.sync_inbox().await.unwrap();
    assert_eq!(shared.answers().len(), 1);
    for (to, source) in [(&peer, "nip17"), (&stranger, "fallback")] {
        let sent = signal
            .send_presence(&[to.public_key()], PresenceState::Online, None, None)
            .await
            .unwrap();
        assert_eq!(sent.recipients[0].inbox_source, source);
        assert_eq!(sent.recipients[0].accepted_by, vec![shared.url()]);
    }
    assert_eq!(shared.published().len(), 2);
    assert!(shared.no_signed_in_publisher());
    assert_eq!(shared.answers().len(), 1, "sending wrote no new answer");
    // The reading connection is still the signed-in one: a second sync needs
    // no new sign-in and no new connection of its own.
    signal.sync_inbox().await.unwrap();
    assert_eq!(shared.answers().len(), 1);
    signal.shutdown().await;
    only_answered_at(&shared, &shared.url(), &owner);
}

/// A6/B4. Presence signs in on an own relay that closes the subscription with
/// `auth-required`, once on that connection, subscribes again and then
/// receives a friend's status there. Relays that are not own (other spellings
/// of the same server) are never answered and are reported one by one.
#[tokio::test]
async fn presence_signs_in_once_on_own_relays_and_reports_the_others() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        ..Rules::default()
    })
    .await;
    let own = relay.at("/own");
    let (host_spelling, dialled) = relay.localhost_at("/own");
    let mut others = vec![relay.at("/own/"), relay.at("/Own"), relay.at("/own2")];
    if dialled {
        others.push(host_spelling.clone());
    }
    let mut relays = vec![public(&own)];
    relays.extend(others.iter().map(|url| public(url)));
    if !dialled {
        relays.push(public(&host_spelling));
    }
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![]),
        LoadedIdentity::Local(owner.clone()),
        relays,
        vec![own.clone()],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    assert!(signal.presence_relays().is_empty(), "presence is off");
    signal.start_presence().await.unwrap();
    wait_until("the own relay carries presence again", || {
        relay.answers_at(&own) == 1
            && signal.presence_relays().iter().all(|entry| {
                entry.live == (entry.url == own) && (entry.live || entry.error.is_some())
            })
    })
    .await;
    let status = signal.presence_relays();
    assert_eq!(status.len(), 1 + others.len() + usize::from(!dialled));
    for entry in &status {
        if entry.url == own {
            assert_eq!((entry.live, entry.error.as_deref()), (true, None));
        } else if !dialled && entry.url == host_spelling {
            // Refused by the lab build before any socket opens.
            assert!(!entry.live);
            assert_ne!(entry.error.as_deref(), Some(REQUIRED));
        } else {
            assert_eq!(
                (entry.live, entry.error.as_deref()),
                (false, Some(REQUIRED)),
                "{}",
                entry.url
            );
        }
    }
    assert!(signal.presence_live());
    // The subscription made after the sign-in is the one that receives.
    wait_until("the friend's status arrives", || {
        relay.deliver(&presence_wrap(&peer, &owner, PresenceState::Online));
        signal
            .presence(nosblox_social::util::unix_now())
            .iter()
            .any(|entry| entry.state == ContactPresenceState::Online)
    })
    .await;
    // A refresh subscribes again on every read relay. The own connection is
    // signed in already; the others are asked again and still not answered.
    signal.start_presence().await.unwrap();
    wait_until("the refresh was refused by the other relays", || {
        others.iter().all(|other| {
            relay
                .seen()
                .iter()
                .any(|seen| seen.url == *other && seen.requests.len() >= 2)
        })
    })
    .await;
    // A relay that is not own is decided once for its connection: the
    // refusals of a refresh are reported without a new sign-in attempt.
    tokio::time::sleep(SETTLE).await;
    let reports = signal.relay_auth();
    for other in &others {
        assert_eq!(report(&reports, other).not_answered, 1, "{other}");
    }
    signal.shutdown().await;
    assert_eq!(relay.answers_at(&own), 1, "one sign-in on that connection");
    assert_eq!(relay.connections_at(&own), 1);
    for other in &others {
        assert_eq!(relay.answers_at(other), 0, "{other}");
    }
    if !dialled {
        assert_eq!(relay.connections_at(&host_spelling), 0);
    }
    only_answered_at(&relay, &own, &owner);
}

/// A6/B4. An own relay that accepts the sign-in and still refuses the
/// subscription is reported as refusing, for itself only, and is not signed
/// in to again on that connection however often presence is refreshed.
#[tokio::test]
async fn a_relay_that_still_refuses_presence_is_reported_and_not_asked_again() {
    let owner = Keys::generate();
    let stubborn = Mini::start(Rules {
        auth_reads: true,
        never_satisfied: true,
        ..Rules::default()
    })
    .await;
    let open = Mini::start(Rules::default()).await;
    let dir = TempDir::new();
    let relays = vec![public(&stubborn.url()), public(&open.url())];
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![]),
        LoadedIdentity::Local(owner.clone()),
        relays,
        vec![stubborn.url(), open.url()],
        HashSet::new(),
    )
    .await
    .unwrap();
    let refused = |signal: &SignalService| {
        signal
            .presence_relays()
            .iter()
            .any(|entry| entry.url == stubborn.url() && entry.error.as_deref() == Some(REFUSED))
    };
    signal.start_presence().await.unwrap();
    wait_until("the refusal after sign-in is reported", || refused(&signal)).await;
    assert_eq!(stubborn.answers().len(), 1);
    assert!(
        signal.presence_live(),
        "the other relay keeps presence live"
    );
    let status = signal.presence_relays();
    let other = status.iter().find(|entry| entry.url == open.url()).unwrap();
    assert_eq!((other.live, other.error.as_deref()), (true, None));
    // The first request, and one more after the sign-in: "subscribes again
    // once". A relay that refuses again is not asked a third time.
    tokio::time::sleep(SETTLE).await;
    assert_eq!(stubborn.seen()[0].requests.len(), 2);
    for refresh in 1..=3 {
        signal.start_presence().await.unwrap();
        wait_until("the refresh reached the relay", || {
            stubborn.seen()[0].requests.len() >= 2 + refresh && refused(&signal)
        })
        .await;
        // One request per refresh, and none of its own accord afterwards.
        tokio::time::sleep(SETTLE).await;
        assert_eq!(stubborn.seen()[0].requests.len(), 2 + refresh);
    }
    signal.shutdown().await;
    assert_eq!(stubborn.seen().len(), 1, "one connection");
    assert_eq!(
        stubborn.answers().len(),
        1,
        "one sign-in for that connection"
    );
    assert_eq!(stubborn.seen()[0].requests.len(), 5, "no request loop");
    assert!(open.answers().is_empty());
}

/// Review finding D. A relay may refuse the presence subscription before it
/// has sent any challenge. No AUTH can be written then, so that attempt is not
/// presence's one sign-in on the connection: when the relay refuses again,
/// with a challenge this time, presence signs in once, subscribes again once
/// and is live. Every count is exact: nothing loops.
#[tokio::test]
async fn presence_signs_in_after_a_refusal_that_came_before_any_challenge() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        unchallenged_refusals: 1,
        ..Rules::default()
    })
    .await;
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![]),
        LoadedIdentity::Local(owner.clone()),
        vec![public(&relay.url())],
        vec![relay.url()],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    let status = |signal: &SignalService| {
        let relays = signal.presence_relays();
        assert_eq!(relays.len(), 1);
        (relays[0].live, relays[0].error.clone())
    };
    signal.start_presence().await.unwrap();
    wait_until("the refusal without a challenge is reported", || {
        status(&signal) == (false, Some(REQUIRED.into()))
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    assert!(relay.answers().is_empty());
    assert_eq!(relay.seen()[0].requests.len(), 1);
    let reports = signal.relay_auth();
    let before = report(&reports, &relay.url());
    assert_eq!((before.challenges, before.sent), (0, 0));

    // The desktop refreshes presence every few minutes. The relay refuses
    // this request too, and now sends its challenge with the refusal.
    signal.start_presence().await.unwrap();
    // A new subscription counts as live until its refusal arrives, so wait
    // for the sign-in itself, not only for "live".
    wait_until("presence signed in and is live on the relay", || {
        relay.answers().len() == 1 && status(&signal) == (true, None)
    })
    .await;
    assert!(signal.presence_live());
    // The subscription made after the sign-in is the one that receives.
    wait_until("the friend's status arrives", || {
        relay.deliver(&presence_wrap(&peer, &owner, PresenceState::Online));
        signal
            .presence(nosblox_social::util::unix_now())
            .iter()
            .any(|entry| entry.state == ContactPresenceState::Online)
    })
    .await;
    // A refresh of a live subscription asks the relay nothing.
    signal.start_presence().await.unwrap();
    tokio::time::sleep(SETTLE).await;
    let reports = signal.relay_auth();
    let after = report(&reports, &relay.url());
    assert_eq!((after.challenges, after.sent, after.accepted), (1, 1, 1));
    signal.shutdown().await;
    let seen = relay.seen();
    assert_eq!(seen.len(), 1, "one connection");
    assert_eq!(seen[0].answers.len(), 1, "one sign-in");
    assert_eq!(
        seen[0].requests.len(),
        3,
        "the first request, the refresh, and one more after the sign-in"
    );
    only_answered_at(&relay, &relay.url(), &owner);
}

/// Rule 1, "only after a refusal", for the signaling client. An own relay
/// that sends a challenge on every connection and then serves reads and
/// writes without sign-in gets no AUTH at all: not for the inbox, not for the
/// presence subscription, not for a status sent to a friend.
#[tokio::test]
async fn signaling_writes_no_auth_where_no_request_was_refused() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let relay = Mini::start(Rules {
        challenge_on_connect: true,
        ..Rules::default()
    })
    .await;
    relay.store(invite(&peer, &owner, "22222222222222222222222222222222"));
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![]),
        LoadedIdentity::Local(owner.clone()),
        vec![public(&relay.url())],
        vec![relay.url()],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert_eq!(inbox.answered, vec![relay.url()]);
    assert_eq!(inbox.accepted, 1);
    // From here the client holds a challenge it could answer on this
    // connection, so every later request is a real chance to sign in.
    wait_until("the relay's challenge was seen", || {
        signal
            .relay_auth()
            .iter()
            .any(|report| report.url == relay.url() && report.challenges >= 1)
    })
    .await;
    let again = signal.sync_inbox().await.unwrap();
    assert_eq!(again.answered, vec![relay.url()]);
    assert!(
        relay.answers().is_empty(),
        "the inbox read wrote AUTH although nothing was refused"
    );
    signal.start_presence().await.unwrap();
    wait_until("presence is live", || {
        signal.presence_relays().iter().all(|entry| entry.live)
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    assert!(
        relay.answers().is_empty(),
        "the presence subscription wrote AUTH although nothing was refused"
    );
    wait_until("the friend's status arrives", || {
        relay.deliver(&presence_wrap(&peer, &owner, PresenceState::Online));
        signal
            .presence(nosblox_social::util::unix_now())
            .iter()
            .any(|entry| entry.state == ContactPresenceState::Online)
    })
    .await;
    let sent = signal
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    assert_eq!(sent.recipients[0].accepted_by, vec![relay.url()]);
    tokio::time::sleep(SETTLE).await;
    // The relay did ask, on a connection the client may answer on.
    let reports = signal.relay_auth();
    let asked = report(&reports, &relay.url());
    assert!(asked.answerable);
    assert!(asked.challenges >= 1);
    assert_eq!((asked.sent, asked.withdrawn), (0, 0));
    signal.shutdown().await;
    assert!(
        relay.answers().is_empty(),
        "AUTH was written although nothing was refused"
    );
    assert!(relay.seen().iter().any(|seen| !seen.requests.is_empty()));
    assert_eq!(relay.published().len(), 1);
}

/// B5 and the relay-list negative control, for signaling. A discovery relay
/// that the player then adds gets a new connection for the sign-in: the
/// connection that carried the lookup naming the friend never carries AUTH.
/// When the relay leaves the list again, its signed-in connection is closed
/// and it is never answered again, although it keeps asking as a discovery
/// relay.
#[tokio::test]
async fn a_signaling_relay_that_becomes_own_signs_in_on_a_new_connection_only() {
    let owner = Keys::generate();
    let peer = Keys::generate();
    let relay = Mini::strict().await;
    let home = Mini::start(Rules::default()).await;
    let dir = TempDir::new();
    let signal = SignalService::start_with_own(
        signal_config(&dir, vec![relay.url()]),
        LoadedIdentity::Local(owner.clone()),
        vec![public(&home.url())],
        vec![home.url()],
        HashSet::from([peer.public_key()]),
    )
    .await
    .unwrap();
    // A send looks the friend up on the discovery relay: refused, not answered.
    signal
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    let before = relay.seen();
    assert_eq!(before.len(), 1);
    assert!(
        before[0].requests.iter().any(|filter| filter
            .match_event(&inbox_list(&peer, &[home.url()]), MatchEventOptions::new())),
        "the lookup named the friend on this connection"
    );
    assert!(relay.answers().is_empty());

    // The player adds the relay.
    let both = vec![public(&home.url()), public(&relay.url())];
    signal
        .set_relays_with_own(both.clone(), vec![home.url(), relay.url()])
        .await
        .unwrap();
    let inbox = signal.sync_inbox().await.unwrap();
    assert!(inbox.answered.contains(&relay.url()), "{inbox:?}");
    let seen = relay.seen();
    assert!(seen.len() >= 2, "no new connection: {seen:?}");
    assert!(
        seen[0].answers.is_empty(),
        "the old connection carried AUTH"
    );
    assert_eq!(relay.answers().len(), 1);
    let signed_in = seen
        .iter()
        .position(|seen| !seen.answers.is_empty())
        .unwrap();
    assert!(signed_in >= 1);

    // The player removes it; it stays a discovery relay.
    let connections = relay.seen().len();
    signal
        .set_relays_with_own(vec![public(&home.url())], vec![home.url()])
        .await
        .unwrap();
    signal
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    wait_until("the relay is used again as discovery", || {
        relay.seen().len() > connections
            && relay
                .seen()
                .last()
                .is_some_and(|seen| !seen.requests.is_empty())
    })
    .await;
    // Named as own again while it is no longer in the list in use: no effect.
    signal
        .set_relays_with_own(vec![public(&home.url())], vec![home.url(), relay.url()])
        .await
        .unwrap();
    signal
        .send_presence(&[peer.public_key()], PresenceState::Online, None, None)
        .await
        .unwrap();
    signal.shutdown().await;
    assert_eq!(relay.answers().len(), 1, "answered after it left the list");
    let seen = relay.seen();
    assert!(
        seen[signed_in + 1..]
            .iter()
            .all(|seen| seen.answers.is_empty())
    );
    only_answered_at(&relay, &relay.url(), &owner);
}

/// B5 for the social client. A default relay answers nothing. When the player
/// saves it as their own, the save signs in on a new connection; the one that
/// carried the earlier requests in the default role never carries AUTH.
#[tokio::test]
async fn a_default_relay_saved_as_own_signs_in_on_a_new_connection() {
    let owner = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        challenge_on_connect: true,
        ..Rules::default()
    })
    .await;
    let dir = TempDir::new();
    let service = SocialService::start(
        social_config(&dir, vec![public(&relay.url())], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    let error = service.sync().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayAuthRequired);
    let before = relay.seen();
    assert_eq!(before.len(), 1);
    assert!(!before[0].requests.is_empty() && before[0].answers.is_empty());

    let saved = service
        .set_relays(vec![public(&relay.url())])
        .await
        .unwrap();
    assert_eq!(saved.accepted_by, vec![relay.url()]);
    let sync = service.sync().await.unwrap();
    assert_eq!(sync.answered, vec![relay.url()]);
    service.shutdown().await;
    let seen = relay.seen();
    assert!(seen.len() >= 2, "no new connection: {seen:?}");
    assert!(
        seen[0].answers.is_empty(),
        "the old connection carried AUTH"
    );
    assert_eq!(relay.answers().len(), 1);
    only_answered_at(&relay, &relay.url(), &owner);
}

/// B7 on the wire: a relay that accepts every answer and asks again gets at
/// most four answers on one connection, whatever it asks.
#[tokio::test]
async fn a_relay_that_keeps_asking_gets_four_answers_per_connection() {
    let owner = Keys::generate();
    let relay = Mini::start(Rules {
        auth_reads: true,
        never_satisfied: true,
        ..Rules::default()
    })
    .await;
    let dir = TempDir::new();
    save_own_list(&dir, &owner.public_key(), vec![public(&relay.url())]);
    let service = SocialService::start(
        social_config(&dir, vec![], vec![]),
        LoadedIdentity::Local(owner.clone()),
    )
    .await
    .unwrap();
    for _ in 0..7 {
        let error = service.sync().await.unwrap_err();
        assert_eq!(error.code, ErrorCode::RelayAuthRequired, "{error}");
    }
    let seen = relay.seen();
    assert_eq!(seen.len(), 1, "the test needs one connection");
    assert!(seen[0].requests.len() >= 7);
    assert_eq!(seen[0].answers.len(), 4);
    let reports = service.relay_auth();
    assert_eq!(report(&reports, &relay.url()).sent, 4);
    service.shutdown().await;
}
