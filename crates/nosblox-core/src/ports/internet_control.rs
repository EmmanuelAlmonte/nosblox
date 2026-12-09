//! Private BO2 controller stdio v1 (BO2Rust 449aafd4). No process is started by
//! this adapter. Its caller must demultiplex stdout before any persistent log
//! and must close the owned child pipes on data errors, expiry or cancellation.

use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    sync::mpsc,
    time::{Duration, Instant},
};

const SDP_BYTES: usize = 256 * 1024;
const MAX_SEALED_HEX: usize = 2 * (SDP_BYTES + 28);
const MAX_CONTROL_LINE: usize = MAX_SEALED_HEX + 4096;
// The approved full-size game initializes its world before private READY.
// Keep the pipe bounded without cutting it off at the old lab-sized deadline.
const AUTHORITY_START_LIMIT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControllerSide {
    Authority,
    Guest,
}

/// Sealed signaling only. Deliberately does not implement Debug.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerFrame {
    session: String,
    slot: u8,
    sealed: String,
}

impl ControllerFrame {
    /// Construct the answer record for the guest pipe from a verified relay frame.
    /// The route, not this codec, verifies the host's Nostr identity.
    pub fn for_seat(session: String, slot: u8, sealed: String) -> io::Result<Self> {
        let frame = Self {
            session,
            slot,
            sealed,
        };
        if !frame.valid() {
            return Err(invalid());
        }
        Ok(frame)
    }

    pub fn into_sealed(self) -> String {
        self.sealed
    }

    fn valid(&self) -> bool {
        self.session.len() == 32
            && hex(&self.session)
            && self.slot < 8
            && (58..=MAX_SEALED_HEX).contains(&self.sealed.len())
            && self.sealed.len().is_multiple_of(2)
            && hex(&self.sealed)
    }

    /// The guest accepts raw JSON + newline, never the stdout prefix.
    pub fn write_guest_answer(&self, out: &mut impl Write) -> io::Result<()> {
        serde_json::to_writer(&mut *out, self).map_err(|_| invalid())?;
        out.write_all(b"\n")?;
        out.flush()
    }
}

/// No raw diagnostic or unrecognized line can escape the private reader.
pub enum ControllerOutput {
    OrdinaryOutput,
    AuthorityReady,
    AuthorityInvalid,
    Frame(ControllerFrame),
}

/// Only these child ends may be passed to the existing supervisor's private
/// stdio handoff. In particular, stdout must never point at the role log.
#[cfg(any(unix, windows))]
pub struct ControllerChildStdio {
    stdin: File,
    stdout: File,
}

#[cfg(any(unix, windows))]
impl ControllerChildStdio {
    /// Return parent write/read ends, plus the two child ends to pass exactly
    /// once to the supervisor. Drop the child ends immediately after spawning.
    pub fn anonymous() -> io::Result<(File, File, Self)> {
        let (child_stdin, parent_stdin) = io::pipe()?;
        let (parent_stdout, child_stdout) = io::pipe()?;
        #[cfg(unix)]
        let (parent_stdin, parent_stdout, stdin, stdout) = {
            use std::os::fd::OwnedFd;
            (
                File::from(OwnedFd::from(parent_stdin)),
                File::from(OwnedFd::from(parent_stdout)),
                File::from(OwnedFd::from(child_stdin)),
                File::from(OwnedFd::from(child_stdout)),
            )
        };
        #[cfg(windows)]
        let (parent_stdin, parent_stdout, stdin, stdout) = {
            use std::os::windows::io::OwnedHandle;
            (
                File::from(OwnedHandle::from(parent_stdin)),
                File::from(OwnedHandle::from(parent_stdout)),
                File::from(OwnedHandle::from(child_stdin)),
                File::from(OwnedHandle::from(child_stdout)),
            )
        };
        Ok((parent_stdin, parent_stdout, Self { stdin, stdout }))
    }

