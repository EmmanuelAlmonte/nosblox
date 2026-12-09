//! Explicit Windows Internet paths. No endpoint, signing identity, offer or code is
//! accepted from the webview. The ordinary Play and Join commands stay separate.

#[tauri::command]
pub(crate) async fn port_host_internet(
    app: tauri::AppHandle,
    hub: tauri::State<'_, std::sync::Arc<crate::social::SocialHub>>,
    runtime: tauri::State<'_, super::PortRuntime>,
    invite_id: String,
    confirmed: bool,
    second_invite_id: Option<String>,
) -> Result<u8, String> {
    #[cfg(windows)]
    {
        let _busy = super::Busy::take()?;
        let _opening = super::Opening::new(runtime.inner());
        let seats = windows::host(
            hub.inner(),
            &invite_id,
            second_invite_id.as_deref(),
            confirmed,
        )
        .await?;
        runtime.set_running(true);
        super::spawn_watch(&app);
        Ok(seats)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, hub, runtime, invite_id, confirmed, second_invite_id);
        Err("INTERNET_PLATFORM: Internet hosting is not enabled on this platform.".into())
    }
}

/// Feature discovery only; does not initialize services or reveal configuration.
#[tauri::command]
pub(crate) fn port_internet_host_available() -> bool {
    #[cfg(windows)]
    {
        windows::configured()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
pub(crate) async fn port_join_internet(
    app: tauri::AppHandle,
    hub: tauri::State<'_, std::sync::Arc<crate::social::SocialHub>>,
    runtime: tauri::State<'_, super::PortRuntime>,
    invite_id: String,
    confirmed: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _busy = super::Busy::take()?;
        let _opening = super::Opening::new(runtime.inner());
        windows::join(hub.inner(), &invite_id, confirmed).await?;
        runtime.set_running(true);
        super::spawn_watch(&app);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, hub, runtime, invite_id, confirmed);
        Err("INTERNET_PLATFORM: Internet joining is not enabled on this platform.".into())
    }
}

