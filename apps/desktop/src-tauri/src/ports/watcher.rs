//! Session observation, change events and invite side effects.

use super::*;

/// The status view, with the facts it acted on.
pub(super) async fn look(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
) -> Result<(String, SessionFacts), String> {
    // A Play or Join that opened a lobby while this look read status: the read may
    // predate that lobby, so it must not revoke the lobby's fresh join details.
    let epoch = runtime.lobby_epoch();
    let started = Instant::now();
    let cli = off_runtime(move || ports.status(&package)).await?;
    let (view, facts) = status_view(&cli)?;
    observe(hub, runtime, &facts, port_seen(&view), started, epoch).await;
    Ok((view, facts))
}

async fn observe(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    facts: &SessionFacts,
    seen: crate::diag::PortSeen,
    started: Instant,
    epoch: Option<u64>,
) {
    let Some((changed, first, notify)) = runtime.observe_facts(facts, seen, started, epoch) else {
        return;
    };
    if notify {
        runtime.notify_change();
    }
    // Lobbies (2026-11-30): the first look of an app that finds no session running
    // revokes what it sent for its last lobby too. That lobby ended without this app
    // (a crash, a restart), and its friends would otherwise see it for up to 12 h.
    // SL2 rule 7 (L12): while a revoke was left unsent (no relay accepted it), every
    // later look that finds no session running tries again, until one is accepted.
    // The retry runs in the background, at most one at a time, so the view never waits
    // on relays; with nothing left unsent a look never touches the invite book.
    let settled = epoch.is_some() && runtime.lobby_epoch() == epoch;
    if (!facts.running || facts.host_lost) && settled {
        if changed || first || notify && facts.host_lost {
            let revoked = hub.revoke_port_sessions().await;
            runtime.revoke_left(revoked.left);
        } else if let Some(retry) = runtime.claim_revoke_retry() {
            let hub = Arc::clone(hub);
            tauri::async_runtime::spawn(async move {
                let revoked = hub.revoke_port_sessions().await;
                retry.done(revoked.left);
            });
        }
    }
    if changed {
        let _ = hub.refresh_presence_now().await;
    }
}

/// While it lives, this app is opening a lobby ([`open_lobby`]): a look neither
/// revokes nor trusts a read taken meanwhile (SL2 rule 7's guard).
pub(super) struct Opening<'a>(&'a PortRuntime);
impl<'a> Opening<'a> {
    pub(super) fn new(runtime: &'a PortRuntime) -> Self {
        runtime.with(|state| {
            state.opening += 1;
            state.epoch += 1;
        });
        Self(runtime)
    }
}
impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.0.with(|state| {
            state.opening -= 1;
            state.epoch += 1;
        });
    }
}

/// One read of the host-owned session view per tick.
const WATCH_EVERY: Duration = Duration::from_secs(2);
/// Failed looks in a row after which [`watch`] leaves it to the next page look.
pub(super) const WATCH_FAILURES: u32 = 12;

/// [`watch_with`] without the in-game invite bridge.
#[cfg(test)]
pub(crate) async fn watch(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: impl Fn() -> Result<Ports, String>,
    every: Duration,
) {
    watch_with(hub, runtime, ports, every, || {}).await;
}