    pub fn files<'a>(&'a self, stderr: &'a File) -> [&'a File; 3] {
        [&self.stdin, &self.stdout, stderr]
    }
}

/// Dedicated bounded reply queue. The process owner must close stdin and
/// terminate/reap the child on timeout or cancellation so stdout can reach EOF.
/// A single seat may be outstanding on this reader.
pub struct ControllerReplies(mpsc::Receiver<io::Result<ControllerOutput>>);

impl ControllerReplies {
    pub fn watch(
        stdout: File,
        side: ControllerSide,
        session: String,
        slot: u8,
    ) -> io::Result<Self> {
        Self::watch_slots(
            stdout,
            side,
            session,
            1_u8.checked_shl(slot.into()).ok_or_else(invalid)?,
            1,
        )
    }

    fn watch_slots(
        stdout: File,
        side: ControllerSide,
        session: String,
        slots: u8,
        capacity: usize,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(capacity);
        std::thread::Builder::new()
            .name("bo2-controller-output".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    match read_controller_slots(&mut reader, side, &session, slots) {
                        Ok(Some(ControllerOutput::OrdinaryOutput)) => {}
                        Ok(Some(response)) => {
                            if tx.send(Ok(response)).is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(error) => {
                            let _ = tx.send(Err(error));
                            break;
                        }
                    }
                }
            })?;
        Ok(Self(rx))
    }

    pub fn recv_until(&self, deadline: Instant) -> io::Result<Option<ControllerOutput>> {
        let timeout = || {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "The BO2 internet controller stopped answering.",
            )
        };
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err(timeout());
        }
        match self.0.recv_timeout(wait) {
            Ok(result) => result.map(Some),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(timeout()),
        }
    }
}

/// Private configuration supplied only by the trusted launch controller.
/// It is intentionally not Debug and cannot enter a session plan.
pub struct TrustedControllerIce {
    pub servers: Vec<ControllerIceServer>,
    pub relay_only: bool,
    pub expires: Instant,
}

pub struct ControllerIceServer {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

/// This check must inspect the original, current accepted route, including
/// cancellation and revocation. A stale route cannot keep a child running.
pub struct ControllerLease<'a> {
    pub session: String,
    pub slot: u8,
    pub expires: Instant,
    pub is_live: &'a dyn Fn() -> bool,
}

#[derive(Serialize)]
struct AuthorityStart<'a> {
    session: &'a str,
    ice: Vec<PrivateIce<'a>>,
    relay_only: bool,
}

#[derive(Serialize)]
struct PrivateIce<'a> {
    urls: &'a [String],
    username: &'a str,
    credential: &'a str,
}

/// One offer decoded and authenticated by the trusted in-process invite route.
/// Never deserialize this from CLI input or any plan file. No printable form.
#[cfg(windows)]
pub struct AuthorityOffer {
    pub frame: ControllerFrame,
    pub expires_at: u64,
    pub guest_signer: String,
    pub key: String,
}

#[cfg(windows)]
impl AuthorityOffer {
    pub(crate) fn monotonic_deadline(&self) -> Option<Instant> {
        seat_deadline(self.expires_at)
    }

    pub(crate) fn valid(&self) -> bool {
        self.frame.valid()
            && self.monotonic_deadline().is_some()
            && self.guest_signer.len() == 64
            && hex(&self.guest_signer)
            && self.key.len() == 64
            && hex(&self.key)
    }
}

#[cfg(windows)]
fn seat_deadline(expires_at: u64) -> Option<Instant> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let remaining = Duration::from_secs(expires_at).checked_sub(now)?;
    (!remaining.is_zero() && remaining <= Duration::from_secs(900))
        .then(|| Instant::now() + remaining)
}

/// The existing authenticated v2 grant, kept inside the trusted controller.
#[cfg(windows)]
pub struct PrivateSeatBinding {
    pub session: String,
    pub slot: u8,
    pub expires_at: u64,
    pub guest_signer: String,
    pub key: String,
}

