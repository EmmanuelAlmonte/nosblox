//! Connection admission independent of the SDK relay pool and its retry workers.

use nostr::types::Url;
use nostr_sdk::error::Error;
use nostr_sdk::transport::websocket::{
    DefaultWebsocketTransport, WebSocketSink, WebSocketStream, WebSocketTransport,
};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::{Future, poll_fn};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Poll, Waker};
use std::time::Duration;
use tokio::sync::Notify;

const DRAIN_MARGIN: Duration = Duration::from_millis(100);
type ConnectFuture<T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send>>;

#[derive(Clone)]
pub(crate) struct ConnectionPolicy {
    shared: Arc<SharedPolicy>,
}

struct SharedPolicy {
    state: Mutex<PolicyState>,
    changed: Notify,
    timeout: Duration,
}

#[derive(Default)]
struct PolicyState {
    allowed: HashSet<Url>,
    in_flight: HashMap<Url, Vec<Arc<dyn PendingConnect>>>,
    closed: bool,
}

// The policy can drop a pending delegate even if its caller stops polling.
// Thus the drain deadline cannot leave a live socket-opening future behind.
trait PendingConnect: Send + Sync {
    fn revoke(&self);
    fn finished(&self) -> bool;
    fn cancel(&self);
}

struct Attempt<T> {
    state: Mutex<AttemptState<T>>,
    revoked: AtomicBool,
}

struct AttemptState<T> {
    future: Option<ConnectFuture<T>>,
    waker: Option<Waker>,
    started: bool,
}

impl<T: Send> PendingConnect for Attempt<T> {
    fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    fn finished(&self) -> bool {
        lock(&self.state).future.is_none()
    }

    fn cancel(&self) {
        self.revoke();
        let mut state = lock(&self.state);
        state.future = None;
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
}

struct Registration {
    policy: ConnectionPolicy,
    url: Url,
    attempt: Arc<dyn PendingConnect>,
}

/// Restores admission if an operation fails or its future is cancelled. Normal
/// completion still drains and removes pool entries through the service helpers.
pub(crate) struct PolicyScope {
    policy: ConnectionPolicy,
    previous: Option<HashSet<Url>>,
}

impl PolicyScope {
    pub(crate) fn commit(mut self) {
        self.previous = None;
    }
}

impl Drop for PolicyScope {
    fn drop(&mut self) {
        let Some(previous) = self.previous.take() else {
            return;
        };
        let mut state = lock(&self.policy.shared.state);
        state.allowed = if state.closed {
            HashSet::new()
        } else {
            previous
        };
        let allowed = state.allowed.clone();
        state.in_flight.retain(|url, attempts| {
            if !allowed.contains(url) {
                for attempt in attempts.iter() {
                    attempt.cancel();
                }
                return false;
            }
            true
        });
        self.policy.shared.changed.notify_waiters();
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut state = lock(&self.policy.shared.state);
        self.attempt.cancel();
        if let Some(attempts) = state.in_flight.get_mut(&self.url) {
            attempts.retain(|attempt| !Arc::ptr_eq(attempt, &self.attempt));
            if attempts.is_empty() {
                state.in_flight.remove(&self.url);
            }
        }
        self.policy.shared.changed.notify_waiters();
    }
}

impl ConnectionPolicy {
    pub(crate) fn new(timeout: Duration) -> Self {
        Self {
            shared: Arc::new(SharedPolicy {
                state: Mutex::new(PolicyState::default()),
                changed: Notify::new(),
                timeout,
            }),
        }
    }

    pub(crate) fn scope(&self) -> PolicyScope {
        PolicyScope {
            policy: self.clone(),
            previous: Some(lock(&self.shared.state).allowed.clone()),
        }
    }

