//! Typed signaling transport, using its own unsigned SDK client and state file.

use super::live::{self, InboxSchedule, LiveInbox};
use super::store::{SignalStore, StoredSignal};
use super::{
    Accepted, BrokerEndpoint, FlowError, GameJoinCode, HostedInvite, Inbox, InternetRole,
    InternetRoute, InviteBook, MAX_FUTURE_SKEW_SECS, NOSBLOX_PRESENCE_KIND, PRESENCE_SEND_TTL_SECS,
    PresenceState, ReceivedInvite, SeatGrant, SentRecord, SessionDescriptor, SignalMessage,
    StoredMessage, Transition, TurnCredentials, WRAP_EXPIRATION_SECS, open, seal,
};
use crate::auth::{
    ACCOUNT_REFUSED, RelayAuth, SIGN_IN_REFUSED, SIGN_IN_REQUIRED, needs_sign_in, refuses_account,
    send_with_sign_in, send_without_sign_in,
};
use crate::busy::{self, RATE_LIMITED};
use crate::diag::{self, Deferred, LockWait, OperationGuard, rec};
use crate::relays::{validate_relay_entry, validate_relay_url};
use crate::transport::{ConnectionPolicy, PolicyTransport, TransportLimits};
use crate::util::unix_now;
use crate::{
    ErrorCode, LoadedIdentity, MAX_CONTACTS, MAX_RELAY_LIST_EVENT_BYTES, MAX_RELAYS,
    RelayAuthReport, RelayEntry, RelayFailure, Result, SocialError, npub,
};
use futures::StreamExt;
use nosblox_diag::{Level, enabled, key, text, unix};
use nostr::event::{Event, EventId, Kind};
use nostr::filter::{Filter, MatchEventOptions};
use nostr::key::{Keys, PublicKey};
use nostr::message::{RelayMessage, SubscriptionId};
use nostr::types::{RelayUrl, Timestamp};
use nostr_sdk::client::{Client, ClientBuilder, ReqTarget};
use nostr_sdk::relay::{Relay, RelayLimits, RelayMessageLimits, RelayNotification, RelayStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::task::{JoinHandle, JoinSet};

pub const MAX_INBOX_EVENTS_PER_SYNC: usize = 2000;
pub const MAX_INBOX_BYTES_PER_SYNC: usize = 16 * 1024 * 1024;
const INBOX_PAGE_SIZE: usize = 500;
const MAX_INBOX_RELAYS: usize = 8;
pub const MAX_PRESENCE_RECIPIENTS: usize = 64;
/// Signaling transport reads at most this many relay messages per second per
/// connection (S5.2): a flooding relay cannot force unbounded signature checks,
/// while a full 2000-event inbox sync is not slowed down.
const INCOMING_MESSAGES_PER_SECOND: u32 = 2000;
const INCOMING_MESSAGE_BURST: u32 = 2000;
const PRESENCE_SENDER_INTERVAL_SECS: u64 = 10;
/// Relay-list events read per relay in a recipient lookup; only the newest
/// kind 10050 and kind 10002 are kept.
const MAX_RELAY_LIST_LOOKUP_EVENTS: usize = 16;
const MAX_PRESENCE_WRAPS_PER_SECOND: usize = 64;
type EventPosition = (Reverse<u64>, EventId);
type EventBatch = BTreeMap<EventPosition, Event>;

#[derive(Clone)]
pub struct SignalConfig {
    pub data_dir: PathBuf,
    pub timeout: Duration,
    pub allow_loopback_ws: bool,
    pub discovery_relays: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendReport {
    pub message_id: String,
    pub recipient_npub: String,
    pub accepted_by: Vec<String>,
    pub rejected_by: Vec<RelayFailure>,
    pub inbox_source: String,
}

/// One bounded fan-out result; an unreachable recipient does not hide the
/// results for the other picked friends. Contains at most 64 reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresenceReport {
    pub recipients: Vec<SendReport>,
}

/// Display-only state. `unknown` is never a valid schema-v1 wire state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContactPresenceState {
    Unknown,
    Online,
    Playing,
    Away,
    Offline,
}