#[cfg(windows)]
impl PrivateSeatBinding {
    pub(crate) fn deadline(&self) -> Option<Instant> {
        if self.session.len() != 32
            || !hex(&self.session)
            || self.slot >= 8
            || self.guest_signer.len() != 64
            || !hex(&self.guest_signer)
            || self.key.len() != 64
            || !hex(&self.key)
        {
            return None;
        }
        seat_deadline(self.expires_at)
    }
}

#[cfg(windows)]
#[derive(Serialize)]
struct GuestStart<'a> {
    session: &'a str,
    slot: u8,
    expires_at: u64,
    guest_signer: &'a str,
    key: &'a str,
    ice: Vec<PrivateIce<'a>>,
    relay_only: bool,
}

#[cfg(windows)]
#[derive(Serialize)]
struct PrivateOffer<'a> {
    session: &'a str,
    slot: u8,
    expires_at: u64,
    guest_signer: &'a str,
    key: &'a str,
    sealed: &'a str,
}

#[cfg(any(unix, windows))]
pub struct OwnedInternetAuthority<'a> {
    stdin: Option<File>,
    replies: ControllerReplies,
    lease: ControllerLease<'a>,
    expires: Instant,
    cleanup: Option<Box<dyn FnOnce() + 'a>>,
}

#[cfg(any(unix, windows))]
impl<'a> OwnedInternetAuthority<'a> {
    /// Submit the accepted route's exact guest offer privately. As in startup,
    /// a nonreading child cannot block its owner past the lease or deadline.
    #[cfg(windows)]
    pub(crate) fn send_offer(
        &mut self,
        offer: AuthorityOffer,
        deadline: Instant,
    ) -> io::Result<()> {
        let result = self.send_offer_inner(offer, deadline);
        if result.is_err() {
            self.stop();
        }
        result
    }

    #[cfg(windows)]
    fn send_offer_inner(&mut self, offer: AuthorityOffer, deadline: Instant) -> io::Result<()> {
        self.next_wait(deadline)?;
        if offer.frame.session != self.lease.session
            || offer.frame.slot != self.lease.slot
            || !offer.valid()
        {
            return Err(invalid());
        }
        let mut body = serde_json::to_vec(&PrivateOffer {
            session: &offer.frame.session,
            slot: offer.frame.slot,
            expires_at: offer.expires_at,
            guest_signer: &offer.guest_signer,
            key: &offer.key,
            sealed: &offer.frame.sealed,
        })
        .map_err(|_| invalid())?;
        body.push(b'\n');
        self.write_private(body, deadline)
    }

