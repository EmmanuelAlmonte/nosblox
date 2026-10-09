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
use nostr::filter::Filter;
use nostr::key::{Keys, PublicKey};
use nostr::message::{RelayMessage, SubscriptionId};
use nostr::types::Timestamp;
use nostr_sdk::client::Client;
use nostr_sdk::relay::{RelayNotification, RelayStatus};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tokio::task::JoinSet;

pub const MAX_INBOX_EVENTS_PER_SYNC: usize = 2000;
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
    pub truncated: bool,
}

struct Settings {
    relays: Vec<RelayEntry>,
    allowlist: HashSet<PublicKey>,
    /// Continue a truncated scan on the next sync. The timestamp plus event id
    /// handles ties without repeatedly fetching the same newest 2000 wraps.
    /// New arrivals are picked up when this bounded scan finishes; restart
    /// begins a fresh scan protected by the persisted replay history.
    before: Option<EventPosition>,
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
            settings: Mutex::new(Settings {
                relays,
                allowlist,
                before: None,
            }),
            operation: tokio::sync::Mutex::new(()),
            client: Client::default(),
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
            settings.before = None;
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
        let (allowlist, before) = {
            let settings = lock(&self.settings);
            (settings.allowlist.clone(), settings.before)
        };
        let mut filter = Filter::new()
            .kind(Kind::GiftWrap)
            .pubkey(self.identity.public_key())
            .since(Timestamp::from_secs(
                now.saturating_sub(WRAP_EXPIRATION_SECS),
            ));
        if let Some((Reverse(time), _)) = before {
            filter = filter.until(Timestamp::from_secs(time));
        }
        let fetched = self.fetch(self.owner_urls(true), filter, before).await;
        if fetched.answered.is_empty() {
            return Err(SocialError::new(
                ErrorCode::RelayUnreachable,
                "No inbox relay answered in time. Your saved messages have not changed.",
            ));
        }
        next.prune(now);
        let mut inbox = Inbox::with_replay_entries(keys.clone(), allowlist, next.replay_entries()?)
            .map_err(|_| {
                SocialError::new(
                    ErrorCode::SignalStateCorrupt,
                    "Saved inbox replay history is invalid.",
                )
            })?;
        let truncated = fetched.truncated || fetched.events.len() > MAX_INBOX_EVENTS_PER_SYNC;
        let mut report = InboxReport {
            accepted: 0,
            rejected: BTreeMap::new(),
            answered: fetched.answered,
            failed: fetched.failed,
            truncated,
        };
        let mut last = None;
        for (position, event) in fetched.events.into_iter().take(MAX_INBOX_EVENTS_PER_SYNC) {
            last = Some(position);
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
        lock(&self.settings).before = if truncated { last } else { None };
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
        before: Option<EventPosition>,
    ) -> Fetched {
        let mut tasks = JoinSet::new();
        let mut pending = HashMap::new();
        for url in urls {
            let client = self.client.clone();
            let filter = filter.clone();
            let timeout = self.config.timeout;
            let reported_url = url.clone();
            let handle = tasks.spawn(async move {
                let result = tokio::time::timeout(
                    timeout,
                    fetch_relay(client, &url, filter, timeout, before),
                )
                .await;
                (url, result)
            });
            pending.insert(handle.id(), reported_url);
        }
        let mut fetched = Fetched::default();
        while let Some(result) = tasks.join_next_with_id().await {
            match result {
                Ok((id, (url, result))) => {
                    pending.remove(&id);
                    match result {
                        Ok(Ok((events, truncated))) => {
                            fetched.answered.push(url);
                            fetched.truncated |= truncated;
                            for event in events.into_values() {
                                fetched.truncated |= keep_newest(&mut fetched.events, event, None);
                            }
                        }
                        _ => fetched.failed.push(failure(
                            url,
                            "The relay did not complete its answer in time.",
                        )),
                    }
                }
                Err(error) => {
                    if let Some(url) = pending.remove(&error.id()) {
                        fetched
                            .failed
                            .push(failure(url, "The relay request stopped unexpectedly."));
                    }
                }
            }
        }
        fetched.answered.sort();
        fetched.failed.sort_by(|a, b| a.url.cmp(&b.url));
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
    truncated: bool,
}

/// Keep only the newest bounded batch plus one lookahead to report truncation.
fn keep_newest(events: &mut EventBatch, event: Event, before: Option<EventPosition>) -> bool {
    let position = (Reverse(event.created_at.as_secs()), event.id);
    if before.is_some_and(|before| position <= before) {
        return false;
    }
    events.insert(position, event);
    if events.len() > MAX_INBOX_EVENTS_PER_SYNC + 1 {
        events.pop_last();
        return true;
    }
    false
}

async fn fetch_relay(
    client: Client,
    url: &str,
    filter: Filter,
    timeout: Duration,
    before: Option<EventPosition>,
) -> std::result::Result<(EventBatch, bool), ()> {
    let relay = client.relay(url).await.ok().flatten().ok_or(())?;
    relay.try_connect().timeout(timeout).await.map_err(|_| ())?;
    let id = SubscriptionId::generate();
    let mut notifications = relay.notifications();
    let mut stream = relay
        .stream_events(filter)
        .with_id(id.clone())
        .await
        .map_err(|_| ())?;
    let mut events = EventBatch::new();
    let mut truncated = false;
    let mut done = false;
    let mut eose = false;
    // Drain notifications alongside the event stream: waiting until after a
    // large stream finishes can overflow the SDK notification receiver.
    loop {
        if done && eose {
            return Ok((events, truncated));
        }
        tokio::select! {
            event = poll_fn(|cx| stream.as_mut().poll_next(cx)), if !done => {
                match event {
                    Some(Ok(event)) => truncated |= keep_newest(&mut events, event, before),
                    Some(Err(_)) => return Err(()),
                    None => done = true,
                }
            }
            notification = poll_fn(|cx| notifications.as_mut().poll_next(cx)), if !eose => {
                match notification {
                    Some(RelayNotification::Message { message }) => match message.as_ref() {
                        RelayMessage::EndOfStoredEvents(subscription_id) if subscription_id.as_ref() == &id => eose = true,
                        RelayMessage::Closed { subscription_id, .. } if subscription_id.as_ref() == &id && !eose => return Err(()),
                        _ => {},
                    },
                    Some(RelayNotification::RelayStatus { status: RelayStatus::Disconnected | RelayStatus::Terminated | RelayStatus::Banned | RelayStatus::Sleeping | RelayStatus::Shutdown }) | None => return Err(()),
                    _ => {},
                }
            }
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
    fn transport_buffer_keeps_newest_events_and_one_lookahead() {
        let keys = Keys::generate();
        let mut events = EventBatch::new();
        let mut truncated = false;
        for created_at in 0..2002 {
            let event = EventBuilder::new(Kind::GiftWrap, "synthetic ciphertext")
                .custom_created_at(Timestamp::from_secs(created_at))
                .finalize(&keys)
                .unwrap();
            truncated |= keep_newest(&mut events, event, None);
        }
        assert!(truncated);
        assert_eq!(events.len(), 2001);
        assert_eq!(
            events.first_key_value().unwrap().1.created_at.as_secs(),
            2001
        );
        assert_eq!(events.last_key_value().unwrap().1.created_at.as_secs(), 1);
        let before = *events.first_key_value().unwrap().0;
        let event = events.first_key_value().unwrap().1.clone();
        let mut next = EventBatch::new();
        keep_newest(&mut next, event, Some(before));
        assert!(next.is_empty());
    }
}
