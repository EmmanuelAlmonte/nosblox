//! Relay budget (2026-11-30). Emma's Netstr counts REQs per client IP (60 a
//! minute); three apps behind one router went over it and every check said
//! "Couldn't reach any relay." These fake relays count REQs and answer
//! `rate-limited:` the way Netstr does. No real relay is contacted.

use nosblox_social::signal::{MAX_INVITE_TTL_SECS, ReceivedInviteState};
use nosblox_social::{
    ErrorCode, LoadedIdentity, RelayEntry, SignalConfig, SignalService, set_backoff_base_for_tests,
    util::unix_now,
};
use nostr::event::{Event, Kind};
use nostr::filter::Filter;
use nostr::key::Keys;
use nostr::message::MachineReadablePrefix;
use nostr_sdk::local_relay::{
    LocalRelay, QueryPolicy, QueryPolicyResult, WritePolicy, WritePolicyResult,
};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-relay-budget-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Counts every REQ (one filter each in nosblox) and, while `closed`, or once
/// `limit` REQs were admitted in the current `window`, answers
/// `rate-limited:` as Netstr does. Refused REQs are counted apart.
#[derive(Clone, Debug, Default)]
struct Budget {
    admitted: Arc<AtomicUsize>,
    gift_wraps: Arc<AtomicUsize>,
    refused: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
    /// Refuses every REQ with `error:` (no back-off on the client side).
    failing: Arc<AtomicBool>,
    window: Arc<Mutex<Option<Window>>>,
}

/// Length, REQs allowed, start, REQs used.
type Window = (Duration, usize, Instant, usize);

impl Budget {
    fn admitted(&self) -> usize {
        self.admitted.load(Ordering::SeqCst)
    }
    fn gift_wraps(&self) -> usize {
        self.gift_wraps.load(Ordering::SeqCst)
    }
    fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }
    fn close(&self, closed: bool) {
        self.closed.store(closed, Ordering::SeqCst);
    }
    fn fail(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }
    fn limit(&self, window: Duration, limit: usize) {
        *self.window.lock().unwrap() = Some((window, limit, Instant::now(), 0));
    }
    fn admit(&self) -> bool {
        if self.closed.load(Ordering::SeqCst) {
            return false;
        }
        let mut window = self.window.lock().unwrap();
        if let Some((length, limit, start, used)) = window.as_mut() {
            if start.elapsed() >= *length {
                *start = Instant::now();
                *used = 0;
            }
            if *used >= *limit {
                return false;
            }
            *used += 1;
        }
        true
    }
}

impl QueryPolicy for Budget {
    fn admit_query<'a>(
        &'a self,
        query: &'a mut Filter,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = QueryPolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if self.failing.load(Ordering::SeqCst) {
                self.refused.fetch_add(1, Ordering::SeqCst);
                return QueryPolicyResult::Reject {
                    prefix: MachineReadablePrefix::Error,
                    message: "try again later".into(),
                };
            }
            if !self.admit() {
                self.refused.fetch_add(1, Ordering::SeqCst);
                return QueryPolicyResult::Reject {
                    prefix: MachineReadablePrefix::RateLimited,
                    message: "slow down there chief".into(),
                };
            }
            self.admitted.fetch_add(1, Ordering::SeqCst);
            if query
                .kinds
                .as_ref()
                .is_some_and(|kinds| kinds.contains(&Kind::GiftWrap))
            {
                self.gift_wraps.fetch_add(1, Ordering::SeqCst);
            }
            QueryPolicyResult::Accept
        })
    }
}

/// Refuses the first `busy` gift wraps with `rate-limited:`, then accepts.
#[derive(Clone, Debug, Default)]
struct BusyWrites {
    busy: Arc<Mutex<usize>>,
    refused: Arc<AtomicUsize>,
}

impl BusyWrites {
    fn take_busy(&self) -> bool {
        let mut busy = self.busy.lock().unwrap();
        let take = *busy > 0;
        *busy = busy.saturating_sub(1);
        take
    }
}