    fn write_private(&mut self, body: Vec<u8>, deadline: Instant) -> io::Result<()> {
        self.next_wait(deadline)?;
        let mut stdin = self.stdin.take().ok_or_else(invalid)?;
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("bo2-controller-input".into())
            .spawn(move || {
                let result = stdin.write_all(&body).and_then(|_| stdin.flush());
                let _ = tx.send(result.map(|()| stdin));
            })?;
        loop {
            match rx.recv_timeout(self.next_wait(deadline)?) {
                Ok(Ok(stdin)) => {
                    self.stdin = Some(stdin);
                    return self.next_wait(deadline).map(|_| ());
                }
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Err(invalid()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    #[cfg(windows)]
    pub(crate) fn start_guest(
        config: TrustedControllerIce,
        binding: PrivateSeatBinding,
        lease: ControllerLease<'a>,
        deadline: Instant,
        spawn: impl FnOnce(ControllerChildStdio) -> io::Result<Box<dyn FnOnce() + 'a>>,
    ) -> io::Result<(Self, ControllerFrame)> {
        if binding.session != lease.session
            || binding.slot != lease.slot
            || binding.deadline().is_none()
            || !valid_authority_config(&config, &lease, Instant::now())
        {
            return Err(invalid());
        }
        let expires = config
            .expires
            .min(lease.expires)
            .min(binding.deadline().ok_or_else(invalid)?);
        let body = serde_json::to_vec(&GuestStart {
            session: &binding.session,
            slot: binding.slot,
            expires_at: binding.expires_at,
            guest_signer: &binding.guest_signer,
            key: &binding.key,
            ice: config
                .servers
                .iter()
                .map(|server| PrivateIce {
                    urls: &server.urls,
                    username: &server.username,
                    credential: &server.credential,
                })
                .collect(),
            relay_only: config.relay_only,
        })
        .map_err(|_| invalid())?;
        let mut owned = Self::start_pipe(
            ControllerSide::Guest,
            lease,
            expires,
            body,
            deadline,
            None,
            spawn,
        )?;
        match owned.receive_until(deadline)? {
            ControllerOutput::Frame(offer) => Ok((owned, offer)),
            _ => Err(invalid()),
        }
    }

    #[cfg(windows)]
    pub(crate) fn apply_guest_answer(
        &mut self,
        answer: ControllerFrame,
        deadline: Instant,
    ) -> io::Result<()> {
        let result = (|| {
            if answer.session != self.lease.session
                || answer.slot != self.lease.slot
                || !answer.valid()
            {
                return Err(invalid());
            }
            let mut body = Vec::new();
            answer.write_guest_answer(&mut body)?;
            self.write_private(body, deadline)
        })();
        if result.is_err() {
            self.stop();
        }
        result
    }

    /// Invoke the caller's already-verified authority-role spawn using the
    /// existing supervisor. The closure must drop the child ends after spawn
    /// and return the owned Job's bounded terminate-and-reap operation.
    /// Neither normal TCP launches nor runtime verification call into here.
    pub fn start(
        config: TrustedControllerIce,
        lease: ControllerLease<'a>,
        startup_timeout: Duration,
        spawn: impl FnOnce(ControllerChildStdio) -> io::Result<Box<dyn FnOnce() + 'a>>,
    ) -> io::Result<Self> {
        let now = Instant::now();
        if !valid_authority_config(&config, &lease, now) || startup_timeout.is_zero() {
            return Err(invalid());
        }
        let startup_deadline = now + startup_timeout.min(AUTHORITY_START_LIMIT);
        let expires = lease.expires.min(config.expires);
        let body = serde_json::to_vec(&AuthorityStart {
            session: &lease.session,
            ice: config
                .servers
                .iter()
                .map(|server| PrivateIce {
                    urls: &server.urls,
                    username: &server.username,
                    credential: &server.credential,
                })
                .collect(),
            relay_only: config.relay_only,
        })
        .map_err(|_| invalid())?;
        let mut owned = Self::start_pipe(
            ControllerSide::Authority,
            lease,
            expires,
            body,
            startup_deadline,
            None,
            spawn,
        )?;
        match owned.receive_until(startup_deadline)? {
            ControllerOutput::AuthorityReady => Ok(owned),
            _ => Err(invalid()),
        }
    }

    fn start_pipe(
        side: ControllerSide,
        lease: ControllerLease<'a>,
        expires: Instant,
        mut body: Vec<u8>,
        deadline: Instant,
        group_slots: Option<u8>,
        spawn: impl FnOnce(ControllerChildStdio) -> io::Result<Box<dyn FnOnce() + 'a>>,
    ) -> io::Result<Self> {
        if body.len() > 4095 || Instant::now() >= deadline.min(expires) || !(lease.is_live)() {
            return Err(invalid());
        }
        body.push(b'\n');
        let (stdin, stdout, child_ends) = ControllerChildStdio::anonymous()?;
        let replies = if let Some(slots) = group_slots {
            ControllerReplies::watch_slots(stdout, side, lease.session.clone(), slots, 2)?
        } else {
            ControllerReplies::watch(stdout, side, lease.session.clone(), lease.slot)?
        };
        let cleanup = spawn(child_ends)?;
        let mut owned = Self {
            stdin: Some(stdin),
            replies,
            lease,
            expires,
            cleanup: Some(cleanup),
        };
        owned.write_private(body, deadline)?;
        Ok(owned)
    }

    fn check_lease(&self) -> io::Result<()> {
        if self.cleanup.is_none() || !(self.lease.is_live)() || self.expires <= Instant::now() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "The private internet seat ended.",
            ));
        }
        Ok(())
    }

    /// Allows the existing supervisor loop to reap an expired or revoked idle
    /// role without waiting for another private reply.
    pub fn poll_lease(&mut self) -> io::Result<()> {
        let result = self.check_lease();
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn next_wait(&self, deadline: Instant) -> io::Result<Duration> {
        self.check_lease()?;
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The BO2 internet controller stopped answering.",
            ));
        }
        Ok(wait.min(Duration::from_millis(25)))
    }

    /// Receiving is bounded by both the operation deadline and live seat.
    /// Any closed pipe, cancellation, protocol error or timeout consumes the
    /// authority. The caller must keep polling the lease while it owns the role.
    pub fn receive_until(&mut self, deadline: Instant) -> io::Result<ControllerOutput> {
        let result = loop {
            let wait = match self.next_wait(deadline) {
                Ok(wait) => wait,
                Err(error) => break Err(error),
            };
            match self.replies.0.recv_timeout(wait) {
                Ok(result) => break self.next_wait(deadline).and(result),
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err(invalid()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        if result.is_err() {
            self.stop();
        }
        result
    }

    pub fn stop(&mut self) {
        drop(self.stdin.take());
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

#[cfg(any(unix, windows))]
impl Drop for OwnedInternetAuthority<'_> {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Owns one two-guest v2 authority. Each answer can be delivered only once
/// to its matching offered slot; a revoked slot cannot be issued again.
#[cfg(windows)]
pub(crate) struct OwnedInternetGroup<'a> {
    pipe: OwnedInternetAuthority<'a>,
    seats: [GroupSeat; 2],
}

#[cfg(windows)]
#[derive(Default)]
enum GroupSeat {
    #[default]
    Empty,
    Waiting(String),
    Answered(String),
    Revoked,
}

#[cfg(windows)]
impl<'a> OwnedInternetGroup<'a> {
    pub(crate) fn start(
        lease: ControllerLease<'a>,
        startup_timeout: Duration,
        spawn: impl FnOnce(ControllerChildStdio) -> io::Result<Box<dyn FnOnce() + 'a>>,
    ) -> io::Result<Self> {
        #[derive(Serialize)]
        struct Start<'a> {
            session: &'a str,
        }
        if lease.session.len() != 32 || !hex(&lease.session) {
            return Err(invalid());
        }
        let deadline = Instant::now() + startup_timeout.min(AUTHORITY_START_LIMIT);
        let body = serde_json::to_vec(&Start {
            session: &lease.session,
        })
        .map_err(|_| invalid())?;
        let expires = lease.expires;
        let mut pipe = OwnedInternetAuthority::start_pipe(
            ControllerSide::Authority,
            lease,
            expires,
            body,
            deadline,
            Some(0b11),
            spawn,
        )?;
        if !matches!(
            pipe.receive_until(deadline)?,
            ControllerOutput::AuthorityReady
        ) {
            return Err(invalid());
        }
        Ok(Self {
            pipe,
            seats: Default::default(),
        })
    }

    pub(crate) fn offer(
        &mut self,
        slot: u8,
        offer: AuthorityOffer,
        ice: &TrustedControllerIce,
        deadline: Instant,
    ) -> io::Result<()> {
        let index = usize::from(slot);
        if offer.frame.slot != slot
            || !matches!(self.seats.get(index), Some(GroupSeat::Empty))
            || offer.frame.session != self.pipe.lease.session
            || !offer.valid()
            || !valid_authority_config(ice, &self.pipe.lease, Instant::now())
        {
            return Err(invalid());
        }
        #[derive(Serialize)]
        struct Offer<'a> {
            command: &'static str,
            #[serde(flatten)]
            offer: PrivateOffer<'a>,
            ice: Vec<PrivateIce<'a>>,
            relay_only: bool,
        }
        let mut body = serde_json::to_vec(&Offer {
            command: "offer",
            offer: PrivateOffer {
                session: &offer.frame.session,
                slot: offer.frame.slot,
                expires_at: offer.expires_at,
                guest_signer: &offer.guest_signer,
                key: &offer.key,
                sealed: &offer.frame.sealed,
            },
            ice: ice
                .servers
                .iter()
                .map(|server| PrivateIce {
                    urls: &server.urls,
                    username: &server.username,
                    credential: &server.credential,
                })
                .collect(),
            relay_only: ice.relay_only,
        })
        .map_err(|_| invalid())?;
        body.push(b'\n');
        self.pipe.write_private(body, deadline.min(ice.expires))?;
        self.seats[index] = GroupSeat::Waiting(offer.guest_signer);
        Ok(())
    }

    pub(crate) fn revoke(&mut self, slot: u8, deadline: Instant) -> io::Result<()> {
        let seat = self.seats.get_mut(usize::from(slot)).ok_or_else(invalid)?;
        #[derive(Serialize)]
        struct Revoke<'a> {
            command: &'static str,
            session: &'a str,
            slot: u8,
            guest_signer: &'a str,
        }
        if let GroupSeat::Waiting(signer) | GroupSeat::Answered(signer) = seat {
            let mut body = serde_json::to_vec(&Revoke {
                command: "revoke",
                session: &self.pipe.lease.session,
                slot,
                guest_signer: signer,
            })
            .map_err(|_| invalid())?;
            body.push(b'\n');
            self.pipe.write_private(body, deadline)?;
        }
        *seat = GroupSeat::Revoked;
        Ok(())
    }

    pub(crate) fn poll_reply(&mut self) -> io::Result<Option<(u8, ControllerFrame)>> {
        self.pipe.poll_lease()?;
        match self.pipe.replies.0.try_recv() {
            Ok(Ok(ControllerOutput::Frame(frame))) => {
                let slot = frame.slot;
                let seat = self.seats.get_mut(usize::from(slot)).ok_or_else(invalid)?;
                match std::mem::take(seat) {
                    GroupSeat::Waiting(signer) => {
                        *seat = GroupSeat::Answered(signer);
                        Ok(Some((slot, frame)))
                    }
                    GroupSeat::Revoked => {
                        *seat = GroupSeat::Revoked;
                        Ok(None)
                    }
                    _ => Err(invalid()),
                }
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            _ => Err(invalid()),
        }
    }
}

pub(crate) fn valid_authority_config(
    config: &TrustedControllerIce,
    lease: &ControllerLease<'_>,
    now: Instant,
) -> bool {
    lease.session.len() == 32
        && hex(&lease.session)
        && lease.slot < 8
        && lease.expires > now
        && (lease.is_live)()
        && config.expires > now
        && config.expires.duration_since(now) <= Duration::from_secs(900)
        && (1..=4).contains(&config.servers.len())
        && config.servers.iter().all(|server| {
            (1..=4).contains(&server.urls.len())
                && server.urls.iter().all(|url| {
                    url.len() <= 255
                        && url.bytes().all(|b| b.is_ascii_graphic())
                        && ["stun:", "stuns:", "turn:", "turns:"]
                            .iter()
                            .any(|prefix| url.starts_with(prefix))
                })
                && server.username.is_empty() == server.credential.is_empty()
                && [&server.username, &server.credential]
                    .into_iter()
                    .all(|field| field.len() <= 512 && field.bytes().all(|b| b.is_ascii_graphic()))
        })
}

fn hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid BO2 internet controller output.",
    )
}

