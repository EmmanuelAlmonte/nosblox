//! Typed signaling transport, using its own unsigned SDK client and state file.

use super::store::{SignalStore, StoredSignal};
use super::{Inbox, SentRecord, SignalMessage, StoredMessage, WRAP_EXPIRATION_SECS, seal};
use crate::relays::validate_relay_url;
use crate::util::unix_now;
use crate::{
    ErrorCode, LoadedIdentity, MAX_RELAY_LIST_EVENT_BYTES, MAX_RELAYS, RelayEntry, RelayFailure,
    Result, SocialError, npub,
};
use nostr::event::{Event, EventId, Kind};
use nostr::filter::{Filter, MatchEventOptions};
use nostr::key::{Keys, PublicKey};
use nostr::message::{RelayMessage, SubscriptionId};
use nostr::types::Timestamp;
use nostr_sdk::client::Client;
use nostr_sdk::relay::{RelayLimits, RelayMessageLimits, RelayNotification, RelayStatus};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tokio::task::JoinSet;

pub const MAX_INBOX_EVENTS_PER_SYNC: usize = 2000;
pub const MAX_INBOX_BYTES_PER_SYNC: usize = 16 * 1024 * 1024;
const INBOX_PAGE_SIZE: usize = 500;
const MAX_INBOX_RELAYS: usize = 8;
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxReport {
    pub accepted: usize,
    pub rejected: BTreeMap<String, usize>,
    pub answered: Vec<String>,
    pub failed: Vec<RelayFailure>,
    pub relays: Vec<RelayScan>,
    /// At least one relay scan stopped for a reported reason.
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
    pub eose: bool,
    /// Requests started, including a final partial request.
    pub pages: usize,
    pub stopped_by: Option<StopReason>,
    /// Events delivered by the SDK, including page overlap and relay duplicates.
    pub events: usize,
    /// Normalized event JSON bytes delivered by the SDK, before deduplication.
    pub bytes: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    ByteBudget,
    EventCap,
    StalledPage,
    WindowBoundary,
}

struct Settings {
    relays: Vec<RelayEntry>,
    allowlist: HashSet<PublicKey>,
}

pub struct SignalService {
    config: SignalConfig,
    identity: LoadedIdentity,
    store: SignalStore,
    state: Mutex<StoredSignal>,
    settings: Mutex<Settings>,
    /// Serialize settings changes and every fetch/publish/commit transaction.
    operation: tokio::sync::Mutex<()>,
    client: Client,
}

impl SignalService {
    pub async fn start(
        mut config: SignalConfig,
        identity: LoadedIdentity,
        relays: Vec<RelayEntry>,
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
        let service = Self {
            config,
            identity,
            store,
            state: Mutex::new(state),
            settings: Mutex::new(Settings { relays, allowlist }),
            operation: tokio::sync::Mutex::new(()),
            // ClientBuilder applies these limits to every relay before it can
            // forward events into SDK notification and subscription buffers.
            client: Client::builder()
                .relay_limits(signal_relay_limits())
                .build(),
        };
        service.add_urls(&service.base_urls()).await?;
        if needs_save {
            service.store.save(&lock(&service.state))?;
        }
        Ok(service)
    }

    pub async fn set_allowlist(&self, allowlist: HashSet<PublicKey>) {
        let _operation = self.operation.lock().await;
        lock(&self.settings).allowlist = allowlist;
    }

    /// Updates only this service's local relay choices; publishes no social event.
    pub async fn set_relays(&self, relays: Vec<RelayEntry>) -> Result<()> {
        let relays = normalize_relays(relays, self.config.allow_loopback_ws)?;
        let _operation = self.operation.lock().await;
        let urls = relays
            .iter()
            .map(|r| r.url.clone())
            .chain(self.config.discovery_relays.iter().cloned())
            .collect();
        self.add_urls(&urls).await?;
        {
            let mut settings = lock(&self.settings);
            settings.relays = relays;
        }
        self.remove_temporary_relays().await;
        Ok(())
    }