impl From<PresenceState> for ContactPresenceState {
    fn from(state: PresenceState) -> Self {
        match state {
            PresenceState::Online => Self::Online,
            PresenceState::Playing => Self::Playing,
            PresenceState::Away => Self::Away,
            PresenceState::Offline => Self::Offline,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContactPresence {
    pub npub: String,
    pub state: ContactPresenceState,
    pub package_id: Option<String>,
    pub package_title: Option<String>,
    pub sent_at: u64,
    pub expires_at: u64,
}

/// One read relay's part in receiving friends' presence (S7.2a). A relay that
/// is not live says why in `error`: `RELAY_AUTH_REQUIRED` (it needs a sign-in
/// that nosblox does not give it), `RELAY_AUTH_REFUSED` (nosblox signed in and
/// the relay still refused) or a plain reason. Other relays are not affected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresenceRelay {
    pub url: String,
    pub live: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct PresenceSubscription {
    enabled: bool,
    id: Option<SubscriptionId>,
    task: Option<JoinHandle<()>>,
    carriers: Arc<Mutex<PresenceCarriers>>,
    /// S7.2a: the connection on which presence last signed in for each read
    /// relay, and how that ended. It outlives a subscription, so a relay that
    /// keeps refusing gets one sign-in per connection, not one per refresh.
    /// On an own relay an attempt that wrote no AUTH is not kept (see
    /// `presence_sign_in`).
    /// At most one entry per read relay in use (stale ones are dropped when
    /// presence subscribes).
    sign_ins: PresenceSignIns,
}

/// Relay to (connection id, the sign-in's error; `None` when it was accepted).
/// While an attempt runs, its entry holds `SIGN_IN_REQUIRED`.
type PresenceSignIns = Arc<Mutex<HashMap<RelayUrl, (u64, Option<&'static str>)>>>;

#[derive(Default)]
struct PresenceCarriers {
    ready: bool,
    active: BTreeSet<RelayUrl>,
    /// Why a read relay is not carrying presence. At most one entry per read
    /// relay of this subscription (16).
    failed: BTreeMap<RelayUrl, String>,
    /// Relays this subscription signed in to before subscribing again.
    signed_in: BTreeSet<RelayUrl>,
}

impl PresenceCarriers {
    /// Returns true when the relay closed this subscription because it wants
    /// a sign-in (NIP-42 `auth-required`).
    fn observe(
        &mut self,
        url: &RelayUrl,
        id: &SubscriptionId,
        notification: Option<&RelayNotification>,
    ) -> bool {
        let closed = match notification {
            Some(RelayNotification::Message { message }) => match message.as_ref() {
                RelayMessage::Closed {
                    subscription_id,
                    message,
                } if subscription_id.as_ref() == id => Some(message.as_ref()),
                _ => None,
            },
            _ => None,
        };
        let disconnected = matches!(
            notification,
            Some(RelayNotification::RelayStatus {
                status: RelayStatus::Disconnected
                    | RelayStatus::Terminated
                    | RelayStatus::Banned
                    | RelayStatus::Sleeping
                    | RelayStatus::Shutdown
            }) | None
        );
        if let Some(reason) = closed {
            self.active.remove(url);
            let sign_in = needs_sign_in(reason);
            let error = if refuses_account(reason) {
                ACCOUNT_REFUSED
            } else if busy::is_rate_limited(reason) {
                busy::note_rate_limited(url.as_str());
                RATE_LIMITED
            } else if !sign_in {
                "The relay closed the presence subscription."
            } else if self.signed_in.contains(url) {
                SIGN_IN_REFUSED
            } else {
                SIGN_IN_REQUIRED
            };
            self.failed.insert(url.clone(), error.into());
            return sign_in;
        }
        if disconnected {
            self.active.remove(url);
            self.failed
                .insert(url.clone(), "The relay disconnected.".into());
        }
        false
    }
}

/// Forgets a presence sign-in that was cancelled before it ended (a refresh
/// replaced the subscription) or that ended on an own relay without an AUTH
/// written, so a later refusal may try that connection once more. The
/// transport still caps answers per connection.
struct PresenceAttempt {
    sign_ins: PresenceSignIns,
    url: RelayUrl,
    connection: u64,
    ended: bool,
}

impl Drop for PresenceAttempt {
    fn drop(&mut self) {
        if !self.ended {
            let mut sign_ins = lock(&self.sign_ins);
            if sign_ins
                .get(&self.url)
                .is_some_and(|(connection, _)| *connection == self.connection)
            {
                sign_ins.remove(&self.url);
            }
        }
    }
}

/// S7.2a rule 4: sign in (only an own relay answers; `RelayAuth` decides),
/// then subscribe once more on that relay. Any failure is that relay's alone.
///
/// What ends presence's sign-in on this connection: the relay accepted it
/// (one more subscription follows, never a second); `SIGN_IN_REFUSED` (an
/// AUTH is on the connection and was not accepted); or a relay that may not
/// be answered at all (not own, or no local key).
///
/// On an own relay `SIGN_IN_REQUIRED` means only that this attempt wrote no
/// AUTH (no challenge yet, an answer withdrawn for a newer challenge). It is
/// reported and not kept, so the relay's next refusal on this connection may
/// sign in. Such an attempt sends the relay nothing, so a relay cannot make
/// them feed each other; all it can cause is this local check per refusal.
async fn presence_sign_in(
    relay: Relay,
    auth: RelayAuth,
    filter: Filter,
    id: SubscriptionId,
    carriers: Arc<Mutex<PresenceCarriers>>,
    mut attempt: PresenceAttempt,
) {
    let url = relay.url().clone();
    let result = auth.sign_in(&relay).await;
    if result == Err(SIGN_IN_REQUIRED) && auth.may_answer(&relay) {
        lock(&carriers).failed.insert(url, SIGN_IN_REQUIRED.into());
        // Dropping `attempt` unended forgets it.
        return;
    }
    lock(&attempt.sign_ins).insert(url.clone(), (attempt.connection, result.err()));
    attempt.ended = true;
    if let Err(error) = result {
        lock(&carriers).failed.insert(url, error.into());
        return;
    }
    {
        // Before the request: its CLOSED, if any, is observed after this.
        let mut carriers = lock(&carriers);
        carriers.signed_in.insert(url.clone());
        carriers.failed.remove(&url);
        carriers.active.insert(url.clone());
    }
    if relay.subscribe(vec![filter]).with_id(id).await.is_err() {
        let mut carriers = lock(&carriers);
        carriers.active.remove(&url);
        carriers.failed.insert(
            url,
            "The relay did not take the presence subscription.".into(),
        );
    }
}

impl PresenceSubscription {
    fn live(&self) -> bool {
        let carriers = lock(&self.carriers);
        self.enabled
            && self.task.as_ref().is_some_and(|task| !task.is_finished())
            && carriers.ready
            && !carriers.active.is_empty()
    }
}

/// All live state is memory-only. Presence is "latest wins", so replay state is
/// per sender: `floor` keeps the newest accepted order key, and anything not
/// newer is refused. One sender therefore holds one entry and cannot crowd out
/// other contacts (the shared inbox replay set is not used for presence).
/// `latest` and `last_received` hold at most one entry per followed contact.
/// `floor` outlives an unfollow until its message is too old to be accepted
/// again, and all three maps are capped at MAX_CONTACTS (5000). The live
/// allowlist also has that cap; oversized caller lists fail closed. No rejected
/// sender consumes map capacity. The pre-decryption budget is shared across all
/// relays; transport backpressure separately bounds the SDK's signature checks.
struct PresenceMemory {
    keys: Keys,
    inbox: Inbox,
    latest: HashMap<PublicKey, SignalMessage>,
    floor: HashMap<PublicKey, PresenceKey>,
    last_received: HashMap<PublicKey, u64>,
    /// Senders whose latest status was already reported as expired.
    expired: HashSet<PublicKey>,
    budget_second: u64,
    budget_used: usize,
    high_water_now: u64,
}

impl PresenceMemory {
    fn new(keys: Keys, allowlist: HashSet<PublicKey>) -> Self {
        let allowlist = bounded_presence_allowlist(allowlist);
        Self {
            inbox: Inbox::new(keys.clone(), allowlist),
            keys,
            latest: HashMap::new(),
            floor: HashMap::new(),
            last_received: HashMap::new(),
            expired: HashSet::new(),
            budget_second: 0,
            budget_used: 0,
            high_water_now: 0,
        }
    }

    fn set_allowlist(&mut self, allowlist: HashSet<PublicKey>) {
        let allowlist = bounded_presence_allowlist(allowlist);
        self.latest.retain(|sender, _| allowlist.contains(sender));
        self.last_received
            .retain(|sender, _| allowlist.contains(sender));
        self.inbox.set_allowlist(allowlist);
    }

    fn receive(&mut self, event: &Event, now: u64) -> bool {
        if event.kind != Kind::Custom(NOSBLOX_PRESENCE_KIND) {
            return false;
        }
        let now = now.max(self.high_water_now);
        self.high_water_now = now;
        if now > self.budget_second {
            self.budget_second = now;
            self.budget_used = 0;
        }
        if self.budget_used >= MAX_PRESENCE_WRAPS_PER_SECOND {
            return false;
        }
        self.budget_used += 1;
        // Excess traffic does only constant work, including no map scans.
        self.last_received
            .retain(|_, time| now.saturating_sub(*time) < PRESENCE_SENDER_INTERVAL_SECS);
        // A message no newer than a pruned floor is too old for check_opened.
        self.floor
            .retain(|_, key| now.saturating_sub(key.0) <= MAX_FUTURE_SKEW_SECS);
        let Ok(opened) = open(&self.keys, event) else {
            return false;
        };
        let sender = opened.sender;
        // Going offline is never rate limited, so quitting right after a status
        // change does not leave a stale "playing" for the rest of its lifetime.
        // It still counts toward the per-second budget above.
        let offline = matches!(
            opened.message,
            SignalMessage::Presence {
                state: PresenceState::Offline,
                ..
            }
        );
        if (self.last_received.contains_key(&sender) && !offline)
            || (!self.latest.contains_key(&sender) && self.latest.len() >= MAX_CONTACTS)
            || (!self.floor.contains_key(&sender) && self.floor.len() >= MAX_CONTACTS)
            || self.inbox.check_opened(&opened, now).is_err()
        {
            return false;
        }
        // Replays (same id, any wrap) and older statuses are refused here.
        let key = presence_key(&opened.message);
        if self.floor.get(&sender).is_some_and(|floor| key <= *floor) {
            return false;
        }
        self.floor.insert(sender, key);
        self.last_received.insert(sender, now);
        self.expired.remove(&sender);
        if let SignalMessage::Presence {
            state,
            package_id,
            sent_at,
            ..
        } = &opened.message
        {
            let changed = self.latest.get(&sender).is_none_or(
                |old| !matches!(old, SignalMessage::Presence { state: old, .. } if old == state),
            );
            rec(
                if changed { Level::Info } else { Level::Debug },
                "presence.received",
                None,
                json!({
                    "key": nosblox_diag::key(&sender.to_hex()), "state": state,
                    "package": package_id, "age_s": now.saturating_sub(*sent_at),
                    "msg": opened.message.id(), "changed": changed,
                }),
            );
        }
        self.latest.insert(sender, opened.message);
        true
    }

    /// `presence.expired`, once per status that ran out without a newer one.
    fn note_expired(&mut self, now: u64) {
        if !enabled(Level::Info) {
            return;
        }
        for (sender, message) in &self.latest {
            if message.expires_at() <= now && self.expired.insert(*sender) {
                rec(
                    Level::Info,
                    "presence.expired",
                    None,
                    json!({
                        "key": nosblox_diag::key(&sender.to_hex()),
                        "expires_at": unix(message.expires_at()),
                    }),
                );
            }
        }
        self.expired
            .retain(|sender| self.latest.contains_key(sender));
    }

    fn view(&self, now: u64) -> Vec<ContactPresence> {
        let mut result: Vec<_> = self
            .latest
            .iter()
            .filter_map(|(sender, message)| {
                let SignalMessage::Presence {
                    state,
                    package_id,
                    package_title,
                    sent_at,
                    expires_at,
                    ..
                } = message
                else {
                    return None;
                };
                let fresh = *expires_at > now;
                Some(ContactPresence {
                    npub: npub(sender),
                    state: if fresh {
                        (*state).into()
                    } else {
                        ContactPresenceState::Unknown
                    },
                    package_id: if fresh { package_id.clone() } else { None },
                    package_title: if fresh { package_title.clone() } else { None },
                    sent_at: *sent_at,
                    expires_at: *expires_at,
                })
            })
            .collect();
        result.sort_by(|a, b| a.npub.cmp(&b.npub));
        result
    }
}

/// Presence order (S5.2): later sentAt, then offline on a tie, then higher id.
type PresenceKey = (u64, bool, String);

fn presence_key(message: &SignalMessage) -> PresenceKey {
    let offline = matches!(
        message,
        SignalMessage::Presence {
            state: PresenceState::Offline,
            ..
        }
    );
    (message.sent_at(), offline, message.id().to_owned())
}

fn bounded_presence_allowlist(allowlist: HashSet<PublicKey>) -> HashSet<PublicKey> {
    if allowlist.len() <= MAX_CONTACTS {
        allowlist
    } else {
        HashSet::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxReport {
    pub accepted: usize,
    pub rejected: BTreeMap<String, usize>,
    /// Newly accepted non-presence messages the flow accepted, including no-ops.
    pub flow_applied: usize,
    pub flow_refused: BTreeMap<String, usize>,
    pub answered: Vec<String>,
    pub failed: Vec<RelayFailure>,
    /// Scan order: private relays first, then the others by URL.
    pub relays: Vec<RelayScan>,
    /// At least one relay scan stopped for a reported reason. Every answered
    /// relay that is not `complete` has a reason.
    pub truncated: bool,
}

/// Delivery accounting, never proof that a relay delivered everything (R2).
/// Every inbox sync rescans the whole window; EOSE only acknowledges a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayScan {
    pub url: String,
    /// True only if at least one request in this scan received EOSE.
    pub answered: bool,
    /// The scan reached the window start or a final page that was not full,
    /// with no stop reason and no error.
    pub complete: bool,
    pub eose: bool,
    /// Requests started, including a final partial request.
    pub pages: usize,
    pub stopped_by: Option<StopReason>,
    /// Events delivered by the SDK, including page overlap and relay duplicates.
    pub events: usize,
    /// Ephemeral presence skipped during stored inbox scans, before deduplication.
    pub ignored: usize,
    /// Normalized event JSON bytes delivered by the SDK, before deduplication.
    pub bytes: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    ByteBudget,
    EventCap,
    /// A full page brought no new event ids: one timestamp may hold more
    /// events than the relay returns per request.
    StalledPage,
    WindowBoundary,
    /// A request after the relay's first answer failed (closed, disconnected,
    /// timed out or inconsistent), so older events were not scanned.
    PageFailed,
}

struct Settings {
    relays: Vec<RelayEntry>,
    allowlist: HashSet<PublicKey>,
    /// S7.2: public relays the caller declared as the player's own list.
    own: BTreeSet<String>,
}

pub struct SignalService {
    config: SignalConfig,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    identity: LoadedIdentity,
    store: SignalStore,
    state: Mutex<StoredSignal>,
    // One authenticated assignment per invite during this service lifetime.
    // No seat key or assignment is stored here: only the invite expiry.
    seat_claims: Mutex<HashMap<(PublicKey, String), u64>>,
    settings: Mutex<Settings>,
    /// Serialize settings changes and every fetch/publish/commit transaction.
    operation: tokio::sync::Mutex<Option<&'static str>>,
    client: Client,
    policy: ConnectionPolicy,
    /// NIP-42 sign-in (S7.2); holds keys only for a local-key identity.
    auth: RelayAuth,
    /// S7.2a rule 3: a second client for gift wraps to a relay that is also an
    /// own relay. It has no base relays, its policy has no answerable relay
    /// and nothing ever asks it to sign in: its connections never carry AUTH.
    courier: Client,
    courier_policy: ConnectionPolicy,
    presence_memory: Arc<Mutex<Option<PresenceMemory>>>,
    presence_subscription: Mutex<PresenceSubscription>,
    /// Relay budget (2026-11-30): the gift-wrap subscription that wakes
    /// background inbox checks, and when those checks scan.
    live_inbox: Mutex<LiveInbox>,
    inbox_schedule: Mutex<InboxSchedule>,
    /// Relay loggers of `client` and `courier` (docs/design/diagnostics.md 4.2).
    logger: diag::Logger,
    courier_logger: diag::Logger,
}

/// Who asked for an inbox scan. Background work leaves a relay that answered
/// `rate-limited:` alone until its back-off ends; the player may still ask.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Player,
    Background,
}

impl SignalService {
    async fn lock_operation(
        &self,
        operation: &'static str,
        corr: Option<&str>,
    ) -> (OperationGuard<'_>, LockWait) {
        diag::lock_timed(&self.operation, "signal.operation.wait", operation, corr).await
    }

    /// No public relay is named as the player's own: only private relays may
    /// be signed in to. `start_with_own` names the own list from the start.
    pub async fn start(
        config: SignalConfig,
        identity: LoadedIdentity,
        relays: Vec<RelayEntry>,
        allowlist: HashSet<PublicKey>,
    ) -> Result<Self> {
        Self::start_with_own(config, identity, relays, vec![], allowlist).await
    }

    /// `own` names the public relays from the player's own list at this
    /// moment (`SocialService::own_relays`), as in `set_relays_with_own`.
    pub async fn start_with_own(
        mut config: SignalConfig,
        identity: LoadedIdentity,
        relays: Vec<RelayEntry>,
        own: Vec<String>,
        allowlist: HashSet<PublicKey>,
    ) -> Result<Self> {
        if !config.data_dir.is_absolute() {
            return Err(SocialError::new(
                ErrorCode::Io,
                "The signaling data folder must be an absolute path.",
            ));
        }
        let store = SignalStore::new(&config.data_dir);
        let (state, needs_save) = store.load(&identity.public_key(), unix_now())?;
        let relays = normalize_relays(relays, config.allow_loopback_ws)?;
        let discovery = config
            .discovery_relays
            .iter()
            .map(|url| validate_relay_url(url, config.allow_loopback_ws))
            .collect::<Result<BTreeSet<_>>>()?;
        if discovery.len() > MAX_RELAYS {
            return Err(relay_list_error());
        }
        config.discovery_relays = discovery.into_iter().collect();
        let own = own_urls(&own, config.allow_loopback_ws);
        let policy = ConnectionPolicy::new(config.timeout).labelled("signal");
        let auth = RelayAuth::new(identity.keys().cloned(), policy.clone(), config.timeout);
        let courier_policy = ConnectionPolicy::new(config.timeout).labelled("courier");
        let client = signal_client_builder(policy.clone()).build();
        let courier = signal_client_builder(courier_policy.clone()).build();
        let logger = diag::Logger::start(&client, "signal");
        let courier_logger = diag::Logger::start(&courier, "courier");
        rec(
            Level::Info,
            "signal.start",
            None,
            json!({
                "key": key(&identity.public_key().to_hex()),
                "identity": identity_kind(&identity),
                "relays": relays.iter().map(|r| json!({
                    "url": diag::url(&r.url), "read": r.read, "write": r.write, "private": r.private,
                })).collect::<Vec<_>>(),
                "own": own.len(),
                "discovery": config.discovery_relays.len(),
                "allowlist": allowlist.len(),
                "received": state.received.len(),
                "sent": state.sent.len(),
            }),
        );
        log_allowlist(&HashSet::new(), &allowlist);
        let service = Self {
            config,
            clock: Arc::new(unix_now),
            identity,
            store,
            state: Mutex::new(state),
            seat_claims: Mutex::new(HashMap::new()),
            settings: Mutex::new(Settings {
                relays,
                allowlist,
                own,
            }),
            operation: tokio::sync::Mutex::new(None),
            // ClientBuilder applies these limits to every relay before it can
            // forward events into SDK notification and subscription buffers.
            client,
            policy,
            auth,
            courier,
            courier_policy,
            presence_memory: Arc::new(Mutex::new(None)),
            presence_subscription: Mutex::new(PresenceSubscription::default()),
            live_inbox: Mutex::new(LiveInbox::default()),
            inbox_schedule: Mutex::new(InboxSchedule::default()),
            logger,
            courier_logger,
        };
        let startup = service.policy.scope();
        let result = async {
            service.policy.set_answerable(service.answerable_urls());
            service.add_urls(&service.base_urls()).await?;
            if needs_save {
                service.store.save(&lock(&service.state))?;
            }
            Ok::<_, SocialError>(())
        }
        .await;
        if let Err(error) = result {
            service.shutdown().await;
            return Err(error);
        }
        startup.commit();
        Ok(service)
    }

    pub async fn set_allowlist(&self, allowlist: HashSet<PublicKey>) {
        let (_operation, _) = self.lock_operation("set_allowlist", None).await;
        if let Some(memory) = lock(&self.presence_memory).as_mut() {
            memory.set_allowlist(if allowlist.len() <= MAX_CONTACTS {
                allowlist.clone()
            } else {
                HashSet::new()
            });
        }
        let previous = std::mem::replace(&mut lock(&self.settings).allowlist, allowlist);
        log_allowlist(&previous, &lock(&self.settings).allowlist);
    }

    /// Updates only this service's local relay choices; publishes no social event.
    /// Public relays given here never answer NIP-42 AUTH (S7.2): they may be
    /// default relays. `set_relays_with_own` names the player's own list.
    pub async fn set_relays(&self, relays: Vec<RelayEntry>) -> Result<()> {
        self.set_relays_with_own(relays, vec![]).await
    }

    /// Like `set_relays`; `own` names the public relays from the player's own
    /// list (`SocialService::own_relays`). AUTH is answered only on those and
    /// on private relays, never on discovery or a recipient's inbox relays.
    pub async fn set_relays_with_own(
        &self,
        relays: Vec<RelayEntry>,
        own: Vec<String>,
    ) -> Result<()> {
        let relays = normalize_relays(relays, self.config.allow_loopback_ws)?;
        let own = own_urls(&own, self.config.allow_loopback_ws);
        let (_operation, _) = self.lock_operation("set_relays_with_own", None).await;
        self.close_presence_subscription().await;
        self.close_live_inbox().await;
        lock(&self.inbox_schedule).restart();
        let urls = base_urls(&relays, &self.config.discovery_relays);
        let (previous, previous_own) = {
            let mut settings = lock(&self.settings);
            (
                std::mem::replace(&mut settings.relays, relays),
                std::mem::replace(&mut settings.own, own),
            )
        };
        // Install the new mode before the drain can yield. A cancelled switch
        // cannot let a later send grow admission using the old public settings.
        // `remove_relays_except` sets the allowed and answerable relays before
        // its first await that can yield.
        self.remove_relays_except(&urls).await;
        if let Err(error) = self.add_urls(&urls).await {
            {
                let mut settings = lock(&self.settings);
                settings.relays = previous;
                settings.own = previous_own;
            }
            self.remove_relays_except(&self.base_urls()).await;
            let _ = self.add_urls(&self.base_urls()).await;
            let _ = self.subscribe_presence().await;
            return Err(error);
        }
        self.remove_temporary_relays().await;
        self.subscribe_presence().await?;
        Ok(())
    }

    pub async fn send(&self, to: &PublicKey, message: SignalMessage) -> Result<SendReport> {
        self.require_local_encryption()?;
        if !matches!(message, SignalMessage::Presence { .. }) {
            return Err(SocialError::new(
                ErrorCode::SignalFlow,
                "Invites, responses, sessions and revocations can only be sent through the invite operations.",
            ));
        }
        self.signing_keys()?;
        let (_operation, _) = self.lock_operation("send", None).await;
        self.send_message(to, &message).await
    }

    /// Explicit picked friends only. Validate the entire fan-out before any
    /// discovery, connections or publication. No persistent state is touched.
    pub async fn send_presence(
        &self,
        recipients: &[PublicKey],
        state: PresenceState,
        package_id: Option<String>,
        package_title: Option<String>,
    ) -> Result<PresenceReport> {
        let keys = self.signing_keys()?;
        if recipients.len() > MAX_PRESENCE_RECIPIENTS {
            return Err(super::message::invalid(
                "Online status goes to at most 64 friends.",
            ));
        }
        let (_operation, _) = self.lock_operation("send_presence", None).await;
        if recipients
            .iter()
            .any(|to| !lock(&self.settings).allowlist.contains(to))
        {
            return Err(SocialError::new(
                ErrorCode::SignalNotContact,
                "The recipient is not on your current follow list.",
            ));
        }
        let now = unix_now();
        let message = SignalMessage::Presence {
            v: 1,
            id: super::new_id(),
            sent_at: now,
            // D6: TTL 3 minutes, refreshed every minute by the caller.
            expires_at: now.saturating_add(PRESENCE_SEND_TTL_SECS),
            state,
            package_id,
            package_title,
        };
        message.validate()?;
        // Deduplicate picked friends; at most 64 separately encrypted wraps.
        let wraps = recipients
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|to| seal(keys, &to, &message).map(|wrap| (to, wrap)))
            .collect::<Result<Vec<_>>>()?;
        let started = Instant::now();
        let mut reports = Vec::with_capacity(wraps.len());
        for (to, wrap) in wraps {
            let sent = Instant::now();
            match self.send_wrap(&to, &message, &wrap).await {
                Ok(report) => {
                    log_send(&message, &to, Some(&wrap), Some(&report), None, sent);
                    reports.push(report);
                }
                Err(error) => {
                    log_send(&message, &to, Some(&wrap), None, Some(&error), sent);
                    rec(
                        Level::Warn,
                        "presence.send",
                        None,
                        json!({"state": state, "to": recipients.len(), "sent": reports.len(),
                               "code": error.code, "error": text(&error.to_string()),
                               "ms": diag::ms(started)}),
                    );
                    return Err(error);
                }
            }
        }
        rec(
            Level::Info,
            "presence.send",
            None,
            json!({
                "state": state, "to": reports.len(), "msg": message.id(), "ms": diag::ms(started),
                "reached": reports.iter().filter(|r| !r.accepted_by.is_empty()).count(),
                "relays": reports.iter().map(|r| json!({
                    "to": key(&r.recipient_npub), "accepted": r.accepted_by.len(),
                    "rejected": r.rejected_by.len(), "inbox_source": r.inbox_source,
                })).collect::<Vec<_>>(),
            }),
        );
        Ok(PresenceReport {
            recipients: reports,
        })
    }

    /// Off by default. One live subscription ID across only the owner's read
    /// relays, with no history window. The client transport enforces admission.
    pub async fn start_presence(&self) -> Result<()> {
        let keys = self.signing_keys()?;
        let (_operation, _) = self.lock_operation("start_presence", None).await;
        if self.presence_complete() {
            return Ok(());
        }
        if self.owner_urls(true).is_empty() {
            return Err(SocialError::new(
                ErrorCode::RelayUnreachable,
                "Choose a read relay to receive presence.",
            ));
        }
        if lock(&self.settings).allowlist.len() > MAX_CONTACTS {
            return Err(super::message::invalid(
                "The presence follow list exceeds 5000 contacts.",
            ));
        }
        // Only start_presence reports a presence subscription failure.
        self.reconcile_relays().await?;
        {
            let mut memory = lock(&self.presence_memory);
            if memory.is_none() {
                *memory = Some(PresenceMemory::new(
                    keys.clone(),
                    lock(&self.settings).allowlist.clone(),
                ));
            }
        }
        lock(&self.presence_subscription).enabled = true;
        if let Err(error) = self.subscribe_presence().await {
            self.stop_presence_locked().await;
            return Err(error);
        }
        Ok(())
    }

    pub async fn stop_presence(&self) {
        let (_operation, _) = self.lock_operation("stop_presence", None).await;
        self.stop_presence_locked().await;
    }

    /// Local subscription health only; makes no network request.
    pub fn presence_live(&self) -> bool {
        lock(&self.presence_subscription).live()
    }

    /// Live on every current read relay. A relay that sent CLOSED or dropped
    /// (even if it reconnected) makes this false, so the next start_presence
    /// (the desktop calls it on every refresh) resubscribes on all read relays.
    fn presence_complete(&self) -> bool {
        let live = lock(&self.presence_subscription);
        if !live.live() {
            return false;
        }
        let carriers = lock(&live.carriers);
        self.owner_urls(true)
            .iter()
            .all(|url| RelayUrl::parse(url).is_ok_and(|url| carriers.active.contains(&url)))
    }

    /// Per read relay: whether it carries the presence subscription now, and
    /// if not, why (S7.2a rule 4). Local state only; empty while presence is
    /// off. At most one entry per read relay.
    pub fn presence_relays(&self) -> Vec<PresenceRelay> {
        let live = lock(&self.presence_subscription);
        if !live.enabled {
            return vec![];
        }
        let running = live.task.as_ref().is_some_and(|task| !task.is_finished());
        let carriers = lock(&live.carriers);
        self.owner_urls(true)
            .into_iter()
            .map(|url| {
                let parsed = RelayUrl::parse(&url).ok();
                let is_live = running
                    && carriers.ready
                    && parsed
                        .as_ref()
                        .is_some_and(|url| carriers.active.contains(url));
                let error = (!is_live).then(|| {
                    parsed
                        .as_ref()
                        .and_then(|url| carriers.failed.get(url).cloned())
                        .unwrap_or_else(|| "The presence subscription is not running.".into())
                });
                PresenceRelay {
                    url,
                    live: is_live,
                    error,
                }
            })
            .collect()
    }

    pub fn presence(&self, now: u64) -> Vec<ContactPresence> {
        if self.identity.keys().is_none() {
            return vec![];
        }
        lock(&self.presence_memory)
            .as_mut()
            .map_or_else(Vec::new, |memory| {
                memory.note_expired(now);
                memory.view(now)
            })
    }

    async fn stop_presence_locked(&self) {
        lock(&self.presence_subscription).enabled = false;
        self.close_presence_subscription().await;
        // Keep per-sender replay floors across stop/start. Cached contact state
        // still expires normally; stopping only closes the live subscription.
    }

    async fn close_presence_subscription(&self) {
        let id = {
            let mut live = lock(&self.presence_subscription);
            if let Some(task) = live.task.take() {
                task.abort();
            }
            *lock(&live.carriers) = PresenceCarriers::default();
            // Keep ownership until SDK cleanup completes. Cancellation or a
            // timeout must not orphan IDs and grow the SDK subscription maps.
            live.id.clone()
        };
        if let Some(id) = id {
            let closed = tokio::time::timeout(self.config.timeout, async {
                self.client.unsubscribe(&id).await
            })
            .await;
            if matches!(closed, Ok(Ok(_))) {
                lock(&self.presence_subscription).id = None;
            }
        }
    }

    /// Called with the operation lock, including after a relay mode switch.
    async fn subscribe_presence(&self) -> Result<()> {
        if !lock(&self.presence_subscription).enabled {
            return Ok(());
        }
        self.close_presence_subscription().await;
        if lock(&self.presence_subscription).id.is_some() {
            return Err(SocialError::new(
                ErrorCode::RelayUnreachable,
                "The previous presence subscription could not close in time.",
            ));
        }
        let urls = self.owner_urls(true);
        // Keep the enabled choice while all read relays are disabled; a later
        // set_relays resumes it without making a public/discovery fallback.
        if urls.is_empty() {
            return Ok(());
        }
        let id = SubscriptionId::generate();
        let filter = Filter::new()
            .kind(Kind::Custom(NOSBLOX_PRESENCE_KIND))
            .pubkey(self.identity.public_key())
            .since(Timestamp::from_secs(unix_now()));
        let memory = self.presence_memory.clone();
        let received_id = id.clone();
        let received_filter = filter.clone();
        // ClientNotification has no disconnect status. Use per-relay streams,
        // bounded by the configured relay cap, and retain a terminal sentinel.
        let mut streams = Vec::with_capacity(urls.len());
        let mut active = BTreeSet::new();
        let mut failed = BTreeMap::new();
        let mut relays = HashMap::with_capacity(urls.len());
        for url in &urls {
            if let Ok(Some(relay)) = self.client.relay(url.as_str()).await {
                let url = relay.url().clone();
                active.insert(url.clone());
                relays.insert(url.clone(), relay.clone());
                streams.push(
                    relay
                        .notifications()
                        .map(Some)
                        .chain(futures::stream::once(async { None }))
                        .map(move |notification| (url.clone(), notification))
                        .boxed(),
                );
            } else if let Ok(url) = RelayUrl::parse(url) {
                failed.insert(url, "The relay is not connected.".to_owned());
            }
        }
        let carriers = Arc::new(Mutex::new(PresenceCarriers {
            ready: false,
            active,
            failed,
            signed_in: BTreeSet::new(),
        }));
        let received_carriers = carriers.clone();
        let mut notifications = futures::stream::select_all(streams);
        let auth = self.auth.clone();
        let attempts = lock(&self.presence_subscription).sign_ins.clone();
        lock(&attempts).retain(|url, _| relays.contains_key(url));
        let task = tokio::spawn(async move {
            // S7.2a rule 4. Sign-ins run beside the notification loop, at most
            // one per read relay at a time (16), so a slow one delays nothing.
            let mut sign_ins = futures::stream::FuturesUnordered::new();
            loop {
                let (relay_url, notification) = tokio::select! {
                    next = notifications.next() => match next {
                        Some(next) => next,
                        None => break,
                    },
                    Some(()) = sign_ins.next(), if !sign_ins.is_empty() => continue,
                };
                let wants_sign_in = lock(&received_carriers).observe(
                    &relay_url,
                    &received_id,
                    notification.as_ref(),
                );
                if wants_sign_in
                    && let Some(relay) = relays.get(&relay_url)
                    && let Some(connection) = auth.connection(relay)
                {
                    let earlier = lock(&attempts).get(&relay_url).copied();
                    match earlier {
                        // Once per connection, whatever the relay asks afterwards:
                        // report how that sign-in ended instead of repeating it.
                        // The same while one is running. On an own relay, an
                        // attempt that wrote no AUTH left no entry and is tried
                        // again here.
                        Some((tried, error)) if tried == connection => {
                            lock(&received_carriers)
                                .failed
                                .insert(relay_url.clone(), error.unwrap_or(SIGN_IN_REFUSED).into());
                        }
                        _ => {
                            lock(&attempts)
                                .insert(relay_url.clone(), (connection, Some(SIGN_IN_REQUIRED)));
                            sign_ins.push(presence_sign_in(
                                relay.clone(),
                                auth.clone(),
                                received_filter.clone(),
                                received_id.clone(),
                                received_carriers.clone(),
                                PresenceAttempt {
                                    sign_ins: attempts.clone(),
                                    url: relay_url.clone(),
                                    connection,
                                    ended: false,
                                },
                            ));
                        }
                    }
                }
                // Message includes replays, unlike SDK-deduplicated Event.
                if let Some(RelayNotification::Message { message }) = notification
                    && let RelayMessage::Event {
                        subscription_id,
                        event,
                    } = message.as_ref()
                    && subscription_id.as_ref() == &received_id
                    && lock(&received_carriers).active.contains(&relay_url)
                    && received_filter.match_event(event, MatchEventOptions::new())
                    && let Some(memory) = lock(&memory).as_mut()
                {
                    memory.receive(event, unix_now());
                }
            }
            lock(&received_carriers).active.clear();
        });
        {
            let mut live = lock(&self.presence_subscription);
            live.id = Some(id.clone());
            live.task = Some(task);
            live.carriers = carriers.clone();
        }
        let output = tokio::time::timeout(self.config.timeout, async {
            self.client
                .subscribe(ReqTarget::manual(
                    urls.iter().map(|url| (url.as_str(), vec![filter.clone()])),
                ))
                .with_id(id)
                .await
        })
        .await;
        if let Ok(Ok(report)) = output
            && !report.success.is_empty()
        {
            let mut carriers = lock(&carriers);
            // Never resurrect a relay that sent CLOSED while subscribe awaited.
            let carriers = &mut *carriers;
            for url in &carriers.active {
                if !report.success.contains_key(url) {
                    carriers.failed.entry(url.clone()).or_insert_with(|| {
                        "The relay did not take the presence subscription.".into()
                    });
                }
            }
            carriers
                .active
                .retain(|url| report.success.contains_key(url));
            carriers.ready = true;
            rec(
                Level::Info,
                "presence.subscribe",
                None,
                json!({
                    "live": carriers.active.iter().map(|u| diag::url(u.as_str())).collect::<Vec<_>>(),
                    "failed": carriers.failed.iter().map(|(u, e)| json!({
                        "url": diag::url(u.as_str()), "error": text(e),
                    })).collect::<Vec<_>>(),
                }),
            );
            return Ok(());
        }
        rec(
            Level::Warn,
            "presence.subscribe",
            None,
            json!({"live": [], "error": "No read relay could subscribe to presence."}),
        );
        self.close_presence_subscription().await;
        Err(SocialError::new(
            ErrorCode::RelayUnreachable,
            "No read relay could subscribe to presence.",
        ))
    }

    /// The caller holds the operation lock. This shared send path publishes
    /// first, then saves the sent record and any staged flow changes together.
    async fn send_and_commit(
        &self,
        mut next: StoredSignal,
        to: &PublicKey,
        message: SignalMessage,
        now: u64,
    ) -> Result<SendReport> {
        let report = self.send_message(to, &message).await?;
        next.sent.push(SentRecord {
            message,
            report: report.clone(),
        });
        next.prune(now);
        self.commit(next)?;
        Ok(report)
    }

    /// Transport only; the caller holds the operation lock and owns the commit.
    async fn send_message(&self, to: &PublicKey, message: &SignalMessage) -> Result<SendReport> {
        let started = Instant::now();
        let keys = self.signing_keys()?;
        if !lock(&self.settings).allowlist.contains(to) {
            let error = SocialError::new(
                ErrorCode::SignalNotContact,
                "The recipient is not on your current follow list.",
            );
            log_send(message, to, None, None, Some(&error), started);
            return Err(error);
        }
        // Validation and encryption must finish before discovery or publication.
        let wrap = match seal(keys, to, message) {
            Ok(wrap) => wrap,
            Err(error) => {
                log_send(message, to, None, None, Some(&error), started);
                return Err(error);
            }
        };
        let report = match self.send_wrap(to, message, &wrap).await {
            Ok(report) => report,
            Err(error) => {
                log_send(message, to, Some(&wrap), None, Some(&error), started);
                return Err(error);
            }
        };
        if report.accepted_by.is_empty() {
            let error = crate::auth::every_relay_refused(
                report.rejected_by.iter().map(|f| f.error.as_str()),
            )
            .unwrap_or_else(publish_failed);
            log_send(
                message,
                to,
                Some(&wrap),
                Some(&report),
                Some(&error),
                started,
            );
            return Err(error);
        }
        log_send(message, to, Some(&wrap), Some(&report), None, started);
        Ok(report)
    }

    async fn send_wrap(
        &self,
        to: &PublicKey,
        message: &SignalMessage,
        wrap: &Event,
    ) -> Result<SendReport> {
        self.reconcile().await?;
        // Presence is live and refreshed, so it stops waiting for slow relays
        // shortly after one relay answers (lookup) or accepts (publish).
        let settle = matches!(message, SignalMessage::Presence { .. })
            .then(|| presence_settle(self.config.timeout));
        let started = Instant::now();
        let (selected, source) = self.inbox_relays(to, settle).await;
        let inbox_relays_ms = diag::ms(started);
        if enabled(Level::Debug) && (settle.is_none() || inbox_relays_ms >= 50) {
            rec(
                Level::Debug,
                "signal.inbox.lookup",
                diag::corr(message),
                json!({
                    "type": diag::type_name(message), "inbox_source": source,
                    "inbox_relays_ms": inbox_relays_ms,
                }),
            );
        }
        // Private write relays ride along; only a relay the recipient reads may end
        // the presence wait early (S8.1 wave 2, N1).
        let urls = if source == "private" {
            selected.clone()
        } else {
            self.with_private_writes(selected.clone())
        };
        let _temporary_policy = self.policy.scope();
        // Restores the courier to "no relay allowed" if this send is cancelled.
        let _courier_policy = self.courier_policy.scope();
        let published = async {
            self.add_urls(&urls).await?;
            self.add_courier_urls(&urls).await?;
            self.publish(wrap, urls, settle.map(|settle| (settle, &selected)))
                .await
        }
        .await;
        self.remove_temporary_relays().await;
        let (accepted_by, rejected_by) = published?;
        Ok(SendReport {
            message_id: message.id().to_owned(),
            recipient_npub: npub(to),
            accepted_by,
            rejected_by,
            inbox_source: source.into(),
        })
    }

    /// Opt in for one private internet seat by naming a private read/write
    /// relay already configured on both devices. No discovery or durable send.
    pub async fn publish_internet_frame(
        &self,
        relay: &str,
        route: &InternetRoute,
        role: InternetRole,
        sealed: String,
    ) -> Result<()> {
        let (_operation, _) = self.lock_operation("internet-publish", None).await;
        let (from, to) = route.peers(role);
        let (keys, now) = self.internet_authority(relay, from, to)?;
        let wrap = route.seal_frame(&self.invites(), keys, role, sealed, now)?;
        self.publish_internet_wrap(relay, &wrap).await
    }

    /// Opt-in host grant for an already verified assignment. Only opaque
    /// NIP-59 ciphertext reaches the relay; return admission secrets to the caller in
    /// memory after acknowledgment. Failure consumes the attempt: abandon this
    /// seat rather than regenerating its key after an ambiguous publication.
    pub async fn publish_seat_grant(
        &self,
        relay: &str,
        route: &mut InternetRoute,
        game_join_code: &GameJoinCode,
    ) -> Result<SeatGrant> {
        let (_operation, _) = self.lock_operation("internet-grant-publish", None).await;
        let (host, guest) = route.peers(InternetRole::Answer);
        let (keys, now) = self.internet_authority(relay, host, guest)?;
        let book = self.invites();
        let assignment = route.assignment();
        let invite = book
            .hosted
            .iter()
            .find(|invite| invite.invite_id == assignment.invite_id && invite.invitee == guest)
            .ok_or_else(|| {
                super::message::invalid("The private seat needs a current accepted invite.")
            })?;
        self.check_seat_claim(host, &invite.invite_id, now)?;
        let (wrap, grant) = route.issue_seat_grant(&book, keys, game_join_code, now)?;
        self.record_seat_claim(host, &invite.invite_id, invite.expires_at);
        self.publish_internet_wrap(relay, &wrap).await?;
        Ok(grant)
    }

    async fn publish_internet_wrap(&self, relay: &str, wrap: &Event) -> Result<()> {
        let (accepted, refused) = self
            .publish(wrap, BTreeSet::from([relay.into()]), None)
            .await?;
        if accepted.is_empty() {
            return Err(
                crate::auth::every_relay_refused(refused.iter().map(|r| r.error.as_str()))
                    .unwrap_or_else(publish_failed),
            );
        }
        Ok(())
    }

    /// Obtain a volatile TURN lease only for the current, granted private seat.
    /// Do not hold the social operation lock while TLS is in flight: revoking
    /// the invitation must still be able to complete during the request.
    pub async fn request_internet_turn(
        &self,
        relay: &str,
        route: &InternetRoute,
        endpoint: &BrokerEndpoint,
    ) -> Result<TurnCredentials> {
        let local = self.signing_keys()?.public_key();
        let (host, guest) = route.peers(InternetRole::Answer);
        let peer = if local == host { guest } else { host };
        let (keys, _) = self.internet_authority(relay, local, peer)?;
        let credentials = route.request_turn(&self.invites(), keys, endpoint).await?;
        let (_, now) = self.internet_authority(relay, local, peer)?;
        if !route.allowed(&self.invites(), local, now) {
            return Err(super::message::invalid(
                "The private internet seat is no longer authorized.",
            ));
        }
        Ok(credentials)
    }

    /// One bounded private-relay search using the existing authorized Nostr
    /// fetch path. Never starts a background worker, updates the invitation
    /// book, or persists the returned controller ciphertext.
    pub async fn fetch_internet_frame(
        &self,
        relay: &str,
        route: &mut InternetRoute,
        role: InternetRole,
    ) -> Result<Option<String>> {
        let (_operation, _) = self.lock_operation("internet-fetch", None).await;
        let (from, to) = route.peers(role);
        let (keys, now) = self.internet_authority(relay, to, from)?;
        let book = self.invites();
        if !route.allowed(&book, to, now) {
            return Err(super::message::invalid(
                "The private internet seat is not authorized.",
            ));
        }
        if route.consumed() {
            return Ok(None);
        }
        self.fetch_internet_wrap(relay, to, from, now, |event, now| {
            route.open_frame(&book, keys, role, event, now).ok()
        })
        .await
    }

    /// One bounded private fetch for a guest with the exact pending assignment.
    /// No admission secret goes to the ordinary inbox or is retained on disk.
    pub async fn fetch_seat_grant(
        &self,
        relay: &str,
        route: &mut InternetRoute,
    ) -> Result<Option<SeatGrant>> {
        let (_operation, _) = self.lock_operation("internet-grant-fetch", None).await;
        let (host, guest) = route.peers(InternetRole::Answer);
        let (keys, now) = self.internet_authority(relay, guest, host)?;
        let book = self.invites();
        if !route.allowed(&book, guest, now) {
            return Err(super::message::invalid(
                "The private internet seat is not authorized.",
            ));
        }
        if route.grant_consumed() {
            return Ok(None);
        }
        let assignment = route.assignment();
        let invite = self.claimable_seat(
            &book,
            host,
            &assignment.invite_id,
            &assignment.package_id,
            now,
        )?;
        let key = self
            .fetch_internet_wrap(relay, guest, host, now, |event, now| {
                route.open_seat_grant(&book, keys, event, now).ok()
            })
            .await?;
        if key.is_some() {
            self.record_seat_claim(invite.host, &invite.invite_id, invite.expires_at);
        }
        Ok(key)
    }

    /// Learn the non-secret assignment and volatile admission secrets together, only
    /// after decrypting an authenticated grant from an existing accepted host.
    pub async fn fetch_seat_assignment(
        &self,
        relay: &str,
        host: PublicKey,
        invite_id: &str,
        package_id: &str,
    ) -> Result<Option<(InternetRoute, SeatGrant)>> {
        let (_operation, _) = self.lock_operation("internet-assignment-fetch", None).await;
        let guest = self.identity.public_key();
        let (keys, now) = self.internet_authority(relay, guest, host)?;
        let book = self.invites();
        let invite = self.claimable_seat(&book, host, invite_id, package_id, now)?;
        let assignment = self
            .fetch_internet_wrap(relay, guest, host, now, |event, now| {
                InternetRoute::receive_assignment(invite, keys, event, now).ok()
            })
            .await?;
        if assignment.is_some() {
            self.record_seat_claim(invite.host, &invite.invite_id, invite.expires_at);
        }
        Ok(assignment)
    }

    // Called under the existing operation lock; a failed reply never reserves a slot.
    fn claimable_seat<'a>(
        &self,
        book: &'a InviteBook,
        host: PublicKey,
        invite_id: &str,
        package_id: &str,
        now: u64,
    ) -> Result<&'a ReceivedInvite> {
        let invite = book
            .received
            .iter()
            .find(|invite| {
                invite.host == host
                    && invite.invite_id == invite_id
                    && invite.package_id == package_id
                    && invite.expires_at > now
                    && invite.state == super::ReceivedInviteState::Accepted
            })
            .ok_or_else(|| {
                super::message::invalid("The private seat needs a current accepted invite.")
            })?;
        self.check_seat_claim(host, invite_id, now)?;
        Ok(invite)
    }

    fn check_seat_claim(&self, host: PublicKey, invite_id: &str, now: u64) -> Result<()> {
        let mut claims = lock(&self.seat_claims);
        claims.retain(|_, expires| *expires > now);
        if claims.contains_key(&(host, invite_id.into())) || claims.len() >= super::INVITE_CAPACITY
        {
            return Err(super::message::invalid(
                "A new private seat cannot be assigned to this invite.",
            ));
        }
        Ok(())
    }

    fn record_seat_claim(&self, host: PublicKey, invite_id: &str, expires_at: u64) {
        lock(&self.seat_claims).insert((host, invite_id.into()), expires_at);
    }

    async fn fetch_internet_wrap<T>(
        &self,
        relay: &str,
        own: PublicKey,
        peer: PublicKey,
        now: u64,
        mut open: impl FnMut(&Event, u64) -> Option<T>,
    ) -> Result<Option<T>> {
        // NIP-59 intentionally randomizes the outer timestamp. Filter only
        // on the existing gift-wrap kind, recipient and privacy-safe window.
        let start = now.saturating_sub(WRAP_EXPIRATION_SECS);
        let filter = Filter::new()
            .kind(Kind::GiftWrap)
            .pubkey(own)
            .since(Timestamp::from_secs(start))
            .until(Timestamp::from_secs(now));
        let fetched = self
            .fetch(
                BTreeSet::from([relay.into()]),
                filter,
                Some(start),
                Gate::Player,
            )
            .await;
        if fetched.answered.is_empty() {
            return Err(crate::auth::every_relay_refused(
                fetched.failed.iter().map(|r| r.error.as_str()),
            )
            .unwrap_or_else(|| {
                SocialError::new(
                    ErrorCode::RelayUnreachable,
                    "The private internet relay did not answer.",
                )
            }));
        }
        let (_, now) = self.internet_authority(relay, own, peer)?;
        let found = fetched
            .events
            .into_values()
            .find_map(|event| open(&event, now));
        if found.is_none() && fetched.truncated {
            return Err(SocialError::new(
                ErrorCode::RelayUnreachable,
                "The private internet relay did not complete the request.",
            ));
        }
        Ok(found)
    }

    fn internet_authority(
        &self,
        relay: &str,
        own: PublicKey,
        peer: PublicKey,
    ) -> Result<(&Keys, u64)> {
        let keys = self.signing_keys()?;
        let settings = lock(&self.settings);
        if !settings
            .relays
            .iter()
            .any(|r| r.private && r.read && r.write && r.url == relay)
        {
            return Err(SocialError::new(
                ErrorCode::InvalidRelayUrl,
                "Choose an existing private read/write relay for this internet seat.",
            ));
        }
        if keys.public_key() != own || !settings.allowlist.contains(&peer) {
            return Err(SocialError::new(
                ErrorCode::SignalNotContact,
                "The internet seat is not addressed to your current contact.",
            ));
        }
        drop(settings);
        let wall = (self.clock)();
        let floor = lock(&self.state).high_water_now;
        if floor.saturating_sub(wall) > MAX_FUTURE_SKEW_SECS {
            return Err(clock_behind(wall, floor));
        }
        Ok((keys, wall.max(floor)))
    }

    #[allow(clippy::too_many_arguments)] // The typed invite schema is the public operation.
    pub async fn invite(
        &self,
        to: &PublicKey,
        package_id: String,
        package_version: String,
        package_sha256: Option<String>,
        note: Option<String>,
        ttl_secs: u64,
    ) -> Result<(HostedInvite, SendReport)> {
        self.send_flow("send", None, |book, now| {
            let (message, entry) = book.create_invite(
                *to,
                package_id,
                package_version,
                package_sha256,
                note,
                ttl_secs,
                now,
            )?;
            Ok((message, entry.invitee, entry))
        })
        .await
    }

    pub async fn respond(
        &self,
        invite_id: &str,
        accept: bool,
    ) -> Result<(ReceivedInvite, SendReport)> {
        let action = if accept { "accept" } else { "decline" };
        self.send_flow(action, Some(invite_id), |book, now| {
            let (message, entry) = if accept {
                book.accept(invite_id, now)?
            } else {
                book.decline(invite_id, now)?
            };
            Ok((message, entry.host, entry))
        })
        .await
    }

    pub async fn send_session(
        &self,
        invite_id: &str,
        descriptor: SessionDescriptor,
    ) -> Result<(HostedInvite, SendReport)> {
        self.send_flow("session", Some(invite_id), |book, now| {
            let (message, entry) = book.send_session(invite_id, descriptor, now)?;
            Ok((message, entry.invitee, entry))
        })
        .await
    }

    pub async fn revoke(
        &self,
        invite_id: &str,
        reason: Option<String>,
    ) -> Result<(HostedInvite, SendReport)> {
        self.send_flow("revoke", Some(invite_id), |book, now| {
            let (message, entry) = book.revoke(invite_id, reason, now)?;
            Ok((message, entry.invitee, entry))
        })
        .await
    }

    async fn send_flow<T>(
        &self,
        action: &'static str,
        invite_id: Option<&str>,
        build: impl FnOnce(
            &mut InviteBook,
            u64,
        ) -> std::result::Result<(SignalMessage, PublicKey, T), FlowError>,
    ) -> Result<(T, SendReport)> {
        let result = self.send_flow_inner(action, invite_id, build).await;
        if let Err(error) = &result {
            rec(
                Level::Warn,
                flow_event(action),
                invite_id,
                json!({"result": error.code, "error": text(&error.to_string()), "direction": "out"}),
            );
        }
        result
    }

    async fn send_flow_inner<T>(
        &self,
        action: &'static str,
        invite_id: Option<&str>,
        build: impl FnOnce(
            &mut InviteBook,
            u64,
        ) -> std::result::Result<(SignalMessage, PublicKey, T), FlowError>,
    ) -> Result<(T, SendReport)> {
        self.signing_keys()?;
        let (_operation, op_wait) = self.lock_operation(action, invite_id).await;
        let mut next = lock(&self.state).clone();
        let wall = (self.clock)();
        let floor = next.high_water_now;
        // Recipients refuse a sentAt more than the skew ahead of their clock,
        // so never stamp outgoing messages with the floor. A floor further
        // ahead than the skew means one of the two clocks was wrong, and the
        // floor would treat fresh entries stamped now as already expired.
        if floor.saturating_sub(wall) > MAX_FUTURE_SKEW_SECS {
            return Err(clock_behind(wall, floor));
        }
        // The floor remains the expiry clock: entries it has expired stay
        // expired for the builders, which then stamp with the wall clock.
        next.invites.expire(floor);
        // InviteBook builders mutate their book. Only this staged clone changes
        // until the shared send path has a relay acceptance and a durable save.
        let (message, to, entry) = build(&mut next.invites, wall).map_err(flow_error)?;
        let sent = enabled(Level::Info).then(|| message.clone());
        let report = self
            .send_and_commit(next, &to, message, wall.max(floor))
            .await?;
        if let Some(message) = sent {
            self.log_flow_send(action, &message, &to, &report, wall, op_wait);
        }
        Ok((entry, report))
    }

    /// Local bookkeeping only; never sends a message or launches a game.
    pub async fn mark_joined(&self, invite_id: &str) -> Result<ReceivedInvite> {
        self.require_local_encryption()?;
        let (_operation, _) = self.lock_operation("mark_joined", Some(invite_id)).await;
        let mut next = lock(&self.state).clone();
        let now = unix_now().max(next.high_water_now);
        let entry = match next.invites.mark_joined(invite_id, now).map_err(flow_error) {
            Ok(entry) => entry,
            Err(error) => {
                rec(
                    Level::Warn,
                    "invite.joined",
                    Some(invite_id),
                    json!({"result": error.code, "error": text(&error.to_string())}),
                );
                return Err(error);
            }
        };
        next.prune(now);
        self.commit(next)?;
        rec(
            Level::Info,
            "invite.joined",
            Some(invite_id),
            json!({
                "from": key(&entry.host.to_hex()), "package": entry.package_id,
                "age_s": self.received_sent_at(invite_id, &entry.host).map(|at| now.saturating_sub(at)),
            }),
        );
        Ok(entry)
    }

    /// Cached flow state; no network access or implicit state changes.
    pub fn invites(&self) -> InviteBook {
        lock(&self.state).invites.clone()
    }

    /// Recover after correcting a fast PC clock. Only an ahead floor changes;
    /// a floor at or behind the wall clock is left untouched. This never prunes
    /// replay ids or rewinds invite states already expired by the old floor.
    /// Refuse rather than queue behind an in-flight signaling transaction.
    pub fn reset_clock_floor(&self) -> Result<()> {
        let mut operation = self.operation.try_lock().map_err(|_| {
            SocialError::new(
                ErrorCode::SignalFlow,
                "Signaling is busy. Try resetting its clock again when it finishes.",
            )
        })?;
        *operation = Some("reset_clock_floor");
        let mut next = lock(&self.state).clone();
        let wall = (self.clock)();
        if next.high_water_now <= wall {
            return Ok(());
        }
        next.high_water_now = wall;
        self.commit(next)
    }

    pub async fn sync_inbox(&self) -> Result<InboxReport> {
        self.sync_inbox_at((self.clock)()).await
    }

    /// `sync_inbox`, with the diagnostics purpose (`manual`, `live-wake`,
    /// `details-watch`, `before-join`, …) and the caller's operation ID, so the
    /// records of this scan carry them (docs/design/diagnostics.md 4.4).
    pub async fn sync_inbox_with(&self, purpose: &str, op: Option<&str>) -> Result<InboxReport> {
        diag::with_op_purpose(op, purpose, self.sync_inbox()).await
    }

    /// `check_inbox`, with a diagnostics purpose and operation ID.
    pub async fn check_inbox_with(&self, purpose: &str, op: Option<&str>) -> Result<InboxReport> {
        diag::with_op_purpose(op, purpose, self.check_inbox()).await
    }

    /// Clock injection for deterministic policy tests. Production uses sync_inbox.
    #[doc(hidden)]
    pub async fn sync_inbox_at(&self, now: u64) -> Result<InboxReport> {
        self.signing_keys()?;
        let (_operation, op_wait) = self.lock_operation("sync_inbox_at", None).await;
        self.sync_inbox_locked(now, Gate::Player, op_wait).await
    }

    /// Relay budget (2026-11-30): the inbox check for pollers. It scans the
    /// relays (as `sync_inbox`) only when the live gift-wrap subscription saw a
    /// new wrap, when a read relay has no live subscription (at most every
    /// 30 s), or every 5 minutes as a safety net; otherwise it answers from
    /// saved state with no relay request. A relay that answered
    /// `rate-limited:` is left alone until its back-off ends, and that refusal
    /// is an error only once no scan has succeeded for 3 minutes and the
    /// subscription is not live. A watch-only identity is refused as by sync.
    pub async fn check_inbox(&self) -> Result<InboxReport> {
        self.check_inbox_at((self.clock)()).await
    }

    /// Clock injection for deterministic policy tests. Production uses check_inbox.
    #[doc(hidden)]
    pub async fn check_inbox_at(&self, now: u64) -> Result<InboxReport> {
        self.signing_keys()?;
        let (_operation, op_wait) = self.lock_operation("check_inbox_at", None).await;
        let urls = self.owner_urls(true);
        let (state, live) = {
            let live = lock(&self.live_inbox);
            let covered = live.running() && live.urls == urls && lock(&live.state).covers(&urls);
            (live.state.clone(), covered)
        };
        let wake = lock(&state).wake;
        let reachable = self.inbox_reachable(&urls).await;
        let backed_off = inbox_backed_off(&urls).is_some();
        let started = Instant::now();
        let due = lock(&self.inbox_schedule).due(started, live, wake, reachable, backed_off);
        let mut outcome = None;
        match due {
            Err(skip) => {
                rec(
                    if skip == live::Skip::NotDue {
                        Level::Debug
                    } else {
                        Level::Info
                    },
                    "signal.sync.skip",
                    None,
                    json!({
                        "reason": skip.reason(), "live": live, "wake": wake,
                        "purpose": diag::purpose().unwrap_or_else(|| "check".into()),
                        "op_wait_ms": op_wait.ms, "prev_op": op_wait.previous,
                    }),
                );
                if skip == live::Skip::Offline {
                    // As the scan that could not start said before (LX9).
                    outcome = Some(Err(SocialError::new(
                        ErrorCode::RelayUnreachable,
                        "No inbox relay is connected; nosblox is reconnecting. Your saved messages have not changed.",
                    )));
                }
            }
            Ok(scan) => {
                lock(&state).wake = false;
                match self.sync_inbox_locked(now, Gate::Background, op_wait).await {
                    Ok(report) => {
                        lock(&self.inbox_schedule).wake_answered();
                        outcome = Some(Ok(report));
                    }
                    Err(error) => {
                        if wake {
                            lock(&state).wake = true;
                            lock(&self.inbox_schedule).wake_failed(Instant::now(), scan);
                        }
                        let quiet = error.code == ErrorCode::RelayRateLimited
                            && (live || lock(&self.inbox_schedule).quiet(started));
                        if quiet {
                            rec(
                                Level::Info,
                                "signal.sync.quiet",
                                None,
                                json!({"code": error.code, "live": live,
                                       "note": "rate-limited background check answered from saved state"}),
                            );
                        } else {
                            outcome = Some(Err(error));
                        }
                    }
                }
            }
        }
        self.ensure_live_inbox(&urls).await;
        outcome.unwrap_or_else(|| Ok(self.saved_inbox_report(&urls)))
    }

    /// LX9: waits until the live inbox wants a scan that a check would run
    /// now, or `max` passed. True when it does: a wrap arrived, the
    /// subscription dropped, or a read relay came back after a drop; and a
    /// read relay is connected and not in back-off, no failed scan for this
    /// wake is pausing, and the wake limit has room. A poller calls this in
    /// place of its sleep, then `check_inbox`: a wake is scanned at once
    /// instead of at the next poll. No relay request.
    pub async fn wait_inbox_wake(&self, max: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + max;
        loop {
            let (notify, state) = {
                let live = lock(&self.live_inbox);
                (live.notify.clone(), live.state.clone())
            };
            // Registered before the flag is read, so a wake in between is not lost.
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let mut until = deadline;
            let urls = self.owner_urls(true);
            if lock(&state).wake && self.inbox_reachable(&urls).await {
                if let Some(left) = inbox_backed_off(&urls) {
                    // Every read relay is in back-off: a check would send nothing.
                    until = until.min(tokio::time::Instant::now() + left);
                } else {
                    let free = lock(&self.inbox_schedule).wake_free_at(Instant::now());
                    match free {
                        None => return true,
                        Some(at) => until = until.min(tokio::time::Instant::from_std(at)),
                    }
                }
            }
            tokio::select! {
                () = &mut notified => {}
                () = tokio::time::sleep_until(until) => {
                    if until >= deadline {
                        return false;
                    }
                }
            }
        }
    }

    /// Whether a scan of `urls` could start now: one of them is connected, or
    /// idle so the scan connects it. False while every one is disconnected
    /// (the SDK's reconnect loop owns it; a scan's connect does nothing then)
    /// or connecting. No relay request.
    async fn inbox_reachable(&self, urls: &BTreeSet<String>) -> bool {
        if urls.is_empty() {
            return true;
        }
        for url in urls {
            let Ok(Some(relay)) = self.client.relay(url.as_str()).await else {
                return true;
            };
            if !matches!(
                relay.status(),
                RelayStatus::Disconnected
                    | RelayStatus::Connecting
                    | RelayStatus::Banned
                    | RelayStatus::Shutdown
            ) {
                return true;
            }
        }
        false
    }

    /// Tests only: the safety-scan period (5 minutes), the least time between
    /// background scans while a relay has no live subscription (30 s) and how
    /// long a rate-limited background check stays quiet (3 minutes).
    #[doc(hidden)]
    pub fn set_inbox_schedule(&self, safety: Duration, unlive: Duration, quiet: Duration) {
        lock(&self.inbox_schedule).set(safety, unlive, quiet);
    }

    /// Read relays whose live inbox subscription is up now. No network.
    pub fn live_inbox_relays(&self) -> Vec<String> {
        let live = lock(&self.live_inbox);
        if !live.running() {
            return vec![];
        }
        let state = lock(&live.state);
        live.urls
            .iter()
            .filter(|url| RelayUrl::parse(url).is_ok_and(|url| state.active.contains(&url)))
            .cloned()
            .collect()
    }

    /// A check that made no relay request: nothing new, the live relays as
    /// answered and the relays in back-off as rate-limited.
    fn saved_inbox_report(&self, urls: &BTreeSet<String>) -> InboxReport {
        let answered = self.live_inbox_relays();
        let failed = urls
            .iter()
            .filter(|url| !answered.contains(url) && busy::busy_for(url).is_some())
            .map(|url| failure(url.clone(), RATE_LIMITED))
            .collect();
        InboxReport {
            accepted: 0,
            rejected: BTreeMap::new(),
            flow_applied: 0,
            flow_refused: BTreeMap::new(),
            answered,
            failed,
            relays: vec![],
            truncated: false,
        }
    }

    async fn close_live_inbox(&self) {
        let id = {
            let mut live = lock(&self.live_inbox);
            if let Some(task) = live.task.take() {
                task.abort();
            }
            lock(&live.state).reset_connections();
            live.urls.clear();
            live.id.clone()
        };
        if let Some(id) = id {
            let closed = tokio::time::timeout(self.config.timeout, async {
                self.client.unsubscribe(&id).await
            })
            .await;
            if matches!(closed, Ok(Ok(_))) {
                lock(&self.live_inbox).id = None;
            }
        }
    }

    /// Opens the live inbox subscription on each read relay that lacks one and
    /// may be asked now: not in back-off, not waiting for a sign-in scan, and
    /// connected (a scan connects). The caller holds the operation lock.
    async fn ensure_live_inbox(&self, urls: &BTreeSet<String>) {
        if urls.is_empty() {
            self.close_live_inbox().await;
            return;
        }
        let restart = {
            let live = lock(&self.live_inbox);
            !live.running() || live.urls != *urls
        };
        if restart {
            self.close_live_inbox().await;
            if lock(&self.live_inbox).id.is_some() {
                // The old subscription could not close in time; try next check.
                return;
            }
            let mut relays = Vec::with_capacity(urls.len());
            for url in urls {
                if let Ok(Some(relay)) = self.client.relay(url.as_str()).await {
                    relays.push((relay.url().clone(), relay));
                }
            }
            let id = SubscriptionId::generate();
            let filter = Filter::new()
                .kind(Kind::GiftWrap)
                .pubkey(self.identity.public_key())
                .since(Timestamp::from_secs(
                    unix_now().saturating_sub(live::LIVE_LOOKBACK_SECS),
                ))
                .limit(live::LIVE_REPLAY_LIMIT);
            rec(
                Level::Info,
                "signal.live",
                None,
                json!({
                    "step": "start", "sub": id.to_string(),
                    "relays": urls.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                    "connected": relays.len(),
                }),
            );
            let mut live = lock(&self.live_inbox);
            lock(&live.state).reset_connections();
            live.task = Some(live::spawn_listener(
                relays,
                live::Listener {
                    id: id.clone(),
                    filter: filter.clone(),
                    state: live.state.clone(),
                    notify: live.notify.clone(),
                    auth: self.auth.clone(),
                    timeout: self.config.timeout,
                },
            ));
            live.id = Some(id);
            live.filter = Some(filter);
            live.urls = urls.clone();
        }
        let (id, filter, state) = {
            let live = lock(&self.live_inbox);
            (live.id.clone(), live.filter.clone(), live.state.clone())
        };
        let (Some(id), Some(filter)) = (id, filter) else {
            return;
        };
        let now = Instant::now();
        let due: Vec<RelayUrl> = {
            let mut state = lock(&state);
            urls.iter()
                .filter_map(|url| RelayUrl::parse(url).ok())
                .filter(|url| {
                    state.expire_pending(url, now, self.config.timeout);
                    state.due(url, now)
                })
                .collect()
        };
        for url in due {
            let Ok(Some(relay)) = self.client.relay(&url).await else {
                continue;
            };
            if !relay.status().is_connected() {
                continue;
            }
            lock(&state).sent(&url, now);
            let sent = tokio::time::timeout(
                self.config.timeout,
                relay.subscribe(vec![filter.clone()]).with_id(id.clone()),
            )
            .await;
            let failed = !matches!(sent, Ok(Ok(_)));
            rec(
                if failed { Level::Info } else { Level::Debug },
                "signal.live",
                None,
                json!({
                    "step": if failed { "subscribe-failed" } else { "subscribe" },
                    "url": diag::url(url.as_str()), "sub": id.to_string(),
                    "error": match &sent {
                        Ok(Ok(_)) => None,
                        Ok(Err(error)) => Some(text(&error.to_string())),
                        Err(_) => Some("timed out".to_owned()),
                    },
                }),
            );
            if failed {
                lock(&state).not_sent(&url, now);
            }
        }
    }

    /// The scan behind `sync_inbox` and `check_inbox`; the caller holds the
    /// operation lock.
    async fn sync_inbox_locked(
        &self,
        now: u64,
        gate: Gate,
        op_wait: LockWait,
    ) -> Result<InboxReport> {
        let op = diag::op().unwrap_or_else(|| nosblox_diag::new_id("sync"));
        diag::with_op(op.clone(), async {
            let purpose = diag::purpose().unwrap_or_else(|| {
                match gate {
                    Gate::Player => "manual",
                    Gate::Background => "check",
                }
                .into()
            });
            rec(
                Level::Info,
                "signal.sync.start",
                None,
                json!({
                    "purpose": purpose,
                    "op_wait_ms": op_wait.ms,
                    "prev_op": op_wait.previous,
                    "window_start": unix(now.saturating_sub(WRAP_EXPIRATION_SECS)),
                    "relays": self.owner_urls(true).iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                    "live": self.live_inbox_relays().iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                    "allowlist": lock(&self.settings).allowlist.len(),
                }),
            );
            let mut guard = SyncGuard {
                op,
                started: Instant::now(),
                done: false,
            };
            let result = self.scan_inbox(now, gate).await;
            guard.done = true;
            log_sync_done(&result, guard.started);
            result
        })
        .await
    }

    async fn scan_inbox(&self, now: u64, gate: Gate) -> Result<InboxReport> {
        let keys = self.signing_keys()?;
        let mut next = lock(&self.state).clone();
        if next.high_water_now.saturating_sub(now) > MAX_FUTURE_SKEW_SECS {
            return Err(clock_behind(now, next.high_water_now));
        }
        self.reconcile().await?;
        let now = now.max(next.high_water_now);
        let allowlist = lock(&self.settings).allowlist.clone();
        // No scanned-time cursor is stored, even after EOSE: the SDK can hide
        // subscription-channel lag, and a relay can omit events (R2). Rescan the
        // entire three-day window on every call; persisted replay keys handle
        // already accepted messages. high_water_now is only an expiry clock floor.
        let window_start = now.saturating_sub(WRAP_EXPIRATION_SECS);
        let filter = Filter::new()
            .kind(Kind::GiftWrap)
            .pubkey(self.identity.public_key())
            .since(Timestamp::from_secs(window_start))
            .until(Timestamp::from_secs(now));
        let scan_started = Instant::now();
        let fetched = self
            .fetch(self.owner_urls(true), filter, Some(window_start), gate)
            .await;
        if fetched.answered.is_empty() {
            lock(&self.inbox_schedule).scanned(scan_started, false);
            return Err(crate::auth::every_relay_refused(
                fetched.failed.iter().map(|f| f.error.as_str()),
            )
            .unwrap_or_else(|| {
                SocialError::new(
                    ErrorCode::RelayUnreachable,
                    "No inbox relay answered in time. Your saved messages have not changed.",
                )
            }));
        }
        // Conservatively process partial deliveries only once at least one
        // relay has answered with EOSE. All deliveries still pass the Inbox's
        // authentication and replay checks. Without EOSE, even pruning and the
        // high-water clock remain unchanged on disk and in memory.
        next.prune(now);
        let mut inbox = Inbox::with_replay_entries(keys.clone(), allowlist, next.replay_entries()?)
            .map_err(|_| {
                SocialError::new(
                    ErrorCode::SignalStateCorrupt,
                    "Saved inbox replay history is invalid.",
                )
            })?;
        let mut report = InboxReport {
            accepted: 0,
            rejected: BTreeMap::new(),
            flow_applied: 0,
            flow_refused: BTreeMap::new(),
            answered: fetched.answered,
            failed: fetched.failed,
            relays: fetched.relays,
            truncated: fetched.truncated,
        };
        let mut newly_accepted = vec![];
        let mut traces = vec![];
        let tracing = enabled(Level::Info);
        let seen: Vec<EventId> = fetched.events.values().map(|event| event.id).collect();
        for event in fetched.events.into_values() {
            // Live ephemeral wraps are never inbox messages, even if a relay
            // violates the stored request filter.
            if event.kind == Kind::Custom(NOSBLOX_PRESENCE_KIND) {
                continue;
            }
            let (result, peek) = inbox.accept_traced(&event, now);
            match result {
                Ok(accepted) => {
                    if tracing {
                        traces.push(WrapTrace::new(
                            &event,
                            "accepted".into(),
                            Some((accepted.sender, &accepted.message)),
                        ));
                    }
                    report.accepted += 1;
                    next.received.push(StoredMessage {
                        sender: accepted.sender.to_hex(),
                        wrap_id: event.id.to_hex(),
                        message: accepted.message.clone(),
                    });
                    newly_accepted.push(accepted);
                }
                Err(rejection) => {
                    // S1's stable Display prefix is the typed rejection code.
                    let text = rejection.to_string();
                    let code = text.split_once(':').map_or(text.as_str(), |(code, _)| code);
                    if tracing {
                        traces.push(WrapTrace::new(
                            &event,
                            code.to_owned(),
                            peek.as_ref().map(|(sender, message)| (*sender, message)),
                        ));
                    }
                    *report.rejected.entry(code.to_owned()).or_default() += 1;
                }
            }
        }
        let mut flow = FlowTrace::default();
        // A full invite or pending-revocation list is temporary. Like a full
        // replay set, it must not consume the message: forget its replay key
        // and stored copy so the next sync applies it once space is free.
        for (sender, id) in apply_flow_traced(
            &mut next.invites,
            newly_accepted,
            now,
            &mut report,
            &mut flow,
        ) {
            inbox.forget(&sender, &id);
            let sender = sender.to_hex();
            next.received
                .retain(|entry| entry.sender != sender || entry.message.id() != id);
            report.accepted -= 1;
        }
        next.set_replay(inbox.replay_entries());
        next.prune(now);
        let committed = self.commit(next);
        log_wraps(&traces, &flow);
        committed?;
        flow.changes.emit();
        lock(&self.inbox_schedule).scanned(scan_started, true);
        let state = lock(&self.live_inbox).state.clone();
        lock(&state).scanned(seen, &report.answered);
        Ok(report)
    }

    /// Cached display history, newest first. This view never prunes replay keys.
    pub fn messages(&self) -> Vec<StoredMessage> {
        let state = lock(&self.state);
        let now = unix_now().max(state.high_water_now);
        state
            .received
            .iter()
            .filter(|entry| entry.message.expires_at() > now)
            .cloned()
            .collect()
    }

    pub fn sent(&self) -> Vec<SentRecord> {
        let state = lock(&self.state);
        let now = unix_now().max(state.high_water_now);
        state
            .sent
            .iter()
            .filter(|entry| entry.message.expires_at() > now)
            .cloned()
            .collect()
    }

    pub async fn shutdown(&self) {
        let (_operation, _) = self.lock_operation("shutdown", None).await;
        self.stop_presence_locked().await;
        self.close_live_inbox().await;
        *lock(&self.presence_memory) = None;
        self.policy.shutdown().await;
        self.client.shutdown().await;
        self.courier_policy.shutdown().await;
        self.courier.shutdown().await;
        self.logger.finish().await;
        self.courier_logger.finish().await;
    }

    fn require_local_encryption(&self) -> Result<()> {
        if matches!(self.identity, LoadedIdentity::Remote(_)) {
            return Err(SocialError::new(
                ErrorCode::IdentityRemote,
                "Invites need a key on this PC for now. Your signer app cannot encrypt them yet.",
            ));
        }
        Ok(())
    }

    fn signing_keys(&self) -> Result<&Keys> {
        self.require_local_encryption()?;
        self.identity.keys().ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityReadOnly,
                "This identity has no secret key. Import it to send or decrypt signaling messages.",
            )
        })
    }

    fn commit(&self, next: StoredSignal) -> Result<()> {
        let before = enabled(Level::Info).then(|| lock(&self.state).invites.clone());
        self.store.save(&next)?;
        let now = unix_now().max(next.high_water_now);
        let after = before.as_ref().map(|_| next.invites.clone());
        *lock(&self.state) = next;
        if let (Some(before), Some(after)) = (before, after) {
            log_book_changes(&before, &after, now);
        }
        Ok(())
    }

    /// `sent_at` of a received invite, from the stored copy of its message.
    fn received_sent_at(&self, invite_id: &str, host: &PublicKey) -> Option<u64> {
        let host = host.to_hex();
        lock(&self.state)
            .received
            .iter()
            .find(|stored| {
                stored.sender == host
                    && matches!(&stored.message, SignalMessage::Invite { invite_id: id, .. } if id == invite_id)
            })
            .map(|stored| stored.message.sent_at())
    }

    /// `invite.send`, `invite.accept`, `invite.decline`, `details.send` or
    /// `invite.revoke` after the message was accepted and saved.
    fn log_flow_send(
        &self,
        action: &'static str,
        message: &SignalMessage,
        to: &PublicKey,
        report: &SendReport,
        now: u64,
        op_wait: LockWait,
    ) {
        let corr = diag::corr(message);
        let mut fields = diag::message_fields(message);
        fields.insert("to".into(), key(&to.to_hex()).into());
        fields.insert("direction".into(), "out".into());
        fields.insert("op_wait_ms".into(), op_wait.ms.into());
        fields.insert("prev_op".into(), json!(op_wait.previous));
        fields.insert(
            "relays".into(),
            json!({
                "accepted": report.accepted_by.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                "rejected": report.rejected_by.len(),
                "inbox_source": report.inbox_source,
            }),
        );
        let age_from = match action {
            "accept" | "decline" => corr.and_then(|corr| self.received_sent_at(corr, to)),
            "revoke" | "session" => corr.and_then(|corr| {
                lock(&self.state)
                    .invites
                    .hosted
                    .iter()
                    .find(|entry| entry.invite_id == corr && entry.invitee == *to)
                    .map(|entry| entry.created_at)
            }),
            _ => None,
        };
        if let Some(at) = age_from {
            fields.insert("age_s".into(), now.saturating_sub(at).into());
        }
        rec(Level::Info, flow_event(action), corr, Value::Object(fields));
    }

    fn owner_urls(&self, read: bool) -> BTreeSet<String> {
        lock(&self.settings)
            .relays
            .iter()
            .filter(|r| if read { r.read } else { r.write })
            .map(|r| r.url.clone())
            .collect()
    }

    /// S7.2: private relays and declared own relays, for a local key only.
    /// Discovery and temporary (recipient inbox) relays are never included.
    fn answerable_urls(&self) -> BTreeSet<String> {
        if !self.auth.can_answer() {
            return BTreeSet::new();
        }
        let settings = lock(&self.settings);
        settings
            .relays
            .iter()
            .filter(|r| r.private || settings.own.contains(&r.url))
            .map(|r| r.url.clone())
            .collect()
    }

    /// Bounded per-relay NIP-42 outcomes since start (S7.2). No network.
    pub fn relay_auth(&self) -> Vec<RelayAuthReport> {
        self.policy.auth_report()
    }

    fn base_urls(&self) -> BTreeSet<String> {
        base_urls(&lock(&self.settings).relays, &self.config.discovery_relays)
    }

    fn with_private_writes(&self, recipient_urls: BTreeSet<String>) -> BTreeSet<String> {
        let private = lock(&self.settings)
            .relays
            .iter()
            .filter(|r| r.private && r.write)
            .map(|r| r.url.clone())
            .collect();
        with_private_writes(recipient_urls, private)
    }

    async fn add_urls(&self, urls: &BTreeSet<String>) -> Result<()> {
        self.policy.extend_allowed(urls);
        for url in urls {
            let added = self
                .client
                .add_relay(url.as_str())
                .connect_timeout(crate::transport::connect_timeout(self.config.timeout))
                .retry_interval(crate::transport::RECONNECT_RETRY)
                .adjust_retry_interval(false)
                .await
                .map_err(|_| internal())?;
            if added {
                log_pool("relay.add", "signal", url);
            }
        }
        self.client.connect().await;
        Ok(())
    }

    /// S7.2a: how one relay gets a gift wrap. The settings and the answerable
    /// set cannot change during a send: both need the operation lock.
    fn route(&self, url: &str) -> Route {
        let private_write = lock(&self.settings)
            .relays
            .iter()
            .any(|r| r.private && r.write && r.url == url);
        if private_write {
            Route::Private
        } else if self.policy.is_answerable(url) {
            Route::Courier
        } else {
            Route::Plain
        }
    }

    /// Adds the relays of this send that take the second connection. Private-
    /// only mode has none (S7.1b): every relay there is a private write relay.
    async fn add_courier_urls(&self, urls: &BTreeSet<String>) -> Result<()> {
        if private_only(&lock(&self.settings).relays) {
            return Ok(());
        }
        let urls: Vec<&String> = urls
            .iter()
            .filter(|url| self.route(url) == Route::Courier)
            .collect();
        if urls.is_empty() {
            return Ok(());
        }
        self.courier_policy.extend_allowed(&urls);
        for url in urls {
            if self
                .courier
                .add_relay(url.as_str())
                .connect_timeout(crate::transport::connect_timeout(self.config.timeout))
                .retry_interval(crate::transport::RECONNECT_RETRY)
                .adjust_retry_interval(false)
                .await
                .map_err(|_| internal())?
            {
                log_pool("relay.add", "courier", url);
            }
        }
        self.courier.connect().await;
        Ok(())
    }

    /// The courier keeps no relay between sends. Its policy is emptied before
    /// the pool is read, which is the first point that can yield.
    async fn clear_courier(&self) {
        self.courier_policy
            .set_allowed(std::iter::empty::<&str>())
            .await;
        for url in self.courier.relays().all().await.keys() {
            if self.courier.remove_relay(url).force().await.is_ok() {
                log_pool("relay.remove", "courier", url.as_str());
            }
        }
    }

    async fn remove_temporary_relays(&self) {
        self.remove_relays_except(&self.base_urls()).await;
    }

    /// Repair pool membership after a cancelled settings change or send before
    /// any operation can fetch or publish using the committed base settings.
    /// Restarting a dropped presence subscription is best-effort: sends and
    /// syncs do not need it, so a failure leaves presence not live (the next
    /// start_presence retries and reports the error) and is not returned here.
    async fn reconcile(&self) -> Result<()> {
        self.reconcile_relays().await?;
        let restart_presence = {
            let live = lock(&self.presence_subscription);
            live.enabled && !live.live()
        };
        if restart_presence {
            let _ = self.subscribe_presence().await;
        }
        Ok(())
    }

    async fn reconcile_relays(&self) -> Result<()> {
        let urls = self.base_urls();
        self.remove_relays_except(&urls).await;
        self.add_urls(&urls).await
    }

    async fn remove_relays_except(&self, urls: &BTreeSet<String>) {
        // Every base change, and the end of every send, passes here. Both
        // policy sets are installed before anything here can yield
        // (`set_answerable` is not async and `set_allowed` has no await point
        // inside), so a caller dropped at a later await leaves the policy of
        // the settings in force, never the previous one.
        //
        // The answerable set follows the settings. A relay that stopped being
        // the player's lost its signed-in connection, and one that became the
        // player's lost the connections it had in its other role (S7.2a rule 5).
        // Both are removed below too, so the next add reconnects them at once.
        let signed_out: BTreeSet<_> = self
            .policy
            .set_answerable(self.answerable_urls())
            .iter()
            .filter_map(|url| RelayUrl::parse(url).ok())
            .collect();
        self.policy.set_allowed(urls).await;
        // Only now the first await that can yield: the courier's pool.
        self.clear_courier().await;
        // Compare SDK URL identities, without reapplying the stricter public
        // URL rule to an already-admitted private plaintext LAN relay.
        let keep: BTreeSet<_> = urls
            .iter()
            .filter_map(|url| RelayUrl::parse(url).ok())
            .collect();
        for url in self.client.relays().all().await.keys() {
            if (!keep.contains(url) || signed_out.contains(url))
                && self.client.remove_relay(url).force().await.is_ok()
            {
                log_pool("relay.remove", "signal", url.as_str());
            }
        }
    }

    /// Asks every read and discovery relay at once, all within one timeout, so
    /// a hanging relay cannot delay the others. With `settle`, the lookup stops
    /// at most that long after a relay returns a list, and at most half the
    /// timeout after relays answered with none (S8.1 wave 2, N2). Returns the
    /// recipient's selection; the caller adds the player's private write relays.
    async fn inbox_relays(
        &self,
        recipient: &PublicKey,
        settle: Option<Duration>,
    ) -> (BTreeSet<String>, &'static str) {
        let private_only = private_only(&lock(&self.settings).relays);
        if private_only {
            return (self.owner_urls(false), "private");
        }
        let mut urls = self.owner_urls(true);
        urls.extend(self.config.discovery_relays.iter().cloned());
        let filter = Filter::new()
            .author(*recipient)
            .kinds([Kind::InboxRelays, Kind::RelayList])
            .limit(MAX_RELAY_LIST_LOOKUP_EVENTS);
        let mut lookups: futures::stream::FuturesUnordered<_> = urls
            .iter()
            .map(|url| lookup_relay_lists(&self.client, url, filter.clone(), recipient))
            .collect();
        let mut deadline = tokio::time::Instant::now() + self.config.timeout;
        let mut found: Vec<Event> = vec![];
        while let Ok(Some((answered, events))) =
            tokio::time::timeout_at(deadline, lookups.next()).await
        {
            for event in events {
                keep_newest_relay_list(&mut found, event);
            }
            if answered && let Some(settle) = settle {
                let wait = if found.is_empty() {
                    self.config.timeout / 2
                } else {
                    settle
                };
                deadline = deadline.min(tokio::time::Instant::now() + wait);
            }
        }
        drop(lookups);
        let newest = |kind| found.iter().find(|event| event.kind == kind);
        if let Some(event) = newest(Kind::InboxRelays) {
            let urls = inbox_urls(event, self.config.allow_loopback_ws);
            if !urls.is_empty() {
                return (urls, "nip17");
            }
        }
        if let Some(event) = newest(Kind::RelayList) {
            let urls = inbox_urls(event, self.config.allow_loopback_ws);
            if !urls.is_empty() {
                return (urls, "nip65");
            }
        }
        (
            self.owner_urls(false)
                .into_iter()
                .take(MAX_INBOX_RELAYS)
                .collect(),
            "fallback",
        )
    }

    async fn fetch(
        &self,
        urls: BTreeSet<String>,
        filter: Filter,
        window_start: Option<u64>,
        gate: Gate,
    ) -> Fetched {
        let private = lock(&self.settings)
            .relays
            .iter()
            .filter(|r| r.private)
            .map(|r| r.url.clone())
            .collect();
        let urls = scan_order(urls, &private);
        let mut fetched = Fetched::default();
        let fetch_started = Instant::now();
        let mut per_relay = vec![];
        let (mut used_events, mut used_bytes) = (0, 0);
        // Scan one relay at a time, so other relays never retain independent
        // multi-megabyte batches. Each relay gets an equal share of what is
        // left of the sync budget, so a flooded relay cannot starve later ones.
        let count = urls.len();
        for (index, url) in urls.into_iter().enumerate() {
            let mut scan = RelayScan {
                url: url.clone(),
                answered: false,
                complete: false,
                eose: false,
                pages: 0,
                stopped_by: None,
                events: 0,
                ignored: 0,
                bytes: 0,
                error: None,
            };
            if gate == Gate::Background && busy::busy_for(&url).is_some() {
                // In back-off: no request at all (relay budget, 2026-11-30).
                per_relay.push(json!({
                    "url": diag::url(&url), "answered": false, "skipped": "back-off",
                    "seconds_left": busy::busy_for(&url).map(|left| left.as_secs()),
                }));
                scan.error = Some(RATE_LIMITED.into());
                fetched.failed.push(failure(url, RATE_LIMITED));
                fetched.relays.push(scan);
                continue;
            }
            let mut events = EventBatch::new();
            let mut budget = FetchBudget::share(used_events, used_bytes, count - index);
            let relay_started = Instant::now();
            let mut detail = None;
            match tokio::time::timeout(
                self.config.timeout,
                fetch_relay(
                    &self.client,
                    &self.auth,
                    filter.clone(),
                    window_start,
                    &mut scan,
                    &mut events,
                    &mut budget,
                    &mut detail,
                ),
            )
            .await
            {
                Ok(Ok(())) => scan.complete = scan.answered && scan.stopped_by.is_none(),
                Ok(Err(error)) => scan.error = Some(error.into()),
                Err(_) => scan.error = Some("The relay request timed out.".into()),
            }
            if scan.answered && !scan.complete && scan.stopped_by.is_none() {
                // An answered relay that failed on a later page is incomplete.
                scan.stopped_by = Some(StopReason::PageFailed);
            }
            used_events += budget.events;
            used_bytes += budget.bytes;
            per_relay.push(json!({
                "url": diag::url(&url), "answered": scan.answered, "complete": scan.complete,
                "eose": scan.eose, "pages": scan.pages, "events": scan.events,
                "kept": events.len(), "ignored": scan.ignored, "stopped_by": scan.stopped_by,
                "error": scan.error.as_deref().map(text), "reason": detail.as_deref().map(text),
                "ms": diag::ms(relay_started),
            }));
            if scan.answered {
                busy::note_answered(&url);
            } else if scan.error.as_deref().is_some_and(busy::is_rate_limited) {
                busy::note_rate_limited(&url);
            }
            if scan.answered {
                fetched.answered.push(url);
            } else {
                fetched.failed.push(failure(
                    url,
                    scan.error.as_deref().unwrap_or("The relay did not answer."),
                ));
            }
            fetched.events.extend(events);
            fetched.truncated |= scan.stopped_by.is_some();
            fetched.relays.push(scan);
        }
        if fetched.answered.is_empty() {
            fetched.events.clear();
        }
        rec(
            if fetched.answered.is_empty() {
                Level::Warn
            } else {
                Level::Info
            },
            "relay.fetch",
            None,
            json!({
                "purpose": "inbox", "client": "signal", "gate": match gate {
                    Gate::Player => "player",
                    Gate::Background => "background",
                },
                "relays": per_relay, "events": fetched.events.len(),
                "truncated": fetched.truncated, "ms": diag::ms(fetch_started),
            }),
        );
        fetched
    }

    /// With `settle`, returns at most that long after the first relay accepts;
    /// relays still pending then are reported as not having answered.
    /// With `settle`, stops waiting that long after one of the given relays (the
    /// recipient's selection) accepts.
    async fn publish(
        &self,
        event: &Event,
        urls: BTreeSet<String>,
        settle: Option<(Duration, &BTreeSet<String>)>,
    ) -> Result<(Vec<String>, Vec<RelayFailure>)> {
        let publish_started = Instant::now();
        let mut details: BTreeMap<String, Value> = BTreeMap::new();
        let mut tasks = JoinSet::new();
        let mut pending = HashMap::new();
        for url in urls {
            // S7.2a rules 2 and 3: only a private write relay may be signed in
            // to for a send, and an own relay gets the wrap on the courier.
            let route = self.route(&url);
            let client = match route {
                Route::Courier => self.courier.clone(),
                Route::Private | Route::Plain => self.client.clone(),
            };
            let event = event.clone();
            let timeout = self.config.timeout;
            let reported_url = url.clone();
            let auth = self.auth.clone();
            let handle = tasks.spawn(async move {
                let relay_started = Instant::now();
                let mut detail: Option<String> = None;
                let mut tries = 0_u32;
                let result = tokio::time::timeout(timeout + PUBLISH_RETRY_WINDOW, async {
                    let relay = client
                        .relay(url.as_str())
                        .await
                        .ok()
                        .flatten()
                        .ok_or(None)?;
                    relay
                        .try_connect()
                        .timeout(timeout)
                        .await
                        .map_err(|_| None)?;
                    // Relay budget (2026-11-30): the same sealed wrap is sent
                    // again, never a new message. A `rate-limited:` answer is
                    // tried twice more after a jittered pause; a send that got no
                    // answer on a stale connection once more on a fresh one.
                    let mut busy_tries = 0;
                    let mut reconnected = false;
                    loop {
                        tries += 1;
                        let sent = match route {
                            Route::Private => {
                                send_with_sign_in(&client, &relay, &auth, &event, &url, timeout)
                                    .await
                            }
                            Route::Plain | Route::Courier => {
                                let sent =
                                    send_without_sign_in(&client, &event, &url, timeout).await;
                                // Only a relay that asked for sign-in gets this note;
                                // any other send error says nothing about AUTH.
                                if sent
                                    .as_ref()
                                    .is_err_and(|error| crate::auth::is_sign_in_failure(error))
                                {
                                    auth.note_not_answered(
                                        &url,
                                        if route == Route::Courier {
                                            "Messages to friends are sent without sign-in."
                                        } else {
                                            "Not a relay you added."
                                        },
                                    );
                                }
                                sent
                            }
                        };
                        let failure = match sent {
                            Ok(output) if !output.success.is_empty() => return Ok(()),
                            Ok(output) => {
                                output.failed.into_values().collect::<Vec<_>>().join("; ")
                            }
                            Err(error) => error,
                        };
                        detail = Some(failure.clone());
                        // Only a sign-in failure keeps its own text (S7.2).
                        if crate::auth::is_sign_in_failure(&failure) {
                            return Err(Some(failure));
                        }
                        if busy::is_rate_limited(&failure) {
                            busy::note_rate_limited(&url);
                            if busy_tries < PUBLISH_BUSY_RETRIES {
                                busy_tries += 1;
                                let pause = Duration::from_secs(2 * u64::from(busy_tries));
                                tokio::time::sleep(busy::jitter(pause, 25)).await;
                                continue;
                            }
                            return Err(Some(RATE_LIMITED.to_owned()));
                        }
                        if !reconnected && stale_connection(&failure) {
                            reconnected = true;
                            relay.disconnect();
                            relay
                                .try_connect()
                                .timeout(timeout)
                                .await
                                .map_err(|_| None)?;
                            continue;
                        }
                        return Err(None);
                    }
                })
                .await;
                let route = match route {
                    Route::Private => "private",
                    Route::Plain => "plain",
                    Route::Courier => "courier",
                };
                let trace = json!({
                    "route": route, "tries": tries, "ms": diag::ms(relay_started),
                    "reason": detail.as_deref().map(text),
                });
                (url, result, trace)
            });
            pending.insert(handle.id(), reported_url);
        }
        let mut accepted = vec![];
        let mut rejected = vec![];
        let mut deadline = None;
        loop {
            let next = match deadline {
                Some(deadline) => {
                    match tokio::time::timeout_at(deadline, tasks.join_next_with_id()).await {
                        Ok(next) => next,
                        Err(_) => break,
                    }
                }
                None => tasks.join_next_with_id().await,
            };
            let Some(result) = next else {
                break;
            };
            match result {
                Ok((id, (url, result, trace))) => {
                    pending.remove(&id);
                    details.insert(url.clone(), trace);
                    match result {
                        Ok(Ok(())) => {
                            if let Some((settle, selected)) = settle
                                && selected.contains(&url)
                            {
                                deadline.get_or_insert(tokio::time::Instant::now() + settle);
                            }
                            accepted.push(url);
                        }
                        Ok(Err(Some(error))) => rejected.push(failure(url, String::as_str(&error))),
                        _ => rejected.push(failure(
                            url,
                            "The relay did not accept the signaling message.",
                        )),
                    }
                }
                Err(error) => {
                    if let Some(url) = pending.remove(&error.id()) {
                        rejected.push(failure(url, "The relay request stopped unexpectedly."));
                    }
                }
            }
        }
        tasks.abort_all();
        for url in pending.into_values() {
            rejected.push(failure(
                url,
                "The relay had not answered when another relay accepted the status.",
            ));
        }
        accepted.sort();
        rejected.sort_by(|a, b| a.url.cmp(&b.url));
        // Presence is refreshed every few minutes per friend: debug.
        let presence = event.kind == Kind::Custom(NOSBLOX_PRESENCE_KIND);
        rec(
            if accepted.is_empty() {
                Level::Warn
            } else if presence {
                Level::Debug
            } else {
                Level::Info
            },
            "relay.publish",
            None,
            json!({
                "purpose": "signal", "event": diag::short(&event.id.to_hex()),
                "kind": event.kind.as_u16(),
                "accepted_by": accepted.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                "rejected_by": rejected.iter().map(|f| json!({
                    "url": diag::url(&f.url), "error": text(&f.error),
                })).collect::<Vec<_>>(),
                "relays": details.into_iter().map(|(url, mut trace)| {
                    trace["url"] = diag::url(&url).into();
                    trace
                }).collect::<Vec<_>>(),
                "settle": settle.is_some(), "ms": diag::ms(publish_started),
            }),
        );
        Ok((accepted, rejected))
    }
}

