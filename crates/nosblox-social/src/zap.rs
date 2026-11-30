//! The zap tip flow: one session per open tip dialog
//! (docs/design/verification-and-tips.md 3.1, 3.2, 3.5, 3.7 to 3.9 and 3.12;
//! rows ZT3, ZT5, ZT6 and the backend part of ZT11).
//!
//! The steps, in the only order they are accepted:
//!
//! 1. `zap_open` reads each recipient's newest kind 0 from the player's read
//!    relays and resolves the Lightning address offline. It makes no HTTP
//!    request and no DNS lookup, and it never writes the profile cache.
//! 2. `zap_resolve`, after the player pressed Continue, makes the pay-request
//!    GETs. No provider is contacted before it.
//! 3. `zap_review` fixes total, comment and mode and computes every share.
//! 4. `zap_prepare`, one recipient at a time in index order, builds and signs
//!    the zap request, calls the provider and checks the invoice. An invoice
//!    that fails a check is never returned.
//! 5. `zap_status` reports the receipt watch; `zap_close` stops everything.
//!
//! nosblox does not pay and never learns whether the player paid. Nothing
//! here is worded as a payment result.
//!
//! Locks. The session lives in a plain mutex that is never held across an
//! await. The service state lock is taken only to copy what a step needs and
//! is released before any provider request or signer wait. Each step checks
//! the session again after its network part, so a session that was closed,
//! replaced or expired meanwhile shows nothing. Ending a session never waits
//! for a step. Shutdown waits only for a history write that is in progress,
//! and nothing is written to history after it.

use crate::service::SocialService;
use crate::signal::new_id;
use crate::snapshot::profile_from_metadata;
use crate::transport::{ConnectionPolicy, PolicyTransport, TransportLimits};
use crate::zap_history::{ZapHistoryEntry, ZapHistoryStore, ZapTargetKind};
use crate::zap_http::ZapClient;
use crate::zap_invoice::{CheckedInvoice, InvoiceBinding, QrMatrix};
use crate::zap_lnurl::{PayAddress, PayRequest, select_tip_profile};
use crate::zap_receipt::{ReceiptExpectation, ReceiptWatch, WatchStep, ZapState};
use crate::zap_request::{ZapMode, ZapRequestParts, anonymous_zap_request, check_comment};
use crate::zap_split::{MAX_TIP_RECIPIENTS, MAX_WEIGHT, MIN_WEIGHT, check_total, review_split};
use crate::{ErrorCode, Result, SocialError, npub};
use futures::StreamExt;
use nostr::event::Event;
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::message::{RelayMessage, SubscriptionId};
use nostr_sdk::client::Client;
use nostr_sdk::relay::{RelayNotification, RelayStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinSet;

/// The fixed word for the invoice network this build's tips use (3.15). The
/// desktop backend reports it (`zap_network`) so the window can label a lab
/// build.
pub use crate::zap_http::build_network_name;

/// A session ends this long after it opened, and after each invoice shown.
pub const ZAP_SESSION_SECS: u64 = 15 * 60;
/// `zap_prepare` calls per recipient per session, failed ones included.
pub const MAX_PREPARES_PER_RECIPIENT: u8 = 3;
/// `zap_resolve` calls that contact providers, per session.
pub const MAX_RESOLVE_ATTEMPTS: u8 = 3;
/// How often a watch looks at the clock when no relay has anything to say.
const WATCH_TICK: Duration = Duration::from_millis(250);
/// Relay messages one watch connection reads: a receipt filter is answered
/// with a handful of events, and events with a bad signature never reach the
/// per-relay cap, so the socket itself is bounded too.
const WATCH_MESSAGES_PER_SECOND: u32 = 20;
const WATCH_MESSAGE_BURST: u32 = 100;

// ---- What the window sends and receives ------------------------------------

/// A manifest role of a package tip recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TipRole {
    Author,
    Porter,
    Upstream,
    Component,
}

/// One entry of a package's `tipRecipients`, already read by the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipRecipient {
    pub pubkey: PublicKey,
    /// 1 to 10,000.
    pub weight: u64,
    pub role: TipRole,
}

/// Who a tip is for. The window never supplies a URL, a share or a relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZapTarget {
    /// A contact in the follow list.
    Contact { pubkey: PublicKey },
    /// A package's recipients, in manifest order (1 to 8, no repeated key).
    Package { recipients: Vec<TipRecipient> },
}

/// One recipient as `zap_open` returns it. `name`, `address` and
/// `provider_domain` are remote text: the window treats them as untrusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapRecipientInfo {
    /// 64 lower-case hex characters.
    pub pubkey: String,
    pub npub: String,
    /// From the kind 0 used for this tip, cleaned and cut to the name limit.
    pub name: Option<String>,
    /// `None` for a contact.
    pub role: Option<TipRole>,
    /// 1 for a contact.
    pub weight: u64,
    pub address: String,
    pub provider_domain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapOpened {
    pub session_id: String,
    pub recipients: Vec<ZapRecipientInfo>,
}

