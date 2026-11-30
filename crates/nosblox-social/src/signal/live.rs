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
//!
//! LX9 (2026-11-30): a wake no longer waits for the next poll. The listener
//! tells waiters ([`LiveInbox::notify`], `SignalService::wait_inbox_wake`) at
//! once; a relay that comes back after a drop wakes the inbox too, and a
//! subscription refused with `auth-required:` signs in and is sent again
//! (`reopen`) instead of waiting for the next scan. While no read relay is
//! connected a check does not scan: the wake stays pending for the reconnect.

use crate::auth::{RelayAuth, needs_sign_in};
use crate::busy::{self, jitter};
use crate::diag;
use futures::StreamExt;
use futures::stream::FuturesUnordered;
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
use tokio::sync::Notify;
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
    /// Told whenever the listener sets [`LiveState::wake`] (LX9).
    pub(super) notify: Arc<Notify>,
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
    /// Relays whose connection dropped: their reconnect wakes the inbox.
    lost: BTreeSet<RelayUrl>,
    /// The connection each relay's subscription was last re-sent on after a
    /// sign-in: at most once per connection, so a relay that keeps refusing
    /// cannot start a loop.
    reopened: BTreeMap<RelayUrl, u64>,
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

    /// Applies one notification; says whether it woke the inbox and whether
    /// the subscription should sign in and be sent again.
    fn observe(
        &mut self,
        url: &RelayUrl,
        id: &SubscriptionId,
        filter: &Filter,
        notification: Option<&RelayNotification>,
    ) -> Seen {
        let mut seen = Seen::default();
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
                        seen.woke = true;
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
                        seen.woke = true;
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
                        seen.reopen = true;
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
                if notification.is_some() {
                    self.lost.insert(url.clone());
                }
                if self.active.remove(url) {
                    self.wake = true;
                    seen.woke = true;
                    live_record(
                        Level::Info,
                        "closed",
                        url,
                        id,
                        json!({"reason": if notification.is_some() { "disconnected" } else { "listener ended" }}),
                    );
                }
            }
            // LX9: back after a drop. Whatever was sent meanwhile waits on the
            // relay, so the inbox is scanned at once.
            Some(RelayNotification::RelayStatus {
                status: RelayStatus::Connected,
            }) if self.lost.remove(url) => {
                self.wake = true;
                seen.woke = true;
                live_record(
                    Level::Info,
                    "wake",
                    url,
                    id,
                    json!({"reason": "reconnected"}),
                );
            }
            _ => {}
        }
        seen
    }
}

/// What one notification did (see [`LiveState::observe`]).
#[derive(Default)]
struct Seen {
    woke: bool,
    reopen: bool,
}

/// What the listener needs besides the relays: the subscription, its state,
/// who to tell about wakes, and the sign-in for a `reopen`.
pub(super) struct Listener {
    pub(super) id: SubscriptionId,
    pub(super) filter: Filter,
    pub(super) state: Arc<Mutex<LiveState>>,
    pub(super) notify: Arc<Notify>,
    pub(super) auth: RelayAuth,
    pub(super) timeout: Duration,
}

/// Follows each relay's notifications for this subscription until aborted.
/// A `reopen` runs inside this task, so aborting the task stops it too.
pub(super) fn spawn_listener(relays: Vec<(RelayUrl, Relay)>, listener: Listener) -> JoinHandle<()> {
    let handles: BTreeMap<RelayUrl, Relay> = relays.iter().cloned().collect();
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
        let Listener {
            id,
            filter,
            state,
            notify,
            auth,
            timeout,
        } = listener;
        let mut reopens = FuturesUnordered::new();
        loop {
            tokio::select! {
                next = notifications.next() => {
                    let Some((url, notification)) = next else {
                        break;
                    };
                    let seen = lock(&state).observe(&url, &id, &filter, notification.as_ref());
                    if seen.woke {
                        notify.notify_waiters();
                    }
                    if seen.reopen
                        && let Some(relay) = handles.get(&url)
                    {
                        reopens.push(reopen(
                            url,
                            relay.clone(),
                            auth.clone(),
                            id.clone(),
                            filter.clone(),
                            state.clone(),
                            timeout,
                        ));
                    }
                }
                Some(()) = reopens.next(), if !reopens.is_empty() => {}
            }
        }
        lock(&state).active.clear();
    })
}