    pub async fn send(&self, to: &PublicKey, message: SignalMessage) -> Result<SendReport> {
        let keys = self.signing_keys()?;
        let _operation = self.operation.lock().await;
        if !lock(&self.settings).allowlist.contains(to) {
            return Err(SocialError::new(
                ErrorCode::SignalNotContact,
                "The recipient is not on your current follow list.",
            ));
        }
        // Validation and encryption must finish before discovery or publication.
        let wrap = seal(keys, to, &message)?;
        let (urls, source) = self.inbox_relays(to).await;
        self.add_urls(&urls).await?;
        let published = self.publish(&wrap, urls).await;
        self.remove_temporary_relays().await;
        let (accepted_by, rejected_by) = published?;
        let report = SendReport {
            message_id: message.id().to_owned(),
            recipient_npub: npub(to),
            accepted_by,
            rejected_by,
            inbox_source: source.into(),
        };
        let mut next = lock(&self.state).clone();
        next.sent.push(SentRecord {
            message,
            report: report.clone(),
        });
        next.prune(unix_now());
        self.commit(next)?;
        Ok(report)
    }

    pub async fn sync_inbox(&self) -> Result<InboxReport> {
        self.sync_inbox_at(unix_now()).await
    }

    /// Clock injection for deterministic policy tests. Production uses sync_inbox.
    #[doc(hidden)]
    pub async fn sync_inbox_at(&self, now: u64) -> Result<InboxReport> {
        let keys = self.signing_keys()?;
        let _operation = self.operation.lock().await;
        let mut next = lock(&self.state).clone();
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
        let fetched = self
            .fetch(self.owner_urls(true), filter, Some(window_start))
            .await;
        if fetched.answered.is_empty() {
            return Err(SocialError::new(
                ErrorCode::RelayUnreachable,
                "No inbox relay answered in time. Your saved messages have not changed.",
            ));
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
            answered: fetched.answered,
            failed: fetched.failed,
            relays: fetched.relays,
            truncated: fetched.truncated,
        };
        for event in fetched.events.into_values() {
            match inbox.accept(&event, now) {
                Ok(accepted) => {
                    report.accepted += 1;
                    next.received.push(StoredMessage {
                        sender: accepted.sender.to_hex(),
                        wrap_id: event.id.to_hex(),
                        message: accepted.message,
                    });
                }
                Err(rejection) => {
                    // S1's stable Display prefix is the typed rejection code.
                    let text = rejection.to_string();
                    let code = text.split_once(':').map_or(text.as_str(), |(code, _)| code);
                    *report.rejected.entry(code.to_owned()).or_default() += 1;
                }
            }
        }
        next.set_replay(inbox.replay_entries());
        next.prune(now);
        self.commit(next)?;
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
        let _operation = self.operation.lock().await;
        self.client.shutdown().await;
    }

    fn signing_keys(&self) -> Result<&Keys> {
        self.identity.keys().ok_or_else(|| {
            SocialError::new(
                ErrorCode::IdentityReadOnly,
                "This identity has no secret key. Import it to send or decrypt signaling messages.",
            )
        })
    }

    fn commit(&self, next: StoredSignal) -> Result<()> {
        self.store.save(&next)?;
        *lock(&self.state) = next;
        Ok(())
    }

    fn owner_urls(&self, read: bool) -> BTreeSet<String> {
        lock(&self.settings)
            .relays
            .iter()
            .filter(|r| if read { r.read } else { r.write })
            .map(|r| r.url.clone())
            .collect()
    }

    fn base_urls(&self) -> BTreeSet<String> {
        lock(&self.settings)
            .relays
            .iter()
            .map(|r| r.url.clone())
            .chain(self.config.discovery_relays.iter().cloned())
            .collect()
    }

    async fn add_urls(&self, urls: &BTreeSet<String>) -> Result<()> {
        for url in urls {
            self.client
                .add_relay(url.as_str())
                .connect_timeout(self.config.timeout)
                .await
                .map_err(|_| internal())?;
        }
        self.client.connect().await;
        Ok(())
    }

    async fn remove_temporary_relays(&self) {
        let keep = self.base_urls();
        for url in self.client.relays().await.keys() {
            if validate_relay_url(url.as_str(), self.config.allow_loopback_ws)
                .is_ok_and(|url| !keep.contains(&url))
            {
                let _ = self.client.remove_relay(url).await;
            }
        }
    }