/// One recipient after the pay request, in `zap_open` order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapRecipientRange {
    pub can_zap: bool,
    pub min_sat: u64,
    pub max_sat: u64,
    /// The longest comment, in characters, a private tip may carry here.
    pub comment_max: usize,
    /// Shown before Confirm when it differs from the provider domain.
    pub callback_domain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapResolved {
    pub recipients: Vec<ZapRecipientRange>,
    /// The modes on offer, in the order public, anonymous, private.
    pub modes: Vec<ZapMode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapShare {
    pub recipient_index: usize,
    pub amount_sat: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapReview {
    /// One share for every recipient, in recipient order.
    pub shares: Vec<ZapShare>,
}

/// An invoice that passed every check, for display and copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapInvoice {
    pub zap_id: String,
    pub amount_sat: u64,
    /// Lower case.
    pub invoice: String,
    /// `None` when the invoice does not fit a QR code.
    pub qr: Option<QrMatrix>,
    /// Unix seconds.
    pub expires_at: u64,
    /// False for a private tip: only the player's wallet shows the result.
    pub receipt_expected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZapStatus {
    pub state: ZapState,
}

/// What a step copies out of the service state, under its lock, before any
/// network. Built by `SocialService::zap_view`.
pub(crate) struct ZapView {
    pub(crate) can_sign: bool,
    /// The relays a kind 0 is read from (private relays only in private-only
    /// mode). Never used to name a relay in a zap request.
    pub(crate) read_urls: BTreeSet<String>,
    /// `relays` of a public zap now, or the refusal for that mode.
    pub(crate) public_relays: Result<Vec<String>>,
    /// `relays` of an anonymous zap now, or the refusal for that mode.
    pub(crate) anonymous_relays: Result<Vec<String>>,
    /// Per asked recipient: is it in the follow list.
    pub(crate) followed: Vec<bool>,
    /// Per asked recipient: `created_at` of its cached profile, if any.
    pub(crate) floors: Vec<Option<u64>>,
}

// ---- Fixed refusals --------------------------------------------------------

fn expired() -> SocialError {
    SocialError::new(
        ErrorCode::ZapSessionExpired,
        "This tip is no longer open. Start it again.",
    )
}

fn target_refused() -> SocialError {
    SocialError::new(
        ErrorCode::ZapTargetRefused,
        "Only people you follow can be tipped.",
    )
}

fn recipients_invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ZapRecipientsInvalid,
        "This package's tip recipients are not valid, so it cannot be tipped.",
    )
}

/// The first digits of the message are the zero-based recipient index: the
/// window reads only that number.
fn recipient_unavailable(index: usize) -> SocialError {
    SocialError::new(
        ErrorCode::ZapRecipientUnavailable,
        format!("Recipient {index} cannot receive a tip right now, so nothing was started."),
    )
}

fn not_resolved() -> SocialError {
    SocialError::new(
        ErrorCode::ZapNotResolved,
        "This step comes after Continue. Start the tip again.",
    )
}

fn not_reviewed() -> SocialError {
    SocialError::new(
        ErrorCode::ZapNotReviewed,
        "This step comes after the review, one recipient at a time. Start the tip again.",
    )
}

fn review_fixed() -> SocialError {
    SocialError::new(
        ErrorCode::ZapNotReviewed,
        "The amount, comment and mode no longer change once an invoice was asked for. Start the tip again.",
    )
}

fn mode_unavailable() -> SocialError {
    SocialError::new(
        ErrorCode::ZapModeUnavailable,
        "That kind of tip is not offered here. Choose another.",
    )
}

fn prepare_limit() -> SocialError {
    SocialError::new(
        ErrorCode::ZapPrepareLimit,
        "nosblox asked this Lightning provider for an invoice 3 times. Start the tip again.",
    )
}

fn invoice_expired() -> SocialError {
    SocialError::new(ErrorCode::ZapInvoiceExpired, "This invoice has expired.")
}