    /// Inputs have already passed service admission. Parsing uses the same URL
    /// type as service normalization, including scheme/host case and root '/'.
    /// Invalid inputs are excluded, never allowed as unparsed strings.
    pub(crate) async fn set_allowed(&self, urls: impl IntoIterator<Item = impl AsRef<str>>) {
        let allowed = parsed_urls(urls);
        let draining: Vec<_> = {
            let mut state = lock(&self.shared.state);
            state.allowed = if state.closed {
                HashSet::new()
            } else {
                allowed
            };
            state
                .in_flight
                .iter()
                .filter(|(url, _)| !state.allowed.contains(*url))
                .flat_map(|(_, attempts)| attempts.iter().cloned())
                .inspect(|attempt| attempt.revoke())
                .collect()
        };
        let drain = async {
            loop {
                let changed = self.shared.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if draining.iter().all(|attempt| attempt.finished()) {
                    break;
                }
                changed.await;
            }
        };
        if tokio::time::timeout(self.shared.timeout.saturating_add(DRAIN_MARGIN), drain)
            .await
            .is_err()
        {
            // Hard cancellation also covers a retained, unpolled connect future.
            let mut state = lock(&self.shared.state);
            for attempt in &draining {
                attempt.cancel();
            }
            state.in_flight.retain(|_, attempts| {
                attempts.retain(|attempt| !attempt.finished());
                !attempts.is_empty()
            });
            self.shared.changed.notify_waiters();
        }
    }

    /// Called before adding temporary or newly submitted relays. The services
    /// serialize operations and shrink back to their committed sets afterwards.
    pub(crate) fn extend_allowed(&self, urls: impl IntoIterator<Item = impl AsRef<str>>) {
        let mut state = lock(&self.shared.state);
        if !state.closed {
            state.allowed.extend(parsed_urls(urls));
        }
    }

    pub(crate) async fn shutdown(&self) {
        lock(&self.shared.state).closed = true;
        self.set_allowed(std::iter::empty::<&str>()).await;
    }

    // Generic output lets socket-free tests prove successful sockets are dropped.
    async fn connect<T: Send + 'static>(
        &self,
        url: &Url,
        delegate: impl FnOnce() -> ConnectFuture<T>,
    ) -> Result<T, Error> {
        let attempt = {
            let mut state = lock(&self.shared.state);
            if state.closed || !state.allowed.contains(url) {
                return Err(refused());
            }
            let future = delegate();
            let timeout = self.shared.timeout;
            let attempt = Arc::new(Attempt {
                state: Mutex::new(AttemptState {
                    future: Some(Box::pin(async move {
                        tokio::time::timeout(timeout, future)
                            .await
                            .map_err(|_| Error::transport("Relay connection timed out."))?
                    })),
                    waker: None,
                    started: false,
                }),
                revoked: AtomicBool::new(false),
            });
            state
                .in_flight
                .entry(url.clone())
                .or_default()
                .push(attempt.clone());
            attempt
        };
        let _registration = Registration {
            policy: self.clone(),
            url: url.clone(),
            attempt: attempt.clone(),
        };
        poll_fn(|cx| {
            // Serialize admission, the first delegate poll and the post-check
            // with policy changes. No lock is held across an await.
            let policy = lock(&self.shared.state);
            let mut state = lock(&attempt.state);
            if !state.started && attempt.revoked.load(Ordering::SeqCst) {
                state.future = None;
            }
            state.started = true;
            state.waker = Some(cx.waker().clone());
            let Some(future) = state.future.as_mut() else {
                return Poll::Ready(Err(refused()));
            };
            let Poll::Ready(result) = future.as_mut().poll(cx) else {
                return Poll::Pending;
            };
            state.future = None;
            self.shared.changed.notify_waiters();
            if attempt.revoked.load(Ordering::SeqCst) || !policy.allowed.contains(url) {
                // Drop both halves of a late socket before releasing the drain.
                drop(result);
                Poll::Ready(Err(refused()))
            } else {
                Poll::Ready(result)
            }
        })
        .await
    }
}

fn parsed_urls(urls: impl IntoIterator<Item = impl AsRef<str>>) -> HashSet<Url> {
    urls.into_iter()
        .filter_map(|url| Url::parse(url.as_ref()).ok())
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn refused() -> Error {
    Error::transport("Relay connection refused by the current privacy policy.")
}

pub(crate) struct PolicyTransport {
    policy: ConnectionPolicy,
}

impl fmt::Debug for PolicyTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not expose private relay URLs in SDK diagnostics.
        f.write_str("PolicyTransport")
    }
}