#[cfg(windows)]
mod windows {
    use super::super::{PORT_PACKAGE, Ports, off_runtime, status_view};
    use crate::social::SocialHub;
    use nosblox_core::ports::{
        internet_control::{
            ControllerFrame, ControllerIceServer, PrivateSeatBinding, TrustedControllerIce,
        },
        secret,
        session::{
            InternetAuthorityLaunch, InternetGuestLaunch, Timeouts, start_internet_authority,
            start_internet_group, start_internet_guest,
        },
    };
    use nosblox_social::{
        SignalService,
        signal::{
            BrokerEndpoint, GameJoinCode, HostedInvite, HostedInviteState, InternetRole,
            InternetRoute, InternetSeat, ReceivedInvite, ReceivedInviteState, TurnCredentials,
        },
        util::unix_now,
    };
    use std::{
        fmt::Write,
        path::PathBuf,
        sync::{
            Arc, Weak,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

    const CONFIG_REQUIRED: &str = "INTERNET_CONFIG: Configure a trusted TURN broker and a shared private WSS relay before using Internet hosting.";
    const ACCEPTED_REQUIRED: &str =
        "INTERNET_INVITE: Select a current accepted BO2Rust invitation.";
    const HANDSHAKE_FAILED: &str =
        "INTERNET_SIGNAL: The verified Internet seat could not be connected.";

    struct ControllerSettings {
        relay: String,
        endpoint: BrokerEndpoint,
        relay_only: bool,
    }

    impl ControllerSettings {
        /// Backend deployment configuration only; never read page input or the
        /// invite. Unconfigured release builds do not pick any service silently.
        fn from_backend(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
            let relay = get("NOSBLOX_INTERNET_SIGNAL_RELAY").ok_or(CONFIG_REQUIRED)?;
            if relay.len() > 512 {
                return Err(CONFIG_REQUIRED.into());
            }
            let relay = nosblox_social::relays::validate_relay_url(&relay, false)
                .map_err(|_| CONFIG_REQUIRED)?;
            let broker = get("NOSBLOX_INTERNET_BROKER_HOST").ok_or(CONFIG_REQUIRED)?;
            let turn = get("NOSBLOX_INTERNET_TURN_IP").ok_or(CONFIG_REQUIRED)?;
            let endpoint = match get("NOSBLOX_INTERNET_BROKER_PORT") {
                None => BrokerEndpoint::new(broker, turn),
                Some(raw) => {
                    let port = raw
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port != 0 && port.to_string() == raw)
                        .ok_or(CONFIG_REQUIRED)?;
                    BrokerEndpoint::with_port(broker, turn, port)
                }
            }
            .map_err(|_| CONFIG_REQUIRED)?;
            let relay_only = match get("NOSBLOX_INTERNET_RELAY_ONLY").as_deref() {
                None | Some("0") => false,
                Some("1") => true,
                Some(_) => return Err(CONFIG_REQUIRED.into()),
            };
            Ok(Self {
                relay,
                endpoint,
                relay_only,
            })
        }

        fn from_process() -> Result<Self, String> {
            // A set but malformed value is not the same as an absent option.
            Self::from_backend(|name| {
                std::env::var_os(name).map(|value| value.into_string().unwrap_or_default())
            })
        }
    }

    pub(super) fn configured() -> bool {
        ControllerSettings::from_process().is_ok()
    }

    fn guest_current(invite: &ReceivedInvite, now: u64) -> bool {
        invite.package_id == PORT_PACKAGE
            && invite.state == ReceivedInviteState::Accepted
            && now < invite.expires_at
    }

    fn current(invite: &HostedInvite, now: u64) -> bool {
        invite.package_id == PORT_PACKAGE
            && invite.state == HostedInviteState::Accepted
            && now < invite.expires_at
    }

    fn live_service(hub: &Weak<SocialHub>, signal: &SignalService) -> bool {
        let Some(hub) = hub.upgrade() else {
            return false;
        };
        let current = if let Ok(installed) = hub.signal.try_lock() {
            installed
                .as_ref()
                .is_some_and(|installed| std::ptr::eq(installed.as_ref(), signal))
        } else {
            // A short concurrent mutation is not itself an identity change.
            true
        };
        current
    }

    fn lease_live(
        hub: &Weak<SocialHub>,
        signal: &SignalService,
        invite: &HostedInvite,
        expires: u64,
    ) -> bool {
        let now = unix_now();
        live_service(hub, signal)
            && now < expires
            && signal
                .invites()
                .hosted
                .iter()
                .any(|entry| entry == invite && current(entry, now))
    }

    fn guest_live(
        hub: &Weak<SocialHub>,
        signal: &SignalService,
        invite: &ReceivedInvite,
        expires: u64,
    ) -> bool {
        let now = unix_now();
        live_service(hub, signal)
            && now < expires
            && signal
                .invites()
                .received
                .iter()
                .any(|entry| entry == invite && guest_current(entry, now))
    }

    /// Keep the native role only after the answer was actually acknowledged.
    /// Drops caused by command cancellation, failure or page exit revoke it.
    struct Pending(Arc<AtomicBool>, bool);
    impl Drop for Pending {
        fn drop(&mut self) {
            if !self.1 {
                self.0.store(false, Ordering::Release);
            }
        }
    }

    fn session_id() -> Result<String, String> {
        let mut random = [0u8; 16];
        secret::random_bytes(&mut random).map_err(|_| HANDSHAKE_FAILED)?;
        let mut id = String::with_capacity(32);
        for value in random {
            let _ = write!(id, "{value:02x}");
        }
        Ok(id)
    }

    fn monotonic(expires: u64) -> Result<Instant, String> {
        let remaining = expires.saturating_sub(unix_now());
        if !(1..=900).contains(&remaining) {
            return Err(HANDSHAKE_FAILED.into());
        }
        Ok(Instant::now() + Duration::from_secs(remaining))
    }

    fn check_click(invite_id: &str, confirmed: bool) -> Result<(), String> {
        if !confirmed {
            return Err("CONFIRM_REQUIRED: Confirm Internet play for this invitation.".into());
        }
        if invite_id.len() != 32
            || !invite_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(ACCEPTED_REQUIRED.into());
        }
        Ok(())
    }

    async fn pause() -> Result<(), String> {
        off_runtime(|| {
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        })
        .await
    }