/// LX9: the relay refused the subscription with `auth-required:` (after a
/// reconnect the SDK re-sends it before anyone signed in, and without an SDK
/// authenticator it then drops it). Signs in on this connection and sends it
/// again: `signal.live` step `reopen`. At most once per connection; after a
/// second refusal, or a failed sign-in, the next scan signs in as before.
async fn reopen(
    url: RelayUrl,
    relay: Relay,
    auth: RelayAuth,
    id: SubscriptionId,
    filter: Filter,
    state: Arc<Mutex<LiveState>>,
    timeout: Duration,
) {
    let Some(connection) = auth.connection(&relay) else {
        return;
    };
    {
        let mut state = lock(&state);
        if state.reopened.get(&url) == Some(&connection) {
            live_record(
                Level::Info,
                "reopen",
                &url,
                &id,
                json!({"ok": false, "reason": "refused again on this connection; the next scan signs in"}),
            );
            return;
        }
        state.reopened.insert(url.clone(), connection);
    }
    let signed = tokio::time::timeout(timeout, auth.sign_in(&relay)).await;
    let refused = match &signed {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(*error),
        Err(_) => Some("The sign-in timed out."),
    };
    if let Some(error) = refused {
        live_record(
            Level::Info,
            "reopen",
            &url,
            &id,
            json!({"ok": false, "reason": nosblox_diag::text(error)}),
        );
        return;
    }
    let now = Instant::now();
    {
        let mut state = lock(&state);
        if state.active.contains(&url) || state.pending.contains_key(&url) {
            return;
        }
        state.after_scan.remove(&url);
        state.sent(&url, now);
    }
    let sent =
        tokio::time::timeout(timeout, relay.subscribe(vec![filter]).with_id(id.clone())).await;
    let ok = matches!(sent, Ok(Ok(_)));
    live_record(
        Level::Info,
        "reopen",
        &url,
        &id,
        json!({
            "ok": ok,
            "reason": match &sent {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => Some(nosblox_diag::text(&error.to_string())),
                Err(_) => Some("timed out".to_owned()),
            },
        }),
    );
    if !ok {
        lock(&state).not_sent(&url, now);
    }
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
    /// A pending wake scans no earlier than this after its scan failed.
    wake_retry_at: Option<Instant>,
    wake_failures: u32,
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
            wake_retry_at: None,
            wake_failures: 0,
        }
    }
}

/// Why a background check did not scan (`signal.sync.skip` `reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Skip {
    /// No read relay is connected (the SDK is reconnecting), so a scan could
    /// not start. A wake stays pending; the reconnect wakes the inbox. The
    /// check answers `RELAY_UNREACHABLE`, as the failed scan did before.
    Offline,
    /// A wake is pending but every read relay is in its `rate-limited:`
    /// back-off: a scan would send nothing. It scans when the back-off ends.
    BackOff,
    /// A wake is pending, but the last scan for it failed: it scans again
    /// after a pause (2 s, doubling to 15 s) rather than at every poll.
    WakeRetry,
    /// A wake is pending but [`WAKE_SCANS_PER_MINUTE`] wake scans already ran
    /// in the last minute; it scans when the oldest of them is a minute old.
    WakeLimit,
    /// No wake, and neither the safety nor the not-live period is over.
    NotDue,
}

impl Skip {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::BackOff => "back-off",
            Self::WakeRetry => "wake-retry",
            Self::WakeLimit => "wake-limit",
            Self::NotDue => "not-due",
        }
    }
}

/// What a due check scans for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scan {
    /// A pending wake: counted against [`WAKE_SCANS_PER_MINUTE`] unless it
    /// fails ([`InboxSchedule::wake_failed`]).
    Wake,
    /// The first scan, the safety scan or the not-live period.
    Period,
}

/// The first pause after a failed wake scan; it doubles to [`WAKE_RETRY_MAX`].
const WAKE_RETRY: Duration = Duration::from_secs(2);
const WAKE_RETRY_MAX: Duration = Duration::from_secs(15);

impl InboxSchedule {
    /// Whether a background check scans now. `reachable`: a read relay is
    /// connected, or a scan may connect one. `backed_off`: every read relay
    /// is in its `rate-limited:` back-off. A pending wake scans unless no
    /// relay is reachable or in reach of a request, a scan for it just
    /// failed, or the wake limit is used up; it is never [`Skip::NotDue`].
    pub(super) fn due(
        &mut self,
        now: Instant,
        live: bool,
        wake: bool,
        reachable: bool,
        backed_off: bool,
    ) -> Result<Scan, Skip> {
        let Some(last) = self.last_scan else {
            return Ok(Scan::Period);
        };
        if !reachable {
            return Err(Skip::Offline);
        }
        if wake && !backed_off {
            if self.wake_retry_at.is_some_and(|at| now < at) {
                return Err(Skip::WakeRetry);
            }
            if self.wake_free_at(now).is_some() {
                return Err(Skip::WakeLimit);
            }
            self.wake_scans.push_back(now);
            return Ok(Scan::Wake);
        }
        // A relay in back-off gets no request from a background scan (fetch),
        // so a period scan here only reports it, as before.
        if now.duration_since(last) < self.unlive
            || (live && self.next_safety.is_some_and(|at| now < at))
        {
            return Err(if wake { Skip::BackOff } else { Skip::NotDue });
        }
        Ok(Scan::Period)
    }

