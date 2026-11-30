//! The join contract between a lobby host and a joiner (docs/design/ports-m4.md
//! slice 2, JF2 and JF3; BO2Rust `docs/designs/launcher-join.md`):
//! - [`JoinInvite`]: BO2Rust's `t6-join-invite/v1` (address, code, protocol);
//! - [`JoinRequest`]: nosblox's `nosblox-port-join/v1`, the joiner's stdin payload;
//! - [`parse_client_line`]: `t6-client`'s `CLIENT_JOIN FAILED <ID>[:<arg>]` lines;
//! - [`JoinTracker`] and [`JoinOutcome`]: the joiner's outcome in `state.json`.
//!
//! The code is a secret (SD8). `Debug` redacts it, and no error message here
//! quotes the invalid input, because that input may hold the code.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

pub const INVITE_SCHEMA: &str = "t6-join-invite/v1";
pub const REQUEST_SCHEMA: &str = "nosblox-port-join/v1";
pub const PORT_INVITE_SCHEMA: &str = "nosblox-port-invite/v1";
/// The joiner's stdin payload and the invite file are at most 4 KiB.
pub const MAX_REQUEST_BYTES: usize = 4096;
pub const MAX_INVITE_BYTES: usize = 4096;
/// A failure line's argument is kept only when it has at most this many
/// printable ASCII characters.
pub const MAX_ARG_CHARS: usize = 128;
const FAILED: &[u8] = b"CLIENT_JOIN FAILED";

fn invalid(why: &str) -> Error {
    Error::new("INVITE_INVALID", why.to_owned())
}

/// `--lan-address`: a canonical dotted-quad IPv4 in 10/8, 172.16/12 or 192.168/16,
/// or loopback (CLI and fixtures only; ports-m4.md SD5).
pub fn lan_address(text: &str) -> Result<Ipv4Addr> {
    text.parse::<Ipv4Addr>()
        .ok()
        .filter(|ip| ip.to_string() == text && allowed(*ip))
        .ok_or_else(|| {
            Error::new(
                "LAN_ADDRESS",
                "--lan-address must be this PC's private IPv4 (10/8, 172.16/12, 192.168/16) or loopback",
            )
        })
}

/// nosblox narrows BO2Rust's invite rule (loopback, private or Tailscale) to RFC1918
/// or loopback IPv4 (ports-m4.md JF3).
fn allowed(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback()
}

/// A canonical `a.b.c.d:port` with an allowed address and a port of at least 1.
fn invite_address(text: &str) -> Option<SocketAddrV4> {
    text.parse::<SocketAddrV4>()
        .ok()
        .filter(|address| address.to_string() == text)
        .filter(|address| allowed(*address.ip()) && address.port() != 0)
}

/// `t6-join-invite/v1`: exactly `schema`, `address`, `code` and `protocol`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinInvite {
    schema: String,
    address: String,
    code: String,
    protocol: u16,
}

impl std::fmt::Debug for JoinInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinInvite")
            .field("schema", &self.schema)
            .field("address", &self.address)
            .field("code", &"<redacted>")
            .field("protocol", &self.protocol)
            .finish()
    }
}

impl JoinInvite {
    pub fn new(address: SocketAddrV4, code: &str, protocol: u16) -> Result<Self> {
        let invite = Self {
            schema: INVITE_SCHEMA.into(),
            address: address.to_string(),
            code: code.to_owned(),
            protocol,
        };
        invite.validate()?;
        Ok(invite)
    }

    /// Strict parse of at most 4 KiB; every refusal is `INVITE_INVALID`.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_INVITE_BYTES {
            return Err(invalid("The invite is larger than 4 KiB"));
        }
        let invite: Self = serde_json::from_slice(bytes)
            .map_err(|_| invalid("The invite is not t6-join-invite/v1 JSON with exactly schema, address, code and protocol"))?;
        invite.validate()?;
        Ok(invite)
    }

    fn validate(&self) -> Result<()> {
        if self.schema != INVITE_SCHEMA {
            return Err(invalid("The invite's schema is not t6-join-invite/v1"));
        }
        if invite_address(&self.address).is_none() {
            return Err(invalid(
                "The invite's address is not a private (10/8, 172.16/12, 192.168/16) or loopback IPv4 with a port",
            ));
        }
        if !super::secret::valid_join_code(&self.code) {
            return Err(invalid(
                "The invite's code is not 20 canonical Crockford characters",
            ));
        }
        if self.protocol == 0 {
            return Err(invalid("The invite's protocol is not 1..65535"));
        }
        Ok(())
    }

    pub fn address(&self) -> SocketAddrV4 {
        invite_address(&self.address).unwrap_or_else(|| SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
    }
    pub fn protocol(&self) -> u16 {
        self.protocol
    }
    /// The secret. Callers keep it in memory or user-only files only.
    pub fn code(&self) -> &str {
        &self.code
    }
    /// The invite file's exact bytes (compact JSON, these four keys).
    pub fn to_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
}

