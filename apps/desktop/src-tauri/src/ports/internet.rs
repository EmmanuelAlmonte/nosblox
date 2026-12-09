//! Explicit Windows Internet paths. No endpoint, signing identity, offer or code is
//! accepted from the webview. The ordinary Play and Join commands stay separate.

#[tauri::command]
pub(crate) async fn port_host_internet(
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
        native::host(hub.inner(), &invite_id, confirmed).await?;
        runtime.set_running(true);
        super::spawn_watch(&app);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, hub, runtime, invite_id, confirmed);
        Err("INTERNET_PLATFORM: Internet hosting is not enabled on this platform.".into())
    }
}

/// Feature discovery only; does not initialize services or reveal configuration.
#[tauri::command]
pub(crate) fn port_internet_host_available() -> bool {
    #[cfg(windows)]
    {
        native::configured()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Guest capability is separate: macOS has no Internet authority path.
#[tauri::command]
pub(crate) fn port_internet_join_available() -> bool {
    #[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
    {
        native::configured()
    }
    #[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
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
    #[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
    {
        let _busy = super::Busy::take()?;
        let _opening = super::Opening::new(runtime.inner());
        native::join(hub.inner(), &invite_id, confirmed).await?;
        runtime.set_running(true);
        super::spawn_watch(&app);
        Ok(())
    }
    #[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
    {
        let _ = (app, hub, runtime, invite_id, confirmed);
        Err("INTERNET_PLATFORM: Internet joining is not enabled on this platform.".into())
    }
}

#[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
mod native {
    use super::super::{off_runtime, status_view, Ports, PORT_PACKAGE};
    use crate::social::SocialHub;
    use nosblox_core::ports::{
        internet_control::{
            ControllerFrame, ControllerIceServer, PrivateSeatBinding, TrustedControllerIce,
            PRIVATE_GUEST_ANSWER_TIMEOUT,
        },
        session::{start_internet_guest, InternetGuestLaunch, Timeouts},
    };
    use nosblox_social::{
        signal::{
            BrokerEndpoint, InternetRole, ReceivedInvite, ReceivedInviteState, TurnCredentials,
        },
        util::unix_now,
        ErrorCode, SignalService, SocialError,
    };
    use std::{
        path::PathBuf,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc, Arc, Weak,
        },
        time::{Duration, Instant},
    };

    #[cfg(windows)]
    use nosblox_core::ports::{
        secret,
        session::{start_internet_authority, InternetAuthorityLaunch},
    };
    #[cfg(windows)]
    use nosblox_social::signal::{
        GameJoinCode, HostedInvite, HostedInviteState, InternetRoute, InternetSeat,
    };
    #[cfg(windows)]
    use std::fmt::Write;

    const CONFIG_REQUIRED: &str = "INTERNET_CONFIG: Configure a trusted TURN broker and a shared private WSS relay before using Internet play.";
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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

    #[cfg(windows)]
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
        pause_for(Duration::from_millis(500)).await
    }

    async fn pause_for(duration: Duration) -> Result<(), String> {
        off_runtime(move || {
            std::thread::sleep(duration);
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
            local
                .game_dir()?
                .ok_or_else(|| "CONTENT_MISSING: Select your Black Ops II folder first.".into())
        })
        .await?;

        Ok((ports, game_dir))
    }

    #[cfg(windows)]
    pub(super) async fn host(
        hub: &Arc<SocialHub>,
        invite_id: &str,
        confirmed: bool,
    ) -> Result<(), String> {
        check_click(invite_id, confirmed)?;
        let settings = ControllerSettings::from_process()?;
        let (host, signal, invite) = {
            let (_identity_guard, _) = hub.lock_identity("internet-host", None).await;
            let identity = hub
                .loaded_identity_locked()
                .await?
                .ok_or(ACCEPTED_REQUIRED)?;
            if identity.keys().is_none() {
                return Err(ACCEPTED_REQUIRED.into());
            }
            // Do not initialize a social service or open a new relay connection
            // just because an untrusted window supplied an invitation string.
            let signal = hub.signal.lock().await.clone().ok_or(ACCEPTED_REQUIRED)?;
            let invite = signal
                .invites()
                .hosted
                .into_iter()
                .find(|invite| invite.invite_id == invite_id && current(invite, unix_now()))
                .ok_or(ACCEPTED_REQUIRED)?;
            (identity.public_key(), signal, invite)
        };

        let (ports, game_dir) = local_target().await?;

        let now = unix_now();
        let expires = invite.expires_at.min(now.saturating_add(900));
        if expires.saturating_sub(now) < 60 {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let mut route = InternetRoute::new(
            InternetSeat {
                invite_id: invite.invite_id.clone(),
                package_id: invite.package_id.clone(),
                session: session_id()?,
                slot: 0,
                expires_at: expires,
                host,
                guest: invite.invitee,
            },
            now,
        )
        .map_err(|_| ACCEPTED_REQUIRED)?;
        let weak_hub = Arc::downgrade(hub);
        if !lease_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let code = secret::new_join_code()
            .ok()
            .and_then(|native| GameJoinCode::parse(&native))
            .ok_or(HANDSHAKE_FAILED)?;
        let grant = signal
            .publish_seat_grant(&settings.relay, &mut route, &code)
            .await
            .map_err(|_| HANDSHAKE_FAILED)?;
        drop(code);
        if !lease_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let credentials = signal
            .request_internet_turn(&settings.relay, &route, &settings.endpoint)
            .await
            .map_err(|_| HANDSHAKE_FAILED)?;

        let ice = short_lived_ice(credentials, settings.relay_only)?;
        // The invited client validates and loads its local game before it can
        // produce an Offer. Wait only within the issued seat/credential lease.
        let offer_deadline = monotonic(expires)?.min(ice.expires);
        let seat = route.assignment();
        let binding = PrivateSeatBinding {
            session: seat.session.clone(),
            slot: seat.slot,
            expires_at: expires,
            guest_signer: seat.guest.to_hex(),
            key: grant.with_controller_hex(str::to_owned),
        };
        let mut pending = Pending(Arc::new(AtomicBool::new(true)), false);
        let permitted = Arc::clone(&pending.0);
        let original_signal = Arc::clone(&signal);
        let watched_hub = weak_hub.clone();
        let original_invite = invite.clone();
        let (answer, receive) = mpsc::sync_channel(1);
        let (send_offer, offer) = mpsc::sync_channel(1);
        let controller = InternetAuthorityLaunch {
            ice,
            binding,
            offer,
            seat_is_live: Box::new(move || {
                permitted.load(Ordering::Acquire)
                    && lease_live(&watched_hub, &original_signal, &original_invite, expires)
            }),
            join_code: grant.with_game_join_code(str::to_owned),
            answer,
        };
        drop(grant);
        let launched = tauri::async_runtime::spawn_blocking(move || {
            start_internet_authority(
                &ports.data,
                Some(&game_dir),
                Timeouts::default(),
                controller,
            )
            .map(|_| ())
            .map_err(|error| {
                format!(
                    "{}: The approved BO2 Internet authority did not start.",
                    error.code
                )
            })
        });
        let sealed = loop {
            if launched.inner().is_finished() {
                launched.await.map_err(|_| HANDSHAKE_FAILED)??;
                return Err(HANDSHAKE_FAILED.into());
            }
            if Instant::now() >= offer_deadline || !lease_live(&weak_hub, &signal, &invite, expires)
            {
                return Err(HANDSHAKE_FAILED.into());
            }
            if let Some(sealed) = signal
                .fetch_internet_frame(&settings.relay, &mut route, InternetRole::Offer)
                .await
                .map_err(|_| HANDSHAKE_FAILED)?
            {
                break sealed;
            }
            // No background retry queue or durable signals. Yield to the app
            // and retry the single authorized route for this short window.
            pause().await?;
        };

        let seat = route.assignment();
        let frame = ControllerFrame::for_seat(seat.session.clone(), seat.slot, sealed)
            .map_err(|_| HANDSHAKE_FAILED)?;
        send_offer.try_send(frame).map_err(|_| HANDSHAKE_FAILED)?;
        launched.await.map_err(|_| HANDSHAKE_FAILED)??;
        if !lease_live(&weak_hub, &signal, &invite, expires) {
            return Err(ACCEPTED_REQUIRED.into());
        }
        let frame = receive.try_recv().map_err(|_| HANDSHAKE_FAILED)?;
        signal
            .publish_internet_frame(
                &settings.relay,
                &route,
                InternetRole::Answer,
                frame.into_sealed(),
            )
            .await
            .map_err(|_| HANDSHAKE_FAILED)?;
        pending.1 = true;
        Ok(())
    }

    // Safe diagnostics label only the fixed step and an enum; never log a
    // relay URL, request body, recipient, native frame or provider text.
    enum GuestStage {
        Grant,
        Turn,
        Answer,
    }

    fn guest_failure(stage: GuestStage, error: &SocialError) -> String {
        let stage = match stage {
            GuestStage::Grant => "grant",
            GuestStage::Turn => "turn",
            GuestStage::Answer => "answer",
        };
        eprintln!("internet-guest stage={stage} code={}", error.code.as_str());
        HANDSHAKE_FAILED.into()
    }

    fn guest_answer_deadline(now: Instant, lease_end: Instant) -> Instant {
        lease_end.min(now + PRIVATE_GUEST_ANSWER_TIMEOUT)
    }

    fn guest_read_backoff(code: ErrorCode, now: Instant, deadline: Instant) -> Option<Duration> {
        let delay = Duration::from_secs(3);
        (matches!(
            code,
            ErrorCode::RelayRateLimited | ErrorCode::RelayUnreachable
        ) && deadline.saturating_duration_since(now) > delay)
            .then_some(delay)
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
            match signal
                .fetch_seat_assignment(
                    &settings.relay,
                    invite.host,
                    &invite.invite_id,
                    &invite.package_id,
                )
                .await
            {
                Ok(Some(assigned)) => break assigned,
                Ok(None) => pause().await?,
                Err(error) => {
                    let failure = guest_failure(GuestStage::Grant, &error);
                    let delay = guest_read_backoff(error.code, Instant::now(), grant_deadline)
                        .ok_or(failure)?;
                    // The original deadline and accepted invite are checked again
                    // at the top of the loop, after the backoff and before every read.
                    pause_for(delay).await?;
                }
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
                .map_err(|error| guest_failure(GuestStage::Turn, &error))?,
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
        let answer_deadline = guest_answer_deadline(Instant::now(), lease_end);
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
            match signal
                .fetch_internet_frame(&settings.relay, &mut route, InternetRole::Answer)
                .await
            {
                Ok(Some(sealed)) => {
                    let seat = route.assignment();
                    break ControllerFrame::for_seat(seat.session.clone(), seat.slot, sealed)
                        .map_err(|_| HANDSHAKE_FAILED)?;
                }
                Ok(None) => pause().await?,
                Err(error) => {
                    let failure = guest_failure(GuestStage::Answer, &error);
                    let delay = guest_read_backoff(error.code, Instant::now(), answer_deadline)
                        .ok_or(failure)?;
                    // Recheck the original lease, invite and child before each read.
                    pause_for(delay).await?;
                }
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
        fn guest_accepts_slow_authority_without_extending_the_signed_lease() {
            let now = Instant::now();
            let secs = Duration::from_secs;
            assert_eq!(guest_answer_deadline(now, now + secs(200)), now + secs(100));
            assert_eq!(guest_answer_deadline(now, now + secs(35)), now + secs(35));
            assert_eq!(guest_answer_deadline(now, now), now);
        }

        #[test]
        fn guest_backoff_is_only_for_transient_reads_with_time_remaining() {
            let now = Instant::now();
            let delay = Duration::from_secs(3);
            assert_eq!(
                guest_read_backoff(ErrorCode::RelayRateLimited, now, now + delay * 2),
                Some(delay),
            );
            assert_eq!(
                guest_read_backoff(ErrorCode::RelayUnreachable, now, now + delay * 2),
                Some(delay),
            );
            assert_eq!(
                guest_read_backoff(ErrorCode::InvalidRelayUrl, now, now + delay * 2),
                None,
            );
            assert_eq!(
                guest_read_backoff(ErrorCode::RelayRateLimited, now, now + delay),
                None,
            );
            assert_eq!(
                guest_read_backoff(ErrorCode::RelayRateLimited, now, now),
                None,
            );
        }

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

        #[cfg(windows)]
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