impl Drop for SignalService {
    fn drop(&mut self) {
        if let Some(task) = lock(&self.presence_subscription).task.take() {
            task.abort();
        }
        if let Some(task) = lock(&self.live_inbox).task.take() {
            task.abort();
        }
    }
}

/// S7.2a: the connection a gift wrap takes to one relay.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    /// One of the player's private write relays: the reading client, which may
    /// sign in there (D5).
    Private,
    /// Not an own relay: the reading client, which never answers AUTH there.
    Plain,
    /// An own relay that is not a private write relay: the second client,
    /// whose connections never carry AUTH.
    Courier,
}

/// Normalized own-relay URLs; anything that is not a valid relay URL is dropped.
fn own_urls(own: &[String], allow_loopback_ws: bool) -> BTreeSet<String> {
    own.iter()
        .filter_map(|url| validate_relay_url(url, allow_loopback_ws).ok())
        .collect()
}

/// How long a send may keep retrying after its first try's timeout.
const PUBLISH_RETRY_WINDOW: Duration = Duration::from_secs(10);
/// Further tries after a `rate-limited:` answer to a send (about 2 s, then 4 s).
const PUBLISH_BUSY_RETRIES: u32 = 2;

/// A send that got no relay answer: the connection may have gone stale (a
/// router dropped it) while the SDK still counted it as connected.
fn stale_connection(failure: &str) -> bool {
    let failure = failure.to_ascii_lowercase();
    [
        "timeout",
        "timed out",
        "not connected",
        "premature exit",
        "connection",
    ]
    .iter()
    .any(|text| failure.contains(text))
}