    fn short_lived_ice(
        credentials: TurnCredentials,
        relay_only: bool,
    ) -> Result<TrustedControllerIce, String> {
        credentials.with_controller(|urls, username, credential, expires_at| {
            Ok(TrustedControllerIce {
                servers: vec![ControllerIceServer {
                    urls: urls.to_vec(),
                    username: username.into(),
                    credential: credential.into(),
                }],
                relay_only,
                expires: monotonic(expires_at)?,
            })
        })
    }

    async fn local_target() -> Result<(Ports, PathBuf), String> {
        let ports = Ports::locate()?;
        let local = ports.clone();
        let game_dir = off_runtime(move || {
            let (view, facts) = status_view(&local.status(PORT_PACKAGE)?)?;
            if facts.running {
                return Err("SESSION_RUNNING: Stop the current BO2Rust session first.".into());
            }
            let status: serde_json::Value = serde_json::from_str(&view)
                .map_err(|_| "INTERNET_RUNTIME: BO2Rust readiness is unavailable.".to_string())?;
            if [
                "/runtime/built",
                "/runtime/approved",
                "/prepared/imported",
                "/prepared/complete",
                "/prepared/seeded",
            ]
            .iter()
            .any(|field| status.pointer(field).and_then(serde_json::Value::as_bool) != Some(true))
            {
                return Err(
                    "INTERNET_RUNTIME: Finish approved BO2Rust setup before hosting.".into(),
                );
            }
            if !status
                .pointer("/content/missing")
                .and_then(serde_json::Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                return Err(
                    "CONTENT_MISSING: Select your complete Black Ops II folder first.".into(),
                );
            }
            // The same readiness result already checked either the saved
            // folder or Steam discovery. Do not require a second manual save.
            status
                .pointer("/content/gameDir")
                .and_then(serde_json::Value::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "CONTENT_MISSING: Select your Black Ops II folder first.".into())
        })
        .await?;

        Ok((ports, game_dir))
    }

    fn signal_failure(stage: &'static str, error: nosblox_social::SocialError) -> String {
        // Stable class and operation only: no relay event, key, credentials,
        // candidate, endpoint, invitation or error body reaches diagnostics.
        nosblox_diag::record(
            nosblox_diag::Level::Warn,
            "internet.signal.failed",
            None,
            None,
            nosblox_diag::fields!({ "stage": stage, "code": error.code.as_str() }),
        );
        HANDSHAKE_FAILED.into()
    }

    async fn poll_signal<T>(
        result: nosblox_social::Result<Option<T>>,
        stage: &'static str,
    ) -> Result<Option<T>, String> {
        match result {
            Ok(Some(value)) => Ok(Some(value)),
            Ok(None) => {
                pause().await?;
                Ok(None)
            }
            Err(error)
                if matches!(
                    error.code,
                    nosblox_social::ErrorCode::RelayRateLimited
                        | nosblox_social::ErrorCode::RelayUnreachable
                ) =>
            {
                // Reads are safe to retry. Never retry a one-shot grant or
                // frame write. The callers re-check the live seat and deadline.
                nosblox_diag::info(
                    "internet.signal.retry",
                    None,
                    nosblox_diag::fields!({ "stage": stage, "code": error.code.as_str() }),
                );
                off_runtime(|| {
                    std::thread::sleep(Duration::from_secs(3));
                    Ok(())
                })
                .await?;
                Ok(None)
            }
            Err(error) => Err(signal_failure(stage, error)),
        }
    }

    struct SeatExchange {
        route: InternetRoute,
        invite: HostedInvite,
        pending: Pending,
        send_offer: mpsc::SyncSender<ControllerFrame>,
        receive: mpsc::Receiver<ControllerFrame>,
        deadline: Instant,
        expires: u64,
    }