    async fn inbox_relays(&self, recipient: &PublicKey) -> (BTreeSet<String>, &'static str) {
        let mut urls = self.owner_urls(true);
        urls.extend(self.config.discovery_relays.iter().cloned());
        let fetched = self
            .fetch(
                urls,
                Filter::new()
                    .author(*recipient)
                    .kinds([Kind::InboxRelays, Kind::RelayList]),
                None,
            )
            .await;
        let newest = |kind| {
            fetched
                .events
                .values()
                .filter(|event| event.kind == kind && event.pubkey == *recipient)
                .filter(|event| {
                    serde_json::to_vec(event)
                        .is_ok_and(|bytes| bytes.len() <= MAX_RELAY_LIST_EVENT_BYTES)
                        && event.verify().is_ok()
                })
                .max_by(|a, b| {
                    a.created_at
                        .cmp(&b.created_at)
                        .then_with(|| b.id.cmp(&a.id))
                })
        };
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
    ) -> Fetched {
        let mut fetched = Fetched::default();
        let mut budget = FetchBudget::default();
        // Scan one relay at a time so the shared budget stops every fetch at
        // once, without other relays retaining independent multi-megabyte batches.
        for url in urls {
            let mut scan = RelayScan {
                url: url.clone(),
                answered: false,
                eose: false,
                pages: 0,
                stopped_by: None,
                events: 0,
                bytes: 0,
                error: None,
            };
            let mut events = EventBatch::new();
            if let Some(reason) = budget.stopped_by {
                scan.stopped_by = Some(reason);
                scan.error = Some("The shared inbox fetch budget was exhausted.".into());
            } else {
                match tokio::time::timeout(
                    self.config.timeout,
                    fetch_relay(
                        &self.client,
                        filter.clone(),
                        window_start,
                        &mut scan,
                        &mut events,
                        &mut budget,
                    ),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => scan.error = Some(error.into()),
                    Err(_) => scan.error = Some("The relay request timed out.".into()),
                }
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
        fetched
    }

    async fn publish(
        &self,
        event: &Event,
        urls: BTreeSet<String>,
    ) -> Result<(Vec<String>, Vec<RelayFailure>)> {
        let mut tasks = JoinSet::new();
        let mut pending = HashMap::new();
        for url in urls {
            let client = self.client.clone();
            let event = event.clone();
            let timeout = self.config.timeout;
            let reported_url = url.clone();
            let handle = tasks.spawn(async move {
                let result = tokio::time::timeout(timeout, async {
                    let relay = client.relay(url.as_str()).await.ok().flatten().ok_or(())?;
                    relay.try_connect().timeout(timeout).await.map_err(|_| ())?;
                    let output = client
                        .send_event(&event)
                        .to([url.as_str()])
                        .ok_timeout(timeout)
                        .authentication_timeout(timeout)
                        .await
                        .map_err(|_| ())?;
                    if output.success.is_empty() {
                        Err(())
                    } else {
                        Ok(())
                    }
                })
                .await;
                (url, result)
            });
            pending.insert(handle.id(), reported_url);
        }
        let mut accepted = vec![];
        let mut rejected = vec![];
        while let Some(result) = tasks.join_next_with_id().await {
            match result {
                Ok((id, (url, result))) => {
                    pending.remove(&id);
                    if matches!(result, Ok(Ok(()))) {
                        accepted.push(url);
                    } else {
                        rejected.push(failure(
                            url,
                            "The relay did not accept the signaling message.",
                        ));
                    }
                }
                Err(error) => {
                    if let Some(url) = pending.remove(&error.id()) {
                        rejected.push(failure(url, "The relay request stopped unexpectedly."));
                    }
                }
            }
        }
        if accepted.is_empty() {
            return Err(SocialError::new(
                ErrorCode::PublishFailed,
                "No relay accepted the signaling message. Your saved messages have not changed.",
            ));
        }
        accepted.sort();
        rejected.sort_by(|a, b| a.url.cmp(&b.url));
        Ok((accepted, rejected))
    }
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
            .set_max_num_tags_per_kind(Kind::GiftWrap, Some(16)),
    }
}

#[derive(Default)]
struct FetchBudget {
    events: usize,
    bytes: usize,
    stopped_by: Option<StopReason>,
}

impl FetchBudget {
    /// Count every delivery, including duplicate ids across pages and relays.
    /// The crossing event is counted as received, but not retained if its JSON
    /// would exceed the byte budget. Thus retained JSON stays within 16 MiB;
    /// received bytes may exceed that by at most one SDK-limited event.
    fn record(&mut self, bytes: usize) -> bool {
        self.events = self.events.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
        self.stopped_by = if self.bytes >= MAX_INBOX_BYTES_PER_SYNC {
            Some(StopReason::ByteBudget)
        } else if self.events >= MAX_INBOX_EVENTS_PER_SYNC {
            Some(StopReason::EventCap)
        } else {
            None
        };
        self.bytes <= MAX_INBOX_BYTES_PER_SYNC && self.events <= MAX_INBOX_EVENTS_PER_SYNC
    }
}

#[derive(Default)]
struct Page {
    events: usize,
    observed_events: usize,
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