fn publish_failed() -> SocialError {
    SocialError::new(
        ErrorCode::PublishFailed,
        "No relay accepted the signaling message. Your saved messages have not changed.",
    )
}

#[derive(Default)]
struct Fetched {
    events: EventBatch,
    answered: Vec<String>,
    failed: Vec<RelayFailure>,
    relays: Vec<RelayScan>,
    truncated: bool,
}

fn signal_relay_limits() -> RelayLimits {
    RelayLimits {
        messages: RelayMessageLimits {
            max_size: Some(128 * 1024),
        },
        events: nostr_sdk::relay::RelayEventLimits::default()
            .set_max_size_per_kind(Kind::GiftWrap, Some(100_000))
            .set_max_num_tags_per_kind(Kind::GiftWrap, Some(16))
            .set_max_size_per_kind(Kind::Custom(NOSBLOX_PRESENCE_KIND), Some(100_000))
            .set_max_num_tags_per_kind(Kind::Custom(NOSBLOX_PRESENCE_KIND), Some(16)),
    }
}

fn signal_client_builder(policy: ConnectionPolicy) -> ClientBuilder {
    signal_client_builder_with_rate(policy, INCOMING_MESSAGES_PER_SECOND, INCOMING_MESSAGE_BURST)
}

fn signal_client_builder_with_rate(
    policy: ConnectionPolicy,
    rate: u32,
    burst: u32,
) -> ClientBuilder {
    Client::builder()
        .monitor(diag::monitor())
        .relay_limits(signal_relay_limits())
        .websocket_transport(
            PolicyTransport::new(policy, TransportLimits::Signaling)
                .with_incoming_rate_limit(rate, burst),
        )
}

