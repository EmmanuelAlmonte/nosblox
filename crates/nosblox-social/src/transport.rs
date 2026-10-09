//! Connection admission and socket revocation independent of SDK retry workers.

use async_wsocket::Message;
use futures::{Sink, Stream};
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
use std::task::{Context, Poll, Waker};
use std::time::Duration;

type ConnectFuture<T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send>>;

#[derive(Clone)]
pub(crate) struct ConnectionPolicy {
    shared: Arc<SharedPolicy>,
}

struct SharedPolicy {
    state: Mutex<PolicyState>,
    timeout: Duration,
}

#[derive(Default)]
struct PolicyState {
    allowed: HashSet<Url>,
    in_flight: HashMap<Url, Vec<Arc<dyn PendingConnect>>>,
    sockets: HashMap<Url, Vec<Arc<dyn RevocableSocket>>>,
    closed: bool,
}

// The policy can drop a pending delegate even if its caller stops polling.
// Revocation cannot leave a live socket-opening future behind.
trait PendingConnect: Send + Sync {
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
    fn cancel(&self) {
        self.revoked.store(true, Ordering::SeqCst);
        let mut state = lock(&self.state);
        state.future = None;
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
}

trait RevocableSocket: Send + Sync {
    fn revoke(&self);
}

struct SocketHalf<T> {
    state: Mutex<SocketHalfState<T>>,
}

struct SocketHalfState<T> {
    inner: Option<T>,
    waker: Option<Waker>,
}

impl<T> SocketHalf<T> {
    fn new(inner: T) -> Self {
        Self {
            state: Mutex::new(SocketHalfState {
                inner: Some(inner),
                waker: None,
            }),
        }
    }
}

impl<T: Send> RevocableSocket for SocketHalf<T> {
    fn revoke(&self) {
        let mut state = lock(&self.state);
        // This drops the SDK's socket half now, without requiring another poll
        // or an asynchronous WebSocket close handshake with the revoked relay.
        state.inner = None;
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
}

impl PolicyState {
    /// Called only with the policy lock held. Revocation drops delegates and
    /// established socket halves here, even if their callers never poll again.
    fn replace_allowed(&mut self, allowed: HashSet<Url>) {
        self.allowed = if self.closed { HashSet::new() } else { allowed };
        self.in_flight.retain(|url, attempts| {
            if !self.allowed.contains(url) {
                for attempt in attempts.iter() {
                    attempt.cancel();
                }
                return false;
            }
            true
        });
        self.sockets.retain(|url, halves| {
            if !self.allowed.contains(url) {
                for half in halves.iter() {
                    half.revoke();
                }
                return false;
            }
            true
        });
    }
}

struct Registration {
    policy: ConnectionPolicy,
    url: Url,
    attempt: Arc<dyn PendingConnect>,
}

struct SocketRegistration {
    policy: ConnectionPolicy,
    url: Url,
    half: Arc<dyn RevocableSocket>,
}

impl Drop for SocketRegistration {
    fn drop(&mut self) {
        let mut state = lock(&self.policy.shared.state);
        self.half.revoke();
        if let Some(halves) = state.sockets.get_mut(&self.url) {
            halves.retain(|half| !Arc::ptr_eq(half, &self.half));
            if halves.is_empty() {
                state.sockets.remove(&self.url);
            }
        }
    }
}

struct PolicySink {
    half: Arc<SocketHalf<WebSocketSink>>,
    _registration: SocketRegistration,
}

impl PolicySink {
    fn poll(
        &self,
        cx: &mut Context<'_>,
        operation: impl FnOnce(&mut WebSocketSink, &mut Context<'_>) -> Poll<Result<(), Error>>,
    ) -> Poll<Result<(), Error>> {
        let mut state = lock(&self.half.state);
        state.waker = Some(cx.waker().clone());
        match state.inner.as_mut() {
            Some(inner) => operation(inner, cx),
            None => Poll::Ready(Err(refused())),
        }
    }
}

// Forward the SDK's Error explicitly, following its TransportSink pattern.
// Do not use sink_map_err: the SDK documents that adapter's panic risk.
impl Sink<Message> for PolicySink {
    type Error = Error;

    fn poll_ready(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        self.poll(cx, |inner, cx| inner.as_mut().poll_ready(cx))
    }

    fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), Error> {
        match lock(&self.half.state).inner.as_mut() {
            Some(inner) => inner.as_mut().start_send(item),
            None => Err(refused()),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        self.poll(cx, |inner, cx| inner.as_mut().poll_flush(cx))
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        self.poll(cx, |inner, cx| inner.as_mut().poll_close(cx))
    }
}

struct PolicyStream {
    half: Arc<SocketHalf<WebSocketStream>>,
    _registration: SocketRegistration,
}

impl Stream for PolicyStream {
    type Item = Result<Message, Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut state = lock(&self.half.state);
        state.waker = Some(cx.waker().clone());
        match state.inner.as_mut() {
            Some(inner) => inner.as_mut().poll_next(cx),
            None => Poll::Ready(None),
        }
    }
}

/// Restores admission if an operation fails or its future is cancelled. Normal
/// completion still removes pool entries through the service helpers.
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
        state.replace_allowed(previous);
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
    }
}

impl ConnectionPolicy {
    pub(crate) fn new(timeout: Duration) -> Self {
        Self {
            shared: Arc::new(SharedPolicy {
                state: Mutex::new(PolicyState::default()),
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
        lock(&self.shared.state).replace_allowed(allowed);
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
        let mut state = lock(&self.shared.state);
        state.closed = true;
        state.replace_allowed(HashSet::new());
    }

    // Generic output lets socket-free tests prove successful sockets are dropped.
    #[cfg(test)]
    async fn connect<T: Send + 'static>(
        &self,
        url: &Url,
        delegate: impl FnOnce() -> ConnectFuture<T>,
    ) -> Result<T, Error> {
        self.connect_with(url, delegate, |output, _| output).await
    }

    async fn connect_with<T: Send + 'static, U>(
        &self,
        url: &Url,
        delegate: impl FnOnce() -> ConnectFuture<T>,
        handoff: impl Fn(T, &mut PolicyState) -> U,
    ) -> Result<U, Error> {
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
            let mut policy = lock(&self.shared.state);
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
            if attempt.revoked.load(Ordering::SeqCst) || !policy.allowed.contains(url) {
                // Drop both halves of a late socket before allowing handoff.
                drop(result);
                Poll::Ready(Err(refused()))
            } else {
                // Register established halves before releasing the admission
                // lock. Revocation cannot race a successful socket handoff.
                Poll::Ready(result.map(|output| handoff(output, &mut policy)))
            }
        })
        .await
    }

    fn wrap_socket(
        &self,
        url: &Url,
        state: &mut PolicyState,
        (sink, stream): (WebSocketSink, WebSocketStream),
    ) -> (WebSocketSink, WebSocketStream) {
        let sink = Arc::new(SocketHalf::new(sink));
        let stream = Arc::new(SocketHalf::new(stream));
        let halves = state.sockets.entry(url.clone()).or_default();
        halves.push(sink.clone());
        halves.push(stream.clone());
        (
            Box::pin(PolicySink {
                half: sink.clone(),
                _registration: SocketRegistration {
                    policy: self.clone(),
                    url: url.clone(),
                    half: sink,
                },
            }),
            Box::pin(PolicyStream {
                half: stream.clone(),
                _registration: SocketRegistration {
                    policy: self.clone(),
                    url: url.clone(),
                    half: stream,
                },
            }),
        )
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
        Box::pin(self.policy.connect_with(
            url,
            move || {
                let url = url.clone();
                Box::pin(async move { DefaultWebsocketTransport.connect(&url, proxy).await })
            },
            |socket, state| self.policy.wrap_socket(url, state, socket),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr_sdk::error::ErrorKind;
    use std::sync::atomic::AtomicUsize;
    use std::task::Wake;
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

    #[derive(Default)]
    struct SocketObservation {
        sink_drops: AtomicUsize,
        stream_drops: AtomicUsize,
        sent: Mutex<Vec<Message>>,
    }

    struct MemorySink {
        observation: Arc<SocketObservation>,
        pending: bool,
    }

    impl Drop for MemorySink {
        fn drop(&mut self) {
            self.observation.sink_drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Sink<Message> for MemorySink {
        type Error = Error;

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
            if self.pending {
                Poll::Pending
            } else {
                Poll::Ready(Ok(()))
            }
        }

        fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), Error> {
            lock(&self.observation.sent).push(item);
            Ok(())
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
            Poll::Ready(Ok(()))
        }

        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Error>> {
            Poll::Ready(Ok(()))
        }
    }

    struct MemoryStream {
        observation: Arc<SocketObservation>,
        queued: Option<Message>,
    }

    impl Drop for MemoryStream {
        fn drop(&mut self) {
            self.observation.stream_drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Stream for MemoryStream {
        type Item = Result<Message, Error>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            match self.queued.take() {
                Some(message) => Poll::Ready(Some(Ok(message))),
                None => Poll::Pending,
            }
        }
    }

    async fn memory_socket(
        policy: &ConnectionPolicy,
        url: &Url,
        observation: &Arc<SocketObservation>,
        pending: bool,
    ) -> (WebSocketSink, WebSocketStream) {
        let sink: WebSocketSink = Box::pin(MemorySink {
            observation: observation.clone(),
            pending,
        });
        let stream: WebSocketStream = Box::pin(MemoryStream {
            observation: observation.clone(),
            queued: Some(Message::Text("queued before revocation".into())),
        });
        // The production handoff path, with only its socket-opening delegate
        // replaced. No wrapper polling is needed to register either half.
        policy
            .connect_with(
                url,
                || Box::pin(async { Ok((sink, stream)) }),
                |socket, state| policy.wrap_socket(url, state, socket),
            )
            .await
            .unwrap()
    }

    fn assert_dropped(observation: &SocketObservation, count: usize) {
        assert_eq!(observation.sink_drops.load(Ordering::SeqCst), count);
        assert_eq!(observation.stream_drops.load(Ordering::SeqCst), count);
    }

    fn assert_policy_error(error: Error) {
        assert_eq!(error.kind(), ErrorKind::Transport);
        assert_eq!(
            error.to_string(),
            "Relay connection refused by the current privacy policy."
        );
    }

    fn assert_revoked(socket: &mut (WebSocketSink, WebSocketStream)) {
        let (sink, stream) = socket;
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(
            stream.as_mut().poll_next(&mut cx),
            Poll::Ready(None)
        ));
        assert!(matches!(
            stream.as_mut().poll_next(&mut cx),
            Poll::Ready(None)
        ));
        let Poll::Ready(Err(error)) = sink.as_mut().poll_ready(&mut cx) else {
            panic!("A revoked sink must refuse readiness.");
        };
        assert_policy_error(error);
        assert_policy_error(
            sink.as_mut()
                .start_send(Message::Text("must never be sent".into()))
                .unwrap_err(),
        );
        for result in [
            sink.as_mut().poll_flush(&mut cx),
            sink.as_mut().poll_close(&mut cx),
        ] {
            let Poll::Ready(Err(error)) = result else {
                panic!("A revoked sink must refuse flush and close.");
            };
            assert_policy_error(error);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn narrowing_drops_only_removed_url_halves_before_return_and_revokes_wrappers() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        let public = url();
        let private = Url::parse("wss://private.example").unwrap();
        policy
            .set_allowed([public.as_str(), private.as_str()])
            .await;
        let removed = Arc::new(SocketObservation::default());
        let kept = Arc::new(SocketObservation::default());
        let mut first = memory_socket(&policy, &public, &removed, false).await;
        let mut second = memory_socket(&policy, &public, &removed, false).await;
        let mut retained = memory_socket(&policy, &private, &kept, false).await;
        assert_eq!(lock(&policy.shared.state).sockets[&public].len(), 4);
        let mut update = Box::pin(policy.set_allowed([private.as_str()]));
        assert!(
            update
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        );
        // These assertions precede every post-revocation wrapper poll or drop.
        assert_dropped(&removed, 2);
        assert_dropped(&kept, 0);
        assert_revoked(&mut first);
        assert_revoked(&mut second);
        assert!(lock(&removed.sent).is_empty());
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(
            retained.0.as_mut().poll_ready(&mut cx),
            Poll::Ready(Ok(()))
        ));
        retained
            .0
            .as_mut()
            .start_send(Message::Text("allowed".into()))
            .unwrap();
        assert!(matches!(
            retained.0.as_mut().poll_flush(&mut cx),
            Poll::Ready(Ok(()))
        ));
        assert!(matches!(
            retained.1.as_mut().poll_next(&mut cx),
            Poll::Ready(Some(Ok(Message::Text(_))))
        ));
        assert_eq!(*lock(&kept.sent), [Message::Text("allowed".into())]);
        // Reallowing a URL admits new sockets; it cannot revive revoked ones.
        policy.extend_allowed([public.as_str()]);
        assert_revoked(&mut first);
        drop((first, second, retained));
        assert_dropped(&removed, 2);
        assert_dropped(&kept, 1);
        assert!(lock(&policy.shared.state).sockets.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scope_restore_drops_temporary_socket_halves_before_drop_returns() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        let base = Url::parse("wss://private.example").unwrap();
        policy.set_allowed([base.as_str()]).await;
        let kept = Arc::new(SocketObservation::default());
        let retained = memory_socket(&policy, &base, &kept, false).await;
        let scope = policy.scope();
        policy.extend_allowed([url().as_str()]);
        let removed = Arc::new(SocketObservation::default());
        let mut socket = memory_socket(&policy, &url(), &removed, false).await;
        drop(scope);
        assert_dropped(&removed, 1);
        assert_dropped(&kept, 0);
        assert_revoked(&mut socket);
        assert_eq!(lock(&policy.shared.state).sockets.len(), 1);
        drop((socket, retained));
        assert!(lock(&policy.shared.state).sockets.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn shutdown_drops_every_socket_before_return_and_scope_cannot_revive_them() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        let private = Url::parse("wss://private.example").unwrap();
        policy.set_allowed([url().as_str(), private.as_str()]).await;
        let scope = policy.scope();
        let observation = Arc::new(SocketObservation::default());
        let mut public_socket = memory_socket(&policy, &url(), &observation, false).await;
        let mut private_socket = memory_socket(&policy, &private, &observation, false).await;
        let mut shutdown = Box::pin(policy.shutdown());
        assert!(
            shutdown
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        );
        assert_dropped(&observation, 2);
        assert!(lock(&policy.shared.state).sockets.is_empty());
        drop(scope);
        policy.extend_allowed([url().as_str()]);
        policy.set_allowed([private.as_str()]).await;
        assert_revoked(&mut public_socket);
        assert_revoked(&mut private_socket);
        assert!(lock(&policy.shared.state).allowed.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn wrapper_drop_deregisters_each_half_without_revoking_other_connections() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        let observation = Arc::new(SocketObservation::default());
        let (sink, stream) = memory_socket(&policy, &url(), &observation, false).await;
        let kept = Arc::new(SocketObservation::default());
        let mut retained = memory_socket(&policy, &url(), &kept, false).await;
        drop(sink);
        assert_eq!(observation.sink_drops.load(Ordering::SeqCst), 1);
        assert_eq!(observation.stream_drops.load(Ordering::SeqCst), 0);
        assert_eq!(lock(&policy.shared.state).sockets[&url()].len(), 3);
        drop(stream);
        assert_dropped(&observation, 1);
        assert_dropped(&kept, 0);
        assert_eq!(lock(&policy.shared.state).sockets[&url()].len(), 2);
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(
            retained.0.as_mut().poll_ready(&mut cx),
            Poll::Ready(Ok(()))
        ));
        assert!(matches!(
            retained.1.as_mut().poll_next(&mut cx),
            Poll::Ready(Some(Ok(_)))
        ));
        drop(retained);
        assert_dropped(&kept, 1);
        assert!(lock(&policy.shared.state).sockets.is_empty());
    }

    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn revocation_wakes_pending_sink_and_stream_without_repolling_them() {
        let policy = ConnectionPolicy::new(Duration::from_secs(1));
        policy.set_allowed([url().as_str()]).await;
        let observation = Arc::new(SocketObservation::default());
        let mut socket = memory_socket(&policy, &url(), &observation, true).await;
        let wake_count = Arc::new(WakeCount(AtomicUsize::new(0)));
        let waker = Waker::from(wake_count.clone());
        let mut cx = Context::from_waker(&waker);
        assert!(socket.0.as_mut().poll_ready(&mut cx).is_pending());
        assert!(matches!(
            socket.1.as_mut().poll_next(&mut cx),
            Poll::Ready(Some(Ok(_)))
        ));
        assert!(socket.1.as_mut().poll_next(&mut cx).is_pending());
        policy.set_allowed(std::iter::empty::<&str>()).await;
        assert_dropped(&observation, 1);
        assert_eq!(wake_count.0.load(Ordering::SeqCst), 2);
        assert_revoked(&mut socket);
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
    async fn revocation_cancels_started_delegate_before_socket_handoff() {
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
        assert!(poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx).is_ready())).await);
        assert!(!lock(&policy.shared.state).allowed.contains(&url()));
        let dropped = Arc::new(AtomicUsize::new(0));
        let socket = socket_tx.send(Socket(dropped.clone())).unwrap_err();
        drop(socket);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(worker.await.unwrap().is_err());
        assert!(lock(&policy.shared.state).in_flight.is_empty());
    }

    #[tokio::test]
    async fn cancelled_policy_change_drops_delegate_without_further_connect_polls() {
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
        let mut update = Box::pin(policy.set_allowed(std::iter::empty::<&str>()));
        assert!(
            update
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(!lock(&policy.shared.state).allowed.contains(&url));
        drop(update);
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
        assert!(poll_fn(|cx| Poll::Ready(update.as_mut().poll(cx).is_ready())).await);
        assert!(releases.remove(0).send(()).is_err());
        assert!(workers.remove(0).await.unwrap().is_err());
        assert!(releases.remove(0).send(()).is_err());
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
        assert!(poll_fn(|cx| Poll::Ready(shrink.as_mut().poll(cx).is_ready())).await);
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