/// `nosblox-port-join/v1`: `{"schema","rev","prepared","invite"}` and, optionally,
/// `"inviteId"`: the Nostr invite this request answers, used only as the diagnostics
/// correlation ID and the control command's `trace` (docs/design/diagnostics.md).
/// Nothing else.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinRequest {
    schema: String,
    rev: String,
    prepared: String,
    invite: JoinInvite,
    #[serde(default, rename = "inviteId", skip_serializing_if = "Option::is_none")]
    invite_id: Option<String>,
}

impl std::fmt::Debug for JoinRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinRequest")
            .field("schema", &self.schema)
            .field("rev", &self.rev)
            .field("prepared", &self.prepared)
            .field("invite", &self.invite)
            .field("invite_id", &self.invite_id)
            .finish()
    }
}

fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl JoinRequest {
    pub fn new(rev: &str, prepared: &str, invite: JoinInvite) -> Result<Self> {
        let request = Self {
            schema: REQUEST_SCHEMA.into(),
            rev: rev.to_owned(),
            prepared: prepared.to_owned(),
            invite,
            invite_id: None,
        };
        request.validate()?;
        Ok(request)
    }

    /// The same request naming the Nostr invite it answers (`"inviteId"`).
    pub fn with_invite_id(mut self, invite_id: &str) -> Result<Self> {
        self.invite_id = Some(invite_id.to_owned());
        self.validate()?;
        Ok(self)
    }

    /// Strict parse of at most 4 KiB (the CLI's `--join-stdin`); every refusal is
    /// `INVITE_INVALID` and never quotes the input.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(invalid("The join request is larger than 4 KiB"));
        }
        let request: Self = serde_json::from_slice(bytes).map_err(|_| {
            invalid("The join request is not nosblox-port-join/v1 JSON with exactly schema, rev, prepared and a t6-join-invite/v1 invite")
        })?;
        request.validate()?;
        Ok(request)
    }

    fn validate(&self) -> Result<()> {
        if self.schema != REQUEST_SCHEMA {
            return Err(invalid(
                "The join request's schema is not nosblox-port-join/v1",
            ));
        }
        // multiplayer-m3.md D8: rev is 40 lowercase hex, prepared 64.
        if !lower_hex(&self.rev, 40) || !lower_hex(&self.prepared, 64) {
            return Err(invalid(
                "The join request's rev or prepared digest is not lowercase hex of the right length",
            ));
        }
        if self
            .invite_id
            .as_deref()
            .is_some_and(|id| nosblox_diag::trace_id(id).is_none())
        {
            return Err(invalid(
                "The join request's inviteId is not 1 to 96 characters of A-Z, a-z, 0-9, '.', '_', ':' or '-'",
            ));
        }
        self.invite.validate()
    }

    /// The Nostr invite this request answers, when the desktop named it.
    pub fn invite_id(&self) -> Option<&str> {
        self.invite_id.as_deref()
    }
    pub fn rev(&self) -> &str {
        &self.rev
    }
    pub fn prepared(&self) -> &str {
        &self.prepared
    }
    pub fn invite(&self) -> &JoinInvite {
        &self.invite
    }
    pub fn to_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
}

/// `t6-client --protocol-version` stdout: exactly `T6_PROTOCOL <n>` (one trailing
/// line end allowed), `n` canonical decimal in 1..=65535.
pub fn parse_protocol(stdout: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(stdout).ok()?;
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    let digits = text.strip_prefix("T6_PROTOCOL ")?;
    let number: u16 = digits.parse().ok()?;
    (number != 0 && number.to_string() == digits).then_some(number)
}

/// The closed set of join failure IDs (ports-m4.md JF3). `Cancelled` is only a
/// final outcome (the window closed with no failure line and no marker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureId {
    HostNotRunning,
    HostUnreachable,
    BadCode,
    LockedOut,
    DifferentBuild,
    Full,
    HostLeft,
    Other,
    Cancelled,
}

impl FailureId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HostNotRunning => "HOST_NOT_RUNNING",
            Self::HostUnreachable => "HOST_UNREACHABLE",
            Self::BadCode => "BAD_CODE",
            Self::LockedOut => "LOCKED_OUT",
            Self::DifferentBuild => "DIFFERENT_BUILD",
            Self::Full => "FULL",
            Self::HostLeft => "HOST_LEFT",
            Self::Other => "OTHER",
            Self::Cancelled => "CANCELLED",
        }
    }

    /// An ID from a client line; anything outside the closed set reads as `Other`.
    pub fn from_line(id: &str) -> Self {
        match id {
            "HOST_NOT_RUNNING" => Self::HostNotRunning,
            "HOST_UNREACHABLE" => Self::HostUnreachable,
            "BAD_CODE" => Self::BadCode,
            "LOCKED_OUT" => Self::LockedOut,
            "DIFFERENT_BUILD" => Self::DifferentBuild,
            "FULL" => Self::Full,
            "HOST_LEFT" => Self::HostLeft,
            _ => Self::Other,
        }
    }
}