/// How long until a read relay leaves its `rate-limited:` back-off, when
/// every one of `urls` is in it (a background scan would ask none); `None`
/// when one may be asked now.
fn inbox_backed_off(urls: &BTreeSet<String>) -> Option<Duration> {
    if urls.is_empty() {
        return None;
    }
    let mut least: Option<Duration> = None;
    for url in urls {
        let left = busy::busy_for(url)?;
        least = Some(least.map_or(left, |least| least.min(left)));
    }
    least
}

/// Private relays first, so a flooded public relay never comes before them.
fn scan_order(urls: BTreeSet<String>, private: &BTreeSet<String>) -> Vec<String> {
    let (mut first, rest): (Vec<_>, Vec<_>) =
        urls.into_iter().partition(|url| private.contains(url));
    first.extend(rest);
    first
}

/// Largest relay message the signaling transport accepts (S2.2a), and thus
/// an upper bound for one delivered event's JSON.
const MAX_RELAY_MESSAGE_BYTES: usize = 128 * 1024;

/// One relay's share of the sync budget. The shares of one sync never sum
/// to more than MAX_INBOX_EVENTS_PER_SYNC and MAX_INBOX_BYTES_PER_SYNC.
struct FetchBudget {
    max_events: usize,
    max_bytes: usize,
    events: usize,
    bytes: usize,
    stopped_by: Option<StopReason>,
}

impl Default for FetchBudget {
    /// The whole sync budget for a single relay.
    fn default() -> Self {
        Self::share(0, 0, 1)
    }
}

impl FetchBudget {
    /// An equal part of what earlier relays left. Each of `n` relays thus gets
    /// at least 1/n of the sync budget, whatever the earlier relays sent.
    fn share(used_events: usize, used_bytes: usize, remaining_relays: usize) -> Self {
        let relays = remaining_relays.max(1);
        Self {
            max_events: MAX_INBOX_EVENTS_PER_SYNC.saturating_sub(used_events) / relays,
            max_bytes: MAX_INBOX_BYTES_PER_SYNC.saturating_sub(used_bytes) / relays,
            events: 0,
            bytes: 0,
            stopped_by: None,
        }
    }

    fn page_limit(&self) -> usize {
        INBOX_PAGE_SIZE.min(self.max_events).max(1)
    }

    /// Small enough that a page of maximum-size events cannot reach the byte
    /// share, so a byte flood cannot keep a relay from its first EOSE. Later
    /// pages may stop on the budget; the relay has answered by then.
    fn first_page_limit(&self) -> usize {
        self.page_limit()
            .min(self.max_bytes.saturating_sub(1) / MAX_RELAY_MESSAGE_BYTES)
            .max(1)
    }

    /// Count every delivery, including duplicate ids across pages and relays.
    /// The crossing event is counted as received, but not retained if its JSON
    /// would exceed the byte share. Thus retained JSON stays within 16 MiB per
    /// sync; received bytes may exceed a share by at most one SDK-limited event.
    fn record(&mut self, bytes: usize) -> bool {
        self.events = self.events.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
        self.stopped_by = if self.bytes >= self.max_bytes {
            Some(StopReason::ByteBudget)
        } else if self.events >= self.max_events {
            Some(StopReason::EventCap)
        } else {
            None
        };
        self.bytes <= self.max_bytes && self.events <= self.max_events
    }
}

#[derive(Default)]
struct Page {
    events: usize,
    observed_events: usize,
    ignored: usize,
    new_ids: usize,
    oldest: Option<u64>,
}

impl Page {
    fn record(&mut self, event: &Event, new_id: bool) {
        let time = event.created_at.as_secs();
        self.events += 1;
        self.new_ids += usize::from(new_id);
        self.oldest = Some(self.oldest.map_or(time, |oldest| oldest.min(time)));
    }

    /// The inclusive `until` repeats the previous page's oldest timestamp, so
    /// every scan that does not reach the window start ends on a repeat.
    fn repeated(&self) -> bool {
        self.events > 0 && self.new_ids == 0
    }

    /// A repeat page is full, and the timestamp may hold more events than the
    /// relay returns, when it fills the request or, with more than one event,
    /// matches the largest earlier page (a relay cap below our limit). A
    /// smaller repeat holds that whole timestamp: the relay returned less than
    /// it has shown it can. One repeated event is taken as complete; it would
    /// be cut off only by a relay that returns one event per request.
    fn full_repeat(&self, limit: usize, largest_earlier: usize) -> bool {
        let returned = self.events + self.ignored;
        returned >= limit || (returned > 1 && returned >= largest_earlier)
    }
}

fn record_inbox_delivery(
    event: Event,
    filter: &Filter,
    stored_inbox: bool,
    scan: &mut RelayScan,
    events: &mut EventBatch,
    budget: &mut FetchBudget,
    page: &mut Page,
) -> std::result::Result<(), &'static str> {
    let bytes = event.as_json().len();
    scan.events = scan.events.saturating_add(1);
    scan.bytes = scan.bytes.saturating_add(bytes);
    let retain = budget.record(bytes);
    if stored_inbox && event.kind == Kind::Custom(NOSBLOX_PRESENCE_KIND) {
        scan.ignored = scan.ignored.saturating_add(1);
        page.ignored = page.ignored.saturating_add(1);
    } else if !filter.match_event(&event, MatchEventOptions::new()) {
        return Err("The relay returned an event outside the requested page.");
    } else {
        let position = (Reverse(event.created_at.as_secs()), event.id);
        page.record(&event, !events.contains_key(&position));
        if retain {
            events.entry(position).or_insert(event);
        }
    }
    if let Some(reason) = budget.stopped_by {
        scan.stopped_by = Some(reason);
        return Err("This relay's share of the inbox event or byte budget was exhausted.");
    }
    Ok(())
}

// `detail` carries the relay's verbatim reason to the diagnostics record only.
#[allow(clippy::too_many_arguments)]
async fn fetch_relay(
    client: &Client,
    auth: &RelayAuth,
    mut filter: Filter,
    window_start: Option<u64>,
    scan: &mut RelayScan,
    events: &mut EventBatch,
    budget: &mut FetchBudget,
    detail: &mut Option<String>,
) -> std::result::Result<(), &'static str> {
    let relay = client
        .relay(scan.url.as_str())
        .await
        .ok()
        .flatten()
        .ok_or("The relay is not configured.")?;
    relay
        .try_connect()
        .await
        .map_err(|_| "The relay could not connect.")?;
    // At most one NIP-42 sign-in per relay scan, then the page is retried (S7.2).
    let mut signed_in = false;
    let mut limit = budget.first_page_limit();
    let mut largest = 0;
    loop {
        filter = filter.limit(limit);
        let id = SubscriptionId::generate();
        let mut notifications = relay.notifications();
        let mut stream = relay
            .stream_events(filter.clone())
            .with_id(id.clone())
            .await
            .map_err(|_| "The relay request could not start.")?;
        scan.pages = scan.pages.saturating_add(1);
        let mut page = Page::default();
        let mut done = false;
        let mut eose = false;
        let mut sign_in = false;
        // nostr-sdk 0.45.4's subscription loop maps broadcast receiver errors
        // (including Lagged) to Completed. Its public notification streams also
        // discard lag errors (stream.rs); no raw receiver is publicly exposed.
        // Drain both streams and detect observable count disagreement, but even
        // agreement + EOSE cannot prove there was no hidden SDK loss. A subsequent
        // sync always rescans the whole window; never persist scan progress.
        while !done || !eose {
            tokio::select! {
                event = poll_fn(|cx| stream.as_mut().poll_next(cx)), if !done => {
                    match event {
                        Some(Ok(event)) => {
                            record_inbox_delivery(event, &filter, window_start.is_some(), scan, events, budget, &mut page)?;
                        },
                        Some(Err(error)) => {
                            let error = error.to_string();
                            *detail = Some(error.clone());
                            if refuses_account(&error) {
                                return Err(ACCOUNT_REFUSED);
                            }
                            if busy::is_rate_limited(&error) {
                                return Err(RATE_LIMITED);
                            }
                            if !needs_sign_in(&error) {
                                return Err("The relay event stream failed.");
                            }
                            if signed_in {
                                return Err(SIGN_IN_REFUSED);
                            }
                            sign_in = true;
                            break;
                        },
                        None => done = true,
                    }
                }
                notification = poll_fn(|cx| notifications.as_mut().poll_next(cx)), if !eose => {
                    match notification {
                        Some(RelayNotification::Message { message }) => match message.as_ref() {
                            RelayMessage::Event { subscription_id, .. } if subscription_id.as_ref() == &id => page.observed_events += 1,
                            RelayMessage::EndOfStoredEvents(subscription_id) if subscription_id.as_ref() == &id => {
                                eose = true;
                                scan.eose = true;
                                scan.answered = true;
                            },
                            RelayMessage::Closed { subscription_id, message } if subscription_id.as_ref() == &id => {
                                *detail = Some(message.to_string());
                                if refuses_account(message) {
                                    return Err(ACCOUNT_REFUSED);
                                }
                                if busy::is_rate_limited(message) {
                                    return Err(RATE_LIMITED);
                                }
                                if !needs_sign_in(message) {
                                    return Err("The relay closed the inbox request.");
                                }
                                if signed_in {
                                    return Err(SIGN_IN_REFUSED);
                                }
                                sign_in = true;
                                break;
                            },
                            _ => {},
                        },
                        Some(RelayNotification::RelayStatus { status: RelayStatus::Disconnected | RelayStatus::Terminated | RelayStatus::Banned | RelayStatus::Sleeping | RelayStatus::Shutdown }) | None => return Err("The relay disconnected during the inbox request."),
                        _ => {},
                    }
                }
            }
        }
        if sign_in {
            signed_in = true;
            auth.sign_in(&relay).await?;
            continue;
        }
        if page.events.saturating_add(page.ignored) != page.observed_events {
            return Err(
                "The SDK event and notification streams disagreed; events may have been lost.",
            );
        }
        if page.repeated() {
            if page.full_repeat(limit, largest) {
                scan.stopped_by = Some(StopReason::StalledPage);
                return Err("A full relay page brought no new event ids.");
            }
            return Ok(());
        }
        largest = largest.max(page.events + page.ignored);
        if window_start.is_none()
            || page
                .oldest
                .is_none_or(|oldest| oldest <= window_start.unwrap_or(0))
        {
            // Record a full page at the inclusive boundary without making any
            // claim about omitted events in that timestamp bucket.
            if window_start.is_some() && page.events >= limit {
                scan.stopped_by = Some(StopReason::WindowBoundary);
            }
            return Ok(());
        }
        if let Some(oldest) = page.oldest {
            filter = filter.until(Timestamp::from_secs(oldest));
        }
        limit = budget.page_limit();
    }
}

/// A quarter of the timeout, at most one second.
fn presence_settle(timeout: Duration) -> Duration {
    (timeout / 4).min(Duration::from_secs(1))
}

/// One relay's part of a recipient lookup: whether it answered (its request
/// ended), and at most the newest valid kind 10050 and kind 10002 it sent.
/// The caller bounds the time; at most MAX_RELAY_LIST_LOOKUP_EVENTS are read.
async fn lookup_relay_lists(
    client: &Client,
    url: &str,
    filter: Filter,
    recipient: &PublicKey,
) -> (bool, Vec<Event>) {
    let mut found = vec![];
    if busy::busy_for(url).is_some() {
        return (false, found);
    }
    let Ok(Some(relay)) = client.relay(url).await else {
        return (false, found);
    };
    if relay.try_connect().await.is_err() {
        return (false, found);
    }
    let Ok(mut stream) = relay.stream_events(filter).await else {
        return (false, found);
    };
    for _ in 0..MAX_RELAY_LIST_LOOKUP_EVENTS {
        match stream.next().await {
            Some(Ok(event)) => {
                if event.pubkey == *recipient
                    && matches!(event.kind, Kind::InboxRelays | Kind::RelayList)
                    && event.as_json().len() <= MAX_RELAY_LIST_EVENT_BYTES
                    && event.verify().is_ok()
                {
                    keep_newest_relay_list(&mut found, event);
                }
            }
            Some(Err(error)) => {
                if busy::is_rate_limited(&error.to_string()) {
                    busy::note_rate_limited(url);
                }
                return (false, found);
            }
            None => {
                busy::note_answered(url);
                return (true, found);
            }
        }
    }
    (true, found)
}

/// Keeps one event per kind: the latest `created_at`, then the lower id.
fn keep_newest_relay_list(found: &mut Vec<Event>, event: Event) {
    let rank = |event: &Event| (event.created_at, Reverse(event.id));
    match found.iter_mut().find(|old| old.kind == event.kind) {
        Some(old) if rank(&event) > rank(old) => *old = event,
        Some(_) => {}
        None => found.push(event),
    }
}

fn normalize_relays(relays: Vec<RelayEntry>, allow_loopback: bool) -> Result<Vec<RelayEntry>> {
    let mut result: Vec<RelayEntry> = vec![];
    for relay in relays {
        let url = validate_relay_entry(&relay, allow_loopback)?;
        if !relay.read && !relay.write {
            continue;
        }
        if let Some(existing) = result.iter_mut().find(|r| r.url == url) {
            existing.read |= relay.read;
            existing.write |= relay.write;
            // Like social relay admission, duplicate private choices win.
            existing.private |= relay.private;
            existing.plaintext_confirmed |= relay.plaintext_confirmed;
            validate_relay_entry(existing, allow_loopback)?;
        } else {
            result.push(RelayEntry { url, ..relay });
        }
    }
    if result.len() > MAX_RELAYS {
        return Err(relay_list_error());
    }
    Ok(result)
}

fn private_only(relays: &[RelayEntry]) -> bool {
    !relays.is_empty() && relays.iter().all(|relay| relay.private)
}

fn base_urls(relays: &[RelayEntry], discovery: &[String]) -> BTreeSet<String> {
    let mut urls: BTreeSet<_> = relays.iter().map(|r| r.url.clone()).collect();
    if !private_only(relays) {
        urls.extend(discovery.iter().cloned());
    }
    urls
}

fn with_private_writes(
    recipient_urls: BTreeSet<String>,
    mut private_urls: BTreeSet<String>,
) -> BTreeSet<String> {
    // The recipient selection still has its S2 cap. Reserve room for every
    // private write relay; trim only additional recipient URLs if the union
    // would exceed MAX_RELAYS. Overlap consumes no extra slot.
    let additional: Vec<_> = recipient_urls
        .into_iter()
        .filter(|url| !private_urls.contains(url))
        .take(MAX_RELAYS.saturating_sub(private_urls.len()))
        .collect();
    private_urls.extend(additional);
    private_urls
}

fn relay_list_error() -> SocialError {
    SocialError::new(
        ErrorCode::InvalidRelayList,
        "Choose at most 16 signaling relays.",
    )
}

/// Cap after selecting inbox tags. The social NIP-65 parser caps all entries
/// at 16; preceding write-only entries must not hide a recipient read relay.
fn inbox_urls(event: &Event, allow_loopback_ws: bool) -> BTreeSet<String> {
    let mut urls = BTreeSet::new();
    for tag in event.tags.iter() {
        let values = tag.as_slice();
        let usable = if event.kind == Kind::InboxRelays {
            values.len() == 2 && values[0] == "relay"
        } else {
            values.first().is_some_and(|name| name == "r")
                && matches!(values.get(2).map(String::as_str), None | Some("read"))
        };
        if usable
            && let Some(url) = values.get(1)
            && let Ok(url) = validate_relay_url(url, allow_loopback_ws)
        {
            urls.insert(url);
            if urls.len() == MAX_INBOX_RELAYS {
                break;
            }
        }
    }
    urls
}

fn internal() -> SocialError {
    SocialError::new(
        ErrorCode::Internal,
        "The signaling relay client could not be configured.",
    )
}

fn failure(url: String, message: &str) -> RelayFailure {
    RelayFailure {
        url,
        error: message.into(),
    }
}

fn clock_behind(wall: u64, floor: u64) -> SocialError {
    SocialError::new(
        ErrorCode::SignalClockBehind,
        format!(
            "Your PC clock ({wall} seconds since Unix epoch) is more than 5 minutes behind \
             the saved signaling time ({floor} seconds since Unix epoch). Check the clock, \
             then confirm a signaling clock reset, or wait for the clock to catch up. \
             Nothing was sent or synced."
        ),
    )
}

fn flow_error(error: FlowError) -> SocialError {
    let text = error.to_string();
    let message = text
        .split_once(": ")
        .map_or(text.as_str(), |(_, message)| message);
    SocialError::new(ErrorCode::SignalFlow, message)
}

/// Returns the (sender, message id) of messages refused only for lack of
/// space. Their replay keys must be released so the next sync retries them.
#[cfg(test)]
fn apply_flow(
    book: &mut InviteBook,
    accepted: Vec<Accepted>,
    now: u64,
    report: &mut InboxReport,
) -> Vec<(PublicKey, String)> {
    apply_flow_traced(book, accepted, now, report, &mut FlowTrace::default())
}

/// `apply_flow`, also noting each message's flow outcome and the invite
/// records its change causes (written once the change is saved).
fn apply_flow_traced(
    book: &mut InviteBook,
    mut accepted: Vec<Accepted>,
    now: u64,
    report: &mut InboxReport,
    trace: &mut FlowTrace,
) -> Vec<(PublicKey, String)> {
    let mut retry = vec![];
    // The wrap clock is deliberately randomized. State transitions use the
    // authenticated inner clock, then causal type order, then the message ID.
    accepted.sort_by(|a, b| {
        a.message
            .sent_at()
            .cmp(&b.message.sent_at())
            .then_with(|| flow_rank(&a.message).cmp(&flow_rank(&b.message)))
            .then_with(|| a.message.id().cmp(b.message.id()))
    });
    for entry in accepted {
        if matches!(entry.message, SignalMessage::Presence { .. }) {
            continue;
        }
        let same = enabled(Level::Info)
            .then(|| pending_from_same(book, entry.sender, &entry.message, now));
        let result = book.apply_incoming(entry.sender, &entry.message, now);
        if let Some(same) = same {
            trace.note(&entry, &result, same, now);
        }
        match result {
            Ok(Transition::Noop) => {}
            Ok(_) => report.flow_applied += 1,
            Err(error) => {
                let text = error.to_string();
                let code = text.split_once(':').map_or(text.as_str(), |(code, _)| code);
                *report.flow_refused.entry(code.to_owned()).or_default() += 1;
                if error == FlowError::TooMany {
                    retry.push((entry.sender, entry.message.id().to_owned()));
                }
            }
        }
    }
    book.expire(now);
    retry
}

fn flow_rank(message: &SignalMessage) -> u8 {
    match message {
        SignalMessage::Invite { .. } => 0,
        SignalMessage::InviteResponse { .. } => 1,
        SignalMessage::Session { .. } => 2,
        SignalMessage::Revoke { .. } => 3,
        SignalMessage::Presence { .. } => 4,
    }
}

// --- Diagnostics (docs/design/diagnostics.md 4.2 to 4.6) ----------------------

fn identity_kind(identity: &LoadedIdentity) -> &'static str {
    match identity {
        LoadedIdentity::Local(_) => "local",
        LoadedIdentity::ReadOnly(_) => "read-only",
        LoadedIdentity::Remote(_) => "remote-signer",
    }
}

/// `friends.allowlist`: who may send to this inbox, and what changed.
fn log_allowlist(previous: &HashSet<PublicKey>, next: &HashSet<PublicKey>) {
    if !enabled(Level::Info) || (previous == next && !previous.is_empty()) {
        return;
    }
    let short = |keys: Vec<&PublicKey>| {
        let mut keys: Vec<String> = keys.into_iter().map(|k| key(&k.to_hex())).collect();
        keys.sort();
        keys
    };
    let added = short(next.difference(previous).collect());
    let removed = short(previous.difference(next).collect());
    rec(
        Level::Info,
        "friends.allowlist",
        None,
        json!({"count": next.len(), "added": added, "removed": removed}),
    );
    rec(
        Level::Debug,
        "friends.allowlist",
        None,
        json!({"count": next.len(), "keys": short(next.iter().collect())}),
    );
}

fn log_pool(event: &str, client: &str, url: &str) {
    rec(
        Level::Debug,
        event,
        None,
        json!({"url": diag::url(url), "client": client}),
    );
}

/// `signal.send`: one wrap to one recipient, with each relay's answer.
fn log_send(
    message: &SignalMessage,
    to: &PublicKey,
    wrap: Option<&Event>,
    report: Option<&SendReport>,
    error: Option<&SocialError>,
    started: Instant,
) {
    let presence = matches!(message, SignalMessage::Presence { .. });
    let level = match (error, presence) {
        (Some(_), _) => Level::Warn,
        (None, true) => Level::Debug,
        (None, false) => Level::Info,
    };
    if !enabled(level) {
        return;
    }
    let mut fields = diag::message_fields(message);
    fields.insert("to".into(), key(&to.to_hex()).into());
    fields.insert("ms".into(), diag::ms(started).into());
    if let Some(wrap) = wrap {
        fields.insert("wrap".into(), diag::short(&wrap.id.to_hex()).into());
    }
    if let Some(report) = report {
        fields.insert(
            "accepted_by".into(),
            report
                .accepted_by
                .iter()
                .map(|u| Value::String(diag::url(u)))
                .collect(),
        );
        fields.insert(
            "rejected_by".into(),
            report
                .rejected_by
                .iter()
                .map(|f| json!({"url": diag::url(&f.url), "error": text(&f.error)}))
                .collect(),
        );
        fields.insert("inbox_source".into(), report.inbox_source.as_str().into());
    }
    if let Some(error) = error {
        fields.insert("code".into(), json!(error.code));
        fields.insert("error".into(), text(&error.to_string()).into());
    }
    rec(
        level,
        "signal.send",
        diag::corr(message),
        Value::Object(fields),
    );
}

fn flow_event(action: &str) -> &'static str {
    match action {
        "send" => "invite.send",
        "accept" => "invite.accept",
        "decline" => "invite.decline",
        "session" => "details.send",
        "revoke" => "invite.revoke",
        _ => "invite.flow",
    }
}

fn hosted_state(state: super::HostedInviteState) -> &'static str {
    use super::HostedInviteState as S;
    match state {
        S::Invited => "invited",
        S::Accepted => "accepted",
        S::SessionSent => "session-sent",
        S::Declined => "declined",
        S::Revoked => "revoked",
        S::Expired => "expired",
    }
}

fn received_state(state: &super::ReceivedInviteState) -> &'static str {
    use super::ReceivedInviteState as S;
    match state {
        S::Pending => "pending",
        S::Accepted => "accepted",
        S::Joinable { .. } => "joinable",
        S::Joined { .. } => "joined",
        S::Declined => "declined",
        S::Revoked => "revoked",
        S::Expired => "expired",
    }
}

/// `invite.expired` for each entry a saved change expired, and `invite.book`
/// (debug) when the book changed.
fn log_book_changes(before: &InviteBook, after: &InviteBook, now: u64) {
    if before == after {
        return;
    }
    use super::{HostedInviteState, ReceivedInviteState};
    for entry in &after.hosted {
        let was = before
            .hosted
            .iter()
            .find(|old| old.invite_id == entry.invite_id && old.invitee == entry.invitee);
        if entry.state == HostedInviteState::Expired
            && was.is_some_and(|old| old.state != HostedInviteState::Expired)
        {
            rec(
                Level::Info,
                "invite.expired",
                Some(&entry.invite_id),
                json!({
                    "direction": "out", "to": key(&entry.invitee.to_hex()),
                    "package": entry.package_id, "was": was.map(|old| hosted_state(old.state)),
                    "age_s": now.saturating_sub(entry.created_at),
                    "expires_at": unix(entry.expires_at),
                }),
            );
        }
    }
    for entry in &after.received {
        let was = before
            .received
            .iter()
            .find(|old| old.invite_id == entry.invite_id && old.host == entry.host);
        if entry.state == ReceivedInviteState::Expired
            && was.is_some_and(|old| old.state != ReceivedInviteState::Expired)
        {
            rec(
                Level::Info,
                "invite.expired",
                Some(&entry.invite_id),
                json!({
                    "direction": "in", "from": key(&entry.host.to_hex()),
                    "package": entry.package_id, "was": was.map(|old| received_state(&old.state)),
                    "expires_at": unix(entry.expires_at),
                }),
            );
        }
    }
    if enabled(Level::Debug) {
        let mut hosted: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in &after.hosted {
            *hosted.entry(hosted_state(entry.state)).or_default() += 1;
        }
        let mut received: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in &after.received {
            *received.entry(received_state(&entry.state)).or_default() += 1;
        }
        rec(
            Level::Debug,
            "invite.book",
            None,
            json!({
                "hosted": hosted, "received": received,
                "pending_revocations": after.pending_revocations.len(),
            }),
        );
    }
}

/// Writes `signal.sync.done` with `cancelled` if a scan's future is dropped.
struct SyncGuard {
    op: String,
    started: Instant,
    done: bool,
}

