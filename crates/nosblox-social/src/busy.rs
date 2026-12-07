//! Relay back-off after a NIP-01 `rate-limited:` answer.
//!
//! Some relays (Netstr, for one) count REQs per client IP address, so every
//! nosblox app behind one home router shares one budget (60 a minute by
//! default). A `rate-limited:` CLOSED or OK is not an outage: the relay is up
//! and asks this IP to slow down. Background work then waits a growing,
//! jittered time per relay before it asks that relay again; a user action may
//! still try. State is process-wide and keyed by relay URL, so every client in
//! this app (signaling, its courier, presence senders, social) honours it.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Per-relay failure text, in `SocialError`'s `CODE: message` form.
pub(crate) const RATE_LIMITED: &str =
    "RELAY_RATE_LIMITED: The relay is busy right now and asked nosblox to slow down.";

/// Netstr's window has six 10 s segments: nothing frees sooner than one.
const DEFAULT_BASE_MS: u64 = 10_000;
/// The longest wait between two background tries of one busy relay.
const MAX_WAIT: Duration = Duration::from_secs(120);

static BASE_MS: AtomicU64 = AtomicU64::new(DEFAULT_BASE_MS);
static BUSY: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);

struct Entry {
    until: Instant,
    strikes: u32,
}

/// A CLOSED or OK reason with NIP-01's `rate-limited:` prefix, or the
/// [`RATE_LIMITED`] text. Matched like `needs_sign_in`: leading, or after an
/// SDK's `...: ` wrapper.
pub(crate) fn is_rate_limited(reason: &str) -> bool {
    let reason = reason.trim_start();
    reason.starts_with("rate-limited:")
        || reason.starts_with("RELAY_RATE_LIMITED:")
        || reason.contains(": rate-limited:")
}

fn key(url: &str) -> String {
    url.trim_end_matches('/').to_ascii_lowercase()
}

fn busy() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    BUSY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Records a `rate-limited:` answer and returns how long background work
/// leaves this relay alone: the base, doubled per busy episode in a row, at
/// most two minutes, each with up to a quarter more or less at random. Answers
/// that arrive while a wait is still running (a scan, the live subscription and
/// a lookup refused together, or the Sync button's tries) are one episode.
pub(crate) fn note_rate_limited(url: &str) -> Duration {
    let now = Instant::now();
    let base = Duration::from_millis(BASE_MS.load(Ordering::Relaxed));
    let mut map = busy();
    let entry = map
        .get_or_insert_with(HashMap::new)
        .entry(key(url))
        .or_insert(Entry {
            until: now,
            strikes: 0,
        });
    if let Some(left) = entry
        .until
        .checked_duration_since(now)
        .filter(|left| !left.is_zero())
    {
        return left;
    }
    entry.strikes = entry.strikes.saturating_add(1);
    let wait = base
        .saturating_mul(1 << entry.strikes.saturating_sub(1).min(8))
        .min(MAX_WAIT);
    let wait = jitter(wait, 25);
    entry.until = now + wait;
    let strikes = entry.strikes;
    drop(map);
    crate::diag::rec(
        nosblox_diag::Level::Info,
        "relay.backoff",
        None,
        serde_json::json!({
            "url": crate::diag::url(url), "code": "RELAY_RATE_LIMITED",
            "seconds": wait.as_secs_f64(), "strikes": strikes,
        }),
    );
    wait
}

/// The relay answered a request: its back-off ends.
pub(crate) fn note_answered(url: &str) {
    if let Some(map) = busy().as_mut() {
        map.remove(&key(url));
    }
}

/// How much longer background work leaves this relay alone, if at all.
pub(crate) fn busy_for(url: &str) -> Option<Duration> {
    let now = Instant::now();
    busy()
        .as_ref()
        .and_then(|map| map.get(&key(url)))
        .and_then(|entry| entry.until.checked_duration_since(now))
        .filter(|wait| !wait.is_zero())
}

/// `value` plus or minus up to `percent` per cent, at random.
pub(crate) fn jitter(value: Duration, percent: u32) -> Duration {
    let spread = value.as_millis() as u64 * u64::from(percent.min(100)) / 100;
    if spread == 0 {
        return value;
    }
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let offset = random % (2 * spread + 1);
    let millis = (value.as_millis() as u64 + offset).saturating_sub(spread);
    Duration::from_millis(millis)
}

/// Tests only: the first back-off (10 s by default) and a clean slate.
#[doc(hidden)]
pub fn set_backoff_base_for_tests(base: Duration) {
    BASE_MS.store(base.as_millis().max(1) as u64, Ordering::Relaxed);
    *busy() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limited_matches_the_machine_readable_prefix() {
        assert!(is_rate_limited("rate-limited: slow down there chief"));
        assert!(is_rate_limited("relay rejected: rate-limited: slow down"));
        assert!(is_rate_limited(RATE_LIMITED));
        assert!(!is_rate_limited("restricted: rate-limited is not a prefix"));
        assert!(!is_rate_limited("The relay did not answer in time."));
    }

    #[test]
    fn back_off_doubles_is_bounded_and_ends_on_an_answer() {
        let url = "wss://busy-unit.example.test/";
        let first = note_rate_limited(url);
        // Within the running wait: the same episode, no new strike.
        assert!(note_rate_limited(url) <= first);
        BUSY.lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .get_mut(&key(url))
            .unwrap()
            .until = Instant::now();
        let second = note_rate_limited(url);
        assert!(
            first <= Duration::from_millis(DEFAULT_BASE_MS * 5 / 4),
            "{first:?}"
        );
        assert!(
            second >= Duration::from_millis(DEFAULT_BASE_MS * 2 * 3 / 4),
            "{second:?}"
        );
        for _ in 0..20 {
            BUSY.lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .get_mut(&key(url))
                .unwrap()
                .until = Instant::now();
            assert!(note_rate_limited(url) <= MAX_WAIT * 5 / 4);
        }
        assert!(busy_for("wss://BUSY-unit.example.test").is_some());
        note_answered(url);
        assert!(busy_for(url).is_none());
    }

    #[test]
    fn jitter_stays_within_its_spread() {
        let base = Duration::from_secs(10);
        for _ in 0..200 {
            let value = jitter(base, 20);
            assert!(value >= Duration::from_secs(8) && value <= Duration::from_secs(12));
        }
        assert_eq!(jitter(Duration::ZERO, 20), Duration::ZERO);
    }
}
