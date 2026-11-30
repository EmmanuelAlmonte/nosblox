//! The live inbox (relay budget, 2026-11-30).
//!
//! Netstr counts REQs per client IP: three apps behind one router, each
//! rescanning the inbox every 5 to 15 s, went over its 60 a minute and saw
//! random "Couldn't reach any relay." Background checks now keep one
//! long-lived gift-wrap subscription per read relay. It only wakes the inbox
//! scan: it never accepts a message itself, so the scan keeps its rules (no
//! stored cursor, the whole window each time; R2). A check scans when the
//! subscription saw a new wrap, when a relay's subscription is not live (at
//! most every [`UNLIVE_SCAN`]), and as a safety net every [`SAFETY_SCAN`].

use crate::auth::needs_sign_in;
use crate::busy::{self, jitter};
use crate::diag;
use futures::StreamExt;
use nosblox_diag::Level;
use nostr::event::EventId;
use nostr::filter::{Filter, MatchEventOptions};
use nostr::message::{RelayMessage, SubscriptionId};
use nostr::types::RelayUrl;
use nostr_sdk::relay::{Relay, RelayNotification, RelayStatus};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// A full rescan this often even while every subscription is live.
pub(super) const SAFETY_SCAN: Duration = Duration::from_secs(5 * 60);
/// At most one background scan this often while a read relay has no live
/// subscription (and no wrap woke the inbox).
pub(super) const UNLIVE_SCAN: Duration = Duration::from_secs(30);
/// A rate-limited background check stays quiet (no error) this long after the
/// last successful scan, or for as long as every subscription is live.
pub(super) const QUIET_FOR: Duration = Duration::from_secs(3 * 60);
/// Scans a wake may start per minute. Anyone can send wraps to a public key,
/// so a flood of them cannot turn into a flood of REQs.
pub(super) const WAKE_SCANS_PER_MINUTE: usize = 4;
/// The subscription asks for wraps from this long before it starts. A wrap's
/// relay-visible time is tweaked up to two days into the past (NIP-59), so a
/// shorter `since` would never match a new wrap; and a wrap stored between the
/// last scan and the subscription still wakes the inbox. Replays of wraps a
/// scan already saw do not wake it.
pub(super) const LIVE_LOOKBACK_SECS: u64 =
    super::WRAP_TIMESTAMP_TWEAK_SECS + super::MAX_FUTURE_SKEW_SECS + 60;
/// Stored wraps a (re)subscription replays at most.
pub(super) const LIVE_REPLAY_LIMIT: usize = 200;
/// Known wrap ids kept to tell new wraps from replays.
const MAX_KNOWN: usize = 4096;
const LIVE_RETRY: Duration = Duration::from_secs(30);
const LIVE_RETRY_MAX: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct LiveInbox {
    pub(super) id: Option<SubscriptionId>,
    pub(super) filter: Option<Filter>,
    /// The read relays the listener follows.
    pub(super) urls: BTreeSet<String>,
    pub(super) task: Option<JoinHandle<()>>,
    pub(super) state: Arc<Mutex<LiveState>>,
}

impl LiveInbox {
    pub(super) fn running(&self) -> bool {
        self.id.is_some() && self.task.as_ref().is_some_and(|task| !task.is_finished())
    }
}

#[derive(Default)]
pub(super) struct LiveState {
    /// Relays whose subscription answered EOSE and has not closed or dropped.
    pub(super) active: BTreeSet<RelayUrl>,
    /// REQ sent, no EOSE yet.
    pending: BTreeMap<RelayUrl, Instant>,
    retry_at: BTreeMap<RelayUrl, Instant>,
    failures: BTreeMap<RelayUrl, u32>,
    /// Relays that asked for sign-in: the next scan signs in on that
    /// connection, then the subscription is tried again.
    after_scan: BTreeSet<RelayUrl>,
    /// Wrap ids the scans saw.
    known: HashSet<EventId>,
    /// A new wrap arrived, or a live relay dropped, since the last scan began.
    pub(super) wake: bool,
}

impl LiveState {
    pub(super) fn covers(&self, urls: &BTreeSet<String>) -> bool {
        !urls.is_empty()
            && urls
                .iter()
                .all(|url| RelayUrl::parse(url).is_ok_and(|url| self.active.contains(&url)))
    }

    pub(super) fn reset_connections(&mut self) {
        self.active.clear();
        self.pending.clear();
    }

    /// After a successful scan: its wraps are known, and relays that wanted a
    /// sign-in were signed in to by that scan if they answered.
    pub(super) fn scanned(&mut self, ids: impl IntoIterator<Item = EventId>, answered: &[String]) {
        let ids: HashSet<EventId> = ids.into_iter().collect();
        if self.known.len() + ids.len() > MAX_KNOWN {
            self.known = ids;
        } else {
            self.known.extend(ids);
        }
        for url in answered {
            if let Ok(url) = RelayUrl::parse(url) {
                self.after_scan.remove(&url);
            }
        }
    }