impl Drop for SyncGuard {
    fn drop(&mut self) {
        if !self.done {
            nosblox_diag::record(
                Level::Warn,
                "signal.sync.done",
                None,
                Some(&self.op),
                json!({"cancelled": true, "ms": diag::ms(self.started)}),
            );
        }
    }
}

fn log_sync_done(result: &Result<InboxReport>, started: Instant) {
    match result {
        Ok(report) => rec(
            if report.answered.is_empty() {
                Level::Warn
            } else {
                Level::Info
            },
            "signal.sync.done",
            None,
            json!({
                "accepted": report.accepted, "rejected": report.rejected,
                "flow_applied": report.flow_applied, "flow_refused": report.flow_refused,
                "answered": report.answered.iter().map(|u| diag::url(u)).collect::<Vec<_>>(),
                "failed": report.failed.iter().map(|f| json!({
                    "url": diag::url(&f.url), "error": text(&f.error),
                })).collect::<Vec<_>>(),
                "truncated": report.truncated, "ms": diag::ms(started),
            }),
        ),
        Err(error) => rec(
            Level::Warn,
            "signal.sync.done",
            None,
            json!({
                "code": error.code, "error": text(&error.to_string()), "ms": diag::ms(started),
            }),
        ),
    }
}

/// Type, invite ID, message ID and whitelisted fields of an opened message.
type MessageTrace = (
    &'static str,
    Option<String>,
    String,
    serde_json::Map<String, Value>,
);

/// One fetched wrap's outcome, before the flow ran.
struct WrapTrace {
    wrap: String,
    outcome: String,
    sender: Option<PublicKey>,
    message: Option<MessageTrace>,
}

impl WrapTrace {
    fn new(wrap: &Event, outcome: String, opened: Option<(PublicKey, &SignalMessage)>) -> Self {
        Self {
            wrap: diag::short(&wrap.id.to_hex()),
            outcome,
            sender: opened.map(|(sender, _)| sender),
            message: opened.map(|(_, message)| {
                (
                    diag::type_name(message),
                    diag::corr(message).map(str::to_owned),
                    message.id().to_owned(),
                    diag::message_fields(message),
                )
            }),
        }
    }
}

/// Flow outcomes by (sender, message ID), and the records of saved changes.
#[derive(Default)]
struct FlowTrace {
    outcomes: HashMap<(PublicKey, String), String>,
    changes: Deferred,
}

impl FlowTrace {
    fn note(
        &mut self,
        entry: &Accepted,
        result: &std::result::Result<Transition, FlowError>,
        same: Vec<String>,
        now: u64,
    ) {
        let message = &entry.message;
        let outcome = match result {
            Ok(Transition::Noop) => "noop".to_owned(),
            Ok(_) => "applied".to_owned(),
            Err(error) => diag::code_of(&error.to_string()),
        };
        self.outcomes
            .insert((entry.sender, message.id().to_owned()), outcome.clone());
        let corr = diag::corr(message);
        let mut fields = diag::message_fields(message);
        fields.insert("from".into(), key(&entry.sender.to_hex()).into());
        fields.insert("direction".into(), "in".into());
        fields.insert("outcome".into(), outcome.as_str().into());
        let failed = result.is_err();
        let level = if failed { Level::Warn } else { Level::Info };
        let event = match (message, result) {
            (SignalMessage::Invite { .. }, Ok(Transition::Received(received))) => {
                fields.insert("state".into(), received_state(&received.state).into());
                fields.insert("pending_from_same".into(), same.len().into());
                fields.insert("superseded".into(), json!(same));
                Some("invite.received")
            }
            (SignalMessage::Invite { .. }, Err(_)) => Some("invite.received"),
            (SignalMessage::InviteResponse { accept, .. }, result) => {
                if let Ok(Transition::Hosted(hosted)) = result {
                    fields.insert("age_s".into(), now.saturating_sub(hosted.created_at).into());
                }
                Some(if *accept {
                    "invite.accept"
                } else {
                    "invite.decline"
                })
            }
            (SignalMessage::Session { .. }, result) => {
                if let Ok(Transition::Received(received)) = result {
                    fields.insert("outcome".into(), "ready".into());
                    if let super::ReceivedInviteState::Joinable {
                        session_expires_at, ..
                    } = &received.state
                    {
                        fields.insert(
                            "session_expires_at".into(),
                            unix(*session_expires_at).into(),
                        );
                    }
                }
                (!matches!(result, Ok(Transition::Noop))).then_some("details.received")
            }
            (SignalMessage::Revoke { .. }, result) => {
                if let Ok(Transition::PendingRevocation(_)) = result {
                    fields.insert("pending".into(), true.into());
                }
                (!matches!(result, Ok(Transition::Noop))).then_some("invite.revoke")
            }
            _ => None,
        };
        if let Some(event) = event {
            self.changes.push(level, event, corr, Value::Object(fields));
        }
    }
}

/// Other open invites from the same sender for the same package (shown as
/// superseded by a newer one; acceptance itself is unchanged).
fn pending_from_same(
    book: &InviteBook,
    sender: PublicKey,
    message: &SignalMessage,
    now: u64,
) -> Vec<String> {
    let SignalMessage::Invite {
        invite_id,
        package_id,
        ..
    } = message
    else {
        return vec![];
    };
    book.received
        .iter()
        .filter(|entry| {
            entry.host == sender
                && entry.package_id == *package_id
                && entry.invite_id != *invite_id
                && entry.expires_at > now
                && (matches!(
                    entry.state,
                    super::ReceivedInviteState::Pending
                        | super::ReceivedInviteState::Accepted
                        | super::ReceivedInviteState::Joinable { .. }
                ) || entry.joined_live(now))
        })
        .map(|entry| entry.invite_id.clone())
        .collect()
}

/// True the first time this process notes a refused wrap: a refusal is not
/// remembered by the inbox, so every rescan of the window meets it again.
fn first_note(wrap: &str) -> bool {
    static NOTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut noted = lock(&NOTED);
    let noted = noted.get_or_insert_with(HashSet::new);
    if noted.len() >= 4096 {
        noted.clear();
    }
    noted.insert(wrap.to_owned())
}