    fn stalled(&self) -> bool {
        // An inclusive boundary can repeat a page of any size. A relay's own
        // result cap may be smaller than our requested page size.
        self.events > 0 && self.new_ids == 0
    }
}

async fn fetch_relay(
    client: &Client,
    mut filter: Filter,
    window_start: Option<u64>,
    scan: &mut RelayScan,
    events: &mut EventBatch,
    budget: &mut FetchBudget,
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
    filter = filter.limit(INBOX_PAGE_SIZE);
    loop {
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
                            let bytes = event.as_json().len();
                            scan.events = scan.events.saturating_add(1);
                            scan.bytes = scan.bytes.saturating_add(bytes);
                            let retain = budget.record(bytes);
                            if !filter.match_event(&event, MatchEventOptions::new()) {
                                return Err("The relay returned an event outside the requested page.");
                            }
                            let position = (Reverse(event.created_at.as_secs()), event.id);
                            page.record(&event, !events.contains_key(&position));
                            if retain {
                                events.entry(position).or_insert(event);
                            }
                            if let Some(reason) = budget.stopped_by {
                                scan.stopped_by = Some(reason);
                                return Err("The shared inbox event or byte budget was exhausted.");
                            }
                        },
                        Some(Err(_)) => return Err("The relay event stream failed."),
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
                            RelayMessage::Closed { subscription_id, .. } if subscription_id.as_ref() == &id => return Err("The relay closed the inbox request."),
                            _ => {},
                        },
                        Some(RelayNotification::RelayStatus { status: RelayStatus::Disconnected | RelayStatus::Terminated | RelayStatus::Banned | RelayStatus::Sleeping | RelayStatus::Shutdown }) | None => return Err("The relay disconnected during the inbox request."),
                        _ => {},
                    }
                }
            }
        }
        if page.events != page.observed_events {
            return Err(
                "The SDK event and notification streams disagreed; events may have been lost.",
            );
        }
        if page.stalled() {
            scan.stopped_by = Some(StopReason::StalledPage);
            return Err("The relay page brought no new event ids.");
        }
        if window_start.is_none()
            || page
                .oldest
                .is_none_or(|oldest| oldest <= window_start.unwrap_or(0))
        {
            // Record a full page at the inclusive boundary without making any
            // claim about omitted events in that timestamp bucket.
            if window_start.is_some() && page.events >= INBOX_PAGE_SIZE {
                scan.stopped_by = Some(StopReason::WindowBoundary);
            }
            return Ok(());
        }
        if let Some(oldest) = page.oldest {
            filter = filter.until(Timestamp::from_secs(oldest));
        }
    }
}

fn normalize_relays(relays: Vec<RelayEntry>, allow_loopback: bool) -> Result<Vec<RelayEntry>> {
    let mut result: Vec<RelayEntry> = vec![];
    for relay in relays {
        let url = validate_relay_url(&relay.url, allow_loopback)?;
        if !relay.read && !relay.write {
            continue;
        }
        if let Some(existing) = result.iter_mut().find(|r| r.url == url) {
            existing.read |= relay.read;
            existing.write |= relay.write;
        } else {
            result.push(RelayEntry { url, ..relay });
        }
    }
    if result.len() > MAX_RELAYS {
        return Err(relay_list_error());
    }
    Ok(result)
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};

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
    fn nonempty_pages_without_new_ids_stall_at_any_size() {
        for size in [1, 100, 500] {
            let mut page = Page {
                events: size,
                ..Page::default()
            };
            assert!(page.stalled());
            page.new_ids = 1;
            assert!(!page.stalled());
        }
        assert!(!Page::default().stalled());
    }
}