    /// A REQ without EOSE within the timeout counts as a failed attempt.
    pub(super) fn expire_pending(&mut self, url: &RelayUrl, now: Instant, timeout: Duration) {
        if self
            .pending
            .get(url)
            .is_some_and(|sent| now.duration_since(*sent) > timeout)
        {
            self.pending.remove(url);
            self.fail(url, now);
        }
    }

    /// Whether this relay may be asked for the subscription now.
    pub(super) fn due(&self, url: &RelayUrl, now: Instant) -> bool {
        !self.active.contains(url)
            && !self.pending.contains_key(url)
            && !self.after_scan.contains(url)
            && self.retry_at.get(url).is_none_or(|at| now >= *at)
            && busy::busy_for(url.as_str()).is_none()
    }

    pub(super) fn sent(&mut self, url: &RelayUrl, now: Instant) {
        self.pending.insert(url.clone(), now);
    }

    pub(super) fn not_sent(&mut self, url: &RelayUrl, now: Instant) {
        self.pending.remove(url);
        self.fail(url, now);
    }

    fn fail(&mut self, url: &RelayUrl, now: Instant) {
        let failures = self.failures.entry(url.clone()).or_default();
        *failures = failures.saturating_add(1);
        let wait = LIVE_RETRY
            .saturating_mul(1 << failures.saturating_sub(1).min(6))
            .min(LIVE_RETRY_MAX);
        self.retry_at.insert(url.clone(), now + jitter(wait, 20));
    }

    fn observe(
        &mut self,
        url: &RelayUrl,
        id: &SubscriptionId,
        filter: &Filter,
        notification: Option<&RelayNotification>,
    ) {
        match notification {
            Some(RelayNotification::Message { message }) => match message.as_ref() {
                RelayMessage::Event {
                    subscription_id,
                    event,
                } if subscription_id.as_ref() == id => {
                    if filter.match_event(event, MatchEventOptions::new())
                        && !self.known.contains(&event.id)
                    {
                        self.wake = true;
                        live_record(
                            Level::Debug,
                            "wake",
                            url,
                            id,
                            json!({"wrap": diag::short(&event.id.to_hex())}),
                        );
                    }
                }
                RelayMessage::EndOfStoredEvents(subscription_id)
                    if subscription_id.as_ref() == id =>
                {
                    self.pending.remove(url);
                    self.failures.remove(url);
                    self.retry_at.remove(url);
                    if self.active.insert(url.clone()) {
                        live_record(Level::Info, "open", url, id, Value::Null);
                    }
                    busy::note_answered(url.as_str());
                }
                RelayMessage::Closed {
                    subscription_id,
                    message,
                } if subscription_id.as_ref() == id => {
                    self.pending.remove(url);
                    if self.active.remove(url) {
                        self.wake = true;
                    }
                    live_record(
                        Level::Info,
                        "closed",
                        url,
                        id,
                        json!({"reason": nosblox_diag::text(message)}),
                    );
                    if busy::is_rate_limited(message) {
                        busy::note_rate_limited(url.as_str());
                    } else if needs_sign_in(message) {
                        self.after_scan.insert(url.clone());
                    } else {
                        self.fail(url, Instant::now());
                    }
                }
                _ => {}
            },
            Some(RelayNotification::RelayStatus {
                status:
                    RelayStatus::Disconnected
                    | RelayStatus::Terminated
                    | RelayStatus::Banned
                    | RelayStatus::Sleeping
                    | RelayStatus::Shutdown,
            })
            | None => {
                self.pending.remove(url);
                if self.active.remove(url) {
                    self.wake = true;
                    live_record(
                        Level::Info,
                        "closed",
                        url,
                        id,
                        json!({"reason": if notification.is_some() { "disconnected" } else { "listener ended" }}),
                    );
                }
            }
            _ => {}
        }
    }
}

/// Follows each relay's notifications for this subscription until aborted.
pub(super) fn spawn_listener(
    relays: Vec<(RelayUrl, Relay)>,
    id: SubscriptionId,
    filter: Filter,
    state: Arc<Mutex<LiveState>>,
) -> JoinHandle<()> {
    let streams = relays.into_iter().map(|(url, relay)| {
        relay
            .notifications()
            .map(Some)
            .chain(futures::stream::once(async { None }))
            .map(move |notification| (url.clone(), notification))
            .boxed()
    });
    let mut notifications = futures::stream::select_all(streams);
    tokio::spawn(async move {
        while let Some((url, notification)) = notifications.next().await {
            lock(&state).observe(&url, &id, &filter, notification.as_ref());
        }
        lock(&state).active.clear();
    })
}