/// Read at most one bounded LF-terminated stdout record for the assigned seat.
/// Never return an unknown line or accept an opposite-direction prefix. On error
/// the caller must stop using this stream; an oversized record can be incomplete.
pub fn read_controller_output(
    reader: &mut impl BufRead,
    side: ControllerSide,
    session: &str,
    slot: u8,
) -> io::Result<Option<ControllerOutput>> {
    read_controller_slots(
        reader,
        side,
        session,
        1_u8.checked_shl(slot.into()).ok_or_else(invalid)?,
    )
}

fn read_controller_slots(
    reader: &mut impl BufRead,
    side: ControllerSide,
    session: &str,
    slots: u8,
) -> io::Result<Option<ControllerOutput>> {
    let mut line = Vec::new();
    reader
        .take((MAX_CONTROL_LINE + 1) as u64)
        .read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.len() > MAX_CONTROL_LINE || line.pop() != Some(b'\n') {
        return Err(invalid());
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    let authority = side == ControllerSide::Authority;
    match line.as_slice() {
        b"INTERNET_CONTROL_READY" if authority => {
            return Ok(Some(ControllerOutput::AuthorityReady));
        }
        b"INTERNET_CONTROL_INVALID" if authority => {
            return Ok(Some(ControllerOutput::AuthorityInvalid));
        }
        _ => {}
    }
    let prefix = if authority {
        b"INTERNET_ANSWER ".as_slice()
    } else {
        b"INTERNET_OFFER ".as_slice()
    };
    let Some(json) = line.strip_prefix(prefix) else {
        return if line.starts_with(b"INTERNET_") {
            Err(invalid())
        } else {
            Ok(Some(ControllerOutput::OrdinaryOutput))
        };
    };
    let frame: ControllerFrame = serde_json::from_slice(json).map_err(|_| invalid())?;
    if frame.session != session || !frame.valid() || slots & (1 << frame.slot) == 0 {
        return Err(invalid());
    }
    Ok(Some(ControllerOutput::Frame(frame)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[cfg(windows)]
    #[test]
    fn two_seat_pipe_routes_crossed_answers_and_discards_a_revoked_answer() {
        let session = "ab".repeat(16);
        let signers = ["aa".repeat(32), "bb".repeat(32)];
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut group = OwnedInternetGroup::start(
            ControllerLease { session: session.clone(), slot: 0, expires: deadline, is_live: &|| true },
            Duration::from_secs(3),
            |mut child| {
                let worker = std::thread::spawn(move || {
                    let mut lines = BufReader::new(child.stdin).lines();
                    let mut next = || serde_json::from_str::<serde_json::Value>(&lines.next().unwrap().unwrap()).unwrap();
                    let startup = next();
                    assert_eq!(startup.as_object().unwrap().len(), 1);
                    writeln!(child.stdout, "INTERNET_CONTROL_READY").unwrap();
                    let first = next();
                    let second = next();
                    let revoke = next();
                    assert_eq!(first["command"], "offer");
                    assert_eq!(second["command"], "offer");
                    assert_eq!(second["ice"][0]["username"], "only-slot-1");
                    assert_eq!(revoke["command"], "revoke");
                    assert_eq!(revoke["slot"], first["slot"]);
                    assert_eq!(revoke["guest_signer"], first["guest_signer"]);
                    for offer in [&second, &first] {
                        let output = serde_json::json!({
                            "session": offer["session"], "slot": offer["slot"], "sealed": offer["sealed"],
                        });
                        writeln!(child.stdout, "INTERNET_ANSWER {output}").unwrap();
                    }
                    let _ = lines.next();
                });
                Ok(Box::new(move || worker.join().unwrap()))
            },
        ).unwrap();
        let expires_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 30;
        let offer = |slot: u8| AuthorityOffer {
            frame: ControllerFrame::for_seat(
                session.clone(),
                slot,
                format!("{:02x}", slot).repeat(40),
            )
            .unwrap(),
            expires_at,
            guest_signer: signers[usize::from(slot)].clone(),
            key: "ad".repeat(32),
        };
        let ice = |slot| TrustedControllerIce {
            servers: vec![ControllerIceServer {
                urls: vec!["turn:127.0.0.1:9".into()],
                username: format!("only-slot-{slot}"),
                credential: "fixture-password".into(),
            }],
            relay_only: true,
            expires: deadline,
        };
        assert!(group.offer(0, offer(1), &ice(1), deadline).is_err());
        group.offer(0, offer(0), &ice(0), deadline).unwrap();
        group.offer(1, offer(1), &ice(1), deadline).unwrap();
        group.revoke(0, deadline).unwrap();
        assert!(group.offer(0, offer(0), &ice(0), deadline).is_err());
        let mut answers = Vec::new();
        while answers.is_empty() && Instant::now() < deadline {
            if let Some((slot, frame)) = group.poll_reply().unwrap() {
                answers.push((slot, frame.into_sealed()));
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(answers, [(1, "01".repeat(40))]);
        assert!(group.poll_reply().unwrap().is_none());
    }

    #[test]
    fn private_stdio_routes_only_matching_frames_and_uses_exact_guest_record() {
        let session = "ab".repeat(16);
        let sealed = "ad".repeat(40);
        let ready = b"ordinary output must not escape\r\nINTERNET_CONTROL_READY\r\n";
        let mut stdout = Cursor::new(ready);
        assert!(matches!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3).unwrap(),
            Some(ControllerOutput::OrdinaryOutput)
        ));
        assert!(matches!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3).unwrap(),
            Some(ControllerOutput::AuthorityReady)
        ));
        assert!(
            read_controller_output(&mut stdout, ControllerSide::Authority, &session, 3)
                .unwrap()
                .is_none()
        );

        let json = format!(r#"{{"session":"{session}","slot":3,"sealed":"{sealed}"}}"#);
        for (side, prefix) in [
            (ControllerSide::Guest, "INTERNET_OFFER "),
            (ControllerSide::Authority, "INTERNET_ANSWER "),
        ] {
            let line = format!("{prefix}{json}\n");
            let result =
                read_controller_output(&mut Cursor::new(line.as_bytes()), side, &session, 3)
                    .unwrap();
            let Some(ControllerOutput::Frame(frame)) = result else {
                panic!("expected frame");
            };
            let mut guest_input = Vec::new();
            frame.write_guest_answer(&mut guest_input).unwrap();
            assert_eq!(guest_input, format!("{json}\n").as_bytes());
            assert_eq!(frame.into_sealed(), sealed);
            assert!(
                read_controller_output(&mut Cursor::new(line.as_bytes()), side, &session, 2)
                    .is_err()
            );
        }
        let opposite = format!("INTERNET_OFFER {json}\n");
        assert!(
            read_controller_output(
                &mut Cursor::new(opposite.as_bytes()),
                ControllerSide::Authority,
                &session,
                3
            )
            .is_err()
        );
        let injected = "INTERNET_OFFER {\"secret\":\"never-log-this\"}\n";
        let error = read_controller_output(
            &mut Cursor::new(injected.as_bytes()),
            ControllerSide::Guest,
            &session,
            3,
        )
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "Invalid BO2 internet controller output.");
        let mut oversized = Cursor::new(vec![b'x'; MAX_CONTROL_LINE + 20]);
        assert!(
            read_controller_output(&mut oversized, ControllerSide::Guest, &session, 3).is_err()
        );
        assert_eq!(oversized.position(), (MAX_CONTROL_LINE + 1) as u64);
    }
}