/// Looks at the running session every `every` until it ends (JF7): presence and the
/// sent invites follow a session that ends by itself even when no page asks for its
/// status, where the presence refresh alone would take up to four minutes. While a
/// lobby runs, each look also sends join details to friends who just accepted.
///
/// Each look that claims the in-game invite bridge ([`claim_ingame`]) calls `bridge`.
pub(crate) async fn watch_with(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: impl Fn() -> Result<Ports, String>,
    every: Duration,
    bridge: impl Fn(),
) {
    let mut failures = 0;
    while runtime.keep_watching(failures >= WATCH_FAILURES) {
        let sleeping = Instant::now();
        let _ = off_runtime(move || {
            std::thread::sleep(every);
            Ok(())
        })
        .await;
        let sleep_ms = sleeping.elapsed().as_millis() as u64;
        let reading = Instant::now();
        let located = ports();
        let epoch = runtime.lobby_epoch();
        let started = Instant::now();
        let looked = match &located {
            Ok(ports) => {
                let ports = ports.clone();
                off_runtime(move || ports.session_facts(PORT_PACKAGE)).await
            }
            Err(error) => Err(error.clone()),
        };
        let session_facts_ms = reading.elapsed().as_millis() as u64;
        if let Ok(facts) = &looked {
            observe(hub, runtime, facts, facts.diagnostics(), started, epoch).await;
        }
        if looked
            .as_ref()
            .is_ok_and(|facts| claim_ingame(runtime, facts))
        {
            bridge();
        }
        if looked.as_ref().is_ok_and(|facts| facts.hosting) {
            let sync_started = Instant::now();
            let before_sync_ms = reading.elapsed().as_millis() as u64;
            let sent = hub.sync_port_invites().await;
            let sync_port_invites_ms = sync_started.elapsed().as_millis() as u64;
            if nosblox_diag::enabled(nosblox_diag::Level::Debug)
                && (!sent.is_empty() || before_sync_ms + sync_port_invites_ms >= 200)
            {
                let invites = sent.iter().map(|id| Some(id.as_str()));
                for corr in invites.chain(sent.is_empty().then_some(None)) {
                    nosblox_diag::debug(
                        "port.watcher.timing",
                        corr,
                        nosblox_diag::fields!({
                            "sleep_ms": sleep_ms,
                            "session_facts_ms": session_facts_ms,
                            "before_sync_ms": before_sync_ms,
                            "sync_port_invites_ms": sync_port_invites_ms,
                        }),
                    );
                }
            }
            if let Ok(ports) = &located {
                ports.sent(hub, sent);
            }
        }
        failures = if looked.is_ok() { 0 } else { failures + 1 };
    }
}

/// [`look`], then (SL1 rule 5) claims the session watcher when a session runs and none
/// watches it: true when the caller must start it ([`run_watch`]). A watcher that gave
/// up after [`WATCH_FAILURES`] failed looks no longer holds the claim, so the next look
/// starts a new one.
pub(crate) async fn look_and_follow(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
    package: String,
) -> Result<(String, SessionFacts, bool), String> {
    let (view, facts) = look(hub, runtime, ports, package).await?;
    let watch = facts.running && runtime.start_watch();
    Ok((view, facts, watch))
}

/// SD15: whether a look must start the in-game invite bridge: it saw a running lobby
/// host and no bridge runs. Takes the bridge's claim; every look calls it, so a bridge
/// that ended early (a look during Play's start-up, Stop then Play inside the watcher's
/// sleep, too many failures) starts again at the next look.
pub(crate) fn claim_ingame(runtime: &PortRuntime, facts: &SessionFacts) -> bool {
    facts.running && facts.hosting && runtime.start_ingame()
}

/// What the app's own look at start (SL1 rule 5) did: the session facts, whether it
/// claimed the watcher, and the invites whose waiting join details it sent.
#[derive(Debug)]
pub(crate) struct StartLook {
    /// Read by the tests; the app acts on `watch` only.
    #[cfg_attr(not(test), allow(dead_code))]
    pub facts: SessionFacts,
    pub watch: bool,
    /// The caller must start the in-game invite bridge ([`claim_ingame`]).
    pub ingame: bool,
    /// Read by the tests; [`Ports::sent`] already recorded and announced them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub sent: Vec<String>,
}

/// SL1 rule 5 (L9): the app looks for a running session at once, before any page
/// asks. As a page look, the first look that finds nothing running revokes what the
/// last lobby sent ([`look`]). While a lobby is hosted, join details waiting for
/// friends who accepted go out now rather than at the watcher's first look.
pub(crate) async fn start_look(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Ports,
) -> Result<StartLook, String> {
    let (_, facts, watch) =
        look_and_follow(hub, runtime, ports.clone(), PORT_PACKAGE.into()).await?;
    let ingame = claim_ingame(runtime, &facts);
    let mut sent = Vec::new();
    if facts.hosting {
        sent = hub.sync_port_invites().await;
        ports.sent(hub, sent.clone());
    }
    Ok(StartLook {
        facts,
        watch,
        ingame,
        sent,
    })
}

/// Starts [`watch`] for a session this desktop just started, unless one runs.
pub(super) fn spawn_watch(app: &tauri::AppHandle) {
    if app.state::<PortRuntime>().start_watch() {
        run_watch(app);
    }
}

/// Starts the [`watch`] task whose claim the caller holds ([`PortRuntime::start_watch`]).
/// Each of its looks also starts the in-game invite bridge (SD15) if none runs.
pub(crate) fn run_watch(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let hub = app.state::<Arc<SocialHub>>().inner().clone();
        watch_with(
            &hub,
            app.state::<PortRuntime>().inner(),
            Ports::locate,
            WATCH_EVERY,
            || crate::ingame::run(&app),
        )
        .await;
    });
}