impl WritePolicy for BusyWrites {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if event.kind == Kind::GiftWrap && self.take_busy() {
                self.refused.fetch_add(1, Ordering::SeqCst);
                return WritePolicyResult::Reject {
                    prefix: MachineReadablePrefix::RateLimited,
                    message: "slow down there chief".into(),
                    status: false,
                };
            }
            WritePolicyResult::Accept
        })
    }
}

async fn relay(budget: &Budget, writes: Option<BusyWrites>) -> (LocalRelay, String) {
    let mut builder = LocalRelay::builder().query_policy(budget.clone());
    if let Some(writes) = writes {
        builder = builder.write_policy(writes);
    }
    let relay = builder.build();
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

async fn service(dir: &TempDir, keys: &Keys, url: &str, follows: &[&Keys]) -> SignalService {
    SignalService::start(
        SignalConfig {
            data_dir: dir.0.clone(),
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::Local(keys.clone()),
        vec![RelayEntry::public(url, true, true)],
        follows.iter().map(|keys| keys.public_key()).collect(),
    )
    .await
    .unwrap()
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The poll cadence of the desktop before this fix: the 5 s details look, the
/// 5 s Invites poll and the 15 s rail/Invites poll make 28 checks a minute
/// after Accept. Each check used to be a full scan (at least one REQ).
const CHECKS_PER_MINUTE_AFTER_ACCEPT: usize = 28;
/// One app's share of Netstr's 60 REQs a minute with four apps behind one IP.
const BUDGET_PER_APP_PER_MINUTE: usize = 15;

#[tokio::test]
async fn idle_checks_stay_far_below_the_per_app_budget_and_plain_syncs_do_not() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let owner = Keys::generate();
    let friend = Keys::generate();
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &url, &[&friend]).await;

    // A minute of pollers: the first check scans and opens the subscription;
    // every later one answers from saved state.
    for _ in 0..CHECKS_PER_MINUTE_AFTER_ACCEPT {
        svc.check_inbox().await.unwrap();
    }
    until("the live subscription", || {
        !svc.live_inbox_relays().is_empty()
    })
    .await;
    for _ in 0..CHECKS_PER_MINUTE_AFTER_ACCEPT {
        let report = svc.check_inbox().await.unwrap();
        assert_eq!(report.answered, vec![url.clone()]);
        assert!(report.relays.is_empty(), "no scan: {report:?}");
    }
    let checked = budget.admitted();
    // One scan (one page: the inbox is empty) and one live subscription.
    assert_eq!(checked, 2, "REQs for two minutes of polling");
    assert!(checked <= BUDGET_PER_APP_PER_MINUTE / 5);

    // Before: the same pollers each ran a full scan.
    for _ in 0..CHECKS_PER_MINUTE_AFTER_ACCEPT {
        svc.sync_inbox().await.unwrap();
    }
    let synced = budget.admitted() - checked;
    assert!(
        synced >= CHECKS_PER_MINUTE_AFTER_ACCEPT,
        "plain syncs: {synced} REQs"
    );
    assert!(synced > BUDGET_PER_APP_PER_MINUTE);

    // The safety scan still runs, on its own period.
    svc.set_inbox_schedule(
        Duration::from_millis(300),
        Duration::from_millis(300),
        Duration::from_secs(180),
    );
    let before = budget.admitted();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let report = svc.check_inbox().await.unwrap();
    assert_eq!(report.relays.len(), 1, "the safety scan ran: {report:?}");
    assert_eq!(budget.admitted() - before, 1);
    svc.shutdown().await;
    relay.shutdown();
}

#[tokio::test]
async fn an_invite_and_its_answer_arrive_through_the_live_subscription() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = service(&guest_dir, &guest, &url, &[&host]).await;
    host_svc.check_inbox().await.unwrap();
    guest_svc.check_inbox().await.unwrap();
    until("both live subscriptions", || {
        !host_svc.live_inbox_relays().is_empty() && !guest_svc.live_inbox_relays().is_empty()
    })
    .await;
    let quiet = budget.gift_wraps();

    let (hosted, report) = host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    assert_eq!(report.accepted_by, vec![url.clone()]);
    // The safety scan is 5 minutes away and the subscription is live: only the
    // wrap's wake can make this check scan.
    let start = Instant::now();
    loop {
        let report = guest_svc.check_inbox().await.unwrap();
        if report.accepted == 1 {
            break;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "the invite never arrived: {report:?} {:?} {}",
            guest_svc.live_inbox_relays(),
            budget.gift_wraps() - quiet
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(guest_svc.invites().received[0].invite_id, hosted.invite_id);
    // One wake scan: at most two pages.
    assert!(
        budget.gift_wraps() - quiet <= 2,
        "{}",
        budget.gift_wraps() - quiet
    );

    // The answer wakes the host the same way.
    let woke = budget.gift_wraps();
    guest_svc.respond(&hosted.invite_id, true).await.unwrap();
    let start = Instant::now();
    loop {
        host_svc.check_inbox().await.unwrap();
        if host_svc.invites().hosted[0].state == nosblox_social::signal::HostedInviteState::Accepted
        {
            break;
        }
        assert!(start.elapsed() < TIMEOUT, "the accept never arrived");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(budget.gift_wraps() - woke <= 2);
    assert!(matches!(
        guest_svc.invites().received[0].state,
        ReceivedInviteState::Accepted
    ));
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
}

#[tokio::test]
async fn a_rate_limited_relay_is_left_alone_then_the_check_succeeds() {
    let _guard = TEST_LOCK.lock().await;
    set_backoff_base_for_tests(Duration::from_millis(1500));
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let owner = Keys::generate();
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &url, &[]).await;
    svc.set_inbox_schedule(
        Duration::from_secs(300),
        Duration::from_millis(50),
        Duration::from_secs(180),
    );

    // Other apps behind this IP used the whole budget. A background check
    // stays quiet for minutes, even from start: no error, the relay is busy.
    budget.close(true);
    let report = svc.check_inbox().await.unwrap();
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert!(report.failed[0].error.starts_with("RELAY_RATE_LIMITED:"));
    assert_eq!(budget.refused(), 1);
    // Once it has lasted past the quiet window, it is an error, with no new
    // request to the relay in back-off.
    svc.set_inbox_schedule(
        Duration::from_secs(300),
        Duration::from_millis(50),
        Duration::ZERO,
    );
    tokio::time::sleep(Duration::from_millis(60)).await;
    let error = svc.check_inbox().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayRateLimited, "{error}");
    assert_eq!(
        error.to_string(),
        "RELAY_RATE_LIMITED: Your relay is busy right now; nosblox will retry."
    );
    assert_eq!(budget.refused(), 1);
    // While it backs off, background checks send that relay nothing.
    for _ in 0..5 {
        let _ = svc.check_inbox().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(budget.refused(), 1, "a check asked a relay in back-off");

    // The window rolls; the next due check succeeds by itself.
    budget.close(false);
    let start = Instant::now();
    loop {
        if let Ok(report) = svc.check_inbox().await
            && report.answered == vec![url.clone()]
        {
            break;
        }
        assert!(start.elapsed() < TIMEOUT, "the check never recovered");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(budget.refused() <= 3, "{}", budget.refused());

    // With a recent good scan, a busy relay stays quiet: no error, the relay
    // is reported as busy.
    until("the live subscription", || {
        !svc.live_inbox_relays().is_empty()
    })
    .await;
    budget.close(true);
    svc.set_inbox_schedule(
        Duration::from_millis(1),
        Duration::from_millis(1),
        Duration::from_secs(180),
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    let report = svc.check_inbox().await.unwrap();
    assert!(
        report.relays.is_empty() || report.failed.len() == 1,
        "{report:?}"
    );
    budget.close(false);
    svc.shutdown().await;
    relay.shutdown();
    set_backoff_base_for_tests(Duration::from_secs(10));
}

#[tokio::test]
async fn a_player_sync_against_a_netstr_like_window_is_rate_limited_not_unreachable() {
    let _guard = TEST_LOCK.lock().await;
    set_backoff_base_for_tests(Duration::from_millis(500));
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let owner = Keys::generate();
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &url, &[]).await;
    // Netstr's shape: so many REQs per window per IP.
    budget.limit(Duration::from_secs(2), 3);
    let mut codes = vec![];
    for _ in 0..5 {
        codes.push(
            svc.sync_inbox_at(unix_now())
                .await
                .err()
                .map(|error| error.code),
        );
    }
    assert_eq!(
        codes.iter().filter(|code| code.is_none()).count(),
        3,
        "{codes:?}"
    );
    assert!(
        codes
            .iter()
            .flatten()
            .all(|code| *code == ErrorCode::RelayRateLimited),
        "{codes:?}"
    );
    svc.shutdown().await;
    relay.shutdown();

    // A relay that is down is still unreachable.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let down = format!("ws://{}", listener.local_addr().unwrap());
    drop(listener);
    let dir = TempDir::new();
    let svc = service(&dir, &owner, &down, &[]).await;
    let error = svc.sync_inbox_at(unix_now()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayUnreachable, "{error}");
    svc.shutdown().await;
    set_backoff_base_for_tests(Duration::from_secs(10));
}

#[tokio::test]
async fn a_rate_limited_send_is_retried_with_the_same_wrap() {
    let _guard = TEST_LOCK.lock().await;
    set_backoff_base_for_tests(Duration::from_millis(500));
    let budget = Budget::default();
    let writes = BusyWrites::default();
    let (relay, url) = relay(&budget, Some(writes.clone())).await;
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = service(&guest_dir, &guest, &url, &[&host]).await;

    *writes.busy.lock().unwrap() = 1;
    let (hosted, report) = host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    assert_eq!(writes.refused.load(Ordering::SeqCst), 1);
    assert_eq!(report.accepted_by, vec![url.clone()]);
    let synced = guest_svc.sync_inbox().await.unwrap();
    assert_eq!(synced.accepted, 1, "one message, sent twice: {synced:?}");
    assert_eq!(guest_svc.invites().received[0].invite_id, hosted.invite_id);

    // Busy for longer than the retries: the send fails as rate-limited, and
    // nothing is saved as sent.
    *writes.busy.lock().unwrap() = 10;
    let error = host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RelayRateLimited, "{error}");
    assert_eq!(host_svc.invites().hosted.len(), 1);
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
    set_backoff_base_for_tests(Duration::from_secs(10));
}

/// Like Emma's Netstr: reading gift wraps needs NIP-42 sign-in (its
/// `ProtectedKinds` include 1059); writes do not. On `port` when given.
async fn sign_in_relay(budget: &Budget, port: Option<u16>) -> (LocalRelay, String) {
    let mut builder = LocalRelay::builder()
        .query_policy(budget.clone())
        .auth_dm(true);
    if let Some(port) = port {
        builder = builder.port(port);
    }
    let relay = builder.build();
    relay.run().await.unwrap();
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

async fn private_service(
    dir: &TempDir,
    keys: &Keys,
    url: &str,
    follows: &[&Keys],
) -> SignalService {
    SignalService::start(
        SignalConfig {
            data_dir: dir.0.clone(),
            timeout: TIMEOUT,
            allow_loopback_ws: true,
            discovery_relays: vec![],
        },
        LoadedIdentity::Local(keys.clone()),
        vec![RelayEntry {
            private: true,
            ..RelayEntry::public(url, true, true)
        }],
        follows.iter().map(|keys| keys.public_key()).collect(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn on_a_sign_in_relay_the_subscription_goes_live_comes_back_after_a_drop_and_wakes() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let (relay, url) = sign_in_relay(&budget, None).await;
    let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = private_service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = private_service(&guest_dir, &guest, &url, &[&host]).await;
    guest_svc.set_inbox_schedule(
        Duration::from_secs(300),
        Duration::from_millis(200),
        Duration::from_secs(180),
    );

    // First check: the scan is refused (auth-required), signs in and scans
    // again; the subscription then goes live on the signed-in connection.
    guest_svc.check_inbox().await.unwrap();
    until("the live subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;
    assert_eq!(budget.gift_wraps(), 3, "refused scan, scan, subscription");

    // The relay goes away and comes back on the same address.
    relay.shutdown();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (relay, again) = sign_in_relay(&budget, Some(port)).await;
    assert_eq!(again, url);
    let start = Instant::now();
    while guest_svc.live_inbox_relays().is_empty() {
        let _ = guest_svc.check_inbox().await;
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "the subscription never came back"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let (hosted, _) = host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    let start = Instant::now();
    while guest_svc.invites().received.is_empty() {
        guest_svc.check_inbox().await.unwrap();
        assert!(start.elapsed() < TIMEOUT, "the invite never arrived");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(guest_svc.invites().received[0].invite_id, hosted.invite_id);
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
}

/// LX9 (2026-11-30, the Mac's 66 s join): a wake is scanned when it comes,
/// not at the next poll, and never waits as `not-due`.
#[tokio::test]
async fn a_wake_during_not_due_reaches_the_waiter_at_once_and_its_check_scans() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = Arc::new(service(&guest_dir, &guest, &url, &[&host]).await);
    guest_svc.check_inbox().await.unwrap();
    until("the live subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;
    // Live and just scanned: a check is not due, and nothing wakes a waiter.
    let report = guest_svc.check_inbox().await.unwrap();
    assert!(report.relays.is_empty(), "not due: {report:?}");
    assert!(!guest_svc.wait_inbox_wake(Duration::from_millis(300)).await);

    let waiter = Arc::clone(&guest_svc);
    let waiting = tokio::spawn(async move { waiter.wait_inbox_wake(TIMEOUT).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let sent = Instant::now();
    host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    assert!(waiting.await.unwrap(), "the wake never reached the waiter");
    assert!(
        sent.elapsed() < Duration::from_secs(3),
        "woke {:?} after the send",
        sent.elapsed()
    );
    // The check right after scans (a wake is never `not-due`) and takes it.
    let report = guest_svc
        .check_inbox_with("details-watch", None)
        .await
        .unwrap();
    assert_eq!(report.accepted, 1, "{report:?}");
    assert_eq!(report.relays.len(), 1);
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
}

/// Keeps every gift wrap a relay accepted, to put back on a restarted relay
/// (a `LocalRelay` keeps its events in memory only).
#[derive(Clone, Debug, Default)]
struct KeptWraps(Arc<Mutex<Vec<Event>>>);

impl WritePolicy for KeptWraps {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> Pin<Box<dyn Future<Output = WritePolicyResult> + Send + 'a>> {
        Box::pin(async move {
            if event.kind == Kind::GiftWrap {
                self.0.lock().unwrap().push(event.clone());
            }
            WritePolicyResult::Accept
        })
    }
}

/// [`sign_in_relay`] that keeps its gift wraps and starts with the kept ones
/// stored.
async fn kept_sign_in_relay(
    budget: &Budget,
    kept: &KeptWraps,
    port: Option<u16>,
) -> (LocalRelay, String) {
    let mut builder = LocalRelay::builder()
        .query_policy(budget.clone())
        .write_policy(kept.clone())
        .auth_dm(true);
    if let Some(port) = port {
        builder = builder.port(port);
    }
    let relay = builder.build();
    relay.run().await.unwrap();
    let stored: Vec<Event> = kept.0.lock().unwrap().clone();
    for event in stored {
        relay.add_event(event).await.unwrap();
    }
    let url = relay
        .url()
        .await
        .to_string()
        .trim_end_matches('/')
        .to_owned();
    (relay, url)
}

/// LX9, the Mac timeline: the details wrap arrived live, the relay dropped
/// before a scan, the SDK took about 60 s to reconnect, and the resent
/// subscription was refused with `auth-required:` until the next scan. Now no
/// scan runs while offline (the wake stays), the relay is back within
/// seconds, the subscription signs in and reopens by itself, and the waiter's
/// check takes the message at once.
#[tokio::test]
async fn after_a_drop_the_relay_is_back_in_seconds_and_the_pending_wake_is_scanned_at_once() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let kept = KeptWraps::default();
    let (relay, url) = kept_sign_in_relay(&budget, &kept, None).await;
    let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = private_service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = private_service(&guest_dir, &guest, &url, &[&host]).await;
    guest_svc.check_inbox().await.unwrap();
    until("the live subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;

    // The wrap arrives live; nobody scans before the relay drops.
    host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    assert!(guest_svc.wait_inbox_wake(TIMEOUT).await, "no live wake");
    relay.shutdown();
    until("the drop", || guest_svc.live_inbox_relays().is_empty()).await;

    // Offline: checks make no request, say the relay is unreachable (as the
    // failed scans did) and keep the wake.
    let requests = budget.admitted();
    for _ in 0..3 {
        let error = guest_svc.check_inbox().await.unwrap_err();
        assert_eq!(error.code, ErrorCode::RelayUnreachable, "{error}");
    }
    assert_eq!(budget.admitted(), requests);
    assert!(guest_svc.invites().received.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Back on the same address, with the wrap still stored.
    let (relay, again) = kept_sign_in_relay(&budget, &kept, Some(port)).await;
    assert_eq!(again, url);
    let back = Instant::now();
    assert!(
        guest_svc.wait_inbox_wake(TIMEOUT).await,
        "no wake after the reconnect"
    );
    assert!(
        back.elapsed() < Duration::from_secs(6),
        "reconnected {:?} after the relay came back",
        back.elapsed()
    );
    // The resent subscription was refused (auth-required); it signs in and
    // reopens without any check or scan.
    let scans = budget.gift_wraps();
    until("the reopened subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;
    assert!(
        budget.gift_wraps() - scans <= 2,
        "resent and reopened only: {}",
        budget.gift_wraps() - scans
    );
    let report = guest_svc
        .check_inbox_with("details-watch", None)
        .await
        .unwrap();
    assert_eq!(report.accepted, 1, "{report:?}");
    assert!(
        back.elapsed() < Duration::from_secs(8),
        "the message took {:?} after the relay came back",
        back.elapsed()
    );
    assert_eq!(guest_svc.invites().received.len(), 1);

    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
}

/// LX9: a reconnect wakes one scan even with no wrap pending (anything sent
/// while the relay was out of reach is on it). A `LocalRelay` shuts down
/// reliably once per run, so this is its own test.
#[tokio::test]
async fn a_reconnect_with_nothing_pending_wakes_one_scan_within_seconds() {
    let _guard = TEST_LOCK.lock().await;
    let budget = Budget::default();
    let kept = KeptWraps::default();
    let (relay, url) = kept_sign_in_relay(&budget, &kept, None).await;
    let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
    let guest = Keys::generate();
    let guest_dir = TempDir::new();
    let guest_svc = private_service(&guest_dir, &guest, &url, &[]).await;
    guest_svc.check_inbox().await.unwrap();
    until("the live subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;
    let report = guest_svc.check_inbox().await.unwrap();
    assert!(report.relays.is_empty(), "nothing pending: {report:?}");
    relay.shutdown();
    until("the drop", || guest_svc.live_inbox_relays().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (relay, _) = kept_sign_in_relay(&budget, &kept, Some(port)).await;
    let back = Instant::now();
    assert!(
        guest_svc.wait_inbox_wake(TIMEOUT).await,
        "no reconnect wake"
    );
    assert!(
        back.elapsed() < Duration::from_secs(6),
        "{:?}",
        back.elapsed()
    );
    let report = guest_svc.check_inbox().await.unwrap();
    assert_eq!(report.relays.len(), 1, "the reconnect scan: {report:?}");
    assert_eq!(report.answered, vec![url.clone()]);
    // One scan: the next check is not due again.
    let report = guest_svc.check_inbox().await.unwrap();
    assert!(report.relays.is_empty(), "{report:?}");
    guest_svc.shutdown().await;
    relay.shutdown();
}

/// LX9 review: a wake whose scans fail (the relay answers `rate-limited:`,
/// then `error:`) neither spins a wait-then-check poller nor uses up the wake
/// limit, so the message is taken within seconds once the relay answers.
#[tokio::test]
async fn a_wake_on_a_busy_relay_waits_out_the_back_off_and_is_taken_when_it_ends() {
    let _guard = TEST_LOCK.lock().await;
    set_backoff_base_for_tests(Duration::from_millis(1500));
    let budget = Budget::default();
    let (relay, url) = relay(&budget, None).await;
    let (host, guest) = (Keys::generate(), Keys::generate());
    let (host_dir, guest_dir) = (TempDir::new(), TempDir::new());
    let host_svc = service(&host_dir, &host, &url, &[&guest]).await;
    let guest_svc = service(&guest_dir, &guest, &url, &[&host]).await;
    guest_svc.check_inbox().await.unwrap();
    until("the live subscription", || {
        !guest_svc.live_inbox_relays().is_empty()
    })
    .await;

    // Other apps used the budget; the wrap still arrives on the open
    // subscription and wakes the inbox.
    budget.close(true);
    host_svc
        .invite(
            &guest.public_key(),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            MAX_INVITE_TTL_SECS,
        )
        .await
        .unwrap();
    assert!(guest_svc.wait_inbox_wake(TIMEOUT).await, "no live wake");

    // The details watch: wait, then check. Six seconds of it while refused.
    let busy_until = Instant::now() + Duration::from_secs(6);
    let mut checks = 0;
    while Instant::now() < busy_until {
        let left = busy_until.saturating_duration_since(Instant::now());
        if guest_svc.wait_inbox_wake(left).await {
            checks += 1;
            let _ = guest_svc.check_inbox_with("details-watch", None).await;
        }
    }
    assert!(guest_svc.invites().received.is_empty());
    assert!(checks <= 5, "the waiter spun: {checks} checks in 6 s");
    assert!(budget.refused() <= 4, "{} refused REQs", budget.refused());

    // Now it refuses with `error:`: no back-off, so only the pause after a
    // failed wake scan keeps the poller from spinning.
    budget.close(false);
    budget.fail(true);
    let failing_until = Instant::now() + Duration::from_secs(6);
    let refused = budget.refused();
    let mut checks = 0;
    while Instant::now() < failing_until {
        let left = failing_until.saturating_duration_since(Instant::now());
        if guest_svc.wait_inbox_wake(left).await {
            checks += 1;
            let _ = guest_svc.check_inbox_with("details-watch", None).await;
        }
    }
    assert!(guest_svc.invites().received.is_empty());
    assert!(checks <= 4, "the waiter spun: {checks} checks in 6 s");
    assert!(budget.refused() - refused <= 4);

    // The relay answers again: the message comes within seconds, not after a
    // minute of `wake-limit`.
    budget.fail(false);
    let open = Instant::now();
    while guest_svc.invites().received.is_empty() {
        assert!(
            open.elapsed() < Duration::from_secs(20),
            "the wake was never scanned after the back-off"
        );
        if guest_svc.wait_inbox_wake(Duration::from_secs(5)).await {
            let _ = guest_svc.check_inbox_with("details-watch", None).await;
        }
    }
    assert!(
        open.elapsed() < Duration::from_secs(15),
        "took {:?}",
        open.elapsed()
    );
    host_svc.shutdown().await;
    guest_svc.shutdown().await;
    relay.shutdown();
    set_backoff_base_for_tests(Duration::from_secs(10));
}