/// When background checks scan (see the module text).
pub(super) struct InboxSchedule {
    safety: Duration,
    unlive: Duration,
    quiet: Duration,
    /// When background checks began (service start or a relay switch): a
    /// relay that is busy from the start is quiet for [`QUIET_FOR`] too.
    since: Instant,
    last_scan: Option<Instant>,
    last_ok: Option<Instant>,
    next_safety: Option<Instant>,
    wake_scans: VecDeque<Instant>,
}

impl Default for InboxSchedule {
    fn default() -> Self {
        Self {
            safety: SAFETY_SCAN,
            unlive: UNLIVE_SCAN,
            quiet: QUIET_FOR,
            since: Instant::now(),
            last_scan: None,
            last_ok: None,
            next_safety: None,
            wake_scans: VecDeque::new(),
        }
    }
}

impl InboxSchedule {
    /// Whether a background check scans now. A wake-started scan is counted.
    pub(super) fn due(&mut self, now: Instant, live: bool, wake: bool) -> bool {
        let Some(last) = self.last_scan else {
            return true;
        };
        if wake {
            while self
                .wake_scans
                .front()
                .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
            {
                self.wake_scans.pop_front();
            }
            if self.wake_scans.len() < WAKE_SCANS_PER_MINUTE {
                self.wake_scans.push_back(now);
                return true;
            }
        }
        if now.duration_since(last) < self.unlive {
            return false;
        }
        !live || self.next_safety.is_none_or(|at| now >= at)
    }

    /// Tests: new periods; a safety scan already planned comes no later than
    /// the new period from now.
    pub(super) fn set(&mut self, safety: Duration, unlive: Duration, quiet: Duration) {
        self.safety = safety;
        self.unlive = unlive;
        self.quiet = quiet;
        let latest = Instant::now() + safety;
        self.next_safety = Some(self.next_safety.map_or(latest, |at| at.min(latest)));
    }

    pub(super) fn scanned(&mut self, now: Instant, ok: bool) {
        self.last_scan = Some(now);
        if ok {
            self.last_ok = Some(now);
            self.next_safety = Some(now + jitter(self.safety, 20));
        }
    }

    /// Whether a rate-limited background check stays quiet: a scan succeeded
    /// (or background checks began) less than [`QUIET_FOR`] ago.
    pub(super) fn quiet(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_ok.unwrap_or(self.since)) < self.quiet
    }

    /// The read relays changed: the next check scans them at once.
    pub(super) fn restart(&mut self) {
        *self = Self {
            safety: self.safety,
            unlive: self.unlive,
            quiet: self.quiet,
            ..Self::default()
        };
    }
}

/// `signal.live`: the live gift-wrap subscription on one relay.
fn live_record(level: Level, step: &str, url: &RelayUrl, id: &SubscriptionId, extra: Value) {
    let mut fields = json!({"step": step, "url": diag::url(url.as_str()), "sub": id.to_string()});
    if let (Value::Object(fields), Value::Object(extra)) = (&mut fields, extra) {
        fields.extend(extra);
    }
    diag::rec(level, "signal.live", None, fields);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_scans_first_then_on_wake_safety_or_unlive_only() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        assert!(schedule.due(start, false, false));
        schedule.scanned(start, true);
        // Live and quiet: nothing until the safety scan.
        assert!(!schedule.due(start + Duration::from_secs(5), true, false));
        assert!(!schedule.due(start + Duration::from_secs(200), true, false));
        assert!(schedule.due(start + SAFETY_SCAN * 2, true, false));
        // Not live: at most every UNLIVE_SCAN.
        assert!(!schedule.due(start + Duration::from_secs(10), false, false));
        assert!(schedule.due(start + UNLIVE_SCAN, false, false));
    }

    #[test]
    fn wakes_start_at_most_four_scans_a_minute() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        schedule.scanned(start, true);
        let scans = (0..20)
            .filter(|second| schedule.due(start + Duration::from_secs(*second), true, true))
            .count();
        assert_eq!(scans, WAKE_SCANS_PER_MINUTE);
        assert!(schedule.due(start + Duration::from_secs(61), true, true));
    }

    #[test]
    fn a_failed_scan_waits_the_unlive_gap_and_stays_quiet_only_for_a_while() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        schedule.scanned(start, true);
        assert!(schedule.quiet(start + Duration::from_secs(60)));
        assert!(!schedule.quiet(start + QUIET_FOR));
        let later = start + SAFETY_SCAN * 2;
        schedule.scanned(later, false);
        assert!(!schedule.due(later + Duration::from_secs(1), true, false));
        assert!(schedule.due(later + UNLIVE_SCAN, true, false));
    }
}