/// `signal.sync.event` (debug) for every fetched wrap; an invite or session
/// refused before the flow (expired, not allowed, …) is also said at warn,
/// once per wrap and process.
fn log_wraps(traces: &[WrapTrace], flow: &FlowTrace) {
    for trace in traces {
        let mut fields = serde_json::Map::new();
        fields.insert("wrap".into(), trace.wrap.as_str().into());
        fields.insert("outcome".into(), trace.outcome.as_str().into());
        if let Some(sender) = trace.sender {
            fields.insert("from".into(), key(&sender.to_hex()).into());
        }
        let mut corr = None;
        if let Some((kind, invite, msg, message)) = &trace.message {
            fields.extend(message.clone());
            corr = invite.as_deref();
            if let Some(sender) = trace.sender
                && let Some(outcome) = flow.outcomes.get(&(sender, msg.clone()))
            {
                fields.insert("flow".into(), outcome.as_str().into());
            }
            if trace.outcome != "accepted"
                && trace.outcome != "SIGNAL_DUPLICATE"
                && matches!(*kind, "invite" | "session" | "invite-response")
                && first_note(&trace.wrap)
            {
                let mut note = message.clone();
                note.insert("outcome".into(), trace.outcome.as_str().into());
                note.insert("direction".into(), "in".into());
                if let Some(sender) = trace.sender {
                    note.insert("from".into(), key(&sender.to_hex()).into());
                }
                let event = match *kind {
                    "invite" => "invite.received",
                    "session" => "details.received",
                    _ => "invite.response.received",
                };
                rec(Level::Warn, event, corr, Value::Object(note));
            }
        }
        rec(
            Level::Debug,
            "signal.sync.event",
            corr,
            Value::Object(fields),
        );
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{
        HostedInviteState, Join, PresenceState, ReceivedInviteState, SIGNAL_STATE_FILE,
    };
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use serde_json::json;
    use std::fs;

    const HOSTED_ID: &str = "11111111111111111111111111111111";
    const RECEIVED_ID: &str = "22222222222222222222222222222222";
    const JOINABLE_ID: &str = "33333333333333333333333333333333";

    fn empty_scan() -> RelayScan {
        RelayScan {
            url: "wss://relay.example".into(),
            answered: false,
            complete: false,
            eose: false,
            pages: 0,
            stopped_by: None,
            events: 0,
            ignored: 0,
            bytes: 0,
            error: None,
        }
    }

    #[derive(Debug, Clone)]
    struct CountSdkPresence(Arc<std::sync::atomic::AtomicUsize>);

    impl nostr_sdk::policy::AdmitPolicy for CountSdkPresence {
        fn admit_event<'a>(
            &'a self,
            _: &'a RelayUrl,
            _: &'a SubscriptionId,
            event: &'a Event,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = std::result::Result<
                            nostr_sdk::policy::AdmitStatus,
                            nostr_sdk::error::Error,
                        >,
                    > + Send
                    + 'a,
            >,
        > {
            if event.kind == Kind::Custom(21059) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            Box::pin(async { Ok(nostr_sdk::policy::AdmitStatus::Success) })
        }
    }

    struct AbortSocketTask(JoinHandle<()>);
    impl Drop for AbortSocketTask {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    // Kept beside the service to count SDK admission directly (after signature
    // verification), rather than the lossy public notification channels.
    #[tokio::test]
    async fn socket_presence_flood_bounds_sdk_delivery_and_normal_invite_sync_completes() {
        use futures::SinkExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::time::Instant;

        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = unix_now();
        // Fixed flood, all fresh ids/signatures, generated before measuring the
        // connection; far larger than burst + rate x window.
        const FLOOD: usize = 600;
        let flood: Vec<_> = (0..FLOOD)
            .map(|i| {
                EventBuilder::new(Kind::Custom(21059), i.to_string())
                    .custom_created_at(Timestamp::from_secs(now))
                    .tag(Tag::public_key(owner.public_key()))
                    .finalize(&peer)
                    .unwrap()
            })
            .collect();
        let invite = SignalMessage::Invite {
            v: 1,
            id: "11111111111111111111111111111111".into(),
            sent_at: now,
            expires_at: now + 86400,
            invite_id: "11111111111111111111111111111111".into(),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let wrap = seal(&peer, &owner.public_key(), &invite).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let server = AbortSocketTask(tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(12), async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = async_wsocket::native::accept_async(socket).await.unwrap();
                let mut invite_sent = false;
                for _ in 0..16 {
                    let Some(Ok(request)) = socket.next().await else {
                        return;
                    };
                    let Ok(text) = request.to_text() else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
                        continue;
                    };
                    if value[0] != "REQ" {
                        continue;
                    }
                    let id = value[1].as_str().unwrap();
                    if value[2]["kinds"][0] == 21059 {
                        for event in &flood {
                            socket
                                .send(async_wsocket::native::Message::Text(
                                    json!(["EVENT", id, event]).to_string().into(),
                                ))
                                .await
                                .unwrap();
                        }
                    } else if value[2]["kinds"][0] == 1059
                        && !std::mem::replace(&mut invite_sent, true)
                    {
                        socket
                            .send(async_wsocket::native::Message::Text(
                                json!(["EVENT", id, wrap]).to_string().into(),
                            ))
                            .await
                            .unwrap();
                    }
                    socket
                        .send(async_wsocket::native::Message::Text(
                            json!(["EOSE", id]).to_string().into(),
                        ))
                        .await
                        .unwrap();
                }
            })
            .await;
        }));
        let mut service = SignalService::start(
            SignalConfig {
                data_dir: dir.0.clone(),
                timeout: Duration::from_secs(8),
                allow_loopback_ws: true,
                discovery_relays: vec![],
            },
            LoadedIdentity::Local(owner),
            vec![],
            HashSet::from([peer.public_key()]),
        )
        .await
        .unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        // A tight limit so the bound is far below what the SDK could verify
        // unthrottled in the window; production uses the same transport path.
        const RATE: u32 = 200;
        const BURST: u32 = 200;
        service.client = signal_client_builder_with_rate(service.policy.clone(), RATE, BURST)
            .admit_policy(CountSdkPresence(count.clone()))
            .build();
        service
            .set_relays(vec![RelayEntry::public(&url, true, true)])
            .await
            .unwrap();
        let started = Instant::now();
        service.start_presence().await.unwrap();
        tokio::time::sleep_until(started + Duration::from_millis(500)).await;
        // Count first, then measure elapsed: never reject a valid token because
        // the scheduler woke later than the requested fixed 500ms window.
        let delivered = count.load(Ordering::SeqCst);
        let elapsed = started.elapsed();
        let bound =
            BURST as usize + (u128::from(RATE) * elapsed.as_nanos() / 1_000_000_000) as usize;
        assert!(delivered > 0);
        assert!(
            delivered <= bound,
            "SDK received {delivered} presence events; bound {bound}"
        );
        assert!(delivered < FLOOD);
        let report = service.sync_inbox().await.unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(service.messages()[0].message, invite);
        assert_eq!(service.invites().received.len(), 1);
        service.shutdown().await;
        drop(server);
    }

    #[test]
    fn stored_scan_ignores_presence_counts_budgets_and_keeps_invite_cursor() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        let presence = seal(
            &peer,
            &owner.public_key(),
            &live_message(now, 1, PresenceState::Online),
        )
        .unwrap();
        let invite = EventBuilder::new(Kind::GiftWrap, "invite ciphertext")
            .custom_created_at(Timestamp::from_secs(now - 100))
            .tag(Tag::public_key(owner.public_key()))
            .finalize(&peer)
            .unwrap();
        let filter = Filter::new()
            .kind(Kind::GiftWrap)
            .pubkey(owner.public_key());
        let mut scan = empty_scan();
        let mut events = EventBatch::new();
        let mut budget = FetchBudget::default();
        let mut page = Page::default();
        record_inbox_delivery(
            presence.clone(),
            &filter,
            true,
            &mut scan,
            &mut events,
            &mut budget,
            &mut page,
        )
        .unwrap();
        assert_eq!(scan.events, 1);
        assert_eq!(scan.ignored, 1);
        assert_eq!(scan.bytes, presence.as_json().len());
        assert_eq!(budget.events, 1);
        assert!(events.is_empty());
        assert_eq!(page.oldest, None);
        record_inbox_delivery(
            invite.clone(),
            &filter,
            true,
            &mut scan,
            &mut events,
            &mut budget,
            &mut page,
        )
        .unwrap();
        assert_eq!(scan.events, 2);
        assert_eq!(scan.ignored, 1);
        assert_eq!(
            budget.bytes,
            presence.as_json().len() + invite.as_json().len()
        );
        assert_eq!(page.oldest, Some(now - 100));
        assert_eq!(page.events + page.ignored, 2);
        assert_eq!(events.len(), 1);
        assert_eq!(events.values().next().unwrap().id, invite.id);
        assert!(!page.repeated());
        // Presence counts even at the event and byte budget boundaries.
        for byte_cap in [false, true] {
            let mut scan = empty_scan();
            let mut budget = FetchBudget {
                events: if byte_cap {
                    0
                } else {
                    MAX_INBOX_EVENTS_PER_SYNC - 1
                },
                bytes: if byte_cap {
                    MAX_INBOX_BYTES_PER_SYNC - presence.as_json().len()
                } else {
                    0
                },
                ..FetchBudget::default()
            };
            let result = record_inbox_delivery(
                presence.clone(),
                &filter,
                true,
                &mut scan,
                &mut EventBatch::new(),
                &mut budget,
                &mut Page::default(),
            );
            assert_eq!(
                result,
                Err("This relay's share of the inbox event or byte budget was exhausted.")
            );
            assert_eq!(scan.ignored, 1);
            assert_eq!(
                scan.stopped_by,
                Some(if byte_cap {
                    StopReason::ByteBudget
                } else {
                    StopReason::EventCap
                })
            );
        }
        // Every other mismatch still terminates the page.
        let mismatch = EventBuilder::new(Kind::TextNote, "wrong kind")
            .finalize(&peer)
            .unwrap();
        assert_eq!(
            record_inbox_delivery(
                mismatch,
                &filter,
                true,
                &mut empty_scan(),
                &mut EventBatch::new(),
                &mut FetchBudget::default(),
                &mut Page::default()
            ),
            Err("The relay returned an event outside the requested page.")
        );
    }

    struct FlowTemp(PathBuf);
    impl FlowTemp {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("nosblox-signal-flow-{}", super::super::new_id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn state_path(&self) -> PathBuf {
            self.0.join(SIGNAL_STATE_FILE)
        }
    }
    impl Drop for FlowTemp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn flow_descriptor() -> SessionDescriptor {
        SessionDescriptor {
            session_id: "44444444444444444444444444444444".into(),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            game_version: None,
            join: Join::Address {
                host: "192.168.1.10".into(),
                port: 25565,
            },
        }
    }

    fn live_message(now: u64, id: u128, state: PresenceState) -> SignalMessage {
        SignalMessage::Presence {
            v: 1,
            id: format!("{id:032x}"),
            sent_at: now,
            expires_at: now + 300,
            state,
            package_id: Some("skycraft".into()),
            package_title: Some("SkyCraft".into()),
        }
    }

    #[test]
    fn presence_memory_latest_expiry_offline_and_unfollow_are_memory_only() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let message = live_message(now, 1, PresenceState::Playing);
        let event = seal(&peer, &owner.public_key(), &message).unwrap();
        assert!(memory.receive(&event, now));
        let got = memory.view(now);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].npub, npub(&peer.public_key()));
        assert_eq!(got[0].state, ContactPresenceState::Playing);
        assert_eq!(got[0].package_id.as_deref(), Some("skycraft"));
        assert_eq!(got[0].package_title.as_deref(), Some("SkyCraft"));
        assert_eq!(
            memory.view(now + 299)[0].state,
            ContactPresenceState::Playing
        );
        let expired = memory.view(now + 300);
        assert_eq!(expired[0].state, ContactPresenceState::Unknown);
        assert!(expired[0].package_id.is_none());
        assert!(expired[0].package_title.is_none());
        // A supplied display clock cannot advance the live acceptance clock.
        let event = seal(
            &peer,
            &owner.public_key(),
            &live_message(now + 10, 2, PresenceState::Offline),
        )
        .unwrap();
        assert!(memory.receive(&event, now + 10));
        assert_eq!(
            memory.view(now + 10)[0].state,
            ContactPresenceState::Offline
        );
        assert_eq!(memory.latest.len(), 1);
        memory.set_allowlist(HashSet::new());
        assert!(memory.view(now + 10).is_empty());
        assert!(memory.last_received.is_empty());
        assert!(!memory.receive(&event, now + 20));
        memory.set_allowlist(HashSet::from([peer.public_key()]));
        assert!(!memory.receive(&event, now + 20));
        assert!(memory.view(now + 20).is_empty());
    }

    #[test]
    fn presence_memory_replay_and_sender_rate_are_bounded_until_expiry() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let first = live_message(now, 1, PresenceState::Online);
        let wrap = seal(&peer, &owner.public_key(), &first).unwrap();
        assert!(memory.receive(&wrap, now));
        assert!(!memory.receive(&wrap, now));
        let newer = seal(
            &peer,
            &owner.public_key(),
            &live_message(now + 1, 2, PresenceState::Away),
        )
        .unwrap();
        assert!(!memory.receive(&newer, now + 9));
        assert!(!memory.receive(&wrap, now + 10));
        let rewrapped = seal(&peer, &owner.public_key(), &first).unwrap();
        assert!(!memory.receive(&rewrapped, now + 10));
        assert_eq!(memory.floor.len(), 1);
        assert!(memory.receive(&newer, now + 10));
        assert_eq!(memory.floor.len(), 1);
        assert_eq!(memory.latest.len(), 1);
        assert_eq!(memory.last_received.len(), 1);
        assert_eq!(memory.view(now + 10)[0].state, ContactPresenceState::Away);
        assert!(!memory.receive(&wrap, now + 301));
        assert!(!memory.receive(&newer, now + 301));
        assert_eq!(memory.floor.len(), 1);
        // Once the floor's message is too old to accept, the floor is dropped.
        assert!(!memory.receive(&newer, now + 302));
        assert!(memory.floor.is_empty());
    }

    #[test]
    fn presence_memory_accepts_offline_inside_the_sender_interval() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let playing = seal(
            &peer,
            &owner.public_key(),
            &live_message(now, 1, PresenceState::Playing),
        )
        .unwrap();
        assert!(memory.receive(&playing, now));
        let away = seal(
            &peer,
            &owner.public_key(),
            &live_message(now + 1, 2, PresenceState::Away),
        )
        .unwrap();
        assert!(!memory.receive(&away, now + 1));
        let offline = seal(
            &peer,
            &owner.public_key(),
            &live_message(now + 2, 3, PresenceState::Offline),
        )
        .unwrap();
        assert!(memory.receive(&offline, now + 2));
        assert_eq!(memory.view(now + 2)[0].state, ContactPresenceState::Offline);
        // A replayed offline wrap is still refused.
        assert!(!memory.receive(&offline, now + 3));
    }

    #[test]
    fn presence_offline_wins_equal_sent_at_with_lower_id_in_both_orders() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        for other in [
            PresenceState::Online,
            PresenceState::Away,
            PresenceState::Playing,
        ] {
            let offline = seal(
                &peer,
                &owner.public_key(),
                &live_message(now, 1, PresenceState::Offline),
            )
            .unwrap();
            let active = seal(&peer, &owner.public_key(), &live_message(now, 2, other)).unwrap();
            for events in [[&offline, &active], [&active, &offline]] {
                let mut memory =
                    PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
                for (index, event) in events.into_iter().enumerate() {
                    // Latest wins: the active status is refused after offline.
                    assert_eq!(
                        memory.receive(event, now + index as u64 * 10),
                        index == 0 || event.id == offline.id
                    );
                }
                assert_eq!(
                    memory.view(now + 10)[0].state,
                    ContactPresenceState::Offline
                );
                assert_eq!(
                    memory.latest[&peer.public_key()].id(),
                    "00000000000000000000000000000001"
                );
                let later =
                    seal(&peer, &owner.public_key(), &live_message(now + 1, 3, other)).unwrap();
                assert!(memory.receive(&later, now + 20));
                assert_eq!(
                    memory.view(now + 20)[0].state,
                    ContactPresenceState::from(other)
                );
            }
        }
    }

    #[tokio::test]
    async fn presence_liveness_tracks_closed_and_disconnect_per_relay() {
        let first = RelayUrl::parse("wss://first.example").unwrap();
        let second = RelayUrl::parse("wss://second.example").unwrap();
        let id = SubscriptionId::new("presence");
        let task = tokio::spawn(std::future::pending());
        let live = PresenceSubscription {
            enabled: true,
            id: Some(id.clone()),
            task: Some(task),
            carriers: Arc::new(Mutex::new(PresenceCarriers {
                ready: true,
                active: BTreeSet::from([first.clone(), second.clone()]),
                ..PresenceCarriers::default()
            })),
            sign_ins: Arc::default(),
        };
        let closed = |id| RelayNotification::Message {
            message: Box::new(RelayMessage::Closed {
                subscription_id: std::borrow::Cow::Owned(id),
                message: std::borrow::Cow::Borrowed("error: closed"),
            }),
        };
        assert!(!lock(&live.carriers).observe(
            &first,
            &id,
            Some(&closed(SubscriptionId::new("inbox")))
        ));
        assert!(live.live());
        assert_eq!(lock(&live.carriers).active.len(), 2);
        assert!(lock(&live.carriers).failed.is_empty());
        // A plain CLOSED asks for no sign-in and is reported for that relay.
        assert!(!lock(&live.carriers).observe(&first, &id, Some(&closed(id.clone()))));
        assert!(live.live());
        assert_eq!(lock(&live.carriers).active.len(), 1);
        assert_eq!(
            lock(&live.carriers).failed[&first],
            "The relay closed the presence subscription."
        );
        assert!(!lock(&live.carriers).observe(
            &second,
            &id,
            Some(&RelayNotification::RelayStatus {
                status: RelayStatus::Disconnected,
            }),
        ));
        assert!(!live.live());
        assert!(lock(&live.carriers).active.is_empty());
        assert_eq!(
            lock(&live.carriers).failed[&second],
            "The relay disconnected."
        );
        live.task.unwrap().abort();
    }

    /// S7.2a rule 4: only `auth-required` on this subscription asks for a
    /// sign-in, and the per-relay text says whether one was already given.
    #[test]
    fn presence_closed_for_sign_in_is_told_apart_and_reported_per_relay() {
        let relay = RelayUrl::parse("wss://own.example").unwrap();
        let id = SubscriptionId::new("presence");
        let closed = |id: &SubscriptionId, reason: &'static str| RelayNotification::Message {
            message: Box::new(RelayMessage::Closed {
                subscription_id: std::borrow::Cow::Owned(id.clone()),
                message: std::borrow::Cow::Borrowed(reason),
            }),
        };
        let mut carriers = PresenceCarriers {
            ready: true,
            active: BTreeSet::from([relay.clone()]),
            ..PresenceCarriers::default()
        };
        // Another subscription's refusal is not ours.
        let other = SubscriptionId::new("inbox");
        assert!(!carriers.observe(&relay, &id, Some(&closed(&other, "auth-required: x"))));
        assert!(carriers.active.contains(&relay));
        // Text that only mentions the words asks for nothing.
        assert!(!carriers.observe(
            &relay,
            &id,
            Some(&closed(&id, "blocked: auth-required is not a prefix"))
        ));
        // A relay that refuses the account (a whitelist) is reported as such.
        assert_eq!(carriers.failed[&relay], ACCOUNT_REFUSED);
        carriers.active.insert(relay.clone());
        assert!(!carriers.observe(
            &relay,
            &id,
            Some(&closed(
                &id,
                "restricted: your public key is not in the whitelist"
            ))
        ));
        assert_eq!(carriers.failed[&relay], ACCOUNT_REFUSED);
        carriers.active.insert(relay.clone());
        assert!(carriers.observe(&relay, &id, Some(&closed(&id, "auth-required: sign in"))));
        assert!(!carriers.active.contains(&relay));
        assert_eq!(carriers.failed[&relay], SIGN_IN_REQUIRED);
        // After a sign-in the same refusal means the relay refused it.
        carriers.signed_in.insert(relay.clone());
        carriers.active.insert(relay.clone());
        assert!(carriers.observe(&relay, &id, Some(&closed(&id, "auth-required: sign in"))));
        assert_eq!(carriers.failed[&relay], SIGN_IN_REFUSED);
    }

    #[test]
    fn presence_memory_orders_by_inner_time_then_id_and_ignores_strangers() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let stranger = Keys::generate();
        let now = 200_000;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let stranger_wrap = seal(
            &stranger,
            &owner.public_key(),
            &live_message(now, 100, PresenceState::Playing),
        )
        .unwrap();
        assert!(!memory.receive(&stranger_wrap, now));
        assert!(memory.latest.is_empty());
        assert!(memory.last_received.is_empty());
        assert!(memory.floor.is_empty());
        for (received_at, sent_at, id, state, expected) in [
            (
                now,
                now,
                2,
                PresenceState::Online,
                ContactPresenceState::Online,
            ),
            (
                now + 10,
                now,
                3,
                PresenceState::Away,
                ContactPresenceState::Away,
            ),
            (
                now + 20,
                now,
                1,
                PresenceState::Playing,
                ContactPresenceState::Away,
            ),
            (
                now + 30,
                now - 1,
                100,
                PresenceState::Playing,
                ContactPresenceState::Away,
            ),
            (
                now + 40,
                now + 1,
                4,
                PresenceState::Offline,
                ContactPresenceState::Offline,
            ),
        ] {
            let event = seal(
                &peer,
                &owner.public_key(),
                &live_message(sent_at, id, state),
            )
            .unwrap();
            // Only a newer status is accepted; older ones change nothing.
            let newer = expected == ContactPresenceState::from(state);
            assert_eq!(memory.receive(&event, received_at), newer);
            assert_eq!(memory.view(received_at)[0].state, expected);
            assert_eq!(memory.latest.len(), 1);
            assert_eq!(memory.floor.len(), 1);
        }
    }

    #[test]
    fn presence_memory_bounds_pre_crypto_work_at_64_wraps_per_second() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let junk = EventBuilder::new(Kind::Custom(21059), "not ciphertext")
            .tag(Tag::public_key(owner.public_key()))
            .finalize(&peer)
            .unwrap();
        for _ in 0..64 {
            assert!(!memory.receive(&junk, now));
        }
        let valid = seal(
            &peer,
            &owner.public_key(),
            &live_message(now, 1, PresenceState::Online),
        )
        .unwrap();
        assert!(!memory.receive(&valid, now));
        assert_eq!(memory.budget_used, 64);
        assert!(memory.latest.is_empty());
        assert!(memory.receive(&valid, now + 1));
        assert_eq!(memory.budget_used, 1);
    }

    #[tokio::test]
    async fn presence_send_validates_all_recipients_and_never_writes_state() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let before = fs::read(dir.state_path()).unwrap();
        let error = service
            .send_presence(&[peer; 65], PresenceState::Online, None, None)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalInvalid);
        let error = service
            .send_presence(
                &[peer, Keys::generate().public_key()],
                PresenceState::Online,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalNotContact);
        let error = service
            .send_presence(&[peer], PresenceState::Playing, None, Some("x".repeat(65)))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalInvalid);
        assert!(service.client.relays().all().await.is_empty());
        assert!(service.presence(unix_now()).is_empty());
        let sent = service.sent();
        let report = service
            .send_presence(
                &[peer, peer],
                PresenceState::Playing,
                Some("skycraft".into()),
                Some("SkyCraft".into()),
            )
            .await
            .unwrap();
        assert_eq!(report.recipients.len(), 1);
        assert_eq!(report.recipients[0].recipient_npub, npub(&peer));
        assert!(report.recipients[0].accepted_by.is_empty());
        assert_eq!(service.sent(), sent);
        assert_eq!(fs::read(dir.state_path()).unwrap(), before);
        service.shutdown().await;
    }

    #[tokio::test]
    async fn presence_receive_stop_and_unfollow_leave_disk_unchanged_and_keep_live_replay() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate();
        let service = offline_flow_service(&dir, &owner, peer.public_key()).await;
        let before = fs::read(dir.state_path()).unwrap();
        let now = unix_now();
        let event = seal(
            &peer,
            &owner.public_key(),
            &live_message(now, 1, PresenceState::Playing),
        )
        .unwrap();
        let mut memory = PresenceMemory::new(owner, HashSet::from([peer.public_key()]));
        assert!(memory.receive(&event, now));
        *lock(&service.presence_memory) = Some(memory);
        assert_eq!(
            service.presence(now)[0].state,
            ContactPresenceState::Playing
        );
        service.stop_presence().await;
        assert_eq!(
            service.presence(now)[0].state,
            ContactPresenceState::Playing
        );
        {
            let mut guard = lock(&service.presence_memory);
            let memory = guard.as_mut().unwrap();
            assert_eq!(memory.floor.len(), 1);
            assert!(!memory.receive(&event, now + 10));
        }
        service.set_allowlist(HashSet::new()).await;
        assert!(service.presence(now).is_empty());
        assert_eq!(fs::read(dir.state_path()).unwrap(), before);
        service.shutdown().await;
        assert_eq!(fs::read(dir.state_path()).unwrap(), before);
    }

    #[tokio::test]
    async fn presence_remote_and_read_only_refuse_with_existing_identity_errors() {
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        for (identity, expected, explanation) in [
            (
                LoadedIdentity::ReadOnly(owner.public_key()),
                ErrorCode::IdentityReadOnly,
                "This identity has no secret key. Import it to send or decrypt signaling messages.",
            ),
            (
                LoadedIdentity::Remote(crate::RemoteIdentity {
                    user: owner.public_key(),
                    signer: peer,
                    relays: vec!["wss://signer.example".into()],
                    client_keys: Keys::generate(),
                    connect_secret: None,
                }),
                ErrorCode::IdentityRemote,
                "Invites need a key on this PC for now. Your signer app cannot encrypt them yet.",
            ),
        ] {
            let dir = FlowTemp::new();
            let service = SignalService::start(
                SignalConfig {
                    data_dir: dir.0.clone(),
                    timeout: Duration::from_millis(10),
                    allow_loopback_ws: false,
                    discovery_relays: vec![],
                },
                identity,
                vec![],
                HashSet::from([peer]),
            )
            .await
            .unwrap();
            let error = service
                .send_presence(&[peer], PresenceState::Online, None, None)
                .await
                .unwrap_err();
            assert_eq!(error.code, expected);
            assert_eq!(error.message, explanation);
            let error = service.start_presence().await.unwrap_err();
            assert_eq!(error.code, expected);
            assert_eq!(error.message, explanation);
            assert!(service.presence(unix_now()).is_empty());
            assert!(!dir.state_path().exists());
            service.shutdown().await;
        }
    }

    fn flow_book(peer: PublicKey, now: u64) -> InviteBook {
        InviteBook {
            pending_revocations: vec![],
            hosted: vec![HostedInvite {
                invite_id: HOSTED_ID.into(),
                invitee: peer,
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: None,
                created_at: now,
                expires_at: now + 86400,
                state: HostedInviteState::Accepted,
            }],
            received: [
                (RECEIVED_ID, ReceivedInviteState::Pending),
                (
                    JOINABLE_ID,
                    ReceivedInviteState::Joinable {
                        descriptor: flow_descriptor(),
                        session_expires_at: now + 43200,
                    },
                ),
            ]
            .into_iter()
            .map(|(id, state)| ReceivedInvite {
                invite_id: id.into(),
                host: peer,
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: None,
                note: None,
                expires_at: now + 86400,
                state,
            })
            .collect(),
        }
    }

    async fn offline_flow_service(dir: &FlowTemp, owner: &Keys, peer: PublicKey) -> SignalService {
        let now = unix_now();
        let message = SignalMessage::Invite {
            v: 1,
            id: "55555555555555555555555555555555".into(),
            sent_at: now,
            expires_at: now + 86400,
            invite_id: HOSTED_ID.into(),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let state = json!({
            "version": 1,
            "owner": owner.public_key().to_hex(),
            "highWaterNow": now,
            "received": [],
            "sent": [{"message": message, "report": {
                "messageId": message.id(),
                "recipientNpub": npub(&peer),
                "acceptedBy": ["wss://fixture.example"],
                "rejectedBy": [],
                "inboxSource": "fallback"
            }}],
            "invites": flow_book(peer, now),
            "replay": []
        });
        fs::write(dir.state_path(), serde_json::to_vec(&state).unwrap()).unwrap();
        SignalService::start(
            SignalConfig {
                data_dir: dir.0.clone(),
                timeout: Duration::from_millis(100),
                allow_loopback_ws: true,
                discovery_relays: vec![],
            },
            LoadedIdentity::Local(owner.clone()),
            vec![],
            HashSet::from([peer]),
        )
        .await
        .unwrap()
    }

    fn flow_snapshot(service: &SignalService, dir: &FlowTemp) -> (Vec<u8>, Vec<u8>) {
        (
            serde_json::to_vec(&*lock(&service.state)).unwrap(),
            fs::read(dir.state_path()).unwrap(),
        )
    }

    fn set_clock(service: &mut SignalService, wall: u64) {
        service.clock = Arc::new(move || wall);
    }

    #[tokio::test]
    async fn clock_floor_sync_reports_both_times_and_honors_skew() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let floor = lock(&service.state).high_water_now;
        let before = flow_snapshot(&service, &dir);
        // Exactly the allowed skew still reaches the (empty) relay set.
        assert_eq!(
            service
                .sync_inbox_at(floor - MAX_FUTURE_SKEW_SECS)
                .await
                .unwrap_err()
                .code,
            ErrorCode::RelayUnreachable
        );
        for wall in [
            floor - MAX_FUTURE_SKEW_SECS - 1,
            floor - WRAP_EXPIRATION_SECS - 1,
        ] {
            let error = service.sync_inbox_at(wall).await.unwrap_err();
            assert_eq!(error.code, ErrorCode::SignalClockBehind);
            assert!(error.message.contains(&wall.to_string()));
            assert!(error.message.contains(&floor.to_string()));
            assert_eq!(flow_snapshot(&service, &dir), before);
        }
        service.shutdown().await;
    }

    #[tokio::test]
    async fn clock_floor_reset_is_durable_preserves_replay_and_leaves_a_behind_floor_unchanged() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate();
        let mut service = offline_flow_service(&dir, &owner, peer.public_key()).await;
        let wall = lock(&service.state).high_water_now;
        set_clock(&mut service, wall);
        let message = SignalMessage::Invite {
            v: 1,
            id: "6".repeat(32),
            sent_at: wall,
            expires_at: wall + 86400,
            invite_id: "6".repeat(32),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let wrap = seal(&peer, &owner.public_key(), &message).unwrap();
        let mut inbox = Inbox::new(owner.clone(), HashSet::from([peer.public_key()]));
        inbox.accept(&wrap, wall + 3600).unwrap();
        let mut next = lock(&service.state).clone();
        next.high_water_now = wall + 3600;
        next.set_replay(inbox.replay_entries());
        service.commit(next).unwrap();
        let before = lock(&service.state).clone();
        service.reset_clock_floor().unwrap();
        let mut expected = serde_json::to_value(before).unwrap();
        expected["highWaterNow"] = wall.into();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.state_path()).unwrap()).unwrap();
        assert_eq!(saved, expected);
        assert_eq!(
            serde_json::to_value(&*lock(&service.state)).unwrap(),
            expected
        );
        // Both the exact event id and a new envelope of the same message stay refused.
        let (loaded, _) = service.store.load(&owner.public_key(), wall).unwrap();
        let mut restored = Inbox::with_replay_entries(
            owner.clone(),
            HashSet::from([peer.public_key()]),
            loaded.replay_entries().unwrap(),
        )
        .unwrap();
        assert!(matches!(
            restored.accept(&wrap, wall),
            Err(super::super::Rejection::Duplicate)
        ));
        let rewrapped = seal(&peer, &owner.public_key(), &message).unwrap();
        assert!(matches!(
            restored.accept(&rewrapped, wall),
            Err(super::super::Rejection::Duplicate)
        ));
        // No-op means no save, including when the atomic writer is blocked.
        set_clock(&mut service, wall + 1);
        let temp = dir
            .0
            .join(format!(".{SIGNAL_STATE_FILE}.{}.tmp", std::process::id()));
        fs::create_dir(&temp).unwrap();
        service.reset_clock_floor().unwrap();
        assert_eq!(lock(&service.state).high_water_now, wall);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(dir.state_path()).unwrap())
                .unwrap(),
            expected
        );
        fs::remove_dir(temp).unwrap();
        service.shutdown().await;
    }

    #[tokio::test]
    async fn clock_floor_reset_refuses_an_inflight_write() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let mut service = offline_flow_service(&dir, &owner, Keys::generate().public_key()).await;
        let floor = lock(&service.state).high_water_now;
        set_clock(&mut service, floor - 3600);
        let before = flow_snapshot(&service, &dir);
        let operation = service.operation.lock().await;
        assert_eq!(
            service.reset_clock_floor().unwrap_err().code,
            ErrorCode::SignalFlow
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        drop(operation);
        service.shutdown().await;
    }

    #[tokio::test]
    async fn clock_floor_reset_failed_save_keeps_memory_and_disk_unchanged() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let mut service = offline_flow_service(&dir, &owner, Keys::generate().public_key()).await;
        let floor = lock(&service.state).high_water_now;
        set_clock(&mut service, floor - 3600);
        let before = flow_snapshot(&service, &dir);
        let temp = dir
            .0
            .join(format!(".{SIGNAL_STATE_FILE}.{}.tmp", std::process::id()));
        fs::create_dir(&temp).unwrap();
        assert_eq!(service.reset_clock_floor().unwrap_err().code, ErrorCode::Io);
        assert_eq!(flow_snapshot(&service, &dir), before);
        fs::remove_dir(temp).unwrap();
        service.shutdown().await;
    }

    #[tokio::test]
    async fn fast_clock_sync_then_reset_recovers_sends_without_accepting_seen_events() {
        // Probe first: SDK automatic port discovery can spin when sockets are denied.
        // A parallel test can take the probed port before the relay binds it,
        // so retry on AddrInUse (RV4).
        let mut started = None;
        for _ in 0..16 {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .expect("clock recovery fixture needs a loopback socket");
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let relay = nostr_sdk::local_relay::LocalRelay::builder()
                .port(port)
                .build();
            match relay.run().await {
                Ok(_) => {
                    started = Some(relay);
                    break;
                }
                Err(error) if format!("{error:?}").contains("AddrInUse") => continue,
                Err(error) => panic!("LocalRelay did not start: {error}"),
            }
        }
        let relay = started.expect("no free loopback port for LocalRelay after 16 tries");
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate();
        let wall = unix_now();
        let url = relay.url().await.to_string();
        let mut service = SignalService::start(
            SignalConfig {
                data_dir: dir.0.clone(),
                timeout: Duration::from_secs(3),
                allow_loopback_ws: true,
                discovery_relays: vec![],
            },
            LoadedIdentity::Local(owner.clone()),
            vec![RelayEntry::public(&url, true, true)],
            HashSet::from([peer.public_key()]),
        )
        .await
        .unwrap();
        let message = SignalMessage::Invite {
            v: 1,
            id: "6".repeat(32),
            sent_at: wall,
            expires_at: wall + 86400,
            invite_id: "6".repeat(32),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let wrap = seal(&peer, &owner.public_key(), &message).unwrap();
        assert!(relay.add_event(wrap).await.unwrap().is_success());
        set_clock(&mut service, wall + 3600);
        assert_eq!(service.sync_inbox().await.unwrap().accepted, 1);
        set_clock(&mut service, wall);
        assert_eq!(
            service
                .invite(
                    &peer.public_key(),
                    "skycraft".into(),
                    "0.1.2".into(),
                    None,
                    None,
                    86400
                )
                .await
                .unwrap_err()
                .code,
            ErrorCode::SignalClockBehind
        );
        assert_eq!(
            service.sync_inbox().await.unwrap_err().code,
            ErrorCode::SignalClockBehind
        );
        service.reset_clock_floor().unwrap();
        assert_eq!(lock(&service.state).high_water_now, wall);
        let (_, report) = service
            .invite(
                &peer.public_key(),
                "skycraft".into(),
                "0.1.2".into(),
                None,
                None,
                86400,
            )
            .await
            .unwrap();
        assert!(!report.accepted_by.is_empty());
        let report = service.sync_inbox().await.unwrap();
        assert_eq!(report.accepted, 0);
        assert_eq!(report.rejected.get("SIGNAL_DUPLICATE"), Some(&1));
        service.shutdown().await;
        relay.shutdown();
    }

    #[tokio::test]
    async fn no_relay_acceptance_keeps_every_flow_operation_and_file_unchanged() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let before = flow_snapshot(&service, &dir);
        assert_eq!(
            service
                .invite(&peer, "skycraft".into(), "0.1.2".into(), None, None, 86400)
                .await
                .unwrap_err()
                .code,
            ErrorCode::PublishFailed
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        for accept in [true, false] {
            assert_eq!(
                service.respond(RECEIVED_ID, accept).await.unwrap_err().code,
                ErrorCode::PublishFailed
            );
            assert_eq!(flow_snapshot(&service, &dir), before);
        }
        assert_eq!(
            service
                .send_session(HOSTED_ID, flow_descriptor())
                .await
                .unwrap_err()
                .code,
            ErrorCode::PublishFailed
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        assert_eq!(
            service.revoke(HOSTED_ID, None).await.unwrap_err().code,
            ErrorCode::PublishFailed
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        assert_eq!(
            service
                .sync_inbox_at(unix_now() + 86401)
                .await
                .unwrap_err()
                .code,
            ErrorCode::RelayUnreachable
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        service.shutdown().await;
    }

    #[tokio::test]
    async fn follow_up_operations_check_the_books_counterparty_is_still_a_contact() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        // Another contact cannot stand in for the invite's original peer.
        service
            .set_allowlist(HashSet::from([Keys::generate().public_key()]))
            .await;
        let before = flow_snapshot(&service, &dir);
        for accept in [true, false] {
            assert_eq!(
                service.respond(RECEIVED_ID, accept).await.unwrap_err().code,
                ErrorCode::SignalNotContact
            );
            assert_eq!(flow_snapshot(&service, &dir), before);
        }
        assert_eq!(
            service
                .send_session(HOSTED_ID, flow_descriptor())
                .await
                .unwrap_err()
                .code,
            ErrorCode::SignalNotContact
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        assert_eq!(
            service.revoke(HOSTED_ID, None).await.unwrap_err().code,
            ErrorCode::SignalNotContact
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        service.shutdown().await;
    }

    #[tokio::test]
    async fn consent_and_high_water_expiry_refuse_operations_before_transport_or_writes() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let mut state = lock(&service.state).clone();
        state.invites.hosted[0].state = HostedInviteState::Invited;
        // Ahead of the wall clock, but within the skew that sends tolerate.
        state.high_water_now = unix_now() + 200;
        state.invites.received[1].state = ReceivedInviteState::Joinable {
            descriptor: flow_descriptor(),
            session_expires_at: state.high_water_now,
        };
        service.commit(state).unwrap();
        let before = flow_snapshot(&service, &dir);
        let error = service
            .send_session(HOSTED_ID, flow_descriptor())
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalFlow);
        assert_eq!(
            error.message,
            "This sender or action is not allowed for this invite state."
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        let error = service.mark_joined(JOINABLE_ID).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::SignalFlow);
        assert_eq!(error.message, "The invite or message has expired.");
        assert_eq!(flow_snapshot(&service, &dir), before);
        // Beyond the skew, every flow send refuses before the book or relays.
        let mut state = lock(&service.state).clone();
        state.invites.hosted[0].state = HostedInviteState::Accepted;
        state.high_water_now = unix_now() + 1000;
        service.commit(state).unwrap();
        let before = flow_snapshot(&service, &dir);
        for error in [
            service
                .send_session(HOSTED_ID, flow_descriptor())
                .await
                .unwrap_err(),
            service.revoke(HOSTED_ID, None).await.unwrap_err(),
            service.respond(RECEIVED_ID, true).await.unwrap_err(),
        ] {
            assert_eq!(error.code, ErrorCode::SignalClockBehind);
        }
        assert_eq!(flow_snapshot(&service, &dir), before);
        service.shutdown().await;
    }

    #[tokio::test]
    async fn mark_joined_persists_locally_and_failed_save_does_not_commit() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let before = flow_snapshot(&service, &dir);
        // Block only the atomic writer's owned temporary path.
        let temp_path = dir
            .0
            .join(format!(".{SIGNAL_STATE_FILE}.{}.tmp", std::process::id()));
        fs::create_dir(&temp_path).unwrap();
        assert_eq!(
            service.mark_joined(JOINABLE_ID).await.unwrap_err().code,
            ErrorCode::Io
        );
        assert_eq!(flow_snapshot(&service, &dir), before);
        fs::remove_dir(&temp_path).unwrap();
        let sent = service.sent();
        let joined = service.mark_joined(JOINABLE_ID).await.unwrap();
        assert!(matches!(
            &joined.state,
            ReceivedInviteState::Joined { descriptor, session_expires_at }
                if *descriptor == flow_descriptor() && *session_expires_at > unix_now()
        ));
        // SL2: joining again from the same live invite succeeds and changes nothing.
        assert_eq!(service.mark_joined(JOINABLE_ID).await.unwrap(), joined);
        assert_eq!(service.sent(), sent);
        let book = serde_json::to_vec(&service.invites()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.state_path()).unwrap()).unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["invites"]["received"][1]["state"]["state"], "joined");
        service.shutdown().await;
        let restarted = SignalService::start(
            service.config.clone(),
            LoadedIdentity::Local(owner),
            vec![],
            HashSet::from([peer]),
        )
        .await
        .unwrap();
        assert_eq!(serde_json::to_vec(&restarted.invites()).unwrap(), book);
        assert_eq!(restarted.sent(), sent);
        restarted.shutdown().await;
    }

    fn flow_report() -> InboxReport {
        InboxReport {
            accepted: 0,
            rejected: BTreeMap::new(),
            flow_applied: 0,
            flow_refused: BTreeMap::new(),
            answered: vec![],
            failed: vec![],
            relays: vec![],
            truncated: false,
        }
    }

    #[tokio::test]
    async fn remote_identity_lists_work_but_all_invite_operations_refuse_without_changes() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let local = offline_flow_service(&dir, &owner, peer).await;
        let config = local.config.clone();
        local.shutdown().await;
        drop(local);
        let service = SignalService::start(
            config,
            LoadedIdentity::Remote(crate::RemoteIdentity {
                user: owner.public_key(),
                signer: Keys::generate().public_key(),
                relays: vec!["wss://signer.example".into()],
                client_keys: Keys::generate(),
                connect_secret: None,
            }),
            vec![],
            HashSet::from([peer]),
        )
        .await
        .unwrap();
        assert_eq!(service.invites().hosted.len(), 1);
        assert_eq!(service.invites().received.len(), 2);
        assert!(service.messages().is_empty());
        assert_eq!(service.sent().len(), 1);
        assert!(service.client.relays().await.is_empty());
        let before = flow_snapshot(&service, &dir);
        let now = unix_now();
        let presence = SignalMessage::Presence {
            v: 1,
            id: "44444444444444444444444444444444".into(),
            sent_at: now,
            expires_at: now + 600,
            state: PresenceState::Online,
            package_id: None,
            package_title: None,
        };
        let raw_invite = service.sent()[0].message.clone();
        for error in [
            service.send(&peer, presence).await.unwrap_err(),
            service.send(&peer, raw_invite).await.unwrap_err(),
            service.sync_inbox().await.unwrap_err(),
            service.sync_inbox_at(now).await.unwrap_err(),
            service
                .invite(&peer, "skycraft".into(), "0.1.2".into(), None, None, 600)
                .await
                .unwrap_err(),
            service.respond(RECEIVED_ID, true).await.unwrap_err(),
            service.respond(RECEIVED_ID, false).await.unwrap_err(),
            service
                .send_session(HOSTED_ID, flow_descriptor())
                .await
                .unwrap_err(),
            service.revoke(HOSTED_ID, None).await.unwrap_err(),
            service.mark_joined(JOINABLE_ID).await.unwrap_err(),
        ] {
            assert_eq!(error.code, ErrorCode::IdentityRemote);
            assert_eq!(
                error.message,
                "Invites need a key on this PC for now. Your signer app cannot encrypt them yet."
            );
            assert_eq!(flow_snapshot(&service, &dir), before);
        }
        assert!(service.client.relays().await.is_empty());
        service.shutdown().await;
    }

    #[tokio::test]
    async fn public_send_refuses_all_flow_types_before_identity_network_or_state_changes() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        let before = flow_snapshot(&service, &dir);
        let now = unix_now();
        for message in [
            SignalMessage::Invite {
                v: 1,
                id: HOSTED_ID.into(),
                sent_at: now,
                expires_at: now + 86400,
                invite_id: HOSTED_ID.into(),
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: None,
                note: None,
            },
            SignalMessage::InviteResponse {
                v: 1,
                id: HOSTED_ID.into(),
                sent_at: now,
                expires_at: now + 86400,
                invite_id: HOSTED_ID.into(),
                accept: true,
            },
            SignalMessage::Session {
                v: 1,
                id: HOSTED_ID.into(),
                sent_at: now,
                expires_at: now + 43200,
                invite_id: HOSTED_ID.into(),
                descriptor: flow_descriptor(),
            },
            SignalMessage::Revoke {
                v: 1,
                id: HOSTED_ID.into(),
                sent_at: now,
                expires_at: now + 86400,
                invite_id: HOSTED_ID.into(),
                reason: None,
            },
        ] {
            // A non-contact must still get the flow refusal before transport.
            let error = service
                .send(&Keys::generate().public_key(), message.clone())
                .await
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::SignalFlow);
            assert_eq!(
                error.message,
                "Invites, responses, sessions and revocations can only be sent through the invite operations."
            );
            assert_eq!(flow_snapshot(&service, &dir), before);
            let watch_dir = FlowTemp::new();
            let watch = SignalService::start(
                SignalConfig {
                    data_dir: watch_dir.0.clone(),
                    timeout: Duration::from_millis(100),
                    allow_loopback_ws: true,
                    discovery_relays: vec![],
                },
                LoadedIdentity::ReadOnly(owner.public_key()),
                vec![],
                HashSet::from([peer]),
            )
            .await
            .unwrap();
            assert_eq!(
                watch.send(&peer, message).await.unwrap_err().code,
                ErrorCode::SignalFlow
            );
            assert!(!watch_dir.state_path().exists());
            watch.shutdown().await;
        }
        service.shutdown().await;
    }

    #[test]
    fn incoming_pending_revocations_count_as_applied_and_capacity_refusal_is_counted() {
        let host = Keys::generate().public_key();
        let now = 200_000;
        let messages = (0..201)
            .map(|id| Accepted {
                sender: host,
                message: SignalMessage::Revoke {
                    v: 1,
                    id: format!("{id:032x}"),
                    sent_at: now,
                    expires_at: now + 1000,
                    invite_id: format!("{id:032x}"),
                    reason: None,
                },
            })
            .collect();
        let mut book = InviteBook::default();
        let mut report = flow_report();
        apply_flow(&mut book, messages, now, &mut report);
        assert_eq!(report.flow_applied, 200);
        assert_eq!(
            report.flow_refused,
            BTreeMap::from([("FLOW_TOO_MANY".into(), 1)])
        );
        assert_eq!(book.pending_revocations.len(), 200);
        assert_eq!(book.pending_revocations[0].invite_id, format!("{:032x}", 0));
        assert_eq!(
            book.pending_revocations[199].invite_id,
            format!("{:032x}", 199)
        );
        let before = book.clone();
        let mut repeated_report = flow_report();
        apply_flow(
            &mut book,
            vec![Accepted {
                sender: host,
                message: SignalMessage::Revoke {
                    v: 1,
                    id: "ffffffffffffffffffffffffffffffff".into(),
                    sent_at: now,
                    expires_at: now + 1000,
                    invite_id: format!("{:032x}", 0),
                    reason: None,
                },
            }],
            now,
            &mut repeated_report,
        );
        assert_eq!(book, before);
        assert_eq!(repeated_report.flow_applied, 0);
        assert!(repeated_report.flow_refused.is_empty());
        apply_flow(&mut book, vec![], now + 86400, &mut report);
        assert!(book.pending_revocations.is_empty());
    }

    #[test]
    fn incoming_flow_uses_inner_time_then_type_then_id_and_counts_refusals() {
        let host = Keys::generate().public_key();
        for same_time in [true, false] {
            let now = 200_000;
            // IDs deliberately reverse time order when times differ.
            let invite = SignalMessage::Invite {
                v: 1,
                id: "ffffffffffffffffffffffffffffffff".into(),
                sent_at: now,
                expires_at: now + 86400,
                invite_id: HOSTED_ID.into(),
                package_id: "skycraft".into(),
                package_version: "0.1.2".into(),
                package_sha256: None,
                note: None,
            };
            let revoke = SignalMessage::Revoke {
                v: 1,
                id: "00000000000000000000000000000000".into(),
                sent_at: now + u64::from(!same_time),
                expires_at: now + 86400,
                invite_id: HOSTED_ID.into(),
                reason: None,
            };
            let session = SignalMessage::Session {
                v: 1,
                id: if same_time {
                    "33333333333333333333333333333333"
                } else {
                    "00000000000000000000000000000000"
                }
                .into(),
                sent_at: now + 2 * u64::from(!same_time),
                expires_at: now + 43200,
                invite_id: HOSTED_ID.into(),
                descriptor: flow_descriptor(),
            };
            let presence = SignalMessage::Presence {
                v: 1,
                id: "44444444444444444444444444444444".into(),
                sent_at: now,
                expires_at: now + 600,
                state: PresenceState::Online,
                package_id: None,
                package_title: None,
            };
            let mut book = InviteBook::default();
            let mut report = flow_report();
            apply_flow(
                &mut book,
                [session, revoke, presence, invite]
                    .into_iter()
                    .map(|message| Accepted {
                        sender: host,
                        message,
                    })
                    .collect(),
                now + 2,
                &mut report,
            );
            assert_eq!(book.received.len(), 1);
            assert_eq!(book.received[0].state, ReceivedInviteState::Revoked);
            assert_eq!(report.flow_applied, 2);
            assert_eq!(
                report.flow_refused,
                BTreeMap::from([("FLOW_NOT_ALLOWED".into(), 1)])
            );
            let encoded = serde_json::to_value(&report).unwrap();
            assert_eq!(encoded["flowApplied"], 2);
            assert_eq!(encoded["flowRefused"]["FLOW_NOT_ALLOWED"], 1);
        }
    }

    #[test]
    fn incoming_flow_ignores_duplicate_noops_and_expires_after_application() {
        let peer = Keys::generate().public_key();
        let now = 200_000;
        let mut book = flow_book(peer, now);
        let duplicate = SignalMessage::Invite {
            v: 1,
            id: "66666666666666666666666666666666".into(),
            sent_at: now,
            expires_at: now + 86400,
            invite_id: RECEIVED_ID.into(),
            package_id: "skycraft".into(),
            package_version: "0.1.2".into(),
            package_sha256: None,
            note: None,
        };
        let mut report = flow_report();
        apply_flow(
            &mut book,
            vec![Accepted {
                sender: peer,
                message: duplicate,
            }],
            now,
            &mut report,
        );
        // A duplicate invite changes nothing, so it is neither applied nor refused.
        assert_eq!(report.flow_applied, 0);
        assert!(report.flow_refused.is_empty());
        assert_eq!(book.received[0].state, ReceivedInviteState::Pending);
        apply_flow(&mut book, vec![], now + 86400, &mut report);
        assert_eq!(book.hosted[0].state, HostedInviteState::Expired);
        assert_eq!(book.received[0].state, ReceivedInviteState::Expired);
        assert_eq!(book.received[1].state, ReceivedInviteState::Expired);
    }

    #[test]
    fn operation_flow_errors_use_plain_messages_and_the_appended_stable_code() {
        let error = flow_error(FlowError::NotAllowed);
        assert_eq!(error.code, ErrorCode::SignalFlow);
        assert_eq!(error.code.as_str(), "SIGNAL_FLOW");
        assert_eq!(serde_json::to_value(error.code).unwrap(), "SIGNAL_FLOW");
        assert_eq!(
            error.message,
            "This sender or action is not allowed for this invite state."
        );
    }

    #[test]
    fn private_only_requires_a_nonempty_list_and_duplicate_private_flags_win() {
        let public = RelayEntry::public("wss://relay.example", true, true);
        let private = RelayEntry {
            private: true,
            plaintext_confirmed: true,
            ..public.clone()
        };
        assert!(!private_only(&[]));
        assert!(private_only(std::slice::from_ref(&private)));
        assert!(!private_only(&[private.clone(), public.clone()]));
        let discovery = vec!["wss://discovery.example".into()];
        assert_eq!(
            base_urls(std::slice::from_ref(&private), &discovery),
            BTreeSet::from(["wss://relay.example".into()])
        );
        assert_eq!(
            base_urls(&[], &discovery),
            BTreeSet::from([discovery[0].clone()])
        );
        assert_eq!(
            base_urls(&[private.clone(), public.clone()], &discovery),
            BTreeSet::from(["wss://relay.example".into(), discovery[0].clone()])
        );
        for entries in [vec![private.clone(), public.clone()], vec![public, private]] {
            let normalized = normalize_relays(entries, false).unwrap();
            assert_eq!(normalized.len(), 1);
            assert!(normalized[0].private);
            assert!(normalized[0].plaintext_confirmed);
            assert!(private_only(&normalized));
        }
    }

    #[test]
    fn private_write_union_deduplicates_and_reserves_private_slots_within_sixteen() {
        let private: BTreeSet<_> = (0..9)
            .map(|i| format!("wss://private{i}.example"))
            .collect();
        let recipients: BTreeSet<_> = (0..8).map(|i| format!("wss://inbox{i}.example")).collect();
        let expected: BTreeSet<_> = (0..7)
            .map(|i| format!("wss://inbox{i}.example"))
            .chain((0..9).map(|i| format!("wss://private{i}.example")))
            .collect();
        assert_eq!(with_private_writes(recipients, private.clone()), expected);
        // Eight recipient URLs, one shared with the nine private write relays:
        // the entire union fits, and the shared URL consumes only one slot.
        let recipients = (0..7)
            .map(|i| format!("wss://inbox{i}.example"))
            .chain(["wss://private0.example".into()])
            .collect();
        assert_eq!(with_private_writes(recipients, private.clone()), expected);
        assert_eq!(
            with_private_writes(BTreeSet::new(), private.clone()),
            private
        );
        let all_private: BTreeSet<_> = (0..16)
            .map(|i| format!("wss://private{i}.example"))
            .collect();
        assert_eq!(
            with_private_writes(
                BTreeSet::from(["wss://inbox.example".into()]),
                all_private.clone()
            ),
            all_private
        );
    }

    #[test]
    fn signaling_active_entry_admission_matches_the_spec_fixture_table() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Case {
            url: String,
            private: bool,
            plaintext_confirmed: bool,
            accepted: bool,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../tests/data/relay_url_cases.json")).unwrap();
        for case in cases {
            let relay = RelayEntry {
                url: case.url.clone(),
                read: true,
                write: true,
                private: case.private,
                plaintext_confirmed: case.plaintext_confirmed,
            };
            let result = normalize_relays(vec![relay.clone()], false);
            assert_eq!(result.is_ok(), case.accepted, "{}", case.url);
            match result {
                Ok(normalized) => {
                    assert_eq!(normalized.len(), 1);
                    assert_eq!(
                        normalized[0].url,
                        validate_relay_entry(&relay, false).unwrap()
                    );
                    assert_eq!(normalized[0].private, case.private);
                    assert_eq!(normalized[0].plaintext_confirmed, case.plaintext_confirmed);
                    assert!(normalized[0].read && normalized[0].write);
                }
                Err(error) => assert_eq!(error.code, ErrorCode::InvalidRelayUrl),
            }
        }
    }

    #[tokio::test]
    async fn fetch_and_publish_reconcile_pool_after_cancelled_temporary_operation() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let peer = Keys::generate().public_key();
        let service = offline_flow_service(&dir, &owner, peer).await;
        for publish in [false, true] {
            // Model cancellation after the pool was changed but before cleanup.
            // No connect() is called: the regression remains socket-free.
            assert!(
                tokio::time::timeout(Duration::from_millis(10), async {
                    let _scope = service.policy.scope();
                    service.policy.extend_allowed(["wss://temporary.example"]);
                    service
                        .client
                        .add_relay("wss://temporary.example")
                        .await
                        .unwrap();
                    std::future::pending::<()>().await;
                })
                .await
                .is_err()
            );
            assert_eq!(service.client.relays().all().await.len(), 1);
            let error = if publish {
                let now = unix_now();
                service
                    .send(
                        &peer,
                        SignalMessage::Presence {
                            v: 1,
                            id: super::super::new_id(),
                            sent_at: now,
                            expires_at: now + 600,
                            state: PresenceState::Online,
                            package_id: None,
                            package_title: None,
                        },
                    )
                    .await
                    .unwrap_err()
            } else {
                service.sync_inbox().await.unwrap_err()
            };
            assert_eq!(
                error.code,
                if publish {
                    ErrorCode::PublishFailed
                } else {
                    ErrorCode::RelayUnreachable
                }
            );
            assert!(service.client.relays().all().await.is_empty());
        }
        service.shutdown().await;
    }

    /// S8.1 follow-up, cancel safety. A relay switch whose future is dropped
    /// at an await (a cancelled command) must not leave the new settings under
    /// the old policy: after a switch to private-only, a public relay would
    /// stay allowed and answerable. The switch is polled once with only `left`
    /// units of tokio's cooperative budget, so the next tokio lock it awaits
    /// after those is pending, and it is dropped there. Loopback URLs only;
    /// nothing listens on them.
    #[tokio::test]
    async fn a_relay_switch_dropped_at_an_await_never_keeps_the_old_policy() {
        use tokio::task::coop::{consume_budget, has_budget_remaining};
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let service = offline_flow_service(&dir, &owner, Keys::generate().public_key()).await;
        let (public, private) = ("ws://127.0.0.1:9", "ws://127.0.0.1:10");
        let private_list = || {
            vec![RelayEntry {
                private: true,
                ..RelayEntry::public(private, true, true)
            }]
        };
        // The size of one poll's budget, measured, not assumed.
        tokio::task::yield_now().await;
        let mut budget = 0;
        while has_budget_remaining() {
            consume_budget().await;
            budget += 1;
            assert!(budget <= 4096, "this test needs tokio's cooperative budget");
        }
        assert!(budget > 8);
        let mut dropped_after_the_change = 0;
        for left in 0..=8 {
            service
                .set_relays_with_own(
                    vec![RelayEntry::public(public, true, true)],
                    vec![public.into()],
                )
                .await
                .unwrap();
            assert!(service.policy.is_allowed(public) && service.policy.is_answerable(public));
            // A new poll of this test has the whole budget again.
            tokio::task::yield_now().await;
            for _ in 0..budget - left {
                consume_budget().await;
            }
            let finished = {
                let mut switch =
                    std::pin::pin!(service.set_relays_with_own(private_list(), vec![]));
                poll_fn(|cx| std::task::Poll::Ready(switch.as_mut().poll(cx).is_ready())).await
                // The switch is dropped here, wherever it stopped.
            };
            if !private_only(&lock(&service.settings).relays) {
                assert!(!finished, "left {left}");
                continue;
            }
            assert!(!service.policy.is_allowed(public), "left {left}");
            assert!(!service.policy.is_answerable(public), "left {left}");
            assert!(service.policy.is_allowed(private), "left {left}");
            assert!(service.policy.is_answerable(private), "left {left}");
            dropped_after_the_change += usize::from(!finished);
        }
        assert!(
            dropped_after_the_change > 0,
            "no drop fell after the settings changed: the test proves nothing"
        );
        service.shutdown().await;
    }

    #[tokio::test]
    async fn removing_old_pool_entries_includes_plaintext_lan_urls_without_connecting() {
        let dir = FlowTemp::new();
        let owner = Keys::generate();
        let service = offline_flow_service(&dir, &owner, Keys::generate().public_key()).await;
        // Adding without connect is socket-free. The old URL-only cleanup
        // skipped this LAN URL, leaving it eligible for later pool connects.
        service
            .client
            .add_relay("ws://192.168.1.1:8080")
            .await
            .unwrap();
        service
            .client
            .add_relay("wss://discovery.example")
            .capabilities(nostr_sdk::relay::RelayCapabilities::GOSSIP)
            .await
            .unwrap();
        assert_eq!(service.client.relays().all().await.len(), 2);
        service.set_relays(vec![]).await.unwrap();
        assert!(service.client.relays().all().await.is_empty());
        service.shutdown().await;
    }

    #[test]
    fn inbox_url_selection_caps_valid_urls_and_ignores_write_only_tags() {
        let keys = Keys::generate();
        for kind in [Kind::InboxRelays, Kind::RelayList] {
            let tag_name = if kind == Kind::InboxRelays {
                "relay"
            } else {
                "r"
            };
            let mut tags = vec![Tag::parse([tag_name, "https://invalid.example"]).unwrap()];
            if kind == Kind::RelayList {
                for index in 0..17 {
                    tags.push(
                        Tag::parse([
                            "r".to_owned(),
                            format!("ws://127.0.0.1:{}", 12000 + index),
                            "write".to_owned(),
                        ])
                        .unwrap(),
                    );
                }
            }
            for index in 0..10 {
                tags.push(
                    Tag::parse([
                        tag_name.to_owned(),
                        format!("ws://127.0.0.1:{}", 13000 + index),
                    ])
                    .unwrap(),
                );
            }
            let event = EventBuilder::new(kind, "")
                .tags(tags)
                .finalize(&keys)
                .unwrap();
            let expected: BTreeSet<_> = (13000..13008)
                .map(|port| format!("ws://127.0.0.1:{port}"))
                .collect();
            assert_eq!(inbox_urls(&event, true), expected);
            assert!(inbox_urls(&event, false).is_empty());
        }
    }

    #[test]
    fn signaling_sdk_limits_match_s2_without_restricting_relay_list_tags() {
        let limits = signal_relay_limits();
        assert_eq!(limits.messages.max_size, Some(131_072));
        assert_eq!(limits.events.get_max_size(&Kind::GiftWrap), Some(100_000));
        assert_eq!(limits.events.get_max_num_tags(&Kind::GiftWrap), Some(16));
        assert_eq!(
            limits.events.get_max_size(&Kind::Custom(21059)),
            Some(100_000)
        );
        assert_eq!(
            limits.events.get_max_num_tags(&Kind::Custom(21059)),
            Some(16)
        );
        assert_eq!(limits.events.get_max_num_tags(&Kind::RelayList), Some(2000));
    }

    #[test]
    fn aggregate_budget_counts_overlap_and_stops_at_exact_event_and_byte_limits() {
        let mut events = FetchBudget::default();
        for _ in 0..1999 {
            assert!(events.record(400));
            assert!(events.stopped_by.is_none());
        }
        assert!(events.record(400));
        assert_eq!(events.stopped_by, Some(StopReason::EventCap));
        assert_eq!(events.events, 2000);

        let mut exact = FetchBudget::default();
        for _ in 0..167 {
            assert!(exact.record(100_000));
            assert!(exact.stopped_by.is_none());
        }
        assert!(exact.record(77_215));
        assert!(exact.stopped_by.is_none());
        assert!(exact.record(1));
        assert_eq!(exact.stopped_by, Some(StopReason::ByteBudget));

        let mut crossing = FetchBudget::default();
        for _ in 0..167 {
            assert!(crossing.record(100_000));
            assert!(crossing.stopped_by.is_none());
        }
        assert!(!crossing.record(100_000));
        assert_eq!(crossing.stopped_by, Some(StopReason::ByteBudget));
        assert_eq!(crossing.bytes, 16_800_000);
    }

    #[test]
    fn only_full_repeat_pages_stall() {
        for size in [1, 100, 500] {
            let mut page = Page {
                events: size,
                ..Page::default()
            };
            assert!(page.repeated());
            page.new_ids = 1;
            assert!(!page.repeated());
        }
        assert!(!Page::default().repeated());
        let repeat = |events| Page {
            events,
            ..Page::default()
        };
        // Filling the request, or a relay cap below it, may hide events.
        assert!(repeat(500).full_repeat(500, 500));
        assert!(repeat(127).full_repeat(127, 1));
        assert!(repeat(100).full_repeat(500, 100));
        assert!(repeat(2).full_repeat(500, 2));
        // Less than the relay has already returned is the whole timestamp.
        assert!(!repeat(1).full_repeat(500, 500));
        assert!(!repeat(99).full_repeat(500, 100));
        // One repeated event after a one-event page: a single stored message.
        assert!(!repeat(1).full_repeat(500, 1));
        // Ignored presence counts toward what the relay returned.
        let mixed = Page {
            events: 1,
            ignored: 99,
            ..Page::default()
        };
        assert!(mixed.full_repeat(500, 100));
    }

    #[test]
    fn relay_shares_split_what_is_left_and_bound_the_first_page_bytes() {
        let whole = FetchBudget::default();
        assert_eq!(whole.max_events, MAX_INBOX_EVENTS_PER_SYNC);
        assert_eq!(whole.max_bytes, MAX_INBOX_BYTES_PER_SYNC);
        assert_eq!(whole.page_limit(), INBOX_PAGE_SIZE);
        assert_eq!(whole.first_page_limit(), 127);
        let first = FetchBudget::share(0, 0, 2);
        assert_eq!(first.max_events, 1000);
        assert_eq!(first.max_bytes, 8 * 1024 * 1024);
        assert_eq!(first.first_page_limit(), 63);
        // A relay that used its full share leaves the next one the same.
        let second = FetchBudget::share(1000, 8 * 1024 * 1024, 1);
        assert_eq!(second.max_events, 1000);
        assert_eq!(second.max_bytes, 8 * 1024 * 1024);
        // Unused share passes on; 16 relays still get a page each.
        assert_eq!(FetchBudget::share(10, 1000, 1).max_events, 1990);
        let sixteen = FetchBudget::share(0, 0, 16);
        assert_eq!(sixteen.max_events, 125);
        assert_eq!(sixteen.page_limit(), 125);
        assert_eq!(sixteen.first_page_limit(), 7);
        // A maximum-size first page stays below the byte share.
        for budget in [whole, first, second, sixteen] {
            assert!(budget.first_page_limit() * MAX_RELAY_MESSAGE_BYTES < budget.max_bytes);
        }
        let mut share = FetchBudget::share(0, 0, 4);
        for _ in 0..499 {
            assert!(share.record(10));
        }
        assert!(share.stopped_by.is_none());
        assert!(share.record(10));
        assert_eq!(share.stopped_by, Some(StopReason::EventCap));
    }

    #[test]
    fn private_relays_are_scanned_first() {
        let urls: BTreeSet<String> = ["wss://a.example", "wss://b.example", "ws://192.168.1.2"]
            .map(String::from)
            .into();
        let private = BTreeSet::from(["wss://b.example".to_owned()]);
        assert_eq!(
            scan_order(urls.clone(), &private),
            ["wss://b.example", "ws://192.168.1.2", "wss://a.example"].map(String::from)
        );
        assert_eq!(
            scan_order(urls, &BTreeSet::new()),
            ["ws://192.168.1.2", "wss://a.example", "wss://b.example"].map(String::from)
        );
    }
}