    struct HostRoutes<'a> {
        hub: Weak<SocialHub>,
        signal: &'a Arc<SignalService>,
        settings: &'a ControllerSettings,
    }

    impl HostRoutes<'_> {
        fn live(&self, invite: &HostedInvite, expires: u64) -> bool {
            lease_live(&self.hub, self.signal, invite, expires)
        }

        async fn prepare(
            &self,
            invite: HostedInvite,
            seat: InternetSeat,
            code: &GameJoinCode,
        ) -> Result<(InternetAuthorityLaunch, SeatExchange), String> {
            let now = unix_now();
            let expires = seat.expires_at;
            let session = seat.session.clone();
            let slot = seat.slot;
            if expires.saturating_sub(now) < 60 || !self.live(&invite, expires) {
                return Err(ACCEPTED_REQUIRED.into());
            }
            let mut route = InternetRoute::new(seat, now).map_err(|_| ACCEPTED_REQUIRED)?;
            let grant = self
                .signal
                .publish_seat_grant(&self.settings.relay, &mut route, code)
                .await
                .map_err(|error| signal_failure("host-grant", error))?;
            if !self.live(&invite, expires) {
                return Err(ACCEPTED_REQUIRED.into());
            }
            let ice = short_lived_ice(
                self.signal
                    .request_internet_turn(&self.settings.relay, &route, &self.settings.endpoint)
                    .await
                    .map_err(|error| signal_failure("turn-credentials", error))?,
                self.settings.relay_only,
            )?;
            let deadline = monotonic(expires)?
                .min(ice.expires)
                .min(Instant::now() + Duration::from_secs(120));
            let binding = PrivateSeatBinding {
                session,
                slot,
                expires_at: expires,
                guest_signer: invite.invitee.to_hex(),
                key: grant.with_controller_hex(str::to_owned),
            };
            let pending = Pending(Arc::new(AtomicBool::new(true)), false);
            let permitted = Arc::clone(&pending.0);
            let signal = Arc::clone(self.signal);
            let hub = self.hub.clone();
            let checked = invite.clone();
            let (answer, receive) = mpsc::sync_channel(1);
            let (send_offer, offer) = mpsc::sync_channel(1);
            Ok((
                InternetAuthorityLaunch {
                    ice,
                    binding,
                    offer,
                    answer,
                    join_code: grant.with_game_join_code(str::to_owned),
                    seat_is_live: Box::new(move || {
                        permitted.load(Ordering::Acquire)
                            && lease_live(&hub, &signal, &checked, expires)
                    }),
                },
                SeatExchange {
                    route,
                    invite,
                    pending,
                    send_offer,
                    receive,
                    deadline,
                    expires,
                },
            ))
        }

        async fn finish(
            &self,
            exchange: SeatExchange,
            authority_failed: &AtomicBool,
        ) -> Result<(), String> {
            let SeatExchange {
                mut route,
                invite,
                mut pending,
                send_offer,
                receive,
                deadline,
                expires,
            } = exchange;
            let check = || {
                if authority_failed.load(Ordering::Acquire)
                    || Instant::now() >= deadline
                    || !self.live(&invite, expires)
                {
                    Err(HANDSHAKE_FAILED.to_string())
                } else {
                    Ok(())
                }
            };
            let sealed = loop {
                check()?;
                let result = self
                    .signal
                    .fetch_internet_frame(&self.settings.relay, &mut route, InternetRole::Offer)
                    .await;
                if let Some(sealed) = poll_signal(result, "host-offer").await? {
                    break sealed;
                }
            };
            check()?;
            let seat = route.assignment();
            let frame = ControllerFrame::for_seat(seat.session.clone(), seat.slot, sealed)
                .map_err(|_| HANDSHAKE_FAILED)?;
            send_offer.try_send(frame).map_err(|_| HANDSHAKE_FAILED)?;
            let frame = loop {
                check()?;
                match receive.try_recv() {
                    Ok(frame) => break frame,
                    Err(mpsc::TryRecvError::Disconnected) => return Err(HANDSHAKE_FAILED.into()),
                    Err(mpsc::TryRecvError::Empty) => pause().await?,
                }
            };
            check()?;
            self.signal
                .publish_internet_frame(
                    &self.settings.relay,
                    &route,
                    InternetRole::Answer,
                    frame.into_sealed(),
                )
                .await
                .map_err(|error| signal_failure("host-answer", error))?;
            pending.1 = true;
            Ok(())
        }
    }

    pub(super) async fn host(
        hub: &Arc<SocialHub>,
        invite_id: &str,
        second_id: Option<&str>,
        confirmed: bool,
    ) -> Result<u8, String> {
        check_click(invite_id, confirmed)?;
        if let Some(second) = second_id {
            check_click(second, confirmed)?;
            if invite_id == second {
                return Err(ACCEPTED_REQUIRED.into());
            }
        }
        let settings = ControllerSettings::from_process()?;
        let (host, signal, invite, second) = {
            let (_identity_guard, _) = hub.lock_identity("internet-host", None).await;
            let identity = hub
                .loaded_identity_locked()
                .await?
                .ok_or(ACCEPTED_REQUIRED)?;
            if identity.keys().is_none() {
                return Err(ACCEPTED_REQUIRED.into());
            }
            // Untrusted page input never initializes a social identity/service.
            let signal = hub.signal.lock().await.clone().ok_or(ACCEPTED_REQUIRED)?;
            let invites = signal.invites().hosted;
            let find = |id| {
                invites
                    .iter()
                    .find(|invite| invite.invite_id == id && current(invite, unix_now()))
                    .cloned()
                    .ok_or(ACCEPTED_REQUIRED)
            };
            let invite = find(invite_id)?;
            let second = second_id.map(find).transpose()?;
            if second
                .as_ref()
                .is_some_and(|second| second.invitee == invite.invitee)
            {
                return Err(ACCEPTED_REQUIRED.into());
            }
            (identity.public_key(), signal, invite, second)
        };
        let (ports, game_dir) = local_target().await?;
        let routes = HostRoutes {
            hub: Arc::downgrade(hub),
            signal: &signal,
            settings: &settings,
        };
        let code = secret::new_join_code()
            .ok()
            .and_then(|native| GameJoinCode::parse(&native))
            .ok_or(HANDSHAKE_FAILED)?;
        let session = session_id()?;
        let assignment = |invite: &HostedInvite, slot| InternetSeat {
            invite_id: invite.invite_id.clone(),
            package_id: invite.package_id.clone(),
            session: session.clone(),
            slot,
            // The broker enforces a 900s future limit by its own clock.
            // Keep a margin for clock skew without relaxing either expiry gate.
            expires_at: invite.expires_at.min(unix_now().saturating_add(890)),
            host,
            guest: invite.invitee,
        };
        let seat = assignment(&invite, 0);
        let (first, first_exchange) = routes.prepare(invite, seat, &code).await?;
        let second = if let Some(second) = second {
            let seat = assignment(&second, 1);
            Some(routes.prepare(second, seat, &code).await?)
        } else {
            None
        };
        drop(code);
        let (group, second_exchange) = match second {
            Some((second, exchange)) => (Ok([first, second]), Some(exchange)),
            None => (Err(first), None),
        };
        let failed = Arc::new(AtomicBool::new(false));
        let owner_failed = Arc::clone(&failed);
        let launched = tauri::async_runtime::spawn_blocking(move || {
            let result = match group {
                Ok(controllers) => start_internet_group(
                    &ports.data,
                    Some(&game_dir),
                    Timeouts::default(),
                    controllers,
                ),
                Err(controller) => start_internet_authority(
                    &ports.data,
                    Some(&game_dir),
                    Timeouts::default(),
                    controller,
                ),
            };
            if result.is_err() {
                owner_failed.store(true, Ordering::Release);
            }
            result.map(|_| ()).map_err(|error| {
                format!(
                    "{}: The approved BO2 Internet authority did not start.",
                    error.code
                )
            })
        });
        let first = routes.finish(first_exchange, &failed);
        let second = async {
            if let Some(exchange) = second_exchange {
                routes.finish(exchange, &failed).await.is_ok()
            } else {
                false
            }
        };
        let (first, second, launched) = tokio::join!(first, second, launched);
        launched.map_err(|_| HANDSHAKE_FAILED)??;
        match (first, second) {
            (Ok(()), true) => Ok(2),
            (Ok(()), false) | (Err(_), true) => Ok(1),
            (Err(error), false) => Err(error),
        }
    }

    pub(super) async fn join(
        hub: &Arc<SocialHub>,
        invite_id: &str,
        confirmed: bool,
    ) -> Result<(), String> {
        check_click(invite_id, confirmed)?;
        let settings = ControllerSettings::from_process()?;
        let (identity, signal, invite) = {
            let (_guard, _) = hub.lock_identity("internet-join", None).await;
            let identity = hub
                .loaded_identity_locked()
                .await?
                .ok_or(ACCEPTED_REQUIRED)?;
            if identity.keys().is_none() {
                return Err(ACCEPTED_REQUIRED.into());
            }
            let signal = hub.signal.lock().await.clone().ok_or(ACCEPTED_REQUIRED)?;
            let invite = signal
                .invites()
                .received
                .into_iter()
                .find(|invite| invite.invite_id == invite_id && guest_current(invite, unix_now()))
                .ok_or(ACCEPTED_REQUIRED)?;
            (identity.public_key(), signal, invite)
        };
        let (ports, game_dir) = local_target().await?;
        let weak_hub = Arc::downgrade(hub);
        let grant_deadline = Instant::now() + Duration::from_secs(75);
        let (mut route, grant) = loop {
            if Instant::now() >= grant_deadline
                || !guest_live(&weak_hub, &signal, &invite, invite.expires_at)
            {
                return Err(HANDSHAKE_FAILED.into());
            }
            let result = signal
                .fetch_seat_assignment(
                    &settings.relay,
                    invite.host,
                    &invite.invite_id,
                    &invite.package_id,
                )
                .await;
            if let Some(assigned) = poll_signal(result, "guest-grant").await? {
                break assigned;
            }
        };
        let seat = route.assignment();
        if seat.guest != identity || seat.host != invite.host || seat.invite_id != invite.invite_id
        {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let expires = seat.expires_at;
        if !guest_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let ice = short_lived_ice(
            signal
                .request_internet_turn(&settings.relay, &route, &settings.endpoint)
                .await
                .map_err(|_| HANDSHAKE_FAILED)?,
            settings.relay_only,
        )?;
        if !guest_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let lease_end = monotonic(expires)?.min(ice.expires);
        let binding = PrivateSeatBinding {
            session: seat.session.clone(),
            slot: seat.slot,
            expires_at: expires,
            guest_signer: seat.guest.to_hex(),
            key: grant.with_controller_hex(str::to_owned),
        };
        let mut pending = Pending(Arc::new(AtomicBool::new(true)), false);
        let permitted = Arc::clone(&pending.0);
        let watched_hub = weak_hub.clone();
        let original_signal = Arc::clone(&signal);
        let original_invite = invite.clone();
        let (offer, receive_offer) = mpsc::sync_channel(1);
        let (send_answer, answer) = mpsc::sync_channel(1);
        let controller = InternetGuestLaunch {
            ice,
            binding,
            offer,
            answer,
            join_code: grant.with_game_join_code(str::to_owned),
            seat_is_live: Box::new(move || {
                permitted.load(Ordering::Acquire)
                    && guest_live(&watched_hub, &original_signal, &original_invite, expires)
            }),
        };
        drop(grant);
        let launched = tauri::async_runtime::spawn_blocking(move || {
            start_internet_guest(
                &ports.data,
                Some(&game_dir),
                Timeouts::default(),
                controller,
            )
            .map(|_| ())
            .map_err(|error| {
                format!(
                    "{}: The approved BO2 Internet guest did not connect.",
                    error.code
                )
            })
        });
        let outgoing = off_runtime(move || {
            receive_offer
                .recv_timeout(lease_end.saturating_duration_since(Instant::now()))
                .map_err(|_| HANDSHAKE_FAILED.into())
        })
        .await?;
        if !guest_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        signal
            .publish_internet_frame(
                &settings.relay,
                &route,
                InternetRole::Offer,
                outgoing.into_sealed(),
            )
            .await
            .map_err(|_| HANDSHAKE_FAILED)?;
        let answer_deadline = lease_end.min(Instant::now() + Duration::from_secs(40));
        let incoming = loop {
            if launched.inner().is_finished() {
                launched.await.map_err(|_| HANDSHAKE_FAILED)??;
                return Err(HANDSHAKE_FAILED.into());
            }
            if Instant::now() >= answer_deadline
                || !guest_live(&weak_hub, &signal, &invite, expires)
            {
                return Err(HANDSHAKE_FAILED.into());
            }
            let result = signal
                .fetch_internet_frame(&settings.relay, &mut route, InternetRole::Answer)
                .await;
            if let Some(sealed) = poll_signal(result, "guest-answer").await? {
                let seat = route.assignment();
                break ControllerFrame::for_seat(seat.session.clone(), seat.slot, sealed)
                    .map_err(|_| HANDSHAKE_FAILED)?;
            }
        };
        send_answer
            .try_send(incoming)
            .map_err(|_| HANDSHAKE_FAILED)?;
        launched.await.map_err(|_| HANDSHAKE_FAILED)??;
        pending.1 = true;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn backend_config_requires_explicit_https_turn_and_private_wss_selection() {
            let settings = |relay: &'static str, host: &'static str, turn: &'static str| {
                ControllerSettings::from_backend(|name| match name {
                    "NOSBLOX_INTERNET_SIGNAL_RELAY" => Some(relay.into()),
                    "NOSBLOX_INTERNET_BROKER_HOST" => Some(host.into()),
                    "NOSBLOX_INTERNET_TURN_IP" => Some(turn.into()),
                    _ => None,
                })
            };
            assert!(ControllerSettings::from_backend(|_| None).is_err());
            assert!(settings("ws://local.example", "broker.example", "1.1.1.1").is_err());
            assert!(settings("wss://relay.example", "https://broker.example", "1.1.1.1").is_err());
            assert!(settings("wss://relay.example", "broker.example", "127.0.0.1").is_err());
            let valid = settings("wss://relay.example", "broker.example", "1.1.1.1").unwrap();
            assert_eq!(valid.relay, "wss://relay.example");
        }

        #[test]
        fn backend_broker_port_is_optional_but_never_silently_normalized() {
            let settings = |port: Option<&str>| {
                ControllerSettings::from_backend(|name| match name {
                    "NOSBLOX_INTERNET_SIGNAL_RELAY" => Some("wss://relay.example".into()),
                    "NOSBLOX_INTERNET_BROKER_HOST" => Some("broker.example".into()),
                    "NOSBLOX_INTERNET_TURN_IP" => Some("1.1.1.1".into()),
                    "NOSBLOX_INTERNET_BROKER_PORT" => port.map(str::to_owned),
                    _ => None,
                })
            };
            for allowed in [None, Some("443"), Some("8443")] {
                assert!(settings(allowed).is_ok());
            }
            for invalid in [
                "", "0", "65536", " +8443", "+8443", "08443", "8443\r\n", "٨٤٤٣",
            ] {
                assert!(settings(Some(invalid)).is_err());
            }
        }

        #[test]
        fn turn_only_is_an_explicit_backend_opt_in() {
            let settings = |mode: Option<&str>| {
                ControllerSettings::from_backend(|name| match name {
                    "NOSBLOX_INTERNET_SIGNAL_RELAY" => Some("wss://relay.example".into()),
                    "NOSBLOX_INTERNET_BROKER_HOST" => Some("broker.example".into()),
                    "NOSBLOX_INTERNET_TURN_IP" => Some("1.1.1.1".into()),
                    "NOSBLOX_INTERNET_RELAY_ONLY" => mode.map(str::to_owned),
                    _ => None,
                })
            };
            assert!(!settings(None).unwrap().relay_only);
            assert!(!settings(Some("0")).unwrap().relay_only);
            assert!(settings(Some("1")).unwrap().relay_only);
            for invalid in ["", "true", "false", " 1", "01", "2"] {
                assert!(settings(Some(invalid)).is_err());
            }
        }

        #[test]
        fn only_the_current_accepted_bo2_invitation_qualifies() {
            let mut invite = HostedInvite {
                invite_id: "ab".repeat(16),
                invitee: nostr_sdk::prelude::Keys::generate().public_key(),
                package_id: PORT_PACKAGE.into(),
                package_version: "test".into(),
                package_sha256: None,
                created_at: 10,
                expires_at: 110,
                state: HostedInviteState::Accepted,
            };
            assert!(current(&invite, 109));
            assert!(!current(&invite, 110));
            for state in [
                HostedInviteState::Invited,
                HostedInviteState::SessionSent,
                HostedInviteState::Revoked,
            ] {
                invite.state = state;
                assert!(!current(&invite, 109));
            }
            invite.state = HostedInviteState::Accepted;
            invite.package_id = "other".into();
            assert!(!current(&invite, 109));
        }
    }
}
