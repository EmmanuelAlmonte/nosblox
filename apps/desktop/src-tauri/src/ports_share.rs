//! Share preparation, report and manifest reads across desktop callers.
//!
//! `port-status` and `catalog <id>` were run by the BO2Rust page, the session watcher, the
//! invite lists (port check of a friend's lobby), presence and the join path, each spawning
//! its own CLI (about 250 ms each). PC 1 saw two at once and up to four a second.
//! This cache shares the library's readiness reads. Session state is read fresh.
//!
//! - concurrent reads of the same command wait for the one call in flight and get its
//!   result, errors included;
//! - a successful result younger than the caller's `max_age` is reused without a call;
//! - every port mutation (`Ports` host, join, switch, stop, prepare, import, remove,
//!   release, folder change) calls [`SharedReads::invalidate`] for its data folder:
//!   the next read starts fresh, and a read that started before the change
//!   is never reused after it.
//!
//! Errors are never kept beyond their own call.
use std::{
    collections::HashMap,
    ffi::OsString,
    sync::{Arc, Condvar, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

type Outcome = Result<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadSource {
    Cached,
    InFlight,
    Loaded,
}

impl ReadSource {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Cached => "cached",
            Self::InFlight => "in-flight",
            Self::Loaded => "loaded",
        }
    }
}

#[derive(Default)]
struct Call {
    result: Mutex<Option<Outcome>>,
    done: Condvar,
}
impl Call {
    fn finish(&self, outcome: Outcome) {
        *self.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        self.done.notify_all();
    }
    fn wait(&self) -> Outcome {
        let mut result = self.result.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(outcome) = result.as_ref() {
                return outcome.clone();
            }
            result = self
                .done
                .wait(result)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Default)]
struct Entry {
    value: Option<(Instant, String)>,
    inflight: Option<Arc<Call>>,
}

#[derive(Default)]
struct State {
    entries: HashMap<Vec<OsString>, Entry>,
}

#[derive(Default)]
pub(crate) struct SharedReads(Mutex<State>);

/// Ends a leading call even if its loader panicked, so no waiter waits forever.
struct Leader<'a> {
    reads: &'a SharedReads,
    key: &'a [OsString],
    call: Arc<Call>,
    outcome: Option<Outcome>,
}
impl Drop for Leader<'_> {
    fn drop(&mut self) {
        let outcome = self
            .outcome
            .take()
            .unwrap_or_else(|| Err("CLI_TASK: the shared port read stopped".into()));
        {
            let mut state = self.reads.lock();
            // After an invalidation the map no longer holds this call (the entry is gone or
            // holds a newer call): leave it alone, so the old result is never kept.
            if let Some(entry) = state.entries.get_mut(self.key) {
                if entry
                    .inflight
                    .as_ref()
                    .is_some_and(|call| Arc::ptr_eq(call, &self.call))
                {
                    entry.inflight = None;
                    if let Ok(value) = &outcome {
                        entry.value = Some((Instant::now(), value.clone()));
                    }
                }
            }
        }
        self.call.finish(outcome);
    }
}

impl SharedReads {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The result of `load` for `key`: a kept result younger than `max_age`, the call
    /// already in flight, or a new call that later callers share.
    pub(crate) fn read(
        &self,
        key: Vec<OsString>,
        max_age: Duration,
        load: impl FnOnce() -> Outcome,
    ) -> Outcome {
        self.read_with_source(key, max_age, load).0
    }

    pub(crate) fn read_with_source(
        &self,
        key: Vec<OsString>,
        max_age: Duration,
        load: impl FnOnce() -> Outcome,
    ) -> (Outcome, ReadSource) {
        let call = {
            let mut state = self.lock();
            let entry = state.entries.entry(key.clone()).or_default();
            if let Some((at, value)) = &entry.value {
                if at.elapsed() <= max_age {
                    return (Ok(value.clone()), ReadSource::Cached);
                }
            }
            if let Some(call) = &entry.inflight {
                let call = Arc::clone(call);
                drop(state);
                return (call.wait(), ReadSource::InFlight);
            }
            let call = Arc::new(Call::default());
            entry.inflight = Some(Arc::clone(&call));
            call
        };
        let mut leader = Leader {
            reads: self,
            key: &key,
            call,
            outcome: None,
        };
        let outcome = load();
        leader.outcome = Some(outcome.clone());
        drop(leader);
        (outcome, ReadSource::Loaded)
    }