    /// `None` when a wake would scan now; otherwise when it may: after the
    /// pause of a failed wake scan, and when the wake limit frees a scan.
    pub(super) fn wake_free_at(&mut self, now: Instant) -> Option<Instant> {
        while self
            .wake_scans
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= Duration::from_secs(60))
        {
            self.wake_scans.pop_front();
        }
        let limit = (self.wake_scans.len() >= WAKE_SCANS_PER_MINUTE)
            .then(|| {
                self.wake_scans
                    .front()
                    .map(|at| *at + Duration::from_secs(60))
            })
            .flatten();
        let retry = self.wake_retry_at.filter(|at| now < *at);
        match (limit, retry) {
            (Some(limit), Some(retry)) => Some(limit.max(retry)),
            (limit, retry) => limit.or(retry),
        }
    }

    /// A background scan failed while a wake was pending; the wake stays. The
    /// next scan for it waits a pause that doubles with each failure, and a
    /// failed wake scan does not use up the wake limit (an offline or busy
    /// relay must not delay the scan once it answers again).
    pub(super) fn wake_failed(&mut self, now: Instant, scan: Scan) {
        if scan == Scan::Wake {
            self.wake_scans.pop_back();
        }
        self.last_scan = Some(now);
        self.wake_failures = self.wake_failures.saturating_add(1);
        let pause = WAKE_RETRY
            .saturating_mul(1 << (self.wake_failures - 1).min(4))
            .min(WAKE_RETRY_MAX);
        self.wake_retry_at = Some(now + pause);
    }

    /// A background scan succeeded: a wake waits no pause.
    pub(super) fn wake_answered(&mut self) {
        self.wake_failures = 0;
        self.wake_retry_at = None;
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

    fn due(schedule: &mut InboxSchedule, at: Instant, live: bool, wake: bool) -> bool {
        schedule.due(at, live, wake, true, false).is_ok()
    }

    #[test]
    fn schedule_scans_first_then_on_wake_safety_or_unlive_only() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        assert!(due(&mut schedule, start, false, false));
        schedule.scanned(start, true);
        // Live and quiet: nothing until the safety scan.
        assert!(!due(
            &mut schedule,
            start + Duration::from_secs(5),
            true,
            false
        ));
        assert!(!due(
            &mut schedule,
            start + Duration::from_secs(200),
            true,
            false
        ));
        assert!(due(&mut schedule, start + SAFETY_SCAN * 2, true, false));
        // Not live: at most every UNLIVE_SCAN.
        assert!(!due(
            &mut schedule,
            start + Duration::from_secs(10),
            false,
            false
        ));
        assert!(due(&mut schedule, start + UNLIVE_SCAN, false, false));
    }

    #[test]
    fn wakes_start_at_most_four_scans_a_minute() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        schedule.scanned(start, true);
        let scans = (0..20)
            .filter(|second| {
                due(
                    &mut schedule,
                    start + Duration::from_secs(*second),
                    true,
                    true,
                )
            })
            .count();
        assert_eq!(scans, WAKE_SCANS_PER_MINUTE);
        // The fifth says why, and when it may scan.
        let fifth = start + Duration::from_secs(30);
        assert_eq!(
            schedule.due(fifth, true, true, true, false),
            Err(Skip::WakeLimit)
        );
        assert_eq!(
            schedule.wake_free_at(fifth),
            Some(start + Duration::from_secs(60))
        );
        assert!(due(
            &mut schedule,
            start + Duration::from_secs(61),
            true,
            true
        ));
    }

    /// LX9, the Mac's 66 s wait: a wake right after a scan used to be
    /// `not-due` once failed scans (relay unreachable) had used the wake limit.
    #[test]
    fn a_pending_wake_is_never_not_due_and_waits_offline_without_using_the_limit() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        schedule.scanned(start, true);
        // A wake 1 s after a scan, live or not: it scans.
        assert_eq!(
            schedule.due(start + Duration::from_secs(1), true, true, true, false),
            Ok(Scan::Wake)
        );
        schedule.scanned(start + Duration::from_secs(1), true);
        // The relay drops: checks do not scan, however many, and say so.
        for second in 2..60 {
            assert_eq!(
                schedule.due(
                    start + Duration::from_secs(second),
                    false,
                    true,
                    false,
                    false
                ),
                Err(Skip::Offline)
            );
            assert_eq!(
                schedule.due(
                    start + Duration::from_secs(second),
                    false,
                    false,
                    false,
                    false
                ),
                Err(Skip::Offline)
            );
        }
        // Back after a minute: the pending wake scans at once.
        assert_eq!(
            schedule.due(start + Duration::from_secs(60), false, true, true, false),
            Ok(Scan::Wake)
        );
        // Without a wake, the reasons stay as before.
        let mut quiet = InboxSchedule::default();
        quiet.scanned(start, true);
        assert_eq!(
            quiet.due(start + Duration::from_secs(1), true, false, true, false),
            Err(Skip::NotDue)
        );
    }

    /// LX9 review: a wake whose scan fails (a relay in back-off, a refused
    /// request) must neither spin nor use up the wake limit.
    #[test]
    fn failed_wake_scans_pause_and_double_and_leave_the_limit_alone() {
        let mut schedule = InboxSchedule::default();
        let start = Instant::now();
        schedule.scanned(start, true);
        let mut at = start + Duration::from_secs(1);
        let mut pauses = vec![];
        for _ in 0..6 {
            assert_eq!(schedule.due(at, true, true, true, false), Ok(Scan::Wake));
            schedule.wake_failed(at, Scan::Wake);
            // Polls inside the pause do not scan, and say why.
            assert_eq!(
                schedule.due(at + Duration::from_millis(500), true, true, true, false),
                Err(Skip::WakeRetry)
            );
            let free = schedule.wake_free_at(at).unwrap();
            pauses.push((free - at).as_secs());
            at = free;
        }
        assert_eq!(pauses, vec![2, 4, 8, 15, 15, 15]);
        // Six failures in a minute left the limit untouched: once the
        // relay answers, the wake scans at once and the limit still has room.
        assert_eq!(schedule.due(at, true, true, true, false), Ok(Scan::Wake));
        schedule.wake_answered();
        schedule.scanned(at, true);
        for second in 1..WAKE_SCANS_PER_MINUTE as u64 {
            assert_eq!(
                schedule.due(at + Duration::from_secs(second), true, true, true, false),
                Ok(Scan::Wake)
            );
        }
        // Every read relay in back-off: no wake scan (it would send nothing),
        // and the reason is not `not-due`.
        let mut busy = InboxSchedule::default();
        busy.scanned(start, true);
        assert_eq!(
            busy.due(start + Duration::from_secs(1), true, true, true, true),
            Err(Skip::BackOff)
        );
        assert_eq!(busy.wake_free_at(start + Duration::from_secs(1)), None);
        // A first scan that fails with a wake pending pauses too.
        let mut first = InboxSchedule::default();
        assert_eq!(first.due(start, false, true, true, false), Ok(Scan::Period));
        first.wake_failed(start, Scan::Period);
        assert_eq!(
            first.due(start + Duration::from_secs(1), false, true, true, false),
            Err(Skip::WakeRetry)
        );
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
        assert!(!due(
            &mut schedule,
            later + Duration::from_secs(1),
            true,
            false
        ));
        assert!(due(&mut schedule, later + UNLIVE_SCAN, true, false));
    }

    #[test]
    fn a_reconnect_after_a_drop_wakes_the_inbox_and_an_auth_refusal_asks_to_reopen() {
        let mut state = LiveState::default();
        let url = RelayUrl::parse("wss://relay.example").unwrap();
        let id = SubscriptionId::new("live");
        let filter = Filter::new().kind(nostr::event::Kind::GiftWrap);
        let status = |status| RelayNotification::RelayStatus { status };
        // The first connect is not a reconnect.
        let seen = state.observe(&url, &id, &filter, Some(&status(RelayStatus::Connected)));
        assert!(!seen.woke && !state.wake);
        let seen = state.observe(&url, &id, &filter, Some(&status(RelayStatus::Disconnected)));
        assert!(!seen.woke, "nothing was live");
        let seen = state.observe(&url, &id, &filter, Some(&status(RelayStatus::Connected)));
        assert!(seen.woke && state.wake);
        // Once per drop.
        state.wake = false;
        let seen = state.observe(&url, &id, &filter, Some(&status(RelayStatus::Connected)));
        assert!(!seen.woke && !state.wake);
        // auth-required: wait for a sign-in, and ask the listener to reopen.
        let closed = RelayNotification::Message {
            message: Box::new(RelayMessage::Closed {
                subscription_id: std::borrow::Cow::Owned(id.clone()),
                message: std::borrow::Cow::Borrowed("auth-required: you must auth"),
            }),
        };
        let seen = state.observe(&url, &id, &filter, Some(&closed));
        assert!(seen.reopen);
        assert!(!state.due(&url, Instant::now()));
    }
}