/// S8.1 P3: presence replay state is per sender, so one followed contact
/// cannot fill shared replay capacity and block every other contact.
#[cfg(test)]
mod presence_replay_regressions {
    use super::*;
    use crate::signal::REPLAY_CAPACITY;

    fn presence(sent_at: u64, ttl: u64, id: u128, state: PresenceState) -> SignalMessage {
        SignalMessage::Presence {
            v: 1,
            id: format!("{id:032x}"),
            sent_at,
            expires_at: sent_at + ttl,
            state,
            package_id: None,
            package_title: None,
        }
    }

    #[test]
    fn offline_flood_from_one_followed_contact_does_not_block_other_presence() {
        let owner = Keys::generate();
        let flooder = Keys::generate();
        let friend = Keys::generate();
        let now = 200_000u64;
        let mut memory = PresenceMemory::new(
            owner.clone(),
            HashSet::from([flooder.public_key(), friend.public_key()]),
        );
        // 16 s at the full 64 wraps/s budget: enough offline wraps to fill
        // the shared replay set. Maximum future skew plus maximum TTL let
        // each one live about 15 minutes.
        for second in 0..16u64 {
            for i in 0..64u64 {
                let sent = now + second + MAX_FUTURE_SKEW_SECS;
                let wrap = seal(
                    &flooder,
                    &owner.public_key(),
                    &presence(
                        sent,
                        super::super::MAX_PRESENCE_TTL_SECS,
                        u128::from(second * 64 + i + 1),
                        PresenceState::Offline,
                    ),
                )
                .unwrap();
                memory.receive(&wrap, now + second);
            }
        }
        const { assert!(16 * 64 >= REPLAY_CAPACITY) };
        // One replay entry per sender, whatever the sender sends.
        assert_eq!(memory.floor.len(), 1);
        assert_eq!(memory.latest.len(), 1);
        assert_eq!(memory.inbox.replay_len(), 0);
        for (offset, id) in [(60u64, 9_001u128), (600, 9_002), (880, 9_003)] {
            let t = now + offset;
            let wrap = seal(
                &friend,
                &owner.public_key(),
                &presence(t, 300, id, PresenceState::Online),
            )
            .unwrap();
            assert!(memory.receive(&wrap, t), "friend refused at +{offset}s");
            let shown = memory
                .view(t)
                .into_iter()
                .find(|contact| contact.npub == npub(&friend.public_key()))
                .unwrap();
            assert_eq!(shown.state, ContactPresenceState::Online);
            // The flooder's floor is dropped once its message is too old.
            assert!(memory.floor.len() <= 2);
        }
    }

    #[test]
    fn replayed_and_older_presence_is_refused_per_sender() {
        let owner = Keys::generate();
        let peer = Keys::generate();
        let now = 200_000u64;
        let mut memory = PresenceMemory::new(owner.clone(), HashSet::from([peer.public_key()]));
        let current = presence(now, 600, 2, PresenceState::Playing);
        let wrap = seal(&peer, &owner.public_key(), &current).unwrap();
        assert!(memory.receive(&wrap, now));
        // The same message in a fresh wrap, and an older unseen message,
        // arrive after the sender interval and are still refused.
        let rewrapped = seal(&peer, &owner.public_key(), &current).unwrap();
        assert!(!memory.receive(&rewrapped, now + 20));
        let older = seal(
            &peer,
            &owner.public_key(),
            &presence(now - 1, 600, 9, PresenceState::Online),
        )
        .unwrap();
        assert!(!memory.receive(&older, now + 30));
        assert_eq!(
            memory.view(now + 30)[0].state,
            ContactPresenceState::Playing
        );
        // Unfollow and refollow does not reopen the replay window.
        memory.set_allowlist(HashSet::new());
        memory.set_allowlist(HashSet::from([peer.public_key()]));
        assert!(!memory.receive(&rewrapped, now + 40));
        assert!(memory.view(now + 40).is_empty());
    }
}