    /// Something changed for the reads whose key starts with `scope` (one CLI and data
    /// folder): forget their kept results and calls in flight. Other CLIs keep theirs.
    pub(crate) fn invalidate(&self, scope: &[OsString]) {
        self.lock().entries.retain(|key, _| !key.starts_with(scope));
    }
}

/// The process-wide shared reads.
pub(crate) fn shared() -> &'static SharedReads {
    static SHARED: OnceLock<SharedReads> = OnceLock::new();
    SHARED.get_or_init(SharedReads::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, atomic::Ordering, Barrier};

    fn key(name: &str) -> Vec<OsString> {
        vec![OsString::from("cli"), OsString::from(name)]
    }

    // PC 1, 2026-11-30: `port-status bo2rust --json` ran 2-4 times a second, often two at once.
    #[test]
    fn concurrent_reads_share_one_call_and_its_error() {
        let reads = SharedReads::default();
        let calls = AtomicUsize::new(0);
        let started = Barrier::new(2);
        let release = Barrier::new(2);
        let outcomes = std::thread::scope(|scope| {
            let leader = scope.spawn(|| {
                reads.read_with_source(key("status"), Duration::ZERO, || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    started.wait();
                    release.wait();
                    Err("SESSION_STATE: unreadable".into())
                })
            });
            started.wait();
            // The call is in flight: this reader waits for it instead of starting one.
            let follower = scope.spawn(|| {
                reads.read_with_source(key("status"), Duration::ZERO, || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok("second".into())
                })
            });
            // End the call only once the follower holds it (entry, leader, follower).
            let waiting = || {
                reads.lock().entries[&key("status")]
                    .inflight
                    .as_ref()
                    .map_or(0, Arc::strong_count)
            };
            let deadline = Instant::now() + Duration::from_secs(10);
            while waiting() < 3 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            release.wait();
            [leader.join().unwrap(), follower.join().unwrap()]
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            outcomes,
            [ReadSource::Loaded, ReadSource::InFlight]
                .map(|source| (Err("SESSION_STATE: unreadable".to_string()), source))
        );
        // Errors are not kept: the next read asks again.
        assert_eq!(
            reads.read(
                key("status"),
                Duration::from_secs(60),
                || Ok("fresh".into())
            ),
            Ok("fresh".into())
        );
    }

    #[test]
    fn a_young_result_is_reused_and_a_change_forgets_it() {
        let reads = SharedReads::default();
        let calls = AtomicUsize::new(0);
        let read = |max_age: Duration| {
            reads.read(key("status"), max_age, || {
                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(format!("call {n}"))
            })
        };
        assert_eq!(read(Duration::from_secs(5)), Ok("call 1".into()));
        assert_eq!(
            reads.read_with_source(key("status"), Duration::from_secs(5), || {
                panic!("the fresh result should be cached")
            }),
            (Ok("call 1".into()), ReadSource::Cached)
        );
        // Another command is another key.
        assert_eq!(
            reads.read(key("catalog"), Duration::from_secs(5), || Ok(
                "manifest".into()
            )),
            Ok("manifest".into())
        );
        // A caller that needs it fresh gets a new call (max age zero).
        assert_eq!(read(Duration::ZERO), Ok("call 2".into()));
        // Another CLI's change keeps it; Play, Stop or a build here make the next read ask.
        reads.invalidate(&[OsString::from("other cli")]);
        assert_eq!(read(Duration::from_secs(5)), Ok("call 2".into()));
        reads.invalidate(&key("status")[..1]);
        assert_eq!(read(Duration::from_secs(5)), Ok("call 3".into()));
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_read_that_started_before_a_change_is_not_kept_after_it() {
        let reads = SharedReads::default();
        let old = reads.read(key("status"), Duration::from_secs(5), || {
            // Stop ran while this read was in flight.
            reads.invalidate(&key("status")[..1]);
            Ok("running".into())
        });
        assert_eq!(old, Ok("running".into()));
        assert_eq!(
            reads.read(key("status"), Duration::from_secs(5), || Ok(
                "stopped".into()
            )),
            Ok("stopped".into())
        );
    }

    #[test]
    fn a_loader_that_panics_releases_its_waiters() {
        let reads = SharedReads::default();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            reads.read(key("status"), Duration::ZERO, || panic!("loader failed"))
        }));
        assert!(panicked.is_err());
        assert_eq!(
            reads.read(key("status"), Duration::ZERO, || Ok("next".into())),
            Ok("next".into())
        );
    }
}