fn internal() -> SocialError {
    SocialError::new(ErrorCode::Internal, "The tip could not be prepared.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

// ---- Modes -----------------------------------------------------------------

/// Why `mode` is not on offer, or `None` when it is. Private-only mode gives
/// `ZAP_PRIVATE_ONLY`, an empty `relays` list `ZAP_NO_RELAYS`, and anything
/// else (a provider without zap support, an identity that cannot sign)
/// `ZAP_MODE_UNAVAILABLE`. A private tip is always on offer.
fn mode_refusal(mode: ZapMode, view: &ZapView, every_provider_zaps: bool) -> Option<SocialError> {
    let relays = match mode {
        ZapMode::Private => return None,
        ZapMode::Public => &view.public_relays,
        ZapMode::Anonymous => &view.anonymous_relays,
    };
    if let Err(error) = relays {
        return Some(error.clone());
    }
    if !every_provider_zaps || (mode == ZapMode::Public && !view.can_sign) {
        return Some(mode_unavailable());
    }
    None
}

fn offered_modes(view: &ZapView, every_provider_zaps: bool) -> Vec<ZapMode> {
    [ZapMode::Public, ZapMode::Anonymous, ZapMode::Private]
        .into_iter()
        .filter(|mode| mode_refusal(*mode, view, every_provider_zaps).is_none())
        .collect()
}

// ---- Session ---------------------------------------------------------------

struct SessionRecipient {
    pubkey: PublicKey,
    weight: u64,
    address: PayAddress,
    /// `Some` once `zap_resolve` succeeded.
    pay: Option<PayRequest>,
    prepares: u8,
}

struct Review {
    comment: String,
    mode: ZapMode,
    /// Whole sats, one per recipient.
    shares: Vec<u64>,
}

/// One invoice that was shown.
struct Zap {
    id: String,
    invoice: CheckedInvoice,
    /// `None` for a private tip.
    watch: Option<Arc<ZapWatch>>,
}

impl Zap {
    fn state(&self, now: u64) -> ZapState {
        match &self.watch {
            Some(watch) => lock(&watch.book).state(now),
            None => ZapState::NoReceiptExpected,
        }
    }
}

struct Session {
    id: String,
    /// The identity that opened it. Every step compares it again.
    owner: PublicKey,
    target_kind: ZapTargetKind,
    recipients: Vec<SessionRecipient>,
    /// Unix seconds.
    expires_at: u64,
    /// Serialises the network steps of this one session. Ending the session
    /// never takes it.
    step: Arc<tokio::sync::Mutex<()>>,
    resolve_attempts: u8,
    resolved: bool,
    review: Option<Review>,
    /// Set by the first `zap_prepare`: the review is fixed from then on.
    prepare_started: bool,
    /// In recipient order: `zaps[i]` is recipient `i`'s invoice.
    zaps: Vec<Zap>,
}

impl Session {
    fn every_provider_zaps(&self) -> bool {
        self.recipients
            .iter()
            .all(|recipient| recipient.pay.as_ref().is_some_and(PayRequest::can_zap))
    }

    fn resolved_view(&self, view: &ZapView) -> Result<ZapResolved> {
        let recipients = self
            .recipients
            .iter()
            .map(|recipient| {
                let pay = recipient.pay.as_ref().ok_or_else(not_resolved)?;
                Ok(ZapRecipientRange {
                    can_zap: pay.can_zap(),
                    min_sat: pay.min_sat,
                    max_sat: pay.max_sat,
                    comment_max: pay.comment_max(),
                    callback_domain: pay.callback_domain().to_owned(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(ZapResolved {
            recipients,
            modes: offered_modes(view, self.every_provider_zaps()),
        })
    }

    /// Stops every watch of this session and writes each one's last state.
    async fn end(self, shared: &Shared) {
        for zap in &self.zaps {
            if let Some(watch) = &zap.watch {
                watch.end(shared, true).await;
            }
        }
    }
}

/// What `zap_prepare` copies out of the session before its network part.
struct PrepareInput {
    target_kind: ZapTargetKind,
    recipient: PublicKey,
    address: PayAddress,
    pay: PayRequest,
    amount_sat: u64,
    comment: String,
    mode: ZapMode,
}

#[derive(Default)]
struct FlowState {
    /// The service was shut down: nothing opens again.
    closed: bool,
    /// One open session at a time.
    session: Option<Session>,
    /// How many opens have begun. An open keeps the number it began with as
    /// its ticket, and only the newest ticket may install a session.
    opens: u64,
}

struct Shared {
    client: ZapClient,
    history: ZapHistoryStore,
    /// The store has no lock of its own: every read-modify-write holds this.
    /// The value turns true at the end of `shutdown`. Nothing is written
    /// after that: the identity's files, this history included, may be
    /// removed as soon as the service has shut down. Taken before the state
    /// mutex where both are needed, never after it.
    history_lock: Mutex<bool>,
    /// Bound on each watch relay's connect and subscribe.
    relay_timeout: Duration,
    state: Mutex<FlowState>,
}

impl Shared {
    /// One history entry for an invoice that is about to be shown. Refused
    /// once the service is shutting down: an invoice that cannot be recorded
    /// is not shown, and nothing is written after shutdown.
    fn record(&self, owner: &PublicKey, entry: ZapHistoryEntry) -> Result<()> {
        let history_closed = lock(&self.history_lock);
        if *history_closed || lock(&self.state).closed {
            return Err(expired());
        }
        self.history.record(owner, entry)
    }

    /// The last state of one watch, written to history once, by whoever ends
    /// the watch first (`ended` is that watch's mark), and never after
    /// shutdown. The mark is set under the history lock, so whoever comes
    /// second waits until the first one's write is done.
    fn write_last_state(
        &self,
        ended: &AtomicBool,
        owner: &PublicKey,
        payment_hash: &str,
        state: ZapState,
        write_history: bool,
    ) {
        let history_closed = lock(&self.history_lock);
        let first = !ended.swap(true, Ordering::SeqCst);
        if first && write_history && !*history_closed {
            // Best effort: there is no caller left to tell.
            let _ = self.history.set_state(owner, payment_hash, state);
        }
    }
}

/// The tip sessions of one service.
pub(crate) struct ZapFlow {
    shared: Arc<Shared>,
}

/// Under the state mutex: takes out a session that has expired or belongs to
/// another identity. The caller ends it after releasing the mutex.
fn reap(state: &mut FlowState, owner: &PublicKey, now: u64) -> Option<Session> {
    let dead = state
        .session
        .as_ref()
        .is_some_and(|session| session.owner != *owner || now >= session.expires_at);
    if dead { state.session.take() } else { None }
}

impl ZapFlow {
    /// Creates no file and opens no connection.
    pub(crate) fn new(client: ZapClient, data_dir: &Path, relay_timeout: Duration) -> Self {
        Self {
            shared: Arc::new(Shared {
                client,
                history: ZapHistoryStore::new(data_dir),
                history_lock: Mutex::new(false),
                relay_timeout,
                state: Mutex::new(FlowState::default()),
            }),
        }
    }

    fn now(&self) -> u64 {
        self.shared.client.now()
    }

    /// Runs `f` on the live session, whatever its id. A session that expired
    /// or belongs to another identity is ended first, and then there is none.
    async fn with_current<T>(
        &self,
        owner: &PublicKey,
        f: impl FnOnce(&mut Session, u64) -> Result<T>,
    ) -> Result<T> {
        let now = self.now();
        let (result, dead) = {
            let mut state = lock(&self.shared.state);
            let dead = reap(&mut state, owner, now);
            let closed = state.closed;
            let result = match state.session.as_mut() {
                Some(session) if !closed => f(session, now),
                _ => Err(expired()),
            };
            (result, dead)
        };
        if let Some(dead) = dead {
            dead.end(&self.shared).await;
        }
        result
    }

    /// Runs `f` on the live session named `session_id`; `ZAP_SESSION_EXPIRED`
    /// when there is none.
    async fn with_session<T>(
        &self,
        session_id: &str,
        owner: &PublicKey,
        f: impl FnOnce(&mut Session, u64) -> Result<T>,
    ) -> Result<T> {
        self.with_current(owner, |session, now| {
            if session.id == session_id {
                f(session, now)
            } else {
                Err(expired())
            }
        })
        .await
    }

    /// Ends the open session, if any: its watches stop and their last state
    /// is written. Never waits for a step that is in flight; that step finds
    /// the session gone when it checks again.
    pub(crate) async fn end_session(&self) {
        let session = lock(&self.shared.state).session.take();
        if let Some(session) = session {
            session.end(&self.shared).await;
        }
    }

    /// Begins an open. The earlier session ends now, whatever becomes of
    /// this open, and the ticket returned is the newest: an open that began
    /// earlier and is still reading relays can no longer install its session.
    async fn begin_open(&self) -> Result<u64> {
        let (ticket, previous) = {
            let mut state = lock(&self.shared.state);
            if state.closed {
                return Err(expired());
            }
            state.opens = state.opens.wrapping_add(1);
            (state.opens, state.session.take())
        };
        if let Some(previous) = previous {
            previous.end(&self.shared).await;
        }
        Ok(ticket)
    }

    /// The service is shutting down: ends the session and refuses new ones.
    /// When it returns, the last state of every watch is written, no history
    /// write is in progress and none starts later.
    pub(crate) async fn shutdown(&self) {
        let session = {
            let mut state = lock(&self.shared.state);
            state.closed = true;
            state.session.take()
        };
        if let Some(session) = session {
            session.end(&self.shared).await;
        }
        // Taking the lock waits for a write in progress.
        *lock(&self.shared.history_lock) = true;
    }

    fn record(&self, owner: &PublicKey, entry: ZapHistoryEntry) -> Result<()> {
        self.shared.record(owner, entry)
    }

    fn history(&self, owner: &PublicKey) -> Result<Vec<ZapHistoryEntry>> {
        let _serialised = lock(&self.shared.history_lock);
        self.shared.history.load(owner)
    }
}

impl Drop for ZapFlow {
    /// A service dropped without `shutdown`: each watch is marked closed, so
    /// its own task stops it and writes its last state within one tick.
    fn drop(&mut self) {
        let mut state = lock(&self.shared.state);
        state.closed = true;
        if let Some(session) = state.session.take() {
            for zap in &session.zaps {
                if let Some(watch) = &zap.watch {
                    watch.close();
                }
            }
        }
    }
}

// ---- Receipt watch ---------------------------------------------------------

/// One receipt watch: the bookkeeping, and the relay client it runs on.
///
/// The client is built for this watch alone, without keys: it has no signer
/// and no authenticator, and its connection policy has no relay marked as
/// answerable, so it never answers NIP-42 AUTH. A relay that demands sign-in
/// simply leaves the watch. Its only filter names the provider's key and the
/// recipient, never the owner. It may connect only to the relays named in
/// the zap request, and it is shut down when the watch ends.
struct ZapWatch {
    book: Mutex<ReceiptWatch>,
    filter: Filter,
    relays: Vec<String>,
    owner: PublicKey,
    payment_hash: String,
    policy: ConnectionPolicy,
    client: Client,
    changed: Notify,
    /// Set by whoever ends the watch first; only that one writes history.
    ended: AtomicBool,
    /// The receipt client's relay logger (docs/design/diagnostics.md 4.2).
    logger: crate::diag::Logger,
}

impl ZapWatch {
    /// No connection is made here.
    fn new(
        expectation: ReceiptExpectation,
        relays: &[String],
        owner: PublicKey,
        payment_hash: &str,
        now: u64,
        timeout: Duration,
    ) -> Arc<Self> {
        let policy = ConnectionPolicy::new(timeout).labelled("zap");
        let client = Client::builder()
            .websocket_transport(
                PolicyTransport::new(policy.clone(), TransportLimits::Social)
                    .with_incoming_rate_limit(WATCH_MESSAGES_PER_SECOND, WATCH_MESSAGE_BURST),
            )
            .monitor(crate::diag::monitor())
            .build();
        let logger = crate::diag::Logger::start(&client, "zap");
        Arc::new(Self {
            filter: expectation.filter(),
            book: Mutex::new(ReceiptWatch::new(expectation, relays, now)),
            relays: relays.to_vec(),
            owner,
            payment_hash: payment_hash.to_owned(),
            policy,
            client,
            changed: Notify::new(),
            ended: AtomicBool::new(false),
            logger,
        })
    }

    fn is_running(&self, now: u64) -> bool {
        lock(&self.book).is_running(now)
    }

    /// One event a relay delivered for this watch's subscription.
    fn offer(&self, relay: &str, event: &Event, now: u64) -> WatchStep {
        let step = {
            let mut book = lock(&self.book);
            if !book.is_running(now) {
                return WatchStep::Ignored;
            }
            book.offer(relay, event)
        };
        if step != WatchStep::Ignored {
            self.changed.notify_one();
        }
        step
    }

    fn relay_left(&self, relay: &str) {
        lock(&self.book).relay_left(relay);
        self.changed.notify_one();
    }

    /// Marks the watch closed. Its task does the rest.
    fn close(&self) {
        lock(&self.book).close();
        self.changed.notify_one();
    }

    /// Ends the watch: marks it closed, writes its last state to history
    /// (once, by whoever gets here first), then closes every connection the
    /// way the service does on shutdown.
    async fn end(&self, shared: &Shared, write_history: bool) {
        let state = {
            let mut book = lock(&self.book);
            book.close();
            book.state(shared.client.now())
        };
        shared.write_last_state(
            &self.ended,
            &self.owner,
            &self.payment_hash,
            state,
            write_history,
        );
        self.changed.notify_one();
        self.policy.shutdown().await;
        self.client.shutdown().await;
        self.logger.finish().await;
    }
}

/// The task of one watch. It ends at the first valid receipt, at the invoice
/// expiry, after 10 minutes, when no relay is left or when the watch is
/// closed. It holds no lock of the service.
async fn run_watch(shared: Arc<Shared>, watch: Arc<ZapWatch>) {
    watch.policy.set_allowed(&watch.relays).await;
    let mut relays = JoinSet::new();
    for url in &watch.relays {
        relays.spawn(watch_relay(shared.clone(), watch.clone(), url.clone()));
    }
    while watch.is_running(shared.client.now()) {
        let _ = tokio::time::timeout(WATCH_TICK, watch.changed.notified()).await;
    }
    relays.shutdown().await;
    watch.end(&shared, true).await;
}

/// One relay of one watch, on its own stream. When it stops for any reason
/// the relay leaves the watch and its connection is dropped; the other
/// relays continue.
async fn watch_relay(shared: Arc<Shared>, watch: Arc<ZapWatch>, url: String) {
    follow_relay(&shared, &watch, &url).await;
    watch.relay_left(&url);
    let _ = watch.client.remove_relay(url.as_str()).force().await;
}

async fn follow_relay(shared: &Shared, watch: &ZapWatch, url: &str) {
    let timeout = shared.relay_timeout;
    let added = watch
        .client
        .add_relay(url)
        .connect_timeout(timeout)
        .reconnect(false)
        .await;
    if added.is_err() {
        return;
    }
    let Ok(Some(relay)) = watch.client.relay(url).await else {
        return;
    };
    let id = SubscriptionId::generate();
    // Taken before the REQ is sent, so nothing the relay answers is missed.
    let mut notifications = relay.notifications();
    let subscribed = tokio::time::timeout(timeout, async {
        relay.try_connect().timeout(timeout).await.ok()?;
        relay
            .subscribe(watch.filter.clone())
            .with_id(id.clone())
            .await
            .ok()
    })
    .await;
    if !matches!(subscribed, Ok(Some(_))) {
        return;
    }
    while let Some(notification) = notifications.next().await {
        match notification {
            // `Message` includes replays and events that do not match the
            // filter; both count against this relay.
            RelayNotification::Message { message } => match message.as_ref() {
                RelayMessage::Event {
                    subscription_id,
                    event,
                } if subscription_id.as_ref() == &id => {
                    match watch.offer(url, event.as_ref(), shared.client.now()) {
                        WatchStep::Ignored => {}
                        WatchStep::RelayLeft | WatchStep::ReceiptSeen => return,
                    }
                }
                // Any CLOSED ends this relay's part, a demand for sign-in
                // included: it gets no answer.
                RelayMessage::Closed {
                    subscription_id, ..
                } if subscription_id.as_ref() == &id => return,
                _ => {}
            },
            RelayNotification::RelayStatus {
                status:
                    RelayStatus::Disconnected
                    | RelayStatus::Terminated
                    | RelayStatus::Banned
                    | RelayStatus::Sleeping
                    | RelayStatus::Shutdown,
            } => return,
            _ => {}
        }
    }
}

// ---- The steps -------------------------------------------------------------

/// One recipient of a target: public key, weight, and role for a package.
type Wanted = (PublicKey, u64, Option<TipRole>);

/// The recipients of a target, checked: public key (a point on the curve),
/// weight and role each.
fn target_recipients(target: &ZapTarget) -> Result<(ZapTargetKind, Vec<Wanted>)> {
    match target {
        ZapTarget::Contact { pubkey } => {
            if pubkey.xonly().is_err() {
                return Err(target_refused());
            }
            Ok((ZapTargetKind::Contact, vec![(*pubkey, 1, None)]))
        }
        ZapTarget::Package { recipients } => {
            if recipients.is_empty() {
                return Err(SocialError::new(
                    ErrorCode::ZapNoRecipients,
                    "This package lists no one to tip.",
                ));
            }
            let mut seen = BTreeSet::new();
            let valid = recipients.len() <= MAX_TIP_RECIPIENTS
                && recipients.iter().all(|recipient| {
                    (MIN_WEIGHT..=MAX_WEIGHT).contains(&recipient.weight)
                        && recipient.pubkey.xonly().is_ok()
                        && seen.insert(recipient.pubkey)
                });
            if !valid {
                return Err(recipients_invalid());
            }
            Ok((
                ZapTargetKind::Package,
                recipients
                    .iter()
                    .map(|recipient| (recipient.pubkey, recipient.weight, Some(recipient.role)))
                    .collect(),
            ))
        }
    }
}

impl SocialService {
    /// Opens a tip. Reads each recipient's newest kind 0 from the player's
    /// read relays, on demand, and resolves its Lightning address offline.
    /// It makes no HTTP request and no DNS lookup, and the profile cache is
    /// only read. A second open ends the first session. Of two opens that
    /// overlap, the one that began later is the live one: the older open
    /// installs nothing and returns `ZAP_SESSION_EXPIRED`.
    ///
    /// `ZAP_TARGET_REFUSED`: a contact that is not in the follow list.
    /// `ZAP_NO_RECIPIENTS`, `ZAP_RECIPIENTS_INVALID`: a package list that
    /// fails the tip-side rules. For a contact, the address refusals of the
    /// tip profile (`ZAP_NO_ADDRESS`, `ZAP_PROFILE_STALE`,
    /// `ZAP_ADDRESS_INVALID`, `ZAP_HOST_REFUSED`); for a package, any of them
    /// refuses the whole tip with `ZAP_RECIPIENT_UNAVAILABLE`.
    pub async fn zap_open(&self, target: ZapTarget) -> Result<ZapOpened> {
        let flow = &self.zap;
        let owner = self.zap_owner();
        // The earlier session ends now, whatever becomes of this one.
        let ticket = flow.begin_open().await?;
        let (target_kind, wanted) = target_recipients(&target)?;
        let keys: Vec<PublicKey> = wanted.iter().map(|(key, _, _)| *key).collect();
        let view = self.zap_view(&keys).await;
        if target_kind == ZapTargetKind::Contact && view.followed.first() != Some(&true) {
            return Err(target_refused());
        }
        // Only relays that completed the request are in `events`. With none,
        // no profile is found and no address is offered.
        let events = self.zap_profiles(view.read_urls, &keys).await;
        let mut recipients = Vec::with_capacity(wanted.len());
        let mut infos = Vec::with_capacity(wanted.len());
        for (index, (pubkey, weight, role)) in wanted.into_iter().enumerate() {
            let floor = view.floors.get(index).copied().flatten();
            let profile =
                select_tip_profile(&pubkey, &events, floor).map_err(|error| match target_kind {
                    ZapTargetKind::Contact => error,
                    ZapTargetKind::Package => recipient_unavailable(index),
                })?;
            let name = profile_from_metadata(&profile.event)
                .and_then(|shown| shown.display_name.or(shown.name));
            infos.push(ZapRecipientInfo {
                pubkey: pubkey.to_hex(),
                npub: npub(&pubkey),
                name,
                role,
                weight,
                address: profile.address.address.clone(),
                provider_domain: profile.address.provider_domain.clone(),
            });
            recipients.push(SessionRecipient {
                pubkey,
                weight,
                address: profile.address,
                pay: None,
                prepares: 0,
            });
        }
        let session = Session {
            id: new_id(),
            owner,
            target_kind,
            recipients,
            expires_at: flow.now().saturating_add(ZAP_SESSION_SECS),
            step: Arc::new(tokio::sync::Mutex::new(())),
            resolve_attempts: 0,
            resolved: false,
            review: None,
            prepare_started: false,
            zaps: Vec::new(),
        };
        let session_id = session.id.clone();
        let previous = {
            let mut state = lock(&flow.shared.state);
            // A newer open began while this one read the relays: this one
            // loses, and the newer open's session is left alone.
            if state.closed || state.opens != ticket {
                return Err(expired());
            }
            state.session.replace(session)
        };
        // One session only.
        if let Some(previous) = previous {
            previous.end(&flow.shared).await;
        }
        Ok(ZapOpened {
            session_id,
            recipients: infos,
        })
    }

    /// After the player pressed Continue: makes the pay-request GETs, the
    /// first contact with any Lightning provider. A session that is already
    /// resolved returns its ranges again without contacting anyone.
    ///
    /// A contact's refused pay request returns its own code; a package's
    /// refuses the whole tip with `ZAP_RECIPIENT_UNAVAILABLE`. The session
    /// stays unresolved and may be resolved again, at most
    /// `MAX_RESOLVE_ATTEMPTS` times; one more ends it (`ZAP_SESSION_EXPIRED`).
    pub async fn zap_resolve(&self, session_id: &str) -> Result<ZapResolved> {
        let flow = &self.zap;
        let owner = self.zap_owner();
        let step = flow
            .with_session(session_id, &owner, |session, _| Ok(session.step.clone()))
            .await?;
        let _step = step.lock().await;
        // `None`: already resolved.
        let plan = flow
            .with_session(session_id, &owner, |session, _| {
                if session.resolved {
                    return Ok(None);
                }
                if session.resolve_attempts >= MAX_RESOLVE_ATTEMPTS {
                    // Ended below.
                    session.expires_at = 0;
                    return Err(expired());
                }
                session.resolve_attempts += 1;
                let addresses: Vec<PayAddress> = session
                    .recipients
                    .iter()
                    .map(|recipient| recipient.address.clone())
                    .collect();
                Ok(Some((session.target_kind, addresses)))
            })
            .await;
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                // Takes out a session that was just marked as over.
                let _ = flow.with_current(&owner, |_, _| Ok(())).await;
                return Err(error);
            }
        };
        if let Some((target_kind, addresses)) = plan {
            let client = flow.shared.client.clone();
            let replies = futures::future::join_all(
                addresses.iter().map(|address| client.pay_request(address)),
            )
            .await;
            let mut pays = Vec::with_capacity(replies.len());
            for (index, reply) in replies.into_iter().enumerate() {
                pays.push(reply.map_err(|error| match target_kind {
                    ZapTargetKind::Contact => error,
                    ZapTargetKind::Package => recipient_unavailable(index),
                })?);
            }
            flow.with_session(session_id, &owner, |session, _| {
                if pays.len() != session.recipients.len() {
                    return Err(internal());
                }
                for (recipient, pay) in session.recipients.iter_mut().zip(pays) {
                    recipient.pay = Some(pay);
                }
                session.resolved = true;
                Ok(())
            })
            .await?;
        }
        let view = self.zap_view(&[]).await;
        flow.with_session(session_id, &owner, |session, _| {
            session.resolved_view(&view)
        })
        .await
    }

    /// Fixes total, comment and mode for the session and returns each
    /// recipient's share. No network. It may be called again until the first
    /// `zap_prepare`.
    ///
    /// `ZAP_NOT_RESOLVED` before a successful resolve. `ZAP_AMOUNT_RANGE`: a
    /// total outside 1 to 1,000,000, or a one-recipient share outside its
    /// range. `ZAP_SPLIT_INVALID`: a split share below 1 sat or outside its
    /// recipient's range. `ZAP_PRIVATE_ONLY`, `ZAP_NO_RELAYS`,
    /// `ZAP_MODE_UNAVAILABLE`: a mode that is not on offer.
    /// `ZAP_COMMENT_TOO_LONG`: over 280 characters, or over a provider's
    /// limit for a private tip.
    pub async fn zap_review(
        &self,
        session_id: &str,
        total_sat: u64,
        comment: &str,
        mode: ZapMode,
    ) -> Result<ZapReview> {
        let owner = self.zap_owner();
        let view = self.zap_view(&[]).await;
        self.zap
            .with_session(session_id, &owner, |session, _| {
                if !session.resolved {
                    return Err(not_resolved());
                }
                if session.prepare_started {
                    return Err(review_fixed());
                }
                check_total(total_sat)?;
                if let Some(refusal) = mode_refusal(mode, &view, session.every_provider_zaps()) {
                    return Err(refusal);
                }
                let mut comment_max = usize::MAX;
                let mut split = Vec::with_capacity(session.recipients.len());
                for recipient in &session.recipients {
                    let pay = recipient.pay.as_ref().ok_or_else(not_resolved)?;
                    comment_max = comment_max.min(pay.comment_max());
                    split.push((recipient.weight, (pay.min_sat, pay.max_sat)));
                }
                check_comment(comment, mode, comment_max)?;
                let shares = review_split(total_sat, &split)?;
                let review = ZapReview {
                    shares: shares
                        .iter()
                        .enumerate()
                        .map(|(recipient_index, amount_sat)| ZapShare {
                            recipient_index,
                            amount_sat: *amount_sat,
                        })
                        .collect(),
                };
                session.review = Some(Review {
                    comment: comment.to_owned(),
                    mode,
                    shares,
                });
                Ok(review)
            })
            .await
    }

    /// One recipient's invoice, in index order, from the reviewed values
    /// only: the window cannot change an amount, a mode or a comment here.
    /// Builds and signs the zap request (a public zap through the identity's
    /// signer, an anonymous zap with a one-time key, a private tip without
    /// one), calls the provider's callback and checks the invoice. For zap
    /// modes the receipt watch starts before the invoice is returned. One
    /// history entry is written per invoice shown.
    ///
    /// `ZAP_NOT_RESOLVED`, `ZAP_NOT_REVIEWED` (also out of index order) and
    /// `ZAP_PREPARE_LIMIT` make no connection and sign nothing.
    /// `ZAP_HISTORY_FAILED`: the history entry could not be written, so the
    /// invoice the provider made is not shown; the session stays open.
    pub async fn zap_prepare(
        &self,
        session_id: &str,
        recipient_index: usize,
    ) -> Result<ZapInvoice> {
        let flow = &self.zap;
        let owner = self.zap_owner();
        let step = flow
            .with_session(session_id, &owner, |session, _| Ok(session.step.clone()))
            .await?;
        let _step = step.lock().await;
        let input = flow
            .with_session(session_id, &owner, |session, _| {
                if !session.resolved {
                    return Err(not_resolved());
                }
                let review = session.review.as_ref().ok_or_else(not_reviewed)?;
                // In index order: the next recipient without an invoice.
                if recipient_index != session.zaps.len() {
                    return Err(not_reviewed());
                }
                let amount_sat = *review
                    .shares
                    .get(recipient_index)
                    .ok_or_else(not_reviewed)?;
                let (comment, mode) = (review.comment.clone(), review.mode);
                let target_kind = session.target_kind;
                let recipient = session
                    .recipients
                    .get_mut(recipient_index)
                    .ok_or_else(not_reviewed)?;
                if recipient.prepares >= MAX_PREPARES_PER_RECIPIENT {
                    return Err(prepare_limit());
                }
                let pay = recipient.pay.clone().ok_or_else(not_resolved)?;
                // Counted before anything is signed or sent, failures included.
                recipient.prepares += 1;
                let input = PrepareInput {
                    target_kind,
                    recipient: recipient.pubkey,
                    address: recipient.address.clone(),
                    pay,
                    amount_sat,
                    comment,
                    mode,
                };
                session.prepare_started = true;
                Ok(input)
            })
            .await?;
        // The relays are read now, under the state lock, never from an
        // earlier step: a relay marked private since then is not named.
        let view = self.zap_view(&[]).await;
        if let Some(refusal) = mode_refusal(input.mode, &view, input.pay.can_zap()) {
            return Err(refusal);
        }
        let created_at = flow.now();
        let relays = match input.mode {
            ZapMode::Public => view.public_relays?,
            ZapMode::Anonymous => view.anonymous_relays?,
            ZapMode::Private => Vec::new(),
        };
        let parts = ZapRequestParts {
            recipient: input.recipient,
            relays: &relays,
            amount_sat: input.amount_sat,
            address: &input.address,
            comment: &input.comment,
            created_at,
        };
        // No lock is held from here to the commit below.
        let request = match input.mode {
            ZapMode::Public => Some(self.sign_zap_request(&parts).await?),
            ZapMode::Anonymous => Some(anonymous_zap_request(&parts)?),
            ZapMode::Private => None,
        };
        // A signer may take a minute. Nothing is sent for a session that
        // ended meanwhile.
        flow.with_session(session_id, &owner, |_, _| Ok(())).await?;
        let client = &flow.shared.client;
        let (invoice, expectation) = match &request {
            Some(request) => {
                let callback = input.pay.zap_callback(request)?;
                let invoice = client
                    .invoice(
                        &callback,
                        request.amount_msat(),
                        InvoiceBinding::ZapRequest(request.sha256()),
                    )
                    .await?;
                let expectation =
                    ReceiptExpectation::new(&input.pay, &input.address, request, &invoice)?;
                (invoice, Some(expectation))
            }
            None => {
                let callback = input
                    .pay
                    .private_callback(input.amount_sat, &input.comment)?;
                let amount_msat = input.amount_sat.checked_mul(1000).ok_or_else(internal)?;
                let invoice = client
                    .invoice(&callback, amount_msat, InvoiceBinding::PrivateTip)
                    .await?;
                (invoice, None)
            }
        };
        let now = flow.now();
        let watch = expectation.map(|expectation| {
            ZapWatch::new(
                expectation,
                &relays,
                owner,
                invoice.payment_hash(),
                now,
                flow.shared.relay_timeout,
            )
        });
        let zap_id = new_id();
        let shown = ZapInvoice {
            zap_id: zap_id.clone(),
            amount_sat: input.amount_sat,
            invoice: invoice.as_str().to_owned(),
            qr: invoice.qr(),
            expires_at: invoice.expires_at(),
            receipt_expected: watch.is_some(),
        };
        let entry = ZapHistoryEntry {
            time: now,
            target_kind: input.target_kind,
            recipient: input.recipient.to_hex(),
            amount_sat: input.amount_sat,
            mode: input.mode,
            provider_domain: input.address.provider_domain.clone(),
            payment_hash: invoice.payment_hash().to_owned(),
            state: match &watch {
                Some(_) => ZapState::Waiting,
                None => ZapState::NoReceiptExpected,
            },
        };
        let committed = flow
            .with_session(session_id, &owner, |session, now| {
                if recipient_index != session.zaps.len() {
                    return Err(expired());
                }
                session.zaps.push(Zap {
                    id: zap_id.clone(),
                    invoice,
                    watch: watch.clone(),
                });
                // The session limit restarts at each invoice shown.
                session.expires_at = now.saturating_add(ZAP_SESSION_SECS);
                Ok(())
            })
            .await;
        if let Err(error) = committed {
            // The session ended during the request: nothing is shown.
            if let Some(watch) = &watch {
                watch.end(&flow.shared, false).await;
            }
            return Err(error);
        }
        // One entry per invoice shown. An invoice that cannot be recorded is
        // not shown.
        if let Err(error) = flow.record(&owner, entry) {
            let _ = flow
                .with_session(session_id, &owner, |session, _| {
                    if session.zaps.last().is_some_and(|zap| zap.id == zap_id) {
                        session.zaps.pop();
                    }
                    Ok(())
                })
                .await;
            if let Some(watch) = &watch {
                watch.end(&flow.shared, false).await;
            }
            return Err(error);
        }
        if let Some(watch) = watch {
            // Spawned, so no relay delays or fails this step.
            tokio::spawn(run_watch(flow.shared.clone(), watch));
        }
        Ok(shown)
    }

    /// The receipt state of one invoice of the open session: `waiting`,
    /// `receipt-seen`, `watch-ended`, `invoice-expired`, or
    /// `no-receipt-expected` for a private tip. No network.
    pub async fn zap_status(&self, zap_id: &str) -> Result<ZapStatus> {
        let owner = self.zap_owner();
        self.zap
            .with_current(&owner, |session, now| {
                let zap = session
                    .zaps
                    .iter()
                    .find(|zap| zap.id == zap_id)
                    .ok_or_else(expired)?;
                Ok(ZapStatus {
                    state: zap.state(now),
                })
            })
            .await
    }

    /// The backend-held invoice of one zap, for the wallet handoff. Lower
    /// case. `ZAP_INVOICE_EXPIRED` once its expiry has passed. The caller
    /// still rechecks the string at its sink.
    pub async fn zap_wallet_invoice(&self, zap_id: &str) -> Result<String> {
        let owner = self.zap_owner();
        self.zap
            .with_current(&owner, |session, now| {
                let zap = session
                    .zaps
                    .iter()
                    .find(|zap| zap.id == zap_id)
                    .ok_or_else(expired)?;
                if zap.invoice.is_expired_at(now) {
                    return Err(invoice_expired());
                }
                Ok(zap.invoice.as_str().to_owned())
            })
            .await
    }

    /// Ends the session: its watches stop, their connections close, and each
    /// invoice still waiting is written to history as `watch-ended`.
    pub async fn zap_close(&self, session_id: &str) -> Result<()> {
        let owner = self.zap_owner();
        let flow = &self.zap;
        flow.with_session(session_id, &owner, |_, _| Ok(())).await?;
        let session = {
            let mut state = lock(&flow.shared.state);
            match &state.session {
                Some(session) if session.id == session_id => state.session.take(),
                _ => None,
            }
        };
        if let Some(session) = session {
            session.end(&flow.shared).await;
        }
        Ok(())
    }

    /// The invoices shown on this PC for this identity, oldest first. An
    /// entry whose watch is still running reads as `watch-ended`: history
    /// never shows `waiting`.
    pub fn zap_history(&self) -> Result<Vec<ZapHistoryEntry>> {
        self.zap.history(&self.zap_owner())
    }
}

#[cfg(test)]
#[path = "zap_tests.rs"]
mod tests;