impl PolicyTransport {
    pub(crate) fn new(policy: ConnectionPolicy) -> Self {
        Self { policy }
    }
}

impl WebSocketTransport for PolicyTransport {
    fn support_ping(&self) -> bool {
        DefaultWebsocketTransport.support_ping()
    }

    fn connect<'a>(
        &'a self,
        url: &'a Url,
        proxy: Option<SocketAddr>,
    ) -> Pin<Box<dyn Future<Output = Result<(WebSocketSink, WebSocketStream), Error>> + Send + 'a>>
    {
        Box::pin(self.policy.connect(url, move || {
            let url = url.clone();
            Box::pin(async move { DefaultWebsocketTransport.connect(&url, proxy).await })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::task::Context;
    use tokio::sync::oneshot;
    use tokio::time::Instant;

    #[derive(Debug)]
    struct Socket(Arc<AtomicUsize>);

    impl Drop for Socket {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn url() -> Url {
        Url::parse("wss://public.example").unwrap()
    }

    #[tokio::test]
    async fn refused_url_never_reaches_delegate() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        let called = AtomicUsize::new(0);
        let result = policy
            .connect(&url(), || {
                called.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(()) })
            })
            .await;
        assert!(result.is_err());
        assert_eq!(called.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn allowed_url_passes_and_normalization_preserves_path_case() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy
            .set_allowed(["WSS://PUBLIC.EXAMPLE:443/", "wss://public.example/Path/"])
            .await;
        let called = AtomicUsize::new(0);
        assert_eq!(
            policy
                .connect(&url(), || {
                    called.fetch_add(1, Ordering::SeqCst);
                    Box::pin(async { Ok(42) })
                })
                .await
                .unwrap(),
            42
        );
        assert_eq!(called.load(Ordering::SeqCst), 1);
        for spelling in [
            "wss://public.example/path/",
            "wss://other.example",
            "wss://public.example/Path",
        ] {
            assert!(
                policy
                    .connect(&Url::parse(spelling).unwrap(), || {
                        called.fetch_add(1, Ordering::SeqCst);
                        Box::pin(async { Ok(42) })
                    })
                    .await
                    .is_err()
            );
        }
        assert_eq!(called.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn set_allowed_waits_and_late_socket_is_dropped_and_refused() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        let (started_tx, started_rx) = oneshot::channel();
        let (socket_tx, socket_rx) = oneshot::channel();
        let worker_policy = policy.clone();
        let worker = tokio::spawn(async move {
            worker_policy
                .connect(&url(), || {
                    Box::pin(async move {
                        started_tx.send(()).unwrap();
                        Ok(socket_rx.await.unwrap())
                    })
                })
                .await
        });
        started_rx.await.unwrap();
        let mut update = Box::pin(policy.set_allowed(["wss://private.example"]));
        assert!(poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx).is_pending())).await);
        assert!(!lock(&policy.shared.state).allowed.contains(&url()));
        assert!(!worker.is_finished());
        let dropped = Arc::new(AtomicUsize::new(0));
        socket_tx.send(Socket(dropped.clone())).unwrap();
        update.await;
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(worker.await.unwrap().is_err());
        assert!(lock(&policy.shared.state).in_flight.is_empty());
    }

    #[tokio::test]
    async fn drain_is_bounded_and_cancels_even_an_unpolled_delegate() {
        let timeout = Duration::from_millis(30);
        let policy = ConnectionPolicy::new(timeout);
        policy.set_allowed([url().as_str()]).await;
        let dropped = Arc::new(AtomicUsize::new(0));
        let socket = Socket(dropped.clone());
        let url = url();
        let mut connect = Box::pin(policy.connect(&url, || {
            Box::pin(async move {
                std::future::pending::<()>().await;
                Ok(socket)
            })
        }));
        assert!(
            connect
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        let started = Instant::now();
        policy.set_allowed(std::iter::empty::<&str>()).await;
        assert!(started.elapsed() >= timeout);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(lock(&policy.shared.state).in_flight.is_empty());
        assert!(connect.await.is_err());
    }

    #[tokio::test]
    async fn all_in_flight_connects_for_removed_url_must_finish() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        let mut releases = Vec::new();
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (release, released) = oneshot::channel();
            let (started, ready) = oneshot::channel();
            let policy = policy.clone();
            workers.push(tokio::spawn(async move {
                policy
                    .connect(&url(), || {
                        Box::pin(async move {
                            started.send(()).unwrap();
                            released.await.unwrap();
                            Ok(())
                        })
                    })
                    .await
            }));
            ready.await.unwrap();
            releases.push(release);
        }
        let mut update = Box::pin(policy.set_allowed(std::iter::empty::<&str>()));
        assert!(poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx).is_pending())).await);
        releases.remove(0).send(()).unwrap();
        assert!(workers.remove(0).await.unwrap().is_err());
        assert!(poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx).is_pending())).await);
        releases.remove(0).send(()).unwrap();
        update.await;
        assert!(workers.remove(0).await.unwrap().is_err());
    }

    #[tokio::test]
    async fn growth_does_not_wait_for_allowed_connect_and_old_revocation_cannot_be_undone() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        let url = url();
        let mut connect = Box::pin(policy.connect(&url, || {
            Box::pin(std::future::pending::<Result<(), Error>>())
        }));
        assert!(
            connect
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        policy
            .set_allowed([url.as_str(), "wss://private.example"])
            .await;
        assert_eq!(lock(&policy.shared.state).in_flight[&url].len(), 1);
        let mut shrink = Box::pin(policy.set_allowed(["wss://private.example"]));
        assert!(poll_fn(|cx| Poll::Ready(shrink.as_mut().poll(cx).is_pending())).await);
        // Cancelling a policy update leaves its smaller allowlist in force.
        drop(shrink);
        policy.extend_allowed([url.as_str()]);
        assert!(connect.await.is_err());
    }

    #[tokio::test]
    async fn cancelled_scope_restores_base_and_drops_temporary_connects() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed(["wss://private.example"]).await;
        let scope = policy.scope();
        policy.extend_allowed([url().as_str()]);
        let dropped = Arc::new(AtomicUsize::new(0));
        let socket = Socket(dropped.clone());
        let url = url();
        let mut connect = Box::pin(policy.connect(&url, || {
            Box::pin(async move {
                std::future::pending::<()>().await;
                Ok(socket)
            })
        }));
        assert!(
            connect
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        drop(scope);
        assert_eq!(
            lock(&policy.shared.state).allowed,
            HashSet::from([Url::parse("wss://private.example").unwrap()])
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(connect.await.is_err());
        assert!(lock(&policy.shared.state).in_flight.is_empty());
    }

    #[tokio::test]
    async fn committed_scope_keeps_changes_but_cancelled_scope_cannot_reopen_shutdown() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        let scope = policy.scope();
        policy.set_allowed([url().as_str()]).await;
        scope.commit();
        assert!(
            policy
                .connect(&url(), || Box::pin(async { Ok(()) }))
                .await
                .is_ok()
        );
        let scope = policy.scope();
        policy.shutdown().await;
        drop(scope);
        assert!(lock(&policy.shared.state).allowed.is_empty());
    }

    #[tokio::test]
    async fn shutdown_permanently_denies_growth_and_supports_ping_without_url_diagnostics() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        policy.shutdown().await;
        policy.extend_allowed([url().as_str()]);
        policy.set_allowed([url().as_str()]).await;
        assert!(lock(&policy.shared.state).allowed.is_empty());
        let transport = PolicyTransport::new(policy);
        assert!(transport.support_ping());
        assert_eq!(format!("{transport:?}"), "PolicyTransport");
        assert!(transport.connect(&url(), None).await.is_err());
    }
}