/// One `CLIENT_JOIN FAILED` line: its ID and, when it is short printable ASCII,
/// its argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientFailure {
    pub id: FailureId,
    pub arg: Option<String>,
}

impl std::fmt::Display for ClientFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.arg {
            Some(arg) => write!(f, "{}:{arg}", self.id.as_str()),
            None => f.write_str(self.id.as_str()),
        }
    }
}

/// Parses one stdout line of `t6-client`: `CLIENT_JOIN FAILED <ID>[:<arg>]`.
/// Other lines are `None`. An unknown ID reads as `OTHER` and loses its argument;
/// an argument is kept only with 1..=128 printable ASCII characters.
pub fn parse_client_line(line: &[u8]) -> Option<ClientFailure> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let rest = line.strip_prefix(FAILED)?;
    let rest = match rest {
        [] => &[][..],
        [b' ', rest @ ..] => rest,
        _ => return None,
    };
    let (id, arg) = match rest.iter().position(|byte| *byte == b':') {
        Some(colon) => (&rest[..colon], Some(&rest[colon + 1..])),
        None => (rest, None),
    };
    let id = FailureId::from_line(std::str::from_utf8(id).unwrap_or_default());
    let arg = arg
        .filter(|_| id != FailureId::Other)
        .filter(|arg| {
            (1..=MAX_ARG_CHARS).contains(&arg.len())
                && arg.iter().all(|byte| (0x20..=0x7e).contains(byte))
        })
        .map(|arg| String::from_utf8_lossy(arg).into_owned());
    Some(ClientFailure { id, arg })
}

/// `state.json` `join` and `port-status` `session.join` (the desktop's
/// `PortJoinState`): `{"state":"joining"|"admitted"}` or
/// `{"state":"failed","failure":"<ID>[:<arg>]"}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JoinOutcome {
    Joining,
    Admitted,
    Failed { failure: String },
}

/// The joiner's outcome from the client's lines, its connected marker and its exit.
#[derive(Clone, Debug, Default)]
pub struct JoinTracker {
    admitted: bool,
    last: Option<ClientFailure>,
}

impl JoinTracker {
    /// A failure line; the latest wins until the client is admitted.
    pub fn failure(&mut self, failure: ClientFailure) {
        self.last = Some(failure);
    }
    /// A connected marker naming the invite's address; later failures do not undo it.
    pub fn admitted(&mut self) {
        self.admitted = true;
    }
    pub fn is_admitted(&self) -> bool {
        self.admitted
    }
    /// While the client runs: admitted, the latest failure (the window stays on J1),
    /// or joining.
    pub fn current(&self) -> JoinOutcome {
        match (&self.last, self.admitted) {
            (_, true) => JoinOutcome::Admitted,
            (Some(failure), false) => JoinOutcome::Failed {
                failure: failure.to_string(),
            },
            (None, false) => JoinOutcome::Joining,
        }
    }
    /// After the client exited: admitted, the last failure, or `CANCELLED`.
    pub fn finish(&self) -> JoinOutcome {
        match self.current() {
            JoinOutcome::Joining => JoinOutcome::Failed {
                failure: FailureId::Cancelled.as_str().into(),
            },
            outcome => outcome,
        }
    }
}

/// The members of `t6-client/connected-v1` nosblox reads; other members are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedMarker {
    pub player: u64,
    pub server: SocketAddr,
}

/// `None` while the marker is still being written (a truncated document).
pub fn parse_connected(bytes: &[u8]) -> Result<Option<ConnectedMarker>> {
    #[derive(Deserialize)]
    struct Marker {
        schema: String,
        player: u64,
        server: String,
    }
    let marker: Marker = match serde_json::from_slice(bytes) {
        Ok(marker) => marker,
        Err(error) if error.is_eof() => return Ok(None),
        Err(_) => {
            return Err(Error::new(
                "CONNECTED_MALFORMED",
                "The connected marker is not t6-client/connected-v1 with player and server",
            ));
        }
    };
    let server = marker.server.parse::<SocketAddr>().ok();
    match server {
        Some(server) if marker.schema == crate::catalog::CONNECTED_SCHEMA => {
            Ok(Some(ConnectedMarker {
                player: marker.player,
                server,
            }))
        }
        _ => Err(Error::new(
            "CONNECTED_MALFORMED",
            "The connected marker is not t6-client/connected-v1 with a server address",
        )),
    }
}
